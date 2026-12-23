using System.Runtime.InteropServices;
using MyDesktop.Core;
using MyDesktop.Native;

namespace MyDesktop.Services;

internal readonly record struct GlassDisplayState(GlassSource Source, GlassFeedStatus Status, GlassCoverage Coverage,
		bool BorderRequired, GlassRenderer.Failure? Failure);

/// <summary>
/// 渲染线程独占。显示器列表是允许范围，不代表已开启采集。同屏多个窗口共用一个通道。
/// </summary>
internal sealed class GlassDisplaySet(Func<GlassSource, IGlassDisplayFeed> create, GlassStartupTrace? startup) : IDisposable
{
	public GlassDisplaySet(GlassDevice device, GlassStartupTrace? startup)
			: this(_ => new GlassLive(device) { Startup = startup }, startup)
	{
	}

	sealed class Channel(GlassSource source, IGlassDisplayFeed feed)
	{
		public readonly GlassSource Source = source;
		public readonly IGlassDisplayFeed Feed = feed;
		public GlassDemand Demand;
		public long Due;
		public bool Fresh;
		public GlassRenderer.Failure? Failure;
		public GlassLayers? Layers;
	}

	readonly GlassDisplayPlan _plan = new();
	readonly List<GlassPanel> _panels = [];
	readonly List<GlassSlice> _slices = [];
	readonly List<GlassDisplayState> _states = [];
	GlassSource[] _selection = [];
	Channel[] _channels = [];
	(int Layout, int Bounds) _version;

	public int Delay { get; private set; }
	public GlassDisplayState[] States { get; private set; } = [];
	public GlassFeedStatus Status { get; private set; }
	public GlassRenderer.Failure? Failure { get; private set; }
	public bool BorderRequired { get; private set; }

	void Reconcile(GlassSource[] sources)
	{
		if (ReferenceEquals(_selection, sources))
		{
			return;
		}
		foreach (var existing in _channels)
		{
			if (!sources.Contains(existing.Source, ReferenceEqualityComparer.Instance) || existing.Failure != null)
			{
				existing.Feed.Dispose();
			}
		}
		_channels = sources.Select(source => _channels.FirstOrDefault(c => ReferenceEquals(c.Source, source) && c.Failure == null)
				?? new Channel(source, create(source))).ToArray();
		_selection = sources;
	}

	// 单屏失败只影响自己的区域。暂时不可用时降频重试，系统缺少接口时等重新选择或重新进入。
	bool Advance(Channel c, IEnumerable<GlassFrame> frames, long now, bool changed, nint[] content, nint floating, Func<bool> layoutChanged, int interval)
	{
		if (now < c.Due && (!changed || c.Failure != null))
		{
			return true;
		}
		c.Due = 0;
		c.Failure = null;
		try
		{
			c.Feed.ContentWindows = content;
			c.Feed.FloatingWindow = floating;
			c.Feed.FrameInterval = interval;
			if (c.Feed.Tick(c.Source, frames, layoutChanged, changed) is not bool fresh)
			{
				return false;
			}
			c.Fresh |= fresh;
			if (c.Feed.Status is GlassFeedStatus.Occluded or GlassFeedStatus.Checking)
			{
				c.Due = now + 220;
			}
			else if (c.Demand == GlassDemand.Reduced)
			{
				c.Due = now + 67;
			}
		}
		catch (Exception ex)
		{
			var stage = ex.Data[nameof(GlassCaptureStage)] is GlassCaptureStage step ? step : c.Feed.Stage;
			c.Feed.Dispose();
			c.Fresh = false;
			c.Failure = new(stage, ex.HResult);
			c.Due = ex.HResult is unchecked((int)0x80004002) or unchecked((int)0x80070005) ? long.MaxValue : now + 5000;
			Log.Warn($"单屏取景暂停，位置=({c.Source.Left},{c.Source.Top})，阶段={stage}，返回值=0x{ex.HResult:X8}，HDR={c.Source.Hdr}", ex);
		}
		return true;
	}

	public bool Tick(GlassSource[] sources, IEnumerable<GlassFrame> frames, bool pause, Func<bool> layoutChanged, (int Layout, int Bounds) version,
			nint[] content, int interval, nint floating = 0)
	{
		if (layoutChanged())
		{
			return false;
		}
		Reconcile(sources);
		long now = Environment.TickCount64;
		_plan.Move(sources, frames, now);
		_states.Clear();
		Delay = Timeout.Infinite;
		BorderRequired = false;
		Failure = null;
		int active = 0;
		bool waiting = false, checking = false, covered = false;
		foreach (var c in _channels)
		{
			var demand = _plan.Demand(c.Source, frames, pause);
			if (demand != c.Demand)
			{
				if (demand is GlassDemand.Idle or GlassDemand.Prepare or GlassDemand.Pause)
				{
					c.Feed.Dispose();
					c.Layers = null;
					c.Fresh = false;
				}
				c.Demand = demand;
				c.Due = 0;
				c.Failure = null;
			}
			if (demand is GlassDemand.Idle or GlassDemand.Prepare)
			{
				if (demand == GlassDemand.Prepare)
				{
					Wake(100);
				}
				continue;
			}
			if (demand == GlassDemand.Pause)
			{
				_states.Add(new(c.Source, GlassFeedStatus.Paused, default, false, null));
				Wake(220);
				continue;
			}
			if (!Advance(c, frames, now, _version != version, content, floating, layoutChanged, interval) || layoutChanged())
			{
				return false;
			}
			if (c.Due != long.MaxValue)
			{
				Wake((int)Math.Max(interval, c.Due - now));
			}
			var status = c.Failure != null ? GlassFeedStatus.Unavailable : c.Feed.Status;
			_states.Add(new(c.Source, status, c.Feed.Coverage, c.Feed.BorderRequired, c.Failure));
			BorderRequired |= c.Feed.BorderRequired;
			if (status is GlassFeedStatus.Running or GlassFeedStatus.Partial)
			{
				active++;
			}
			waiting |= status == GlassFeedStatus.Starting;
			checking |= status == GlassFeedStatus.Checking;
			covered |= status == GlassFeedStatus.Occluded;
		}
		_version = version;
		if (!CollectionsMarshal.AsSpan(_states).SequenceEqual(States))
		{
			States = _states.ToArray();
		}
		if (active != 0)
		{
			Status = active == States.Length && Array.TrueForAll(States, s => s.Status == GlassFeedStatus.Running)
					? GlassFeedStatus.Running : GlassFeedStatus.Partial;
		}
		else if (States.Length != 0 && Array.TrueForAll(States, s => s.Failure != null))
		{
			Status = GlassFeedStatus.Unavailable;
			Failure = States[0].Failure;
		}
		else
		{
			Status = waiting ? GlassFeedStatus.Starting : checking ? GlassFeedStatus.Checking : covered ? GlassFeedStatus.Occluded : GlassFeedStatus.Paused;
		}
		return !layoutChanged();
	}

	void Wake(int delay) => Delay = Delay < 0 ? delay : Math.Min(Delay, delay);

	// 主屏先提交，再利用本轮剩余时间准备相邻屏。预热失败仍保留实际进入时正常打开的机会。
	public void AfterPresent(Func<bool> layoutChanged)
	{
		foreach (var c in _channels)
		{
			c.Fresh = false;
			if (c.Demand != GlassDemand.Prepare || c.Due != 0 || layoutChanged())
			{
				continue;
			}
			c.Due = long.MaxValue;
			try
			{
				c.Feed.Prepare(c.Source);
			}
			catch (Exception ex)
			{
				c.Feed.Dispose();
				Log.Warn($"跳过相邻显示器预热，返回值=0x{ex.HResult:X8}");
			}
		}
	}

	public void RecordFirstFrame()
	{
		if (startup != null)
		{
			foreach (var c in _channels)
			{
				if (c.Fresh)
				{
					startup.FirstFrame(c.Source, c.Feed.Coverage);
				}
			}
		}
	}

	public GlassPanel[]? Panels(in GlassFrame frame, GlassPanel[]? previous, out bool fresh)
	{
		fresh = false;
		_panels.Clear();
		foreach (var c in _channels)
		{
			if (c.Feed.Image is { } image && c.Feed.Allows(frame) && c.Feed.Regions(frame.Fence) is { Length: > 0 } areas)
			{
				_panels.Add(new(image, areas));
				fresh |= c.Fresh;
			}
		}
		return _panels.Count == 0 ? null : CollectionsMarshal.AsSpan(_panels).SequenceEqual(previous) ? previous : _panels.ToArray();
	}

	public bool CanKeepPresentation(in GlassFrame previous, in GlassFrame frame)
	{
		if (previous.Panels is not { Length: > 0 } panels || panels.Length > 1 && (previous.Layers != null || previous.Overlay != null))
		{
			return false;
		}
		// 整个表面一起保留或回退。只要有一侧撤销许可、被遮挡或变更区域，旧画面就不能再显示。
		int approved = 0;
		foreach (var c in _channels)
		{
			if (c.Feed.CanKeepPresentation(previous, frame))
			{
				approved++;
			}
		}
		return approved == panels.Length;
	}

	public GlassLayers? Layers(nint fence, GlassLayers? previous)
	{
		_slices.Clear();
		GlassSource? first = null;
		foreach (var c in _channels)
		{
			var layers = c.Feed.Layers(c.Source, fence, _channels.Length == 1 ? previous : c.Layers);
			if (_channels.Length == 1)
			{
				return layers;
			}
			c.Layers = layers;
			if (layers != null)
			{
				first ??= c.Source;
				if (_slices.Count + layers.Slices.Length > 32)
				{
					return null;
				}
				_slices.AddRange(layers.Slices);
			}
		}
		if (first == null)
		{
			return null;
		}
		return previous != null && previous.Fence == fence && ReferenceEquals(previous.Source, first)
				&& CollectionsMarshal.AsSpan(_slices).SequenceEqual(previous.Slices) ? previous : new(first, fence, _slices.ToArray());
	}

	public void Dispose()
	{
		foreach (var channel in _channels)
		{
			channel.Feed.Dispose();
		}
	}
}
