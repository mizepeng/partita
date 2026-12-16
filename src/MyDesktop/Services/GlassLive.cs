using System.Runtime.InteropServices;
using MyDesktop.Core;
using MyDesktop.Native;
using static MyDesktop.Native.NativeMethods;

namespace MyDesktop.Services;

/// <summary>
/// 只接受当前所选的单台显示器。未获准或显示器失效时撤掉纹理。
/// </summary>
internal sealed class GlassLive : IDisposable
{
	readonly GlassDevice _device;
	readonly GlassOcclusion _visibility = new(Log.Info);
	readonly List<nint> _exclusions = [];
	nint[] _unsupported = [];
	bool _visibleOnly;
	GlassDevice.Capture? _capture;
	long _started;
	long _beforeExclusionChange;
	long _lastCheck;
	GlassSource? _checkedSource;
	public GlassCoverage Coverage { get; private set; }
	public GlassFeedStatus Status { get; private set; }
	public GlassCaptureStage Stage { get; private set; }
	public bool BorderRequired => _capture is { Borderless: false };

	public GlassLive(GlassDevice device) => _device = device;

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

	// 自动取景只从显示器中按可见分区覆盖面积选择。
	internal static GlassSource? ScreenFor(IEnumerable<GlassSource> choices, IEnumerable<RECT> zones) =>
			GlassSource.BestSource(choices, zones, true);

	bool PrepareDisplay(GlassSource source)
	{
		var own = _visibleOnly ? _visibility.Visible : _visibility.Own;
		try
		{
			_capture ??= new GlassDevice.Capture(_device, source, own.ToArray());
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
			_capture ??= new GlassDevice.Capture(_device, source, _visibility.Visible.ToArray());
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

	public GlassLayers? Layers(GlassSource source, nint fence, GlassLayers? previous) =>
			_capture is { Ready: true } capture ? _visibility.Layers(source, fence, capture.FrameTime, previous) : null;

	public RECT[]? Regions(nint fence) => _visibility.Regions(fence);

	public bool Allows(in GlassFrame frame) =>
			_capture is { Ready: true } capture && _visibility.Allows(frame.Fence, capture.FrameTime);

	public bool CanKeepPresentation(in GlassFrame previous, in GlassFrame next) =>
			_capture is { Ready: false } && _checkedSource is { } source
			&& _visibility.CanKeepPresentation(source, previous, next, _beforeExclusionChange, Environment.TickCount64 - _started);

	public bool? Tick(GlassSource? source, IEnumerable<GlassFrame> frames, bool pause, Func<bool> layoutChanged)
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
		bool fresh = _capture.Update(_visibility.Copies(excluded));
		if (!_capture.Ready && now - _started > 5000)
		{
			throw new TimeoutException("没有收到有效的取景帧");
		}
		Coverage = _visibility.Finish(excluded, checkedAt, _capture.FrameTime);
		Status = !_capture.Ready || Coverage.Active == 0 ? GlassFeedStatus.Starting
				: Coverage.Active < Coverage.Total || Coverage.Partial > 0 ? GlassFeedStatus.Partial : GlassFeedStatus.Running;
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
		Coverage = default;
	}
}
