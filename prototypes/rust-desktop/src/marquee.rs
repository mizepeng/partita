//! 选框：半透明的底加四条细边。

use windows::Win32::Graphics::DirectComposition::IDCompositionVisual;
use windows::core::Result;

use crate::blocks::{Blocks, premultiply};
use crate::gpu::Gpu;
use crate::model::Rect;

/// 底是 #3B82F6 的两成，边是 #60A5FA 的八成。
const COLORS: [[f32; 4]; 2] = [premultiply([0x3B, 0x82, 0xF6], 0x33), premultiply([0x60, 0xA5, 0xFA], 0xCC)];

/// 丢弃时从画面上拿走，随下一次提交生效。
pub struct Marquee {
	blocks: Blocks,
	placed: Rect,
}

/// 底和四条边各占哪里，边画在里面，互不重叠。
fn split(area: Rect, thick: i32) -> [Rect; 5] {
	let Rect { left, top, right, bottom } = area;
	let (across, down) = (thick.min(area.width()), thick.min(area.height()));
	let (inner_top, inner_bottom) = (top + down, (bottom - down).max(top + down));
	[
		Rect { left: left + across, top: inner_top, right: (right - across).max(left + across), bottom: inner_bottom },
		Rect { bottom: inner_top, ..area },
		Rect { top: inner_bottom, ..area },
		Rect { left, top: inner_top, right: left + across, bottom: inner_bottom },
		Rect { left: (right - across).max(left + across), top: inner_top, right, bottom: inner_bottom },
	]
}

impl Marquee {
	/// 放在 `parent` 的最上面，里面用 `parent` 的坐标。
	pub fn new(gpu: &Gpu, parent: &IDCompositionVisual) -> Result<Self> {
		Ok(Self { blocks: Blocks::new(gpu, parent, &COLORS)?, placed: Rect::default() })
	}

	/// 画在哪里，坐标和 `parent` 里的一样。
	pub const fn placed(&self) -> Rect {
		self.placed
	}

	/// 挪到 `area`，返回有没有变。
	pub fn place(&mut self, gpu: &Gpu, area: Rect, thick: i32) -> Result<bool> {
		if std::mem::replace(&mut self.placed, area) == area {
			return Ok(false);
		}
		let [fill, edges @ ..] = split(area, thick);
		let edges = edges.into_iter().map(|e| (e, 1));
		self.blocks.show(gpu, &std::iter::once((fill, 0)).chain(edges).collect::<Vec<_>>())?;
		Ok(true)
	}
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn the_parts_cover_the_area_once() {
		for (width, height) in [(40, 30), (3, 9), (1, 1), (0, 7), (2, 2)] {
			let area = Rect::new(-5, 8, width, height);
			let parts = split(area, 2);
			let covered: i32 = parts.iter().map(|p| p.width().max(0) * p.height().max(0)).sum();
			assert_eq!(covered, width * height, "{width}×{height}");
			for (i, a) in parts.iter().enumerate() {
				assert!(a.is_empty() || area.encloses(*a));
				assert!(parts[i + 1..].iter().all(|b| a.intersect(*b).is_none()));
			}
		}
	}
}
