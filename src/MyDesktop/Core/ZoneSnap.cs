using MyDesktop.Native;
using static MyDesktop.Native.NativeMethods;

namespace MyDesktop.Core;

/// <summary>
/// 一次拖动共享的吸附状态。输入始终是鼠标相对起点算出的原始位置，上一帧只用来判断是否仍吸住同一目标。
/// 坐标和返回的线段都是虚拟桌面的物理像素。
/// </summary>
internal sealed class ZoneSnap
{
	internal readonly record struct Neighbor(RECT Bounds, bool Visible);
	internal readonly record struct Guide(bool Horizontal, int From, int To, int At, bool Gap);
	// Edges 只吸屏幕边缘和挨着的分区。Align 再加上中心、等间距和远处分区的边，单独开不起作用。
	internal readonly record struct Options(RECT Work, double Scale, double Gap, double Margin, bool Edges, bool Align, bool Grid);
	internal readonly record struct Result(RECT Bounds, List<Guide> Guides);

	enum Action { Fixed, Move, Start, End }
	enum Kind { Screen, EqualGap, NeighborGap, Edge, Center, Grid, Free }

	// 分别把横、纵投到主轴上。另一轴的范围用于邻接判定和辅助线长度。
	readonly record struct Span(int Start, int End, int Low, int High)
	{
		public int Size => End - Start;
		public int Center => Start + Size / 2;
		public bool Overlaps(Span other) => Low < other.High && other.Low < High;
		public static Span Project(RECT r, bool x) => x ? new(r.Left, r.Right, r.Top, r.Bottom) : new(r.Top, r.Bottom, r.Left, r.Right);
	}

	readonly record struct Target(Kind Kind, int Line, Span Reference, Span Second);
	readonly record struct Choice(int Start, int End, Target Target, int Distance, bool Held)
	{
		public bool Free => Target.Kind == Kind.Free;
	}

	const double CaptureDip = 12;
	const double ReleaseDip = 18;

	Choice? _x;
	Choice? _y;

	public void Clear() => (_x, _y) = (null, null);

	// edge 为 0 时移动，其他值为 WM_SIZING 指定的边或角。
	static (Action X, Action Y) Actions(int edge) => edge switch
	{
		0 => (Action.Move, Action.Move),
		WMSZ_LEFT => (Action.Start, Action.Fixed),
		WMSZ_RIGHT => (Action.End, Action.Fixed),
		WMSZ_TOP => (Action.Fixed, Action.Start),
		WMSZ_BOTTOM => (Action.Fixed, Action.End),
		WMSZ_TOPLEFT => (Action.Start, Action.Start),
		WMSZ_TOPRIGHT => (Action.End, Action.Start),
		WMSZ_BOTTOMLEFT => (Action.Start, Action.End),
		WMSZ_BOTTOMRIGHT => (Action.End, Action.End),
		_ => (Action.Fixed, Action.Fixed),
	};

	public static RECT Proposed(RECT start, RECT system, int edge, int dx, int dy, int minWidth, int minHeight)
	{
		if (edge == 0)
		{
			return new RECT(start.Left + dx, start.Top + dy, start.Left + dx + system.Width, start.Top + dy + system.Height);
		}
		var (x, y) = Actions(edge);
		if (x == Action.Start)
		{
			system.Left = Math.Min(start.Left + dx, system.Right - minWidth);
		}
		if (x == Action.End)
		{
			system.Right = Math.Max(start.Right + dx, system.Left + minWidth);
		}
		if (y == Action.Start)
		{
			system.Top = Math.Min(start.Top + dy, system.Bottom - minHeight);
		}
		if (y == Action.End)
		{
			system.Bottom = Math.Max(start.Bottom + dy, system.Top + minHeight);
		}
		return system;
	}

	// 鼠标还在同一块屏幕内时，拖进任务栏也能吸到工作区边界。跨屏的边不截断。
	public static RECT LimitSizing(RECT raw, int edge, RECT work, int minWidth, int minHeight)
	{
		var (x, y) = Actions(edge);
		if (x == Action.Start && raw.Right - minWidth >= work.Left)
		{
			raw.Left = Math.Max(raw.Left, work.Left);
		}
		if (x == Action.End && raw.Left + minWidth <= work.Right)
		{
			raw.Right = Math.Min(raw.Right, work.Right);
		}
		if (y == Action.Start && raw.Bottom - minHeight >= work.Top)
		{
			raw.Top = Math.Max(raw.Top, work.Top);
		}
		if (y == Action.End && raw.Top + minHeight <= work.Bottom)
		{
			raw.Bottom = Math.Min(raw.Bottom, work.Bottom);
		}
		return raw;
	}

	public Result Resolve(RECT start, RECT raw, int edge, int minWidth, int minHeight, Options options,
			List<Neighbor> neighbors, (List<int> Widths, List<int> Heights) grid, bool rolled, Func<RECT, bool>? groupFits = null)
	{
		if (options.Work.Width <= 0 || options.Work.Height <= 0)
		{
			Clear();
			return new(raw, []);
		}
		var (x, y) = Actions(edge);
		int gap = (int)Math.Round(Math.Clamp(options.Gap, 0, 24) * options.Scale);
		var xs = Candidates(true, x, raw, minWidth, gap, options, neighbors, grid.Widths, _x);
		var ys = Candidates(false, y, raw, minHeight, gap, options, neighbors, grid.Heights, _y);

		// 两轴独立找线，但组合后才知道会不会压住别的分区。先试仍吸住的轴，再试同时对齐、距离最近的组合。
		// 不强行把鼠标拖过分区的路径改到远处。没有合法近点时照常自由拖动，由松手避让收尾。
		var best = raw;
		var score = (Held: 0, Count: 0, Distance: 0);
		Clear();
		foreach (var a in xs)
		{
			foreach (var b in ys)
			{
				var rank = ((a.Held ? 1 : 0) + (b.Held ? 1 : 0), (a.Free ? 0 : 1) + (b.Free ? 0 : 1), -a.Distance - b.Distance);
				if (rank.CompareTo(score) <= 0)
				{
					continue;
				}
				var rect = new RECT(a.Start, b.Start, a.End, b.End);
				if (edge == 0 && (!ZoneArrangement.Inside(rect, options.Work) || neighbors.Any(n => n.Bounds.IntersectsWith(rect)) || groupFits?.Invoke(rect) == false))
				{
					continue;
				}
				if (!ValidGap(a, Span.Project(rect, true)) || !ValidGap(b, Span.Project(rect, false)))
				{
					continue;
				}
				(_x, _y, best, score) = (a, b, rect, rank);
			}
		}
		if (edge != 0 && !rolled)
		{
			StopAtNeighbors(ref best, start, x, y, neighbors, gap, options.Edges);
			if (neighbors.Any(n => n.Bounds.IntersectsWith(best)))
			{
				// 旧布局可能本就有重叠，松手后还要找空位。
				Clear();
			}
		}

		var guides = new List<Guide>(4);
		_x = AddGuides(_x, true, best, options.Work, guides);
		_y = AddGuides(_y, false, best, options.Work, guides);
		return new(best, guides);
	}

	static List<Choice> Candidates(bool x, Action action, RECT rect, int minimum, int gap, Options options,
			List<Neighbor> neighbors, List<int> grid, Choice? previous)
	{
		var raw = Span.Project(rect, x);
		var choices = new List<Choice>(6);
		var work = Span.Project(options.Work, x);
		int near = (int)Math.Round(CaptureDip * options.Scale);
		int release = (int)Math.Round(ReleaseDip * options.Scale);
		bool move = action == Action.Move;
		bool start = move || action == Action.Start;
		bool end = move || action == Action.End;

		void Add(int delta, Kind kind, int line, Span reference = default, Span second = default, int? distance = null)
		{
			int left = start ? raw.Start + delta : raw.Start;
			int right = end ? raw.End + delta : raw.End;
			int d = distance ?? Math.Abs(delta);
			if (d > release || (!move && right - left < minimum) || left < work.Start || right > work.End)
			{
				return;
			}
			var target = new Target(kind, line, reference, second);
			bool held = previous is Choice p && p.Target == target && p.Start == left && p.End == right;
			if (d <= (held ? release : near))
			{
				choices.Add(new(left, right, target, d, held));
			}
		}

		void Align(Span other, bool screen)
		{
			int margin = screen ? (int)Math.Round(Math.Clamp(options.Margin, 0, 48) * options.Scale) : 0;
			if (move && raw.Size + margin > work.Size)
			{
				margin = 0;
			}
			int low = other.Start + margin;
			int high = other.End - margin;
			// 从工作区边缘到留白线之间也吸到留白线，较大的留白不必精确瞄准。
			if (start)
			{
				int d = Math.Abs(raw.Start - Math.Clamp(raw.Start, other.Start, low));
				Add(low - raw.Start, screen ? Kind.Screen : Kind.Edge, low, other, distance: d);
			}
			if (end)
			{
				int d = Math.Abs(raw.End - Math.Clamp(raw.End, high, other.End));
				Add(high - raw.End, screen ? Kind.Screen : Kind.Edge, high, other, distance: d);
			}
			if (!options.Align)
			{
				return;
			}
			// 移动时中心对中心，调整大小时把拖动的边对齐中心。
			int point = move ? raw.Center : start ? raw.Start : raw.End;
			Add(other.Center - point, Kind.Center, other.Center, other);
		}

		if (options.Edges && action != Action.Fixed)
		{
			Align(work, true);
			Span? before = null, after = null;
			foreach (var neighbor in neighbors)
			{
				if (!neighbor.Visible || !neighbor.Bounds.IntersectsWith(options.Work))
				{
					continue;
				}
				var other = Span.Project(neighbor.Bounds, x);
				// 只做基础吸附时，上下（左右）挨着的分区才对齐边，隔着留缝也算挨着。
				if (options.Align || (raw.High + gap + release >= other.Low && raw.Low - gap - release <= other.High))
				{
					Align(other, false);
				}
				if (raw.High + release < other.Low || raw.Low - release > other.High)
				{
					continue;
				}
				// 间距大于捕获半径时，鼠标直接拖到邻区边缘也能吸住，不会先穿进邻区再在松手时弹开。
				if (start)
				{
					int line = other.End + gap;
					int d = Math.Abs(raw.Start - Math.Clamp(raw.Start, other.End, line));
					Add(line - raw.Start, Kind.NeighborGap, line, other, distance: d);
				}
				if (end)
				{
					int line = other.Start - gap;
					int d = Math.Abs(raw.End - Math.Clamp(raw.End, line, other.Start));
					Add(line - raw.End, Kind.NeighborGap, line, other, distance: d);
				}
				if (raw.Overlaps(other))
				{
					if (other.End <= raw.Start && (before == null || other.End > before.Value.End))
					{
						before = other;
					}
					if (other.Start >= raw.End && (after == null || other.Start < after.Value.Start))
					{
						after = other;
					}
				}
			}
			if (options.Align && before is Span a && after is Span b)
			{
				// 中间的分区移动时均分两侧空隙，缩放时保持另一条边不动。
				int difference = (b.Start - raw.End) - (raw.Start - a.End);
				int delta = move ? (int)Math.Floor(difference / 2.0) : difference;
				int line = (start ? raw.Start : raw.End) + delta;
				Add(delta, Kind.EqualGap, line, a, b);
			}

			// 在已有两项的外侧继续排列，复制同一排（列）最近的实际净间距。
			Span? earlier = null, later = null;
			foreach (var neighbor in neighbors)
			{
				if (!options.Align || !neighbor.Visible || !neighbor.Bounds.IntersectsWith(options.Work))
				{
					continue;
				}
				var other = Span.Project(neighbor.Bounds, x);
				if (start && before is Span l && other.End <= l.Start && other.Overlaps(l) && raw.Overlaps(other) && (earlier == null || other.End > earlier.Value.End))
				{
					earlier = other;
				}
				if (end && after is Span r && other.Start >= r.End && other.Overlaps(r) && raw.Overlaps(other) && (later == null || other.Start < later.Value.Start))
				{
					later = other;
				}
			}
			if (before is Span left && earlier is Span prev)
			{
				int line = left.End + left.Start - prev.End;
				Add(line - raw.Start, Kind.EqualGap, line, prev, left);
			}
			if (after is Span right && later is Span next)
			{
				int line = right.Start - (next.Start - right.End);
				Add(line - raw.End, Kind.EqualGap, line, right, next);
			}
		}
		if (options.Grid && action is Action.Start or Action.End)
		{
			foreach (int size in grid)
			{
				int line = start ? raw.End - size : raw.Start + size;
				Add(line - (start ? raw.Start : raw.End), Kind.Grid, line);
			}
		}

		// 同距时由目标类型、坐标决定，不能随分区置顶顺序变化。
		choices.Sort(static (a, b) => (a.Target.Kind, a.Target.Line, a.Start, a.Target.Reference.Low, a.Target.Reference.High)
				.CompareTo((b.Target.Kind, b.Target.Line, b.Start, b.Target.Reference.Low, b.Target.Reference.High)));
		choices.Add(new(raw.Start, raw.End, new(Kind.Free, 0, default, default), 0, false));
		return choices;
	}

	static bool ValidGap(Choice choice, Span current)
	{
		var t = choice.Target;
		return t.Kind switch
		{
			Kind.NeighborGap => current.Overlaps(t.Reference),
			Kind.EqualGap => current.Overlaps(t.Reference) && current.Overlaps(t.Second) && t.Reference.End < t.Second.Start
					&& (current.End < t.Reference.Start || current.Start > t.Second.End || current.Start > t.Reference.End && current.End < t.Second.Start),
			Kind.Screen or Kind.Edge or Kind.Center or Kind.Grid or Kind.Free => true,
		};
	}

	static Choice? AddGuides(Choice? choice, bool x, RECT rect, RECT work, List<Guide> guides)
	{
		var current = Span.Project(rect, x);
		if (choice is not Choice c || c.Free || c.Start != current.Start || c.End != current.End || !ValidGap(c, current))
		{
			return null;
		}
		var t = c.Target;
		void Gap(Span a, Span b)
		{
			int low = Math.Max(a.Low, b.Low);
			int high = Math.Min(a.High, b.High);
			if (b.Start > a.End && high > low)
			{
				guides.Add(new(x, a.End, b.Start, low + (high - low) / 2, true));
			}
		}
		if (t.Kind == Kind.EqualGap)
		{
			var spans = new[] { current, t.Reference, t.Second };
			Array.Sort(spans, static (a, b) => a.Start.CompareTo(b.Start));
			Gap(spans[0], spans[1]);
			Gap(spans[1], spans[2]);
		}
		if (t.Kind == Kind.NeighborGap)
		{
			if (current.Start >= t.Reference.End)
			{
				Gap(t.Reference, current);
			}
			else
			{
				Gap(current, t.Reference);
			}
		}
		if (t.Kind is not (Kind.Grid or Kind.EqualGap))
		{
			var area = Span.Project(work, x);
			int from = Math.Max(area.Low, Math.Min(current.Low, t.Reference.Low));
			int to = Math.Min(area.High, Math.Max(current.High, t.Reference.High));
			if (to > from && t.Line >= area.Start && t.Line <= area.End)
			{
				guides.Add(new(!x, from, to, Math.Min(t.Line, area.End - 1), false));
			}
		}
		return c;
	}

	// 只让伸向邻区的边退回，最多退回起点。斜角同时越界时，选退回较少的一边。
	void StopAtNeighbors(ref RECT rect, RECT start, Action x, Action y, List<Neighbor> neighbors, int gap, bool snap)
	{
		foreach (var other in neighbors)
		{
			var o = other.Bounds;
			if (o.IntersectsWith(start) || !o.Inflate(gap).IntersectsWith(rect))
			{
				continue;
			}
			int dx = x == Action.End && o.Left >= start.Right ? Math.Max(start.Right, o.Left - gap) - rect.Right
					: x == Action.Start && o.Right <= start.Left ? Math.Min(start.Left, o.Right + gap) - rect.Left : 0;
			int dy = y == Action.End && o.Top >= start.Bottom ? Math.Max(start.Bottom, o.Top - gap) - rect.Bottom
					: y == Action.Start && o.Bottom <= start.Top ? Math.Min(start.Top, o.Bottom + gap) - rect.Top : 0;
			// 拖动前的缝隙可能小于当前设置。向内缩小时不能又被推回起点。
			dx = x == Action.Start ? Math.Max(0, dx) : Math.Min(0, dx);
			dy = y == Action.Start ? Math.Max(0, dy) : Math.Min(0, dy);
			if (dx != 0 && (dy == 0 || Math.Abs(dx) <= Math.Abs(dy)))
			{
				if (x == Action.Start)
				{
					rect.Left += dx;
				}
				else
				{
					rect.Right += dx;
				}
				_x = StopLine(true, x, rect, other, snap, gap);
			}
			else if (dy != 0)
			{
				if (y == Action.Start)
				{
					rect.Top += dy;
				}
				else
				{
					rect.Bottom += dy;
				}
				_y = StopLine(false, y, rect, other, snap, gap);
			}
		}
	}

	// 网格等候选被防重叠限制截短时，只有真的停在留缝位置才改画邻接线。
	static Choice? StopLine(bool x, Action action, RECT rect, Neighbor other, bool snap, int gap)
	{
		if (!snap || !other.Visible)
		{
			return null;
		}
		var span = Span.Project(rect, x);
		var reference = Span.Project(other.Bounds, x);
		int line = action == Action.Start ? reference.End + gap : reference.Start - gap;
		if (line != (action == Action.Start ? span.Start : span.End))
		{
			return null;
		}
		return new(span.Start, span.End, new(Kind.NeighborGap, line, reference, default), 0, false);
	}
}
