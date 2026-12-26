using System.Diagnostics;
using System.Runtime.InteropServices;
using MyDesktop.Native;
using static MyDesktop.Native.NativeMethods;

namespace MyDesktop.Services;

internal enum GlassFeedStatus
{
	Off, Starting, Running, Partial, Occluded, Checking, Unavailable, Stopped, Paused, PreviewReady,
}

internal readonly record struct GlassCoverage(int Total, int Covered, int Unknown, int Waiting, int Partial = 0)
{
	public int Active => Total - Covered - Unknown - Waiting;
	public GlassFeedStatus PausedStatus => Total == 0 ? GlassFeedStatus.Paused
			: Unknown > 0 ? GlassFeedStatus.Checking : GlassFeedStatus.Occluded;
}

/// <summary>
/// 逐个前景分区检查获准范围内的实际采样区。窗口从上至下遍历，越过某个分区后不再给它添加遮挡。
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
		public RECT Bounds;
		public nint Backdrop;
		public GlassTiles Tiles = new();
		public bool Seen;
		public int Order;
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
	readonly HashSet<nint> _tabs = [];
	readonly HashSet<nint> _previewLayers = [];
	int _settingsCount;
	readonly List<nint> _own = [];
	readonly List<nint> _visible = [];
	// 排除名单按句柄排序以保持稳定。分区叠放关系另外保留原始 Z 序。
	readonly List<nint> _fronts = [];
	readonly Dictionary<nint, int> _positions = [];
	readonly List<nint> _overlays = [];
	readonly List<RECT> _copies = [];
	// 上次检查时各分区在本屏的范围。画面变化落在这些范围之外时，遮挡关系不会因此改变。
	readonly List<RECT> _areas = [];
	// 上次检查时自有窗口和覆盖窗口的位置、显隐和紧邻的上层窗口。这些窗口被排除在取景画面之外，
	// 换层级、关闭或移动都不会产生画面变化，只能这样发现。
	readonly List<(nint Window, RECT Bounds, nint Above, bool Shown)> _marks = [];
	readonly List<GlassSlice> _slices = [];
	RECT _screen;
	bool _complete;
	long _lastLog;
	long _previousFrame;
	GlassCoverage _logged;
	uint _lastBlocker;

	public nint[] ContentWindows { get; set; } = [];

	// 速览的搜索框会在分区上面和下面来回换，始终留在画面里：分区盖住它时要透出它，它盖住分区时也不算遮挡，
	// 否则一换层级就要重建排除名单、等新画面，被它压着一角的分区还会整块退回静态材质。
	public nint FloatingWindow { get; set; }

	// 搜索框窗口四周给阴影留的宽度（DIP），SearchWindow 按它排版。
	public const int FloatingMargin = 16;

	// 搜索框实际显示的范围，和上次检查时它上面有几个自有窗口。夹在两个分区之间时，下层被它盖住的部分不能画进上层。
	RECT _floating;
	int _floatingAt;
	readonly List<RECT> _uncovered = [];

	// 显示器取景时，设置页和普通分区的前景与其他应用遵循相同层级。壁纸窗口模式始终只取壁纸。
	internal bool IsContent(GlassSource source, nint hwnd) =>
			source.Monitor && !_zones.ContainsKey(hwnd) && !_tabs.Contains(hwnd) && ContentWindows.Contains(hwnd);

	public List<nint> Own => _own;
	public List<nint> Visible => _visible;
	public List<nint> Overlays => _overlays;
	public List<RECT> Areas => _areas;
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
		_areas.Clear();
		_marks.Clear();
		_logged = default;
		_lastBlocker = 0;
		_previousFrame = 0;
	}

	static RECT Intersect(RECT a, RECT b) => new(Math.Max(a.Left, b.Left), Math.Max(a.Top, b.Top), Math.Min(a.Right, b.Right), Math.Min(a.Bottom, b.Bottom));

	internal void Begin(GlassSource source, IEnumerable<GlassFrame> frames)
	{
		_screen = new RECT(source.Left, source.Top, source.Left + source.Width, source.Top + source.Height);
		_tabs.Clear();
		_previewLayers.Clear();
		_settingsCount = 0;
		_visible.Clear();
		_fronts.Clear();
		_positions.Clear();
		_own.Clear();
		_overlays.Clear();
		_visited.Clear();
		_areas.Clear();
		_complete = false;
		_floating = default;
		(_reuse, _zones) = (_zones, _reuse);
		_zones.Clear();
		foreach (var f in frames)
		{
			// 液桥、删除轮廓不是独立分区。去掉投影，跨屏分区只判断与所选显示器的交集。
			if (f.Fence == 0)
			{
				continue;
			}
			// 先登记同组的全部三层。窗口跨屏时，取样只限当前屏，排除名单则在每块屏幕上保持一致。
			if (f.IsSettingsGlass)
			{
				_settingsCount++;
				_previewLayers.Add(f.Fence);
				_previewLayers.Add(f.Backdrop);
				_previewLayers.Add(f.PreviewBase);
			}
			var rect = new RECT(f.Left, f.Top, f.Left + f.Width, f.Top + f.Height);
			var area = Intersect(_screen, rect.Inflate(-(int)f.Margin));
			if (area.Width <= 0 || area.Height <= 0)
			{
				continue;
			}
			if (f.TabWindows != null)
			{
				_tabs.UnionWith(f.TabWindows);
			}
			if (f.PreviewBase != 0 && !f.IsSettingsGlass)
			{
				_previewLayers.Add(f.Fence);
				_previewLayers.Add(f.Backdrop);
				_previewLayers.Add(f.PreviewBase);
			}
			var zone = _reuse.GetValueOrDefault(f.Fence);
			if (zone == null)
			{
				zone = new Zone { Held = true };
				// 同组、同一背景交接时允许展开区域继续增长。只保留原范围内的有效像素，
				// 新增部分由 GlassTiles 等待新帧，移动到别处或更换背景仍按新分区处理。
				if (f.Backdrop != 0 && f.TabWindows != null)
				{
					foreach (var handle in f.TabWindows)
					{
						if (_reuse.TryGetValue(handle, out var old) && old.Backdrop == f.Backdrop && Intersect(old.Area, area).Equals(old.Area))
						{
							zone.Tiles = old.Tiles;
							zone.Held = old.Held;
							zone.ResumeAfter = old.ResumeAfter;
							break;
						}
					}
				}
			}
			zone.Backdrop = f.Backdrop;
			zone.Area = area;
			_areas.Add(area);
			zone.Bounds = rect.Inflate(-(int)f.Margin);
			zone.Tiles.Begin(area);
			zone.Seen = zone.Unknown = zone.Overlay = zone.Blocked = false;
			zone.Blocker = 0;
			_zones[f.Fence] = zone;
		}
		_reuse.Clear();
	}

	// 预先排除同组隐藏窗口，不把它们当成正在显示的分区。
	internal void HiddenWindow(nint hwnd)
	{
		if (_tabs.Contains(hwnd))
		{
			_own.Add(hwnd);
		}
	}

	void Floating(nint hwnd)
	{
		if (GetWindowRect(hwnd, out var bounds))
		{
			_floating = bounds.Inflate(-(int)Math.Ceiling(FloatingMargin * GetDpiForWindow(hwnd) / 96.0));
			_floatingAt = _visible.Count;
		}
	}

	internal void OwnWindow(nint hwnd, bool visible)
	{
		// 预览独立取景。位于它下方的格律分区和图标也是实际背景，不能连同预览一起排除。
		if (_previewLayers.Count != 0 && (!visible || !_previewLayers.Contains(hwnd)))
		{
			return;
		}
		_own.Add(hwnd);
		_visible.Add(hwnd);
		_positions[hwnd] = _visible.Count;
		if (_zones.TryGetValue(hwnd, out var zone))
		{
			_fronts.Add(hwnd);
			zone.Order = _fronts.Count;
			zone.Seen = true;
			zone.Unknown |= !visible;
		}
	}

	internal void Obstacle(nint hwnd, uint process, RECT bounds, bool overlay, bool uncertain, nint region = 0, RECT origin = default, bool solid = true)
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
				// 半透明、异形和信息不完整的窗口继续保护整个相交分区。
				z.Blocked = !solid || region != 0 || !z.Tiles.Subtract(bounds);
			}
		}
		if (candidate)
		{
			_overlays.Add(hwnd);
		}
	}

	internal void Complete(bool valid)
	{
		_visible.Sort();
		_own.Sort();
		_overlays.Sort();
		// 三层必须同时可见且仍归当前进程所有。首次显示或重建期间宁可等下一帧，也不能捕获自身。
		int expected = _settingsCount == 0 ? 3 : 3 * _settingsCount;
		_complete = valid && _visible.Count != 0 && (_previewLayers.Count == 0
				|| _previewLayers.Count == expected && !_previewLayers.Contains(0) && _previewLayers.SetEquals(_visible));
		_marks.Clear();
		foreach (var hwnd in _visible)
		{
			_marks.Add(Mark(hwnd));
		}
		foreach (var hwnd in _overlays)
		{
			_marks.Add(Mark(hwnd));
		}
	}

	static (nint Window, RECT Bounds, nint Above, bool Shown) Mark(nint hwnd)
	{
		GetWindowRect(hwnd, out var bounds);
		return (hwnd, bounds, GetWindow(hwnd, GW_HWNDPREV), IsWindowVisible(hwnd));
	}

	/// <summary>
	/// 有分区的部分范围还在等检查之后的新帧。这时不能跳过检查：变化都在分区外的帧同样能让它们显示。
	/// </summary>
	public bool Pending()
	{
		foreach (var zone in _zones.Values)
		{
			if (!zone.Held && zone.Tiles.Pending)
			{
				return true;
			}
		}
		return false;
	}

	/// <summary>
	/// 上次检查记下的自有窗口和覆盖窗口都没有移动、显隐或换层级。只看这些窗口本身，开销远小于完整遍历。
	/// </summary>
	public bool Unchanged()
	{
		foreach (var mark in _marks)
		{
			var now = Mark(mark.Window);
			if (now.Above != mark.Above || now.Shown != mark.Shown || now.Bounds.Left != mark.Bounds.Left || now.Bounds.Top != mark.Bounds.Top
					|| now.Bounds.Right != mark.Bounds.Right || now.Bounds.Bottom != mark.Bounds.Bottom)
			{
				return false;
			}
		}
		return true;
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
					// 只接纳遍历中仍存在且仍归本进程所有的窗口，防止拆分、关闭或句柄复用引入外部窗口。
					if (_tabs.Contains(hwnd) && GetWindowThreadProcessId(hwnd, out uint owner) != 0 && owner == Environment.ProcessId)
					{
						HiddenWindow(hwnd);
					}
					continue;
				}
				bool known = GetWindowThreadProcessId(hwnd, out uint pid) != 0;
				if (known && pid == Environment.ProcessId && hwnd == FloatingWindow && source.Monitor && _previewLayers.Count == 0)
				{
					Floating(hwnd);
					continue;
				}
				if (known && pid == Environment.ProcessId && (_previewLayers.Count == 0 ? !IsContent(source, hwnd) : _previewLayers.Contains(hwnd)))
				{
					bool anchor = _zones.ContainsKey(hwnd);
					if (anchor)
					{
						remaining--;
					}
					OwnWindow(hwnd, !anchor && _previewLayers.Count == 0 || !IsCloaked(hwnd));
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
				Obstacle(hwnd, pid, bounds, overlay, !known, shape > EmptyRegion ? region : 0, rect, !layered);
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

	public List<RECT> Copies(bool overlaysExcluded)
	{
		_copies.Clear();
		foreach (var z in _zones.Values)
		{
			if (_complete && z.Seen && !z.Blocked && !z.Unknown && (!z.Overlay || overlaysExcluded))
			{
				z.Tiles.CopyAreas(_copies);
			}
		}
		return _copies;
	}

	public RECT[]? Regions(nint fence) => _zones.TryGetValue(fence, out var z) ? z.Tiles.Visible : null;

	public GlassCoverage Finish(bool overlaysExcluded, long now, long frameTime)
	{
		// 合成帧可能略早于其时间戳到达。新露出的像素既要通过本次核验时间，也必须来自比上次更新的帧。
		// 不给时间检查添加容差，仍可复用未变动区域的安全像素。
		long visibleAfter = _previousFrame >= now && _previousFrame < long.MaxValue ? _previousFrame + 1 : now;
		_previousFrame = frameTime;
		int covered = 0, unknown = 0, waiting = 0, partial = 0;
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
					z.ResumeAfter = visibleAfter;
					z.Held = false;
				}
				z.Tiles.Resolve(visibleAfter, frameTime);
				if (frameTime < z.ResumeAfter || z.Tiles.Visible.Length == 0)
				{
					waiting++;
				}
				else if (z.Tiles.Visible.Length != 1 || !z.Area.Equals(z.Tiles.Visible[0]))
				{
					partial++;
				}
				continue;
			}
			z.Tiles.Hold();
			blocker = blocker == 0 ? z.Blocker : blocker;
		}
		var result = new GlassCoverage(Count, covered, unknown, waiting, partial);
		if ((result != _logged || blocker != _lastBlocker) && Environment.TickCount64 - _lastLog >= 1000)
		{
			if (covered + unknown + _logged.Covered + _logged.Unknown > 0)
			{
				log?.Invoke($"取景检查：分区 {Count}，遮挡 {covered}，局部 {partial}，待核实 {unknown}，首个关联进程 {blocker}");
			}
			_lastLog = Environment.TickCount64;
			_logged = result;
			_lastBlocker = blocker;
		}
		return result;
	}

	// 自下而上叠加。两边都必须已通过当前帧的可见性检查，中间夹有应用时由下层自己的可见块裁掉它。
	public GlassLayers? Layers(GlassSource source, nint fence, long frameTime, GlassLayers? previous)
	{
		// 设置组同样只合成通过排除和遮挡核验的下层，屏幕取景仍然排除完整的设置窗口组。
		if (!source.Monitor || _zones.Count < 2 || !Allows(fence, frameTime))
		{
			return null;
		}
		var front = _zones[fence];
		// 调整层级途中前景可能已经换位，背板还没跟上。只有同时位于前景和背板下面的分区才需要再合成。
		// 悬停展开的分区收起后先放下前景，背板随后才跟上，这期间下面的分区仍要透出，免得闪一下。
		int lens = _positions[fence];
		if (front.Backdrop != 0)
		{
			if (!_positions.TryGetValue(front.Backdrop, out int backdrop))
			{
				return null;
			}
			lens = Math.Max(lens, backdrop);
		}
		_slices.Clear();
		for (int i = _fronts.Count - 1; i >= front.Order; i--)
		{
			nint handle = _fronts[i];
			if (_positions[handle] <= lens || !_zones.TryGetValue(handle, out var lower) || !front.Area.IntersectsWith(lower.Area)
					|| !Allows(handle, frameTime) || handle == fence || front.Backdrop != 0 && front.Backdrop == lower.Backdrop)
			{
				continue;
			}
			// 前景纹理锚定下层可见块。上层平移只改变取样位置，不再每一帧撤下静止图标等待 WPF 重画。
			// 每个下层块只画一次。上层仍由 DrawVisible 和 liveClip 限制在当前允许的交集内。
			_uncovered.Clear();
			bool between = _floating.Width > 0 && _floatingAt >= lens && _floatingAt < _positions[handle];
			foreach (var area in lower.Tiles.Visible)
			{
				if (between && area.IntersectsWith(_floating))
				{
					GlassTiles.Split(area, _floating, _uncovered);
				}
				else
				{
					_uncovered.Add(area);
				}
			}
			foreach (var lowerArea in _uncovered)
			{
				foreach (var upperArea in front.Tiles.Visible)
				{
					if (!upperArea.IntersectsWith(lowerArea))
					{
						continue;
					}
					if (_slices.Count >= 32)
					{
						return null;
					}
					_slices.Add(new(handle, lowerArea, lower.Bounds));
					break;
				}
			}
		}
		if (_slices.Count == 0)
		{
			return null;
		}
		if (previous != null && ReferenceEquals(previous.Source, source) && previous.Fence == fence
				&& CollectionsMarshal.AsSpan(_slices).SequenceEqual(previous.Slices))
		{
			return previous;
		}
		return new GlassLayers(source, fence, _slices.ToArray());
	}

	public bool Allows(nint fence, long frameTime) =>
			_zones.TryGetValue(fence, out var zone) && !zone.Held && frameTime >= zone.ResumeAfter && zone.Tiles.Visible.Length != 0;

	// 提示窗显隐会让共享取景等待新版排除名单的首帧。短暂保留原地已显示的合成结果，不重新采样旧纹理。
	// 只忽略指针和动效的进度。窗口、可见区域、几何或材质变化，或无法核实遮挡时立即回退。
	internal bool CanKeepPresentation(GlassSource source, in GlassFrame previous, in GlassFrame next, long frameTime, long elapsedMs)
	{
		if (frameTime <= 0 || elapsedMs is < 0 or > 150 || previous.SuppressLive || next.SuppressLive || !Allows(next.Fence, frameTime))
		{
			return false;
		}
		// 已合成下层玻璃或图标的分区还要核对叠放方向和每块交集，避免短暂留下已移开的内容。
		// 下层画面是否重画过由 GlassStackPlan.Version 另行核对。
		if ((previous.Layers ?? previous.Overlay?.Layers) is { } layers && !ReferenceEquals(layers, Layers(source, next.Fence, frameTime, layers)))
		{
			return false;
		}
		return previous == (next with
		{
			Panels = previous.Panels,
			LiveAreas = Regions(next.Fence),
			Layers = previous.Layers,
			Below = previous.Below,
			PointerX = previous.PointerX, PointerY = previous.PointerY, Hover = previous.Hover, Motion = previous.Motion,
		});
	}
}

/// <summary>
/// 将取景区裁成不重叠的可见矩形。只保留几何信息，复杂度超过上限时保守地暂停本区。
/// 遮挡变化后，队列里的旧帧只能使用从当时到现在一直露出的交集。
/// </summary>
internal sealed class GlassTiles
{
	const int Limit = 12;
	readonly List<RECT> _parts = [];
	readonly List<(long Until, RECT[] Parts)> _history = [];
	readonly List<RECT> _scratch = [];
	RECT[] _last = [];
	public RECT[] Visible { get; private set; } = [];
	// 取景帧还落后于某次移动，部分范围要等之后的新帧才能显示。
	public bool Pending => _history.Count != 0;

	public void Begin(RECT area)
	{
		_parts.Clear();
		_parts.Add(area);
	}

	public void Hold()
	{
		_history.Clear();
		Visible = _last = [];
	}

	public bool Subtract(RECT cut)
	{
		for (int i = _parts.Count - 1; i >= 0; i--)
		{
			var a = _parts[i];
			if (!a.IntersectsWith(cut))
			{
				continue;
			}
			_parts.RemoveAt(i);
			Split(a, cut, _parts);
			if (_parts.Count > Limit)
			{
				_parts.Clear();
				return false;
			}
		}
		return _parts.Count > 0;
	}

	/// <summary>
	/// 从 a 里去掉相交的 cut，剩下的最多四块加进 parts。
	/// </summary>
	public static void Split(RECT a, RECT cut, List<RECT> parts)
	{
		int top = Math.Max(a.Top, cut.Top), bottom = Math.Min(a.Bottom, cut.Bottom);
		if (top > a.Top)
		{
			parts.Add(new(a.Left, a.Top, a.Right, top));
		}
		if (bottom < a.Bottom)
		{
			parts.Add(new(a.Left, bottom, a.Right, a.Bottom));
		}
		if (cut.Left > a.Left)
		{
			parts.Add(new(a.Left, top, cut.Left, bottom));
		}
		if (cut.Right < a.Right)
		{
			parts.Add(new(cut.Right, top, a.Right, bottom));
		}
	}

	static bool Same(List<RECT> parts, RECT[] snapshot) => MemoryMarshal.AsBytes(CollectionsMarshal.AsSpan(parts))
			.SequenceEqual(MemoryMarshal.AsBytes(snapshot.AsSpan()));

	public void Resolve(long now, long frameTime)
	{
		while (_history.Count != 0 && _history[0].Until <= frameTime)
		{
			_history.RemoveAt(0);
		}
		if (!Same(_parts, _last))
		{
			if (_last.Length != 0 && frameTime < now)
			{
				// 旧帧落后多次移动时压缩历史。上次可见块已经是此前各次范围的交集，仍需再与本次范围相交。
				if (_history.Count >= 4)
				{
					_history.Clear();
					_history.Add((now, Visible));
				}
				else
				{
					_history.Add((now, _last));
				}
			}
			_last = _parts.ToArray();
		}
		if (_history.Count == 0)
		{
			Visible = _last;
			return;
		}
		foreach (var prior in _history)
		{
			_scratch.Clear();
			foreach (var a in _parts)
			{
				foreach (var b in prior.Parts)
				{
					if (a.IntersectsWith(b))
					{
						if (_scratch.Count == Limit)
						{
							Visible = [];
							return;
						}
						_scratch.Add(new(Math.Max(a.Left, b.Left), Math.Max(a.Top, b.Top), Math.Min(a.Right, b.Right), Math.Min(a.Bottom, b.Bottom)));
					}
				}
			}
			_parts.Clear();
			_parts.AddRange(_scratch);
		}
		if (!Same(_parts, Visible))
		{
			Visible = _parts.ToArray();
		}
	}

	public void CopyAreas(List<RECT> destination) => destination.AddRange(_parts);
}
