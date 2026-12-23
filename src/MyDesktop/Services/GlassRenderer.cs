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
	int _boundsVersion;
	nint[] _contentWindows = [];
	nint _floatingWindow;

	AutoResetEvent? _signal;
	readonly Dispatcher _dispatcher = Dispatcher.CurrentDispatcher;
	GlassSource[] _sources = [];
	// 最后一个玻璃分区隐藏后记下的完整选屏，下一个分区显示时恢复。
	GlassSource[]? _parked;
	GlassDisplayState[] _displays = [];
	bool _allowPreview;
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

	// 只有分区渲染器记录启动取景，独立文件预览不参与。
	public GlassStartupTrace? Startup { get; init; }

	long _presents;
	internal long Presents => Interlocked.Read(ref _presents);

	public GlassSource[] Sources
	{
		get { lock (_gate) { return _sources; } }
	}

	public GlassDisplayState[] Displays
	{
		get { lock (_gate) { return _displays; } }
	}

	public GlassSource? Source => Sources.FirstOrDefault();

	public bool Covers(RECT bounds)
	{
		foreach (var source in Sources)
		{
			if (source.Monitor && bounds.IntersectsWith(source.Bounds))
			{
				return true;
			}
		}
		return false;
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

	/// <summary>
	/// 登记速览的搜索框，见 <see cref="GlassOcclusion.FloatingWindow"/>。关闭时传 0。
	/// </summary>
	public void SetFloatingWindow(nint handle)
	{
		lock (_gate)
		{
			if (_floatingWindow == handle)
			{
				return;
			}
			_floatingWindow = handle;
			Interlocked.Increment(ref _layoutVersion);
			_signal?.Set();
		}
	}

	public void Select(GlassSource? source, int? consent = null, bool allowPreview = false) =>
			SelectDisplays(source == null ? [] : [source], consent, allowPreview);

	// 对象引用标识同一段连续的取景许可。渲染线程只消费最后一份快照，可能看不到中间的停止或拔屏。
	// 即使同一显示器以完全相同的参数再次加入，也不能继续使用撤销前的帧、预热池或可见性历史。
	internal static GlassSource[] RenewSources(GlassSource[] previous, GlassSource[] requested, GlassSource[]? previousParents = null)
	{
		return requested.Select(source =>
		{
			if (previousParents != null)
			{
				// 预览独立核验无边框，且上游对应显示器的许可也必须连续。
				var strict = source with { RequireBorderless = true };
				return previousParents.Contains(source, ReferenceEqualityComparer.Instance)
						? previous.FirstOrDefault(old => old == strict) ?? strict : strict;
			}
			return previous.FirstOrDefault(old => old == source) ?? source with { };
		}).ToArray();
	}

	public void SelectDisplays(GlassSource[] sources, int? consent = null, bool allowPreview = false, GlassSource[]? previousParents = null)
	{
		lock (_gate)
		{
			if (consent is int version && !ConsentCurrent(version))
			{
				return;
			}
			EndConsent();
			_parked = null;
			_failure = null;
			_displays = [];
			_allowPreview = allowPreview;
			bool standby = sources.Length != 0 && _frames.Count == 0;
			var eligible = standby ? sources.Where(s => allowPreview && s.Monitor && s.Borderless).ToArray() : sources;
			_sources = RenewSources(_sources, eligible, previousParents);
			Interlocked.Increment(ref _layoutVersion);
			SetStatus(standby ? _sources.Length > 0 ? GlassFeedStatus.PreviewReady : GlassFeedStatus.Unavailable
					: sources.Length == 0 ? GlassFeedStatus.Off : GlassFeedStatus.Starting, notify: true);
			_signal?.Set();
		}
	}

	public void Stop()
	{
		lock (_gate)
		{
			EndConsent();
			if (_parked != null)
			{
				_parked = null;
				SetStatus(GlassFeedStatus.Stopped);
			}
			if (_sources.Length != 0)
			{
				_sources = [];
				_displays = [];
				_failure = null;
				Interlocked.Increment(ref _layoutVersion);
				SetStatus(GlassFeedStatus.Stopped);
				_signal?.Set();
			}
		}
	}

	// 有分区压在其他玻璃上面。渲染线程写入，下层淡入淡出时据此决定要不要唤醒渲染。
	volatile bool _stacked;

	// 背板窗口的整体透明度由系统合成，下层自己不必重画。只有上层正透出它时才需要跟着重画上层。
	public void OpacityChanged()
	{
		if (_stacked)
		{
			lock (_gate)
			{
				_signal?.Set();
			}
		}
	}

	// 隔离测试注入合成画面用，正式运行始终使用屏幕取景。
	internal Func<GlassDevice, GlassDisplaySet>? CreateFeed { get; init; }
	internal Action<GlassBackdrop, GlassDevice.Surface, GlassFrame>? Presented { get; init; }

	internal PreviewDevicePool? PreviewDevices { get; init; }
	bool _endPreviewSession;

	void Start()
	{
		_signal = new AutoResetEvent(true);
		if (PreviewDevices != null)
		{
			PreviewDevices.Start(RenderSession);
			return;
		}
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
			// 移动要打断各屏的降频等待，但不能让持续拖动的分区因下一次移动而永远丢帧。
			bool moved = previous.Left != frame.Left || previous.Top != frame.Top || previous.Width != frame.Width
					|| previous.Height != frame.Height || previous.Margin != frame.Margin;
			if (moved)
			{
				_boundsVersion++;
			}
			if (previous.Fence != frame.Fence || previous.TabWindows != frame.TabWindows || previous.PreviewBase != frame.PreviewBase
					|| frame.PreviewBase != 0 && moved)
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
				Resume();
				Start();
			}
			else
			{
				_signal.Set();
			}
		}
	}

	// 恢复最后一个玻璃分区隐藏前的选屏。期间拔掉的显示器不再使用，手动选屏不替换为其他显示器。
	void Resume()
	{
		if (_parked is not { } parked)
		{
			return;
		}
		_parked = null;
		var displays = GlassLive.Choices();
		var kept = parked.Where(s => displays.Contains(s.ForLookup())).ToArray();
		if (kept.Length == 0)
		{
			SetStatus(GlassFeedStatus.Stopped);
			return;
		}
		_sources = kept;
		_displays = [];
		_failure = null;
		Interlocked.Increment(ref _layoutVersion);
		SetStatus(GlassFeedStatus.Starting, notify: true);
	}

	public void Remove(GlassBackdrop window)
	{
		lock (_gate)
		{
			if (_frames.Remove(window) && _signal != null)
			{
				// 立即开关隐私模式时，新背景可能赶在渲染线程醒来前入队。仍须先结束旧会话。
				_endPreviewSession = PreviewDevices != null && _frames.Count == 0;
				ZonesChanged?.Invoke();
				Interlocked.Increment(ref _layoutVersion);
				_signal.Set();
			}
		}
	}

	void Render()
	{
		GlassDevice? gpu = null;
		RenderSession(ref gpu);
	}

	void RenderSession(ref GlassDevice? gpu)
	{
		var surfaces = new Dictionary<GlassBackdrop, (GlassDevice.Surface Surface, GlassFrame Frame)>();
		var snapshot = new Dictionary<GlassBackdrop, GlassFrame>();
		var used = new HashSet<GlassImage>(ReferenceEqualityComparer.Instance);
		var stack = new GlassStackPlan();
		bool failed = false;
		GlassDisplaySet? feed = null;
		int delay = Timeout.Infinite;
		long last = 0;
		long flushed = 0;
		bool uncomposed = false;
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
					if (_frames.Count == 0 || _endPreviewSession)
					{
						return;
					}
					performance = _frames.First().Value.Quality;
					fullscreen = _frames.Values.All(v => v.Motion.State.Z != 0);
				}
				gpu ??= new GlassDevice();
				feed ??= CreateFeed?.Invoke(gpu) ?? new GlassDisplaySet(gpu, Startup);
				if (Environment.TickCount64 >= powerCheck)
				{
					saving = GetSystemPowerStatus(out var power) && power.Saver != 0;
					powerCheck = Environment.TickCount64 + 2000;
				}
				bool pause = saving && performance?.Saver == 2;
				int fps = performance?.Fps ?? 60;
				if (fullscreen && performance?.Fullscreen == 1 || saving && performance?.Saver == 1)
				{
					fps = 15;
				}
				double interval = fps == 0 ? 0 : 1000.0 / fps;
				if (fps == 0 && !pause)
				{
					// DWM 没在合成时（如显示器关闭）DwmFlush 立即返回（见 FlyingIcon.WaitForComposition）。上次刚返回、这次又没等就返回时
					// 改按时间限帧，直到某次确实等到了合成再恢复跟随刷新率，免得空转。
					bool justReturned = flushed != 0 && Stopwatch.GetElapsedTime(flushed).TotalMilliseconds < 2;
					long start = Stopwatch.GetTimestamp();
					bool flushFailed = NativeMethods.DwmFlush() < 0;
					double waited = Stopwatch.GetElapsedTime(start).TotalMilliseconds;
					flushed = Stopwatch.GetTimestamp();
					uncomposed = flushFailed || waited < 1 && (uncomposed || justReturned);
					if (uncomposed)
					{
						interval = 16;
					}
				}
				if (last != 0 && Stopwatch.GetElapsedTime(last).TotalMilliseconds < interval)
				{
					Thread.Sleep(Math.Max(0, (int)(interval - Stopwatch.GetElapsedTime(last).TotalMilliseconds)));
				}
				last = Stopwatch.GetTimestamp();
				// 等待刷新期间分区可能已移动。临绘制时再取最新的坐标和授权状态，避免落后一帧。
				GlassSource[] sources;
				nint[] content;
				nint floating;
				int boundsVersion;
				snapshot.Clear();
				lock (_gate)
				{
					if (_frames.Count == 0 || _endPreviewSession)
					{
						return;
					}
					sources = _sources;
					snapshotVersion = _layoutVersion;
					boundsVersion = _boundsVersion;
					content = _contentWindows;
					floating = _floatingWindow;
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
						stack.Forget(window);
					}
				}
				deferCapture = FlyingIcon.DeferCapture;
				if (!feed.Tick(sources, snapshot.Values, pause || deferCapture, layoutChanged, (snapshotVersion, boundsVersion), content, (int)interval, floating))
				{
					delay = 0;
					continue;
				}
				lock (_gate)
				{
					if (!ReferenceEquals(_sources, sources))
					{
						invalidate = true;
						delay = 0;
						continue;
					}
					if (sources.Length != 0)
					{
						bool changed = !ReferenceEquals(_displays, feed.States);
						_displays = feed.States;
						_failure = feed.Failure;
						SetStatus(feed.Status, _displays.Length == 1 ? _displays[0].Coverage : default, feed.BorderRequired, changed);
					}
				}
				feed.RecordFirstFrame();
				delay = feed.Delay;
				bool redraw = invalidate;
				invalidate = false;
				used.Clear();
				long renderTime = Stopwatch.GetTimestamp();
				// 重叠的分区先画下层。上层要用下层本轮的画面。
				var order = stack.Arrange(snapshot, feed, surfaces);
				_stacked = stack.Stacked;
				foreach (var window in order)
				{
					var requested = snapshot[window];
					if (!ReferenceEquals(Sources, sources) || layoutChanged())
					{
						delay = 0;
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
						surfaces.TryGetValue(window, out var shown);
						var panels = feed.Panels(requested, shown.Frame.Panels, out bool fresh);
						bool allowed = panels != null;
						var frame = requested.Resolve(renderTime, out bool running);
						bool suspend = pause || !allowed && frame.Motion.State.Z != 0 && frame.Quality?.Fullscreen == 2;
						used.UnionWith(frame.Screens);
						// 下层若没能保留，上层里透出的旧下层也不能留下。
						if (!redraw && !allowed && !suspend && shown.Surface != null && feed.CanKeepPresentation(shown.Frame, frame)
								&& stack.Version(shown.Frame.Layers, surfaces) == shown.Frame.Below)
						{
							if (shown.Frame.Overlay != null)
							{
								used.Add(shown.Frame.Overlay.Image);
							}
							continue;
						}
						var layers = allowed ? stack.Layers(window) : null;
						window.Layers = layers;
						var overlay = stack.Foreground(window, requested.Overlay, layers, shown.Frame.Overlay);
						if (overlay != null)
						{
							used.Add(overlay.Image);
						}
						frame = frame with
						{
							SuppressLive = !allowed,
							Overlay = overlay,
							Layers = layers,
							Below = stack.Version(layers, surfaces),
							Panels = panels,
							LiveAreas = panels is [var single] ? single.Areas : null,
						};
						bool update = (redraw || fresh) && !frame.SuppressLive;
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
								if (!update && GlassStackPlan.Wait(previous.Surface.PresentedAt, previous.Frame, frame) is > 0 and var wait)
								{
									delay = delay < 0 ? wait : Math.Min(delay, wait);
									continue;
								}
								previous.Surface.Present(frame, stack.Lowers(layers, surfaces));
								window.RecordPresentation(frame);
								Interlocked.Increment(ref _presents);
								surfaces[window] = (previous.Surface, frame);
								Presented?.Invoke(window, previous.Surface, frame);
							}
						}
						else
						{
							var surface = new GlassDevice.Surface(gpu, window.Handle, frame, stack.Lowers(layers, surfaces));
							surfaces.Add(window, (surface, frame));
							window.RecordPresentation(frame);
							Interlocked.Increment(ref _presents);
							Presented?.Invoke(window, surface, frame);
						}
						if (fresh && allowed && !suspend)
						{
							Startup?.Presented();
						}
					}
					catch (Exception) when (window.Closed)
					{
						// 销毁 HWND 与合成目标创建可能交错，不让已关闭窗口带着其他分区一起降级。
					}
				}
				gpu.RetainTextures(used);
				feed.AfterPresent(layoutChanged);
			}
		}
		catch (Exception ex)
		{
			failed = true;
			Log.Warn("液态玻璃设备或合成窗口不可用，本次改用毛玻璃", ex);
			lock (_gate)
			{
				if (_endPreviewSession)
				{
					return;
				}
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
			if (PreviewDevices == null || failed)
			{
				gpu?.Dispose();
				gpu = null;
			}
			// 释放资源时可能已有新窗口入队，交接期间不能同时操作同一 HWND。
			lock (_gate)
			{
				if (_frames.Count == 0)
				{
					if (!_allowPreview)
					{
						EndConsent();
					}
					if (_sources.Length > 0 && _status != GlassFeedStatus.PreviewReady)
					{
						// 分区渲染器记下完整的选屏，玻璃分区再次显示时接着取景，手动选屏不会因为暂时没有分区而丢失。
						// 期间只公开预览可用的部分；隐私、锁屏、密码锁、重新选屏和用户停止都会丢掉记下的选屏。
						// 设备失败时分区已改用毛玻璃，不记下选屏，免得再次显示时反复重试。
						_parked = PreviewDevices == null && !failed ? _sources : null;
						_sources = _sources.Where(s => _allowPreview && s.Borderless).ToArray();
						_displays = [];
						_failure = null;
						SetStatus(_sources.Length > 0 ? GlassFeedStatus.PreviewReady : _parked != null ? GlassFeedStatus.Paused : GlassFeedStatus.Stopped);
					}
				}
				_endPreviewSession = false;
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
