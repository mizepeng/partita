//! 隐私模式里模糊开的文字和色团，合在一张大图里，画的时候平滑放大。
//!
//! 只有打码时才有这张大图和系统的图像组件，不打码以后全部还回去。
//! 文字在处理器上画成很小的位图再模糊，和 WPF 版一样，不为它加载模糊特效。

use std::collections::HashMap;
use std::mem::ManuallyDrop;

use windows::Win32::Graphics::Direct2D::Common::{D2D_RECT_F, D2D_RECT_U, D2D_SIZE_U, D2D1_ALPHA_MODE_PREMULTIPLIED, D2D1_COLOR_F, D2D1_PIXEL_FORMAT};
use windows::Win32::Graphics::Direct2D::{
	D2D1_BITMAP_OPTIONS_NONE, D2D1_BITMAP_PROPERTIES1, D2D1_DRAW_TEXT_OPTIONS_NONE, D2D1_INTERPOLATION_MODE_LINEAR, D2D1_RENDER_TARGET_PROPERTIES, D2D1_RENDER_TARGET_TYPE_SOFTWARE, D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE,
	ID2D1Bitmap1, ID2D1DeviceContext,
};
use windows::Win32::Graphics::DirectWrite::IDWriteTextLayout;
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
use windows::Win32::Graphics::Imaging::{CLSID_WICImagingFactory, GUID_WICPixelFormat32bppPBGRA, IWICImagingFactory, WICBitmapCacheOnLoad, WICRect};
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance};
use windows::core::Result;
use windows_numerics::{Matrix3x2, Vector2};

use crate::privacy::{BLOB, PAD, blob, blur, detail};

/// 大图有多宽，一开始有多高，和最多加到多高。
const WIDTH: usize = 512;
const HEIGHT: usize = 512;
const TALLEST: usize = 2048;

/// 一段文字：写了什么、用哪种字体、排在多大的地方、什么颜色、模糊到什么程度。
#[derive(Clone, PartialEq, Eq, Hash)]
struct Words {
	text: String,
	format: usize,
	room: (i32, i32),
	ink: [u8; 3],
	level: u8,
}

#[derive(Clone, PartialEq, Eq, Hash)]
enum Key {
	Words(Words),
	Blob([u8; 3]),
}

/// 从左到右、从上到下一行一行地放。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Shelf {
	x: usize,
	y: usize,
	/// 这一行里最高的。
	height: usize,
}

impl Shelf {
	/// 放一块进去，放不下时为空。
	fn place(&mut self, (width, height): (usize, usize), tall: usize) -> Option<(usize, usize)> {
		let mut next = *self;
		if next.x + width > WIDTH {
			next = Self { x: 0, y: next.y + next.height, height: 0 };
		}
		if width > WIDTH || next.y + height > tall {
			return None;
		}
		let at = (next.x, next.y);
		*self = Self { x: next.x + width, y: next.y, height: next.height.max(height) };
		Some(at)
	}
}

struct Atlas {
	bitmap: ID2D1Bitmap1,
	tall: usize,
	shelf: Shelf,
	places: HashMap<Key, D2D_RECT_F>,
}

/// 用到时才建的大图和图像组件。
#[derive(Default)]
pub struct Smears {
	wic: Option<IWICImagingFactory>,
	atlas: Option<Atlas>,
	/// 换过几次模糊图，检查有没有重复画用。
	pub made: u64,
}

fn sheet(context: &ID2D1DeviceContext, tall: usize) -> Result<ID2D1Bitmap1> {
	let format = D2D1_PIXEL_FORMAT { format: DXGI_FORMAT_B8G8R8A8_UNORM, alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED };
	let properties = D2D1_BITMAP_PROPERTIES1 { pixelFormat: format, dpiX: 96.0, dpiY: 96.0, bitmapOptions: D2D1_BITMAP_OPTIONS_NONE, colorContext: ManuallyDrop::new(None) };
	unsafe { context.CreateBitmap(D2D_SIZE_U { width: WIDTH as u32, height: tall as u32 }, None, 0, &properties) }
}

/// 要画的一段文字。
pub struct Line<'a> {
	pub text: &'a str,
	/// 排好的样子，和它用的是哪种字体。
	pub layout: &'a IDWriteTextLayout,
	pub format: usize,
	pub room: (i32, i32),
	/// 文字占着的范围，相对排版的左上角，像素。
	pub area: D2D_RECT_F,
	pub ink: [f32; 3],
	pub level: u8,
	pub scale: f32,
}

impl Smears {
	/// 有没有占着东西。
	pub const fn idle(&self) -> bool {
		self.atlas.is_none() && self.wic.is_none()
	}

	/// 换了字体，原来的都不能用了。不打码以后整个还回去。
	pub fn clear(&mut self) {
		(self.atlas, self.wic) = (None, None);
	}

	/// 把一段文字的模糊图平滑放大，盖在文字原来的地方。`at` 是排版的左上角。
	pub fn words(&mut self, context: &ID2D1DeviceContext, line: &Line, at: Vector2, opacity: f32) -> Result<()> {
		let (width, height) = ((line.area.right - line.area.left).max(1.0), (line.area.bottom - line.area.top).max(1.0));
		let to = D2D_RECT_F { left: at.x + line.area.left, top: at.y + line.area.top, right: at.x + line.area.left + width, bottom: at.y + line.area.top + height };
		let ink = line.ink.map(|v| (v * 255.0).round() as u8);
		let key = Key::Words(Words { text: line.text.to_owned(), format: line.format, room: line.room, ink, level: line.level });
		let from = match self.atlas.as_ref().and_then(|a| a.places.get(&key)) {
			Some(&found) => found,
			None => {
				// 每像素画多细，特别长的再粗一点，大图里放得下。
				let most = (WIDTH - 2 * PAD) as f32;
				let fine = (detail(line.level) / line.scale).min(most / width).min(most / height);
				let size = ((width * fine).ceil() as usize + 2 * PAD, (height * fine).ceil() as usize + 2 * PAD);
				let mut pixels = self.sketch(context, line, fine, size)?;
				blur(&mut pixels, size.0, size.1);
				self.keep(context, key, &pixels, size)?
			}
		};
		if let Some(atlas) = &self.atlas {
			// 每一块最外面一圈都是透明的，放大时采到旁边的也没有颜色。
			unsafe { context.DrawBitmap(&atlas.bitmap, Some(&to), opacity, D2D1_INTERPOLATION_MODE_LINEAR, Some(&from), None) };
		}
		Ok(())
	}

	/// 代替图标的色团，`tint` 是图标的主色。返回大图和它在里面的哪一块。
	pub fn blob(&mut self, context: &ID2D1DeviceContext, tint: [f32; 3]) -> Result<(ID2D1Bitmap1, D2D_RECT_F)> {
		let color = tint.map(|v| (v * 255.0).round() as u8);
		let key = Key::Blob(color);
		let from = match self.atlas.as_ref().and_then(|a| a.places.get(&key)) {
			Some(&found) => found,
			None => self.keep(context, key, &blob(color), (BLOB, BLOB))?,
		};
		Ok((self.atlas.as_ref().expect("刚放进去").bitmap.clone(), from))
	}

	/// 在处理器上把文字画成很小的位图。
	fn sketch(&mut self, context: &ID2D1DeviceContext, line: &Line, fine: f32, (width, height): (usize, usize)) -> Result<Vec<u8>> {
		unsafe {
			let wic = match &self.wic {
				Some(wic) => wic,
				None => self.wic.insert(CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)?),
			};
			let bitmap = wic.CreateBitmap(width as u32, height as u32, &GUID_WICPixelFormat32bppPBGRA, WICBitmapCacheOnLoad)?;
			let format = D2D1_PIXEL_FORMAT { format: DXGI_FORMAT_B8G8R8A8_UNORM, alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED };
			let target = context.GetFactory()?.CreateWicBitmapRenderTarget(&bitmap, &D2D1_RENDER_TARGET_PROPERTIES { r#type: D2D1_RENDER_TARGET_TYPE_SOFTWARE, pixelFormat: format, dpiX: 96.0, dpiY: 96.0, ..Default::default() })?;
			let [r, g, b] = line.ink;
			let brush = target.CreateSolidColorBrush(&D2D1_COLOR_F { r, g, b, a: 1.0 }, None)?;
			target.BeginDraw();
			target.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE);
			target.Clear(None);
			target.SetTransform(&Matrix3x2 { m11: fine, m12: 0.0, m21: 0.0, m22: fine, m31: PAD as f32 - line.area.left * fine, m32: PAD as f32 - line.area.top * fine });
			target.DrawTextLayout(Vector2::default(), line.layout, &brush, D2D1_DRAW_TEXT_OPTIONS_NONE);
			target.EndDraw(None, None)?;
			let mut pixels = vec![0; width * height * 4];
			bitmap.CopyPixels(&WICRect { X: 0, Y: 0, Width: width as i32, Height: height as i32 }, width as u32 * 4, &mut pixels)?;
			Ok(pixels)
		}
	}

	/// 存进大图，返回放在哪里。放不下先加高，加到头就从头再来。
	fn keep(&mut self, context: &ID2D1DeviceContext, key: Key, pixels: &[u8], size: (usize, usize)) -> Result<D2D_RECT_F> {
		self.made += 1;
		let atlas = match &mut self.atlas {
			Some(atlas) => atlas,
			None => self.atlas.insert(Atlas { bitmap: sheet(context, HEIGHT)?, tall: HEIGHT, shelf: Shelf::default(), places: HashMap::new() }),
		};
		let (x, y) = loop {
			if let Some(at) = atlas.shelf.place(size, atlas.tall) {
				break at;
			}
			// 前面画的还没有真正画下去，换掉大图以前先画完。
			unsafe { context.Flush(None, None)? };
			if atlas.tall < TALLEST {
				let larger = sheet(context, atlas.tall * 2)?;
				unsafe { larger.CopyFromBitmap(None, &atlas.bitmap, None)? };
				(atlas.bitmap, atlas.tall) = (larger, atlas.tall * 2);
			} else {
				atlas.shelf = Shelf::default();
				atlas.places.clear();
			}
		};
		let area = D2D_RECT_U { left: x as u32, top: y as u32, right: (x + size.0) as u32, bottom: (y + size.1) as u32 };
		unsafe { atlas.bitmap.CopyFromMemory(Some(&area), pixels.as_ptr().cast(), size.0 as u32 * 4)? };
		let place = D2D_RECT_F { left: x as f32, top: y as f32, right: (x + size.0) as f32, bottom: (y + size.1) as f32 };
		atlas.places.insert(key, place);
		Ok(place)
	}
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn pieces_fill_rows() {
		let mut shelf = Shelf::default();
		assert_eq!(shelf.place((300, 10), 40), Some((0, 0)));
		assert_eq!(shelf.place((200, 14), 40), Some((300, 0)));
		// 这一行放不下，换到最高的那一块下面。
		assert_eq!(shelf.place((20, 8), 40), Some((0, 14)));
		assert_eq!(shelf.place((WIDTH, 18), 40), Some((0, 22)));
		let full = shelf;
		assert_eq!((shelf.place((1, 1), 40), shelf.place((WIDTH + 1, 1), 40)), (None, None));
		// 放不下时留在原处，加高以后接着放。
		assert_eq!(shelf, full);
		assert_eq!(shelf.place((1, 1), 80), Some((0, 40)));
	}
}
