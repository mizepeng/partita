using System.Runtime.InteropServices;
using MyDesktop.Core;
using MyDesktop.Native;
using static MyDesktop.Native.NativeMethods;

namespace MyDesktop.Services;

internal interface IGlassDisplayFeed : IDisposable
{
	GlassCoverage Coverage { get; }
	GlassFeedStatus Status { get; }
	GlassCaptureStage Stage { get; }
	bool BorderRequired { get; }
	GlassImage? Image { get; }
	nint[] ContentWindows { set; }
	nint FloatingWindow { set; }
	// 渲染循环的帧间隔（毫秒），0 表示跟随刷新率。
	int FrameInterval { set; }
	void Prepare(GlassSource source);
	// moved：自上一轮以来分区布局或位置有变化。
	bool? Tick(GlassSource source, IEnumerable<GlassFrame> frames, Func<bool> layoutChanged, bool moved);
	GlassLayers? Layers(GlassSource source, nint fence, GlassLayers? previous);
	RECT[]? Regions(nint fence);
	bool Allows(in GlassFrame frame);
	bool CanKeepPresentation(in GlassFrame previous, in GlassFrame next);
}

/// <summary>
/// 每个实例对应一台显示器，各自管理帧池、遮挡、排除列表和首帧时限。
/// </summary>
internal sealed class GlassLive : IGlassDisplayFeed
{
	readonly GlassDevice _device;
	readonly GlassOcclusion _visibility = new(Log.Info);
	readonly List<nint> _exclusions = [];
	nint[] _unsupported = [];
	bool _visibleOnly;
	GlassDevice.Capture? _capture;
	GlassDevice.Capture? _warm;
	public GlassImage? Image => _capture is { Ready: true } capture ? capture.Image : null;
	long _started;
	long _beforeExclusionChange;
	long _lastCheck;
	long _lastScan;
	// 上一轮完整检查后各分区都已核实（没有待核实的分区），画面静止时可以沿用这次结果。
	bool _settled;
	GlassSource? _checkedSource;
	public GlassCoverage Coverage { get; private set; }
	public GlassFeedStatus Status { get; private set; }
	public GlassCaptureStage Stage { get; private set; }
	public bool BorderRequired => _capture is { Borderless: false };

	public GlassStartupTrace? Startup { get; init; }

	public GlassLive(GlassDevice device) => _device = device;

	public void Prepare(GlassSource source)
	{
		if (_warm == null)
		{
			CheckSource(source, Environment.TickCount64);
			_warm = new GlassDevice.Capture(_device, source, [], prepareOnly: true);
		}
	}

	GlassDevice.Capture Open(GlassSource source, List<nint> windows)
	{
		if (_warm is { } warm)
		{
			_warm = null;
			try
			{
				Stage = GlassCaptureStage.Exclusion;
				warm.SetExclusions(CollectionsMarshal.AsSpan(windows));
				Stage = GlassCaptureStage.Start;
				warm.Start();
				Startup?.Opened(source);
				return warm;
			}
			catch (Exception ex) when (ex is not OutOfMemoryException)
			{
				warm.Dispose();
				Log.Warn($"取景预热资源失效，重新建立当前显示器的会话，返回值=0x{ex.HResult:X8}");
			}
		}
		Stage = GlassCaptureStage.Source;
		var session = new GlassDevice.Capture(_device, source, windows.ToArray());
		Startup?.Opened(source);
		return session;
	}

	public static List<GlassSource> Choices()
	{
		var result = new List<GlassSource>();
		EnumDisplayMonitors(0, 0, (nint monitor, nint _, ref RECT r, nint _) =>
		{
			result.Add(new(monitor, true, r.Left, r.Top, r.Width, r.Height, 0, false));
			return true;
		}, 0);
		return result;
	}

	bool PrepareDisplay(GlassSource source)
	{
		var own = _visibleOnly ? _visibility.Visible : _visibility.Own;
		try
		{
			_capture ??= Open(source, own);
			Stage = GlassCaptureStage.Exclusion;
			return SetExclusions(CollectionsMarshal.AsSpan(own));
		}
		catch (Exception ex) when (ex is not OutOfMemoryException && !_visibleOnly && own.Count > _visibility.Visible.Count
				&& (ex.Data[nameof(GlassCaptureStage)] is GlassCaptureStage.Exclusion || Stage == GlassCaptureStage.Exclusion))
		{
			// 系统拒绝隐藏窗口时仍须完整验证可见窗口。仅本次授权降级，不扩大取景范围。
			_visibleOnly = true;
			Log.Warn($"取景无法预先排除隐藏标签，改为排除全部可见窗口，返回值=0x{ex.HResult:X8}");
			bool recheck = _capture != null;
			_capture ??= Open(source, _visibility.Visible);
			return SetExclusions(CollectionsMarshal.AsSpan(_visibility.Visible), force: recheck);
		}
	}

	bool SetExclusions(ReadOnlySpan<nint> own, bool force = false)
	{
		var capture = _capture!;
		var overlays = CollectionsMarshal.AsSpan(_visibility.Overlays);
		if (overlays.IsEmpty || overlays.SequenceEqual(_unsupported))
		{
			capture.SetExclusions(own, force);
			return overlays.IsEmpty;
		}

		// 有些系统只能排除本进程的窗口。额外覆盖层不可排除时，重新核实基础名单，
		// 并让与这些覆盖层相交的分区单独退回静态材质，不关闭其他分区共用的会话。
		_exclusions.Clear();
		_exclusions.AddRange(own);
		_exclusions.AddRange(overlays);
		try
		{
			capture.SetExclusions(CollectionsMarshal.AsSpan(_exclusions), force);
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

	public nint[] ContentWindows { set => _visibility.ContentWindows = value; }

	public nint FloatingWindow { set => _visibility.FloatingWindow = value; }

	public int FrameInterval { private get; set; }

	public GlassLayers? Layers(GlassSource source, nint fence, GlassLayers? previous) =>
			_capture is { Ready: true } capture ? _visibility.Layers(source, fence, capture.FrameTime, previous) : null;

	public RECT[]? Regions(nint fence) => _visibility.Regions(fence);

	public bool Allows(in GlassFrame frame) =>
			_capture is { Ready: true } capture && _visibility.Allows(frame.Fence, capture.FrameTime);

	public bool CanKeepPresentation(in GlassFrame previous, in GlassFrame next)
	{
		if (_capture is not { Ready: false } capture || _checkedSource == null || previous.Panels == null)
		{
			return false;
		}
		foreach (var panel in previous.Panels)
		{
			if (ReferenceEquals(panel.Image, capture.Image))
			{
				// 在同一个会话内逐屏核对旧画面的可见范围。不能用相同分辨率的新显示器替代原屏。
				return _visibility.CanKeepPresentation(_checkedSource, previous with { LiveAreas = panel.Areas }, next,
						_beforeExclusionChange, Environment.TickCount64 - _started);
			}
		}
		return false;
	}

	public bool? Tick(GlassSource source, IEnumerable<GlassFrame> frames, Func<bool> layoutChanged, bool moved)
	{
		Stage = GlassCaptureStage.Source;
		long now = Environment.TickCount64;
		if (_checkedSource != null && !ReferenceEquals(_checkedSource, source))
		{
			Dispose();
		}
		bool checkedNow = _checkedSource == null || now - _lastCheck >= 450;
		if (checkedNow)
		{
			CheckSource(source, now);
		}
		// 画面静止时不逐帧遍历窗口。其他应用的窗口移动、显隐都会改变画面；本程序和覆盖窗口不进画面，单独核对；
		// 分区移动会改布局版本。都已核实、都没变、也没有与分区相关的新帧时沿用上次的检查结果。至少每 250 毫秒仍完整检查一次。
		if (!moved && _settled && _capture is { Ready: true } live && now - _lastScan < 250 && _visibility.Unchanged())
		{
			Stage = GlassCaptureStage.Frame;
			if (!live.HasNews(_visibility.Areas))
			{
				return false;
			}
		}
		_settled = false;
		_lastScan = now;
		Coverage = default;

		_visibility.Scan(source, frames);
		// 窗口遍历横跨了标签交接，旧句柄可能已隐藏。用最新布局重查，避免误停或提交未经核验的帧。
		if (layoutChanged())
		{
			return null;
		}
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

		// 用完成窗口检查后的时刻作为帧界限。新建会话的第一张合格画面也可直接使用。
		long checkedAt = GlassOcclusion.Clock;
		if (_capture == null)
		{
			// 重新开启前复核显示器及其物理范围，不能仅依赖上一次的句柄。
			if (!checkedNow)
			{
				CheckSource(source, now);
			}
			_started = now;
		}
		long frameTime = _capture?.FrameTime ?? 0;
		bool excluded = PrepareDisplay(source);
		if (!excluded && !_visibility.CanCapture(false))
		{
			Coverage = _visibility.Finish(false, GlassOcclusion.Clock, 0);
			CloseSession();
			Status = Coverage.PausedStatus;
			return false;
		}
		if (frameTime > 0 && !_capture!.Ready)
		{
			// 排除名单已核实，但新版本首帧尚未到达。只记下旧帧时间，连续变更不能续期。
			_beforeExclusionChange = frameTime;
			_started = now;
		}
		Stage = _capture!.Ready ? GlassCaptureStage.Frame : GlassCaptureStage.FirstFrame;
		// 出帧间隔略短于渲染间隔：高刷新率屏上系统按整数个刷新周期出帧，取等长间隔反而会低于设定帧率。
		_capture.LimitRate(FrameInterval * 3 / 4);
		bool fresh = _capture.Update(_visibility.Copies(excluded));
		if (!_capture.Ready && now - _started > 5000)
		{
			throw new TimeoutException("没有收到有效的取景帧");
		}
		Coverage = _visibility.Finish(excluded, checkedAt, _capture.FrameTime);
		Status = !_capture.Ready || Coverage.Active == 0 ? GlassFeedStatus.Starting
				: Coverage.Active < Coverage.Total || Coverage.Partial > 0 ? GlassFeedStatus.Partial : GlassFeedStatus.Running;
		// 有待核实、等新帧的分区或范围时继续逐帧检查，让任何新帧都能尽快放行它们。
		_settled = _capture.Ready && Coverage.Unknown == 0 && Coverage.Waiting == 0 && !_visibility.Pending();
		return fresh;
	}

	void CheckSource(GlassSource source, long now)
	{
		if (!source.Monitor || !SessionState.Query().IsActiveAndUnlocked || !Choices().Contains(source.ForLookup()))
		{
			throw new InvalidOperationException("取景来源或桌面会话已变化");
		}
		_checkedSource = source;
		_lastCheck = now;
	}

	void CloseSession()
	{
		_settled = false;
		_warm?.Dispose();
		_warm = null;
		_beforeExclusionChange = 0;
		_capture?.Dispose();
		_capture = null;
	}

	public void Dispose()
	{
		CloseSession();
		_checkedSource = null;
		_visibleOnly = false;
		_unsupported = [];
		_visibility.Reset();
		Status = GlassFeedStatus.Off;
		Coverage = default;
	}
}
