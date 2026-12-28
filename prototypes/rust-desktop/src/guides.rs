//! 拖动分区时的提示线：蓝线标对齐，两头带短竖的金线标间距。深色的描边让它在浅色壁纸上也看得清。样子与 WPF 版 `DrawFrameWindow.ShowGuide` 一致。

use windows::Win32::Graphics::DirectComposition::IDCompositionVisual;
use windows::core::Result;

use crate::align::Guide;
use crate::blocks::{Blocks, premultiply};
use crate::gpu::Gpu;
use crate::model::Rect;

const COLORS: [[f32; 4]; 3] = [premultiply([0x60, 0xA5, 0xFA], 0xFF), premultiply([0xFF, 0xCE, 0x55], 0xFF), premultiply([0x11, 0x18, 0x27], 0x90)];
const BLUE: usize = 0;
const GOLD: usize = 1;
const OUTLINE: usize = 2;

pub struct Guides {
	blocks: Blocks,
	shown: Vec<Guide>,
}

impl Guides {
	/// 放在 `parent` 的最上面，里面用 `parent` 的坐标。
	pub fn new(gpu: &Gpu, parent: &IDCompositionVisual) -> Result<Self> {
		Ok(Self { blocks: Blocks::new(gpu, parent, &COLORS)?, shown: Vec::new() })
	}

	pub fn shown(&self) -> &[Guide] {
		&self.shown
	}

	/// 换成这几条线，返回有没有变。
	pub fn show(&mut self, gpu: &Gpu, guides: Vec<Guide>, scale: f32) -> Result<bool> {
		if self.shown == guides {
			return Ok(false);
		}
		self.blocks.show(gpu, &guides.iter().flat_map(|g| parts(g, scale)).collect::<Vec<_>>())?;
		self.shown = guides;
		Ok(true)
	}
}

/// 一条线由哪些方块拼成，描边在前，线在后，线会盖住描边。
fn parts(guide: &Guide, scale: f32) -> Vec<(Rect, usize)> {
	let length = guide.to - guide.from;
	let stroke = (scale.round_ties_even() as i32).max(1);
	let thick = stroke + 2 + if guide.gap { 6 * stroke } else { 0 };
	let pad = (thick - stroke) / 2;
	let ink = if guide.gap { GOLD } else { BLUE };
	// 沿着线的从哪到哪，横着的从哪到哪。
	let mut list = Vec::new();
	let mut add = |along: (i32, i32), across: (i32, i32), color| {
		if along.1 > along.0 && across.1 > across.0 {
			list.push((along, across, color));
		}
	};
	let ends = if guide.gap { stroke.min(length) } else { 0 };
	if guide.gap {
		// 短竖里侧的描边，太短时两头碰到一起只画一次。
		let (left, right) = (stroke, length - stroke - 1);
		if right >= left {
			add((left, left + 1), (0, thick), OUTLINE);
		}
		if right > left {
			add((right, right + 1), (0, thick), OUTLINE);
		}
	}
	let inner = if guide.gap { (stroke + 1, length - stroke - 1) } else { (0, length) };
	add(inner, (pad - 1, pad), OUTLINE);
	add(inner, (pad + stroke, pad + stroke + 1), OUTLINE);
	add((0, length), (pad, pad + stroke), ink);
	add((0, ends), (0, thick), ink);
	add(((length - stroke).max(ends), length), (0, if guide.gap { thick } else { 0 }), ink);
	let (from, top) = (guide.from, guide.at - thick / 2);
	let place = |((a, b), (c, d), color): ((i32, i32), (i32, i32), usize)| {
		let (a, b, c, d) = (from + a, from + b, top + c, top + d);
		(if guide.horizontal { Rect { left: a, top: c, right: b, bottom: d } } else { Rect { left: c, top: a, right: d, bottom: b } }, color)
	};
	list.into_iter().map(place).collect()
}

#[cfg(test)]
mod tests {
	use super::*;

	/// 正式版逐个像素的算法：`along` 是沿着线的第几个像素，`across` 是横着的第几个。
	fn expected(guide: &Guide, stroke: i32, thick: i32, along: i32, across: i32) -> Option<usize> {
		let length = guide.to - guide.from;
		let tip = if guide.gap { along.min(length - along - 1) } else { i32::MAX };
		let edge = across.min(thick - 1 - across);
		let pad = (thick - stroke) / 2;
		if edge >= pad || tip < stroke {
			Some(if guide.gap { GOLD } else { BLUE })
		} else {
			(edge == pad - 1 || tip == stroke).then_some(OUTLINE)
		}
	}

	#[test]
	fn the_pixels_match_wpf() {
		for scale in [1.0, 1.25, 1.5, 2.0, 2.25] {
			for (gap, horizontal) in [(false, true), (true, true), (true, false), (false, false)] {
				for length in [1, 2, 3, 4, 5, 6, 7, 8, 12, 40] {
					let guide = Guide { horizontal, from: 100, to: 100 + length, at: 50, gap };
					let stroke = (scale as f64).round_ties_even() as i32;
					let thick = stroke + 2 + if gap { 6 * stroke } else { 0 };
					let parts = parts(&guide, scale);
					for along in -2..length + 2 {
						for across in -2..thick + 2 {
							let (a, b) = (100 + along, 50 - thick / 2 + across);
							let point = if horizontal { crate::model::Point { x: a, y: b } } else { crate::model::Point { x: b, y: a } };
							let over: Vec<usize> = parts.iter().filter(|p| p.0.contains(point)).map(|p| p.1).collect();
							let inside = (0..length).contains(&along) && (0..thick).contains(&across);
							let want = if inside { expected(&guide, stroke, thick, along, across) } else { None };
							assert_eq!(over.last().copied(), want, "{guide:?} {scale} {along},{across}");
							// 半透明的描边叠两次会变深。
							assert!(over.iter().filter(|&&c| c == OUTLINE).count() < 2);
						}
					}
				}
			}
		}
	}
}
