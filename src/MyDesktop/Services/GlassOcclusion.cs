using System.Diagnostics;
using System.Runtime.InteropServices;
using MyDesktop.Native;
using static MyDesktop.Native.NativeMethods;

namespace MyDesktop.Services;

internal enum GlassFeedStatus
{
	Off, Starting, Running, Partial, Occluded, Checking, Unavailable, Stopped, Paused,
}

internal readonly record struct GlassCoverage(int Total, int Covered, int Unknown, int Waiting)
{
	public int Active => Total - Covered - Unknown - Waiting;
	public GlassFeedStatus PausedStatus => Total == 0 ? GlassFeedStatus.Paused
			: Unknown > 0 ? GlassFeedStatus.Checking : GlassFeedStatus.Occluded;
}

/// <summary>
/// 逐个前景分区检查获准显示器内的实际采样区。窗口从上至下遍历，越过某个分区后不再给它添加遮挡。
/// 渲染线程独占，不缓存外部窗口标题、路径或画面。
/// </summary>
internal sealed class GlassOcclusion(Action<string>? log = null)
{
	const int ExtendedFrameBounds = 9;
	const int EmptyRegion = 1;

	[DllImport("dwmapi.dll", EntryPoint = "DwmGetWindowAttribute")]
	static extern int GetFrameBounds(nint hwnd, int attribute, out RECT bounds, int size);

	[DllImport("user32.dll")]
	static extern int GetWindowRgn(nint hwnd, nint region);

	[DllImport("gdi32.dll")]
	static extern nint CreateRectRgn(int left, int top, int right, int bottom);

	[DllImport("gdi32.dll")]
	static extern bool RectInRegion(nint region, in RECT rect);

	[DllImport("user32.dll")]
	static extern nint MonitorFromWindow(nint hwnd, uint flags);

	sealed class Zone
	{
		public RECT Area;
		public bool Seen;
		public bool Unknown;
		public bool Overlay;
		public bool Blocked;
		public bool Held;
		public long ResumeAfter;
		public uint Blocker;
	}

	Dictionary<nint, Zone> _zones = [];
	Dictionary<nint, Zone> _reuse = [];
	readonly HashSet<nint> _visited = [];
	readonly List<nint> _own = [];
	readonly List<nint> _overlays = [];
	RECT _screen;
	bool _complete;
	long _lastLog;
	GlassCoverage _logged;
	uint _lastBlocker;

	public List<nint> Own => _own;
	public List<nint> Overlays => _overlays;
	public int Count => _zones.Count;
	public static long Clock => Stopwatch.GetElapsedTime(0).Ticks;

	public bool CanCapture(bool includeOverlays)
	{
		if (_complete)
		{
			foreach (var zone in _zones.Values)
			{
				if (zone.Seen && !zone.Blocked && !zone.Unknown && (includeOverlays || !zone.Overlay))
				{
					return true;
				}
			}
		}
		return false;
	}

	bool MayCover(RECT bounds)
	{
		foreach (var zone in _zones.Values)
		{
			if (!zone.Seen && !zone.Blocked && zone.Area.IntersectsWith(bounds))
			{
				return true;
			}
		}
		return false;
	}

	public void Reset()
	{
		_zones.Clear();
		_reuse.Clear();
		_logged = default;
		_lastBlocker = 0;
	}

	static RECT Intersect(RECT a, RECT b) => new(Math.Max(a.Left, b.Left), Math.Max(a.Top, b.Top), Math.Min(a.Right, b.Right), Math.Min(a.Bottom, b.Bottom));

	internal void Begin(GlassSource source, IEnumerable<GlassFrame> frames)
	{
		_screen = new RECT(source.Left, source.Top, source.Left + source.Width, source.Top + source.Height);
		_own.Clear();
		_overlays.Clear();
		_visited.Clear();
		_complete = false;
		(_reuse, _zones) = (_zones, _reuse);
		_zones.Clear();
		foreach (var f in frames)
		{
			// 液桥、删除轮廓不是独立分区。去掉投影，跨屏分区只判断与所选显示器的交集。
			if (f.Fence == 0)
			{
				continue;
			}
			var rect = new RECT(f.Left, f.Top, f.Left + f.Width, f.Top + f.Height);
			var area = Intersect(_screen, rect.Inflate(-(int)f.Margin));
			if (area.Width <= 0 || area.Height <= 0)
			{
				continue;
			}
			var zone = _reuse.GetValueOrDefault(f.Fence) ?? new Zone { Held = true };
			zone.Area = area;
			zone.Seen = zone.Unknown = zone.Overlay = zone.Blocked = false;
			zone.Blocker = 0;
			_zones[f.Fence] = zone;
		}
		_reuse.Clear();
	}

	internal void OwnWindow(nint hwnd, bool visible)
	{
		_own.Add(hwnd);
		if (_zones.TryGetValue(hwnd, out var zone))
		{
			zone.Seen = true;
			zone.Unknown |= !visible;
		}
	}

	internal void Obstacle(nint hwnd, uint process, RECT bounds, bool overlay, bool uncertain, nint region = 0, RECT origin = default)
	{
		if (!bounds.IntersectsWith(_screen))
		{
			return;
		}
		bool candidate = false;
		foreach (var z in _zones.Values)
		{
			if (z.Seen || z.Blocked || !z.Area.IntersectsWith(bounds))
			{
				continue;
			}
			if (region != 0)
			{
				var local = Intersect(z.Area, bounds).Offset(-origin.Left, -origin.Top);
				if (!RectInRegion(region, in local))
				{
					continue;
				}
			}
			z.Blocker = process;
			if (overlay)
			{
				candidate = true;
				z.Overlay = true;
			}
			else if (uncertain)
			{
				z.Unknown = true;
			}
			else
			{
				z.Blocked = true;
			}
		}
		if (candidate)
		{
			_overlays.Add(hwnd);
		}
	}

	internal void Complete(bool valid)
	{
		_own.Sort();
		_overlays.Sort();
		_complete = valid && _own.Count != 0;
	}

	static bool IsCloaked(nint hwnd) => DwmGetWindowAttribute(hwnd, DWMWA_CLOAKED, out int value, sizeof(int)) == 0 && value != 0;

	public void Scan(GlassSource source, IEnumerable<GlassFrame> frames)
	{
		Begin(source, frames);
		if (Count == 0)
		{
			return;
		}
		var shell = FindWindowEx(0, 0, "Progman", null);
		GetWindowThreadProcessId(shell, out uint explorer);
		nint region = 0;
		try
		{
			// 显式按 Z 序走一次。先保存下一个句柄，遇到销毁、循环或窗口风暴时有界退出。
			int remaining = Count;
			var window = GetTopWindow(0);
			while (window != 0 && _visited.Count < 16384 && _visited.Add(window))
			{
				var hwnd = window;
				window = GetWindow(hwnd, GW_HWNDNEXT);
				if (!IsWindowVisible(hwnd) || IsIconic(hwnd))
				{
					continue;
				}
				bool known = GetWindowThreadProcessId(hwnd, out uint pid) != 0;
				if (known && pid == Environment.ProcessId)
				{
					bool anchor = _zones.ContainsKey(hwnd);
					if (anchor)
					{
						remaining--;
					}
					OwnWindow(hwnd, !anchor || !IsCloaked(hwnd));
					continue;
				}
				if (remaining == 0 || known && pid == explorer && GetClassName(hwnd) is "Progman" or "WorkerW")
				{
					continue;
				}
				bool gotRect = GetWindowRect(hwnd, out var rect);
				// 先用外框淘汰不相关的窗口，只有可能挡住分区的才查询合成边界、透明度和形状。
				if (gotRect && (!rect.IntersectsWith(_screen) || !MayCover(rect)) || IsCloaked(hwnd))
				{
					continue;
				}
				bool gotFrame = GetFrameBounds(hwnd, ExtendedFrameBounds, out var visible, Marshal.SizeOf<RECT>()) >= 0 && visible.Width > 0 && visible.Height > 0;
				if (!gotRect && !gotFrame)
				{
					// 已消失或位于其他屏幕的窗口不影响本屏。仍可见但位置未知时尝试从会话排除。
					if (IsWindow(hwnd) && IsWindowVisible(hwnd) && MonitorFromWindow(hwnd, MONITOR_DEFAULTTONULL) == source.Handle)
					{
						Obstacle(hwnd, pid, _screen, true, true);
					}
					continue;
				}
				var bounds = gotFrame ? visible : rect;
				if (bounds.Width <= 0 || bounds.Height <= 0 || !bounds.IntersectsWith(_screen))
				{
					continue;
				}
				long style = GetWindowLongPtr(hwnd, GWL_EXSTYLE).ToInt64();
				bool layered = (style & WS_EX_LAYERED) != 0;
				if (layered && GetLayeredWindowAttributes(hwnd, out _, out byte alpha, out uint flags) && (flags & LWA_ALPHA) != 0 && alpha == 0)
				{
					continue;
				}
				if (gotRect && region == 0)
				{
					region = CreateRectRgn(0, 0, 0, 0);
				}
				int shape = gotRect && region != 0 ? GetWindowRgn(hwnd, region) : 0;
				if (shape == EmptyRegion || !known && !IsWindow(hwnd))
				{
					continue;
				}
				// 鼠标穿透不等于视觉透明。此类覆盖层必须从本次捕获中确认排除后才放行。
				bool overlay = layered && (style & WS_EX_TRANSPARENT) != 0;
				Obstacle(hwnd, pid, bounds, overlay, !known, shape > EmptyRegion ? region : 0, rect);
			}
			Complete(window == 0);
		}
		finally
		{
			if (region != 0)
			{
				DeleteObject(region);
			}
		}
	}

	public GlassCoverage Finish(bool overlaysExcluded, long now, long frameTime)
	{
		int covered = 0, unknown = 0, waiting = 0;
		uint blocker = 0;
		foreach (var z in _zones.Values)
		{
			if (_complete && z.Seen && z.Blocked)
			{
				covered++;
				z.Held = true;
			}
			else if (!_complete || !z.Seen || z.Unknown || z.Overlay && !overlaysExcluded)
			{
				unknown++;
				z.Held = true;
			}
			else
			{
				if (z.Held)
				{
					z.ResumeAfter = now;
					z.Held = false;
				}
				if (frameTime < z.ResumeAfter)
				{
					waiting++;
				}
				continue;
			}
			blocker = blocker == 0 ? z.Blocker : blocker;
		}
		var result = new GlassCoverage(Count, covered, unknown, waiting);
		if ((result != _logged || blocker != _lastBlocker) && Environment.TickCount64 - _lastLog >= 1000)
		{
			if (covered + unknown + _logged.Covered + _logged.Unknown > 0)
			{
				log?.Invoke($"显示器取景检查：分区 {Count}，遮挡 {covered}，待核实 {unknown}，首个关联进程 {blocker}");
			}
			_lastLog = Environment.TickCount64;
			_logged = result;
			_lastBlocker = blocker;
		}
		return result;
	}

	public bool Allows(nint fence, long frameTime) =>
			_zones.TryGetValue(fence, out var zone) && !zone.Held && frameTime >= zone.ResumeAfter;
}
