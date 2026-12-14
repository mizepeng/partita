using System.Runtime.InteropServices;
using MyDesktop.Core;
using MyDesktop.Native;
using static MyDesktop.Native.NativeMethods;

namespace MyDesktop.Services;

internal enum GlassFeedStatus
{
	Off, Starting, Running, Occluded, Unavailable, Stopped, Paused,
}

/// <summary>
/// 由用户显式启动的单一取景范围。未获准或来源失效时撤掉纹理，绝不从窗口取景自动扩大到整屏。
/// </summary>
internal sealed class GlassLive : IDisposable
{
	readonly GlassDevice _device;
	readonly List<nint> _own = [];
	GlassDevice.Capture? _capture;
	long _started;
	long _lastCheck;
	GlassSource? _checkedSource;
	bool _live;
	public GlassFeedStatus Status { get; private set; }
	public GlassCaptureStage Stage { get; private set; }

	public GlassLive(GlassDevice device) => _device = device;

	public static List<GlassSource> Choices()
	{
		var result = new List<GlassSource>();
		foreach (var hwnd in WallpaperBlur.WallpaperWindows())
		{
			if (GetWindowThreadProcessId(hwnd, out uint process) != 0 && GetWindowRect(hwnd, out var r) && r.Width > 0 && r.Height > 0)
			{
				var root = GetAncestor(hwnd, GA_ROOT);
				if (root != 0 && process != Environment.ProcessId)
				{
					result.Add(new(hwnd, false, r.Left, r.Top, r.Width, r.Height, process, false) { Embedded = root != hwnd });
				}
			}
		}
		EnumDisplayMonitors(0, 0, (nint monitor, nint _, ref RECT r, nint _) =>
		{
			result.Add(new(monitor, true, r.Left, r.Top, r.Width, r.Height, 0, false));
			return true;
		}, 0);
		return result;
	}

	// 仅推荐与可见玻璃相交的壁纸窗口。显示器永远交给用户单独选择。
	internal static GlassSource? WallpaperFor(IEnumerable<GlassSource> choices, IEnumerable<RECT> zones)
	{
		GlassSource? best = null;
		long largest = 0;
		var bounds = zones.ToArray();
		foreach (var source in choices)
		{
			if (source.Monitor)
			{
				continue;
			}
			long area = 0;
			foreach (var r in bounds)
			{
				int width = Math.Min(source.Left + source.Width, r.Right) - Math.Max(source.Left, r.Left);
				int height = Math.Min(source.Top + source.Height, r.Bottom) - Math.Max(source.Top, r.Top);
				area += (long)Math.Max(0, width) * Math.Max(0, height);
			}
			if (area > largest)
			{
				best = source;
				largest = area;
			}
		}
		return best;
	}

	// 只有唯一相交的显示器可以作为确认对话框中的建议。跨屏来源由用户自己选定。
	internal static GlassSource? DisplayFor(GlassSource wallpaper, IEnumerable<GlassSource> choices)
	{
		if (wallpaper.Monitor)
		{
			return null;
		}
		var area = new RECT(wallpaper.Left, wallpaper.Top, wallpaper.Left + wallpaper.Width, wallpaper.Top + wallpaper.Height);
		GlassSource? match = null;
		foreach (var screen in choices)
		{
			if (!screen.Monitor || !area.IntersectsWith(new RECT(screen.Left, screen.Top, screen.Left + screen.Width, screen.Top + screen.Height)))
			{
				continue;
			}
			if (match != null)
			{
				return null;
			}
			match = screen;
		}
		return match;
	}

	bool CoversGlass(GlassSource source, IEnumerable<GlassFrame> frames, out bool inUse)
	{
		var area = new RECT(source.Left, source.Top, source.Left + source.Width, source.Top + source.Height);
		var regions = new List<RECT>();
		foreach (var f in frames)
		{
			var r = new RECT(f.Left, f.Top, f.Left + f.Width, f.Top + f.Height);
			if (area.IntersectsWith(r.Inflate(-(int)f.Margin)))
			{
				// 着色器将屏幕纹理钳制在此范围内，外投影只读内缘。
				regions.Add(r.Inflate(-(int)f.Margin));
			}
		}
		inUse = regions.Count != 0;
		if (!source.Monitor || !inUse)
		{
			return false;
		}
		bool blocked = false;
		_own.Clear();
		var shell = FindWindowEx(0, 0, "Progman", null);
		GetWindowThreadProcessId(shell, out uint explorer);
		bool enumerated = EnumWindows((hwnd, _) =>
		{
			if (GetWindowThreadProcessId(hwnd, out uint pid) == 0)
			{
				blocked = true;
				return false;
			}
			if (pid == Environment.ProcessId)
			{
				if (IsWindowVisible(hwnd))
				{
					_own.Add(hwnd);
				}
				return true;
			}
			if (!IsWindowVisible(hwnd) || IsIconic(hwnd) || pid == explorer && GetClassName(hwnd) is "Progman" or "WorkerW")
			{
				return true;
			}
			if (DwmGetWindowAttribute(hwnd, DWMWA_CLOAKED, out int cloaked, sizeof(int)) == 0 && cloaked != 0)
			{
				return true;
			}
			// 任务栏占屏幕保留区，同样不能用作采样来源。遮挡时暂停而不猜测窗口背后的图像。
			if (!GetWindowRect(hwnd, out var r) || r.Width > 0 && r.Height > 0 && area.IntersectsWith(r) && regions.Any(r.IntersectsWith))
			{
				blocked = true;
			}
			return true;
		}, 0);
		_own.Sort();
		return blocked || !enumerated || _own.Count == 0;
	}

	public bool Tick(GlassSource? source, IEnumerable<GlassFrame> frames, bool pause)
	{
		Stage = GlassCaptureStage.Source;
		long now = Environment.TickCount64;
		bool wasLive = _live;
		_live = false;
		if (source == null || pause || (_capture != null && !ReferenceEquals(_capture.Source, source)))
		{
			Dispose();
			Status = pause && source != null ? GlassFeedStatus.Paused : GlassFeedStatus.Off;
			if (source == null || pause)
			{
				return wasLive;
			}
		}
		if (!ReferenceEquals(_checkedSource, source) || now - _lastCheck >= 450)
		{
			_checkedSource = source;
			_lastCheck = now;
			if (!SessionState.Query().IsActiveAndUnlocked || !Choices().Contains(source with { Hdr = false }))
			{
				throw new InvalidOperationException("取景来源或桌面会话已变化");
			}
		}
		if (source.Embedded)
		{
			throw new InvalidOperationException("嵌入式壁纸不能直接作为独立窗口取景");
		}
		bool blocked = CoversGlass(source, frames, out bool visible);
		if (!visible || blocked)
		{
			Dispose();
			Status = blocked ? GlassFeedStatus.Occluded : GlassFeedStatus.Paused;
			return wasLive;
		}
		if (_capture == null)
		{
			_started = now;
			_capture = new GlassDevice.Capture(_device, source, _own.ToArray());
		}
		else if (source.Monitor)
		{
			bool ready = _capture.Ready;
			Stage = GlassCaptureStage.Exclusion;
			_capture.SetExclusions(_own.ToArray());
			if (ready && !_capture.Ready)
			{
				_started = now;
			}
		}
		Stage = _capture.Ready ? GlassCaptureStage.Frame : GlassCaptureStage.FirstFrame;
		bool fresh = _capture.Update();
		if (!_capture.Ready && now - _started > 5000)
		{
			throw new TimeoutException("没有收到有效的取景帧");
		}
		_live = _capture.Ready;
		Status = _live ? GlassFeedStatus.Running : GlassFeedStatus.Starting;
		return fresh || wasLive != _live;
	}

	public void Dispose()
	{
		// 遮挡解除后同一 HWND 可能已换了归属，重建时必须重新核对来源。
		_checkedSource = null;
		_capture?.Dispose();
		_capture = null;
		_live = false;
	}
}
