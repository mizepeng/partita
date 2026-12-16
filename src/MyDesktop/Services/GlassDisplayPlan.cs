using MyDesktop.Native;

namespace MyDesktop.Services;

internal enum GlassDemand
{
	Idle, Prepare, Live, Reduced, Pause,
}

/// <summary>
/// 只依据物理窗口位置决定在哪些显示器分配资源。实际读帧仍要在对应显示器上核验遮挡和排除名单。
/// </summary>
internal sealed class GlassDisplayPlan
{
	readonly record struct Position(RECT Bounds, long Changed);
	Dictionary<nint, Position> _previous = [];
	Dictionary<nint, Position> _positions = [];
	GlassSource? _warm;
	nint _moving;
	long _until;

	// 同时只为最可能进入的一台屏幕预热。指针停住不续期，避免贴边放置的分区常驻第二套帧池。
	const int HoldMs = 600;

	public void Move(GlassSource[] sources, IEnumerable<GlassFrame> frames, long now)
	{
		(_previous, _positions) = (_positions, _previous);
		_positions.Clear();
		GlassSource? next = null;
		int nearest = int.MaxValue;
		nint moving = 0;
		foreach (var frame in frames)
		{
			if (frame.Fence == 0)
			{
				continue;
			}
			var id = frame.Fence;
			var area = frame.Bounds;
			bool had = _previous.TryGetValue(id, out var last);
			bool changed = had && !area.Equals(last.Bounds);
			_positions[id] = had && !changed ? last : new(area, now);
			// 已预热后减速或短距离沿边界平移，继续复用原帧池。折返、进入和结束拖动立即撤销预热标记。
			if (_moving == id && _warm is { } target && (!frame.Moving || frame.Motion.State.Z != 0 || !had
					|| area.IntersectsWith(target.Bounds) || Distance(area, target.Bounds) > Distance(last.Bounds, target.Bounds)))
			{
				_warm = null;
			}
			if (!changed || !frame.Moving || frame.Motion.State.Z != 0)
			{
				continue;
			}
			foreach (var source in sources)
			{
				var screen = source.Bounds;
				if (!source.Monitor || area.IntersectsWith(screen) || last.Bounds.IntersectsWith(screen))
				{
					continue;
				}
				int gap = Distance(area, screen);
				int closing = Distance(last.Bounds, screen) - gap;
				if (closing <= 0 || gap >= nearest)
				{
					continue;
				}
				// 提前约 100 毫秒，慢拖最少留 128 DIP，快速甩动最多 480 DIP。
				float scale = Math.Max(0.5f, frame.Scale);
				float lead = Math.Clamp(100f * closing / Math.Max(8, now - last.Changed), 128 * scale, 480 * scale);
				if (gap <= lead || (_moving == id && ReferenceEquals(source, _warm)))
				{
					next = source;
					nearest = gap;
					moving = id;
				}
			}
		}
		if (next != null)
		{
			_warm = next;
			_moving = moving;
			_until = now + HoldMs;
		}
		else if (_warm == null || now >= _until || !_positions.ContainsKey(_moving) || !sources.Contains(_warm, ReferenceEqualityComparer.Instance))
		{
			_warm = null;
		}
	}

	static int Distance(RECT zone, RECT screen)
	{
		int dx = Math.Max(screen.Left - zone.Right, zone.Left - screen.Right);
		int dy = Math.Max(screen.Top - zone.Bottom, zone.Top - screen.Bottom);
		return Math.Max(0, Math.Max(dx, dy));
	}

	public GlassDemand Demand(GlassSource source, IEnumerable<GlassFrame> frames, bool pause)
	{
		if (!source.Monitor)
		{
			return GlassDemand.Idle;
		}
		var screen = source.Bounds;
		bool present = false, reduced = false;
		foreach (var f in frames)
		{
			if (f.Fence == 0 || !f.Bounds.IntersectsWith(screen))
			{
				continue;
			}
			present = true;
			if (pause)
			{
				return GlassDemand.Pause;
			}
			// 跨屏窗口的全屏标记可能只来自另一侧，实际遮挡交由每屏单独核对。
			var r = f.Bounds;
			if (f.Motion.State.Z == 0 || f.Quality?.Fullscreen is not (1 or 2)
					|| r.Left < screen.Left || r.Right > screen.Right || r.Top < screen.Top || r.Bottom > screen.Bottom)
			{
				return GlassDemand.Live;
			}
			reduced |= f.Quality.Fullscreen == 1;
		}
		if (present)
		{
			return reduced ? GlassDemand.Reduced : GlassDemand.Pause;
		}
		return !pause && ReferenceEquals(source, _warm) ? GlassDemand.Prepare : GlassDemand.Idle;
	}
}
