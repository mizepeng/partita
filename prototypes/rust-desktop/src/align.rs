//! 拖动分区时的智能吸附和对齐线，以及一次排好几个分区。规则与 WPF 版 `Core/ZoneSnap.cs`、`Core/ZoneArrangement.cs` 一致，坐标都是屏幕物理像素。

use crate::frame::Sides;
use crate::model::{Point, Rect};

/// 离得这么近就吸上去，吸住以后离开这么远才放开。都是缩放前的大小。
const CAPTURE: f64 = 12.0;
const RELEASE: f64 = 18.0;

#[derive(Clone, Copy, Debug)]
pub struct Neighbor {
	pub bounds: Rect,
	/// 藏着的不吸，只是不能压住。
	pub visible: bool,
}

/// 一条提示线，`from`、`to` 是两头，`at` 是另一个方向上的位置。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Guide {
	pub horizontal: bool,
	pub from: i32,
	pub to: i32,
	pub at: i32,
	/// 标的是间距，不是对齐。
	pub gap: bool,
}

impl Guide {
	pub const fn offset(self, dx: i32, dy: i32) -> Self {
		let (along, across) = if self.horizontal { (dx, dy) } else { (dy, dx) };
		Self { from: self.from + along, to: self.to + along, at: self.at + across, ..self }
	}
}

/// 间距和留白是缩放前的大小。
#[derive(Clone, Copy, Debug)]
pub struct Options {
	pub work: Rect,
	pub scale: f64,
	pub gap: f64,
	pub margin: f64,
	pub edges: bool,
	/// 还吸到中心、等间距的位置和远处分区的边。不开就只吸屏幕边缘和挨着的分区。
	pub align: bool,
	pub grid: bool,
}

/// 一个方向上哪一头跟着鼠标走。
#[derive(Clone, Copy, PartialEq)]
enum Action {
	Fixed,
	Move,
	Start,
	End,
}

impl Action {
	fn of(sides: Sides) -> (Self, Self) {
		let one = |start, end| match (start, end) {
			(true, _) => Self::Start,
			(_, true) => Self::End,
			_ => Self::Fixed,
		};
		if sides.any() { (one(sides.left, sides.right), one(sides.top, sides.bottom)) } else { (Self::Move, Self::Move) }
	}
}

/// 吸到了什么。同样远的时候排在前面的优先。
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Kind {
	Screen,
	EqualGap,
	NeighborGap,
	Edge,
	Center,
	Grid,
	Free,
}

/// 横、竖两个方向分开算：`start`、`end` 是这个方向上的两头，`low`、`high` 是另一个方向上的范围，用来看是不是同一排。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Span {
	start: i32,
	end: i32,
	low: i32,
	high: i32,
}

impl Span {
	fn of(r: Rect, x: bool) -> Self {
		if x { Self { start: r.left, end: r.right, low: r.top, high: r.bottom } } else { Self { start: r.top, end: r.bottom, low: r.left, high: r.right } }
	}

	fn size(self) -> i32 {
		self.end - self.start
	}

	fn center(self) -> i32 {
		self.start + self.size() / 2
	}

	fn overlaps(self, other: Self) -> bool {
		self.low < other.high && other.low < self.high
	}

	/// 在另一个方向上最多隔着 `distance`。
	fn beside(self, other: Self, distance: i32) -> bool {
		self.high + distance >= other.low && self.low - distance <= other.high
	}
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Target {
	kind: Kind,
	line: i32,
	reference: Span,
	second: Span,
}

#[derive(Clone, Copy, Debug)]
struct Choice {
	start: i32,
	end: i32,
	target: Target,
	distance: i32,
	/// 上一次就吸在这里。
	held: bool,
}

impl Choice {
	fn is_free(&self) -> bool {
		self.target.kind == Kind::Free
	}
}

/// 一次拖动里一直用着，记得上一次吸在哪里。位置总是从鼠标离起点多远算起，不拿上一次的结果累加。
#[derive(Debug, Default)]
pub struct Snap {
	x: Option<Choice>,
	y: Option<Choice>,
}

fn scaled(value: f64, scale: f64) -> i32 {
	(value * scale).round_ties_even() as i32
}

fn crosses(a: Rect, b: Rect) -> bool {
	a.intersect(b).is_some()
}

/// 不吸附时的范围。`least` 是最小的宽高。
pub fn proposed(start: Rect, sides: Sides, moved: Point, least: (i32, i32)) -> Rect {
	if !sides.any() {
		return start.offset(moved.x, moved.y);
	}
	let (x, y) = Action::of(sides);
	let mut r = start;
	match x {
		Action::Start => r.left = (start.left + moved.x).min(r.right - least.0),
		Action::End => r.right = (start.right + moved.x).max(r.left + least.0),
		Action::Fixed | Action::Move => {}
	}
	match y {
		Action::Start => r.top = (start.top + moved.y).min(r.bottom - least.1),
		Action::End => r.bottom = (start.bottom + moved.y).max(r.top + least.1),
		Action::Fixed | Action::Move => {}
	}
	r
}

/// 鼠标还在同一块屏幕里时，边拖进任务栏就停在工作区边上。
pub fn limit_sizing(mut raw: Rect, sides: Sides, work: Rect, least: (i32, i32)) -> Rect {
	let (x, y) = Action::of(sides);
	if x == Action::Start && raw.right - least.0 >= work.left {
		raw.left = raw.left.max(work.left);
	}
	if x == Action::End && raw.left + least.0 <= work.right {
		raw.right = raw.right.min(work.right);
	}
	if y == Action::Start && raw.bottom - least.1 >= work.top {
		raw.top = raw.top.max(work.top);
	}
	if y == Action::End && raw.top + least.1 <= work.bottom {
		raw.bottom = raw.bottom.min(work.bottom);
	}
	raw
}

/// 正在拖的是什么样的。
pub struct Drag<'a> {
	pub start: Rect,
	pub raw: Rect,
	pub sides: Sides,
	pub least: (i32, i32),
	/// 整列整行的宽和高。
	pub grid: (&'a [i32], &'a [i32]),
	pub rolled: bool,
}

impl Snap {
	pub fn clear(&mut self) {
		(self.x, self.y) = (None, None);
	}

	/// 吸附以后的范围和要画的线。`group_fits` 看一起拖着的别的分区跟过去行不行。
	pub fn resolve(&mut self, drag: &Drag, options: &Options, neighbors: &[Neighbor], group_fits: impl Fn(Rect) -> bool) -> (Rect, Vec<Guide>) {
		let Drag { start, raw, sides, least, grid, rolled } = *drag;
		if options.work.width() <= 0 || options.work.height() <= 0 {
			self.clear();
			return (raw, Vec::new());
		}
		let (x, y) = Action::of(sides);
		let gap = scaled(options.gap.clamp(0.0, 24.0), options.scale);
		let xs = candidates(&Axis { x: true, action: x, least: least.0, gap, grid: grid.0 }, raw, options, neighbors, self.x.as_ref());
		let ys = candidates(&Axis { x: false, action: y, least: least.1, gap, grid: grid.1 }, raw, options, neighbors, self.y.as_ref());
		// 两个方向分开找线，合起来才知道会不会压住别的分区。先要仍吸着的，再要两个方向都吸上的，再要近的。
		// 没有合适的就照鼠标的位置走，松手时再避让。
		let mut best = raw;
		let mut score = (0, 0, 0);
		self.clear();
		for a in &xs {
			for b in &ys {
				let rank = (i32::from(a.held) + i32::from(b.held), i32::from(!a.is_free()) + i32::from(!b.is_free()), -a.distance - b.distance);
				if rank <= score {
					continue;
				}
				let rect = Rect { left: a.start, top: b.start, right: a.end, bottom: b.end };
				if !sides.any() && (!options.work.encloses(rect) || neighbors.iter().any(|n| crosses(n.bounds, rect)) || !group_fits(rect)) {
					continue;
				}
				if !valid_gap(a, Span::of(rect, true)) || !valid_gap(b, Span::of(rect, false)) {
					continue;
				}
				(self.x, self.y, best, score) = (Some(*a), Some(*b), rect, rank);
			}
		}
		if sides.any() && !rolled {
			self.stop_at_neighbors(&mut best, start, (x, y), neighbors, gap, options.edges);
			// 原来就可能压着别的分区，松手后还要找空位，这时不画线。
			if neighbors.iter().any(|n| crosses(n.bounds, best)) {
				self.clear();
			}
		}
		let mut guides = Vec::new();
		self.x = add_guides(self.x, true, best, options.work, &mut guides);
		self.y = add_guides(self.y, false, best, options.work, &mut guides);
		(best, guides)
	}

	/// 伸向旁边分区的边退回来，最多退到起点。一个角同时越过两条边时，退得少的那边退。
	fn stop_at_neighbors(&mut self, rect: &mut Rect, start: Rect, (x, y): (Action, Action), neighbors: &[Neighbor], gap: i32, snap: bool) {
		for other in neighbors {
			let o = other.bounds;
			if crosses(o, start) || !crosses(o.inflate(gap), *rect) {
				continue;
			}
			let dx = match x {
				Action::End if o.left >= start.right => start.right.max(o.left - gap) - rect.right,
				Action::Start if o.right <= start.left => start.left.min(o.right + gap) - rect.left,
				_ => 0,
			};
			let dy = match y {
				Action::End if o.top >= start.bottom => start.bottom.max(o.top - gap) - rect.bottom,
				Action::Start if o.bottom <= start.top => start.top.min(o.bottom + gap) - rect.top,
				_ => 0,
			};
			// 原来的缝可能比现在的间距小，往里缩的时候不能又推回起点。
			let dx = if x == Action::Start { dx.max(0) } else { dx.min(0) };
			let dy = if y == Action::Start { dy.max(0) } else { dy.min(0) };
			if dx != 0 && (dy == 0 || dx.abs() <= dy.abs()) {
				*(if x == Action::Start { &mut rect.left } else { &mut rect.right }) += dx;
				self.x = stop_line(true, x, *rect, other, snap, gap);
			} else if dy != 0 {
				*(if y == Action::Start { &mut rect.top } else { &mut rect.bottom }) += dy;
				self.y = stop_line(false, y, *rect, other, snap, gap);
			}
		}
	}
}

/// 退回来的边正好停在留出间距的位置才画线。
fn stop_line(x: bool, action: Action, rect: Rect, other: &Neighbor, snap: bool, gap: i32) -> Option<Choice> {
	let (span, reference) = (Span::of(rect, x), Span::of(other.bounds, x));
	let (line, edge) = if action == Action::Start { (reference.end + gap, span.start) } else { (reference.start - gap, span.end) };
	let target = Target { kind: Kind::NeighborGap, line, reference, second: Span::default() };
	(snap && other.visible && line == edge).then_some(Choice { start: span.start, end: span.end, target, distance: 0, held: false })
}

struct Axis<'a> {
	x: bool,
	action: Action,
	least: i32,
	gap: i32,
	grid: &'a [i32],
}

/// 一个方向上能吸到的位置，最后一个是不吸。
fn candidates(axis: &Axis, rect: Rect, options: &Options, neighbors: &[Neighbor], previous: Option<&Choice>) -> Vec<Choice> {
	let &Axis { x, action, least, gap, grid } = axis;
	let (raw, work) = (Span::of(rect, x), Span::of(options.work, x));
	let (near, release) = (scaled(CAPTURE, options.scale), scaled(RELEASE, options.scale));
	let whole = action == Action::Move;
	let (start, end) = (whole || action == Action::Start, whole || action == Action::End);
	let mut choices: Vec<Choice> = Vec::new();
	// 移动 `delta` 以后吸在 `target` 上。`distance` 是算作多远。
	let mut add = |delta: i32, distance: i32, target: Target| {
		let left = if start { raw.start + delta } else { raw.start };
		let right = if end { raw.end + delta } else { raw.end };
		if distance > release || (!whole && right - left < least) || left < work.start || right > work.end {
			return;
		}
		let held = previous.is_some_and(|p| p.target == target && (p.start, p.end) == (left, right));
		if distance <= (if held { release } else { near }) {
			choices.push(Choice { start: left, end: right, target, distance, held });
		}
	};
	let target = |kind, line, reference, second| Target { kind, line, reference, second };
	let none = Span::default();
	if options.edges && action != Action::Fixed {
		let mut align = |other: Span, screen: bool| {
			let mut margin = if screen { scaled(options.margin.clamp(0.0, 48.0), options.scale) } else { 0 };
			if whole && raw.size() + margin > work.size() {
				margin = 0;
			}
			let (low, high) = (other.start + margin, other.end - margin);
			let kind = if screen { Kind::Screen } else { Kind::Edge };
			// 在工作区边缘和留白线之间也吸到留白线，留白大的时候不用瞄得很准。
			if start {
				add(low - raw.start, (raw.start - raw.start.clamp(other.start, low.max(other.start))).abs(), target(kind, low, other, none));
			}
			if end {
				add(high - raw.end, (raw.end - raw.end.clamp(high.min(other.end), other.end)).abs(), target(kind, high, other, none));
			}
			if !options.align {
				return;
			}
			// 移动时中心对中心，调整大小时把拖着的边对到中心。
			let point = if whole { raw.center() } else if start { raw.start } else { raw.end };
			let delta = other.center() - point;
			add(delta, delta.abs(), target(Kind::Center, other.center(), other, none));
		};
		align(work, true);
		let near_by: Vec<Span> = neighbors.iter().filter(|n| n.visible && crosses(n.bounds, options.work)).map(|n| Span::of(n.bounds, x)).collect();
		// 只要基本的吸附时，留好间距叠放着的还能对齐边，远处的不管。
		near_by.iter().filter(|&&other| options.align || raw.beside(other, gap + release)).for_each(|&other| align(other, false));
		let (mut before, mut after): (Option<Span>, Option<Span>) = (None, None);
		for &other in &near_by {
			if !raw.beside(other, release) {
				continue;
			}
			// 间距比能吸上的距离还大时，直接拖到旁边分区的边上也吸得住，不会先钻进去再弹开。
			if start {
				let line = other.end + gap;
				add(line - raw.start, (raw.start - raw.start.clamp(other.end, line)).abs(), target(Kind::NeighborGap, line, other, none));
			}
			if end {
				let line = other.start - gap;
				add(line - raw.end, (raw.end - raw.end.clamp(line, other.start)).abs(), target(Kind::NeighborGap, line, other, none));
			}
			if options.align && raw.overlaps(other) {
				if other.end <= raw.start && before.is_none_or(|b| other.end > b.end) {
					before = Some(other);
				}
				if other.start >= raw.end && after.is_none_or(|a| other.start < a.start) {
					after = Some(other);
				}
			}
		}
		if let (Some(a), Some(b)) = (before, after) {
			// 夹在中间的，移动时两边的缝一样宽，调整大小时另一条边不动。
			let difference = (b.start - raw.end) - (raw.start - a.end);
			let delta = if whole { difference.div_euclid(2) } else { difference };
			let line = (if start { raw.start } else { raw.end }) + delta;
			add(delta, delta.abs(), target(Kind::EqualGap, line, a, b));
		}
		// 接在已经排好的两个外面，缝和它们之间的一样宽。
		let (mut earlier, mut later): (Option<Span>, Option<Span>) = (None, None);
		for &other in near_by.iter().filter(|&&other| raw.overlaps(other)) {
			if start && before.is_some_and(|l| other.end <= l.start && other.overlaps(l)) && earlier.is_none_or(|e| other.end > e.end) {
				earlier = Some(other);
			}
			if end && after.is_some_and(|r| other.start >= r.end && other.overlaps(r)) && later.is_none_or(|l| other.start < l.start) {
				later = Some(other);
			}
		}
		if let (Some(left), Some(previous)) = (before, earlier) {
			let line = left.end + left.start - previous.end;
			add(line - raw.start, (line - raw.start).abs(), target(Kind::EqualGap, line, previous, left));
		}
		if let (Some(right), Some(next)) = (after, later) {
			let line = right.start - (next.start - right.end);
			add(line - raw.end, (line - raw.end).abs(), target(Kind::EqualGap, line, right, next));
		}
	}
	if options.grid && (start != end) {
		for size in grid {
			let line = if start { raw.end - size } else { raw.start + size };
			let delta = line - if start { raw.start } else { raw.end };
			add(delta, delta.abs(), target(Kind::Grid, line, none, none));
		}
	}
	// 一样远时由类型和坐标决定，不能跟着分区的前后次序变。
	choices.sort_by_key(|c| (c.target.kind, c.target.line, c.start, c.target.reference.low, c.target.reference.high));
	choices.push(Choice { start: raw.start, end: raw.end, target: target(Kind::Free, 0, none, none), distance: 0, held: false });
	choices
}

/// 标间距的，还在同一排里才算数。
fn valid_gap(choice: &Choice, current: Span) -> bool {
	let t = &choice.target;
	let (a, b) = (t.reference, t.second);
	match t.kind {
		Kind::NeighborGap => current.overlaps(a),
		Kind::EqualGap => current.overlaps(a) && current.overlaps(b) && a.end < b.start && (current.end < a.start || current.start > b.end || current.start > a.end && current.end < b.start),
		Kind::Screen | Kind::Edge | Kind::Center | Kind::Grid | Kind::Free => true,
	}
}

/// 最后的范围还吸在 `choice` 上就把线加进去，不然就算没吸住。
fn add_guides(choice: Option<Choice>, x: bool, rect: Rect, work: Rect, guides: &mut Vec<Guide>) -> Option<Choice> {
	let current = Span::of(rect, x);
	let choice = choice.filter(|c| !c.is_free() && (c.start, c.end) == (current.start, current.end) && valid_gap(c, current))?;
	let t = &choice.target;
	let mut gap = |a: Span, b: Span| {
		let (low, high) = (a.low.max(b.low), a.high.min(b.high));
		if b.start > a.end && high > low {
			guides.push(Guide { horizontal: x, from: a.end, to: b.start, at: low + (high - low) / 2, gap: true });
		}
	};
	match t.kind {
		Kind::EqualGap => {
			let mut spans = [current, t.reference, t.second];
			spans.sort_by_key(|s| s.start);
			gap(spans[0], spans[1]);
			gap(spans[1], spans[2]);
		}
		Kind::NeighborGap if current.start >= t.reference.end => gap(t.reference, current),
		Kind::NeighborGap => gap(current, t.reference),
		Kind::Screen | Kind::Edge | Kind::Center | Kind::Grid | Kind::Free => {}
	}
	if !matches!(t.kind, Kind::Grid | Kind::EqualGap) {
		let area = Span::of(work, x);
		let from = area.low.max(current.low.min(t.reference.low));
		let to = area.high.min(current.high.max(t.reference.high));
		if to > from && (area.start..=area.end).contains(&t.line) {
			guides.push(Guide { horizontal: !x, from, to, at: t.line.min(area.end - 1), gap: false });
		}
	}
	Some(choice)
}

/// 一次排好几个分区的八种办法。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Arrange {
	Left,
	CenterX,
	Right,
	Top,
	CenterY,
	Bottom,
	SpreadX,
	SpreadY,
}

impl Arrange {
	pub const ALL: [Self; 8] = [Self::Left, Self::CenterX, Self::Right, Self::Top, Self::CenterY, Self::Bottom, Self::SpreadX, Self::SpreadY];

	/// 至少要选中几个。
	pub fn least(self) -> usize {
		if matches!(self, Self::SpreadX | Self::SpreadY) { 3 } else { 2 }
	}
}

/// 为什么排不了。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refusal {
	/// 选中的变了，或者不够。
	Selection,
	/// 没有完整地放在同一块屏幕里。
	WorkArea,
	/// 要挪动锁定的。
	Locked,
	NoSpace,
	Overlap,
}

/// 排好以后各自在哪里。有一个放不了就全都不动。每项是范围和有没有锁定，`obstacles` 是没选中的分区。
pub fn arrange(how: Arrange, zones: &[(Rect, bool)], work: Rect, obstacles: &[Rect]) -> Result<Vec<Rect>, Refusal> {
	if zones.len() < how.least() {
		return Err(Refusal::Selection);
	}
	if zones.iter().any(|z| !work.encloses(z.0)) {
		return Err(Refusal::WorkArea);
	}
	let horizontal = matches!(how, Arrange::Left | Arrange::CenterX | Arrange::Right | Arrange::SpreadX);
	let spans: Vec<Span> = zones.iter().map(|z| Span::of(z.0, horizontal)).collect();
	let first = spans.iter().map(|s| s.start).min().unwrap_or_default();
	let last = spans.iter().map(|s| s.end).max().unwrap_or_default();
	// 有锁定的就拿它当基准。
	let (from, to) = zones.iter().position(|z| z.1).map_or((first, last), |i| (spans[i].start, spans[i].end));
	let positions: Vec<i32> = match how {
		Arrange::SpreadX | Arrange::SpreadY => {
			let mut order: Vec<usize> = (0..spans.len()).collect();
			order.sort_by_key(|&i| (spans[i].start, spans[i].end));
			let remaining = last - first - spans.iter().map(|s| s.size()).sum::<i32>();
			// 首尾互相套住的，不靠换次序腾地方。
			if remaining < 0 || order.last().is_some_and(|&i| spans[i].end != last) {
				return Err(Refusal::NoSpace);
			}
			let (mut positions, mut next) = (vec![0; spans.len()], first);
			for (n, &i) in order.iter().enumerate() {
				// 按累计的比例取整，相邻的缝最多差 1 像素，最后一个正好在原处。
				positions[i] = next + (f64::from(remaining) * n as f64 / (order.len() - 1) as f64).round_ties_even() as i32;
				next += spans[i].size();
			}
			positions
		}
		Arrange::Left | Arrange::Top => vec![from; spans.len()],
		Arrange::Right | Arrange::Bottom => spans.iter().map(|s| to - s.size()).collect(),
		Arrange::CenterX | Arrange::CenterY => spans.iter().map(|s| from + (to - from - s.size()).div_euclid(2)).collect(),
	};
	let mut targets: Vec<Rect> = Vec::with_capacity(zones.len());
	for ((&(bounds, locked), span), to) in zones.iter().zip(&spans).zip(positions) {
		let by = to - span.start;
		if by != 0 && locked {
			return Err(Refusal::Locked);
		}
		let target = if horizontal { bounds.offset(by, 0) } else { bounds.offset(0, by) };
		if !work.encloses(target) {
			return Err(Refusal::NoSpace);
		}
		if obstacles.iter().chain(&targets).any(|&o| crosses(target, o)) {
			return Err(Refusal::Overlap);
		}
		targets.push(target);
	}
	Ok(targets)
}

#[cfg(test)]
mod tests {
	use super::*;

	const NONE: Sides = Sides { left: false, top: false, right: false, bottom: false };
	const RIGHT: Sides = Sides { right: true, ..NONE };
	const CORNER: Sides = Sides { right: true, bottom: true, ..NONE };
	const LEAST: (i32, i32) = (120, 32);

	fn options() -> Options {
		Options { work: Rect::new(0, 0, 1200, 900), scale: 1.0, gap: 8.0, margin: 0.0, edges: true, align: true, grid: true }
	}

	/// 只有基本的吸附。
	fn basic() -> Options {
		Options { align: false, ..options() }
	}

	fn paused() -> Options {
		Options { edges: false, grid: false, gap: 0.0, ..options() }
	}

	fn at(x: i32, y: i32) -> Rect {
		Rect::new(x, y, 160, 100)
	}

	fn seen(list: &[Rect]) -> Vec<Neighbor> {
		list.iter().map(|&bounds| Neighbor { bounds, visible: true }).collect()
	}

	fn moved(snap: &mut Snap, raw: Rect, others: &[Rect], options: Options) -> (Rect, Vec<Guide>) {
		snap.resolve(&Drag { start: raw, raw, sides: NONE, least: LEAST, grid: (&[], &[]), rolled: false }, &options, &seen(others), |_| true)
	}

	fn sized(snap: &mut Snap, start: Rect, raw: Rect, sides: Sides, others: &[Rect], options: Options, widths: &[i32]) -> (Rect, Vec<Guide>) {
		snap.resolve(&Drag { start, raw, sides, least: LEAST, grid: (widths, &[]), rolled: false }, &options, &seen(others), |_| true)
	}

	fn gaps(guides: &[Guide], size: i32) -> usize {
		guides.iter().filter(|g| g.gap && g.to - g.from == size).count()
	}

	/// 每次都一样的随机数，不含 `to`。
	struct Dice(u64);

	impl Dice {
		fn roll(&mut self, from: i32, to: i32) -> i32 {
			self.0 = self.0.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
			from + ((self.0 >> 33) % (to - from) as u64) as i32
		}
	}

	#[test]
	fn a_drag_starts_from_where_it_was() {
		assert_eq!(proposed(at(80, 90), NONE, Point { x: 17, y: -28 }, LEAST), at(97, 62));
		for n in 1..16 {
			let sides = Sides { left: n & 1 != 0, top: n & 2 != 0, right: n & 4 != 0, bottom: n & 8 != 0 };
			let r = proposed(at(80, 90), sides, Point { x: 1000, y: -1000 }, LEAST);
			assert!(r.width() >= 120 && r.height() >= 32, "{sides:?}");
			assert!((r.left == 80 || r.right == 240) && (r.top == 90 || r.bottom == 190), "{sides:?}");
		}
	}

	#[test]
	fn it_holds_on_until_clearly_pulled_away() {
		let mut snap = Snap::default();
		let others = [at(100, 50), at(115, 650)];
		let (r, guides) = moved(&mut snap, at(104, 270), &others, options());
		assert!(r.left == 100 && guides.iter().any(|g| !g.horizontal && g.at == 100));
		// 越过更近的也不换，拉开了才换。
		assert_eq!(moved(&mut snap, at(116, 270), &others, options()).0.left, 100);
		assert_eq!(moved(&mut snap, at(119, 270), &others, options()).0.left, 115);
		// 按住 Ctrl 时不吸，松开又吸上。
		let (r, guides) = moved(&mut snap, at(117, 270), &others, paused());
		assert!(r.left == 117 && guides.is_empty());
		assert_eq!(moved(&mut snap, at(103, 270), &others, options()).0.left, 100);
	}

	#[test]
	fn a_tie_does_not_depend_on_the_order() {
		let (a, b) = (at(125, 50), at(115, 650));
		assert_eq!(moved(&mut Snap::default(), at(120, 270), &[a, b], options()).0, moved(&mut Snap::default(), at(120, 270), &[b, a], options()).0);
	}

	#[test]
	fn centers_line_up() {
		let (r, guides) = moved(&mut Snap::default(), Rect::new(517, 356, 161, 180), &[], options());
		assert!((r.left, r.top) == (520, 360) && guides.len() == 2);
		let (r, guides) = moved(&mut Snap::default(), at(315, 216), &[Rect::new(300, 600, 200, 100)], options());
		assert!(r.left == 320 && guides.iter().any(|g| g.at == 400));
	}

	#[test]
	fn nothing_is_shown_where_it_cannot_stay() {
		let mut snap = Snap::default();
		// 藏着的不吸。
		let hidden = [Neighbor { bounds: at(300, 600), visible: false }];
		let drag = Drag { start: at(312, 216), raw: at(312, 216), sides: NONE, least: LEAST, grid: (&[], &[]), rolled: false };
		let (r, guides) = snap.resolve(&drag, &options(), &hidden, |_| true);
		assert!(r.left == 312 && guides.is_empty());
		// 压着别的分区，或者一起拖的跟不过去。
		let (r, guides) = moved(&mut snap, at(105, 220), &[at(100, 220)], options());
		assert!(r.left == 105 && guides.is_empty());
		let drag = Drag { start: at(105, 220), raw: at(105, 220), ..drag };
		let (r, guides) = snap.resolve(&drag, &options(), &seen(&[at(100, 50), at(115, 650)]), |_| false);
		assert!(r.left == 105 && guides.is_empty());
	}

	#[test]
	fn margins_and_gaps_scale_on_their_own() {
		let work = Rect::new(-1920, -400, 1920, 1040);
		for scale in [1.0, 1.25, 1.5, 2.0] {
			let mut snap = Snap::default();
			let options = Options { scale, work, margin: 32.0, ..options() };
			let (margin, gap) = ((32.0 * scale) as i32, (8.0 * scale) as i32);
			let (r, _) = moved(&mut snap, at(-1920, -400), &[], options);
			assert_eq!((r.left, r.top), (-1920 + margin, -400 + margin));
			let (r, _) = moved(&mut snap, at(-160, 540), &[], options);
			assert_eq!((r.right, r.bottom), (-margin, 640 - margin));
			let (r, guides) = moved(&mut snap, at(-1418 + gap, -100), &[at(-1580, -100)], options);
			assert!(r.left == -1420 + gap && gaps(&guides, gap) == 1);
		}
	}

	#[test]
	fn gaps_even_out() {
		let mut snap = Snap::default();
		let row = [at(30, 120), at(430, 120)];
		let (r, guides) = moved(&mut snap, at(231, 120), &row, options());
		assert!(r.left == 230 && gaps(&guides, 40) == 2);
		let (r, guides) = moved(&mut snap, at(826, 120), &row, options());
		assert!(r.left == 830 && gaps(&guides, 240) == 2);
		let (r, guides) = moved(&mut snap, at(800, 235), &[at(800, 80), at(800, 380)], options());
		assert!(r.top == 230 && gaps(&guides, 50) == 2);
		let (r, guides) = sized(&mut snap, Rect::new(230, 120, 130, 100), Rect::new(230, 120, 157, 100), RIGHT, &row, options(), &[]);
		assert!(r.right == 390 && guides.iter().filter(|g| g.gap).count() == 2);
		// 间距比能吸上的距离还大，贴着旁边的分区也吸得住。
		let (r, guides) = moved(&mut Snap::default(), at(262, 200), &[at(100, 200)], Options { gap: 24.0, ..options() });
		assert!(r.left == 284 && gaps(&guides, 24) == 1);
	}

	#[test]
	fn resizing_uses_whole_columns() {
		let mut snap = Snap::default();
		let start = at(80, 90);
		let (r, guides) = sized(&mut snap, start, Rect::new(80, 90, 213, 100), RIGHT, &[], options(), &[216]);
		assert!(r.right == 296 && guides.is_empty());
		let (r, guides) = sized(&mut snap, start, Rect::new(80, 90, 225, 100), RIGHT, &[at(145, 420)], options(), &[216]);
		assert!(r.right == 296 && guides.is_empty());
		assert_eq!(sized(&mut snap, start, Rect::new(80, 90, 217, 100), RIGHT, &[], paused(), &[216]).0.right, 297);
	}

	#[test]
	fn resizing_stops_at_neighbors() {
		let mut snap = Snap::default();
		let (start, near) = (at(80, 90), at(300, 90));
		let long = Rect::new(80, 90, 254, 100);
		let (r, guides) = sized(&mut snap, start, long, RIGHT, &[near], options(), &[255]);
		assert!(r.right == 292 && gaps(&guides, 8) == 1 && guides.iter().all(|g| g.horizontal || g.at == 292));
		// 按住 Ctrl 时可以紧贴，还是不能压住。
		let (r, guides) = sized(&mut snap, start, long, RIGHT, &[near], paused(), &[]);
		assert!(r.right == 300 && guides.is_empty());
		// 原来的缝比间距小，往里缩不会被推回去。
		let off = Options { edges: false, grid: false, ..options() };
		assert_eq!(sized(&mut snap, start, Rect::new(80, 90, 158, 100), RIGHT, &[at(241, 90)], off, &[]).0.right, 238);
		let (r, _) = sized(&mut snap, start, Rect::new(80, 90, 248, 162), CORNER, &[at(300, 250)], off, &[]);
		assert_eq!((r.right, r.bottom), (328, 242));
		// 原来就叠着的，不画线。
		assert!(sized(&mut snap, start, Rect::new(80, 90, 169, 100), RIGHT, &[at(200, 90), at(92, 400)], options(), &[]).1.is_empty());
	}

	#[test]
	fn an_edge_in_the_taskbar_stops_at_the_work_area() {
		let work = options().work;
		let r = limit_sizing(Rect { left: -12, top: -20, right: 900, bottom: 710 }, Sides { left: true, top: true, ..NONE }, work, LEAST);
		assert_eq!((r.left, r.top), (0, 0));
		let r = limit_sizing(Rect { left: 30, top: 30, right: 1220, bottom: 955 }, CORNER, work, LEAST);
		let (r, _) = sized(&mut Snap::default(), at(80, 90), r, CORNER, &[], Options { margin: 28.0, ..options() }, &[]);
		assert_eq!((r.right, r.bottom), (1172, 872));
	}

	#[test]
	fn the_screen_edge_wins_over_a_neighbor() {
		let mut snap = Snap::default();
		let others = [at(179, 210), at(184, 580)];
		assert_eq!([2, 12, 20].map(|x| moved(&mut snap, at(x, 210), &others, options()).0.left), [0, 0, 11]);
	}

	#[test]
	fn basic_snapping_keeps_to_the_screen_and_those_beside_it() {
		let place = |raw: Rect, others: &[Rect], options: Options| moved(&mut Snap::default(), raw, others, options).0;
		// 屏幕边缘和留白，相邻的留好间距。
		assert_eq!((place(at(5, 790), &[], basic()).left, place(at(5, 790), &[], basic()).bottom), (0, 900));
		assert_eq!(place(at(20, 300), &[], Options { margin: 24.0, ..basic() }).left, 24);
		let r = place(at(264, 205), &[at(100, 200)], basic());
		assert_eq!((r.left, r.top), (268, 200));
		// 上下叠放的对齐左右两边，隔得再远一点就不对齐了。
		for (options, far) in [(basic(), 26), (Options { gap: 24.0, ..basic() }, 42), (Options { scale: 1.5, ..basic() }, 39)] {
			assert_eq!(place(at(305, 300 + far), &[at(300, 200)], options).left, 300);
			assert_eq!(place(at(305, 301 + far), &[at(300, 200)], options).left, 305);
			assert_eq!(place(at(305, 100 - far), &[at(300, 200)], options).left, 300);
			assert_eq!(place(at(305, 99 - far), &[at(300, 200)], options).left, 305);
		}
		// 屏幕中心、分区中心、等间距都不吸，打开以后才吸。
		let scenes: [(Rect, Vec<Rect>); 5] = [
			(Rect::new(517, 356, 161, 180), vec![]),
			(at(315, 208), vec![Rect::new(300, 100, 200, 100)]),
			(at(235, 120), vec![at(30, 120), at(430, 120)]),
			(at(826, 120), vec![at(30, 120), at(430, 120)]),
			(at(104, 270), vec![at(100, 50)]),
		];
		for (raw, others) in scenes {
			assert_eq!(place(raw, &others, basic()), raw, "{raw:?}");
			assert_ne!(place(raw, &others, options()), raw, "{raw:?}");
		}
		// 调整大小时一样，还是停在旁边分区的前面。
		let start = at(80, 90);
		assert_eq!(sized(&mut Snap::default(), start, Rect::new(80, 90, 516, 100), RIGHT, &[], basic(), &[]).0.right, 596);
		assert_eq!(sized(&mut Snap::default(), start, Rect::new(80, 90, 516, 100), RIGHT, &[], options(), &[]).0.right, 600);
		assert_eq!(sized(&mut Snap::default(), start, Rect::new(80, 90, 254, 100), RIGHT, &[at(300, 90)], basic(), &[255]).0.right, 292);
		assert_eq!(sized(&mut Snap::default(), start, Rect::new(80, 90, 213, 100), RIGHT, &[], basic(), &[216]).0.right, 296);
	}

	#[test]
	fn basic_snapping_never_uses_anything_else() {
		let mut dice = Dice(20_261_229);
		let (mut snap, mut seen_kinds) = (Snap::default(), std::collections::BTreeSet::new());
		for i in 0..4000 {
			let options = Options { scale: 1.0 + f64::from(i % 5) * 0.25, gap: f64::from(dice.roll(0, 25)), margin: f64::from(dice.roll(0, 49)), ..basic() };
			let others: Vec<Rect> = (0..6).map(|_| Rect::new(dice.roll(0, 1000), dice.roll(0, 700), dice.roll(120, 300), dice.roll(50, 150))).collect();
			let (x, y) = (dice.roll(0, 3), dice.roll(0, 3));
			let sides = Sides { left: x == 1, right: x == 2, top: y == 1, bottom: y == 2 };
			let start = at(80, 90);
			let raw = proposed(start, sides, Point { x: dice.roll(-100, 950), y: dice.roll(-110, 682) }, LEAST);
			let drag = Drag { start, raw, sides, least: LEAST, grid: (&[190, 260, 330, 400], &[180, 260, 340]), rolled: false };
			snap.resolve(&drag, &options, &seen(&others), |_| true);
			let reach = scaled(options.gap, options.scale) + scaled(RELEASE, options.scale);
			for (choice, x) in [(snap.x, true), (snap.y, false)].into_iter().filter_map(|(c, x)| Some((c?, x))) {
				seen_kinds.insert(choice.target.kind);
				match choice.target.kind {
					Kind::Edge => assert!(Span::of(raw, x).beside(choice.target.reference, reach)),
					Kind::Screen | Kind::NeighborGap | Kind::Grid => {}
					other => panic!("不该吸到 {other:?}"),
				}
			}
		}
		assert_eq!(seen_kinds.into_iter().collect::<Vec<_>>(), [Kind::Screen, Kind::NeighborGap, Kind::Edge, Kind::Grid]);
	}

	#[test]
	fn guides_only_mark_where_it_lands() {
		let mut dice = Dice(20_261_226);
		let mut snap = Snap::default();
		let work = options().work;
		for i in 0..4000 {
			let options = Options { scale: 1.0 + f64::from(i % 5) * 0.25, gap: f64::from(dice.roll(0, 25)), margin: f64::from(dice.roll(0, 49)), ..options() };
			let others: Vec<Rect> = (0..10).map(|_| Rect::new(dice.roll(0, 1000), dice.roll(0, 700), dice.roll(120, 300), dice.roll(50, 150))).collect();
			let (x, y) = (dice.roll(0, 3), dice.roll(0, 3));
			let sides = Sides { left: x == 1, right: x == 2, top: y == 1, bottom: y == 2 };
			let start = at(80, 90);
			let raw = proposed(start, sides, Point { x: dice.roll(-100, 950), y: dice.roll(-110, 682) }, LEAST);
			let drag = Drag { start, raw, sides, least: LEAST, grid: (&[190, 260, 330, 400], &[180, 260, 340]), rolled: false };
			let (r, guides) = snap.resolve(&drag, &options, &seen(&others), |_| true);
			assert!(r.width() >= 120 && r.height() >= 32);
			assert!(sides.any() || (r.width(), r.height()) == (raw.width(), raw.height()));
			assert!(guides.is_empty() || !others.iter().any(|&o| crosses(o, r)));
			for g in guides {
				let (low, high, last) = if g.horizontal { (r.top, r.bottom, work.bottom - 1) } else { (r.left, r.right, work.right - 1) };
				assert!(g.to > g.from && (g.gap || [low, high.min(last), low + (high - low) / 2].contains(&g.at)));
			}
		}
	}

	fn plan(how: Arrange, zones: &[(Rect, bool)]) -> Result<Vec<Rect>, Refusal> {
		arrange(how, zones, options().work, &[])
	}

	#[test]
	fn zones_line_up() {
		let column = [(at(80, 100), false), (Rect::new(148, 300, 240, 100), false)];
		let row = [(Rect::new(80, 100, 160, 32), false), (Rect::new(430, 180, 160, 120), false)];
		assert!(plan(Arrange::Left, &column).unwrap().iter().all(|r| r.left == 80));
		assert!(plan(Arrange::Right, &column).unwrap().iter().all(|r| r.right == 388));
		assert!(plan(Arrange::CenterX, &column).unwrap().iter().all(|r| r.left + r.right == 468));
		assert!(plan(Arrange::Top, &row).unwrap().iter().all(|r| r.top == 100));
		assert!(plan(Arrange::Bottom, &row).unwrap().iter().all(|r| r.bottom == 300));
		assert!(plan(Arrange::CenterY, &row).unwrap().iter().all(|r| r.top + r.bottom == 400));
		// 锁定的不动，别的跟它对齐。
		assert_eq!(plan(Arrange::Left, &[(at(30, 30), false), (at(90, 200), true)]).unwrap()[0].left, 90);
	}

	#[test]
	fn zones_spread_evenly() {
		let r = plan(Arrange::SpreadX, &[(at(820, 50), true), (Rect::new(20, 50, 150, 100), false), (Rect::new(430, 50, 231, 100), false)]).unwrap();
		assert!(r[0].left == 820 && r[1].left == 20 && ((r[2].left - 170) - (820 - r[2].right)).abs() == 1);
		let mut dice = Dice(7);
		for _ in 0..500 {
			let zones: Vec<_> = (0..dice.roll(3, 9)).map(|n| (Rect::new(10 + n * 140, 80, dice.roll(70, 138), 100), false)).collect();
			let r = plan(Arrange::SpreadX, &zones).unwrap();
			let gaps: Vec<i32> = r.windows(2).map(|w| w[1].left - w[0].right).collect();
			let (least, most) = (gaps.iter().min().unwrap(), gaps.iter().max().unwrap());
			assert!(*least >= 0 && most - least <= 1);
			assert!(r[0] == zones[0].0 && r.last().unwrap() == &zones.last().unwrap().0);
		}
	}

	#[test]
	fn all_stay_when_one_cannot_move() {
		for how in Arrange::ALL {
			assert_eq!(plan(how, &[(at(0, 0), false)]), Err(Refusal::Selection));
		}
		let two = |a: Rect, b: Rect| [(a, false), (b, false)];
		assert_eq!(plan(Arrange::SpreadX, &two(at(0, 0), at(400, 0))), Err(Refusal::Selection));
		assert_eq!(plan(Arrange::Left, &[(at(30, 30), true), (at(90, 200), true)]), Err(Refusal::Locked));
		assert_eq!(plan(Arrange::SpreadX, &[(at(10, 10), false), (at(240, 260), true), (at(810, 500), false)]), Err(Refusal::Locked));
		assert_eq!(plan(Arrange::CenterX, &[(Rect::new(0, 0, 120, 100), true), (Rect::new(200, 200, 300, 100), false)]), Err(Refusal::NoSpace));
		assert_eq!(plan(Arrange::SpreadX, &[(at(10, 10), false), (at(40, 260), false), (at(100, 500), false)]), Err(Refusal::NoSpace));
		assert_eq!(plan(Arrange::Left, &two(at(-800, 10), at(500, 200))), Err(Refusal::WorkArea));
		assert_eq!(plan(Arrange::Left, &two(at(30, 100), at(400, 120))), Err(Refusal::Overlap));
		assert_eq!(arrange(Arrange::Left, &two(at(80, 100), at(148, 300)), options().work, &[Rect::new(0, 300, 120, 100)]), Err(Refusal::Overlap));
	}
}
