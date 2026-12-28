//! 预览窗口开多大。规则与 WPF 版 `Views/FilePreviewWindow.Sizing.cs` 一致：工作区和图片按像素算，界面的留白按屏幕缩放换算。

use crate::model::Rect;
use crate::preview::{Kind, LONGEST_EDGE, Reply, extension, kind_of};

/// 窗口最小多大，DIP。
pub const LEAST: (f32, f32) = (380.0, 282.0);

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Sizing {
	pub kind: Kind,
	/// 解码出来的图片多大。
	pub pixels: (u32, u32),
}

impl Sizing {
	/// 还没读完时按扩展名估计，读完以后按内容。
	pub fn of(path: &str, folder: bool, reply: Option<&Reply>) -> Self {
		let extension = extension(path);
		let kind = reply.map_or_else(|| if folder { Kind::Folder } else { kind_of(&extension) }, |r| r.kind);
		let kind = match (kind, &*extension) {
			(Kind::Text, "csv" | "tsv") => Kind::Spreadsheet,
			(Kind::Text, "md" | "mdown" | "markdown") => Kind::Document,
			_ => kind,
		};
		Self { kind, pixels: reply.map_or((0, 0), |r| (r.width, r.height)) }
	}

	/// 窗口放在屏幕上哪里。`anchor` 是居中对着的一块，`font` 是界面的字号。
	pub fn bounds(&self, work: Rect, scale: f32, font: f32, anchor: Rect) -> Rect {
		let px = |v: f32| (v * scale).ceil() as i32;
		let most = |whole: i32, least: f32| whole.min(px(least).max((whole as f32 * 0.9) as i32));
		let (widest, tallest) = (most(work.width(), LEAST.0), most(work.height(), LEAST.1));
		let (width, height) = match self.kind {
			Kind::Document | Kind::Pdf => (1100.0, 1180.0),
			Kind::Spreadsheet => (1380.0, 980.0),
			Kind::Slides => (1360.0, 810.0),
			Kind::Text => (960.0, 780.0),
			Kind::Video => (1040.0, 710.0),
			Kind::Audio => (740.0, 340.0),
			Kind::Information => (660.0, 360.0),
			Kind::Folder | Kind::Archive | Kind::Image => (820.0, 560.0),
		};
		let (mut w, mut h) = (px(width), px(height));
		if self.kind == Kind::Image && self.pixels.0 > 0 && self.pixels.1 > 0 {
			// 给边框、标题、工具栏和图片四周的间距留地方，窄的时候工具栏会换行。
			let narrowest = px((500.0 * font / 14.0 + 2.0).max(520.0));
			let across = px(48.0);
			let down = px(160.0 + (font - 14.0).max(0.0) * 2.0 + if widest < narrowest { 48.0 } else { 0.0 });
			let fit = ((widest - across) as f32 / self.pixels.0 as f32).min((tallest - down) as f32 / self.pixels.1 as f32).min(1.0);
			w = narrowest.max(across + (self.pixels.0 as f32 * fit).ceil() as i32);
			h = px(LEAST.1).max(down + (self.pixels.1 as f32 * fit).ceil() as i32);
		}
		let (w, h) = (w.min(widest), h.min(tallest));
		let x = (anchor.left + (anchor.width() - w) / 2).clamp(work.left, work.right - w);
		let y = (anchor.top + (anchor.height() - h) / 2).clamp(work.top, work.bottom - h);
		Rect::new(x, y, w, h)
	}

	/// 解码到最长的边多少像素。`window` 是窗口会有多大。
	pub fn edge(&self, work: Rect, window: Rect) -> u32 {
		let wanted = if self.kind == Kind::Image { work.width().max(work.height()) as f32 } else { window.width().max(window.height()) as f32 * 1.5 };
		(wanted as u32).clamp(800, LONGEST_EDGE)
	}
}

#[cfg(test)]
mod tests {
	use super::*;

	const WORK: Rect = Rect { left: 0, top: 0, right: 3840, bottom: 2088 };

	fn image(width: u32, height: u32) -> Sizing {
		Sizing { kind: Kind::Image, pixels: (width, height) }
	}

	#[test]
	fn kinds_have_their_own_size() {
		let plain = |path: &str, folder: bool| Sizing::of(path, folder, None).bounds(WORK, 1.5, 14.0, WORK);
		assert_eq!(plain("a.txt", false), Rect::new(1200, 459, 1440, 1170));
		assert_eq!((plain("a", true).width(), plain("a", true).height()), (1230, 840));
		// 装不下时最多占工作区的九成。
		assert_eq!((plain("a.pdf", false).width(), plain("a.pdf", false).height()), (1650, 1770));
		assert_eq!(plain("a.xlsx", false).width(), 2070);
		let reply = Reply { kind: Kind::Text, ..Default::default() };
		assert_eq!([Sizing::of("a.csv", false, Some(&reply)).kind, Sizing::of("a.md", false, Some(&reply)).kind, Sizing::of("a.rs", false, Some(&reply)).kind], [Kind::Spreadsheet, Kind::Document, Kind::Text]);
	}

	#[test]
	fn pictures_fit_without_growing() {
		let small = image(300, 200).bounds(WORK, 1.0, 14.0, WORK);
		assert_eq!((small.width(), small.height()), (520, 360));
		let large = image(2048, 1024).bounds(WORK, 1.0, 14.0, WORK);
		assert_eq!((large.width(), large.height()), (2096, 1184));
		// 放不下就按比例缩小，留白不变。
		let tall = image(1024, 4096).bounds(WORK, 1.0, 14.0, WORK);
		assert_eq!((tall.width(), tall.height()), (520, 1879));
	}

	#[test]
	fn stays_centered_and_inside() {
		let anchor = Rect::new(3700, 1900, 100, 100);
		let at = image(300, 200).bounds(WORK, 1.0, 14.0, anchor);
		assert_eq!((at.right, at.bottom), (3840, 2088));
		assert_eq!(image(300, 200).bounds(WORK, 1.0, 14.0, Rect::new(1000, 1000, 520, 360)), Rect::new(1000, 1000, 520, 360));
	}

	#[test]
	fn decodes_for_the_window_it_will_have() {
		assert_eq!(image(1, 1).edge(WORK, WORK), 2048);
		let text = Sizing::of("a.pdf", false, None);
		assert_eq!((text.edge(WORK, Rect::new(0, 0, 400, 300)), text.edge(WORK, Rect::new(0, 0, 900, 1000))), (800, 1500));
	}
}
