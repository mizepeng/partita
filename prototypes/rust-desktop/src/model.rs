//! 布局、吸附、命中、重叠和卷起动画的计算。全部是纯函数，不引用系统接口。

use serde::{Deserialize, Serialize};

/// 物理像素坐标下的点。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Point {
	pub x: i32,
	pub y: i32,
}

/// 物理像素坐标下的矩形，右边和下边不含在内。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Rect {
	pub left: i32,
	pub top: i32,
	pub right: i32,
	pub bottom: i32,
}

impl Rect {
	pub const fn new(left: i32, top: i32, width: i32, height: i32) -> Self {
		Self { left, top, right: left + width, bottom: top + height }
	}

	pub const fn width(self) -> i32 {
		self.right - self.left
	}

	pub const fn height(self) -> i32 {
		self.bottom - self.top
	}

	pub const fn is_empty(self) -> bool {
		self.right <= self.left || self.bottom <= self.top
	}

	pub const fn contains(self, p: Point) -> bool {
		p.x >= self.left && p.x < self.right && p.y >= self.top && p.y < self.bottom
	}

	pub fn intersect(self, other: Self) -> Option<Self> {
		let r = Self {
			left: self.left.max(other.left),
			top: self.top.max(other.top),
			right: self.right.min(other.right),
			bottom: self.bottom.min(other.bottom),
		};
		(!r.is_empty()).then_some(r)
	}

	pub fn union(self, other: Self) -> Self {
		Self {
			left: self.left.min(other.left),
			top: self.top.min(other.top),
			right: self.right.max(other.right),
			bottom: self.bottom.max(other.bottom),
		}
	}

	pub const fn encloses(self, other: Self) -> bool {
		self.left <= other.left && self.top <= other.top && self.right >= other.right && self.bottom >= other.bottom
	}

	pub const fn inflate(self, by: i32) -> Self {
		Self { left: self.left - by, top: self.top - by, right: self.right + by, bottom: self.bottom + by }
	}

	pub const fn offset(self, dx: i32, dy: i32) -> Self {
		Self { left: self.left + dx, top: self.top + dy, right: self.right + dx, bottom: self.bottom + dy }
	}

	pub const fn with_height(self, height: i32) -> Self {
		Self { bottom: self.top + height, ..self }
	}
}

/// 一个显示器缩放比例下的各项尺寸，单位都是物理像素。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Metrics {
	pub scale: f32,
	pub title: i32,
	pub padding: i32,
	pub cell_width: i32,
	pub cell_height: i32,
	pub icon: i32,
	pub gap: i32,
	pub snap: i32,
	pub radius: f32,
	/// 标签之间、标签和标题栏边缘之间的空隙。
	pub tab_gap: i32,
	/// 玻璃画面比分区多出的一圈，留给外投影。算法同 `FenceWindow.PaddingForGlass`。
	pub margin: i32,
}

impl Metrics {
	pub fn new(scale: f32) -> Self {
		let px = |dip: f32| (dip * scale).round() as i32;
		Self {
			scale,
			title: px(30.0),
			padding: px(8.0),
			cell_width: px(80.0),
			cell_height: px(88.0),
			icon: px(48.0),
			gap: px(12.0),
			snap: px(10.0),
			radius: 8.0 * scale,
			tab_gap: px(4.0),
			margin: (34.0 * scale).ceil() as i32,
		}
	}

	/// 能放下指定列数和行数的分区大小。
	pub const fn fence_size(&self, columns: i32, rows: i32) -> (i32, i32) {
		(columns * self.cell_width + 2 * self.padding, self.title + rows * self.cell_height + self.padding)
	}

	/// 第 index 个图标的格子，坐标相对分区左上角。
	pub fn cell(&self, fence_width: i32, index: usize) -> Rect {
		let columns = ((fence_width - 2 * self.padding) / self.cell_width).max(1) as usize;
		let column = (index % columns) as i32;
		let row = (index / columns) as i32;
		Rect::new(self.padding + column * self.cell_width, self.title + row * self.cell_height, self.cell_width, self.cell_height)
	}

	/// 图标在格子里的位置，上面留两个像素。
	pub fn picture(&self, cell: Rect) -> Rect {
		Rect::new(cell.left + (cell.width() - self.icon) / 2, (cell.top as f32 + 2.0 * self.scale).round() as i32, self.icon, self.icon)
	}

	/// 标题栏以下的内容区，坐标相对分区左上角。
	pub const fn body(&self, size: (i32, i32)) -> Rect {
		Rect { left: 0, top: self.title, right: size.0, bottom: size.1 }
	}

	/// 最多能往下滚多少。放得下时是 0。
	pub fn max_scroll(&self, size: (i32, i32), count: usize) -> i32 {
		if count == 0 {
			return 0;
		}
		// 最后一个格子的下边再留一份内边距。
		(self.cell(size.0, count - 1).bottom + self.padding - size.1).max(0)
	}

	/// 滚动 `scroll` 之后，`point` 落在第几个图标上。
	pub fn item_at(&self, size: (i32, i32), count: usize, scroll: i32, point: Point) -> Option<usize> {
		if !self.body(size).contains(point) {
			return None;
		}
		let point = Point { x: point.x, y: point.y + scroll };
		(0..count).find(|&i| self.cell(size.0, i).contains(point))
	}

	/// 滚动条滑块。放得下时没有。
	pub fn thumb(&self, size: (i32, i32), count: usize, scroll: i32) -> Option<Rect> {
		let most = self.max_scroll(size, count);
		if most == 0 {
			return None;
		}
		let track = size.1 - self.title - self.padding;
		let view = size.1 - self.title;
		let height = (track * view / (view + most)).max(self.title / 2);
		let top = self.title + (track - height) * scroll.clamp(0, most) / most;
		let width = (self.padding / 3).max(2);
		Some(Rect::new(size.0 - 2 * width, top, width, height))
	}

	/// 第 `index` 个标签接收鼠标的范围，坐标相对分区左上角。`count` 个标签平分标题栏，高度是整个标题栏。
	pub fn tab(&self, fence_width: i32, count: usize, index: usize) -> Rect {
		// 每个标签的右边自带一份空隙，加上这里留的一份，最后一个和卷起按钮隔开两份。
		let (start, end) = (self.tab_gap, fence_width - self.title - self.tab_gap);
		let edge = |i: usize| start + (end - start).max(0) * i as i32 / count as i32;
		Rect { left: edge(index), top: 0, right: edge(index + 1), bottom: self.title }
	}

	/// 标签看得见的部分。
	pub const fn tab_face(&self, tab: Rect) -> Rect {
		Rect { left: tab.left, top: tab.top + self.tab_gap, right: tab.right - self.tab_gap, bottom: tab.bottom - self.tab_gap }
	}

	/// 标题栏上横坐标为 `x` 的地方是第几个标签。两头的空隙算旁边的标签。
	pub fn tab_at(&self, fence_width: i32, count: usize, x: i32) -> usize {
		(0..count).find(|&i| x < self.tab(fence_width, count, i).right).unwrap_or(count - 1)
	}

	/// 拖着图标停在这个位置时，松手插到第几个前面，以及插入标记画在哪里。坐标都相对分区左上角。
	pub fn insert_at(&self, size: (i32, i32), count: usize, scroll: i32, point: Point) -> (usize, Option<Rect>) {
		let width = ((3.0 * self.scale).round() as i32).max(1);
		let line = |x: i32, cell: Rect| Rect::new(x - width / 2, cell.top, width, cell.height());
		let mut previous: Option<Rect> = None;
		for index in 0..count {
			let cell = self.cell(size.0, index).offset(0, -scroll);
			if point.y < cell.top {
				// 在上一行后面的空白处，标记画在上一行末尾。
				let marker = previous.filter(|p| point.y >= p.top).map_or_else(|| line(cell.left, cell), |p| line(p.right, p));
				return (index, Some(marker));
			}
			if point.y < cell.bottom && point.x < (cell.left + cell.right) / 2 {
				return (index, Some(line(cell.left, cell)));
			}
			previous = Some(cell);
		}
		(count, previous.map(|p| line(p.right, p)))
	}

	/// 标题栏右端的卷起按钮，坐标相对分区左上角。
	pub const fn chevron(&self, fence_width: i32) -> Rect {
		Rect::new(fence_width - self.title, 0, self.title, self.title)
	}
}

/// 把分区排成网格，每行尽量放满，整体从工作区左上角开始。
pub fn arrange(work: Rect, metrics: &Metrics, count: usize, columns: i32, rows: i32) -> Vec<Rect> {
	let (width, height) = metrics.fence_size(columns, rows);
	let step = width + 2 * metrics.gap;
	let per_row = ((work.width() - metrics.gap) / step).clamp(1, 3) as usize;
	(0..count)
		.map(|i| {
			let x = work.left + 2 * metrics.gap + (i % per_row) as i32 * step;
			let y = work.top + 2 * metrics.gap + (i / per_row) as i32 * (height + 2 * metrics.gap);
			Rect::new(x, y, width, height)
		})
		.collect()
}

/// 按相对拖动起点的绝对位移算出新位置，再吸附，最后限制在工作区内。
///
/// 不能拿上一次的结果累加鼠标增量，否则吸住以后就拖不开，见 `docs/dev/constraints.md`。
pub fn drag(origin: Rect, from: Point, to: Point, work: Rect, others: &[Rect], gap: i32, threshold: i32) -> Rect {
	let moved = origin.offset(to.x - from.x, to.y - from.y);
	// 并排的两个分区隔着一个间距，也要能对齐彼此的边。
	let reach = gap + threshold;
	let near_y = |o: &&Rect| o.top - reach < moved.bottom && o.bottom + reach > moved.top;
	let near_x = |o: &&Rect| o.left - reach < moved.right && o.right + reach > moved.left;
	let horizontal = others.iter().filter(near_y).map(|o| (o.left, o.right));
	let vertical = others.iter().filter(near_x).map(|o| (o.top, o.bottom));
	let dx = snap_axis((moved.left, moved.right), (work.left, work.right), horizontal, gap, threshold);
	let dy = snap_axis((moved.top, moved.bottom), (work.top, work.bottom), vertical, gap, threshold);
	let snapped = moved.offset(dx, dy);
	let x = snapped.left.min(work.right - origin.width()).max(work.left);
	let y = snapped.top.min(work.bottom - origin.height()).max(work.top);
	Rect::new(x, y, origin.width(), origin.height())
}

fn snap_axis(own: (i32, i32), work: (i32, i32), others: impl Iterator<Item = (i32, i32)>, gap: i32, threshold: i32) -> i32 {
	let mut best = 0;
	let mut distance = threshold;
	let mut consider = |delta: i32| {
		if delta.abs() < distance {
			distance = delta.abs();
			best = delta;
		}
	};
	consider(work.0 + gap - own.0);
	consider(work.1 - gap - own.1);
	for (start, end) in others {
		// 并排时留出间距，对齐时两边齐平。
		consider(end + gap - own.0);
		consider(start - gap - own.1);
		consider(start - own.0);
		consider(end - own.1);
	}
	best
}

/// 大图里第 `index` 个小格的位置，每行 `columns` 个。
pub const fn tile(index: usize, columns: usize, size: i32) -> Rect {
	Rect::new((index % columns) as i32 * size, (index / columns) as i32 * size, size, size)
}

/// 鼠标落在哪里。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Hit {
	Title(usize),
	Chevron(usize),
	Body(usize),
	Desktop,
}

/// 从最上层往下找第一个包含该点的分区。order 从下到上排列，bounds 是当前看得见的范围。
pub fn hit_test(order: &[usize], bounds: &[Rect], metrics: &Metrics, point: Point) -> Hit {
	for &index in order.iter().rev() {
		let r = bounds[index];
		if !r.contains(point) {
			continue;
		}
		let local = Point { x: point.x - r.left, y: point.y - r.top };
		return if metrics.chevron(r.width()).contains(local) {
			Hit::Chevron(index)
		} else if local.y < metrics.title {
			Hit::Title(index)
		} else {
			Hit::Body(index)
		};
	}
	Hit::Desktop
}

/// 鼠标停在哪里，标签或者图标。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Spot {
	Tab(usize),
	Item(usize),
}

/// 拖着分区 `dragged` 时松手会合并到哪个分区：除它以外最上面的那个，并且鼠标在标题栏上。
pub fn merge_target(order: &[usize], bounds: &[Rect], metrics: &Metrics, point: Point, dragged: usize) -> Option<usize> {
	let under = order.iter().rev().copied().find(|&i| i != dragged && bounds[i].contains(point))?;
	(point.y < bounds[under].top + metrics.title).then_some(under)
}

/// 从标签组里拆出来的分区放在哪里：标题栏中间对着鼠标，不超出工作区。
pub fn detached(work: Rect, size: (i32, i32), title: i32, cursor: Point) -> Rect {
	let x = (cursor.x - size.0 / 2).min(work.right - size.0).max(work.left);
	let y = (cursor.y - title / 2).min(work.bottom - size.1).max(work.top);
	Rect::new(x, y, size.0, size.1)
}

/// 去掉第 `removed` 个标签以后，剩下 `left` 个里哪个是当前的。去掉的正是当前的，就换成它后面那个。
pub fn active_after(active: usize, removed: usize, left: usize) -> usize {
	let next = if removed < active { active - 1 } else { active };
	next.min(left - 1)
}

/// 分区 `index` 没有了以后的叠放顺序，后面的编号都往前挪一个。
pub fn without(order: &[usize], index: usize) -> Vec<usize> {
	order.iter().copied().filter(|&i| i != index).map(|i| if i > index { i - 1 } else { i }).collect()
}

/// 把分区提到最上层，返回新的顺序。
pub fn raise(order: &[usize], index: usize) -> Vec<usize> {
	order.iter().copied().filter(|&i| i != index).chain([index]).collect()
}

/// 压在 upper 下面、玻璃里看得到的分区，从下到上排列。只碰到投影不算，与 WPF 版一致。
///
/// 下层玻璃里又透出的更下层也算在内，否则隔着两块玻璃看到的画面不对。
pub fn layers_below(order: &[usize], bounds: &[Rect], upper: usize) -> Vec<usize> {
	let mut found = vec![upper];
	for &i in order.iter().rev().skip_while(|&&i| i != upper).skip(1) {
		if found.iter().any(|&above| bounds[i].intersect(bounds[above]).is_some()) {
			found.push(i);
		}
	}
	found.remove(0);
	found.reverse();
	found
}

/// `area` 有没有被这些矩形合起来完全盖住。
pub fn covered(area: Rect, covers: &[Rect]) -> bool {
	let Some((i, hole)) = covers.iter().enumerate().find_map(|(i, c)| c.intersect(area).map(|h| (i, h))) else {
		return area.is_empty();
	};
	// 盖住的部分挖掉，剩下上下左右四块接着看后面的。
	[
		Rect { bottom: hole.top, ..area },
		Rect { top: hole.bottom, ..area },
		Rect { left: area.left, right: hole.left, ..hole },
		Rect { left: hole.right, right: area.right, ..hole },
	]
	.into_iter()
	.all(|rest| rest.is_empty() || covered(rest, &covers[i + 1..]))
}

/// 有分区变化时需要重画玻璃的全部分区，按从下到上的绘制顺序排列。
///
/// 上层玻璃里能看到下层，下层在旧位置或新位置碰到上层时，上层也要跟着重画，并继续往上传。
pub fn repaint_order(order: &[usize], before: &[Rect], after: &[Rect], changed: &[usize]) -> Vec<usize> {
	let mut result: Vec<usize> = Vec::new();
	for &index in order {
		let affected = result.iter().any(|&lower| {
			let reach = |bounds: &[Rect]| bounds[lower].intersect(bounds[index]).is_some();
			reach(before) || reach(after)
		});
		if affected || changed.contains(&index) {
			result.push(index);
		}
	}
	result
}

/// 卷起或展开的动画。中途反向时从当前高度继续。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Roll {
	pub from: i32,
	pub to: i32,
	/// 开始的时刻，单位秒。
	pub start: f64,
}

pub const ROLL_SECONDS: f64 = 0.22;

impl Roll {
	/// 当前高度，以及动画是否已经结束。
	pub fn height(&self, now: f64) -> (i32, bool) {
		let t = ((now - self.start) / ROLL_SECONDS).clamp(0.0, 1.0);
		if t >= 1.0 {
			return (self.to, true);
		}
		let eased = 1.0 - (1.0 - t).powi(3);
		(self.from + (f64::from(self.to - self.from) * eased).round() as i32, false)
	}
}

/// 壁纸的摆放方式，数值与 `DESKTOP_WALLPAPER_POSITION` 一致。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fit {
	Center,
	Tile,
	Stretch,
	Whole,
	Fill,
	Span,
}

/// 壁纸缩放后的大小，以及它的左上角相对显示器左上角的位置。
///
/// 填充时比屏幕高的图片上面裁掉三分之一、下面三分之二，见 `docs/dev/constraints.md`。
pub fn place_wallpaper(image: (u32, u32), screen: (i32, i32), fit: Fit) -> Rect {
	let (iw, ih) = (f64::from(image.0), f64::from(image.1));
	let (sw, sh) = (f64::from(screen.0), f64::from(screen.1));
	let ratio = match fit {
		Fit::Center => 1.0,
		Fit::Tile | Fit::Stretch => return Rect::new(0, 0, screen.0, screen.1),
		Fit::Whole => (sw / iw).min(sh / ih),
		Fit::Fill | Fit::Span => (sw / iw).max(sh / ih),
	};
	let (width, height) = ((iw * ratio).round(), (ih * ratio).round());
	let cropped = matches!(fit, Fit::Fill | Fit::Span) && height > sh;
	let top = (sh - height) / if cropped { 3.0 } else { 2.0 };
	Rect::new(((sw - width) / 2.0).round() as i32, top.round() as i32, width as i32, height as i32)
}

/// 自动测试用的拖动轨迹：匀速绕圈，每次刷新都会移动。返回相对起点的位移。
pub fn circle(seconds: f64, radius: f64, speed: f64) -> Point {
	let angle = seconds * speed / radius;
	Point { x: (radius * angle.sin()).round() as i32, y: (radius * (1.0 - angle.cos())).round() as i32 }
}

#[cfg(test)]
mod tests {
	use super::*;

	const WORK: Rect = Rect::new(0, 0, 3840, 2088);

	fn at(x: i32, y: i32) -> Point {
		Point { x, y }
	}

	#[test]
	fn inserting_between_icons() {
		let m = Metrics::new(1.0);
		let size = m.fence_size(3, 2);
		let at = |index: usize, part: i32| {
			let cell = m.cell(size.0, index);
			Point { x: cell.left + cell.width() * part / 100, y: cell.top + 10 }
		};
		let index = |point| m.insert_at(size, 5, 0, point).0;
		assert_eq!((index(at(1, 20)), index(at(1, 80)), index(at(0, 20))), (1, 2, 0));
		// 每行末尾的右半边插到下一行的第一个前面，标记画在这一行末尾。
		let (next, marker) = m.insert_at(size, 5, 0, at(2, 80));
		assert_eq!(next, 3);
		assert!(marker.is_some_and(|r| r.top == m.cell(size.0, 2).top && r.contains(Point { x: m.cell(size.0, 2).right, y: r.top })));
		// 最后一个后面，和滚动以后。
		assert_eq!(index(at(4, 80)), 5);
		let scroll = m.cell(size.0, 3).top - m.cell(size.0, 0).top;
		assert_eq!(m.insert_at(size, 5, scroll, at(0, 20)).0, 3);
		assert_eq!(m.insert_at(size, 0, 0, at(0, 20)), (0, None));
	}

	#[test]
	fn rect_intersection_and_union() {
		let a = Rect::new(0, 0, 100, 100);
		let b = Rect::new(50, 60, 100, 100);
		assert_eq!(a.intersect(b), Some(Rect::new(50, 60, 50, 40)));
		assert_eq!(a.union(b), Rect::new(0, 0, 150, 160));
		// 只是贴着，不算相交。
		assert_eq!(a.intersect(Rect::new(100, 0, 10, 10)), None);
		assert!(a.encloses(a) && a.encloses(Rect::new(10, 10, 90, 90)) && !a.encloses(b));
	}

	#[test]
	fn cells_wrap_by_width() {
		let m = Metrics::new(1.5);
		let (width, height) = m.fence_size(4, 3);
		assert_eq!((width, height), (504, 453));
		assert_eq!(m.cell(width, 0), Rect::new(12, 45, 120, 132));
		assert_eq!(m.cell(width, 3).left, 12 + 3 * 120);
		assert_eq!(m.cell(width, 4), Rect::new(12, 45 + 132, 120, 132));
		// 最后一个格子不超出分区。
		let last = m.cell(width, 11);
		assert!(last.right <= width && last.bottom <= height);
	}

	#[test]
	fn scrolling_reaches_the_last_row_only() {
		let m = Metrics::new(1.5);
		let size = m.fence_size(4, 3);
		assert_eq!(m.max_scroll(size, 0), 0);
		assert_eq!(m.max_scroll(size, 12), 0);
		assert_eq!(m.thumb(size, 12, 0), None);
		// 多出一行，正好滚一行。
		assert_eq!(m.max_scroll(size, 13), m.cell_height);
		let (top, bottom) = (m.thumb(size, 18, 0).unwrap(), m.thumb(size, 18, m.max_scroll(size, 18)).unwrap());
		assert_eq!(top.top, m.title);
		assert_eq!(bottom.bottom, size.1 - m.padding);
	}

	#[test]
	fn items_follow_the_scroll() {
		let m = Metrics::new(1.5);
		let size = m.fence_size(4, 3);
		let first = at(12 + 5, 45 + 5);
		assert_eq!(m.item_at(size, 18, 0, first), Some(0));
		assert_eq!(m.item_at(size, 18, m.cell_height, first), Some(4));
		// 滚上去的图标被标题栏盖住，点标题栏点不到它。
		assert_eq!(m.item_at(size, 18, m.cell_height, at(17, 44)), None);
		// 格子左边的内边距和末尾的空位都不算。
		assert_eq!(m.item_at(size, 18, 0, at(3, 50)), None);
		assert_eq!(m.item_at(size, 5, 0, at(12 + 125, 45 + 140)), None);
	}

	#[test]
	fn arranged_fences_stay_inside_and_apart() {
		let m = Metrics::new(1.5);
		let fences = arrange(WORK, &m, 6, 4, 3);
		assert_eq!(fences.len(), 6);
		for (i, a) in fences.iter().enumerate() {
			assert_eq!(a.intersect(WORK), Some(*a));
			for b in &fences[i + 1..] {
				assert_eq!(a.intersect(*b), None);
			}
		}
	}

	#[test]
	fn drag_uses_absolute_displacement() {
		let origin = Rect::new(500, 500, 300, 200);
		let moved = drag(origin, at(600, 510), at(900, 810), WORK, &[], 18, 15);
		assert_eq!(moved, Rect::new(800, 800, 300, 200));
	}

	#[test]
	fn drag_snaps_and_releases() {
		let origin = Rect::new(500, 500, 300, 200);
		let other = Rect::new(1000, 480, 300, 200);
		let from = at(600, 510);
		// 右边离邻居 20 像素，吸到 18 像素的间距，顶端同时对齐。
		let near = drag(origin, from, at(780, 500), WORK, &[other], 18, 15);
		assert_eq!((near.right, near.top), (1000 - 18, 480));
		// 再往左拉 20 像素就松开，不会粘住。
		let away = drag(origin, from, at(760, 550), WORK, &[other], 18, 15);
		assert_eq!((away.left, away.top), (660, 540));
	}

	#[test]
	fn drag_ignores_far_neighbours() {
		let origin = Rect::new(500, 500, 300, 200);
		// 左右位置合适，但上下离得很远。
		let other = Rect::new(820, 1500, 300, 200);
		assert_eq!(drag(origin, at(0, 0), at(5, 0), WORK, &[other], 18, 15).left, 505);
	}

	#[test]
	fn drag_stays_inside_work_area() {
		let origin = Rect::new(500, 500, 300, 200);
		assert_eq!(drag(origin, at(0, 0), at(-9000, -9000), WORK, &[], 0, 0), Rect::new(0, 0, 300, 200));
		assert_eq!(drag(origin, at(0, 0), at(9000, 9000), WORK, &[], 0, 0), Rect::new(3540, 1888, 300, 200));
	}

	#[test]
	fn hit_prefers_topmost() {
		let m = Metrics::new(1.0);
		let bounds = [Rect::new(0, 0, 300, 200), Rect::new(100, 0, 300, 200)];
		assert_eq!(hit_test(&[0, 1], &bounds, &m, at(150, 10)), Hit::Title(1));
		assert_eq!(hit_test(&[1, 0], &bounds, &m, at(150, 10)), Hit::Title(0));
		assert_eq!(hit_test(&[0, 1], &bounds, &m, at(150, 100)), Hit::Body(1));
		assert_eq!(hit_test(&[0, 1], &bounds, &m, at(390, 10)), Hit::Chevron(1));
		assert_eq!(hit_test(&[0, 1], &bounds, &m, at(400, 10)), Hit::Desktop);
	}

	#[test]
	fn hit_ignores_rolled_up_area() {
		let m = Metrics::new(1.0);
		let bounds = [Rect::new(0, 0, 300, 200).with_height(30)];
		assert_eq!(hit_test(&[0], &bounds, &m, at(50, 29)), Hit::Title(0));
		assert_eq!(hit_test(&[0], &bounds, &m, at(50, 30)), Hit::Desktop);
	}

	#[test]
	fn raising_keeps_other_order() {
		assert_eq!(raise(&[0, 1, 2, 3], 1), [0, 2, 3, 1]);
		assert_eq!(raise(&[0, 1, 2, 3], 3), [0, 1, 2, 3]);
	}

	#[test]
	fn layers_need_overlapping_bodies() {
		let bounds = [Rect::new(0, 0, 100, 100), Rect::new(500, 0, 100, 100), Rect::new(50, 50, 100, 100), Rect::new(155, 0, 100, 100)];
		assert_eq!(layers_below(&[0, 1, 2, 3], &bounds, 2), [0]);
		// 3 离 2 只有 5 像素，在投影范围内，但没有压住。
		assert!(layers_below(&[0, 1, 2, 3], &bounds, 3).is_empty());
		assert!(layers_below(&[0, 1, 2, 3], &bounds, 0).is_empty());
	}

	#[test]
	fn layers_reach_through_two_panes() {
		let bounds = [Rect::new(0, 0, 100, 100), Rect::new(80, 0, 100, 100), Rect::new(160, 0, 100, 100)];
		// 2 不碰 0，但透过 1 能看到 0。
		assert_eq!(layers_below(&[0, 1, 2], &bounds, 2), [0, 1]);
	}

	#[test]
	fn repaint_reaches_upper_layers_only() {
		let before = [Rect::new(0, 0, 100, 100), Rect::new(50, 0, 100, 100), Rect::new(140, 0, 100, 100), Rect::new(900, 0, 100, 100)];
		let mut after = before;
		after[0] = Rect::new(0, 10, 100, 100);
		// 0 动了，1 透出 0，2 透出 1，3 不相干。
		assert_eq!(repaint_order(&[0, 1, 2, 3], &before, &after, &[0]), [0, 1, 2]);
		// 最上层动，不影响下层。
		assert_eq!(repaint_order(&[1, 2, 3, 0], &before, &after, &[0]), [0]);
	}

	#[test]
	fn repaint_covers_the_place_just_left() {
		let before = [Rect::new(0, 0, 100, 100), Rect::new(50, 0, 100, 100)];
		let after = [Rect::new(2000, 0, 100, 100), before[1]];
		assert_eq!(repaint_order(&[0, 1], &before, &after, &[0]), [0, 1]);
	}

	#[test]
	fn roll_reaches_both_ends_monotonically() {
		let roll = Roll { from: 400, to: 45, start: 10.0 };
		assert_eq!(roll.height(9.0), (400, false));
		let mut last = 400;
		for step in 0..=22 {
			let (height, _) = roll.height(10.0 + f64::from(step) * 0.01);
			assert!(height <= last);
			last = height;
		}
		assert_eq!(roll.height(10.0 + ROLL_SECONDS), (45, true));
	}

	#[test]
	fn wallpaper_fill_crops_a_third_above() {
		// 比屏幕高的图片。
		let tall = place_wallpaper((1000, 1000), (1600, 900), Fit::Fill);
		assert_eq!((tall.width(), tall.height()), (1600, 1600));
		assert_eq!((tall.left, tall.top), (0, -233));
		// 比屏幕宽的图片左右居中。
		let wide = place_wallpaper((2000, 500), (1000, 500), Fit::Fill);
		assert_eq!((wide.left, wide.top), (-500, 0));
	}

	#[test]
	fn tabs_share_the_title_bar() {
		let m = Metrics::new(1.5);
		let width = m.fence_size(4, 3).0;
		let tabs: Vec<Rect> = (0..3).map(|i| m.tab(width, 3, i)).collect();
		assert_eq!((tabs[0].left, tabs[2].right), (m.tab_gap, m.chevron(width).left - m.tab_gap));
		assert!(tabs.windows(2).all(|t| t[0].right == t[1].left && (t[0].width() - t[1].width()).abs() <= 1));
		for (i, tab) in tabs.iter().enumerate() {
			assert_eq!(m.tab_at(width, 3, tab.left), i);
			assert_eq!(m.tab_at(width, 3, tab.right - 1), i);
			assert!(m.tab_face(*tab).height() < tab.height());
		}
		// 两头的空隙算旁边的标签。
		assert_eq!((m.tab_at(width, 3, 0), m.tab_at(width, 3, width)), (0, 2));
	}

	#[test]
	fn merge_needs_the_topmost_title_bar() {
		let m = Metrics::new(1.0);
		// 1 压在 0 上面，2 正被拖着。
		let bounds = [Rect::new(0, 0, 200, 200), Rect::new(100, 10, 200, 200), Rect::new(0, 0, 200, 200)];
		let order = [0, 1, 2];
		assert_eq!(merge_target(&order, &bounds, &m, at(50, 5), 2), Some(0));
		assert_eq!(merge_target(&order, &bounds, &m, at(150, 15), 2), Some(1));
		// 0 的标题栏在这里被 1 的内容区压住。
		assert_eq!(merge_target(&order, &[bounds[0], Rect::new(100, -50, 200, 200), bounds[2]], &m, at(150, 5), 2), None);
		assert_eq!(merge_target(&order, &bounds, &m, at(50, 100), 2), None);
		assert_eq!(merge_target(&order, &bounds, &m, at(500, 5), 2), None);
	}

	#[test]
	fn detached_tab_is_centered_and_stays_inside() {
		assert_eq!(detached(WORK, (400, 300), 30, at(1000, 500)), Rect::new(800, 485, 400, 300));
		assert_eq!(detached(WORK, (400, 300), 30, at(10, 5)), Rect::new(0, 0, 400, 300));
		assert_eq!(detached(WORK, (400, 300), 30, at(3839, 2087)), Rect::new(3440, 1788, 400, 300));
	}

	#[test]
	fn removing_a_tab_keeps_the_active_one() {
		assert_eq!(active_after(2, 0, 3), 1);
		assert_eq!(active_after(0, 2, 3), 0);
		// 去掉的是当前的：换成后面那个，没有就换成最后一个。
		assert_eq!(active_after(1, 1, 3), 1);
		assert_eq!(active_after(3, 3, 3), 2);
	}

	#[test]
	fn windows_cover_a_fence_together() {
		let fence = Rect::new(100, 100, 200, 200);
		let (left, right) = (Rect::new(0, 0, 180, 500), Rect::new(180, 50, 400, 300));
		assert!(!covered(fence, &[]));
		assert!(covered(fence, &[Rect::new(0, 0, 500, 500)]));
		assert!(covered(fence, &[fence]));
		assert!(covered(fence, &[left, right]));
		assert!(covered(fence, &[Rect::new(120, 120, 10, 10), right, left]));
		// 各露出一条边、中间露一个洞。
		assert!(!covered(fence, &[left, right.offset(1, 0)]));
		assert!(!covered(fence, &[fence.offset(0, 1)]));
		assert!(!covered(fence, &[fence.inflate(-1)]));
		let around = [Rect::new(0, 0, 500, 150), Rect::new(0, 160, 500, 500), Rect::new(0, 0, 150, 500), Rect::new(160, 0, 500, 500)];
		assert!(!covered(fence, &around));
		assert!(covered(fence, &[around[0], around[1], around[2], around[3], Rect::new(150, 150, 10, 10)]));
	}

	#[test]
	fn removing_a_fence_renumbers_the_rest() {
		assert_eq!(without(&[3, 0, 2, 1], 1), vec![2, 0, 1]);
	}

	#[test]
	fn wallpaper_other_modes() {
		assert_eq!(place_wallpaper((100, 100), (200, 100), Fit::Whole), Rect::new(50, 0, 100, 100));
		assert_eq!(place_wallpaper((100, 100), (200, 100), Fit::Center), Rect::new(50, 0, 100, 100));
		assert_eq!(place_wallpaper((100, 100), (200, 100), Fit::Stretch), Rect::new(0, 0, 200, 100));
	}

	#[test]
	fn circle_moves_every_refresh() {
		let mut last = circle(0.0, 250.0, 1200.0);
		assert_eq!(last, at(0, 0));
		for frame in 1..2400 {
			let next = circle(f64::from(frame) / 240.0, 250.0, 1200.0);
			assert_ne!(next, last, "第 {frame} 帧没有移动");
			last = next;
		}
	}
}
