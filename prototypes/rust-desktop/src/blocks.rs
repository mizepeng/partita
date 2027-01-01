//! 一组实心的方块。每一块都是拉伸开的一个像素，跟着鼠标变时只改位置和大小，不画任何东西。

use windows::Win32::Graphics::DirectComposition::{DCOMPOSITION_BITMAP_INTERPOLATION_MODE_NEAREST_NEIGHBOR, DCOMPOSITION_BORDER_MODE_HARD, IDCompositionSurface, IDCompositionVisual, IDCompositionVisual2};
use windows::core::{Interface, Result};
use windows_numerics::Matrix3x2;

use crate::gpu::Gpu;
use crate::model::Rect;

/// 预乘透明度的颜色。
pub const fn premultiply(color: [u8; 3], alpha: u8) -> [f32; 4] {
	let a = alpha as f32 / 255.0;
	[color[0] as f32 / 255.0 * a, color[1] as f32 / 255.0 * a, color[2] as f32 / 255.0 * a, a]
}

/// 丢弃时从画面上拿走，随下一次提交生效。
pub struct Blocks {
	parent: IDCompositionVisual,
	root: IDCompositionVisual2,
	/// 每种颜色一个像素。
	dots: Vec<IDCompositionSurface>,
	parts: Vec<IDCompositionVisual2>,
}

impl Blocks {
	/// 放在 `parent` 的最上面，里面用 `parent` 的坐标。`colors` 要预乘透明度。
	pub fn new(gpu: &Gpu, parent: &IDCompositionVisual, colors: &[[f32; 4]]) -> Result<Self> {
		let dot = |&color: &[f32; 4]| -> Result<IDCompositionSurface> {
			let layer = gpu.create_temporary_layer(1, 1)?;
			gpu.fill(&layer, color);
			let surface = gpu.create_surface(1, 1)?;
			gpu.upload(&surface, &layer, 1, 1)?;
			Ok(surface)
		};
		let dots = colors.iter().map(dot).collect::<Result<_>>()?;
		unsafe {
			let root = gpu.composition.CreateVisual()?;
			// 没有参照时，假才是放到最上面。
			parent.AddVisual(&root, false, None)?;
			Ok(Self { parent: parent.clone(), root, dots, parts: Vec::new() })
		}
	}

	/// 换成这些方块，每个是范围和第几种颜色，后面的盖住前面的。
	pub fn show(&mut self, gpu: &Gpu, blocks: &[(Rect, usize)]) -> Result<()> {
		unsafe {
			for part in self.parts.drain(blocks.len().min(self.parts.len())..) {
				self.root.RemoveVisual(&part)?;
			}
			while self.parts.len() < blocks.len() {
				let part = gpu.composition.CreateVisual()?;
				// 不插值，边缘才是实的。
				part.SetBitmapInterpolationMode(DCOMPOSITION_BITMAP_INTERPOLATION_MODE_NEAREST_NEIGHBOR)?;
				part.SetBorderMode(DCOMPOSITION_BORDER_MODE_HARD)?;
				self.root.AddVisual(&part, false, None)?;
				self.parts.push(part);
			}
			for (part, &(area, color)) in self.parts.iter().zip(blocks) {
				part.SetContent(&self.dots[color])?;
				part.SetTransform2(&Matrix3x2 { m11: area.width() as f32, m12: 0.0, m21: 0.0, m22: area.height() as f32, m31: area.left as f32, m32: area.top as f32 })?;
			}
		}
		Ok(())
	}
}

impl Drop for Blocks {
	fn drop(&mut self) {
		let _ = self.root.cast::<IDCompositionVisual>().and_then(|root| unsafe { self.parent.RemoveVisual(&root) });
	}
}
