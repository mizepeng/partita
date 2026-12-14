using System.Diagnostics;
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
	AutoResetEvent? _signal;
	readonly Dispatcher _dispatcher = Dispatcher.CurrentDispatcher;
	GlassSource? _source;
	GlassFeedStatus _status;
	GlassCoverage _coverage;
	public event Action? StatusChanged;
	public bool WallpaperOffered { get; set; }
	Failure? _failure;
	internal sealed record Failure(GlassCaptureStage Stage, int Code, bool Window);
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

	public (GlassFeedStatus Status, GlassCoverage Coverage) Progress
	{
		get { lock (_gate) { return (_status, _coverage); } }
	}

	void SetStatus(GlassFeedStatus status, GlassCoverage coverage = default)
	{
		if (_status != status || _coverage != coverage)
		{
			_status = status;
			_coverage = coverage;
			_dispatcher.BeginInvoke(() => StatusChanged?.Invoke());
		}
	}

	public void Select(GlassSource? source)
	{
		lock (_gate)
		{
			_failure = null;
			if (source != null && _frames.Count == 0)
			{
				_source = null;
				SetStatus(GlassFeedStatus.Unavailable);
				return;
			}
			_source = source;
			SetStatus(source == null ? GlassFeedStatus.Off : GlassFeedStatus.Starting);
			_signal?.Set();
		}
	}

	public void Stop()
	{
		lock (_gate)
		{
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
			_frames[window] = frame;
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
					fresh = feed.Tick(source, snapshot.Values, pause);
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
							SetStatus(feed.Status, feed.Coverage);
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
							_failure = new Failure(stage, ex.HResult, source is { Monitor: false });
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
						var frame = requested.Resolve(renderTime, out bool running) with { SuppressLive = !feed.Allows(requested) };
						bool update = fresh && !frame.SuppressLive;
						bool suspend = pause || frame.Motion.State.Z != 0 && frame.Quality?.Fullscreen == 2;
						if (running && !suspend)
						{
							// 下一帧由合成时钟或下轮限帧控制，不等待界面线程唤醒。
							delay = 0;
						}
						used.UnionWith(frame.Screens);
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
				if (_frames.Count == 0 && _source != null)
				{
					_source = null;
					SetStatus(GlassFeedStatus.Stopped);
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
