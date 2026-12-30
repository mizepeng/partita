//! 矩形、叠放、重叠和卷起动画的计算。全部是纯函数，不引用系统接口。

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

	pub const fn middle(self) -> Point {
		Point { x: (self.left + self.right) / 2, y: (self.top + self.bottom) / 2 }
	}
}

/// 一个显示器缩放比例下的各项尺寸，单位都是物理像素。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Metrics {
	pub scale: f32,
	/// 标题栏的厚度，不含边框。
	pub title: i32,
	/// 分区四周的边框，图标项目的边框也是这么宽。
	pub border: i32,
	/// 图标名称一行的高度。
	pub line: i32,
	/// 列表里名称离一行内容的顶端多远，和 20 高的图标对齐。
	pub drop: i32,
	/// 分区之间留的间距。
	pub gap: i32,
	pub radius: f32,
	/// 玻璃画面比分区多出的一圈，留给外投影。算法同 `FenceWindow.PaddingForGlass`。
	pub margin: i32,
}

impl Metrics {
	pub fn new(scale: f32) -> Self {
		let px = |dip: f32| (dip * scale).round() as i32;
		Self { scale, title: px(30.0), border: px(1.0), line: px(16.0), drop: px(2.0), gap: 0, radius: 8.0 * scale, margin: (34.0 * scale).ceil() as i32 }
	}

	pub fn with_gap(self, dip: f64) -> Self {
		Self { gap: (dip * f64::from(self.scale)).round() as i32, ..self }
	}

	/// 名称一行有多高、在列表里离顶端多远，跟着字体走。
	pub const fn with_line(self, (line, drop): (i32, i32)) -> Self {
		Self { line, drop, ..self }
	}
}

/// 大图里第 `index` 个小格的位置，每行 `columns` 个。
pub const fn tile(index: usize, columns: usize, size: i32) -> Rect {
	Rect::new((index % columns) as i32 * size, (index / columns) as i32 * size, size, size)
}

/// 鼠标停在哪里。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Spot {
	Tab(usize),
	/// 第几个标签上的密码锁按钮，没有合并时是标题前面的那个。
	Lock(usize),
	/// 子文件夹路径里的第几段。
	Crumb(usize),
	Button(Button),
	/// 详细信息视图表头的第几列。
	Column(usize),
	/// 表头里第几列左边的分隔线。
	Divider(usize),
	/// 滚动条的滑块。
	Thumb,
	Item(usize),
}

/// 标题栏上的按钮，返回在左端，其余在右端。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Button {
	Filter,
	Roll,
	Menu,
	Back,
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

/// 把分区提到最上层，返回新的顺序。`above` 里为真的分区总在其他的上面，提的不是它们时只提到它们下面。
pub fn raise(order: &[usize], index: usize, above: &[bool]) -> Vec<usize> {
	let rest = |up: bool| order.iter().copied().filter(move |&i| i != index && above[i] == up);
	let mine = |up: bool| (above[index] == up).then_some(index);
	rest(false).chain(mine(false)).chain(rest(true)).chain(mine(true)).collect()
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
	/// 当前的长度，以及动画是否已经结束。
	pub fn length(&self, now: f64) -> (i32, bool) {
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

	fn at(x: i32, y: i32) -> Point {
		Point { x, y }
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
	fn raising_keeps_other_order() {
		assert_eq!(raise(&[0, 1, 2, 3], 1, &[false; 4]), [0, 2, 3, 1]);
		assert_eq!(raise(&[0, 1, 2, 3], 3, &[false; 4]), [0, 1, 2, 3]);
		// 置顶的总在最上面。
		assert_eq!(raise(&[0, 1, 2, 3], 1, &[false, false, false, true]), [0, 2, 1, 3]);
		assert_eq!(raise(&[0, 1, 2, 3], 0, &[true, false, false, true]), [1, 2, 3, 0]);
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
		assert_eq!(roll.length(9.0), (400, false));
		let mut last = 400;
		for step in 0..=22 {
			let (height, _) = roll.length(10.0 + f64::from(step) * 0.01);
			assert!(height <= last);
			last = height;
		}
		assert_eq!(roll.length(10.0 + ROLL_SECONDS), (45, true));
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
