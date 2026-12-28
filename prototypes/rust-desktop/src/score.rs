//! 分区里的五线谱装饰：标题后面、标签之间和每一行图标后面。照品牌规范 `docs/dev/brand.md` 和 WPF 版 `Views/StaffDecoration.cs`。
//!
//! 这里只算位置，坐标沿着标题栏走，标题栏竖放时用 [`Score::upright`] 转过去。线都是一个物理像素粗，对齐像素。

use crate::model::Rect;

/// 标题栏谱线的线距，整组高 16。
const TITLE_GAP: f32 = 4.0;
/// 谱线末端离标题栏内容区的右边多远。
pub const TITLE_END: f32 = 6.0;
/// 起头渐显多长。
pub const TITLE_FADE: f32 = 36.0;
/// 不到这么长就不画。
const SHORTEST: f32 = 24.0;
/// 图标后面的谱线离左右两边多远。
const INSET: f32 = 8.0;

/// 一组谱线：五条横线、几道小节线和几个音符。
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Score {
	pub lines: Vec<Rect>,
	pub bars: Vec<Rect>,
	pub notes: Vec<Rect>,
}

/// 谱线、小节线和音符各有多不透明。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Tones {
	pub line: f32,
	pub bar: f32,
	pub note: f32,
}

/// 标题栏里的。浅色分区上的深灰线浓一点才看得出。
pub const fn title_tones(light: bool) -> Tones {
	if light { Tones { line: 0.07, bar: 0.11, note: 0.19 } } else { Tones { line: 0.06, bar: 0.09, note: 0.16 } }
}

/// 图标后面的，淡一些，不和图标抢。
pub const fn icon_tones(light: bool) -> Tones {
	if light { Tones { line: 0.06, bar: 0.1, note: 0.14 } } else { Tones { line: 0.05, bar: 0.08, note: 0.12 } }
}

fn snap(value: f32) -> i32 {
	value.round_ties_even() as i32
}

/// 一道小节线，右边贴着 `x`，从第一线到第五线。
fn bar(x: f32, center: f32, gap: f32) -> Rect {
	let right = snap(x);
	Rect { left: right - 1, right, top: snap(center - gap * 2.0 - 0.5), bottom: snap(center + gap * 2.0 + 0.5) }
}

impl Score {
	fn staff(x0: f32, x1: f32, center: f32, gap: f32) -> Self {
		let lines = (-2..=2_i8).map(|i| Rect::new(snap(x0), snap(center + f32::from(i) * gap - 0.5), snap(x1) - snap(x0), 1)).collect();
		Self { lines, bars: vec![bar(x1, center, gap)], notes: Vec::new() }
	}

	/// 照标志的一组音符有多宽，`one` 是一个 DIP。
	fn motif_width(gap: f32, one: f32) -> f32 {
		gap * 2.25 * 2.0 + gap * 36.0 / 28.0 * 2.0 + gap * 2.0 + one
	}

	/// 从 `x` 起画一组音符：两个音符、一道小节线、两个音符，沿四个间从低到高。
	fn motif(&mut self, x: f32, center: f32, gap: f32, one: f32) {
		let (step, side) = (gap * 2.25, gap * 36.0 / 28.0);
		let right = x + step + side + gap + one;
		let size = snap(side).max(1);
		for (left, space) in [(x, 0.0), (x + step, 1.0), (right + gap, 2.0), (right + gap + step, 3.0)] {
			self.notes.push(Rect::new(snap(left), snap(center + (1.5 - space) * gap - size as f32 / 2.0), size, size));
		}
		self.bars.push(bar(right, center, gap));
	}

	/// 标题栏里从 `x0` 到 `x1` 的谱线，太短时没有，放得下时末尾有一组音符。
	pub fn title(x0: f32, x1: f32, center: f32, scale: f32) -> Option<Self> {
		if x1 - x0 < SHORTEST * scale {
			return None;
		}
		let gap = TITLE_GAP * scale;
		let (mut score, width) = (Self::staff(x0, x1, center, gap), Self::motif_width(gap, scale));
		if x1 - x0 >= (TITLE_FADE + 24.0) * scale + width {
			score.motif(x1 - 9.0 * scale - width, center, gap, scale);
		}
		Some(score)
	}

	/// 两个标签之间的一道小节线，`end` 是前一个标签连同后面空隙的末端。
	pub fn between_tabs(end: f32, center: f32, scale: f32) -> Self {
		Self { bars: vec![bar(end - 1.5 * scale, center, TITLE_GAP * scale)], ..Default::default() }
	}

	/// 一行图标后面的谱线。`left` 到 `right` 是列表的范围，`center` 是图标的中线，`icon` 是图标的边长，`last` 是这一行最右边那格的右边。
	pub fn behind_icons((left, right): (f32, f32), center: f32, icon: f32, last: f32, scale: f32) -> Option<Self> {
		let (x0, x1) = (left + INSET * scale, right - INSET * scale);
		if x1 - x0 < SHORTEST * scale {
			return None;
		}
		// 线距按 DIP 取整，各种缩放比例下样子一样。
		let gap = (icon / scale * 9.0 / 48.0).round_ties_even() * scale;
		let (mut score, width) = (Self::staff(x0, x1, center, gap), Self::motif_width(gap, scale));
		let motif = x1 - 13.0 * scale - width;
		if motif >= last + 16.0 * scale {
			score.motif(motif, center, gap, scale);
		}
		Some(score)
	}

	/// 顺时针转 90 度：横着的走向变成从上到下，`double` 是中线位置的两倍。
	pub fn upright(self, double: i32) -> Self {
		let turn = |all: Vec<Rect>| all.into_iter().map(|r| Rect { left: double - r.bottom, top: r.left, right: double - r.top, bottom: r.right }).collect();
		Self { lines: turn(self.lines), bars: turn(self.bars), notes: turn(self.notes) }
	}
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn title_staff_ends_with_a_bar_and_a_motif() {
		let score = Score::title(100.0, 400.0, 15.0, 1.0).unwrap();
		assert_eq!(score.lines.iter().map(|r| (r.left, r.right, r.top, r.height())).collect::<Vec<_>>(), [6, 10, 14, 18, 22].map(|y| (100, 400, y, 1)));
		assert_eq!(score.bars[0], Rect { left: 399, top: 6, right: 400, bottom: 24 });
		// 四个音符从低到高，最后一个离末尾的小节线 8。
		assert_eq!(score.notes.len(), 4);
		assert!(score.notes.windows(2).all(|w| w[0].top > w[1].top && w[0].right < w[1].left), "{score:?}");
		assert_eq!((score.notes[3].right, score.notes[3].width()), (391, 5));
		assert!(score.notes.iter().all(|n| (6..24).contains(&n.top) && n.bottom <= 23));
	}

	#[test]
	fn short_titles_have_no_motif() {
		assert_eq!(Score::title(100.0, 123.0, 15.0, 1.0), None);
		assert_eq!(Score::title(100.0, 180.0, 15.0, 1.0).unwrap().notes, []);
	}

	#[test]
	fn icon_rows_keep_the_motif_clear_of_the_last_icon() {
		let row = |last: f32| Score::behind_icons((0.0, 600.0), 100.0, 72.0, last, 1.5).unwrap();
		let roomy = row(300.0);
		assert_eq!((roomy.lines[0].left, roomy.lines[0].right, roomy.notes.len(), roomy.bars.len()), (12, 588, 4, 2));
		// 48 的图标线距 9，150% 时每条隔 13.5。
		assert_eq!(roomy.lines[4].top - roomy.lines[0].top, 54);
		assert!(roomy.notes[0].left >= 324);
		assert_eq!(row(480.0).notes, []);
	}

	#[test]
	fn turned_staff_runs_down_with_high_notes_on_the_right() {
		let flat = Score::title(100.0, 400.0, 15.0, 1.0).unwrap();
		let turned = flat.clone().upright(30);
		assert_eq!(turned.bars[0], Rect { left: 6, top: 399, right: 24, bottom: 400 });
		assert!(turned.notes.windows(2).all(|w| w[0].left < w[1].left && w[0].bottom < w[1].top));
		assert_eq!(turned.lines[0], Rect { left: 23, top: 100, right: 24, bottom: 400 });
	}
}
