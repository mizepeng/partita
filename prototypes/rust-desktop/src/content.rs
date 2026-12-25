//! 用 Direct2D 和 DirectWrite 画标题、图标和文字。只在内容变化时画，拖动时不重画。

use std::mem::ManuallyDrop;

use windows::Win32::Graphics::Direct2D::Common::{D2D_RECT_F, D2D_SIZE_U, D2D1_ALPHA_MODE_PREMULTIPLIED, D2D1_COLOR_F, D2D1_PIXEL_FORMAT};
use windows::Win32::Graphics::Direct2D::{
	D2D1_ANTIALIAS_MODE_ALIASED, D2D1_BITMAP_OPTIONS_CANNOT_DRAW, D2D1_BITMAP_OPTIONS_NONE, D2D1_BITMAP_OPTIONS_TARGET, D2D1_BITMAP_PROPERTIES1, D2D1_DEVICE_CONTEXT_OPTIONS_NONE,
	D2D1_DRAW_TEXT_OPTIONS_NONE, D2D1_FACTORY_TYPE_SINGLE_THREADED, D2D1_INTERPOLATION_MODE_NEAREST_NEIGHBOR, D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE, D2D1CreateFactory,
	ID2D1Bitmap1, ID2D1Device, ID2D1DeviceContext, ID2D1Factory1, ID2D1SolidColorBrush,
};
use windows::Win32::Graphics::DirectWrite::*;
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
use windows::Win32::Graphics::Dxgi::{IDXGIDevice, IDXGISurface};
use windows::Win32::Graphics::Imaging::{GUID_WICPixelFormat32bppPBGRA, IWICImagingFactory, WICBitmapDitherTypeNone, WICBitmapPaletteTypeCustom, WICRect};
use windows::Win32::UI::Shell::{
	SHDefExtractIconW, SHGSI_ICONLOCATION, SHGetStockIconInfo, SHSTOCKICONID, SHSTOCKICONINFO, SIID_APPLICATION, SIID_AUDIOFILES, SIID_DOCASSOC,
	SIID_DOCNOASSOC, SIID_DRIVEFIXED, SIID_FOLDER, SIID_IMAGEFILES, SIID_PRINTER, SIID_SERVER, SIID_VIDEOFILES, SIID_WORLD, SIID_ZIPFILE,
};
use windows::Win32::UI::WindowsAndMessaging::{DestroyIcon, HICON};
use windows::core::{Interface, PCWSTR, Result, w};
use windows_numerics::{Matrix3x2, Vector2};

use crate::gpu::Gpu;
use crate::model::{Metrics, tile};

/// 图标大图每行放几个。
const ICON_COLUMNS: usize = 8;

/// 演示用的系统通用图标。
const STOCK: [SHSTOCKICONID; 12] = [
	SIID_DOCNOASSOC,
	SIID_FOLDER,
	SIID_IMAGEFILES,
	SIID_APPLICATION,
	SIID_ZIPFILE,
	SIID_AUDIOFILES,
	SIID_VIDEOFILES,
	SIID_DOCASSOC,
	SIID_WORLD,
	SIID_PRINTER,
	SIID_DRIVEFIXED,
	SIID_SERVER,
];

/// 一个分区要画的内容。
pub struct Content<'a> {
	pub title: &'a str,
	pub items: &'a [&'a str],
	pub first_icon: usize,
	/// 只影响标题栏右端箭头的方向。
	pub collapsed: bool,
}

pub struct Painter {
	context: ID2D1DeviceContext,
	write: IDWriteFactory,
	name_format: IDWriteTextFormat,
	title_format: IDWriteTextFormat,
	white: ID2D1SolidColorBrush,
	black: ID2D1SolidColorBrush,
	/// 全部图标合在一张大图里。
	icons: ID2D1Bitmap1,
	scale: f32,
}

impl Painter {
	pub fn new(gpu: &Gpu, wic: &IWICImagingFactory, scale: f32, icon_count: usize) -> Result<Self> {
		unsafe {
			let factory: ID2D1Factory1 = D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)?;
			let dxgi: IDXGIDevice = gpu.device.cast()?;
			let device: ID2D1Device = factory.CreateDevice(&dxgi)?;
			let context = device.CreateDeviceContext(D2D1_DEVICE_CONTEXT_OPTIONS_NONE)?;
			// 坐标一律用物理像素，透明底上只能用灰度抗锯齿。
			context.SetDpi(96.0, 96.0);
			context.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE);
			let write: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?;
			let format = |size: f32, weight| {
				write.CreateTextFormat(w!("Microsoft YaHei UI"), None, weight, DWRITE_FONT_STYLE_NORMAL, DWRITE_FONT_STRETCH_NORMAL, size * scale, w!("zh-CN"))
			};
			let name_format = format(12.0, DWRITE_FONT_WEIGHT_NORMAL)?;
			name_format.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_CENTER)?;
			let trimming = DWRITE_TRIMMING { granularity: DWRITE_TRIMMING_GRANULARITY_CHARACTER, ..Default::default() };
			let ellipsis = write.CreateEllipsisTrimmingSign(&name_format)?;
			name_format.SetTrimming(&trimming, &ellipsis)?;
			let title_format = format(13.0, DWRITE_FONT_WEIGHT_SEMI_BOLD)?;
			title_format.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)?;
			title_format.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER)?;
			let brush = |r, a| context.CreateSolidColorBrush(&D2D1_COLOR_F { r, g: r, b: r, a }, None);
			let icons = load_icons(&context, wic, icon_count, Metrics::new(scale).icon)?;
			Ok(Self { white: brush(1.0, 1.0)?, black: brush(0.0, 0.55)?, icons, context, write, name_format, title_format, scale })
		}
	}

	/// 把整个分区的内容画到 `surface` 上，左上角落在 `at`，超出 `size` 的部分裁掉。
	///
	/// `clear` 为真时先清空这一块，用于合成表面；为假时叠在已有的画面上，用于给上层玻璃合成下层。
	pub fn paint(&self, surface: &IDXGISurface, at: (i32, i32), size: (i32, i32), clear: bool, metrics: &Metrics, content: &Content) -> Result<()> {
		let &Content { title, items, first_icon, collapsed } = content;
		unsafe {
			let target = self.context.CreateBitmapFromDxgiSurface(surface, Some(&properties(D2D1_BITMAP_OPTIONS_TARGET | D2D1_BITMAP_OPTIONS_CANNOT_DRAW)))?;
			let c = &self.context;
			c.SetTarget(&target);
			c.BeginDraw();
			c.SetTransform(&Matrix3x2::translation(at.0 as f32, at.1 as f32));
			c.PushAxisAlignedClip(&D2D_RECT_F { left: 0.0, top: 0.0, right: size.0 as f32, bottom: size.1 as f32 }, D2D1_ANTIALIAS_MODE_ALIASED);
			if clear {
				c.Clear(None);
			}
			let title_width = (size.0 - metrics.title - 2 * metrics.padding) as f32;
			self.text(title, &self.title_format, ((metrics.padding + metrics.padding / 2) as f32, 0.0), (title_width, metrics.title as f32))?;
			self.chevron(metrics, size.0, collapsed);
			let name_top = metrics.icon as f32 + 6.0 * self.scale;
			for (i, name) in items.iter().enumerate() {
				let cell = metrics.cell(size.0, i);
				let left = (cell.left + (cell.width() - metrics.icon) / 2) as f32;
				let top = cell.top as f32 + 2.0 * self.scale;
				let size = metrics.icon as f32;
				let area = D2D_RECT_F { left, top, right: left + size, bottom: top + size };
				let from = tile(first_icon + i, ICON_COLUMNS, metrics.icon);
				let from = D2D_RECT_F { left: from.left as f32, top: from.top as f32, right: from.right as f32, bottom: from.bottom as f32 };
				c.DrawBitmap(&self.icons, Some(&area), 1.0, D2D1_INTERPOLATION_MODE_NEAREST_NEIGHBOR, Some(&from), None);
				let inset = 2.0 * self.scale;
				let room = (cell.width() as f32 - 2.0 * inset, cell.height() as f32 - name_top);
				self.text(name, &self.name_format, (cell.left as f32 + inset, cell.top as f32 + name_top), room)?;
			}
			c.PopAxisAlignedClip();
			let result = c.EndDraw(None, None);
			c.SetTarget(None);
			result
		}
	}

	/// 白字加一层向下偏一像素的黑影，浅色壁纸上也看得清。
	unsafe fn text(&self, text: &str, format: &IDWriteTextFormat, at: (f32, f32), room: (f32, f32)) -> Result<()> {
		let text: Vec<u16> = text.encode_utf16().collect();
		unsafe {
			let layout = self.write.CreateTextLayout(&text, format, room.0, room.1)?;
			let shadow = Vector2 { x: at.0 + 1.0, y: at.1 + 1.0 };
			self.context.DrawTextLayout(shadow, &layout, &self.black, D2D1_DRAW_TEXT_OPTIONS_NONE);
			self.context.DrawTextLayout(Vector2 { x: at.0, y: at.1 }, &layout, &self.white, D2D1_DRAW_TEXT_OPTIONS_NONE);
		}
		Ok(())
	}

	unsafe fn chevron(&self, metrics: &Metrics, width: i32, collapsed: bool) {
		let area = metrics.chevron(width);
		let (x, y) = ((area.left + area.width() / 2) as f32, (area.top + area.height() / 2) as f32);
		let (wing, rise) = (4.5 * self.scale, if collapsed { 2.0 } else { -2.0 } * self.scale);
		let tip = Vector2 { x, y: y + rise };
		unsafe {
			for side in [-wing, wing] {
				self.context.DrawLine(Vector2 { x: x + side, y: y - rise }, tip, &self.white, 1.4 * self.scale, None);
			}
		}
	}
}

/// 取一组系统图标拼成一张大图。每个图标各占一格，占用和真实桌面上互不相同的图标一致。
///
/// 不给每个图标单独建位图：显存纹理最小也要占 64 KB，72 像素的图标只有 20 KB。
fn load_icons(context: &ID2D1DeviceContext, wic: &IWICImagingFactory, count: usize, size: i32) -> Result<ID2D1Bitmap1> {
	let pitch = ICON_COLUMNS * size as usize * 4;
	let rows = count.div_ceil(ICON_COLUMNS);
	let mut pixels = vec![0u8; pitch * rows * size as usize];
	for i in 0..count {
		let at = tile(i, ICON_COLUMNS, size);
		load_icon(wic, STOCK[i % STOCK.len()], size, &mut pixels[at.top as usize * pitch + at.left as usize * 4..], pitch)?;
	}
	let whole = D2D_SIZE_U { width: pitch as u32 / 4, height: rows as u32 * size as u32 };
	unsafe { context.CreateBitmap(whole, Some(pixels.as_ptr().cast()), pitch as u32, &properties(D2D1_BITMAP_OPTIONS_NONE)) }
}

fn load_icon(wic: &IWICImagingFactory, id: SHSTOCKICONID, size: i32, pixels: &mut [u8], pitch: usize) -> Result<()> {
	unsafe {
		let mut info = SHSTOCKICONINFO { cbSize: size_of::<SHSTOCKICONINFO>() as u32, ..Default::default() };
		SHGetStockIconInfo(id, SHGSI_ICONLOCATION, &mut info)?;
		let path = info.szPath;
		let mut icon = HICON::default();
		SHDefExtractIconW(PCWSTR(path.as_ptr()), info.iIcon, 0, Some(&mut icon), None, size as u32).ok()?;
		let bitmap = wic.CreateBitmapFromHICON(icon);
		let _ = DestroyIcon(icon);
		let converter = wic.CreateFormatConverter()?;
		converter.Initialize(&bitmap?, &GUID_WICPixelFormat32bppPBGRA, WICBitmapDitherTypeNone, None, 0.0, WICBitmapPaletteTypeCustom)?;
		let (mut width, mut height) = (0, 0);
		converter.GetSize(&mut width, &mut height)?;
		let area = WICRect { X: 0, Y: 0, Width: (width as i32).min(size), Height: (height as i32).min(size) };
		converter.CopyPixels(&area, pitch as u32, pixels)
	}
}

fn properties(options: windows::Win32::Graphics::Direct2D::D2D1_BITMAP_OPTIONS) -> D2D1_BITMAP_PROPERTIES1 {
	D2D1_BITMAP_PROPERTIES1 {
		pixelFormat: D2D1_PIXEL_FORMAT { format: DXGI_FORMAT_B8G8R8A8_UNORM, alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED },
		dpiX: 96.0,
		dpiY: 96.0,
		bitmapOptions: options,
		colorContext: ManuallyDrop::new(None),
	}
}
