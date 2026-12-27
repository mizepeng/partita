//! 分区摆在哪里：吸附、调整大小、找空位、换显示器和换缩放比例以后的位置。规则与 WPF 版一致，坐标都是屏幕物理像素。

use crate::desktop::layout::Monitor;
use crate::frame::{Sides, reveal};
use crate::model::{Metrics, Point, Rect};
use crate::settings::RollEdge;

/// 可以吸附的四组线。
#[derive(Debug, Default)]
pub struct Lines {
	pub left: Vec<i32>,
	pub right: Vec<i32>,
	pub top: Vec<i32>,
	pub bottom: Vec<i32>,
}

impl Lines {
	/// 工作区的边，以及旁边分区的边和隔着间距的邻接线。离得远的分区不算，免得被它的延长线吸住。
	pub fn collect(rect: Rect, work: Rect, others: &[Rect], gap: i32, near: i32) -> Self {
		let mut lines = Self { left: vec![work.left], right: vec![work.right], top: vec![work.top], bottom: vec![work.bottom] };
		for o in others {
			if rect.top < o.bottom + near && o.top < rect.bottom + near {
				lines.left.extend([o.left, o.right + gap]);
				lines.right.extend([o.right, o.left - gap]);
			}
			if rect.left < o.right + near && o.left < rect.right + near {
				lines.top.extend([o.top, o.bottom + gap]);
				lines.bottom.extend([o.bottom, o.top - gap]);
			}
		}
		lines
	}
}

/// 离 `edge` 最近的线差多少，都超过 `threshold` 时为空。
fn snap(edge: i32, lines: &[i32], threshold: i32) -> Option<i32> {
	lines.iter().map(|line| line - edge).filter(|d| d.abs() <= threshold).min_by_key(|d| d.abs())
}

fn closer(a: Option<i32>, b: Option<i32>) -> i32 {
	match (a, b) {
		(Some(a), Some(b)) => if a.abs() <= b.abs() { a } else { b },
		(a, b) => a.or(b).unwrap_or(0),
	}
}

/// 把整个分区吸到最近的线上。
pub fn snap_move(rect: Rect, lines: &Lines, threshold: i32) -> Rect {
	let dx = closer(snap(rect.left, &lines.left, threshold), snap(rect.right, &lines.right, threshold));
	let dy = closer(snap(rect.top, &lines.top, threshold), snap(rect.bottom, &lines.bottom, threshold));
	rect.offset(dx, dy)
}

/// 拖着 `sides` 这几条边，鼠标离起点 `moved` 时的范围。
///
/// 总是从拖动前的范围算起，不拿上一次的结果累加，吸住以后才拖得开。`least` 是最小的宽高。
pub fn resize(start: Rect, sides: Sides, moved: Point, lines: &Lines, threshold: i32, least: (i32, i32)) -> Rect {
	let mut r = start;
	let pull = |edge: &mut i32, on: bool, by: i32, lines: &[i32]| {
		if on {
			*edge += by;
			*edge += snap(*edge, lines, threshold).unwrap_or(0);
		}
	};
	pull(&mut r.left, sides.left, moved.x, &lines.left);
	pull(&mut r.right, sides.right, moved.x, &lines.right);
	pull(&mut r.top, sides.top, moved.y, &lines.top);
	pull(&mut r.bottom, sides.bottom, moved.y, &lines.bottom);
	if r.width() < least.0 {
		if sides.left { r.left = r.right - least.0 } else { r.right = r.left + least.0 }
	}
	if r.height() < least.1 {
		if sides.top { r.top = r.bottom - least.1 } else { r.bottom = r.top + least.1 }
	}
	r
}

/// 调整大小时碰到旁边的分区就停住，留出间距，最多退回拖动前的位置。拖动前就叠在一起的不管。
pub fn stop_at_neighbors(start: Rect, mut r: Rect, sides: Sides, others: &[Rect], gap: i32) -> Rect {
	for o in others {
		if o.intersect(start).is_some() || o.inflate(gap).intersect(r).is_none() {
			continue;
		}
		let right = if sides.right && o.left >= start.right { r.right - start.right.max(o.left - gap) } else { 0 };
		let left = if sides.left && o.right <= start.left { start.left.min(o.right + gap) - r.left } else { 0 };
		let bottom = if sides.bottom && o.top >= start.bottom { r.bottom - start.bottom.max(o.top - gap) } else { 0 };
		let top = if sides.top && o.bottom <= start.top { start.top.min(o.bottom + gap) - r.top } else { 0 };
		// 同时压住两条边时，退得少的那条停住。
		match [right, left, bottom, top].into_iter().filter(|&p| p > 0).min() {
			Some(pull) if pull == right => r.right -= pull,
			Some(pull) if pull == left => r.left += pull,
			Some(pull) if pull == bottom => r.bottom -= pull,
			Some(pull) => r.top += pull,
			None => {}
		}
	}
	r
}

/// 收进工作区，大小不变。比工作区还大时靠左上对齐。
pub fn pull_inside(rect: Rect, work: Rect) -> Rect {
	let left = rect.left.min(work.right - rect.width()).max(work.left);
	let top = rect.top.min(work.bottom - rect.height()).max(work.top);
	Rect::new(left, top, rect.width(), rect.height())
}

/// `rect` 压住别的分区时，在工作区里找最近的空位，留出间距。没压住就原样返回，放不下时为空。
pub fn free_spot(rect: Rect, others: &[Rect], work: Rect, gap: i32) -> Option<Rect> {
	let clear = |r: Rect| !others.iter().any(|o| o.intersect(r).is_some());
	if clear(rect) {
		return Some(rect);
	}
	let (width, height) = (rect.width(), rect.height());
	let (most_left, most_top) = (work.left.max(work.right - width), work.top.max(work.bottom - height));
	let mut lefts = vec![rect.left.clamp(work.left, most_left), work.left, most_left];
	let mut tops = vec![rect.top.clamp(work.top, most_top), work.top, most_top];
	for o in others {
		lefts.extend([o.right + gap, o.left - gap - width]);
		tops.extend([o.bottom + gap, o.top - gap - height]);
	}
	let tops: Vec<i32> = tops.into_iter().filter(|y| (work.top..=most_top).contains(y)).collect();
	let distance = |r: &Rect| square(r.left - rect.left) + square(r.top - rect.top);
	lefts
		.into_iter()
		.filter(|x| (work.left..=most_left).contains(x))
		.flat_map(|x| tops.iter().map(move |&y| Rect::new(x, y, width, height)))
		.filter(|&r| clear(r))
		.min_by_key(distance)
}

fn square(value: i32) -> i64 {
	i64::from(value) * i64::from(value)
}

/// 几个分区保持相对位置一起挪，全都不压住别的分区、不出工作区的最小位移。`works` 是它们各自所在的工作区。放不下时为空。
pub fn free_offset(moving: &[Rect], works: &[Rect], others: &[Rect], gap: i32) -> Option<Point> {
	let range = |f: fn(&Rect, &Rect) -> i32| moving.iter().zip(works).map(move |(r, w)| f(r, w));
	let (min_x, max_x) = (range(|r, w| w.left - r.left).max()?, range(|r, w| w.right - r.right).min()?);
	let (min_y, max_y) = (range(|r, w| w.top - r.top).max()?, range(|r, w| w.bottom - r.bottom).min()?);
	if min_x > max_x || min_y > max_y {
		return None;
	}
	let mut xs = vec![0.clamp(min_x, max_x), min_x, max_x];
	let mut ys = vec![0.clamp(min_y, max_y), min_y, max_y];
	for r in moving {
		for o in others {
			xs.extend([o.right + gap - r.left, o.left - gap - r.right]);
			ys.extend([o.bottom + gap - r.top, o.top - gap - r.bottom]);
		}
	}
	let ys: Vec<i32> = ys.into_iter().filter(|y| (min_y..=max_y).contains(y)).collect();
	let clear = |d: &Point| !moving.iter().any(|r| others.iter().any(|o| o.intersect(r.offset(d.x, d.y)).is_some()));
	xs.into_iter()
		.filter(|x| (min_x..=max_x).contains(x))
		.flat_map(|x| ys.iter().map(move |&y| Point { x, y }))
		.filter(clear)
		.min_by_key(|d| square(d.x) + square(d.y))
}

/// 新分区默认的大小，DIP。
pub const DEFAULT_SIZE: (f32, f32) = (340.0, 240.0);

/// 新分区放在哪里：按列找第一块空地，左边让出一列给桌面图标，都满了就放在中间。
pub fn free_slot(work: Rect, scale: f32, others: &[Rect]) -> Rect {
	let (width, height) = ((DEFAULT_SIZE.0 * scale) as i32, (DEFAULT_SIZE.1 * scale) as i32);
	let gap = (16.0 * scale) as i32;
	let taken: Vec<Rect> = others.iter().map(|o| o.inflate(gap - 1)).collect();
	let steps = |from: i32, to: i32| (from..=to).step_by(gap.max(1) as usize);
	steps(work.left + (110.0 * scale) as i32, work.right - gap - width)
		.flat_map(|x| steps(work.top + gap, work.bottom - gap - height).map(move |y| Rect::new(x, y, width, height)))
		.find(|r| !taken.iter().any(|t| t.intersect(*r).is_some()))
		.unwrap_or_else(|| Rect::new((work.left + work.right - width) / 2, (work.top + work.bottom - height) / 2, width, height))
}

/// 离屏幕边这么近算贴着，DIP。
const DOCK: f32 = 24.0;

fn is_near(edge: i32, screen: i32, near: i32) -> bool {
	(edge - screen).abs() <= near
}

/// 没有指定卷起方向时标题栏放在哪边：贴着上边或下边时上下收，只贴着左右边时左右收，不贴边时在上面。
pub fn auto_edge(rect: Rect, work: Rect, scale: f32) -> RollEdge {
	let near = (DOCK * scale) as i32;
	if is_near(rect.top, work.top, near) {
		RollEdge::Top
	} else if is_near(rect.bottom, work.bottom, near) {
		RollEdge::Bottom
	} else if is_near(rect.left, work.left, near) {
		RollEdge::Left
	} else if is_near(rect.right, work.right, near) {
		RollEdge::Right
	} else {
		RollEdge::Top
	}
}

/// 收起的那一条被拖到 `strip` 以后该收向哪边。
pub fn strip_edge(strip: Rect, edge: RollEdge, work: Rect, scale: f32) -> RollEdge {
	let near = (DOCK * scale) as i32;
	match edge {
		RollEdge::Left | RollEdge::Right if is_near(strip.left, work.left, near) => RollEdge::Left,
		RollEdge::Left | RollEdge::Right if is_near(strip.right, work.right, near) => RollEdge::Right,
		RollEdge::Left | RollEdge::Right => edge,
		RollEdge::Top | RollEdge::Bottom if is_near(strip.bottom, work.bottom, near) => RollEdge::Bottom,
		RollEdge::Top | RollEdge::Bottom => RollEdge::Top,
	}
}

/// 从标签组里拆出来的分区放在哪里：标题栏那一条的中间对着鼠标，不超出工作区。
pub fn detached(work: Rect, size: (i32, i32), edge: RollEdge, strip: i32, cursor: Point) -> Rect {
	let whole = Rect::new(0, 0, size.0, size.1);
	let middle = reveal(whole, edge, strip).middle();
	pull_inside(whole.offset(cursor.x - middle.x, cursor.y - middle.y), work)
}

/// 看得见的是 `shown`、展开以后有 `size` 这么大、收向 `edge` 时，展开以后的范围。
pub const fn expanded(shown: Rect, size: (i32, i32), edge: RollEdge) -> Rect {
	let left = if matches!(edge, RollEdge::Right) { shown.right - size.0 } else { shown.left };
	let top = if matches!(edge, RollEdge::Bottom) { shown.bottom - size.1 } else { shown.top };
	Rect::new(left, top, size.0, size.1)
}

/// 卷起的分区悬停时临时展开的范围：从收向的一侧往里展开，另一侧不超出工作区，至少有三条标题栏那么长。
pub fn hover_extent(bounds: Rect, edge: RollEdge, work: Rect, strip: i32) -> i32 {
	let room = match edge {
		RollEdge::Top => work.bottom - bounds.top,
		RollEdge::Bottom => bounds.bottom - work.top,
		RollEdge::Left => work.right - bounds.left,
		RollEdge::Right => bounds.right - work.left,
	};
	let whole = if matches!(edge, RollEdge::Left | RollEdge::Right) { bounds.width() } else { bounds.height() };
	whole.min(room).max(3 * strip)
}

/// 框选分区时实际判定的范围：贴近工作区边缘的边当作已经到了边缘，再往外放宽一点。
pub fn band_reach(band: Rect, work: Rect, scale: f32) -> Rect {
	let near = (DOCK * scale) as i32;
	let r = Rect {
		left: if band.left - work.left <= near { band.left.min(work.left) } else { band.left },
		top: if band.top - work.top <= near { band.top.min(work.top) } else { band.top },
		right: if work.right - band.right <= near { band.right.max(work.right) } else { band.right },
		bottom: if work.bottom - band.bottom <= near { band.bottom.max(work.bottom) } else { band.bottom },
	};
	r.inflate((8.0 * scale).round() as i32)
}

/// 离工作区边缘很近时整个挪过去贴住。
pub fn dock(rect: Rect, work: Rect, scale: f32) -> Rect {
	let near = (DOCK * scale) as i32;
	let axis = |start: i32, end: i32, from: i32, to: i32| {
		if is_near(start, from, near) { from - start } else if is_near(end, to, near) { to - end } else { 0 }
	};
	rect.offset(axis(rect.left, rect.right, work.left, work.right), axis(rect.top, rect.bottom, work.top, work.bottom))
}

/// 离这一点最近的显示器是第几个。
pub fn nearest_display(displays: impl IntoIterator<Item = Rect>, p: Point) -> Option<usize> {
	let distance = |r: &Rect| square((r.left - p.x).max(p.x - (r.right - 1)).max(0)) + square((r.top - p.y).max(p.y - (r.bottom - 1)).max(0));
	displays.into_iter().enumerate().min_by_key(|(_, r)| distance(r)).map(|(i, _)| i)
}

/// 一个范围算在哪个显示器上：占得最多的那个，都没碰到时是最近的。
pub fn monitor_of(monitors: &[Monitor], rect: Rect) -> Option<usize> {
	let shared = |m: &Monitor| m.area.intersect(rect).map_or(0, |r| i64::from(r.width()) * i64::from(r.height()));
	let distance = |m: &Monitor| square((m.area.left - rect.right).max(rect.left - m.area.right).max(0)) + square((m.area.top - rect.bottom).max(rect.top - m.area.bottom).max(0));
	(0..monitors.len()).min_by_key(|&i| (-shared(&monitors[i]), distance(&monitors[i])))
}

/// 当前的显示器组合，显示器增减、改分辨率、调整排列都会变。
pub fn display_key(areas: &[Rect]) -> String {
	let mut areas = areas.to_vec();
	areas.sort_by_key(|r| (r.left, r.top));
	areas.iter().map(|r| format!("{},{},{},{}", r.left, r.top, r.right, r.bottom)).collect::<Vec<_>>().join(";")
}

/// 从 `display_key` 读回各个显示器的范围，格式不对时为空。
pub fn parse_display_key(key: &str) -> Option<Vec<Rect>> {
	key.split(';')
		.map(|part| {
			let numbers: Vec<i32> = part.split(',').map(|n| n.trim().parse().ok()).collect::<Option<_>>()?;
			let &[left, top, right, bottom] = numbers.as_slice() else {
				return None;
			};
			Some(Rect { left, top, right, bottom })
		})
		.collect()
}

/// 第一次到一个显示器组合时，每个原来的显示器对应到现在的哪个：先找范围一样的，再找大小一样的，再找还空着的，都没有就是主显示器。
pub fn match_displays(old: &[Rect], new: &[Rect], primary: usize) -> Vec<usize> {
	let mut targets: Vec<Option<usize>> = vec![None; old.len()];
	let mut used = vec![false; new.len()];
	let rules: [fn(&Rect, &Rect) -> bool; 3] = [|a, b| a == b, |a, b| a.width() == b.width() && a.height() == b.height(), |_, _| true];
	for fits in rules {
		for (target, from) in targets.iter_mut().zip(old).filter(|(t, _)| t.is_none()) {
			*target = (0..new.len()).find(|&j| !used[j] && fits(from, &new[j]));
			if let Some(found) = *target {
				used[found] = true;
			}
		}
	}
	targets.into_iter().map(|t| t.unwrap_or(primary)).collect()
}

/// 把原来在显示器 `source` 上的分区换算到 `target` 上。第二项是换算以后还要不要按缩放比例再调，大小变了的已经调好了。
pub fn remap(rect: Rect, source: Rect, target: &Monitor) -> (Rect, bool) {
	if target.area.width() == source.width() && target.area.height() == source.height() {
		return (rect.offset(target.area.left - source.left, target.area.top - source.top), true);
	}
	let work = target.work;
	let (sx, sy) = (f64::from(work.width()) / f64::from(source.width()), f64::from(work.height()) / f64::from(source.height()));
	let least = |dip: f32| (dip * target.scale).ceil() as i32;
	let width = ((f64::from(rect.width()) * sx).round() as i32).max(least(120.0)).min(work.width());
	let height = ((f64::from(rect.height()) * sy).round() as i32).max(least(80.0)).min(work.height());
	let left = work.left + (f64::from(rect.left - source.left) * sx).round() as i32;
	let top = work.top + (f64::from(rect.top - source.top) * sy).round() as i32;
	(pull_inside(Rect::new(left, top, width, height), work), false)
}

/// 缩放比例从 `old` 变成 `new` 时，把挨着的分区分成一组，每组整体缩放，贴着的屏幕边保持贴着。
///
/// 每项是范围、原来和现在的 DPI，返回新的范围，次序不变。`work` 给出一个范围所在的工作区。
pub fn rescale(items: &[(Rect, i32, i32)], snap_gap: f32, work: impl Fn(Rect) -> Rect) -> Vec<Rect> {
	let mut groups: Vec<Vec<usize>> = Vec::new();
	for (i, item) in items.iter().enumerate() {
		let near = ((snap_gap + 8.0) * item.1 as f32 / 96.0).ceil() as i32;
		let touches = |g: &Vec<usize>| g.iter().any(|&j| items[j].0.inflate(near).intersect(item.0).is_some());
		let (mut joined, rest): (Vec<_>, Vec<_>) = groups.into_iter().partition(touches);
		groups = rest;
		groups.push(joined.drain(..).flatten().chain([i]).collect());
	}
	let mut result: Vec<Rect> = items.iter().map(|i| i.0).collect();
	for group in groups {
		let Some(whole) = group.iter().map(|&i| items[i].0).reduce(Rect::union) else {
			continue;
		};
		let (work, first) = (work(whole), items[group[0]]);
		let mut factor = f64::from(first.2) / f64::from(first.1);
		if factor > 1.0 {
			// 放大以后屏幕放不下的，只放大到刚好放下。
			let most = (f64::from(work.width()) / f64::from(whole.width())).min(f64::from(work.height()) / f64::from(whole.height()));
			factor = factor.min(most).max(1.0);
		}
		let near = (DOCK * first.1 as f32 / 96.0).ceil() as i32;
		let anchor = |start: i32, end: i32, from: i32, to: i32| {
			if is_near(start, from, near) { f64::from(start) } else if is_near(end, to, near) { f64::from(end) } else { f64::from(start + end) / 2.0 }
		};
		let (ax, ay) = (anchor(whole.left, whole.right, work.left, work.right), anchor(whole.top, whole.bottom, work.top, work.bottom));
		let scale = |v: i32, a: f64| (a + (f64::from(v) - a) * factor).round() as i32;
		let scaled = |r: Rect| Rect { left: scale(r.left, ax), top: scale(r.top, ay), right: scale(r.right, ax), bottom: scale(r.bottom, ay) };
		let moved = scaled(whole);
		let inside = pull_inside(moved, work);
		for i in group {
			result[i] = scaled(items[i].0).offset(inside.left - moved.left, inside.top - moved.top);
		}
	}
	result
}

/// 分区能缩到多小。
pub fn least_size(metrics: &Metrics) -> (i32, i32) {
	((120.0 * metrics.scale).ceil() as i32, (32.0 * metrics.scale).ceil() as i32)
}

#[cfg(test)]
mod tests {
	use super::*;

	const WORK: Rect = Rect::new(0, 0, 1000, 800);

	#[test]
	fn moving_snaps_to_edges_and_neighbors() {
		let other = Rect::new(400, 100, 200, 200);
		let place = |rect: Rect| snap_move(rect, &Lines::collect(rect, WORK, &[other], 10, 12), 12);
		assert_eq!(place(Rect::new(7, 300, 100, 100)), Rect::new(0, 300, 100, 100));
		// 贴着旁边的分区留出间距，上边也对齐。
		assert_eq!(place(Rect::new(605, 105, 100, 100)), Rect::new(610, 100, 100, 100));
		// 远处的分区不吸。
		assert_eq!(place(Rect::new(405, 500, 100, 100)), Rect::new(405, 500, 100, 100));
	}

	#[test]
	fn detached_tab_is_centered_and_stays_inside() {
		let at = |edge, x, y| detached(WORK, (400, 300), edge, 30, Point { x, y });
		assert_eq!(at(RollEdge::Top, 500, 400), Rect::new(300, 385, 400, 300));
		assert_eq!(at(RollEdge::Right, 500, 400), Rect::new(115, 250, 400, 300));
		assert_eq!(at(RollEdge::Top, 10, 5), Rect::new(0, 0, 400, 300));
		assert_eq!(at(RollEdge::Top, 999, 799), Rect::new(600, 500, 400, 300));
	}

	#[test]
	fn resizing_stops_at_neighbors() {
		let start = Rect::new(100, 100, 200, 200);
		let sides = Sides { right: true, bottom: true, ..Default::default() };
		let none = Lines::default();
		let to = |x, y| resize(start, sides, Point { x, y }, &none, 12, (120, 80));
		assert_eq!(to(50, 20), Rect::new(100, 100, 250, 220));
		assert_eq!(to(-500, -500), Rect::new(100, 100, 120, 80));
		let left = Sides { left: true, ..Default::default() };
		assert_eq!(resize(start, left, Point { x: 500, y: 0 }, &none, 12, (120, 80)), Rect { left: 180, ..start });
		let other = Rect::new(400, 100, 100, 100);
		assert_eq!(stop_at_neighbors(start, to(150, 0), sides, &[other], 10).right, 390);
		// 已经叠着的不管。
		let over = Rect::new(250, 100, 100, 100);
		assert_eq!(stop_at_neighbors(start, to(150, 0), sides, &[over], 10).right, 450);
	}

	#[test]
	fn overlapping_fences_find_a_spot() {
		let other = Rect::new(100, 100, 300, 300);
		assert_eq!(free_spot(Rect::new(500, 100, 200, 200), &[other], WORK, 10), Some(Rect::new(500, 100, 200, 200)));
		assert_eq!(free_spot(Rect::new(350, 150, 200, 200), &[other], WORK, 10), Some(Rect::new(410, 150, 200, 200)));
		assert_eq!(free_spot(Rect::new(0, 0, 900, 700), &[other], WORK, 10), None);
		// 两个一起挪，保持相对位置。
		let pair = [Rect::new(350, 150, 100, 100), Rect::new(460, 150, 100, 100)];
		assert_eq!(free_offset(&pair, &[WORK; 2], &[other], 10), Some(Point { x: 60, y: 0 }));
		assert_eq!(free_offset(&[Rect::new(-20, 500, 100, 100)], &[WORK], &[other], 10), Some(Point { x: 20, y: 0 }));
	}

	#[test]
	fn new_fences_fill_columns() {
		let first = free_slot(WORK, 1.0, &[]);
		assert_eq!(first, Rect::new(110, 16, 340, 240));
		let second = free_slot(WORK, 1.0, &[first]);
		assert_eq!(second.left, first.left);
		assert!(second.top >= first.bottom + 16);
		assert_eq!(free_slot(WORK, 1.0, &[WORK]), Rect::new(330, 280, 340, 240));
	}

	#[test]
	fn title_follows_the_docked_side() {
		let edge = |r| auto_edge(r, WORK, 1.0);
		assert_eq!(edge(Rect::new(300, 300, 200, 200)), RollEdge::Top);
		assert_eq!(edge(Rect::new(0, 600, 200, 200)), RollEdge::Bottom);
		assert_eq!(edge(Rect::new(10, 300, 200, 200)), RollEdge::Left);
		assert_eq!(edge(Rect::new(795, 300, 200, 200)), RollEdge::Right);
		assert_eq!(strip_edge(Rect::new(300, 780, 200, 32), RollEdge::Top, WORK, 1.0), RollEdge::Bottom);
		assert_eq!(strip_edge(Rect::new(500, 300, 32, 200), RollEdge::Right, WORK, 1.0), RollEdge::Right);
		let shown = Rect::new(968, 300, 32, 200);
		assert_eq!(expanded(shown, (300, 200), RollEdge::Right), Rect::new(700, 300, 300, 200));
		assert_eq!(hover_extent(Rect::new(0, 700, 200, 300), RollEdge::Top, WORK, 32), 100);
		assert_eq!(hover_extent(Rect::new(0, 780, 200, 300), RollEdge::Top, WORK, 32), 96);
	}

	#[test]
	fn band_near_the_edge_counts_as_the_edge() {
		let r = band_reach(Rect { left: 10, top: 300, right: 999, bottom: 500 }, WORK, 1.0);
		assert_eq!(r, Rect { left: -8, top: 292, right: 1008, bottom: 508 });
		assert_eq!(dock(Rect::new(20, 300, 100, 100), WORK, 1.0), Rect::new(0, 300, 100, 100));
	}

	#[test]
	fn displays_are_matched_by_place_then_size() {
		let (laptop, wide) = (Rect::new(0, 0, 1000, 800), Rect::new(1000, 0, 2000, 1000));
		assert_eq!(display_key(&[wide, laptop]), "0,0,1000,800;1000,0,3000,1000");
		assert_eq!(parse_display_key("0,0,1000,800;1000,0,3000,1000"), Some(vec![laptop, wide]));
		assert_eq!(parse_display_key("0,0,1000"), None);
		// 拔掉主显示器以后笔记本挪到了原点。
		assert_eq!(match_displays(&[laptop, wide], &[Rect::new(0, 0, 2000, 1000)], 0), [0, 0]);
		assert_eq!(match_displays(&[laptop, wide], &[wide, laptop], 1), [1, 0]);
		let moved = Monitor { area: Rect::new(0, 0, 2000, 1000), work: Rect::new(0, 0, 2000, 950), scale: 1.0 };
		assert_eq!(remap(Rect::new(1100, 50, 300, 200), wide, &moved), (Rect::new(100, 50, 300, 200), true));
		let small = Monitor { area: laptop, work: Rect::new(0, 0, 1000, 750), scale: 1.0 };
		assert_eq!(remap(Rect::new(2000, 500, 400, 400), wide, &small), (Rect::new(500, 375, 200, 300), false));
		assert_eq!(nearest_display([laptop, wide], Point { x: 5000, y: 10 }), Some(1));
		let both = [laptop, wide].map(|area| Monitor { area, work: area, scale: 1.0 });
		assert_eq!([Rect::new(900, 0, 300, 100), Rect::new(850, 0, 200, 100), Rect::new(0, 1500, 10, 10)].map(|r| monitor_of(&both, r)), [Some(1), Some(0), Some(0)]);
	}

	#[test]
	fn neighbors_scale_together() {
		let (a, b) = (Rect::new(0, 100, 200, 200), Rect::new(210, 100, 200, 200));
		let scaled = rescale(&[(a, 96, 144), (b, 96, 144)], 8.0, |_| WORK);
		assert_eq!(scaled[0].left, 0);
		assert_eq!(scaled[1].left - scaled[0].right, 15);
		assert_eq!(scaled[0].width(), 300);
		// 放大以后放不下时只放大到刚好放下。
		let wide = rescale(&[(Rect::new(0, 0, 900, 100), 96, 192)], 8.0, |_| WORK);
		assert_eq!(wide[0].width(), 1000);
	}
}
