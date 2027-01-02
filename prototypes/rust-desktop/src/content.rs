//! 用 Direct2D 和 DirectWrite 画标题、图标和文字。只在内容变化时画，拖动时不重画。

use std::cell::{Cell, RefCell};
use std::collections::btree_map::Entry;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::mem::ManuallyDrop;
use std::path::PathBuf;

use windows::Win32::Foundation::POINT;
use windows::Win32::Graphics::Direct2D::Common::{D2D_RECT_F, D2D_RECT_U, D2D_SIZE_U, D2D1_ALPHA_MODE_PREMULTIPLIED, D2D1_COLOR_F, D2D1_GRADIENT_STOP, D2D1_PIXEL_FORMAT};
use windows::Win32::Graphics::Direct2D::{
	D2D1_ANTIALIAS_MODE_ALIASED, D2D1_ANTIALIAS_MODE_PER_PRIMITIVE, D2D1_BITMAP_OPTIONS_CANNOT_DRAW, D2D1_BITMAP_OPTIONS_NONE, D2D1_BITMAP_OPTIONS_TARGET, D2D1_BITMAP_PROPERTIES1, D2D1_DEVICE_CONTEXT_OPTIONS_NONE,
	D2D1_BRUSH_PROPERTIES, D2D1_BUFFER_PRECISION_8BPC_UNORM, D2D1_COLOR_INTERPOLATION_MODE_PREMULTIPLIED, D2D1_COLOR_SPACE_SRGB, D2D1_DRAW_TEXT_OPTIONS_CLIP, D2D1_DRAW_TEXT_OPTIONS_NONE, D2D1_EXTEND_MODE_CLAMP, D2D1_FACTORY_TYPE_SINGLE_THREADED, D2D1_INTERPOLATION_MODE_HIGH_QUALITY_CUBIC, D2D1_INTERPOLATION_MODE_LINEAR, D2D1_INTERPOLATION_MODE_NEAREST_NEIGHBOR,
	D2D1_LAYER_OPTIONS1_NONE, D2D1_LAYER_PARAMETERS1, D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES, D2D1_ROUNDED_RECT, D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE, D2D1CreateFactory, ID2D1Bitmap1, ID2D1Brush, ID2D1Device,
	ID2D1DeviceContext, ID2D1Factory1, ID2D1LinearGradientBrush, ID2D1SolidColorBrush,
};
use windows::Win32::Graphics::DirectWrite::*;
use windows::Win32::Graphics::DirectComposition::IDCompositionSurface;
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
use windows::Win32::Graphics::Dxgi::{IDXGIDevice, IDXGISurface};
use windows::Win32::Graphics::Imaging::{GUID_WICPixelFormat32bppPBGRA, IWICImagingFactory, WICBitmapDitherTypeNone, WICBitmapPaletteTypeCustom, WICRect};
use windows::Win32::UI::Shell::{
	SHDefExtractIconW, SHGSI_ICONLOCATION, SHGetStockIconInfo, SHSTOCKICONID, SHSTOCKICONINFO, SIID_APPLICATION, SIID_AUDIOFILES, SIID_DOCASSOC,
	SIID_DOCNOASSOC, SIID_DRIVEFIXED, SIID_FOLDER, SIID_IMAGEFILES, SIID_PRINTER, SIID_SERVER, SIID_VIDEOFILES, SIID_WORLD, SIID_ZIPFILE,
};
use windows::Win32::UI::WindowsAndMessaging::{DestroyIcon, HICON};
use windows::core::{BOOL, HSTRING, Interface, PCWSTR, Result, w};
use windows_numerics::{Matrix3x2, Vector2};

use crate::clock::pretend_old;
use crate::frame::{Flow, Frame};
use crate::gpu::{Gpu, Halo};
use crate::loose::Layer;
use crate::model::{Button, Point, Rect, Spot, tile};
use crate::motion::main_color;
use crate::privacy::Mask;
use crate::scene::{Item, Tab};
use crate::score::{self, Score, Tones};
use crate::settings::FenceView;
use crate::skin::{Face, Faces, Skin, Wash, halo, sheen};
use crate::smear::{Line, Smears};
use crate::text;

/// 图标大图每行放几个。
const ICON_COLUMNS: usize = 8;

/// 图标大图一开始能放几个，不够时加倍。
const ICON_CAPACITY: usize = 64;

/// 音符的圆角是边长的几分之几，和标志一样。
const NOTE_CORNER: f32 = 10.0 / 36.0;

/// 标题栏上的小锁，和打开的锁。
const LOCK: char = '\u{E72E}';
const UNLOCKED: char = '\u{E785}';
/// 密码锁按钮的边长，和往左边伸出去多少，DIP。标题前面的和标签上的不一样。
const LOCK_SIDE: f32 = 20.0;
const LOCK_BACK: (f32, f32) = (3.0, 2.0);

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
	pub frame: Frame,
	pub flow: &'a Flow,
	/// 第几个图标展开了完整名称，一共几行。
	pub open: Option<(usize, u32)>,
	/// 各个标签接收鼠标的范围，只有一个标签时是空的。
	pub strips: &'a [Rect],
	/// 进了子文件夹时代替标题的路径。
	pub crumbs: &'a [Crumb],
	pub hover: Option<Spot>,
	pub highlight: Option<Highlight>,
	/// 鼠标在标题栏上，隐私模式里标题露出来。
	pub bared: bool,
	/// 被框选中了，四周画一圈蓝色。
	pub chosen: bool,
	/// 松手时插到哪里。
	pub marker: Option<Rect>,
	pub collapsed: bool,
	/// 卷起着，包括悬停时临时展开。只影响按钮上箭头的方向。
	pub rolled_up: bool,
	pub locked: bool,
	/// 标题栏右端按钮的不透明度。
	pub buttons: f32,
	/// 滚动条有多不透明。
	pub bar: f32,
	/// 正按着表头的分隔线或者滚动条。
	pub grabbed: Option<Spot>,
	pub hint: Option<Hint>,
	/// 自动隐藏的分区正藏着，里面一层是细线的颜色，不画线时为空。
	pub away: Option<Option<[f32; 4]>>,
}

/// 子文件夹路径里的一段，相对分区左上角。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Crumb {
	pub text: String,
	pub area: Rect,
	/// 点它回到哪一级。分隔符、省略号和当前这一级为空。
	pub to: Option<PathBuf>,
}

/// 调整大小时显示装得下几列几行，和是不是刚好装满。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Hint {
	/// 列表只有一列，不显示列数。
	pub columns: Option<(usize, bool)>,
	pub rows: (usize, bool),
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
	/// 只亮边。为真时在分区里换位置，或者交给停着的那个图标；为假时不让放。
	Edge(bool),
}

/// 画到表面的哪里、画分区的哪一块。
pub struct Region {
	/// `clip` 的左上角落在表面的这个位置。
	pub at: (i32, i32),
	/// 要画的部分，相对分区左上角。
	pub clip: Rect,
}

pub struct Painter {
	context: ID2D1DeviceContext,
	write: IDWriteFactory,
	/// 每种缩放比例的显示器各一套字体。
	formats: Vec<Formats>,
	faces: Faces,
	/// 列表里名称离顶端多远，DIP。
	drop: f32,
	edition: u32,
	/// 分区里和桌面上的字体一行有多高，和其中基线以上占多少，都是字号的倍数。
	pen: Cell<Pen>,
	/// 文字的颜色。
	white: ID2D1SolidColorBrush,
	/// 文字的影子。
	black: ID2D1SolidColorBrush,
	/// 悬停和选中的底色，用之前再设颜色和透明度。
	tint: ID2D1SolidColorBrush,
	/// 玻璃样式的底色，记着是按什么强度和颜色建的，和最亮的地方是平时的几倍。
	sheen: RefCell<Option<Sheen>>,
	/// 每种边长的图标各一张大图。
	sheets: BTreeMap<i32, Icons>,
	/// 各种边长的文件夹图标，在映射分区的标题前面。
	folders: BTreeMap<i32, usize>,
	/// 隐私模式里的模糊文字和色团。
	smears: RefCell<Smears>,
}

/// 标题前面的小图标各在哪里，一共占多长。
struct Lead {
	folder: Option<Rect>,
	/// 锁定位置的小锁。
	pinned: Option<Rect>,
	/// 密码锁按钮。
	lock: Option<Rect>,
	length: i32,
}

/// 一个标签里的文件夹图标、密码锁按钮和标题各在哪里。
struct Parts {
	folder: Option<Rect>,
	lock: Option<Rect>,
	title: Rect,
}

/// 正画的这个分区用什么颜色。
#[derive(Clone, Copy, PartialEq)]
struct Pen {
	/// 文字。
	ink: [f32; 3],
	/// 悬停和选中的底色。
	tone: [f32; 3],
	shadow: bool,
	/// 底色上斜着的反光有多强，没有时是纯色。
	sheen: Option<f32>,
	/// 影子散开几个像素。
	spread: f32,
}

struct Sheen {
	strength: f32,
	tone: [f32; 3],
	most: f32,
	brush: ID2D1LinearGradientBrush,
}

impl Pen {
	/// 桌面上的图标，和跟着鼠标走的图。
	const fn plain(scale: f32) -> Self {
		Self { ink: WHITE, tone: WHITE, shadow: true, sheen: None, spread: scale }
	}
}

/// 一种缩放比例下的全部字体。
struct Formats {
	scale: f32,
	/// 分区里的名称一行有多高，像素。
	line: i32,
	/// 桌面上图标下面的名称。
	loose: IDWriteTextFormat,
	/// 图标下面的名称：居中，最多两行。
	name: IDWriteTextFormat,
	/// 列表和详细信息里的一行字：靠左，放不下时省略。
	row: IDWriteTextFormat,
	/// 列表里展开的完整名称：靠左，折成几行。
	open: IDWriteTextFormat,
	/// 详细信息里的大小，靠右。
	size: IDWriteTextFormat,
	title: IDWriteTextFormat,
	tab: IDWriteTextFormat,
	/// 竖排的标题和标签，每个字一行。
	upright: IDWriteTextFormat,
	/// 标题栏按钮和角标用的图标字体。
	glyph: IDWriteTextFormat,
	/// 表头上标出排序方向的小箭头。
	arrow: IDWriteTextFormat,
	/// 调整大小时的提示。
	big: IDWriteTextFormat,
	/// 分区空着时的说明，居中，可以有好几行。
	empty: IDWriteTextFormat,
	/// 锁着的分区中间的大锁。
	cover: IDWriteTextFormat,
}

/// 图标下面垫的一块圆角底色和它的边。
struct Shade {
	area: Rect,
	radius: f32,
	fill: ([f32; 3], f32),
	edge: Option<([f32; 3], f32)>,
}

const WHITE: [f32; 3] = [1.0; 3];
/// 输入框的边，`#3B82F6`。
const BLUE: [f32; 3] = [0.231, 0.51, 0.965];
/// 输入框里的文字，`#1F1F1F`。
const INK: [f32; 3] = [0.122; 3];
/// 路径里每一段文字左右的留白。
const CRUMB_PAD: f32 = 5.0;

impl Crumb {
	pub const fn pressable(&self) -> bool {
		self.to.is_some()
	}
}

/// 一个显示器上散放的图标怎么画，尺寸都取自资源管理器和 WPF 版 `DesktopLayerWindow.xaml`。
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct LooseLook {
	/// 格子的大小。
	pub spacing: Point,
	/// 图标边长。
	pub icon: i32,
	pub scale: f32,
	/// 名称一行有多高，DIP。
	pub line: f32,
	/// 换过几次字体，不同的要重新量。
	pub edition: u32,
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
	pub fn label(&self) -> Rect {
		let inset = self.px(2.0);
		Rect::new(inset, self.icon + self.px(3.0), (self.spacing.x - 2 * inset).max(self.px(16.0)), self.px(2.0 * self.line))
	}

	/// 名称有 `lines` 行时能点中的范围。
	pub fn face(&self, lines: u32) -> Rect {
		self.open_face(lines.min(2))
	}

	/// 展开以后完整名称的位置。
	pub fn open_label(&self, lines: u32) -> Rect {
		let label = self.label();
		Rect { bottom: label.top + self.px(self.line * lines.max(2) as f32), ..label }
	}

	/// 展开完整名称以后能点中的范围。
	pub fn open_face(&self, lines: u32) -> Rect {
		let inset = self.px(1.0);
		Rect::new(inset, 0, self.spacing.x - 2 * inset, self.icon + self.px(6.0 + self.line * lines.max(1) as f32))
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

impl Formats {
	fn new(write: &IDWriteFactory, scale: f32, faces: &Faces) -> Result<Self> {
		let (line_height, baseline) = line_of(write, &faces.fence, scale);
		unsafe {
			let font = |family: PCWSTR, size: f32, weight| {
				write.CreateTextFormat(family, None, weight, DWRITE_FONT_STYLE_NORMAL, DWRITE_FONT_STRETCH_NORMAL, size * scale, w!("zh-CN"))
			};
			let (family, normal) = (HSTRING::from(&faces.fence.family), faces.fence.size);
			let heading = title_size(normal);
			let format = |size: f32, weight| font(PCWSTR(family.as_ptr()), size, weight);
			let name = format(normal, DWRITE_FONT_WEIGHT_NORMAL)?;
			name.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_CENTER)?;
			let trimming = DWRITE_TRIMMING { granularity: DWRITE_TRIMMING_GRANULARITY_CHARACTER, ..Default::default() };
			let ellipsis = write.CreateEllipsisTrimmingSign(&name)?;
			name.SetTrimming(&trimming, &ellipsis)?;
			// 一行、上下居中，放不下时省略。
			let line = |size: f32, weight, align| -> Result<IDWriteTextFormat> {
				let made = format(size, weight)?;
				made.SetTextAlignment(align)?;
				made.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER)?;
				made.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)?;
				made.SetTrimming(&trimming, &ellipsis)?;
				Ok(made)
			};
			let loose = font(PCWSTR(HSTRING::from(&faces.desktop.family).as_ptr()), faces.desktop.size, DWRITE_FONT_WEIGHT_NORMAL)?;
			loose.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_CENTER)?;
			loose.SetTrimming(&trimming, &ellipsis)?;
			// 行高和资源管理器一样，不随字体变。
			let height = loose_line(faces.desktop.size) * scale;
			loose.SetLineSpacing(DWRITE_LINE_SPACING_METHOD_UNIFORM, height, height * rise(write, &faces.desktop.family))?;
			let row = line(normal, DWRITE_FONT_WEIGHT_NORMAL, DWRITE_TEXT_ALIGNMENT_LEADING)?;
			let size = line(normal, DWRITE_FONT_WEIGHT_NORMAL, DWRITE_TEXT_ALIGNMENT_TRAILING)?;
			let title = line(heading, DWRITE_FONT_WEIGHT_SEMI_BOLD, DWRITE_TEXT_ALIGNMENT_LEADING)?;
			let tab = line(heading, DWRITE_FONT_WEIGHT_SEMI_BOLD, DWRITE_TEXT_ALIGNMENT_CENTER)?;
			let upright = format(heading, DWRITE_FONT_WEIGHT_SEMI_BOLD)?;
			upright.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_CENTER)?;
			upright.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)?;
			let sign = |size: f32| -> Result<IDWriteTextFormat> {
				let made = font(glyph_family(write), size, DWRITE_FONT_WEIGHT_NORMAL)?;
				made.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_CENTER)?;
				made.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER)?;
				Ok(made)
			};
			let (glyph, arrow, cover) = (sign(11.0)?, sign(8.0)?, sign(28.0)?);
			let open = format(normal, DWRITE_FONT_WEIGHT_NORMAL)?;
			for lined in [&name, &row, &size, &open] {
				lined.SetLineSpacing(DWRITE_LINE_SPACING_METHOD_UNIFORM, line_height as f32, baseline)?;
			}
			let big = format(22.0, DWRITE_FONT_WEIGHT_SEMI_BOLD)?;
			let empty = format(normal, DWRITE_FONT_WEIGHT_NORMAL)?;
			empty.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_CENTER)?;
			empty.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER)?;
			Ok(Self { scale, line: line_height, loose, name, row, open, size, title, tab, upright, glyph, arrow, big, empty, cover })
		}
	}

	fn px(&self, dip: f32) -> i32 {
		(dip * self.scale).round() as i32
	}
}

impl Painter {
	/// 边长是 `size` 的第 `place` 个图标，在哪张大图的哪一块。
	pub fn icon(&self, size: i32, place: usize) -> Option<(ID2D1Bitmap1, D2D_RECT_F)> {
		Some((self.sheets.get(&size)?.bitmap.clone(), float(tile(place, ICON_COLUMNS, size))))
	}

	/// 画内容用的设备，搜索框和它共用，才能直接画大图里的图标。
	pub fn device(&self) -> Result<ID2D1Device> {
		unsafe { self.context.GetDevice() }
	}

	/// `scales` 是各个显示器的缩放比例。
	pub fn new(gpu: &Gpu, scales: &[f32], faces: Faces) -> Result<Self> {
		unsafe {
			let factory: ID2D1Factory1 = D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)?;
			let dxgi: IDXGIDevice = gpu.device.cast()?;
			let device: ID2D1Device = factory.CreateDevice(&dxgi)?;
			let context = device.CreateDeviceContext(D2D1_DEVICE_CONTEXT_OPTIONS_NONE)?;
			// 坐标一律用物理像素，透明底上只能用灰度抗锯齿。
			context.SetDpi(96.0, 96.0);
			context.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE);
			let write: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?;
			let brush = |r, a| context.CreateSolidColorBrush(&D2D1_COLOR_F { r, g: r, b: r, a }, None);
			let mut painter = Self {
				white: brush(1.0, 1.0)?,
				black: brush(0.0, 1.0)?,
				tint: brush(1.0, 1.0)?,
				sheen: RefCell::new(None),
				pen: Cell::new(Pen::plain(1.0)),
				sheets: BTreeMap::new(),
				folders: BTreeMap::new(),
				smears: RefCell::default(),
				formats: Vec::new(),
				context,
				write,
				faces,
				drop: 0.0,
				edition: 0,
			};
			painter.rebuild(scales)?;
			Ok(painter)
		}
	}

	/// 按现在的字体重新建一遍。
	fn rebuild(&mut self, scales: &[f32]) -> Result<()> {
		self.formats.clear();
		self.drop = drop_of(&self.write, &self.faces.fence);
		self.set_scales(scales)
	}

	/// 换字体，返回有没有变。
	pub fn set_faces(&mut self, faces: Faces) -> Result<bool> {
		if faces == self.faces {
			return Ok(false);
		}
		self.faces = faces;
		self.edition += 1;
		let scales: Vec<f32> = self.formats.iter().map(|f| f.scale).collect();
		self.rebuild(&scales)?;
		Ok(true)
	}

	pub const fn faces(&self) -> &Faces {
		&self.faces
	}

	/// 分区里的名称在这种缩放比例下一行有多高、在列表里离顶端多远，像素。
	pub fn fence_line(&self, scale: f32) -> (i32, i32) {
		let line = self.formats.iter().find(|f| f.scale == scale).map_or_else(|| line_of(&self.write, &self.faces.fence, scale).0, |f| f.line);
		(line, (self.drop * scale).round_ties_even() as i32)
	}

	/// 分区里名称的字号，DIP。
	pub const fn fence_size(&self) -> f32 {
		self.faces.fence.size
	}

	/// 桌面上的图标怎么排，图标的边长是 `icon` DIP。
	pub fn loose_look(&self, spacing: Point, icon: i32, scale: f32) -> LooseLook {
		LooseLook { spacing, icon: (icon as f32 * scale).round() as i32, scale, line: loose_line(self.faces.desktop.size), edition: self.edition }
	}

	/// 详细信息视图里修改日期、类型和大小平时有多宽，DIP。日期按最宽的一个量，好完整显示。
	pub fn columns(&self) -> [f32; 3] {
		let f = &self.formats[0];
		let date = self.measure("2026/12/28 23:59", &f.row, i32::MAX / 2, i32::MAX / 2).widthIncludingTrailingWhitespace / f.scale;
		let ratio = self.faces.fence.size / 12.0;
		// 左边距 12，右边再留 8，免得紧贴下一列。
		[(12.0 + date + 8.0).ceil(), (110.0 * ratio).ceil(), (80.0 * ratio).ceil()]
	}

	/// 换成这几种缩放比例，已有的留着用。
	pub fn set_scales(&mut self, scales: &[f32]) -> Result<()> {
		let mut formats: Vec<Formats> = Vec::new();
		for &scale in scales {
			if formats.iter().any(|f| f.scale == scale) {
				continue;
			}
			formats.push(match self.formats.iter().position(|f| f.scale == scale) {
				Some(index) => self.formats.swap_remove(index),
				None => Formats::new(&self.write, scale, &self.faces)?,
			});
		}
		self.formats = formats;
		// 模糊图记着用的是哪种字体，换掉的可能和新建的重名。
		self.smears.get_mut().clear();
		Ok(())
	}

	/// 哪里都不打码了，模糊图全部还回去。
	pub fn forget_smears(&mut self) {
		self.smears.get_mut().clear();
	}

	/// 现在有没有占着模糊图，一共画过几张。
	pub fn smears(&self) -> (bool, u64) {
		let smears = self.smears.borrow();
		(!smears.idle(), smears.made)
	}

	/// 这种缩放比例的字体，没有时用第一个显示器的。
	fn formats(&self, scale: f32) -> &Formats {
		self.formats.iter().find(|f| f.scale == scale).unwrap_or(&self.formats[0])
	}

	/// 存了多少种图标。
	pub fn icon_count(&self) -> usize {
		self.sheets.values().map(|s| s.places.len()).sum()
	}

	/// 边长是 `size` 的图标的主色。
	pub fn icon_tint(&self, size: i32, place: usize) -> [f32; 3] {
		self.sheets.get(&size).map_or([0.0; 3], |s| s.tints[place])
	}

	/// 只留下这些图标，每项是边长和序号。文件夹图标总留着。
	pub fn retain_icons(&mut self, mut used: HashSet<(i32, usize)>) {
		used.extend(self.folders.iter().map(|(&size, &place)| (size, place)));
		self.sheets.values_mut().for_each(|s| s.retain(&used));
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

	/// 映射分区标题前面的文件夹图标要哪几种边长，每种缩放比例一个。
	pub fn title_icon_sizes(&self) -> Vec<i32> {
		self.formats.iter().map(|f| f.px(16.0)).collect::<BTreeSet<_>>().into_iter().collect()
	}

	/// 边长是 `size` 的文件夹图标存在大图里的第几格。
	pub fn set_folder(&mut self, size: i32, place: usize) {
		self.folders.insert(size, place);
	}

	/// 给演示内容取系统通用图标。每个都单独占一格，占用和真实桌面上互不相同的图标一致。
	pub fn add_stock_icon(&mut self, wic: &IWICImagingFactory, index: usize) -> Result<usize> {
		let size = self.formats[0].px(48.0);
		let mut pixels = vec![0u8; (size * size * 4) as usize];
		load_icon(wic, STOCK[index % STOCK.len()], size, &mut pixels, size as usize * 4)?;
		self.add_icon(size, index as u64, &pixels, main_color(&pixels))
	}

	/// 把分区内容的一块画到 `surface` 上。
	///
	/// `clear` 为真时先清空这一块，用于合成表面；为假时叠在已有的画面上，用于给上层玻璃合成下层。
	pub fn paint(&self, gpu: &Gpu, surface: &IDXGISurface, region: &Region, mut clear: bool, content: &Content) -> Result<()> {
		let &Region { at, clip } = region;
		let halos = self.halos(content, clip);
		if !halos.is_empty() {
			if std::mem::take(&mut clear) {
				self.draw(surface, at, clip, true, || Ok(()))?;
			}
			let (width, height) = content.frame.size;
			let view = content.frame.view().intersect(clip).unwrap_or_default();
			gpu.draw_halos(surface, (at.0 - clip.left, at.1 - clip.top), [width as f32 / 2.0, height as f32 / 2.0], view, &halos)?;
		}
		let skin = &content.tabs[content.active].skin;
		self.dip(Pen { ink: skin.ink, tone: skin.tone(), shadow: skin.shadow, sheen: skin.wash.sheen, spread: content.frame.metrics.scale });
		self.draw(surface, at, clip, clear, || {
			let (frame, f) = (&content.frame, self.formats(content.frame.metrics.scale));
			if let Some(line) = content.away {
				if let Some([r, g, b, a]) = line {
					self.fill(frame.line(), [r, g, b], a);
				}
				return Ok(());
			}
			let titled = content.collapsed || !frame.style.bare || content.tabs[content.active].typed.is_some();
			// 卷起时只剩标题栏，高亮就画在标题栏上。
			let highlight = match content.highlight {
				Some(Highlight::Fence) if !content.collapsed => Some(frame.body()),
				Some(Highlight::Fence | Highlight::Merge) => Some(frame.bar()),
				Some(Highlight::Tab(_) | Highlight::Edge(_)) | None => None,
			};
			if let Some(area) = highlight {
				let (area, radius) = (area.inflate(-f.px(3.0)), 6.0 * f.scale);
				self.block(area, radius, 0.08);
				self.outline(area, radius, 0.46);
			}
			if skin.fade < 1.0 {
				let layer = D2D1_LAYER_PARAMETERS1 { contentBounds: float(clip), maskTransform: Matrix3x2::identity(), opacity: skin.fade, layerOptions: D2D1_LAYER_OPTIONS1_NONE, ..Default::default() };
				unsafe { self.context.PushLayer(&layer, None) };
			}
			let painted = self.inside(f, titled, clip, content);
			if skin.fade < 1.0 {
				unsafe { self.context.PopLayer() };
			}
			painted?;
			if let Some(hint) = content.hint {
				self.hint(f, frame, hint)?;
			}
			if content.highlight.is_some() || content.chosen {
				self.border(content, if content.highlight.is_some() { 0.9 } else { 0.8 });
			}
			Ok(())
		})
	}

	/// 标题栏和里面的图标，跟着背景一起变淡的都在这里。
	fn inside(&self, f: &Formats, titled: bool, clip: Rect, content: &Content) -> Result<()> {
		let frame = &content.frame;
		// 隐藏标题栏的分区，别的分区拖过来时要看得出松手会合并进来。
		if (titled || content.highlight == Some(Highlight::Merge)) && frame.bar().intersect(clip).is_some() {
			self.title(f, content)?;
		}
		if !content.collapsed || frame.extent() > frame.strip() {
			self.body(f, clip, content)?;
		}
		Ok(())
	}

	/// 选中的图标背后的光，只算落在 `clip` 里的。
	fn halos(&self, content: &Content, clip: Rect) -> Vec<Halo> {
		let (frame, tab) = (&content.frame, &content.tabs[content.active]);
		let (scale, material) = (frame.metrics.scale, &tab.skin.material);
		if content.away.is_some() || content.collapsed && frame.extent() <= frame.strip() || !tab.skin.glass() || tab.mask.on {
			return Vec::new();
		}
		let mut halos = Vec::new();
		for (i, item) in tab.group.items.iter().enumerate().filter(|(_, item)| item.selected && !item.away) {
			let cell = frame.cell(content.flow, tab.scroll, i);
			let (area, picture) = (frame.face(cell), frame.picture(cell));
			if area.intersect(clip).is_none() {
				continue;
			}
			let Some(color) = item.icon.and_then(|place| halo(&tab.skin, self.icon_tint(frame.icon(), place))) else {
				continue;
			};
			let size = (picture.width() as f32).max(24.0 * scale);
			halos.push(Halo {
				area,
				corner: 10.0 * scale,
				center: [(picture.left + picture.right) as f32 / 2.0, (picture.top + picture.bottom) as f32 / 2.0],
				radius: size * 1.15,
				color,
				ice: (f32::from(material.ice) * 0.01, f32::from(material.ice_scale) * scale, size),
			});
		}
		halos
	}

	/// 五线谱装饰。`fade` 有值时谱线从那里起渐显，后一项是渐显多长，`upright` 时是从上到下的。
	fn score(&self, score: &Score, tones: Tones, corner: f32, fade: Option<(i32, f32, bool)>) -> Result<()> {
		let [r, g, b] = self.pen.get().ink;
		let color = |a: f32| D2D1_COLOR_F { r, g, b, a };
		unsafe {
			self.tint.SetColor(&color(1.0));
			let mut lines: ID2D1Brush = self.tint.cast()?;
			if let Some((from, length, upright)) = fade {
				let end = |at: f32| if upright { Vector2 { x: 0.0, y: at } } else { Vector2 { x: at, y: 0.0 } };
				let line = D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES { startPoint: end(from as f32), endPoint: end(from as f32 + length) };
				let stops = [(0.0, color(0.0)), (1.0, color(1.0))].map(|(position, color)| D2D1_GRADIENT_STOP { position, color });
				lines = self.gradient(&stops, &line)?.cast()?;
			}
			lines.SetOpacity(tones.line);
			score.lines.iter().for_each(|&l| self.context.FillRectangle(&float(l), &lines));
			self.tint.SetOpacity(tones.bar);
			score.bars.iter().for_each(|&b| self.context.FillRectangle(&float(b), &self.tint));
			self.tint.SetOpacity(tones.note);
			for &note in &score.notes {
				self.context.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: float(note), radiusX: corner * note.width() as f32, radiusY: corner * note.width() as f32 }, &self.tint);
			}
		}
		self.wipe();
		Ok(())
	}

	/// 标题栏里的谱线，从 `from` 到 `to`，沿着标题栏的方向。
	fn title_score(&self, content: &Content, from: i32, to: i32) -> Result<()> {
		let (frame, inner) = (&content.frame, content.frame.bar_inner());
		let (scale, light) = (frame.metrics.scale, self.pale());
		let double = if frame.vertical() { inner.left + inner.right } else { inner.top + inner.bottom };
		let Some(score) = Score::title(from as f32, to as f32, double as f32 / 2.0, scale) else {
			return Ok(());
		};
		let score = if frame.vertical() { score.upright(double) } else { score };
		self.score(&score, score::title_tones(light), NOTE_CORNER, Some((from, score::TITLE_FADE * scale, frame.vertical())))
	}

	/// 这个分区的文字是深色的，装饰要浓一点。
	fn pale(&self) -> bool {
		self.pen.get().ink.iter().sum::<f32>() < 384.0 / 255.0
	}

	/// 每一行图标后面的谱线。同一行的格子顶边一样高。
	fn rows(&self, content: &Content, scroll: i32, shown: Rect) -> Result<()> {
		let (frame, view, scale) = (&content.frame, content.frame.view(), content.frame.metrics.scale);
		let mut rows: BTreeMap<i32, (Rect, i32)> = BTreeMap::new();
		for i in 0..content.flow.cells.len() {
			let cell = frame.cell(content.flow, scroll, i);
			if cell.top < shown.bottom && cell.bottom > shown.top {
				let row = rows.entry(cell.top).or_insert((frame.picture(cell), cell.right));
				row.1 = row.1.max(cell.right);
			}
		}
		for (picture, last) in rows.into_values() {
			let center = (picture.top + picture.bottom) as f32 / 2.0;
			if let Some(score) = Score::behind_icons((view.left as f32, view.right as f32), center, picture.height() as f32, last as f32, scale) {
				self.score(&score, score::icon_tones(self.pale()), NOTE_CORNER, None)?;
			}
		}
		Ok(())
	}

	/// 换成画这个分区的颜色。
	fn dip(&self, pen: Pen) {
		self.pen.set(pen);
		let [r, g, b] = pen.ink;
		unsafe { self.white.SetColor(&D2D1_COLOR_F { r, g, b, a: 1.0 }) };
		self.wipe();
	}

	/// 画过别的颜色以后，底色换回这个分区的。
	fn wipe(&self) {
		let [r, g, b] = self.pen.get().tone;
		unsafe { self.tint.SetColor(&D2D1_COLOR_F { r, g, b, a: 1.0 }) };
	}

	/// 沿着分区的边缘画一圈蓝色。
	fn border(&self, content: &Content, opacity: f32) {
		let (frame, m) = (&content.frame, &content.frame.metrics);
		let area = frame.reveal(if content.collapsed { frame.strip() } else { frame.extent() });
		let (r, half) = (float(area), m.border as f32 / 2.0);
		let rect = D2D_RECT_F { left: r.left + half, top: r.top + half, right: r.right - half, bottom: r.bottom - half };
		let radius = (m.radius - half).max(0.0);
		unsafe {
			self.tint.SetColor(&D2D1_COLOR_F { r: 0.376, g: 0.647, b: 0.98, a: 1.0 });
			self.tint.SetOpacity(opacity);
			self.context.DrawRoundedRectangle(&D2D1_ROUNDED_RECT { rect, radiusX: radius, radiusY: radius }, &self.tint, m.border as f32, None);
			self.wipe();
		}
	}

	/// 标题栏：标题或者标签，和右端的按钮。
	fn title(&self, f: &Formats, content: &Content) -> Result<()> {
		let frame = &content.frame;
		let tab = &content.tabs[content.active];
		let wash = &tab.skin.wash;
		if content.highlight == Some(Highlight::Merge) {
			// 竖放的标题栏放不下这句话，只有高亮。
			return if frame.vertical() { Ok(()) } else { self.text(text::drop_to_merge(), &f.tab, frame.bar_inner(), 1.0) };
		}
		if let Some(typed) = &tab.typed {
			let area = frame.field(self.lead(frame, tab, content.locked, content.tabs.len()));
			self.fill(area, BLUE, 1.0);
			self.fill(area.inflate(-1), WHITE, 1.0);
			let inner = area.inflate(-f.px(4.0));
			self.ink(&if frame.vertical() { upright(typed) } else { typed.clone() }, if frame.vertical() { &f.upright } else { &f.row }, inner)?;
		}
		if tab.typed.is_some() && content.tabs.len() > 1 {
			// 筛选框占着标签的位置。
		} else if content.tabs.len() > 1 {
			self.tabs(f, content)?;
		} else {
			let lead = self.lead_parts(f, frame, tab, content.locked);
			let (before, level) = (lead.length, tab.mask.blurred_title(content.bared));
			let room = |before| frame.title_room(before, content.buttons > 0.0);
			if let Some(area) = lead.folder {
				self.folder(area, 1.0);
			}
			if let Some(area) = lead.pinned {
				self.glyph(f, LOCK, area, 0.8)?;
			}
			if let Some(area) = lead.lock {
				self.button(f, area, if tab.sealed { LOCK } else { UNLOCKED }, content.hover == Some(Spot::Lock(0)), 1.0, wash)?;
			}
			if tab.typed.is_some() {
				// 标题让给筛选框。
			} else if frame.vertical() {
				let path: Vec<String> = tab.levels().into_iter().map(|l| l.0).collect();
				let (title, room) = (if path.is_empty() { tab.group.title.clone() } else { path.join("›") }, room(before));
				self.upright(f, &title, room, 1.0, level)?;
				if tab.skin.staff.title {
					let height = self.measure(&upright(&title), &f.upright, room.width(), i32::MAX / 2).height.ceil() as i32;
					self.title_score(content, (room.top + height).min(room.bottom) + f.px(12.0), room.bottom - f.px(score::TITLE_END))?;
				}
			} else if content.crumbs.is_empty() {
				let room = room(before);
				self.words(f, &tab.group.title, &f.title, room, 1.0, level)?;
				if tab.skin.staff.title {
					let width = self.measure(&tab.group.title, &f.title, room.width(), room.height()).width.ceil() as i32;
					self.title_score(content, room.left + width + f.px(12.0), room.right - f.px(score::TITLE_END))?;
				}
			} else {
				for (index, crumb) in content.crumbs.iter().enumerate() {
					if content.hover == Some(Spot::Crumb(index)) {
						self.block(crumb.area, 4.0 * f.scale, wash.hover);
					}
					let pad = if crumb.pressable() || index + 1 == content.crumbs.len() { f.px(CRUMB_PAD) } else { 0 };
					self.words(f, &crumb.text, &f.title, Rect { left: crumb.area.left + pad, right: crumb.area.right - pad, ..crumb.area }, 1.0, level)?;
				}
				if let Some(last) = content.crumbs.last().filter(|_| tab.skin.staff.title) {
					self.title_score(content, last.area.right + f.px(12.0), room(before).right - f.px(score::TITLE_END))?;
				}
			}
		}
		for (button, area) in frame.buttons() {
			// 返回一直显示着。
			let opacity = if button == Button::Back { 1.0 } else { content.buttons };
			if opacity > 0.0 {
				let glyph = match button {
					Button::Back => '\u{E72B}',
					Button::Filter => '\u{E721}',
					Button::Roll if content.rolled_up => '\u{E70D}',
					Button::Roll => '\u{E70E}',
					Button::Menu => '\u{E712}',
				};
				self.button(f, frame.button_face(area), glyph, content.hover == Some(Spot::Button(button)), opacity, wash)?;
			}
		}
		Ok(())
	}

	/// 标题栏上的一个按钮，鼠标指着时有底色。
	fn button(&self, f: &Formats, face: Rect, glyph: char, hover: bool, opacity: f32, wash: &Wash) -> Result<()> {
		if hover {
			let (radius, shade) = if wash.sheen.is_some() { (10.0, wash.edge) } else { (4.0, wash.hover) };
			self.block(face, radius * f.scale, shade * opacity);
		}
		self.glyph(f, glyph, face, opacity)
	}

	/// 标题栏以外的内容。
	fn body(&self, f: &Formats, clip: Rect, content: &Content) -> Result<()> {
		let frame = &content.frame;
		let tab = &content.tabs[content.active];
		let wash = &tab.skin.wash;
		let list = frame.list();
		if tab.sealed {
			return self.text(LOCK.encode_utf8(&mut [0; 4]), &f.cover, frame.body(), 0.7);
		}
		if let Some(header) = frame.header()
			&& header.intersect(clip).is_some()
		{
			self.header(f, header, content)?;
		}
		// 滚上去的图标不能盖住标题栏。
		unsafe { self.context.PushAxisAlignedClip(&float(frame.view()), D2D1_ANTIALIAS_MODE_ALIASED) };
		let shown = frame.view().intersect(clip);
		let painted = shown.map_or(Ok(()), |shown| {
			if tab.skin.staff.icons && frame.style.view == FenceView::Icons {
				self.rows(content, tab.scroll, shown)?;
			}
			let open = content.open.map(|o| o.0);
			// 展开了完整名称的盖在别的上面，最后画。
			(0..tab.group.items.len()).filter(|&i| Some(i) != open).chain(open).try_for_each(|i| {
				let (cell, lines) = (frame.cell(content.flow, tab.scroll, i), content.open.filter(|o| o.0 == i).map(|o| o.1));
				let area = lines.map_or(cell, |lines| frame.open_face(cell, lines));
				if area.intersect(shown).is_some() { self.item(f, frame, cell, &tab.group.items[i], &tab.skin, content.hover == Some(Spot::Item(i)), lines, &tab.mask) } else { Ok(()) }
			})
		});
		unsafe { self.context.PopAxisAlignedClip() };
		painted?;
		if let Some(empty) = tab.empty_text() {
			self.text(&empty, &f.empty, list.inflate(-f.px(12.0)), 0.55)?;
		}
		if list.intersect(clip).is_some() {
			if let Some(marker) = content.marker {
				// 插入的一条是实的，自由摆放时的一格是淡淡的。
				let cell = marker.width().min(marker.height()) > 2 * f.px(3.0);
				self.sign(marker, 1.5 * f.scale, if cell { 0.3 } else { 1.0 });
			}
			if let Some(thumb) = frame.thumb(content.flow, tab.scroll).filter(|_| content.bar > 0.0) {
				// 指着和拖着时变粗，右边不动。
				let wide = match content.grabbed.or(content.hover) {
					Some(Spot::Thumb) if wash.sheen.is_some() => if content.grabbed.is_some() { 1.8 } else { 1.45 },
					_ => 1.0,
				};
				let thumb = Rect { left: thumb.right - (thumb.width() as f32 * wide).round() as i32, ..thumb };
				self.block(thumb, f.px(5.0) as f32 / 2.0, wash.edge * content.bar);
			}
		}
		Ok(())
	}

	/// 详细信息视图的表头。
	fn header(&self, f: &Formats, area: Rect, content: &Content) -> Result<()> {
		let frame = &content.frame;
		let wash = &content.tabs[content.active].skin.wash;
		let inset = f.px(4.0);
		let columns = frame.columns(frame.row_width(content.flow.height));
		let names = [text::column_name(), text::column_modified(), text::column_type(), text::column_size()];
		for (i, ((from, to), name)) in columns.into_iter().zip(names).enumerate() {
			let start = from + if i == 0 { inset / 2 } else { 3 * inset };
			let mut room = Rect { left: area.left + start, right: area.left + to - inset, ..area };
			if to <= from {
				continue;
			}
			if content.hover == Some(Spot::Column(i)) {
				self.block(Rect { left: area.left + from, right: area.left + to, bottom: area.bottom - frame.metrics.border, ..area }, 4.0 * f.scale, wash.hover);
			}
			if let Some((_, down)) = frame.style.sorted.filter(|s| s.0 == i) {
				// 箭头跟在名称后面，右对齐的大小放在前面。
				let (wide, text) = (f.px(8.0), self.measure(name, &f.row, i32::MAX / 2, room.height()).width.ceil() as i32);
				let text = text.min(room.width() - wide - inset).max(0);
				let left = if i == 3 { room.right - text - inset - wide } else { room.left + text + inset };
				self.text(if down { "\u{E70D}" } else { "\u{E70E}" }, &f.arrow, Rect { left, right: left + wide, ..room }, 0.7)?;
				if i != 3 {
					room.right = room.left + text;
				}
			}
			if room.width() > 0 {
				self.text(name, if i == 3 { &f.size } else { &f.row }, room, 0.7)?;
			}
			if let Some(opacity) = Some(Spot::Divider(i)).and_then(|line| if content.grabbed == Some(line) { Some(0.5) } else { (content.hover == Some(line)).then_some(0.3) }) {
				let x = area.left + from;
				self.block(Rect { left: x, right: x + frame.metrics.border.min(2), top: area.top + f.px(3.0), bottom: area.bottom - inset }, 0.0, opacity);
			}
		}
		let line = Rect { top: area.bottom - frame.metrics.border, ..area };
		self.block(line, 0.0, wash.hover);
		Ok(())
	}

	/// 画飞行的图标：边长是 `size` 的图标和它下面的阴影，四周各留 `pad`。
	/// `hidden` 为真时换成它主色的色团。
	pub fn paint_flying(&self, surface: &IDCompositionSurface, place: usize, size: i32, pad: i32, scale: f32, hidden: bool) -> Result<()> {
		let mut origin = POINT::default();
		unsafe {
			let target: IDXGISurface = surface.BeginDraw(None, &mut origin)?;
			let painted = self.paint_flying_on(&target, (origin.x, origin.y), place, (size, pad), scale, hidden);
			surface.EndDraw()?;
			painted
		}
	}

	pub fn paint_flying_on(&self, surface: &IDXGISurface, at: (i32, i32), place: usize, (size, pad): (i32, i32), scale: f32, hidden: bool) -> Result<()> {
		let whole = Rect::new(0, 0, size + 2 * pad, size + 2 * pad);
		self.draw(surface, at, whole, true, || self.flying(Rect::new(pad, pad, size, size), place, scale, hidden))
	}

	/// 阴影和 WPF 版的一样大：模糊 12、往下 4、不透明度 0.45。图标飞得快，用错开几像素的剪影叠出来就够了，不为它加载模糊特效。
	fn flying(&self, area: Rect, place: usize, scale: f32, hidden: bool) -> Result<()> {
		const RINGS: i32 = 3;
		/// 全部叠在一起的地方有多黑。
		const DARKNESS: f32 = 0.45;
		let Some(icons) = self.sheets.get(&area.width()) else {
			return Ok(());
		};
		let (shape, from) = if hidden { self.smears.borrow_mut().blob(&self.context, icons.tints[place])? } else { (icons.bitmap.clone(), float(tile(place, ICON_COLUMNS, area.width()))) };
		let (step, spread) = ((8.0 * scale / RINGS as f32).round().max(1.0) as i32, 4.0 * scale);
		let weight = |x: i32, y: i32| (-((x * x + y * y) as f32) / (2.0 * spread * spread)).exp();
		let spots: Vec<(i32, i32, f32)> = (-RINGS..=RINGS).flat_map(|y| (-RINGS..=RINGS).map(move |x| (x * step, y * step))).map(|(x, y)| (x, y, weight(x, y))).collect();
		let total: f32 = spots.iter().map(|s| s.2).sum();
		let down = (4.0 * scale).round() as i32;
		unsafe {
			self.tint.SetOpacity(1.0);
			self.context.SetAntialiasMode(D2D1_ANTIALIAS_MODE_ALIASED);
			for (x, y, weight) in spots {
				// 一层盖一层，全部叠完正好是这么黑。
				self.tint.SetColor(&D2D1_COLOR_F { r: 0.0, g: 0.0, b: 0.0, a: 1.0 - (1.0 - DARKNESS).powf(weight / total) });
				self.context.FillOpacityMask(&shape, &self.tint, Some(&float(area.offset(x, y + down))), Some(&from));
			}
			self.context.SetAntialiasMode(D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);
		}
		self.image(area, area.width(), place, 1.0, hidden)
	}

	/// 散放图标拖着走的样子，左上角是能点中的范围的左上角。`count` 是一共拖着几个。
	pub fn paint_loose_dragged(&self, surface: &IDXGISurface, look: &LooseLook, item: &Item, count: usize, mask: &Mask) -> Result<()> {
		let face = look.face(self.lines(&item.name, look));
		let f = self.formats(look.scale);
		self.dip(Pen::plain(look.scale));
		self.draw(surface, (0, 0), face, true, || {
			if let Some(place) = item.icon {
				self.image(look.picture(), look.icon, place, opacity(item), mask.icons)?;
			}
			self.words(f, &item.name, &f.loose, look.label(), 1.0, mask.blurred_name())?;
			self.badge(f, face, look.picture(), count)
		})
	}

	/// 分区里的图标拖着走的样子，左上角是能点中的范围的左上角。
	pub fn paint_fence_dragged(&self, surface: &IDXGISurface, frame: &Frame, cell: Rect, item: &Item, count: usize, mask: &Mask) -> Result<()> {
		let face = frame.face(cell);
		let f = self.formats(frame.metrics.scale);
		self.dip(Pen::plain(f.scale));
		let plain = Item { selected: false, aimed: false, editing: false, mark: None, ..item.clone() };
		self.draw(surface, (0, 0), face, true, || {
			self.item(f, frame, cell, &plain, &Skin::DEMO, false, None, mask)?;
			self.badge(f, face, frame.picture(cell), count)
		})
	}

	/// 拖着好几个时，在图标右上角标出数量，不超出 `room`。
	fn badge(&self, f: &Formats, room: Rect, picture: Rect, count: usize) -> Result<()> {
		if count < 2 {
			return Ok(());
		}
		let text: Vec<u16> = count.to_string().encode_utf16().collect();
		unsafe {
			let format = self.write.CreateTextFormat(w!("Segoe UI"), None, DWRITE_FONT_WEIGHT_SEMI_BOLD, DWRITE_FONT_STYLE_NORMAL, DWRITE_FONT_STRETCH_NORMAL, 11.0 * f.scale, w!("zh-CN"))?;
			format.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_CENTER)?;
			format.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER)?;
			let mut size = DWRITE_TEXT_METRICS::default();
			self.write.CreateTextLayout(&text, &format, 1000.0, 1000.0)?.GetMetrics(&mut size)?;
			let height = f.px(18.0);
			let width = height.max(size.width.ceil() as i32 + f.px(10.0));
			let left = (picture.right - width / 2).clamp(room.left, (room.right - width).max(room.left));
			let top = (picture.top - height / 2).clamp(room.top, (room.bottom - height).max(room.top));
			let area = Rect::new(left, top, width, height);
			self.shade(&Shade { area, radius: height as f32 / 2.0, fill: ([0.0, 120.0 / 255.0, 212.0 / 255.0], 1.0), edge: None });
			let layout = self.write.CreateTextLayout(&text, &format, width as f32, height as f32)?;
			self.white.SetOpacity(1.0);
			self.context.DrawTextLayout(Vector2 { x: left as f32, y: top as f32 }, &layout, &self.white, D2D1_DRAW_TEXT_OPTIONS_NONE);
		}
		Ok(())
	}

	/// 画散放图标里落在 `clip` 中的那些，坐标是屏幕像素，`clip` 的左上角落在表面的 `at`。
	pub fn paint_loose(&self, surface: &IDXGISurface, at: (i32, i32), clip: Rect, clear: bool, layer: &Layer) -> Result<()> {
		let look = layer.look();
		let f = self.formats(look.scale);
		self.dip(Pen::plain(look.scale));
		self.draw(surface, at, clip, clear, || {
			let open = layer.open().map(|o| o.0);
			let order = (0..layer.icons().len()).filter(|&i| Some(i) != open).chain(open);
			for (i, icon) in order.map(|i| (i, &layer.icons()[i])).filter(|(_, icon)| !icon.item.away && icon.painted().intersect(clip).is_some()) {
				self.mark(icon.bounds, look.scale, &icon.item);
				let shade = match (icon.item.selected || icon.item.aimed, layer.hover() == Some(i)) {
					(true, _) => Some(([156.0 / 255.0, 203.0 / 255.0, 245.0 / 255.0], 0.353, [180.0 / 255.0, 220.0 / 255.0, 1.0], 0.6)),
					(false, true) => Some((WHITE, 0.18, WHITE, 0.25)),
					(false, false) => None,
				};
				if let Some((fill, opacity, edge, edge_opacity)) = shade {
					self.shade(&Shade { area: icon.bounds, radius: 5.0 * look.scale, fill: (fill, opacity), edge: Some((edge, edge_opacity)) });
				}
				let mask = layer.mask().item(layer.hover() == Some(i), icon.item.editing);
				if let Some(place) = icon.item.icon {
					self.image(look.picture().offset(icon.cell.x, icon.cell.y), look.icon, place, opacity(&icon.item), mask.icons)?;
				}
				if !icon.item.editing {
					let label = layer.open().filter(|o| o.0 == i).map_or_else(|| look.label(), |o| look.open_label(o.1));
					self.words(f, &icon.item.name, &f.loose, label.offset(icon.cell.x, icon.cell.y), 1.0, mask.blurred_name())?;
				}
			}
			Ok(())
		})
	}

	/// 散放图标的名称排成几行。
	pub fn lines(&self, name: &str, look: &LooseLook) -> u32 {
		let (room, f) = (look.label(), self.formats(look.scale));
		self.measure(name, &f.loose, room.width(), room.height()).lineCount.max(1)
	}

	/// 散放图标的完整名称排成几行。
	pub fn open_lines(&self, name: &str, look: &LooseLook) -> u32 {
		self.measure(name, &self.formats(look.scale).loose, look.label().width(), i32::MAX / 2).lineCount.max(1)
	}

	/// 分区里图标的名称在 `width` 宽的地方排成几行。
	pub fn fence_lines(&self, name: &str, scale: f32, width: i32) -> u32 {
		self.measure(name, &self.formats(scale).name, width, i32::MAX / 2).lineCount.max(1)
	}

	/// 一个名称在 `width` 宽的地方排出来有多大。没有给宽度就是排成一行。`loose` 是散放在桌面上的。
	pub fn name_size(&self, name: &str, loose: bool, scale: f32, width: Option<i32>) -> (i32, i32) {
		let f = self.formats(scale);
		let size = self.measure(name, if loose { &f.loose } else if width.is_some() { &f.name } else { &f.row }, width.unwrap_or(i32::MAX / 2), i32::MAX / 2);
		(size.width.ceil() as i32, size.height.ceil() as i32)
	}

	/// 没有合并的标题前面，文件夹图标、锁和密码锁按钮占掉多长。合并以后它们在各自的标签上。
	pub fn lead(&self, frame: &Frame, tab: &Tab, locked: bool, tabs: usize) -> i32 {
		if tabs == 1 { self.lead_parts(self.formats(frame.metrics.scale), frame, tab, locked).length } else { 0 }
	}

	/// 没有合并的标题前面的小图标，沿着标题栏排，竖放时也是正的。
	fn lead_parts(&self, f: &Formats, frame: &Frame, tab: &Tab, pinned: bool) -> Lead {
		let mut length = 0;
		let mut slot = |shown: bool, size: i32, back: i32, gap: i32| {
			shown.then(|| {
				let r = frame.title_room(length, false);
				length += size - back + gap;
				if frame.vertical() { Rect::new((r.left + r.right - size) / 2, r.top - back, size, size) } else { Rect::new(r.left - back, (r.top + r.bottom - size) / 2, size, size) }
			})
		};
		let folder = slot(tab.group.folder.is_some(), f.px(16.0), 0, f.px(6.0));
		let pinned = slot(pinned, f.px(12.0), 0, f.px(6.0));
		let back = f.px(LOCK_BACK.0);
		let lock = slot(tab.guarded, f.px(LOCK_SIDE), back, back);
		Lead { folder, pinned, lock, length }
	}

	/// 没有合并的标题的文字占哪里。
	pub fn title_face(&self, frame: &Frame, tab: &Tab, pinned: bool) -> Rect {
		let f = self.formats(frame.metrics.scale);
		let room = frame.title_room(self.lead_parts(f, frame, tab, pinned).length, true);
		if frame.vertical() {
			let height = self.measure(&upright(&tab.group.title), &f.upright, room.width(), i32::MAX / 2).height.ceil() as i32;
			return Rect { bottom: (room.top + height).min(room.bottom), ..room };
		}
		let width = self.measure(&tab.group.title, &f.title, i32::MAX / 2, room.height()).width.ceil() as i32;
		Rect { right: (room.left + width).min(room.right), ..room }
	}

	/// 各个标签的密码锁按钮在哪里，没有合并时是标题前面的那一个。
	pub fn locks(&self, frame: &Frame, tabs: &[Tab], strips: &[Rect], pinned: bool) -> Vec<Option<Rect>> {
		let f = self.formats(frame.metrics.scale);
		if let [only] = tabs {
			return vec![self.lead_parts(f, frame, only, pinned).lock];
		}
		tabs.iter().zip(strips).map(|(tab, &area)| if tab.guarded { self.tab_parts(f, frame, tab, area).lock } else { None }).collect()
	}

	/// 把子文件夹的路径排在标题的位置。放不下时从左边起收起前面几级，换成省略号，再放不下就截断当前这一级。
	pub fn crumbs(&self, frame: &Frame, tab: &Tab, before: i32) -> Vec<Crumb> {
		let f = self.formats(frame.metrics.scale);
		let (levels, room) = (tab.levels(), frame.title_room(before, true));
		if levels.is_empty() || frame.vertical() {
			return Vec::new();
		}
		// 第一段的文字和标题对齐，留白往左边伸。
		let (left, height) = (room.left - f.px(CRUMB_PAD), f.px(22.0));
		let long = |text: &str| self.measure(text, &f.title, i32::MAX / 2, height).widthIncludingTrailingWhitespace.ceil() as i32;
		let (separator, ellipsis) = (long("›"), long("… › "));
		let widths: Vec<i32> = levels.iter().map(|l| long(&l.0) + 2 * f.px(CRUMB_PAD)).collect();
		let total = |first: usize| widths[first..].iter().sum::<i32>() + separator * (widths.len() - 1 - first) as i32 + if first > 0 { ellipsis } else { 0 };
		let last = levels.len() - 1;
		let first = (0..last).find(|&n| total(n) <= room.right - left).unwrap_or(last);
		let mut crumbs = Vec::new();
		let mut at = left;
		let mut place = |text: String, width: i32, to: Option<PathBuf>| {
			let end = (at + width).min(room.right);
			crumbs.push(Crumb { text, area: Rect { left: at.min(end), top: (room.top + room.bottom - height) / 2, right: end, bottom: (room.top + room.bottom + height) / 2 }, to });
			at = end;
		};
		if first > 0 {
			place("… › ".to_owned(), ellipsis, None);
		}
		for (index, (name, path)) in levels.into_iter().enumerate().skip(first) {
			if index > first {
				place("›".to_owned(), separator, None);
			}
			place(name, widths[index], (index < last).then_some(path));
		}
		crumbs
	}

	/// 一个标签要多长，含标签后面的空隙。
	pub fn tab_length(&self, frame: &Frame, tab: &Tab) -> i32 {
		let f = self.formats(frame.metrics.scale);
		let px = |dip: f32| f.px(dip);
		let icon = if tab.group.folder.is_some() { px(16.0) + px(5.0) } else { 0 } + if tab.guarded { px(LOCK_SIDE) } else { 0 };
		let title = if frame.vertical() {
			let size = self.measure(&upright(&tab.group.title), &f.upright, px(30.0), i32::MAX / 2);
			px(12.0) + size.height.ceil() as i32
		} else {
			let size = self.measure(&tab.group.title, &f.tab, i32::MAX / 2, px(30.0));
			px(16.0) + size.width.ceil() as i32
		};
		icon + title + px(4.0)
	}

	fn measure(&self, text: &str, format: &IDWriteTextFormat, width: i32, height: i32) -> DWRITE_TEXT_METRICS {
		let text: Vec<u16> = text.encode_utf16().collect();
		let mut metrics = DWRITE_TEXT_METRICS::default();
		// 量不出来就当没有字。
		let _ = unsafe { self.write.CreateTextLayout(&text, format, width as f32, height as f32).and_then(|layout| layout.GetMetrics(&mut metrics)) };
		metrics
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

	/// 图标，`hidden` 为真时换成它主色的色团。
	fn image(&self, area: Rect, size: i32, place: usize, opacity: f32, hidden: bool) -> Result<()> {
		if !hidden {
			self.picture_at(area, size, place, opacity);
			return Ok(());
		}
		let (blob, from) = self.smears.borrow_mut().blob(&self.context, self.icon_tint(size, place))?;
		unsafe { self.context.DrawBitmap(&blob, Some(&float(area)), opacity, D2D1_INTERPOLATION_MODE_LINEAR, Some(&from), None) };
		Ok(())
	}

	/// 系统的文件夹图标，还没取到时空着。
	fn folder(&self, area: Rect, opacity: f32) {
		if let Some(&place) = self.folders.get(&area.width()) {
			self.picture_at(area, area.width(), place, opacity);
		}
	}

	/// 边长是 `size` 的第 `place` 个图标画在 `area` 里。
	fn picture_at(&self, area: Rect, size: i32, place: usize, opacity: f32) {
		if let Some(icons) = self.sheets.get(&size) {
			// 位置都是整像素，平时不缩放，不会发虚。预览大小和分区窄得放不下时才缩放。
			let mode = if area.width() == size { D2D1_INTERPOLATION_MODE_NEAREST_NEIGHBOR } else { D2D1_INTERPOLATION_MODE_HIGH_QUALITY_CUBIC };
			let (to, from) = (float(area), float(tile(place, ICON_COLUMNS, size)));
			unsafe { self.context.DrawBitmap(&icons.bitmap, Some(&to), opacity, mode, Some(&from), None) };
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
			self.wipe();
		}
	}

	/// 标签条。当前标签有底色，鼠标停着的标签有浅一些的底色，玻璃样式还有边。
	fn tabs(&self, f: &Formats, content: &Content) -> Result<()> {
		let frame = &content.frame;
		let skin = &content.tabs[content.active].skin;
		let wash = &skin.wash;
		for (i, (tab, &area)) in content.tabs.iter().zip(content.strips).enumerate() {
			let face = frame.tab_face(area);
			let radius = (if wash.sheen.is_some() { 12.0 } else { 5.0 } * f.scale).min(face.width().min(face.height()) as f32 / 2.0);
			let (active, hover, target) = (i == content.active, matches!(content.hover, Some(Spot::Tab(at) | Spot::Lock(at)) if at == i), content.highlight == Some(Highlight::Tab(i)));
			if active {
				// 玻璃里已经有一块鼓起来的胶囊，隐私模式开着时没有。
				if !skin.capsule || tab.mask.on {
					self.block(face, radius, wash.selected);
				}
			} else if hover {
				self.block(face, radius, wash.tab);
				if wash.sheen.is_some() {
					self.outline(face, radius, wash.edge * 0.32);
				}
			}
			if target {
				self.outline(face, radius, wash.edge);
			}
			let opacity = if active { 1.0 } else { 0.6 };
			let parts = self.tab_parts(f, frame, tab, area);
			if let Some(area) = parts.folder {
				self.folder(area, opacity);
			}
			if let Some(area) = parts.lock {
				self.button(f, area, if tab.sealed { LOCK } else { UNLOCKED }, content.hover == Some(Spot::Lock(i)), opacity, wash)?;
			}
			let level = tab.mask.blurred_title(hover);
			if frame.vertical() {
				self.upright(f, &tab.group.title, parts.title, opacity, level)?;
			} else {
				// 前面没有东西、占满整条时，标题在中间。
				let alone = frame.style.fill && tab.group.folder.is_none() && !tab.guarded;
				self.words(f, &tab.group.title, if alone { &f.tab } else { &f.title }, parts.title, opacity, level)?;
			}
		}
		self.tab_scores(content)
	}

	/// 标签里从头到尾依次是文件夹图标、密码锁按钮和标题。放不下的不画。
	fn tab_parts(&self, f: &Formats, frame: &Frame, tab: &Tab, area: Rect) -> Parts {
		let (face, px) = (frame.tab_face(area), |dip: f32| f.px(dip));
		let (icon, side, back) = (px(16.0), px(LOCK_SIDE), px(LOCK_BACK.1));
		let folder = tab.group.folder.is_some();
		let first = if folder { icon + px(5.0) } else { 0 };
		let before = first + if tab.guarded { side } else { 0 };
		if frame.vertical() {
			let inset = px(6.0).min(face.height() / 4);
			let mut room = Rect { top: face.top + inset, bottom: face.bottom - inset, ..face };
			if frame.style.fill {
				let title = self.measure(&upright(&tab.group.title), &f.upright, room.width(), i32::MAX / 2).height.ceil() as i32;
				room.top += ((room.height() - before - title) / 2).max(0);
			}
			let middle = |size: i32| (room.left + room.right - size) / 2;
			return Parts {
				folder: (folder && room.height() >= icon).then(|| Rect::new(middle(icon), room.top, icon, icon)),
				lock: (tab.guarded && room.height() >= before).then(|| Rect::new(middle(side), room.top + first - back, side, side)),
				title: Rect { top: room.top + before, ..room },
			};
		}
		let inset = px(8.0).min(face.width() / 4);
		let mut room = Rect { left: face.left + inset, right: face.right - inset, ..face };
		if before > 0 && frame.style.fill {
			let title = self.measure(&tab.group.title, &f.tab, i32::MAX / 2, room.height()).width.ceil() as i32;
			let wanted = (before + title).min(room.width());
			let left = (room.left + room.right - wanted) / 2;
			room = Rect { left, right: left + wanted, ..room };
		}
		let middle = |size: i32| (room.top + room.bottom - size) / 2;
		Parts {
			folder: (folder && room.width() >= icon).then(|| Rect::new(room.left, middle(icon), icon, icon)),
			lock: (tab.guarded && room.width() >= before).then(|| Rect::new(room.left + first - back, middle(side), side, side)),
			title: Rect { left: (room.left + before).min(room.right), ..room },
		}
	}

	/// 标签之间的小节线，和标签条空出来的地方的谱线。标签占满整条时没有空地方。
	fn tab_scores(&self, content: &Content) -> Result<()> {
		let (frame, strips, staff) = (&content.frame, content.strips, content.tabs[content.active].skin.staff);
		let (inner, scale, vertical) = (frame.bar_inner(), frame.metrics.scale, frame.vertical());
		let double = if vertical { inner.left + inner.right } else { inner.top + inner.bottom };
		let ends = |r: &Rect| if vertical { (r.top, r.bottom) } else { (r.left, r.right) };
		if staff.tabs {
			for strip in &strips[..strips.len().saturating_sub(1)] {
				let bar = Score::between_tabs(ends(strip).1 as f32, double as f32 / 2.0, scale);
				self.score(&if vertical { bar.upright(double) } else { bar }, score::title_tones(self.pale()), NOTE_CORNER, None)?;
			}
		}
		let Some((first, last)) = strips.first().zip(strips.last()).filter(|_| staff.title && !frame.tabs_shared(strips)) else {
			return Ok(());
		};
		let px = |dip: f32| (dip * scale).round() as i32;
		let room = ends(&frame.title_room(0, content.buttons > 0.0));
		// 标题从 10 起，标签条从 4 起，谱线再往里 4。
		let (from, to) = if frame.style.right { (room.0 - px(2.0), ends(first).0 - px(8.0)) } else { (ends(last).1 + px(4.0), room.1 - px(score::TITLE_END)) };
		self.title_score(content, from, to)
	}

	/// 一个图标：底色、图、名称。
	/// `open` 有值时名称完整地排成这么多行。
	#[allow(clippy::too_many_arguments)]
	fn item(&self, f: &Formats, frame: &Frame, cell: Rect, item: &Item, skin: &Skin, hover: bool, open: Option<u32>, mask: &Mask) -> Result<()> {
		if item.away {
			return Ok(());
		}
		self.mark(frame.face(cell), f.scale, item);
		let lit = item.selected || item.aimed;
		if lit || hover {
			let (glossy, wash) = (skin.wash.sheen.is_some(), &skin.wash);
			let area = open.map_or_else(|| frame.face(cell), |lines| frame.open_face(cell, lines));
			let radius = if glossy && lit { 10.0 } else { 5.0 } * f.scale;
			self.block(area, radius, if lit { wash.selected } else { wash.hover });
			if item.aimed || glossy && lit {
				self.outline(area, radius, wash.edge);
			}
		}
		let mask = mask.item(hover, item.editing);
		let level = mask.blurred_name();
		if let Some(icon) = item.icon {
			self.image(frame.picture(cell), frame.icon(), icon, opacity(item), mask.icons)?;
		}
		let name = open.map_or_else(|| frame.name(cell), |lines| frame.open_name(cell, lines));
		if frame.style.view == FenceView::Icons {
			return if frame.style.names && !item.editing { self.words(f, &item.name, &f.name, name, 1.0, level) } else { Ok(()) };
		}
		if !item.editing {
			self.words(f, &item.name, if open.is_some_and(|lines| lines > 1) { &f.open } else { &f.row }, name, 1.0, level)?;
		}
		if frame.style.view == FenceView::Details {
			let inset = f.px(4.0);
			let [_, columns @ ..] = frame.columns(cell.width());
			for (i, ((from, to), value)) in columns.into_iter().zip(item.details()).enumerate() {
				let room = Rect { left: cell.left + from + 3 * inset, right: cell.left + to - inset, ..name };
				if to > from && room.width() > 0 {
					self.words(f, &value, if i == 2 { &f.size } else { &f.row }, room, 0.75, level)?;
				}
			}
		}
		Ok(())
	}

	/// 用户标的高亮，铺在悬停和选中的底色下面。
	fn mark(&self, area: Rect, scale: f32, item: &Item) {
		if let Some(color) = item.mark.filter(|_| item.veil < 1.0) {
			self.shade(&Shade { area, radius: 5.0 * scale, fill: (color, 0.45 * (1.0 - item.veil)), edge: None });
		}
	}

	/// 装得下几列几行。两个方向都刚好装满时整个变蓝，只有一个方向刚好时那个数字变蓝。
	fn hint(&self, f: &Formats, frame: &Frame, hint: Hint) -> Result<()> {
		const BLUE: D2D1_COLOR_F = D2D1_COLOR_F { r: 0.231, g: 0.51, b: 0.965, a: 0.9 };
		const PALE: D2D1_COLOR_F = D2D1_COLOR_F { r: 0.376, g: 0.647, b: 0.98, a: 1.0 };
		const DARK: D2D1_COLOR_F = D2D1_COLOR_F { r: 0.0, g: 0.0, b: 0.0, a: 0.7 };
		let full = hint.rows.1 && hint.columns.is_none_or(|c| c.1);
		let blue = |on: bool| if on && !full { PALE } else { D2D1_COLOR_F { r: 1.0, g: 1.0, b: 1.0, a: 1.0 } };
		let parts = match hint.columns {
			Some((columns, fits)) => vec![(columns.to_string(), blue(fits)), (" × ".to_owned(), blue(false)), (hint.rows.0.to_string(), blue(hint.rows.1))],
			None => vec![(text::rows(hint.rows.0), blue(hint.rows.1))],
		};
		// 量字宽时末尾的空格不算，整句一起量。
		let whole: String = parts.iter().map(|p| p.0.as_str()).collect();
		let size = self.measure(&whole, &f.big, i32::MAX / 2, i32::MAX / 2);
		let (width, height) = (size.width.ceil() as i32, size.height.ceil() as i32);
		let at = Point { x: (frame.size.0 - width) / 2, y: (frame.size.1 - height) / 2 };
		let back = Rect::new(at.x - f.px(14.0), at.y - f.px(4.0), width + 2 * f.px(14.0), height + 2 * f.px(4.0));
		let text: Vec<u16> = whole.encode_utf16().collect();
		unsafe {
			let brush = self.context.CreateSolidColorBrush(if full { &BLUE } else { &DARK }, None)?;
			let radius = 6.0 * f.scale;
			self.context.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: float(back), radiusX: radius, radiusY: radius }, &brush);
			let layout = self.write.CreateTextLayout(&text, &f.big, i32::MAX as f32 / 2.0, height as f32)?;
			let mut start = 0;
			for (part, color) in &parts {
				let length = part.encode_utf16().count() as u32;
				let ink = self.context.CreateSolidColorBrush(color, None)?;
				layout.SetDrawingEffect(&ink, DWRITE_TEXT_RANGE { startPosition: start, length })?;
				start += length;
			}
			self.context.DrawTextLayout(Vector2 { x: at.x as f32, y: at.y as f32 }, &layout, &self.white, D2D1_DRAW_TEXT_OPTIONS_NONE);
		}
		Ok(())
	}

	/// 图标字体里的一个字。
	fn glyph(&self, f: &Formats, glyph: char, area: Rect, opacity: f32) -> Result<()> {
		self.text(glyph.encode_utf8(&mut [0; 4]), &f.glyph, area, opacity)
	}

	/// 竖排的字，超出 `room` 的不画。
	fn upright(&self, f: &Formats, title: &str, room: Rect, opacity: f32, level: Option<u8>) -> Result<()> {
		if room.is_empty() {
			return Ok(());
		}
		unsafe { self.context.PushAxisAlignedClip(&float(room), D2D1_ANTIALIAS_MODE_ALIASED) };
		let painted = self.words(f, &upright(title), &f.upright, room, opacity, level);
		unsafe { self.context.PopAxisAlignedClip() };
		painted
	}

	fn outline(&self, area: Rect, radius: f32, opacity: f32) {
		// 线宽一像素，往里收半个像素才落在整像素上。
		let r = float(area);
		let rect = D2D_RECT_F { left: r.left + 0.5, top: r.top + 0.5, right: r.right - 0.5, bottom: r.bottom - 0.5 };
		let brush = self.wash(area, opacity);
		unsafe { self.context.DrawRoundedRectangle(&D2D1_ROUNDED_RECT { rect, radiusX: radius, radiusY: radius }, &brush, 1.0, None) };
	}

	/// 蓝色的圆角块。
	fn sign(&self, area: Rect, radius: f32, opacity: f32) {
		self.shade(&Shade { area, radius, fill: ([0.376, 0.647, 0.98], opacity), edge: None });
	}

	/// 纯色的直角块。
	fn fill(&self, area: Rect, [r, g, b]: [f32; 3], opacity: f32) {
		unsafe {
			self.tint.SetColor(&D2D1_COLOR_F { r, g, b, a: 1.0 });
			self.tint.SetOpacity(opacity);
			self.context.FillRectangle(&float(area), &self.tint);
			self.wipe();
		}
	}

	/// 半透明的圆角块，深色背景上是白的，浅色背景上是黑的。
	fn block(&self, area: Rect, radius: f32, opacity: f32) {
		let brush = self.wash(area, opacity);
		unsafe { self.context.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: float(area), radiusX: radius, radiusY: radius }, &brush) };
	}

	/// 铺在 `area` 上的底色。玻璃样式的斜着有一道反光，建不出来就用纯色。
	fn wash(&self, area: Rect, opacity: f32) -> ID2D1Brush {
		let pen = self.pen.get();
		let plain = || {
			unsafe { self.tint.SetOpacity(opacity) };
			self.tint.cast().expect("纯色画刷也是画刷")
		};
		let Some(strength) = pen.sheen else {
			return plain();
		};
		let mut kept = self.sheen.borrow_mut();
		if kept.as_ref().is_none_or(|s| s.strength != strength || s.tone != pen.tone) {
			*kept = self.make_sheen(strength, pen.tone).ok();
		}
		let Some(sheen) = kept.as_ref() else {
			return plain();
		};
		// 渐变的方向按图形的宽高拉伸，和 WPF 的相对坐标一样。
		let to = Matrix3x2 { m11: area.width() as f32, m12: 0.0, m21: 0.0, m22: area.height() as f32, m31: area.left as f32, m32: area.top as f32 };
		unsafe {
			sheen.brush.SetTransform(&to);
			sheen.brush.SetOpacity((opacity * sheen.most).min(1.0));
		}
		sheen.brush.cast().expect("渐变画刷也是画刷")
	}

	fn make_sheen(&self, strength: f32, tone: [f32; 3]) -> Result<Sheen> {
		let stops = sheen(strength);
		let most = stops.iter().map(|s| s.1).fold(0.0, f32::max);
		let stops = stops.map(|(position, factor)| D2D1_GRADIENT_STOP { position, color: D2D1_COLOR_F { r: tone[0], g: tone[1], b: tone[2], a: factor / most } });
		let line = D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES { startPoint: Vector2 { x: 0.2, y: 0.0 }, endPoint: Vector2 { x: 0.65, y: 1.0 } };
		Ok(Sheen { strength, tone, most, brush: self.gradient(&stops, &line)? })
	}

	fn gradient(&self, stops: &[D2D1_GRADIENT_STOP], line: &D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES) -> Result<ID2D1LinearGradientBrush> {
		unsafe {
			let stops = self.context.CreateGradientStopCollection(stops, D2D1_COLOR_SPACE_SRGB, D2D1_COLOR_SPACE_SRGB, D2D1_BUFFER_PRECISION_8BPC_UNORM, D2D1_EXTEND_MODE_CLAMP, D2D1_COLOR_INTERPOLATION_MODE_PREMULTIPLIED)?;
			self.context.CreateLinearGradientBrush(line, Some(&D2D1_BRUSH_PROPERTIES { opacity: 1.0, transform: Matrix3x2::identity() }), &stops)
		}
	}

	/// 白底上的黑字。
	fn ink(&self, text: &str, format: &IDWriteTextFormat, room: Rect) -> Result<()> {
		let text: Vec<u16> = text.encode_utf16().collect();
		unsafe {
			let layout = self.write.CreateTextLayout(&text, format, room.width().max(0) as f32, room.height().max(0) as f32)?;
			self.tint.SetOpacity(1.0);
			self.tint.SetColor(&D2D1_COLOR_F { r: INK[0], g: INK[1], b: INK[2], a: 1.0 });
			self.context.DrawTextLayout(Vector2 { x: room.left as f32, y: room.top as f32 }, &layout, &self.tint, D2D1_DRAW_TEXT_OPTIONS_CLIP);
			self.wipe();
		}
		Ok(())
	}

	/// 可能要打码的文字。`level` 是模糊到什么程度，空的照常画。打码的没有影子。
	fn words(&self, f: &Formats, text: &str, format: &IDWriteTextFormat, room: Rect, opacity: f32, level: Option<u8>) -> Result<()> {
		let Some(level) = level else {
			return self.text(text, format, room, opacity);
		};
		let wide: Vec<u16> = text.encode_utf16().collect();
		unsafe {
			let layout = self.write.CreateTextLayout(&wide, format, room.width() as f32, room.height() as f32)?;
			let mut m = DWRITE_TEXT_METRICS::default();
			layout.GetMetrics(&mut m)?;
			// 图标下面的名称占着整格的宽度，其余的只有文字那么宽。
			let whole = format.GetTextAlignment() == DWRITE_TEXT_ALIGNMENT_CENTER && format.GetWordWrapping() == DWRITE_WORD_WRAPPING_WRAP;
			let (left, width) = if whole { (0.0, room.width() as f32) } else { (m.left, m.width.min(room.width() as f32)) };
			let area = D2D_RECT_F { left, top: m.top, right: left + width, bottom: m.top + m.height.min(room.height() as f32) };
			let line = Line { text, layout: &layout, format: format.as_raw() as usize, room: (room.width(), room.height()), area, ink: self.pen.get().ink, level, scale: f.scale };
			self.smears.borrow_mut().words(&self.context, &line, Vector2 { x: room.left as f32, y: room.top as f32 }, opacity)
		}
	}

	/// 文字，深色背景上还有一圈影子，浅色壁纸上也看得清。
	///
	/// 影子和资源管理器的差不多：模糊以后往右下偏一点。用错开几个像素的几遍黑字叠出来，不为它加载模糊特效。
	fn text(&self, text: &str, format: &IDWriteTextFormat, room: Rect, opacity: f32) -> Result<()> {
		let text: Vec<u16> = text.encode_utf16().collect();
		unsafe {
			let layout = self.write.CreateTextLayout(&text, format, room.width() as f32, room.height() as f32)?;
			let at = Vector2 { x: room.left as f32, y: room.top as f32 };
			let pen = self.pen.get();
			if pen.shadow {
				let (down, wide) = ((pen.spread * 2.0 / 3.0).round().max(1.0), pen.spread.round().max(1.0));
				for (x, y, dark) in [(-wide, 0.0, 0.16), (wide, 0.0, 0.16), (0.0, -wide, 0.16), (0.0, wide, 0.16), (0.0, 0.0, 0.34)] {
					self.black.SetOpacity(opacity * dark);
					self.context.DrawTextLayout(Vector2 { x: at.x + down + x, y: at.y + down + y }, &layout, &self.black, D2D1_DRAW_TEXT_OPTIONS_NONE);
				}
			}
			self.white.SetOpacity(opacity);
			self.context.DrawTextLayout(at, &layout, &self.white, D2D1_DRAW_TEXT_OPTIONS_NONE);
		}
		Ok(())
	}
}

/// 剪切了的、有隐藏属性的图标和资源管理器里一样变淡。
const fn opacity(item: &Item) -> f32 {
	if item.dim || item.faint { 0.4 } else { 1.0 }
}

/// 标题比名称大一号，最大 16。
fn title_size(size: f32) -> f32 {
	(size + 1.0).min(16.0)
}

/// 桌面上的名称一行有多高，DIP。资源管理器按字号定，不看字体。
fn loose_line(size: f32) -> f32 {
	(size * 4.0 / 3.0).round()
}

/// 系统里的一种字体，没有时为空。
fn font_named(write: &IDWriteFactory, family: &str) -> Option<IDWriteFont> {
	let mut fonts = None;
	let (mut index, mut exists) = (0, BOOL::default());
	unsafe {
		write.GetSystemFontCollection(&mut fonts, false).ok()?;
		let fonts = fonts?;
		fonts.FindFamilyName(&HSTRING::from(family), &mut index, &mut exists).ok()?;
		let family = exists.as_bool().then(|| fonts.GetFontFamily(index).ok())??;
		family.GetFirstMatchingFont(DWRITE_FONT_WEIGHT_NORMAL, DWRITE_FONT_STRETCH_NORMAL, DWRITE_FONT_STYLE_NORMAL).ok()
	}
}

/// 字体设计时定的一行有多高，以及其中基线以上占多少，都按字号的倍数算。没有这种字体时按微软雅黑算。
fn design(write: &IDWriteFactory, family: &str) -> (f32, f32) {
	let measure = || {
		let mut m = DWRITE_FONT_METRICS::default();
		unsafe { font_named(write, family)?.GetMetrics(&mut m) };
		let em = f32::from(m.designUnitsPerEm);
		let line = (f32::from(m.ascent) + f32::from(m.descent) + f32::from(m.lineGap)) / em;
		(line > 0.0).then(|| (line, f32::from(m.ascent) / em))
	};
	measure().unwrap_or((1.27, 1.016))
}

/// 基线以上占一行的多少。
fn rise(write: &IDWriteFactory, family: &str) -> f32 {
	let (line, ascent) = design(write, family);
	ascent / line
}

/// 列表里名称离顶端多远，DIP。
fn drop_of(write: &IDWriteFactory, face: &Face) -> f32 {
	((20.0 - design(write, &face.family).0 * face.size) / 2.0).round_ties_even().max(0.0)
}

/// 分区里的名称一行有多高，基线在哪里，都是像素。
///
/// 按 GDI 的整像素度量，WPF 版的文字就是这么排的，行高差一点格子就对不上。
fn line_of(write: &IDWriteFactory, face: &Face, scale: f32) -> (i32, f32) {
	let measure = || {
		let mut m = DWRITE_FONT_METRICS::default();
		unsafe { font_named(write, &face.family)?.CreateFontFace().ok()?.GetGdiCompatibleMetrics(face.size, scale, None, &mut m).ok()? };
		let px = |units: f32| units * face.size * scale / f32::from(m.designUnitsPerEm);
		let line = px(f32::from(m.ascent) + f32::from(m.descent) + f32::from(m.lineGap)).round();
		(line >= 1.0).then(|| (line as i32, px(f32::from(m.ascent)).round()))
	};
	measure().unwrap_or_else(|| {
		let line = (face.size * scale * 1.32).ceil();
		(line as i32, (line * 0.8).round())
	})
}

/// 竖排的标题每个字单独一行，去掉空格，路径的分隔符换成圆点。
fn upright(title: &str) -> String {
	let mut rows = String::new();
	for c in title.chars().map(|c| if c == '›' { '·' } else { c }).filter(|c| !c.is_whitespace()) {
		// 组合记号和前一个字在一起。
		let joined = matches!(c, '\u{300}'..='\u{36F}' | '\u{200D}' | '\u{FE00}'..='\u{FE0F}' | '\u{1F3FB}'..='\u{1F3FF}') || rows.ends_with('\u{200D}');
		if !rows.is_empty() && !joined {
			rows.push('\n');
		}
		rows.push(c);
	}
	rows
}

/// Windows 10 没有新的图标字体。
fn glyph_family(write: &IDWriteFactory) -> PCWSTR {
	let (new, old) = (w!("Segoe Fluent Icons"), w!("Segoe MDL2 Assets"));
	let mut fonts = None;
	let (mut index, mut exists) = (0, BOOL::default());
	let found = unsafe { write.GetSystemFontCollection(&mut fonts, false).is_ok() && fonts.is_some_and(|f| f.FindFamilyName(new, &mut index, &mut exists).is_ok()) };
	if found && exists.as_bool() && !pretend_old() { new } else { old }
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
