using System.Diagnostics;
using System.Windows;
using System.Windows.Interop;
using System.Windows.Threading;
using MyDesktop.Core;
using MyDesktop.Native;
using MyDesktop.Models;
using MyDesktop.Views;

namespace MyDesktop.Services;

/// <summary>
/// 界面线程只提交最新状态。一个后台线程串行使用立即上下文，空闲时阻塞，最后一个使用者离开后释放设备并退出。
/// </summary>
internal sealed class GlassRenderer
{
	readonly Dictionary<GlassBackdrop, GlassFrame> _frames = [];
	readonly Lock _gate = new();
	int _layoutVersion;
	nint[] _contentWindows = [];

	AutoResetEvent? _signal;
	readonly Dispatcher _dispatcher = Dispatcher.CurrentDispatcher;
	GlassSource? _source;
	GlassFeedStatus _status;
	GlassCoverage _coverage;
	bool _borderRequired;
	int _consentVersion;
	bool _pending;
	public event Action? StatusChanged;
	public event Action? ZonesChanged;

	// 只统计已经提交的实景分区。排除投影、液桥、删除动画和正在预热的隐藏标签。
	public RECT[] VisibleAreas()
	{
		lock (_gate)
		{
			return _frames.Values.Where(f => f.Fence != 0)
					.Select(f => new RECT(f.Left, f.Top, f.Left + f.Width, f.Top + f.Height).Inflate(-(int)f.Margin))
					.Where(r => r.Width > 0 && r.Height > 0).ToArray();
		}
	}

	Failure? _failure;
	internal sealed record Failure(GlassCaptureStage Stage, int Code);
	public Failure? CaptureFailure
	{
		get { lock (_gate) { return _failure; } }
	}

	[System.Runtime.InteropServices.StructLayout(System.Runtime.InteropServices.LayoutKind.Sequential)]
	struct PowerStatus
	{
		public byte Line, Battery, Percentage, Saver;
		public int Life, FullLife;
	}

	[System.Runtime.InteropServices.DllImport("kernel32.dll")]
	static extern bool GetSystemPowerStatus(out PowerStatus status);

	long _presents;
	internal long Presents => Interlocked.Read(ref _presents);

	public GlassSource? Source
	{
		get { lock (_gate) { return _source; } }
	}

	public GlassFeedStatus Status
	{
		get { lock (_gate) { return _status; } }
	}

	public (GlassFeedStatus Status, GlassCoverage Coverage, bool BorderRequired) Progress
	{
		get { lock (_gate) { return (_status, _coverage, _borderRequired); } }
	}

	void SetStatus(GlassFeedStatus status, GlassCoverage coverage = default, bool borderRequired = false, bool notify = false)
	{
		if (notify || _status != status || _coverage != coverage || _borderRequired != borderRequired)
		{
			_status = status;
			_coverage = coverage;
			_borderRequired = borderRequired;
			_dispatcher.BeginInvoke(() => StatusChanged?.Invoke());
		}
	}

	// 等待系统权限框期间若停止、锁屏或重新选源，迟到的授权结果不能再次启动取景。
	public bool Pending
	{
		get { lock (_gate) { return _pending; } }
	}

	public int BeginConsent()
	{
		lock (_gate)
		{
			_pending = true;
			_dispatcher.BeginInvoke(() => StatusChanged?.Invoke());
			return ++_consentVersion;
		}
	}

	public bool ConsentCurrent(int version)
	{
		lock (_gate) { return _pending && version == _consentVersion; }
	}

	public void EndConsent(int? version = null)
	{
		lock (_gate)
		{
			if (_pending && (version == null || version == _consentVersion))
			{
				_pending = false;
				_dispatcher.BeginInvoke(() => StatusChanged?.Invoke());
			}
		}
	}

	public void TrackSettings(Window window)
	{
		nint handle = 0;
		window.SourceInitialized += (_, _) =>
		{
			handle = new WindowInteropHelper(window).Handle;
			SetContentWindow(handle, true);
		};
		window.Closed += (_, _) => SetContentWindow(handle, false);
	}

	// 仅登记不依赖取景的界面。渲染线程只读已发布的名单，不跨线程访问 WPF 窗口。
	public void SetContentWindow(nint handle, bool include)
	{
		lock (_gate)
		{
			if (handle == 0 || _contentWindows.Contains(handle) == include)
			{
				return;
			}
			_contentWindows = include ? [.. _contentWindows, handle] : _contentWindows.Where(w => w != handle).ToArray();
			Interlocked.Increment(ref _layoutVersion);
			_signal?.Set();
		}
	}

	public void Select(GlassSource? source, int? consent = null, bool allowPreview = false)
	{
		lock (_gate)
		{
			if (consent is int version && !ConsentCurrent(version))
			{
				return;
			}
			EndConsent();
			_failure = null;
			if (source != null && _frames.Count == 0)
			{
				// 没有可见玻璃分区时只保留本次明确确认的显示器，不启动后台采集。
				bool ready = allowPreview && source.Monitor && source.Borderless;
				_source = ready ? source : null;
				SetStatus(ready ? GlassFeedStatus.PreviewReady : GlassFeedStatus.Unavailable);
				return;
			}
			_source = source;
			// 未开始取景时也可能切换了自动偏好，所有打开的设置页都要同步。
			SetStatus(source == null ? GlassFeedStatus.Off : GlassFeedStatus.Starting, notify: true);
			_signal?.Set();
		}
	}

	public void Stop()
	{
		lock (_gate)
		{
			EndConsent();
			if (_source != null)
			{
				_source = null;
				SetStatus(GlassFeedStatus.Stopped);
				_signal?.Set();
			}
		}
	}

	void Start()
	{
		_signal = new AutoResetEvent(true);
		new Thread(Render) { IsBackground = true, Name = "LiquidGlass" }.Start();
	}

	public void Submit(GlassBackdrop window, GlassFrame frame)
	{
		lock (_gate)
		{
			if (_frames.TryGetValue(window, out var previous) && previous == frame)
			{
				return;
			}
			if (previous.Fence != frame.Fence || previous.TabWindows != frame.TabWindows || previous.PreviewBase != frame.PreviewBase
					|| frame.PreviewBase != 0 && (previous.Left != frame.Left || previous.Top != frame.Top || previous.Width != frame.Width || previous.Height != frame.Height))
			{
				Interlocked.Increment(ref _layoutVersion);
			}
			_frames[window] = frame;
			if (previous.Fence != frame.Fence)
			{
				ZonesChanged?.Invoke();
			}
			if (_signal == null)
			{
				Start();
			}
			else
			{
				_signal.Set();
			}
		}
	}

	public void Remove(GlassBackdrop window)
	{
		lock (_gate)
		{
			if (_frames.Remove(window) && _signal != null)
			{
				ZonesChanged?.Invoke();
				Interlocked.Increment(ref _layoutVersion);
				_signal.Set();
			}
		}
	}

	void Render()
	{
		var surfaces = new Dictionary<GlassBackdrop, (GlassDevice.Surface Surface, GlassFrame Frame)>();
		var snapshot = new Dictionary<GlassBackdrop, GlassFrame>();
		var used = new HashSet<GlassImage>(ReferenceEqualityComparer.Instance);
		GlassDevice? gpu = null;
		GlassLive? feed = null;
		int delay = Timeout.Infinite;
		long last = 0;
		long powerCheck = 0;
		bool saving = false;
		bool invalidate = false;
		int snapshotVersion = 0;
		bool deferCapture = false;
		Func<bool> layoutChanged = () => snapshotVersion != Volatile.Read(ref _layoutVersion) || deferCapture != FlyingIcon.DeferCapture;
		try
		{
			while (true)
			{
				_signal!.WaitOne(delay);
				GlassQuality? performance;
				bool fullscreen;
				lock (_gate)
				{
					if (_frames.Count == 0)
					{
						return;
					}
					performance = _frames.First().Value.Quality;
					fullscreen = _frames.Values.All(v => v.Motion.State.Z != 0);
				}
				gpu ??= new GlassDevice();
				feed ??= new GlassLive(gpu);
				if (Environment.TickCount64 >= powerCheck)
				{
					saving = GetSystemPowerStatus(out var power) && power.Saver != 0;
					powerCheck = Environment.TickCount64 + 2000;
				}
				bool pause = fullscreen && performance?.Fullscreen == 2 || saving && performance?.Saver == 2;
				int fps = performance?.Fps ?? 60;
				if (fullscreen && performance?.Fullscreen == 1 || saving && performance?.Saver == 1)
				{
					fps = 15;
				}
				double interval = fps == 0 ? 0 : 1000.0 / fps;
				if (fps == 0 && !pause && NativeMethods.DwmFlush() < 0)
				{
					interval = 16;
				}
				if (last != 0 && Stopwatch.GetElapsedTime(last).TotalMilliseconds < interval)
				{
					Thread.Sleep(Math.Max(0, (int)(interval - Stopwatch.GetElapsedTime(last).TotalMilliseconds)));
				}
				last = Stopwatch.GetTimestamp();
				// 等待刷新期间分区可能已移动。临绘制时再取最新的坐标和授权状态，避免落后一帧。
				GlassSource? source;
				snapshot.Clear();
				lock (_gate)
				{
					if (_frames.Count == 0)
					{
						return;
					}
					source = _source;
					snapshotVersion = _layoutVersion;
					feed.ContentWindows = _contentWindows;
					foreach (var entry in _frames)
					{
						snapshot.Add(entry.Key, entry.Value);
					}
				}
				foreach (var (window, previous) in surfaces)
				{
					if (!snapshot.ContainsKey(window))
					{
						previous.Surface.Dispose();
						surfaces.Remove(window);
					}
				}
				bool fresh;
				try
				{
					// 整理、删除或设备失败转到分层窗口时，同样避免把临时图标批量交给取景会话。
					deferCapture = FlyingIcon.DeferCapture;
					var update = feed.Tick(source, snapshot.Values, pause || deferCapture, layoutChanged);
					if (!update.HasValue)
					{
						delay = 0;
						continue;
					}
					fresh = update.Value;
					lock (_gate)
					{
						if (!ReferenceEquals(_source, source))
						{
							// 下次循环由 Tick 清理旧会话，强制覆盖未刷新的表面。
							invalidate = true;
							continue;
						}
						if (source != null)
						{
							SetStatus(feed.Status, feed.Coverage, feed.BorderRequired);
						}
					}
				}
				catch (Exception ex)
				{
					feed.Dispose();
					var stage = ex.Data[nameof(GlassCaptureStage)] is GlassCaptureStage step ? step : feed.Stage;
					string kind = source is { Monitor: true } ? "显示器" : "窗口";
					Log.Warn($"实时取景已停止，来源={kind}，阶段={stage}，返回值=0x{ex.HResult:X8}，尺寸={source?.Width}×{source?.Height}，HDR={source?.Hdr}", ex);
					lock (_gate)
					{
						if (ReferenceEquals(_source, source))
						{
							_failure = new Failure(stage, ex.HResult);
							_source = null;
							SetStatus(GlassFeedStatus.Unavailable);
						}
					}
					source = null;
					fresh = true;
				}
				delay = source == null ? Timeout.Infinite : feed.Status is GlassFeedStatus.Occluded or GlassFeedStatus.Checking or GlassFeedStatus.Paused ? 220 : (int)interval;
				fresh |= invalidate;
				invalidate = false;
				used.Clear();
				long renderTime = Stopwatch.GetTimestamp();
				foreach (var (window, requested) in snapshot)
				{
					if (!ReferenceEquals(Source, source))
					{
						invalidate = true;
						break;
					}
					if (window.Closed)
					{
						continue;
					}
					try
					{
						// 使用权也是表面状态的一部分。即使取景没有新帧，被挡的分区也必须立刻撤掉旧图。
						bool allowed = feed.Allows(requested);
						var frame = requested.Resolve(renderTime, out bool running);
						bool suspend = pause || frame.Motion.State.Z != 0 && frame.Quality?.Fullscreen == 2;
						used.UnionWith(frame.Screens);
						if (!fresh && !allowed && !suspend && surfaces.TryGetValue(window, out var shown) && feed.CanKeepPresentation(shown.Frame, frame))
						{
							if (shown.Frame.Overlay != null)
							{
								used.Add(shown.Frame.Overlay.Image);
							}
							continue;
						}
						var layers = allowed && source is { Monitor: true } ? feed.Layers(source, requested.Fence, window.Layers) : null;
						window.Layers = layers;
						var overlay = layers != null && ReferenceEquals(requested.Overlay?.Layers, layers) ? requested.Overlay : null;
						if (overlay != null)
						{
							used.Add(overlay.Image);
						}
						frame = frame with
						{
							SuppressLive = !allowed,
							Overlay = overlay,
							LiveAreas = allowed ? feed.Regions(requested.Fence) : null,
						};
						bool update = fresh && !frame.SuppressLive;
						if (running && !suspend)
						{
							// 下一帧由合成时钟或下轮限帧控制，不等待界面线程唤醒。
							delay = 0;
						}
						if (!update && suspend
								&& surfaces.TryGetValue(window, out var frozen)
								&& (frozen.Frame with { PointerX = frame.PointerX, PointerY = frame.PointerY, Hover = frame.Hover, Motion = frame.Motion }) == frame)
						{
							continue;
						}
						if (surfaces.TryGetValue(window, out var previous))
						{
							if (update || previous.Frame != frame)
							{
								previous.Surface.Present(frame);
								window.RecordPresentation(frame);
								Interlocked.Increment(ref _presents);
								surfaces[window] = (previous.Surface, frame);
							}
						}
						else
						{
							surfaces.Add(window, (new GlassDevice.Surface(gpu, window.Handle, frame), frame));
							window.RecordPresentation(frame);
							Interlocked.Increment(ref _presents);
						}
					}
					catch (Exception) when (window.Closed)
					{
						// 销毁 HWND 与合成目标创建可能交错，不让已关闭窗口带着其他分区一起降级。
					}
				}
				gpu.RetainTextures(used);
			}
		}
		catch (Exception ex)
		{
			Log.Warn("液态玻璃设备或合成窗口不可用，本次改用毛玻璃", ex);
			lock (_gate)
			{
				foreach (var window in _frames.Keys)
				{
					window.RenderFailed();
				}
				_frames.Clear();
			}
		}
		finally
		{
			foreach (var entry in surfaces.Values)
			{
				entry.Surface.Dispose();
			}
			feed?.Dispose();
			gpu?.Dispose();
			// 释放资源时可能已有新窗口入队，交接期间不能同时操作同一 HWND。
			lock (_gate)
			{
				if (_frames.Count == 0)
				{
					EndConsent();
					if (_source != null && _status != GlassFeedStatus.PreviewReady)
					{
						_source = null;
						SetStatus(GlassFeedStatus.Stopped);
					}
				}
				_signal?.Dispose();
				_signal = null;
				if (_frames.Count != 0)
				{
					Start();
				}
			}
		}
	}
}
