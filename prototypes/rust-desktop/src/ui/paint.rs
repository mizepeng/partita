//! 用 Direct2D 和 DirectWrite 画控件。坐标是 DIP，边缘对齐到整像素。

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::mem::ManuallyDrop;

use windows::Win32::Graphics::Direct2D::Common::{D2D_RECT_F, D2D_RECT_U, D2D_SIZE_U, D2D1_BORDER_MODE_HARD, D2D1_ALPHA_MODE_PREMULTIPLIED, D2D1_COLOR_F, D2D1_GRADIENT_STOP, D2D1_PIXEL_FORMAT};
use windows::Win32::Graphics::Direct2D::*;
use windows::Win32::Graphics::Direct3D11::{ID3D11Device, ID3D11Texture2D};
use windows::Win32::Graphics::DirectWrite::*;
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
use windows::Win32::Graphics::Dxgi::{IDXGIDevice, IDXGISurface};
use windows::core::{BOOL, HSTRING, Interface, PCWSTR, Result, w};
use windows_numerics::{Matrix3x2, Vector2};

use super::layout::{Measure, Placed, Shape, thumb};
use super::theme::{Color, Palette, Tone};
use super::{Align, Area, Back, Face, Field, Mark, Words};
use crate::clock::pretend_old;
use crate::metrics::now;
use crate::smear::{Line, Smears};

/// 一张图，像素是预乘过透明度的 BGRA，从上往下排。
pub struct Picture {
	pub width: u32,
	pub height: u32,
	pub pixels: Vec<u8>,
	/// 传到显卡上的，和它是哪个设备的。
	bitmap: RefCell<Option<(usize, ID2D1Bitmap1)>>,
}

impl Picture {
	pub fn new(width: u32, height: u32, pixels: Vec<u8>) -> Self {
		Self { width, height, pixels, bitmap: RefCell::default() }
	}
}

/// 鼠标和键盘现在在哪个控件上。
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Attention {
	pub hover: u64,
	pub pressed: u64,
	pub focus: u64,
}

pub struct Canvas {
	pub context: ID2D1DeviceContext,
	write: IDWriteFactory,
	pub palette: Palette,
	scale: Cell<f32>,
	brush: ID2D1SolidColorBrush,
	/// 图标字体，Windows 10 上没有新的。
	symbols: HSTRING,
	/// 等宽字体。
	mono: HSTRING,
	/// 排好的文字，重新搭界面时大多数没有变。
	laid: RefCell<HashMap<u64, IDWriteTextLayout>>,
	/// 现在画的东西整体有多不透明。
	opacity: Cell<f32>,
	/// 鼠标正指着现在画的这一个。
	hover: Cell<bool>,
	/// 隐私模式里的模糊文字和色团。
	smears: RefCell<Smears>,
}

/// 香槟金的文字渐变，从左上到右下。
const CHAMPAGNE: [(f32, Color); 3] = [(0.0, [1.0, 0.965, 0.886, 1.0]), (0.55, [0.925, 0.796, 0.565, 1.0]), (1.0, [1.0, 0.941, 0.816, 1.0])];

/// 排好的文字最多留多少段。
const KEPT: usize = 3000;

pub fn float(a: Area) -> D2D_RECT_F {
	D2D_RECT_F { left: a.x, top: a.y, right: a.right(), bottom: a.bottom() }
}

fn color([r, g, b, a]: Color, opacity: f32) -> D2D1_COLOR_F {
	D2D1_COLOR_F { r, g, b, a: a * opacity }
}

impl Canvas {
	pub fn new(device: &ID3D11Device, palette: Palette, scale: f32) -> Result<Self> {
		unsafe {
			let factory: ID2D1Factory1 = D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)?;
			Self::on(&factory.CreateDevice(&device.cast::<IDXGIDevice>()?)?, palette, scale)
		}
	}

	/// 和别的画面共用一个设备，可以直接用它的位图。
	pub fn on(device: &ID2D1Device, palette: Palette, scale: f32) -> Result<Self> {
		unsafe {
			let context = device.CreateDeviceContext(D2D1_DEVICE_CONTEXT_OPTIONS_NONE)?;
			// 底是透明的，只能用灰度抗锯齿。
			context.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE);
			let write: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?;
			let brush = context.CreateSolidColorBrush(&D2D1_COLOR_F::default(), None)?;
			let new = w!("Segoe Fluent Icons");
			let symbols = HSTRING::from(if !pretend_old() && has_family(&write, new) { "Segoe Fluent Icons" } else { "Segoe MDL2 Assets" });
			let mono = HSTRING::from(if has_family(&write, w!("Cascadia Mono")) { "Cascadia Mono" } else { "Consolas" });
			Ok(Self { context, write, palette, scale: Cell::new(scale), brush, symbols, mono, laid: RefCell::default(), opacity: Cell::new(1.0), hover: Cell::new(false), smears: RefCell::default() })
		}
	}

	pub fn scale(&self) -> f32 {
		self.scale.get()
	}

	/// 换了缩放比例或者主题，排好的文字不能再用。
	pub fn renew(&mut self, palette: Palette, scale: f32) {
		self.palette = palette;
		self.scale.set(scale);
		self.laid.borrow_mut().clear();
		self.smears.borrow_mut().clear();
	}

	/// 画满一张表面。
	pub fn frame(&self, surface: &IDXGISurface, content: impl FnOnce() -> Result<()>) -> Result<()> {
		unsafe {
			let dpi = 96.0 * self.scale();
			let properties = D2D1_BITMAP_PROPERTIES1 {
				pixelFormat: D2D1_PIXEL_FORMAT { format: DXGI_FORMAT_B8G8R8A8_UNORM, alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED },
				dpiX: dpi,
				dpiY: dpi,
				bitmapOptions: D2D1_BITMAP_OPTIONS_TARGET | D2D1_BITMAP_OPTIONS_CANNOT_DRAW,
				colorContext: ManuallyDrop::new(None),
			};
			let c = &self.context;
			let target = c.CreateBitmapFromDxgiSurface(surface, Some(&properties))?;
			c.SetTarget(&target);
			c.SetDpi(dpi, dpi);
			c.BeginDraw();
			c.SetTransform(&Matrix3x2::identity());
			let painted = content();
			let result = c.EndDraw(None, None);
			c.SetTarget(None);
			painted.and(result)
		}
	}

	pub fn clear(&self, to: Option<Color>) {
		let to = to.map(|[r, g, b, a]| D2D1_COLOR_F { r: r * a, g: g * a, b: b * a, a });
		unsafe { self.context.Clear(to.as_ref().map(|c| c as *const _)) };
	}

	/// 对齐到整像素。
	pub fn snap(&self, value: f32) -> f32 {
		(value * self.scale()).round() / self.scale()
	}

	pub fn snapped(&self, a: Area) -> Area {
		let (x, y) = (self.snap(a.x), self.snap(a.y));
		Area { x, y, width: self.snap(a.right()) - x, height: self.snap(a.bottom()) - y }
	}

	/// 一条细线有多宽，至少一个像素。
	pub fn hair(&self) -> f32 {
		self.scale().floor().max(1.0) / self.scale()
	}

	pub fn ink(&self, tone: Color) -> &ID2D1SolidColorBrush {
		unsafe { self.brush.SetColor(&color(tone, self.opacity.get())) };
		&self.brush
	}

	pub fn clipped(&self, clip: Area, draw: impl FnOnce() -> Result<()>) -> Result<()> {
		unsafe { self.context.PushAxisAlignedClip(&float(self.snapped(clip)), D2D1_ANTIALIAS_MODE_ALIASED) };
		let result = draw();
		unsafe { self.context.PopAxisAlignedClip() };
		result
	}

	/// 只画在圆角的一块里。
	pub fn rounded(&self, clip: Area, corner: f32, draw: impl FnOnce() -> Result<()>) -> Result<()> {
		let clip = self.snapped(clip);
		if corner <= 0.0 {
			return self.clipped(clip, draw);
		}
		unsafe {
			let shape = self.context.GetFactory()?.CreateRoundedRectangleGeometry(&D2D1_ROUNDED_RECT { rect: float(clip), radiusX: corner, radiusY: corner })?;
			let parameters = D2D1_LAYER_PARAMETERS1 {
				contentBounds: float(clip),
				geometricMask: ManuallyDrop::new(Some(shape.cast()?)),
				maskAntialiasMode: D2D1_ANTIALIAS_MODE_PER_PRIMITIVE,
				maskTransform: Matrix3x2::identity(),
				opacity: 1.0,
				opacityBrush: ManuallyDrop::new(None),
				layerOptions: D2D1_LAYER_OPTIONS1_NONE,
			};
			self.context.PushLayer(&parameters, None);
			let result = draw();
			self.context.PopLayer();
			drop(ManuallyDrop::into_inner(parameters.geometricMask));
			result
		}
	}

	/// 整体变淡以后画。
	pub fn faded(&self, opacity: f32, draw: impl FnOnce() -> Result<()>) -> Result<()> {
		let before = self.opacity.replace(self.opacity.get() * opacity);
		let result = draw();
		self.opacity.set(before);
		result
	}

	/// 实心的圆角块。
	pub fn fill(&self, area: Area, corner: f32, tone: Color) {
		let rect = float(self.snapped(area));
		unsafe {
			if corner == 0.0 {
				self.context.FillRectangle(&rect, self.ink(tone));
			} else {
				self.context.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect, radiusX: corner, radiusY: corner }, self.ink(tone));
			}
		}
	}

	/// 贴着里面画一圈线。
	pub fn outline(&self, area: Area, corner: f32, tone: Color, width: f32) {
		let area = self.snapped(area).shrink([width / 2.0; 4]);
		let corner = (corner - width / 2.0).max(0.0);
		unsafe { self.context.DrawRoundedRectangle(&D2D1_ROUNDED_RECT { rect: float(area), radiusX: corner, radiusY: corner }, self.ink(tone), width, None) };
	}

	pub fn circle(&self, (x, y): (f32, f32), radius: f32, tone: Color) {
		unsafe { self.context.FillEllipse(&D2D1_ELLIPSE { point: Vector2 { x, y }, radiusX: radius, radiusY: radius }, self.ink(tone)) };
	}

	pub fn ring(&self, (x, y): (f32, f32), radius: f32, tone: Color, width: f32) {
		let radius = radius - width / 2.0;
		unsafe { self.context.DrawEllipse(&D2D1_ELLIPSE { point: Vector2 { x, y }, radiusX: radius, radiusY: radius }, self.ink(tone), width, None) };
	}

	pub fn stroke(&self, from: (f32, f32), to: (f32, f32), tone: Color, width: f32) {
		unsafe { self.context.DrawLine(Vector2 { x: from.0, y: from.1 }, Vector2 { x: to.0, y: to.1 }, self.ink(tone), width, None) };
	}

	/// 从左到右变色的圆角块，各项是位置和颜色。
	pub fn blend(&self, area: Area, corner: f32, stops: &[(f32, Color)]) -> Result<()> {
		self.float(self.snapped(area), corner, stops)
	}

	/// 同上，不对齐像素，慢慢移动的东西才不会一格一格地跳。
	pub fn float(&self, area: Area, corner: f32, stops: &[(f32, Color)]) -> Result<()> {
		let stops: Vec<D2D1_GRADIENT_STOP> = stops.iter().map(|&(position, tone)| D2D1_GRADIENT_STOP { position, color: color(tone, self.opacity.get()) }).collect();
		unsafe {
			let stops = self.context.CreateGradientStopCollection(&stops, D2D1_COLOR_SPACE_SRGB, D2D1_COLOR_SPACE_SRGB, D2D1_BUFFER_PRECISION_8BPC_UNORM, D2D1_EXTEND_MODE_CLAMP, D2D1_COLOR_INTERPOLATION_MODE_PREMULTIPLIED)?;
			let line = D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES { startPoint: Vector2 { x: area.x, y: 0.0 }, endPoint: Vector2 { x: area.right(), y: 0.0 } };
			let brush = self.context.CreateLinearGradientBrush(&line, None, &stops)?;
			self.context.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: float(area), radiusX: corner, radiusY: corner }, &brush);
		}
		Ok(())
	}

	/// 从一点到另一点变色，两头以外还是两头的颜色。
	pub fn linear(&self, from: (f32, f32), to: (f32, f32), stops: &[(f32, Color)]) -> Result<ID2D1LinearGradientBrush> {
		let line = D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES { startPoint: Vector2 { x: from.0, y: from.1 }, endPoint: Vector2 { x: to.0, y: to.1 } };
		unsafe { self.context.CreateLinearGradientBrush(&line, None, &self.stops(stops)?) }
	}

	/// 从中间往外变色的椭圆。
	pub fn radial(&self, (x, y): (f32, f32), (across, down): (f32, f32), stops: &[(f32, Color)]) -> Result<ID2D1RadialGradientBrush> {
		let shape = D2D1_RADIAL_GRADIENT_BRUSH_PROPERTIES { center: Vector2 { x, y }, radiusX: across, radiusY: down, ..Default::default() };
		unsafe { self.context.CreateRadialGradientBrush(&shape, None, &self.stops(stops)?) }
	}

	fn stops(&self, stops: &[(f32, Color)]) -> Result<ID2D1GradientStopCollection1> {
		let stops: Vec<D2D1_GRADIENT_STOP> = stops.iter().map(|&(position, tone)| D2D1_GRADIENT_STOP { position, color: color(tone, self.opacity.get()) }).collect();
		unsafe { self.context.CreateGradientStopCollection(&stops, D2D1_COLOR_SPACE_SRGB, D2D1_COLOR_SPACE_SRGB, D2D1_BUFFER_PRECISION_8BPC_UNORM, D2D1_EXTEND_MODE_CLAMP, D2D1_COLOR_INTERPOLATION_MODE_STRAIGHT) }
	}

	/// 图片传到显卡上，传过的直接用。
	fn upload(&self, picture: &Picture) -> Result<ID2D1Bitmap1> {
		let device = self.context.as_raw() as usize;
		let kept = picture.bitmap.borrow().as_ref().filter(|b| b.0 == device).map(|b| b.1.clone());
		if let Some(bitmap) = kept {
			return Ok(bitmap);
		}
		let properties = D2D1_BITMAP_PROPERTIES1 {
			pixelFormat: D2D1_PIXEL_FORMAT { format: DXGI_FORMAT_B8G8R8A8_UNORM, alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED },
			dpiX: 96.0,
			dpiY: 96.0,
			bitmapOptions: D2D1_BITMAP_OPTIONS_NONE,
			colorContext: ManuallyDrop::new(None),
		};
		let size = D2D_SIZE_U { width: picture.width, height: picture.height };
		let bitmap = unsafe { self.context.CreateBitmap(size, Some(picture.pixels.as_ptr().cast()), picture.width * 4, &properties)? };
		*picture.bitmap.borrow_mut() = Some((device, bitmap.clone()));
		Ok(bitmap)
	}

	/// 把图片里的一块拉到正好占满 `area`，空的是整张。
	pub fn stretch(&self, picture: &Picture, from: Option<Area>, area: Area) -> Result<()> {
		let bitmap = self.upload(picture)?;
		let from = from.map(float);
		unsafe { self.context.DrawBitmap(&bitmap, Some(&float(self.snapped(area))), self.opacity.get(), D2D1_INTERPOLATION_MODE_HIGH_QUALITY_CUBIC, from.as_ref().map(|f| f as *const _), None) };
		Ok(())
	}

	/// 把显卡上的一张画面拉到占满 `area`。
	pub fn bitmap(&self, bitmap: &ID2D1Bitmap1, area: Area) {
		unsafe { self.context.DrawBitmap(bitmap, Some(&float(self.snapped(area))), self.opacity.get(), D2D1_INTERPOLATION_MODE_LINEAR, None, None) };
	}

	/// 按比例缩放到正好放得下，居中。
	pub fn picture(&self, picture: &Picture, area: Area) -> Result<()> {
		let bitmap = self.upload(picture)?;
		let (width, height) = (picture.width as f32, picture.height as f32);
		let ratio = (area.width / width).min(area.height / height);
		let (x, y) = area.middle();
		let to = self.snapped(Area::new(x - width * ratio / 2.0, y - height * ratio / 2.0, width * ratio, height * ratio));
		unsafe { self.context.DrawBitmap(&bitmap, Some(&float(to)), self.opacity.get(), D2D1_INTERPOLATION_MODE_HIGH_QUALITY_CUBIC, None, None) };
		Ok(())
	}

	/// 排一段文字，排过的直接用。
	pub fn layout(&self, words: &Words, width: f32) -> Result<IDWriteTextLayout> {
		let width = if width.is_finite() { width.max(0.0) } else { 1e6 };
		let mut hash = DefaultHasher::new();
		(&words.text, words.size.to_bits(), words.weight, words.face, &words.family, words.align as u8, words.wrap, words.trim, words.line.map(f32::to_bits), words.crossed, words.spacing.to_bits(), width.to_bits()).hash(&mut hash);
		for span in &words.spans {
			(span.start, span.end, span.bold, span.italic, span.underline, span.mono).hash(&mut hash);
		}
		let key = hash.finish();
		if let Some(layout) = self.laid.borrow().get(&key) {
			return Ok(layout.clone());
		}
		let layout = self.arrange(words, width)?;
		let mut laid = self.laid.borrow_mut();
		if laid.len() >= KEPT {
			laid.clear();
		}
		laid.insert(key, layout.clone());
		Ok(layout)
	}

	fn arrange(&self, words: &Words, width: f32) -> Result<IDWriteTextLayout> {
		let family = match (&words.family, words.face) {
			(Some(family), _) => HSTRING::from(family.as_str()),
			(None, Face::Interface) => HSTRING::from(self.palette.font.as_str()),
			(None, Face::Symbol) => self.symbols.clone(),
			(None, Face::Mono) => self.mono.clone(),
		};
		let units: Vec<u16> = words.text.encode_utf16().collect();
		unsafe {
			let format = self.write.CreateTextFormat(&family, None, DWRITE_FONT_WEIGHT(words.weight), DWRITE_FONT_STYLE_NORMAL, DWRITE_FONT_STRETCH_NORMAL, words.size, w!("zh-CN"))?;
			format.SetTextAlignment(match words.align {
				Align::Start | Align::Stretch => DWRITE_TEXT_ALIGNMENT_LEADING,
				Align::Center => DWRITE_TEXT_ALIGNMENT_CENTER,
				Align::End => DWRITE_TEXT_ALIGNMENT_TRAILING,
			})?;
			format.SetWordWrapping(if words.wrap { DWRITE_WORD_WRAPPING_WRAP } else { DWRITE_WORD_WRAPPING_NO_WRAP })?;
			if let Some(line) = words.line {
				format.SetLineSpacing(DWRITE_LINE_SPACING_METHOD_UNIFORM, line, line * 0.8)?;
			}
			let layout = self.write.CreateTextLayout(&units, &format, width, 1e5)?;
			if words.trim {
				let sign = self.write.CreateEllipsisTrimmingSign(&format)?;
				layout.SetTrimming(&DWRITE_TRIMMING { granularity: DWRITE_TRIMMING_GRANULARITY_CHARACTER, ..Default::default() }, &sign)?;
			}
			if words.face == Face::Mono && words.text.contains('\t') {
				// 代码里的制表符按四个字宽，系统默认的太宽。
				let mut metrics = DWRITE_TEXT_METRICS::default();
				self.write.CreateTextLayout(&[u16::from(b'0'); 4], &format, 1e5, 1e5)?.GetMetrics(&mut metrics)?;
				layout.SetIncrementalTabStop(metrics.width)?;
			}
			let all = DWRITE_TEXT_RANGE { startPosition: 0, length: units.len() as u32 };
			if words.crossed {
				layout.SetStrikethrough(true, all)?;
			}
			if words.spacing != 0.0 && units.len() > 1 {
				// 最后一个字后面不空，右边才对得齐。
				let range = DWRITE_TEXT_RANGE { startPosition: 0, length: units.len() as u32 - 1 };
				layout.cast::<IDWriteTextLayout1>()?.SetCharacterSpacing(0.0, words.spacing, 0.0, range)?;
			}
			for span in &words.spans {
				let range = DWRITE_TEXT_RANGE { startPosition: span.start, length: span.end - span.start };
				if span.bold {
					layout.SetFontWeight(DWRITE_FONT_WEIGHT_SEMI_BOLD, range)?;
				}
				if span.italic {
					layout.SetFontStyle(DWRITE_FONT_STYLE_ITALIC, range)?;
				}
				if span.underline {
					layout.SetUnderline(true, range)?;
				}
				if span.mono {
					layout.SetFontFamilyName(&self.mono, range)?;
				}
			}
			Ok(layout)
		}
	}

	/// 在 `area` 里画一段文字，从上面排起。
	pub fn words(&self, words: &Words, area: Area, tone: Color) -> Result<()> {
		let layout = self.layout(words, area.width)?;
		unsafe {
			let all = DWRITE_TEXT_RANGE { startPosition: 0, length: u32::MAX };
			layout.SetDrawingEffect(None, all)?;
			for span in &words.spans {
				if let Some(shade) = span.shade {
					for part in boxes(&layout, span.start, span.end) {
						self.fill(Area { x: area.x + part.x, y: area.y + part.y, ..part }, 0.0, self.palette.tone(shade));
					}
				}
				if let Some(tone) = span.tone {
					let brush = self.context.CreateSolidColorBrush(&color(self.palette.tone(tone), self.opacity.get()), None)?;
					layout.SetDrawingEffect(&brush, DWRITE_TEXT_RANGE { startPosition: span.start, length: span.end - span.start })?;
				}
			}
			let from = Vector2 { x: self.snap(area.x), y: self.snap(area.y) };
			match words.gilded.filter(|_| !self.palette.contrast) {
				Some((width, height)) => {
					let brush = self.linear((from.x, from.y), (from.x + width, from.y + height), &CHAMPAGNE)?;
					self.context.DrawTextLayout(from, &layout, &brush, D2D1_DRAW_TEXT_OPTIONS_NONE);
				}
				None => self.context.DrawTextLayout(from, &layout, self.ink(tone), D2D1_DRAW_TEXT_OPTIONS_ENABLE_COLOR_FONT),
			}
		}
		Ok(())
	}

	/// 同上，按隐私模式模糊到 `level`。
	fn blur(&self, words: &Words, area: Area, tone: Color, level: u8) -> Result<()> {
		let layout = self.layout(words, area.width)?;
		let mut m = DWRITE_TEXT_METRICS::default();
		unsafe {
			layout.SetDrawingEffect(None, DWRITE_TEXT_RANGE { startPosition: 0, length: u32::MAX })?;
			layout.GetMetrics(&mut m)?;
		}
		let place = D2D_RECT_F { left: m.left, top: m.top, right: m.left + m.width.min(area.width), bottom: m.top + m.height.min(area.height) };
		// 字号就能认出是哪一种字体，界面里只有一种。
		let line = Line { text: &words.text, layout: &layout, format: words.size.to_bits() as usize, room: (area.width.round() as i32, area.height.round() as i32), area: place, ink: [tone[0], tone[1], tone[2]], level, scale: 1.0 };
		self.smears.borrow_mut().words(&self.context, &line, Vector2 { x: self.snap(area.x), y: self.snap(area.y) }, tone[3] * self.opacity.get())
	}

	/// 隐私模式里代替图标的色团，`tint` 是图标的主色。
	pub fn blob(&self, tint: [f32; 3], area: Area) -> Result<()> {
		let (sheet, from) = self.smears.borrow_mut().blob(&self.context, tint)?;
		unsafe { self.context.DrawBitmap(&sheet, Some(&float(area)), self.opacity.get(), D2D1_INTERPOLATION_MODE_LINEAR, Some(&from), None) };
		Ok(())
	}

	/// 鼠标正指着现在画的这一个。
	pub fn hovered(&self) -> bool {
		self.hover.get()
	}

	/// 不打码了，模糊图还回去。
	pub fn forget_smears(&self) {
		self.smears.borrow_mut().clear();
	}

	/// 一行文字，上下居中。
	pub fn line(&self, words: &Words, area: Area, tone: Color) -> Result<()> {
		let (_, height) = self.text(words, area.width);
		self.words(words, Area { y: area.y + (area.height - height) / 2.0, height, ..area }, tone)
	}

	fn symbol(&self, symbol: char, size: f32, area: Area, tone: Color) -> Result<()> {
		self.line(&Words { face: Face::Symbol, align: Align::Center, wrap: false, ..Words::new(symbol, size) }, area, tone)
	}

	/// 画一个控件。文本框里正在编辑的内容由窗口自己画。
	pub fn item<T>(&self, item: &Placed<T>, at: &Attention) -> Result<()> {
		let shown = item.visible();
		if shown.is_empty() {
			return Ok(());
		}
		// 底的边和阴影会贴着边缘，多留一点。
		self.clipped(item.clip, || self.faded(item.opacity, || self.shape(item, at)))
	}

	fn shape<T>(&self, item: &Placed<T>, at: &Attention) -> Result<()> {
		let p = &self.palette;
		let mine = item.owner != 0 && item.enabled;
		let (hover, pressed) = (mine && at.hover == item.owner, mine && at.pressed == item.owner);
		self.hover.set(hover);
		match &item.shape {
			Shape::None => {}
			Shape::Back(back) => self.back(*back, item.area, item.corner, item.enabled, (hover, pressed)),
			Shape::Text(words) => {
				let tone = match (item.owner != 0 && !item.enabled, words.tone) {
					(false, Tone::Flip(_, over)) if hover => over,
					(true, Tone::Flip(..)) => p.tone(words.tone),
					(true, Tone::OnAccent) => p.on_accent_disabled,
					(true, _) => p.disabled,
					(false, tone) => p.tone(tone),
				};
				match words.blurred.filter(|&(_, reveal)| !(reveal && hover)) {
					Some((level, _)) => self.blur(words, item.area, tone, level)?,
					None => self.words(words, item.area, tone)?,
				}
			}
			Shape::Mark(Mark::Check(on)) => {
				let area = item.area;
				if *on == Some(false) {
					let well = p.well[if pressed { 2 } else { usize::from(hover) }];
					self.fill(area, 4.0, if item.enabled { well } else { [0.0; 4] });
					self.outline(area, 4.0, if item.enabled { p.strong } else { p.strong_disabled }, self.hair());
				} else {
					let ([r, g, b, a], ink) = if item.enabled { (p.accent, p.on_accent) } else { (p.accent_disabled, p.on_accent_disabled) };
					self.fill(area, 4.0, [r, g, b, a * if pressed { 0.8 } else if hover { 0.9 } else { 1.0 }]);
					self.symbol(if on.is_some() { '\u{E73E}' } else { '\u{E738}' }, 14.0, area, ink)?;
				}
			}
			Shape::Mark(Mark::Radio(on)) => {
				let middle = self.snapped(item.area).middle();
				if *on {
					let (fill, ink) = if item.enabled { (p.accent, p.on_accent) } else { (p.accent_disabled, p.on_accent_disabled) };
					self.circle(middle, 10.0, fill);
					self.circle(middle, if pressed { 5.0 } else if hover { 7.0 } else { 6.0 }, ink);
				} else {
					let well = p.well[if pressed { 2 } else { usize::from(hover) }];
					self.circle(middle, 10.0, if item.enabled { well } else { [0.0; 4] });
					self.ring(middle, 10.0, if item.enabled { p.strong } else { p.strong_disabled }, self.hair());
				}
			}
			Shape::Combo(chosen) => {
				self.back(Back::Button, item.area, 4.0, item.enabled, (hover, pressed));
				let ink = if item.enabled { p.text } else { p.disabled };
				if let Some(chosen) = chosen {
					let words = Words { family: chosen.family.clone(), wrap: false, trim: true, ..Words::new(&*chosen.text, 12.0) };
					self.line(&words, item.area.shrink([12.0, 0.0, 34.0, 1.0]), ink)?;
				}
				self.symbol('\u{E70D}', 10.0, Area { x: item.area.right() - 30.0, width: 20.0, ..item.area }, if item.enabled { p.faint } else { p.disabled })?;
			}
			Shape::Slider(range, value) => {
				let (middle, y) = (thumb(range, item.area, *value), item.area.middle().1);
				let track = Area::new(item.area.x, y - 2.0, item.area.width, 4.0);
				let (strong, fill) = if item.enabled { (p.strong, p.accent) } else { (p.strong_disabled, p.accent_disabled) };
				self.fill(track, 2.0, strong);
				self.fill(Area { width: middle - track.x, ..track }, 2.0, fill);
				self.circle((middle, y), 11.0, p.solid);
				self.ring((middle, y), 11.0, p.edge[1], self.hair());
				self.circle((middle, y), if pressed { 5.0 } else if hover { 7.0 } else { 6.0 }, fill);
			}
			Shape::Edit(field) => {
				if !field.bare {
					self.frame_field(item.area, item.enabled, hover, at.focus == item.id, field.secret);
				}
				self.idle_field(field, item.area, item.enabled)?;
			}
			Shape::Progress(done) => {
				let track = Area { y: item.area.y + 1.0, height: 2.0, ..item.area };
				let Some(done) = *done else {
					for (from, to) in running(now()) {
						let (left, right) = (from.clamp(0.0, 1.0), to.clamp(0.0, 1.0));
						if right > left {
							self.fill(Area { x: item.area.x + item.area.width * left, width: item.area.width * (right - left), ..item.area }, 2.0, p.accent);
						}
					}
					return Ok(());
				};
				self.fill(track, 1.0, p.strong_disabled);
				let done = done.clamp(0.0, 1.0);
				if done > 0.0 {
					self.fill(Area { width: track.width * done, ..item.area }, 2.0, p.accent);
				}
			}
			Shape::Picture(picture) => self.picture(picture, item.area)?,
			Shape::Sketch(sketch) => sketch(self, item.area)?,
			Shape::Underline(tone) => {
				if hover {
					let y = item.area.bottom() - 2.0;
					self.fill(Area { y, height: self.hair(), ..item.area }, 0.0, p.tone(*tone));
				}
			}
		}
		Ok(())
	}

	/// 文本框的底和边。正在输入时下缘换成强调色。密码框的底一直不透明，后面的画面不会混进圆点里。
	fn frame_field(&self, area: Area, enabled: bool, hover: bool, focused: bool, secret: bool) {
		let p = &self.palette;
		if secret && !p.contrast {
			let shade = |v: u8| f32::from(v) / 255.0;
			self.fill(area, 4.0, if p.dark { [shade(45), shade(47), shade(53), 1.0] } else { [1.0; 4] });
		}
		let fill = match (enabled, focused, hover) {
			(false, ..) => p.control[3],
			_ if secret && !p.contrast => [0.0; 4],
			(_, true, _) => p.writing,
			(_, _, true) => p.control[1],
			_ => p.control[0],
		};
		self.fill(area, 4.0, fill);
		self.outline(area, 4.0, p.edge[0], self.hair());
		if enabled {
			let (tone, tall) = if focused { (p.accent, 2.0) } else { (p.strong, self.hair()) };
			let line = self.snapped(area);
			let _ = self.clipped(Area { y: line.bottom() - tall, height: tall, ..line }, || {
				self.fill(area, 4.0, tone);
				Ok(())
			});
		}
	}

	/// 没有在编辑的文本框里的文字。
	fn idle_field(&self, field: &Field, area: Area, enabled: bool) -> Result<()> {
		let empty = field.text.is_empty();
		let inside = field_room(field, area);
		let tone = match (enabled, empty) {
			(false, _) => self.palette.disabled,
			(_, true) => self.palette.faint,
			_ => self.palette.text,
		};
		let shown = if empty { field.hint.clone() } else if field.secret { secret(field.text.encode_utf16().count()) } else { field.text.clone() };
		let words = field_words(field, shown);
		self.clipped(inside, || if field.lines > 1 { self.words(&words, inside, tone) } else { self.line(&words, inside, tone) })
	}

	/// 垫在下面的底。
	pub fn back(&self, back: Back, area: Area, corner: f32, enabled: bool, (hover, pressed): (bool, bool)) {
		let p = &self.palette;
		match back {
			Back::None => {}
			Back::Card => {
				self.fill(area, corner, p.card);
				self.outline(area, corner, p.card_edge, self.hair());
			}
			Back::Button => {
				let state = if !enabled { 3 } else if pressed { 2 } else { usize::from(hover) };
				self.fill(area, corner, p.control[state]);
				self.edge(area, corner);
			}
			Back::Accent => {
				let [r, g, b, a] = if enabled { p.accent } else { p.accent_disabled };
				self.fill(area, corner, [r, g, b, a * if pressed { 0.8 } else if hover { 0.9 } else { 1.0 }]);
			}
			Back::Subtle if hover || pressed => self.fill(area, corner, p.subtle[usize::from(pressed)]),
			Back::Item(true) => self.fill(area, corner, p.selected),
			Back::Item(false) if hover || pressed => self.fill(area, corner, p.subtle[usize::from(pressed)]),
			Back::Row(false) if hover || pressed => self.fill(area, corner, p.row[0]),
			Back::Subtle | Back::Item(false) | Back::Row(false) => {}
			Back::Tab(on) => {
				if on {
					self.fill(area, corner, p.card);
					self.outline(area, corner, p.card_edge, self.hair());
				} else if hover || pressed {
					self.fill(area, corner, p.subtle[usize::from(pressed)]);
				}
			}
			Back::Row(true) => self.fill(area, corner, p.row[1]),
			Back::Popup => self.popup(area, corner),
			Back::Floating => self.floating(area, corner),
			Back::Smoke => self.fill(area, 0.0, p.smoke),
			Back::Fill(tone, edged) => {
				self.fill(area, corner, p.tone(tone));
				if edged {
					self.outline(area, corner, p.divider, self.hair());
				}
			}
			Back::Shade(tones) => self.fill(area, corner, tones[if !enabled { 0 } else if pressed { 2 } else { usize::from(hover) }]),
			Back::Frame(tone) => self.outline(area, corner, p.tone(tone), self.hair()),
			Back::Line => self.fill(Area { height: self.hair(), ..self.snapped(area) }, 0.0, p.divider),
		}
	}

	/// 按钮的边，靠光的一侧和另一侧颜色不同。
	fn edge(&self, area: Area, corner: f32) {
		let p = &self.palette;
		let whole = self.snapped(area);
		let strip = 1.5;
		let (top, bottom) = if p.dark { (strip, whole.height - strip) } else { (whole.height - strip, strip) };
		for (part, tone) in [(Area { height: top, ..whole }, p.edge[0]), (Area { y: whole.y + top, height: bottom, ..whole }, p.edge[1])] {
			let _ = self.clipped(part, || {
				self.outline(area, corner, tone, self.hair());
				Ok(())
			});
		}
	}

	/// 浮在上面的一块四周淡淡的影子。
	pub fn shadow(&self, area: Area, corner: f32) {
		for (grow, dark) in [(8.0, 0.02), (5.0, 0.03), (3.0, 0.04), (1.0, 0.06)] {
			let shade = area.inflate(grow);
			self.fill(Area { y: shade.y + 3.0, ..shade }, corner + grow, [0.0, 0.0, 0.0, dark]);
		}
	}

	/// 从上到下变色的圆角块。
	pub fn falling(&self, area: Area, corner: f32, stops: &[(f32, Color)]) -> Result<()> {
		let area = self.snapped(area);
		let brush = self.linear((0.0, area.y), (0.0, area.bottom()), stops)?;
		unsafe { self.context.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: float(area), radiusX: corner, radiusY: corner }, &brush) };
		Ok(())
	}

	/// 同上，左右再按 `across` 变淡，各项是位置和留几成。
	pub fn vignette(&self, area: Area, down: &[(f32, Color)], across: &[(f32, f32)]) -> Result<()> {
		let area = self.snapped(area);
		let across: Vec<(f32, Color)> = across.iter().map(|&(at, part)| (at, [1.0, 1.0, 1.0, part])).collect();
		unsafe {
			let mask = self.linear((area.x, 0.0), (area.right(), 0.0), &across)?;
			let parameters = D2D1_LAYER_PARAMETERS1 {
				contentBounds: float(area),
				geometricMask: ManuallyDrop::new(None),
				maskAntialiasMode: D2D1_ANTIALIAS_MODE_ALIASED,
				maskTransform: Matrix3x2::identity(),
				opacity: 1.0,
				opacityBrush: ManuallyDrop::new(Some(mask.cast()?)),
				layerOptions: D2D1_LAYER_OPTIONS1_NONE,
			};
			self.context.PushLayer(&parameters, None);
			let result = self.falling(area, 0.0, down);
			self.context.PopLayer();
			drop(ManuallyDrop::into_inner(parameters.opacityBrush));
			result
		}
	}

	/// 直接换掉圆角的一块，不和原来的混在一起。
	fn replace(&self, area: Area, corner: f32, brush: &ID2D1Brush) {
		let shape = D2D1_ROUNDED_RECT { rect: float(self.snapped(area)), radiusX: corner, radiusY: corner };
		unsafe {
			self.context.SetPrimitiveBlend(D2D1_PRIMITIVE_BLEND_COPY);
			self.context.FillRoundedRectangle(&shape, brush);
			self.context.SetPrimitiveBlend(D2D1_PRIMITIVE_BLEND_SOURCE_OVER);
		}
	}

	/// 挖开圆角的一块，露出窗口底下。
	pub fn punch(&self, area: Area, corner: f32) {
		self.replace(area, corner, self.ink([0.0; 4]));
	}

	/// 把已经画好的一块取下来，四周多取一些，模糊的时候要用。
	pub fn behind(&self, area: Area) -> Result<(ID2D1Bitmap1, Area)> {
		let (scale, c) = (self.scale(), &self.context);
		unsafe {
			let whole = c.GetSize();
			let taken = self.snapped(area.inflate(48.0).intersect(Area::new(0.0, 0.0, whole.width, whole.height)));
			let px = |v: f32| (v * scale).round() as u32;
			let properties = D2D1_BITMAP_PROPERTIES1 {
				pixelFormat: D2D1_PIXEL_FORMAT { format: DXGI_FORMAT_B8G8R8A8_UNORM, alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED },
				dpiX: 96.0 * scale,
				dpiY: 96.0 * scale,
				bitmapOptions: D2D1_BITMAP_OPTIONS_NONE,
				colorContext: ManuallyDrop::new(None),
			};
			let bitmap = c.CreateBitmap(D2D_SIZE_U { width: px(taken.width), height: px(taken.height) }, None, 0, &properties)?;
			let from = D2D_RECT_U { left: px(taken.x), top: px(taken.y), right: px(taken.right()), bottom: px(taken.bottom()) };
			bitmap.CopyFromRenderTarget(None, c, Some(&from))?;
			Ok((bitmap, taken))
		}
	}

	/// 把取下来的画回圆角的一块里，`blur` 是模糊多少。
	pub fn restore(&self, (bitmap, taken): &(ID2D1Bitmap1, Area), area: Area, corner: f32, blur: f32) -> Result<()> {
		unsafe {
			let image: ID2D1Image = if blur > 0.0 {
				let effect = self.context.CreateEffect(&CLSID_D2D1GaussianBlur)?;
				effect.SetInput(0, bitmap, true);
				effect.SetValue(D2D1_GAUSSIANBLUR_PROP_STANDARD_DEVIATION.0 as u32, D2D1_PROPERTY_TYPE_FLOAT, &blur.to_ne_bytes())?;
				effect.SetValue(D2D1_GAUSSIANBLUR_PROP_BORDER_MODE.0 as u32, D2D1_PROPERTY_TYPE_ENUM, &D2D1_BORDER_MODE_HARD.0.to_ne_bytes())?;
				effect.GetOutput()?
			} else {
				bitmap.cast()?
			};
			let picture = D2D1_IMAGE_BRUSH_PROPERTIES {
				sourceRectangle: D2D_RECT_F { left: 0.0, top: 0.0, right: taken.width, bottom: taken.height },
				extendModeX: D2D1_EXTEND_MODE_CLAMP,
				extendModeY: D2D1_EXTEND_MODE_CLAMP,
				interpolationMode: D2D1_INTERPOLATION_MODE_NEAREST_NEIGHBOR,
			};
			let place = D2D1_BRUSH_PROPERTIES { opacity: 1.0, transform: Matrix3x2::translation(taken.x, taken.y) };
			let brush = self.context.CreateImageBrush(&image, &picture, Some(&place))?;
			self.replace(area, corner, &brush.cast()?);
		}
		Ok(())
	}

	/// 显卡上的一张纹理，能直接拿来画。
	pub fn wrap(&self, texture: &ID3D11Texture2D) -> Result<ID2D1Bitmap1> {
		let dpi = 96.0 * self.scale();
		let properties = D2D1_BITMAP_PROPERTIES1 {
			pixelFormat: D2D1_PIXEL_FORMAT { format: DXGI_FORMAT_B8G8R8A8_UNORM, alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED },
			dpiX: dpi,
			dpiY: dpi,
			bitmapOptions: D2D1_BITMAP_OPTIONS_NONE,
			colorContext: ManuallyDrop::new(None),
		};
		unsafe { self.context.CreateBitmapFromDxgiSurface(&texture.cast::<IDXGISurface>()?, Some(&properties)) }
	}

	/// 浮在上面的一块，四周有淡淡的影子。
	pub fn popup(&self, area: Area, corner: f32) {
		self.shadow(area, corner);
		self.fill(area, corner, self.palette.popup);
		self.outline(area, corner, self.palette.popup_edge, self.hair());
	}

	/// 画图标大图里的一块。
	pub fn tile(&self, sheet: &ID2D1Bitmap1, from: &D2D_RECT_F, area: Area) -> Result<()> {
		unsafe { self.context.DrawBitmap(sheet, Some(&float(area)), 1.0, D2D1_INTERPOLATION_MODE_HIGH_QUALITY_CUBIC, Some(from), None) };
		Ok(())
	}

	/// 单独浮在屏幕上的一块。影子往下偏一点，越往外越淡，和 WPF 里模糊 24、深 4、不透明 0.35 的影子差不多。
	fn floating(&self, area: Area, corner: f32) {
		// 离边缘 `d` 远的地方有多黑，用曲线近似模糊以后的边。
		let dark = |d: f32| 0.35 / (1.0 + (0.21 * d).exp());
		for grow in (0..16).rev().map(|g| g as f32) {
			let shade = Area { y: area.y + 4.0, ..area }.inflate(grow);
			self.fill(shade, corner + grow, [0.0, 0.0, 0.0, dark(grow) - dark(grow + 1.0)]);
		}
		self.fill(area, corner, self.palette.popup);
		self.outline(area, corner, self.palette.popup_edge, self.hair());
	}

	/// 圈住刚找到的一项。
	pub fn halo(&self, area: Area) {
		self.outline(area, 6.0, self.palette.accent, 2.0);
	}

	/// 键盘走到的控件外面的框。
	pub fn focus(&self, area: Area, corner: f32) {
		let [outer, inner] = self.palette.focus;
		self.outline(area.inflate(3.0), corner + 3.0, outer, 2.0);
		self.outline(area.inflate(1.0), corner + 1.0, inner, 1.0);
	}
}

/// 密码打成圆点，个数和 UTF-16 的单元数一样，光标的位置才对得上。
pub fn secret(units: usize) -> String {
	"●".repeat(units)
}

/// 文本框里放字的地方。
pub fn field_room(field: &Field, area: Area) -> Area {
	if field.bare { area } else { area.shrink([12.0 + field.inset.0, 5.0, 8.0 + field.inset.1, 6.0]) }
}

/// 文本框里的字多大。
pub const fn field_size(field: &Field) -> f32 {
	if field.bare { 20.0 } else { 12.0 }
}

/// 文本框里的文字怎么排。
pub fn field_words(field: &Field, text: String) -> Words {
	let align = if field.centered { Align::Center } else { Align::Start };
	let face = if field.mono { Face::Mono } else { Face::Interface };
	Words { wrap: field.lines > 1, align, face, ..Words::new(text, field_size(field)) }
}

impl Measure for Canvas {
	fn text(&self, words: &Words, room: f32) -> (f32, f32) {
		let mut m = DWRITE_TEXT_METRICS::default();
		// 量不出来就当没有字。
		let _ = self.layout(words, room).and_then(|l| unsafe { l.GetMetrics(&mut m) });
		// 放大到整像素再多一点，免得正好这么宽时又折行。
		((m.width * self.scale()).ceil() / self.scale() + 0.05, m.height)
	}

	fn ranges(&self, words: &Words, room: f32, range: &std::ops::Range<u32>) -> Vec<Area> {
		let Ok(layout) = self.layout(words, room) else {
			return Vec::new();
		};
		boxes(&layout, range.start, range.end)
	}
}

/// 一段文字占的几块地方，每行一块。
pub fn boxes(layout: &IDWriteTextLayout, from: u32, to: u32) -> Vec<Area> {
	let mut found = vec![DWRITE_HIT_TEST_METRICS::default(); 64];
	let mut count = 0;
	let hit = unsafe { layout.HitTestTextRange(from, to - from, 0.0, 0.0, Some(&mut found), &mut count) };
	if hit.is_err() {
		return Vec::new();
	}
	found.truncate(count as usize);
	found.into_iter().map(|m| Area::new(m.left, m.top, m.width, m.height)).collect()
}

/// 不知道要多久的进度条：两段一前一后从左走到右，两秒一轮。返回每段的左右两头，占整条的多少，会超出 0 到 1。
fn running(at: f64) -> [(f32, f32); 2] {
	let at = (at % 2.0) as f32;
	let glide = |start: f32, end: f32, width: f32| {
		let done = ((at - start) / (end - start)).clamp(0.0, 1.0);
		let left = done * done * (3.0 - 2.0 * done) * (1.0 + width) - width;
		(left, left + width)
	};
	[glide(0.0, 1.5, 0.4), glide(0.75, 2.0, 0.6)]
}

fn has_family(write: &IDWriteFactory, name: PCWSTR) -> bool {
	let mut fonts = None;
	let (mut index, mut exists) = (0, BOOL::default());
	let found = unsafe { write.GetSystemFontCollection(&mut fonts, false).is_ok() && fonts.is_some_and(|f| f.FindFamilyName(name, &mut index, &mut exists).is_ok()) };
	found && exists.as_bool()
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn the_waiting_bar_starts_and_ends_out_of_sight() {
		for at in [0.0, 2.0, 1.999_99] {
			for (left, right) in running(at) {
				assert!(right <= 0.001 || left >= 0.999, "{at}：{left} 到 {right}");
			}
		}
		// 半路上看得见。
		assert!(running(0.75).iter().any(|&(left, right)| left < 0.5 && right > 0.5));
	}
}
