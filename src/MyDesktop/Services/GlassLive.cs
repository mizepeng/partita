using System.Runtime.InteropServices;
using MyDesktop.Core;
using MyDesktop.Native;
using static MyDesktop.Native.NativeMethods;

namespace MyDesktop.Services;

/// <summary>
/// 由用户显式启动的单一取景范围。未获准或来源失效时撤掉纹理，绝不从窗口取景自动扩大到整屏。
/// </summary>
internal sealed class GlassLive : IDisposable
{
	readonly GlassDevice _device;
	readonly GlassOcclusion _visibility = new(Log.Info);
	readonly List<nint> _exclusions = [];
	nint[] _unsupported = [];
	GlassDevice.Capture? _capture;
	long _started;
	long _lastCheck;
	GlassSource? _checkedSource;
	public GlassCoverage Coverage { get; private set; }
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

	bool SetExclusions()
	{
		var capture = _capture!;
		var own = CollectionsMarshal.AsSpan(_visibility.Own);
		var overlays = CollectionsMarshal.AsSpan(_visibility.Overlays);
		if (overlays.IsEmpty || overlays.SequenceEqual(_unsupported))
		{
			capture.SetExclusions(own);
			return overlays.IsEmpty;
		}

		// 有些系统只能排除本进程的窗口。额外覆盖层不可排除时，重新核实基础名单，
		// 并让与这些覆盖层相交的分区单独退回静态材质，不关闭其他分区共用的会话。
		_exclusions.Clear();
		_exclusions.AddRange(own);
		_exclusions.AddRange(overlays);
		try
		{
			capture.SetExclusions(CollectionsMarshal.AsSpan(_exclusions));
			_unsupported = [];
			return true;
		}
		catch (Exception ex) when (ex is not OutOfMemoryException)
		{
			_unsupported = overlays.ToArray();
			Log.Warn($"本次取景无法排除附加覆盖层，改为分区保护，返回值=0x{ex.HResult:X8}");
			capture.SetExclusions(own, force: true);
			return false;
		}
	}

	public bool Allows(in GlassFrame frame)
	{
		if (_capture is not { Ready: true } capture)
		{
			return false;
		}
		if (capture.Source.Monitor)
		{
			return _visibility.Allows(frame.Fence, capture.FrameTime);
		}
		return InSource(capture.Source, frame);
	}

	static bool InSource(GlassSource source, GlassFrame frame)
	{
		var area = new RECT(source.Left, source.Top, source.Left + source.Width, source.Top + source.Height);
		var r = new RECT(frame.Left, frame.Top, frame.Left + frame.Width, frame.Top + frame.Height);
		return area.IntersectsWith(r.Inflate(-(int)frame.Margin));
	}

	public bool Tick(GlassSource? source, IEnumerable<GlassFrame> frames, bool pause)
	{
		Stage = GlassCaptureStage.Source;
		long now = Environment.TickCount64;
		Coverage = default;
		if (!ReferenceEquals(_checkedSource, source) || pause || source == null)
		{
			Dispose();
			Status = pause && source != null ? GlassFeedStatus.Paused : GlassFeedStatus.Off;
			if (source == null || pause)
			{
				return false;
			}
		}
		bool checkedNow = _checkedSource == null || now - _lastCheck >= 450;
		if (checkedNow)
		{
			CheckSource(source, now);
		}

		if (source.Monitor)
		{
			_visibility.Scan(source, frames);
			if (_visibility.Overlays.Count == 0)
			{
				_unsupported = [];
			}
			bool rejected = _unsupported.Length != 0 && CollectionsMarshal.AsSpan(_visibility.Overlays).SequenceEqual(_unsupported);
			if (!_visibility.CanCapture(!rejected))
			{
				Coverage = _visibility.Finish(false, GlassOcclusion.Clock, 0);
				CloseSession();
				Status = Coverage.PausedStatus;
				return false;
			}
		}
		else if (!frames.Any(f => InSource(source, f)))
		{
			CloseSession();
			Status = GlassFeedStatus.Paused;
			return false;
		}

		// 用完成窗口检查后的时刻作为帧界限。新建会话的第一张合格画面也可直接使用。
		long checkedAt = GlassOcclusion.Clock;
		if (_capture == null)
		{
			// 全部被挡期间无需每帧枚举壁纸。重开会话前仍要防止原句柄已被其他窗口复用。
			if (!checkedNow)
			{
				CheckSource(source, now);
			}
			_started = now;
			_capture = new GlassDevice.Capture(_device, source, source.Monitor ? _visibility.Own.ToArray() : []);
		}
		bool excluded = false;
		if (source.Monitor)
		{
			bool ready = _capture.Ready;
			Stage = GlassCaptureStage.Exclusion;
			excluded = SetExclusions();
			if (!excluded && !_visibility.CanCapture(false))
			{
				Coverage = _visibility.Finish(false, GlassOcclusion.Clock, 0);
				CloseSession();
				Status = Coverage.PausedStatus;
				return false;
			}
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
		if (source.Monitor)
		{
			Coverage = _visibility.Finish(excluded, checkedAt, _capture.FrameTime);
		}
		Status = !_capture.Ready || source.Monitor && Coverage.Active == 0 ? GlassFeedStatus.Starting
				: Coverage.Active < Coverage.Total ? GlassFeedStatus.Partial : GlassFeedStatus.Running;
		return fresh;
	}

	void CheckSource(GlassSource source, long now)
	{
		if (!SessionState.Query().IsActiveAndUnlocked || source.Embedded || !Choices().Contains(source with { Hdr = false }))
		{
			throw new InvalidOperationException("取景来源或桌面会话已变化");
		}
		_checkedSource = source;
		_lastCheck = now;
	}

	void CloseSession()
	{
		_capture?.Dispose();
		_capture = null;
	}

	public void Dispose()
	{
		CloseSession();
		_checkedSource = null;
		_unsupported = [];
		_visibility.Reset();
		Coverage = default;
	}
}
