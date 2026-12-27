//! 用 Direct2D 和 DirectWrite 画标题、图标和文字。只在内容变化时画，拖动时不重画。

use std::collections::btree_map::Entry;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::mem::ManuallyDrop;

use windows::Win32::Graphics::Direct2D::Common::{D2D_RECT_F, D2D_RECT_U, D2D_SIZE_U, D2D1_ALPHA_MODE_PREMULTIPLIED, D2D1_COLOR_F, D2D1_PIXEL_FORMAT};
use windows::Win32::Graphics::Direct2D::{
	D2D1_ANTIALIAS_MODE_ALIASED, D2D1_BITMAP_OPTIONS_CANNOT_DRAW, D2D1_BITMAP_OPTIONS_NONE, D2D1_BITMAP_OPTIONS_TARGET, D2D1_BITMAP_PROPERTIES1, D2D1_DEVICE_CONTEXT_OPTIONS_NONE,
	D2D1_DRAW_TEXT_OPTIONS_NONE, D2D1_FACTORY_TYPE_SINGLE_THREADED, D2D1_INTERPOLATION_MODE_NEAREST_NEIGHBOR, D2D1_ROUNDED_RECT, D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE, D2D1CreateFactory,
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
use crate::loose::Layer;
use crate::model::{Metrics, Point, Rect, Spot, tile};
use crate::motion::main_color;
use crate::scene::{Item, Tab};

/// 图标大图每行放几个。
const ICON_COLUMNS: usize = 8;

/// 图标大图一开始能放几个，不够时加倍。
const ICON_CAPACITY: usize = 64;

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
	/// 只有一个时标题栏上是标题，多个时是标签。
	pub tabs: &'a [Tab],
	/// 正显示第几个标签。
	pub active: usize,
	pub hover: Option<Spot>,
	pub highlight: Option<Highlight>,
	/// 松手时插到哪里。
	pub marker: Option<Rect>,
	/// 只影响标题栏右端箭头的方向。
	pub collapsed: bool,
}

/// 正拖着东西停在上面，松手会怎样。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Highlight {
	/// 文件放进当前标签的文件夹。
	Fence,
	/// 文件放进这个标签的文件夹。
	Tab(usize),
	/// 拖着的分区合并进来。
	Merge,
}

/// 画到表面的哪里、画分区的哪一块。
pub struct Region {
	/// `clip` 的左上角落在表面的这个位置。
	pub at: (i32, i32),
	/// 分区展开时的大小，布局按它算。
	pub size: (i32, i32),
	/// 要画的部分，相对分区左上角。
	pub clip: Rect,
}

pub struct Painter {
	context: ID2D1DeviceContext,
	write: IDWriteFactory,
	name_format: IDWriteTextFormat,
	title_format: IDWriteTextFormat,
	tab_format: IDWriteTextFormat,
	white: ID2D1SolidColorBrush,
	black: ID2D1SolidColorBrush,
	/// 悬停和选中的底色，用之前再设颜色和透明度。
	tint: ID2D1SolidColorBrush,
	/// 每种边长的图标各一张大图。
	sheets: BTreeMap<i32, Icons>,
	scale: f32,
}

/// 图标下面垫的一块圆角底色和它的边。
struct Shade {
	area: Rect,
	radius: f32,
	fill: ([f32; 3], f32),
	edge: Option<([f32; 3], f32)>,
}

const WHITE: [f32; 3] = [1.0; 3];

/// 一个显示器上散放的图标怎么画，尺寸都取自资源管理器和 WPF 版 `DesktopLayerWindow.xaml`。
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct LooseLook {
	/// 格子的大小。
	pub spacing: Point,
	/// 图标边长。
	pub icon: i32,
	pub scale: f32,
}

impl LooseLook {
	fn px(&self, dip: f32) -> i32 {
		(dip * self.scale).round() as i32
	}

	/// 图标在格子里的位置，坐标相对格子左上角。
	pub fn picture(&self) -> Rect {
		Rect::new((self.spacing.x - self.icon) / 2, self.px(4.0 / 3.0), self.icon, self.icon)
	}

	/// 名称的位置，最多两行。
	fn label(&self) -> Rect {
		let inset = self.px(2.0);
		Rect::new(inset, self.icon + self.px(3.0), (self.spacing.x - 2 * inset).max(self.px(16.0)), self.px(32.0))
	}

	/// 名称有 `lines` 行时能点中的范围。
	pub fn face(&self, lines: u32) -> Rect {
		let inset = self.px(1.0);
		Rect::new(inset, 0, self.spacing.x - 2 * inset, self.icon + self.px(6.0 + 16.0 * lines.clamp(1, 2) as f32))
	}
}

/// 全部图标合在一张大图里，相同的图标只存一份。
///
/// 不给每个图标单独建位图：显存纹理最小也要占 64 KB，72 像素的图标只有 20 KB。
struct Icons {
	bitmap: ID2D1Bitmap1,
	size: i32,
	capacity: usize,
	/// 图标内容的指纹对应第几格。
	places: HashMap<u64, usize>,
	free: Vec<usize>,
	/// 每一格图标的主色，鼠标停在上面时玻璃透出这个颜色。
	tints: Vec<[f32; 3]>,
}

impl Icons {
	fn new(context: &ID2D1DeviceContext, size: i32, capacity: usize) -> Result<Self> {
		Ok(Self { bitmap: sheet(context, size, capacity)?, size, capacity, places: HashMap::new(), free: (0..capacity).rev().collect(), tints: vec![[0.0; 3]; capacity] })
	}

	/// 不再有人用的图标把格子让出来。
	fn retain(&mut self, used: &HashSet<(i32, usize)>) {
		let (free, size) = (&mut self.free, self.size);
		self.places.retain(|_, place| {
			let keep = used.contains(&(size, *place));
			if !keep {
				free.push(*place);
			}
			keep
		});
	}
}

fn sheet(context: &ID2D1DeviceContext, size: i32, capacity: usize) -> Result<ID2D1Bitmap1> {
	let whole = D2D_SIZE_U { width: ICON_COLUMNS as u32 * size as u32, height: capacity.div_ceil(ICON_COLUMNS) as u32 * size as u32 };
	unsafe { context.CreateBitmap(whole, None, 0, &properties(D2D1_BITMAP_OPTIONS_NONE)) }
}

impl Painter {
	pub fn new(gpu: &Gpu, scale: f32) -> Result<Self> {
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
			let tab_format = format(13.0, DWRITE_FONT_WEIGHT_SEMI_BOLD)?;
			tab_format.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_CENTER)?;
			tab_format.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER)?;
			tab_format.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)?;
			tab_format.SetTrimming(&trimming, &ellipsis)?;
			let brush = |r, a| context.CreateSolidColorBrush(&D2D1_COLOR_F { r, g: r, b: r, a }, None);
			Ok(Self { white: brush(1.0, 1.0)?, black: brush(0.0, 0.55)?, tint: brush(1.0, 1.0)?, sheets: BTreeMap::new(), context, write, name_format, title_format, tab_format, scale })
		}
	}

	/// 存了多少种图标。
	pub fn icon_count(&self) -> usize {
		self.sheets.values().map(|s| s.places.len()).sum()
	}

	/// 边长是 `size` 的图标的主色。
	pub fn icon_tint(&self, size: i32, place: usize) -> [f32; 3] {
		self.sheets.get(&size).map_or([0.0; 3], |s| s.tints[place])
	}

	/// 只留下这些图标，每项是边长和序号。
	pub fn retain_icons(&mut self, used: &HashSet<(i32, usize)>) {
		self.sheets.values_mut().for_each(|s| s.retain(used));
		self.sheets.retain(|_, s| !s.places.is_empty());
	}

	/// 存一张图标，返回它在大图里的序号。`pixels` 是边长为 `size`、预乘透明度的像素，`tint` 是它的主色。
	pub fn add_icon(&mut self, size: i32, key: u64, pixels: &[u8], tint: [f32; 3]) -> Result<usize> {
		let icons = match self.sheets.entry(size) {
			Entry::Occupied(found) => found.into_mut(),
			Entry::Vacant(place) => place.insert(Icons::new(&self.context, size, ICON_CAPACITY)?),
		};
		if let Some(&place) = icons.places.get(&key) {
			return Ok(place);
		}
		if icons.free.is_empty() {
			let old = icons.capacity;
			let larger = sheet(&self.context, size, old * 2)?;
			unsafe { larger.CopyFromBitmap(None, &icons.bitmap, None)? };
			icons.bitmap = larger;
			icons.capacity = old * 2;
			icons.free = (old..old * 2).rev().collect();
			icons.tints.resize(old * 2, [0.0; 3]);
		}
		let place = icons.free.pop().expect("刚扩过容量");
		let at = tile(place, ICON_COLUMNS, size);
		let area = D2D_RECT_U { left: at.left as u32, top: at.top as u32, right: at.right as u32, bottom: at.bottom as u32 };
		unsafe { icons.bitmap.CopyFromMemory(Some(&area), pixels.as_ptr().cast(), size as u32 * 4)? };
		icons.places.insert(key, place);
		icons.tints[place] = tint;
		Ok(place)
	}

	/// 给演示内容取系统通用图标。每个都单独占一格，占用和真实桌面上互不相同的图标一致。
	pub fn add_stock_icon(&mut self, wic: &IWICImagingFactory, index: usize) -> Result<usize> {
		let size = Metrics::new(self.scale).icon;
		let mut pixels = vec![0u8; (size * size * 4) as usize];
		load_icon(wic, STOCK[index % STOCK.len()], size, &mut pixels, size as usize * 4)?;
		self.add_icon(size, index as u64, &pixels, main_color(&pixels))
	}

	/// 把分区内容的一块画到 `surface` 上。
	///
	/// `clear` 为真时先清空这一块，用于合成表面；为假时叠在已有的画面上，用于给上层玻璃合成下层。
	pub fn paint(&self, surface: &IDXGISurface, region: &Region, clear: bool, metrics: &Metrics, content: &Content) -> Result<()> {
		let &Region { at, size, clip } = region;
		self.draw(surface, at, clip, clear, || unsafe {
			let c = &self.context;
			// 卷起时只剩标题栏，高亮就画在标题栏上。
			let title = Rect { left: 0, top: 0, right: size.0, bottom: metrics.title };
			let highlight = match content.highlight {
				Some(Highlight::Fence) if !content.collapsed => Some(metrics.body(size)),
				Some(Highlight::Fence | Highlight::Merge) => Some(title),
				Some(Highlight::Tab(_)) | None => None,
			};
			if let Some(area) = highlight {
				let (area, radius) = (area.inflate(-(3.0 * self.scale) as i32), 6.0 * self.scale);
				self.block(area, radius, 0.08);
				self.outline(area, radius, 0.46);
			}
			let tab = &content.tabs[content.active];
			if clip.top < metrics.title {
				let room = Rect { left: metrics.padding + metrics.padding / 2, right: size.0 - metrics.title, ..title };
				if content.highlight == Some(Highlight::Merge) {
					self.text("松手合并为标签页", &self.tab_format, room, 1.0)?;
				} else if content.tabs.len() == 1 {
					self.text(&tab.group.title, &self.title_format, room, 1.0)?;
				} else {
					self.tabs(metrics, size.0, content)?;
				}
				self.chevron(metrics, size.0, content.collapsed);
			}
			// 滚上去的图标不能盖住标题栏。
			let body = metrics.body(size);
			c.PushAxisAlignedClip(&float(body), D2D1_ANTIALIAS_MODE_ALIASED);
			if let Some(shown) = body.intersect(clip) {
				for (i, item) in tab.group.items.iter().enumerate() {
					let cell = metrics.cell(size.0, i).offset(0, -tab.scroll);
					if cell.intersect(shown).is_some() {
						self.item(metrics, cell, item, content.hover == Some(Spot::Item(i)))?;
					}
				}
				if let Some(marker) = content.marker {
					self.block(marker, marker.width() as f32 / 2.0, 0.9);
				}
				if let Some(thumb) = metrics.thumb(size, tab.group.items.len(), tab.scroll) {
					self.block(thumb, thumb.width() as f32 / 2.0, 0.46);
				}
			}
			c.PopAxisAlignedClip();
			Ok(())
		})
	}

	/// 画散放图标里落在 `clip` 中的那些，坐标是屏幕像素，`clip` 的左上角落在表面的 `at`。
	pub fn paint_loose(&self, surface: &IDXGISurface, at: (i32, i32), clip: Rect, clear: bool, layer: &Layer) -> Result<()> {
		let look = layer.look();
		self.draw(surface, at, clip, clear, || {
			for (i, icon) in layer.icons().iter().enumerate().filter(|(_, icon)| icon.painted().intersect(clip).is_some()) {
				let shade = match (icon.item.selected, layer.hover() == Some(i)) {
					(true, _) => Some(([156.0 / 255.0, 203.0 / 255.0, 245.0 / 255.0], 0.353, [180.0 / 255.0, 220.0 / 255.0, 1.0], 0.6)),
					(false, true) => Some((WHITE, 0.18, WHITE, 0.25)),
					(false, false) => None,
				};
				if let Some((fill, opacity, edge, edge_opacity)) = shade {
					self.shade(&Shade { area: icon.bounds, radius: 5.0 * look.scale, fill: (fill, opacity), edge: Some((edge, edge_opacity)) });
				}
				if let Some(place) = icon.item.icon {
					self.picture(look.picture().offset(icon.cell.x, icon.cell.y), place);
				}
				unsafe { self.text(&icon.item.name, &self.name_format, look.label().offset(icon.cell.x, icon.cell.y), 1.0)? };
			}
			Ok(())
		})
	}

	/// 散放图标的名称排成几行。
	pub fn lines(&self, name: &str, look: &LooseLook) -> u32 {
		let text: Vec<u16> = name.encode_utf16().collect();
		let room = look.label();
		let mut metrics = DWRITE_TEXT_METRICS::default();
		unsafe { self.write.CreateTextLayout(&text, &self.name_format, room.width() as f32, room.height() as f32).and_then(|layout| layout.GetMetrics(&mut metrics)) }.map_or(1, |()| metrics.lineCount)
	}

	/// 在表面上画 `clip` 这一块，它的左上角落在 `at`。
	fn draw(&self, surface: &IDXGISurface, at: (i32, i32), clip: Rect, clear: bool, content: impl FnOnce() -> Result<()>) -> Result<()> {
		unsafe {
			let target = self.context.CreateBitmapFromDxgiSurface(surface, Some(&properties(D2D1_BITMAP_OPTIONS_TARGET | D2D1_BITMAP_OPTIONS_CANNOT_DRAW)))?;
			let c = &self.context;
			c.SetTarget(&target);
			c.BeginDraw();
			c.SetTransform(&Matrix3x2::translation((at.0 - clip.left) as f32, (at.1 - clip.top) as f32));
			c.PushAxisAlignedClip(&float(clip), D2D1_ANTIALIAS_MODE_ALIASED);
			if clear {
				c.Clear(None);
			}
			let painted = content();
			c.PopAxisAlignedClip();
			let result = c.EndDraw(None, None);
			c.SetTarget(None);
			painted.and(result)
		}
	}

	/// 从对应边长的大图里取一个图标，画到 `area`。
	fn picture(&self, area: Rect, place: usize) {
		let size = area.width();
		if let Some(icons) = self.sheets.get(&size) {
			// 位置都是整像素，不缩放，不会发虚。
			let (to, from) = (float(area), float(tile(place, ICON_COLUMNS, size)));
			unsafe { self.context.DrawBitmap(&icons.bitmap, Some(&to), 1.0, D2D1_INTERPOLATION_MODE_NEAREST_NEIGHBOR, Some(&from), None) };
		}
	}

	fn shade(&self, shade: &Shade) {
		let r = float(shade.area);
		let color = |(c, a): ([f32; 3], f32)| D2D1_COLOR_F { r: c[0], g: c[1], b: c[2], a };
		unsafe {
			self.tint.SetOpacity(1.0);
			self.tint.SetColor(&color(shade.fill));
			self.context.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: r, radiusX: shade.radius, radiusY: shade.radius }, &self.tint);
			if let Some(edge) = shade.edge {
				// 线宽一像素，往里收半个像素才落在整像素上。
				let rect = D2D_RECT_F { left: r.left + 0.5, top: r.top + 0.5, right: r.right - 0.5, bottom: r.bottom - 0.5 };
				self.tint.SetColor(&color(edge));
				self.context.DrawRoundedRectangle(&D2D1_ROUNDED_RECT { rect, radiusX: shade.radius, radiusY: shade.radius }, &self.tint, 1.0, None);
			}
			self.tint.SetColor(&color((WHITE, 1.0)));
		}
	}

	/// 标签条。当前标签有底色，鼠标停着的标签有浅一些的底色和边。
	unsafe fn tabs(&self, metrics: &Metrics, width: i32, content: &Content) -> Result<()> {
		for (i, tab) in content.tabs.iter().enumerate() {
			let face = metrics.tab_face(metrics.tab(width, content.tabs.len(), i));
			// 圆角、不透明度和文字的深浅取自 WPF 版标签模板的玻璃样式。
			let radius = face.height() as f32 / 2.0;
			let (active, hover, target) = (i == content.active, content.hover == Some(Spot::Tab(i)), content.highlight == Some(Highlight::Tab(i)));
			if active {
				self.block(face, radius, 0.235);
			} else if hover {
				self.block(face, radius, 0.145);
				self.outline(face, radius, 0.148);
			}
			if target {
				self.outline(face, radius, 0.46);
			}
			let inset = metrics.padding.min(face.width() / 4);
			let room = Rect { left: face.left + inset, right: face.right - inset, ..face };
			unsafe { self.text(&tab.group.title, &self.tab_format, room, if active { 1.0 } else { 0.6 })? };
		}
		Ok(())
	}

	/// 一个图标：底色、图、名称。
	unsafe fn item(&self, metrics: &Metrics, cell: Rect, item: &Item, hover: bool) -> Result<()> {
		let shade = match (item.selected, hover) {
			// 不透明度取自 WPF 版 `FenceWindow.Glass.cs` 的玻璃样式。
			(true, true) => 0.32,
			(true, false) => 0.235,
			(false, true) => 0.145,
			(false, false) => 0.0,
		};
		if shade > 0.0 {
			let (area, radius) = (cell.inflate(-(self.scale.ceil() as i32)), 4.0 * self.scale);
			self.block(area, radius, shade);
			if item.selected {
				self.outline(area, radius, 0.46);
			}
		}
		if let Some(icon) = item.icon {
			self.picture(metrics.picture(cell), icon);
		}
		let inset = (2.0 * self.scale) as i32;
		let room = Rect { left: cell.left + inset, top: cell.top + metrics.icon + (6.0 * self.scale) as i32, right: cell.right - inset, ..cell };
		unsafe { self.text(&item.name, &self.name_format, room, 1.0) }
	}

	fn outline(&self, area: Rect, radius: f32, opacity: f32) {
		// 线宽一像素，往里收半个像素才落在整像素上。
		let r = float(area);
		let rect = D2D_RECT_F { left: r.left + 0.5, top: r.top + 0.5, right: r.right - 0.5, bottom: r.bottom - 0.5 };
		unsafe {
			self.tint.SetOpacity(opacity);
			self.context.DrawRoundedRectangle(&D2D1_ROUNDED_RECT { rect, radiusX: radius, radiusY: radius }, &self.tint, 1.0, None);
		}
	}

	/// 半透明的白色圆角块。
	fn block(&self, area: Rect, radius: f32, opacity: f32) {
		unsafe {
			self.tint.SetOpacity(opacity);
			self.context.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: float(area), radiusX: radius, radiusY: radius }, &self.tint);
		}
	}

	/// 白字加一层向下偏一像素的黑影，浅色壁纸上也看得清。
	unsafe fn text(&self, text: &str, format: &IDWriteTextFormat, room: Rect, opacity: f32) -> Result<()> {
		let text: Vec<u16> = text.encode_utf16().collect();
		unsafe {
			let layout = self.write.CreateTextLayout(&text, format, room.width() as f32, room.height() as f32)?;
			let at = Vector2 { x: room.left as f32, y: room.top as f32 };
			self.white.SetOpacity(opacity);
			self.black.SetOpacity(opacity);
			self.context.DrawTextLayout(Vector2 { x: at.x + 1.0, y: at.y + 1.0 }, &layout, &self.black, D2D1_DRAW_TEXT_OPTIONS_NONE);
			self.context.DrawTextLayout(at, &layout, &self.white, D2D1_DRAW_TEXT_OPTIONS_NONE);
		}
		Ok(())
	}

	unsafe fn chevron(&self, metrics: &Metrics, width: i32, collapsed: bool) {
		let area = metrics.chevron(width);
		let (x, y) = ((area.left + area.width() / 2) as f32, (area.top + area.height() / 2) as f32);
		let (wing, rise) = (4.5 * self.scale, if collapsed { 2.0 } else { -2.0 } * self.scale);
		let tip = Vector2 { x, y: y + rise };
		unsafe {
			self.white.SetOpacity(1.0);
			for side in [-wing, wing] {
				self.context.DrawLine(Vector2 { x: x + side, y: y - rise }, tip, &self.white, 1.4 * self.scale, None);
			}
		}
	}
}

fn float(r: Rect) -> D2D_RECT_F {
	D2D_RECT_F { left: r.left as f32, top: r.top as f32, right: r.right as f32, bottom: r.bottom as f32 }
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
