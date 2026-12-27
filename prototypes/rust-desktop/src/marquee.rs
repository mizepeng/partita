//! 选框：半透明的底加四条细边。每一块都是拉伸开的一个像素，跟着鼠标变时只改位置和大小，不画任何东西。

use windows::Win32::Graphics::DirectComposition::{DCOMPOSITION_BITMAP_INTERPOLATION_MODE_NEAREST_NEIGHBOR, DCOMPOSITION_BORDER_MODE_HARD, IDCompositionSurface, IDCompositionVisual, IDCompositionVisual2};
use windows::core::{Interface, Result};
use windows_numerics::Matrix3x2;

use crate::gpu::Gpu;
use crate::model::Rect;

/// 底和边的颜色，预乘透明度。底是 #3B82F6 的两成，边是 #60A5FA 的八成。
const FILL: [f32; 4] = premultiply([0x3B, 0x82, 0xF6], 0x33);
const EDGE: [f32; 4] = premultiply([0x60, 0xA5, 0xFA], 0xCC);

const fn premultiply(color: [u8; 3], alpha: u8) -> [f32; 4] {
	let a = alpha as f32 / 255.0;
	[color[0] as f32 / 255.0 * a, color[1] as f32 / 255.0 * a, color[2] as f32 / 255.0 * a, a]
}

/// 丢弃时从画面上拿走，随下一次提交生效。
pub struct Marquee {
	parent: IDCompositionVisual,
	root: IDCompositionVisual2,
	/// 底、上、下、左、右。
	parts: [IDCompositionVisual2; 5],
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
		let dot = |color: [f32; 4]| -> Result<IDCompositionSurface> {
			let layer = gpu.create_temporary_layer(1, 1)?;
			gpu.fill(&layer, color);
			let surface = gpu.create_surface(1, 1)?;
			gpu.upload(&surface, &layer, 1, 1)?;
			Ok(surface)
		};
		let (fill, edge) = (dot(FILL)?, dot(EDGE)?);
		unsafe {
			let root = gpu.composition.CreateVisual()?;
			let part = |surface: &IDCompositionSurface| -> Result<IDCompositionVisual2> {
				let visual = gpu.composition.CreateVisual()?;
				visual.SetContent(surface)?;
				// 不插值，边缘才是实的。
				visual.SetBitmapInterpolationMode(DCOMPOSITION_BITMAP_INTERPOLATION_MODE_NEAREST_NEIGHBOR)?;
				visual.SetBorderMode(DCOMPOSITION_BORDER_MODE_HARD)?;
				root.AddVisual(&visual, true, None)?;
				Ok(visual)
			};
			let parts = [part(&fill)?, part(&edge)?, part(&edge)?, part(&edge)?, part(&edge)?];
			parent.AddVisual(&root, true, None)?;
			Ok(Self { parent: parent.clone(), root, parts, placed: Rect::default() })
		}
	}

	/// 画在哪里，坐标和 `parent` 里的一样。
	pub const fn placed(&self) -> Rect {
		self.placed
	}

	/// 挪到 `area`，返回有没有变。
	pub fn place(&mut self, area: Rect, thick: i32) -> Result<bool> {
		if std::mem::replace(&mut self.placed, area) == area {
			return Ok(false);
		}
		for (visual, part) in self.parts.iter().zip(split(area, thick)) {
			let matrix = Matrix3x2 { m11: part.width() as f32, m12: 0.0, m21: 0.0, m22: part.height() as f32, m31: part.left as f32, m32: part.top as f32 };
			unsafe { visual.SetTransform2(&matrix)? };
		}
		Ok(true)
	}
}

impl Drop for Marquee {
	fn drop(&mut self) {
		let _ = self.root.cast::<IDCompositionVisual>().and_then(|root| unsafe { self.parent.RemoveVisual(&root) });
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
