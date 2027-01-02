//! 一个显示器上的窗口、分区和它们的视觉对象。

use std::cell::OnceCell;
use std::collections::HashSet;

use windows::Win32::Foundation::{HWND, POINT, RECT};
use windows::Win32::Graphics::Direct2D::Common::D2D_RECT_F;
use windows::Win32::Graphics::DirectComposition::{IDCompositionSurface, IDCompositionTarget, IDCompositionVisual, IDCompositionVisual2};
use windows::Win32::Graphics::Dxgi::IDXGISurface;
use windows::Win32::Graphics::Gdi::{CombineRgn, CreateRectRgn, CreateRoundRectRgn, DeleteObject, RGN_OR, SetWindowRgn};
use windows::Win32::UI::WindowsAndMessaging::{HWND_TOP, HWND_TOPMOST, SW_HIDE, SWP_NOACTIVATE, SWP_NOCOPYBITS, SWP_NOMOVE, SWP_NOREDRAW, SWP_NOSIZE, SWP_NOZORDER, SWP_SHOWWINDOW, SetWindowPos, ShowWindow};
use windows::core::{IUnknown, Interface, Result};

use crate::acrylic::{self, Acrylic};
use crate::app::exactly;
use crate::content::{Content, Crumb, Highlight, Hint, Painter, Region};
use crate::frame::{Flow, Frame, Hit, Shape, Style, hit_test, reveal};
use crate::gpu::{self, Backing, Gpu, Panel, Stack, Wallpaper};
use crate::loose::Layer;
use crate::align::Guide;
use crate::guides::Guides;
use crate::marquee::Marquee;
use crate::metrics::{log, now};
use crate::model::{Metrics, Point, Rect, Roll, Spot, active_after, layers_below, raise, repaint_order, without};
use crate::motion::{self, Detail, Look, Manner, Motion, Pace, Scene, Vec4};
use crate::scene::{Item, Tab, last_chosen};
use crate::settings::FenceView;
use crate::settings::glass::GlassStyle;
use crate::skin::{Backdrop, Skin};
use crate::wisp::Wisp;

pub struct Fence {
	/// 合并在一起的标签，至少一个。只有当前标签的内容画在表面上。
	pub tabs: Vec<Tab>,
	pub active: usize,
	/// 展开时的屏幕范围。
	pub bounds: Rect,
	/// 卷起的分区临时展开时，工作区放不下整个就按这个范围排。
	pub fitted: Option<Rect>,
	/// 用户卷起了它。
	pub rolled_up: bool,
	/// 现在收着。卷起的分区临时展开时不算。
	pub collapsed: bool,
	pub locked: bool,
	pub roll: Option<Roll>,
	/// 沿着卷起方向从标题栏那一侧露出多长，卷起动画期间逐帧变化。
	pub extent: i32,
	/// 当前标签的图标排在哪里。
	pub flow: Flow,
	/// 当前标签里第几个图标展开了完整名称，一共几行。
	pub open: Option<(usize, u32)>,
	/// 各个标签接收鼠标的范围，只有一个标签时是空的。
	pub strips: Vec<Rect>,
	/// 各个标签的密码锁按钮，没有设锁或者放不下的是空的。
	pub locks: Vec<Option<Rect>>,
	/// 进了子文件夹时代替标题的路径。
	pub crumbs: Vec<Crumb>,
	/// 当前标签的滚动动画，从哪里滚到哪里。
	pub scrolling: Option<Roll>,
	pub hover: Option<Spot>,
	/// 标题栏右端按钮的不透明度。
	pub buttons: f32,
	/// 鼠标离开以后，到这个时刻按钮开始淡出。
	pub fade_at: Option<f64>,
	/// 滚动条的显示，鼠标在分区上才有。
	pub bar: Fade,
	/// 上次画的滚动条有多不透明。
	pub bar_shown: f32,
	/// 正按着表头的分隔线或者滚动条。
	pub grabbed: Option<Spot>,
	/// 临时展开的分区，到这个时刻看要不要收起。
	pub collapse_at: Option<f64>,
	/// 自动隐藏着的分区，鼠标停到这个时刻就露出来。
	pub peek_at: Option<f64>,
	/// 正滑向空位。
	pub slide: Option<Slide>,
	/// 调整大小时中间的提示。
	pub hint: Option<Hint>,
	pub highlight: Option<Highlight>,
	/// 鼠标在标题栏上，隐私模式里标题露出来。
	pub bared: bool,
	/// 被框选中了，拖动其中一个就一起移动。
	pub chosen: bool,
	/// 拖着图标时的插入标记，坐标相对分区左上角。
	pub marker: Option<Rect>,
	pub motion: Motion,
	/// 玻璃现在的样子。
	pub look: Look,
	/// 玻璃画过几次，检查有没有多画用。
	pub painted: u64,
	/// 内容或玻璃的样子每变一次加一，叠放画面据此判断要不要重新合成。
	revision: u64,
	/// 临时展开着或者刚点过，放在置顶的窗口里，盖住别的程序。
	pub lifted: bool,
	/// 临时展开着，但是已经让位给刚打开的应用。
	pub yielded: bool,
	/// 上次画的时候是藏着的。
	gone: bool,
	/// 正在拖着调整大小，表面多留一点，不用每帧重建。
	pub roomy: bool,
	visual: IDCompositionVisual2,
	glass_visual: IDCompositionVisual2,
	content_visual: IDCompositionVisual2,
	surfaces: Surfaces,
	/// 垫在下面的系统亚克力，有标签用它时才有。
	acrylic: Option<Acrylic>,
	/// 图标和文字的画面，只在播放动态壁纸、并且压在别的分区下面时才有。
	kept: Option<gpu::Layer>,
}

/// 滚动条的淡入淡出，分成几级画，平时不用每次刷新都醒来。
#[derive(Clone, Copy, Debug, Default)]
pub struct Fade {
	from: f32,
	to: f32,
	start: f64,
}

impl Fade {
	const STEP: f64 = 0.03;

	pub fn toward(&mut self, to: f32, at: f64) {
		*self = Self { from: self.at(at).0, to, start: at };
	}

	/// 这一刻的不透明度，以及下次变化的时刻。
	pub fn at(&self, now: f64) -> (f32, Option<f64>) {
		let steps = if self.to > self.from { 5.0 } else { 10.0 };
		let step = ((now - self.start) / Self::STEP).floor().clamp(0.0, steps);
		(self.from + (self.to - self.from) * (step / steps) as f32, (step < steps && self.from != self.to).then_some(self.start + (step + 1.0) * Self::STEP))
	}
}

/// 松手以后滑到空位。
#[derive(Clone, Copy, Debug)]
pub struct Slide {
	pub from: Rect,
	pub to: Rect,
	pub start: f64,
}

impl Slide {
	const SECONDS: f64 = 0.18;

	/// 现在的范围，以及是否已经到了。先快后慢。
	pub fn at(&self, now: f64) -> (Rect, bool) {
		let t = ((now - self.start) / Self::SECONDS).clamp(0.0, 1.0);
		if t >= 1.0 {
			return (self.to, true);
		}
		let part = 1.0 - (1.0 - t).powi(3);
		let along = |a: i32, b: i32| (f64::from(b - a) * part).round() as i32;
		(self.from.offset(along(self.from.left, self.to.left), along(self.from.top, self.to.top)), false)
	}
}

/// 一个分区的两张合成表面。
struct Surfaces {
	/// 放得下多大的分区，四周另外留多宽给玻璃的投影。
	room: (i32, i32),
	margin: i32,
	glass: IDCompositionSurface,
	content: IDCompositionSurface,
	/// 玻璃表面里上次写到的范围，变小时要把多出来的部分清掉。
	uploaded: (i32, i32),
	/// 内容还一次都没有画过。系统要求第一次把表面画满。
	blank: bool,
}

impl Surfaces {
	fn new(gpu: &Gpu, room: (i32, i32), margin: i32) -> Result<Self> {
		let outer = (room.0 + 2 * margin, room.1 + 2 * margin);
		Ok(Self { room, margin, glass: gpu.create_surface(outer.0, outer.1)?, content: gpu.create_surface(room.0, room.1)?, uploaded: outer, blank: true })
	}
}

impl Fence {
	/// 现在排布用的屏幕范围，大小和展开时一样，除非临时展开时放不下。
	pub fn whole(&self) -> Rect {
		self.fitted.unwrap_or(self.bounds)
	}

	/// 停下来以后展开的范围。正在滑动时是滑到的地方。
	pub fn resting(&self) -> Rect {
		self.slide.map_or(self.bounds, |s| s.to)
	}

	/// 停下来以后占着的范围：卷起的只算收起的那一条，临时展开着也一样。
	pub fn settled(&self, metrics: &Metrics) -> Rect {
		let bounds = self.resting();
		if self.rolled_up { reveal(bounds, self.style().edge, self.frame(metrics).strip()) } else { bounds }
	}

	pub fn style(&self) -> &Style {
		&self.tab().style
	}

	pub fn visible(&self) -> Rect {
		reveal(self.whole(), self.style().edge, self.extent)
	}

	/// 自动隐藏的分区收着时什么也不画，只留一条接鼠标。
	pub fn away(&self) -> bool {
		self.collapsed && self.roll.is_none() && self.style().hides
	}

	/// 垫在下面的亚克力窗口，检查用。
	pub const fn acrylic(&self) -> Option<&Acrylic> {
		self.acrylic.as_ref()
	}

	/// 画在屏幕上的范围，藏着的放到所有屏幕外面，不和别的分区重叠。
	fn drawn(&self) -> Rect {
		if self.away() { Rect::new(-1_000_000, -1_000_000, 0, 0) } else { self.visible() }
	}

	pub fn frame(&self, metrics: &Metrics) -> Frame {
		let (whole, style) = (self.whole(), *self.style());
		// 卷起的分区总有标题栏，临时展开时也是。
		Frame { size: (whole.width(), whole.height()), style: Style { bare: style.bare && !self.rolled_up, ..style }, metrics: self.metrics(metrics) }
	}

	pub fn skin(&self) -> &Skin {
		&self.tab().skin
	}

	/// 圆角和四周留的边每个分区可以不一样，其余的整个显示器相同。
	/// 玻璃现在的材质，换标签换到一半时是中间的样子。不是玻璃时为空。
	pub fn shown_material(&self) -> Option<GlassStyle> {
		let own = self.skin().material;
		self.skin().glass().then(|| self.look.mix.map_or(own, |(from, t)| own.blend_from(&from, t)))
	}

	fn metrics(&self, metrics: &Metrics) -> Metrics {
		Metrics { radius: self.skin().radius * metrics.scale, margin: self.skin().margin(metrics.scale), ..*metrics }
	}

	pub fn shape(&self, metrics: &Metrics) -> Shape {
		let frame = self.frame(metrics);
		Shape { bounds: self.whole(), visible: self.visible(), frame, collapsed: self.collapsed, locked: self.locked, scrolls: frame.max_scroll(&self.flow) > 0 }
	}

	/// 按现在的内容、大小和样式重新排图标和标签。
	fn reflow(&mut self, painter: &Painter, metrics: &Metrics) {
		let frame = self.frame(metrics);
		let tab = &mut self.tabs[self.active];
		if frame.style.view == FenceView::Icons && frame.style.names {
			let width = frame.name_width();
			let again = std::mem::replace(&mut tab.measured, width) != width;
			for item in tab.group.items.iter_mut().filter(|i| again || i.lines == 0) {
				item.lines = painter.fence_lines(&item.name, metrics.scale, width);
			}
		}
		let lines: Vec<u32> = tab.group.items.iter().map(|i| i.lines).collect();
		let places: Vec<Option<(i32, i32)>> = if frame.style.free { tab.group.items.iter().map(|i| i.place).collect() } else { Vec::new() };
		self.flow = frame.flow(&lines, &places);
		let open = self.expanded(painter, &frame);
		self.expand(&frame, open);
		let most = frame.max_scroll(&self.flow);
		self.scrolling.take_if(|s| s.to > most);
		let tab = &mut self.tabs[self.active];
		tab.scroll = tab.scroll.min(most);
		let wanted = |t: &Tab| if frame.style.fill { 0 } else { painter.tab_length(&frame, t) };
		let lead = painter.lead(&frame, &self.tabs[self.active], self.locked, self.tabs.len());
		self.crumbs = if self.tabs.len() > 1 { Vec::new() } else { painter.crumbs(&frame, &self.tabs[0], lead) };
		self.strips = if self.tabs.len() > 1 { frame.tabs(&self.tabs.iter().map(wanted).collect::<Vec<_>>()) } else { Vec::new() };
		self.locks = painter.locks(&frame, &self.tabs, &self.strips, self.locked);
	}

	/// 最后选中的图标要展开完整名称，返回第几个、名称有几行。
	fn expanded(&self, painter: &Painter, frame: &Frame) -> Option<(usize, u32)> {
		let lines = |i: usize| painter.fence_lines(&self.items()[i].name, frame.metrics.scale, frame.name(self.flow.cells[i]).width());
		match frame.style.view {
			FenceView::Icons if frame.style.names => last_chosen(self.items().iter()).map(|i| (i, self.items()[i].lines)),
			FenceView::List => last_chosen(self.items().iter()).map(|i| (i, lines(i))),
			FenceView::Icons | FenceView::Details => None,
		}
	}

	/// 展开这个图标的名称，画在格子外面的部分也要能滚到。
	fn expand(&mut self, frame: &Frame, open: Option<(usize, u32)>) {
		self.open = open;
		self.flow.below = open.map_or(0, |(i, lines)| frame.open_end(self.flow.cells[i], lines));
	}

	/// 当前标签。
	pub fn tab(&self) -> &Tab {
		&self.tabs[self.active]
	}

	pub fn tab_mut(&mut self) -> &mut Tab {
		&mut self.tabs[self.active]
	}

	pub fn items(&self) -> &[Item] {
		&self.tab().group.items
	}

	/// 当前标签要被换下去了：取消选中，正在滚动的直接到位。
	fn put_away(&mut self) {
		let motion = self.scrolling.take();
		self.hover = None;
		let tab = self.tab_mut();
		tab.scroll = motion.map_or(tab.scroll, |m| m.to);
		tab.group.items.iter_mut().for_each(|i| i.selected = false);
	}

	/// 把第 `from` 个标签挪到第 `to` 个，当前标签还是原来那个。
	pub fn move_tab(&mut self, from: usize, to: usize) {
		let active = self.tab().number;
		let tab = self.tabs.remove(from);
		self.tabs.insert(to, tab);
		self.active = self.tabs.iter().position(|t| t.number == active).expect("只换了顺序");
	}

	fn content(&self, metrics: &Metrics, line: Option<[f32; 4]>) -> Content<'_> {
		Content {
			tabs: &self.tabs,
			active: self.active,
			frame: self.frame(metrics),
			flow: &self.flow,
			open: self.open,
			strips: &self.strips,
			crumbs: &self.crumbs,
			hover: self.hover,
			highlight: self.highlight,
			bared: self.bared,
			chosen: self.chosen,
			marker: self.marker,
			collapsed: self.collapsed,
			rolled_up: self.rolled_up,
			locked: self.locked,
			buttons: self.buttons,
			bar: self.bar_shown,
			grabbed: self.grabbed,
			hint: self.hint,
			away: self.away().then_some(line),
		}
	}
}

/// 给上层玻璃取样用的下层画面。
///
/// 只要下层没变就一直能用，上层怎么移动都不用重叠。各分区不留自己的纹理，省下的正是这部分内存。
struct Below {
	layer: gpu::Layer,
	/// 整张纹理对应的屏幕范围。
	area: Rect,
	/// 由哪些分区、在什么状态下叠出来的。
	parts: Vec<(usize, Rect, u64)>,
}

/// 读好的壁纸，不用换的是空的。
pub struct Papers {
	pub sharp: Option<Wallpaper>,
	/// 里面是空的说明模糊不了。
	pub soft: Option<Option<Wallpaper>>,
}

/// 垫在毛玻璃下面的壁纸。
struct Soft {
	paper: Option<Wallpaper>,
	/// 按多大的半径模糊的。
	radius: f64,
	/// 刚换过，原来的那张和换的时刻。
	before: Option<(Wallpaper, f64)>,
}

impl Soft {
	/// 换壁纸时淡入多久。
	const FADE: f64 = 0.3;

	/// 新的一张淡入了多少。
	fn shown(&self, at: f64) -> f32 {
		self.before.as_ref().map_or(1.0, |b| ((at - b.1) / Self::FADE).clamp(0.0, 1.0) as f32)
	}
}

/// 这些标签里有没有用玻璃的，有没有要垫模糊壁纸的。
pub fn needs<'a>(tabs: impl Iterator<Item = &'a Tab>) -> (bool, bool) {
	tabs.fold((false, false), |found, t| (found.0 || t.skin.glass(), found.1 || softened(&t.skin)))
}

fn softened(skin: &Skin) -> bool {
	skin.backdrop == Backdrop::Blur
}

/// 能接鼠标的范围，相对整个桌面：分区和它们的圆角有多大，还有直角的图标。
type Reach = (Vec<(Rect, i32)>, Vec<Rect>);

/// 一对置顶的窗口，临时展开的分区搬到这里才能盖住别的程序。平时藏着，第一次用到才建画面。
struct Front {
	canvas: HWND,
	input: HWND,
	root: Option<(IDCompositionTarget, IDCompositionVisual)>,
	region: Reach,
	shown: bool,
}

pub struct Screen {
	/// 散放图标的窗口，在亚克力和分区下面，亚克力才能把重叠的图标一起模糊掉。鼠标整个穿透。
	pub ground: HWND,
	/// 分区的窗口，只负责显示，鼠标整个穿透。
	pub canvas: HWND,
	/// 没有画面，只接鼠标，用窗口区域裁成分区的形状。
	pub input: HWND,
	pub area: Rect,
	pub work: Rect,
	pub metrics: Metrics,
	/// 散放在桌面上的图标，在所有分区下面。
	pub loose: Layer,
	pub fences: Vec<Fence>,
	/// 从下到上的叠放顺序。
	pub order: Vec<usize>,
	/// 静态壁纸，有分区用玻璃时才留着。
	wallpaper: Option<Wallpaper>,
	/// 模糊的壁纸，有分区用毛玻璃时才留着。
	soft: Option<Soft>,
	/// 动态壁纸现在的画面，没有时用静态的。
	live: Option<Wallpaper>,
	/// 浮在应用上面时玻璃底下的屏幕画面，前一张给贴着桌面的那一层，速览时才有，后一张给盖住应用的那一层。
	aloft: [Option<Wallpaper>; 2],
	/// 内容画过几次，检查播放动态壁纸时有没有多画用。
	pub contents: u64,
	/// 画玻璃的草稿，所有分区共用一张，画完复制进各自的合成表面。
	scratch: Scratch,
	below: Option<Below>,
	root: IDCompositionVisual,
	/// 贴着桌面的分区都在这里，藏起来时一起淡出。
	zones: IDCompositionVisual,
	/// 分区都藏着。
	veiled: bool,
	/// 窗口已经显示出来了，亚克力才能跟着显示。
	opened: bool,
	/// 有亚克力的分区一起淡入淡出是从什么时候开始的。
	misted: Option<f64>,
	/// 飞行的图标都在这里，里面用屏幕坐标。
	sky: IDCompositionVisual2,
	_targets: [IDCompositionTarget; 2],
	front: Front,
	/// 自动隐藏的分区藏着时画的细线的颜色，不画时为空。
	pub line: Option<[f32; 4]>,
	/// 上次画出来的范围，用来判断上层玻璃要不要跟着重画。
	shown: Vec<Rect>,
	/// 现在能接鼠标的范围是按哪些位置算的，前面是分区，后面是图标。
	region: Reach,
	marquee: Option<Marquee>,
	guides: Option<Guides>,
	/// 用置顶的窗口接住整个显示器上的鼠标，等右键松开。
	catching: bool,
	/// 正拖着本程序的东西，整个显示器都要接住，不能落到资源管理器藏着的图标列表上。
	capture: bool,
	/// 玻璃或位置变了、还没画的分区。
	changed: Vec<usize>,
	/// 上次按帧率更新动效是什么时候。
	looked: f64,
	/// 删掉的分区留下的空壳，和两个分区之间的液桥。
	shells: Vec<Wisp>,
	bridge: Option<Wisp>,
	/// 内容里还没画的几块，空的是整个分区。能透出它们的上层玻璃也要重画。
	touched: Vec<(usize, Option<Rect>)>,
}

/// 建一个显示器所需的窗口和位置。
pub struct Setup {
	/// 散放图标的窗口，在这个显示器的其他窗口下面。
	pub ground: HWND,
	pub canvas: HWND,
	pub input: HWND,
	/// 置顶的一对窗口，也是先画面后鼠标。
	pub front: (HWND, HWND),
	pub area: Rect,
	pub work: Rect,
	pub metrics: Metrics,
	pub line: Option<[f32; 4]>,
}

/// 要建的一个分区。
#[derive(Clone)]
pub struct Plan {
	pub tabs: Vec<Tab>,
	pub active: usize,
	pub bounds: Rect,
	pub rolled_up: bool,
	pub locked: bool,
}

impl Plan {
	/// 平时占着的范围，卷起的只算收起的那一条。
	pub fn settled(&self, metrics: &Metrics) -> Rect {
		let style = self.tabs[self.active].style;
		let frame = Frame { size: (self.bounds.width(), self.bounds.height()), style: Style { bare: style.bare && !self.rolled_up, ..style }, metrics: *metrics };
		if self.rolled_up { reveal(self.bounds, style.edge, frame.strip()) } else { self.bounds }
	}
}

impl Screen {
	pub fn new(gpu: &Gpu, painter: &Painter, setup: Setup, papers: Papers, radius: f64, plans: Vec<Plan>) -> Result<Self> {
		let Setup { ground, canvas, input, front, area, work, metrics, line } = setup;
		let loose = Layer::new(gpu, area)?;
		let (targets, root) = unsafe {
			let bottom = gpu.composition.CreateTargetForHwnd(ground, true)?;
			bottom.SetRoot(&loose.visual)?;
			let target = gpu.composition.CreateTargetForHwnd(canvas, true)?;
			let root: IDCompositionVisual = gpu.composition.CreateVisual()?.cast()?;
			target.SetRoot(&root)?;
			([bottom, target], root)
		};
		let fences = plans.into_iter().map(|plan| create_fence(gpu, painter, &metrics, plan)).collect::<Result<Vec<_>>>()?;
		let zones: IDCompositionVisual = unsafe { gpu.composition.CreateVisual()?.cast()? };
		let sky = unsafe {
			// 没有参照时和字面相反：假是放到最上面，真是放到最下面。
			root.AddVisual(&zones, false, None)?;
			let sky = gpu.composition.CreateVisual()?;
			sky.SetOffsetX2(-area.left as f32)?;
			sky.SetOffsetY2(-area.top as f32)?;
			root.AddVisual(&sky, false, None)?;
			sky
		};
		let mut screen = Self {
			ground,
			canvas,
			input,
			area,
			work,
			metrics,
			order: (0..fences.len()).collect(),
			shown: fences.iter().map(Fence::drawn).collect(),
			scratch: {
				let size = |f: fn(&Surfaces) -> i32| fences.iter().map(|x| f(&x.surfaces)).max().unwrap_or(1);
				Scratch { size: (size(|s| s.room.0 + 2 * s.margin), size(|s| s.room.1 + 2 * s.margin)), layer: OnceCell::new() }
			},
			below: None,
			changed: (0..fences.len()).collect(),
			touched: Vec::new(),
			region: Default::default(),
			capture: false,
			marquee: None,
			guides: None,
			catching: false,
			loose,
			fences,
			wallpaper: papers.sharp,
			soft: papers.soft.map(|paper| Soft { paper, radius, before: None }),
			live: None,
			aloft: [None, None],
			contents: 0,
			root,
			zones,
			veiled: false,
			opened: false,
			misted: None,
			looked: 0.0,
			shells: Vec::new(),
			bridge: None,
			sky,
			_targets: targets,
			front: Front { canvas: front.0, input: front.1, root: None, region: Default::default(), shown: false },
			line,
		};
		for i in 0..screen.fences.len() {
			screen.mark_content(i, None);
			screen.attach(i)?;
		}
		screen.update_looks(painter, now(), None, None, &Pace::default());
		screen.flush(gpu, painter)?;
		screen.update_region();
		Ok(screen)
	}

	/// 把全部分区从下到上拿走，窗口上的画面还留着，直到 [`Self::close`]。
	pub fn plans(&mut self) -> Vec<Plan> {
		let mut fences: Vec<Option<Fence>> = std::mem::take(&mut self.fences).into_iter().map(Some).collect();
		let ordered = std::mem::take(&mut self.order).into_iter().filter_map(|i| fences[i].take()).collect::<Vec<_>>();
		ordered
			.into_iter()
			.map(|mut f| {
				f.put_away();
				let bounds = f.resting();
				Plan { tabs: f.tabs, active: f.active, bounds, rolled_up: f.rolled_up, locked: f.locked }
			})
			.collect()
	}

	/// 飞行的图标放在哪里。每次都重新放到全部分区上面。
	pub fn sky(&self) -> Result<&IDCompositionVisual2> {
		unsafe {
			self.root.RemoveVisual(&self.sky)?;
			self.root.AddVisual(&self.sky, false, None)?;
		}
		Ok(&self.sky)
	}

	fn needs(&self) -> (bool, bool) {
		needs(self.fences.iter().flat_map(|f| &f.tabs))
	}

	/// 有没有分区用玻璃。
	pub fn glazed(&self) -> bool {
		self.needs().0
	}

	/// 要用的壁纸都在，也没有多余的。`radius` 是模糊的半径。
	pub fn supplied(&self, radius: f64) -> bool {
		self.needs() == (self.wallpaper.is_some(), self.soft.as_ref().is_some_and(|s| s.radius == radius))
	}

	/// 要读原样的还是模糊的壁纸，已经有的不用读，除非 `again`。
	pub fn wanted(&self, radius: f64, again: bool) -> (bool, bool) {
		let (sharp, soft) = self.needs();
		(sharp && (again || self.wallpaper.is_none()), soft && (again || self.soft.as_ref().is_none_or(|s| s.radius != radius)))
	}

	/// 换上读好的壁纸，用到它们的分区都要重画，没有分区用的放掉。`fade` 时模糊的那张慢慢换过去。
	pub fn set_papers(&mut self, papers: Papers, radius: f64, fade: bool) {
		let (sharp, soft) = self.needs();
		let renewed = (papers.sharp.is_some(), papers.soft.is_some());
		self.wallpaper = papers.sharp.or(self.wallpaper.take()).filter(|_| sharp);
		if let Some(paper) = papers.soft {
			let before = self.soft.take().and_then(|s| s.paper).filter(|_| fade).map(|old| (old, now()));
			self.soft = Some(Soft { paper, radius, before });
		}
		self.soft.take_if(|_| !soft);
		self.renew(|skin| renewed.0 && skin.glass() || renewed.1 && softened(skin));
	}

	/// 下面垫的画面变了，符合条件的分区都要重画。
	fn renew(&mut self, which: impl Fn(&Skin) -> bool) {
		for (index, fence) in self.fences.iter_mut().enumerate().filter(|(_, f)| which(f.skin())) {
			fence.revision += 1;
			self.changed.push(index);
		}
	}

	pub fn visible(&self) -> Vec<Rect> {
		self.fences.iter().map(Fence::visible).collect()
	}

	fn drawn(&self) -> Vec<Rect> {
		self.fences.iter().map(Fence::drawn).collect()
	}

	/// 这个窗口是不是这个显示器上接鼠标的。
	pub fn owns(&self, window: HWND) -> bool {
		window == self.input || window == self.front.input
	}

	/// 这个显示器上平时和盖住应用的两对窗口，散放图标的 [`Self::ground`] 不在里面。
	pub fn windows(&self) -> [HWND; 4] {
		[self.canvas, self.input, self.front.canvas, self.front.input]
	}

	pub fn shapes(&self) -> Vec<Shape> {
		self.fences.iter().map(|f| f.shape(&self.metrics)).collect()
	}

	pub fn frame(&self, index: usize) -> Frame {
		self.fences[index].frame(&self.metrics)
	}

	/// 内容、大小或样式变了，重新排图标和标签，整个分区都要重画。
	pub fn reflow(&mut self, painter: &Painter, index: usize) {
		let metrics = self.metrics;
		self.fences[index].reflow(painter, &metrics);
		self.mark(index);
		self.mark_content(index, None);
	}

	/// 最后选中的图标展开完整名称，分区里和桌面上各有一个。返回有没有变。
	pub fn unfold(&mut self, painter: &Painter) -> bool {
		let mut changed = self.loose.unfold(painter);
		for index in 0..self.fences.len() {
			let (f, frame) = (&self.fences[index], self.frame(index));
			let after = f.expanded(painter, &frame);
			if after == f.open {
				continue;
			}
			let cell = |i: usize| frame.cell(&f.flow, f.tab().scroll, i);
			let areas: Vec<Rect> = f.open.into_iter().chain(after).filter_map(|(i, lines)| frame.open_face(cell(i), lines).intersect(frame.view())).collect();
			let f = &mut self.fences[index];
			f.expand(&frame, after);
			// 收起以后没有那么长了，滚过头的退回来。
			let most = frame.max_scroll(&f.flow);
			f.scrolling.take_if(|s| s.to > most);
			let moved = f.tab().scroll > most;
			f.tab_mut().scroll = f.tab().scroll.min(most);
			if frame.track(&f.flow).is_some() || moved {
				self.mark_content(index, Some(&[frame.list()]));
			} else {
				self.mark_content(index, Some(&areas));
			}
			changed = true;
		}
		changed
	}

	/// 标题栏那一条要重画。
	pub fn mark_bar(&mut self, index: usize) {
		let bar = self.frame(index).bar();
		self.mark_content(index, Some(&[bar]));
	}

	/// 换成第 `tab` 个标签。
	pub fn activate(&mut self, painter: &Painter, index: usize, tab: usize) {
		self.fences[index].put_away();
		self.fences[index].active = tab;
		self.reflow(painter, index);
	}

	/// 展开的范围换成 `bounds`，`fitted` 是临时展开时放不下、另外排的范围。大小变了就重新排。
	pub fn place(&mut self, painter: &Painter, index: usize, bounds: Rect, fitted: Option<Rect>) {
		let f = &mut self.fences[index];
		let before = f.whole();
		(f.bounds, f.fitted) = (bounds, fitted.filter(|&r| r != bounds));
		let after = f.whole();
		if before == after {
			return;
		}
		if (before.width(), before.height()) == (after.width(), after.height()) {
			self.mark(index);
			return;
		}
		if f.roll.is_none() {
			let frame = f.frame(&self.metrics);
			f.extent = if f.collapsed { frame.strip() } else { frame.extent() };
		}
		self.reflow(painter, index);
	}

	/// 按现在的状态卷起或展开，带动画。`fitted` 同 `place`。
	pub fn roll(&mut self, painter: &Painter, index: usize, fitted: Option<Rect>, at: f64) {
		let f = &mut self.fences[index];
		f.fitted = fitted.filter(|&r| r != f.bounds);
		let frame = f.frame(&self.metrics);
		let to = if f.collapsed { frame.strip() } else { frame.extent() };
		f.roll = Some(Roll { from: f.extent.min(frame.extent()), to, start: at });
		f.motion.roll(at);
		// 有没有标题栏、按钮上的箭头都可能跟着变。
		self.reflow(painter, index);
	}

	/// 贴着桌面的玻璃现在透出的画面，没有分区用玻璃时是空的。
	pub fn paper(&self) -> Option<&Wallpaper> {
		self.aloft[0].as_ref().or(self.live.as_ref()).or(self.wallpaper.as_ref())
	}

	/// 这个分区的玻璃透出的画面。
	fn paper_of(&self, index: usize) -> Option<&Wallpaper> {
		self.aloft[1].as_ref().filter(|_| self.fences[index].lifted).or_else(|| self.paper())
	}

	/// 玻璃底下的屏幕画面，`front` 是盖住应用的那一层的。
	pub const fn aloft(&self, front: bool) -> Option<&Wallpaper> {
		self.aloft[front as usize].as_ref()
	}

	/// 换玻璃底下的屏幕画面，空的是换回壁纸。`renewed` 是看得出变化，要重画。
	pub fn show_aloft(&mut self, front: bool, paper: Option<Wallpaper>, renewed: bool) {
		self.aloft[usize::from(front)] = paper;
		for (index, fence) in self.fences.iter_mut().enumerate().filter(|(_, f)| renewed && f.skin().glass() && (f.lifted || !front)) {
			fence.revision += 1;
			self.changed.push(index);
		}
	}

	/// 看得见的玻璃分区现在在哪里，`front` 是盖住应用的那一层的。
	pub fn glasses(&self, front: bool) -> Vec<Rect> {
		self.fences.iter().filter(|f| f.lifted == front && f.skin().glass() && !f.away()).map(Fence::drawn).collect()
	}

	/// 玻璃要自己画出来的下面几层，从下到上。盖住应用的玻璃底下是屏幕画面，贴着桌面的分区已经在里面了。
	pub fn beneath(&self, visible: &[Rect], index: usize) -> Vec<usize> {
		if !self.fences[index].skin().glass() {
			return Vec::new();
		}
		let mut below = layers_below(&self.order, visible, index);
		if self.fences[index].lifted && self.aloft[1].is_some() {
			below.retain(|&i| self.fences[i].lifted);
		}
		below
	}

	/// 现在垫着的模糊壁纸是哪一张，检查用。
	pub fn backed(&self) -> Option<usize> {
		self.soft.as_ref()?.paper.as_ref().map(|p| p.view.as_raw() as usize)
	}

	/// 模糊的壁纸正在淡入。
	pub fn fading(&self) -> bool {
		self.soft.as_ref().is_some_and(|s| s.before.is_some())
	}

	/// 垫在毛玻璃下面的模糊壁纸。
	fn backing(&self, skin: &Skin) -> Option<Backing<'_>> {
		let soft = self.soft.as_ref().filter(|_| softened(skin))?;
		Some(Backing { paper: soft.paper.as_ref()?, before: soft.before.as_ref().map(|b| (&b.0, soft.shown(now()))) })
	}

	pub fn live_paper(&self) -> Option<Wallpaper> {
		self.live.clone()
	}

	/// 换动态壁纸的画面，空的是换回静态壁纸，透出壁纸的玻璃都要重画。
	pub fn show_live(&mut self, paper: Option<Wallpaper>) {
		self.live = paper;
		let [desk, front] = [false, true].map(|front| self.aloft(front).is_some());
		for (index, fence) in self.fences.iter_mut().enumerate().filter(|(_, f)| f.skin().glass() && !desk && !(front && f.lifted)) {
			fence.revision += 1;
			self.changed.push(index);
		}
	}

	/// 现在画着动态壁纸。
	pub const fn has_live(&self) -> bool {
		self.live.is_some()
	}

	/// 分区都看不见了，把动态壁纸缩成一小张留着，不用重画。露出来以后、新画面来之前万一要画，不会闪回静态壁纸。
	pub fn shrink_live(&mut self, gpu: &Gpu) -> Result<()> {
		self.live = self.live.take().map(|paper| gpu.shrink(&paper)).transpose()?;
		Ok(())
	}

	/// 记下内容里要重画的几块，`None` 是整个，提交之前一起画。只在内容、滚动或卷起状态变化时调用。
	///
	/// 一次刷新里同一块可能变好几次，留到提交前只画最后的样子。
	pub fn mark_content(&mut self, index: usize, dirty: Option<&[Rect]>) {
		self.fences[index].revision += 1;
		match dirty {
			Some(parts) => self.touched.extend(parts.iter().map(|&r| (index, Some(r)))),
			None => self.touched.push((index, None)),
		}
	}

	/// 按现在的状态画内容里的几块，`None` 是整个。
	fn paint_content(&mut self, gpu: &Gpu, painter: &Painter, index: usize, parts: &[Option<Rect>]) -> Result<()> {
		let f = &mut self.fences[index];
		let blank = std::mem::take(&mut f.surfaces.blank);
		let f = &self.fences[index];
		let room = Rect::new(0, 0, f.surfaces.room.0, f.surfaces.room.1);
		let whole = if blank { room } else { Rect::new(0, 0, f.whole().width(), f.whole().height()) };
		let parts: Vec<Rect> = parts.iter().copied().collect::<Option<_>>().filter(|_| !blank).unwrap_or_else(|| vec![whole]);
		for (i, part) in parts.iter().enumerate() {
			let Some(clip) = part.intersect(whole).filter(|_| !parts[..i].contains(part)) else {
				continue;
			};
			let area = RECT { left: clip.left, top: clip.top, right: clip.right, bottom: clip.bottom };
			let mut origin = POINT::default();
			unsafe {
				let surface: IDXGISurface = f.surfaces.content.BeginDraw(Some(&area), &mut origin)?;
				let painted = painter.paint(gpu, &surface, &Region { at: (origin.x, origin.y), clip }, true, &f.content(&self.metrics, self.line));
				f.surfaces.content.EndDraw()?;
				painted?;
			}
		}
		Ok(())
	}

	/// 记下这个分区的玻璃或位置变了，提交之前一起画。
	pub fn mark(&mut self, index: usize) {
		self.changed.push(index);
	}

	/// 算出每个分区的玻璃这一刻的样子，和画过的不同就要重画。返回动效还有没有做完。
	///
	/// `cursor` 是鼠标的屏幕位置，离得远时可以不给。`over` 是鼠标在哪个分区上。
	///
	/// 动效按 `pace` 限制帧率。位置、大小或者内容反正要重画的分区总是用这一刻的样子，拖动不受限制。
	pub fn update_looks(&mut self, painter: &Painter, at: f64, cursor: Option<Point>, over: Option<usize>, pace: &Pace) -> bool {
		let areas = self.drawn();
		let mut running = false;
		let due = pace.due(self.looked, at);
		if due {
			self.looked = at;
		}
		if let Some(soft) = self.soft.as_mut().filter(|s| s.before.is_some()) {
			soft.before.take_if(|b| at - b.1 >= Soft::FADE);
			running = soft.before.is_some();
			self.renew(softened);
		}
		for index in 0..self.fences.len() {
			let mut scene = self.scene(painter, &areas, index, cursor, over == Some(index));
			// 锁着的分区里没有要照亮的东西，也不给别的分区照出来。
			scene.manner.detail = if self.fences[index].tab().sealed { Detail::Still } else { pace.detail };
			let f = &mut self.fences[index];
			// 动效都画在玻璃里，别的背景只要知道标题栏在哪里。
			let (look, moving) = if f.skin().glass() { f.motion.look(&scene, at) } else { (Look { title: scene.title, ..Default::default() }, false) };
			running |= moving;
			if look != f.look {
				if !due && !self.changed.contains(&index) && !self.touched.iter().any(|t| t.0 == index) {
					running = true;
					continue;
				}
				f.look = look;
				f.revision += 1;
				self.changed.push(index);
			}
		}
		running
	}

	fn scene(&self, painter: &Painter, areas: &[Rect], index: usize, cursor: Option<Point>, over: bool) -> Scene {
		let (f, m) = (&self.fences[index], &self.fences[index].metrics(&self.metrics));
		let style = f.skin().material;
		let (frame, scale, scroll) = (f.frame(m), m.scale, f.tab().scroll);
		let open = f.extent > frame.strip();
		let most = if open { frame.max_scroll(&f.flow) } else { 0 };
		let edge = |more: bool| if more { f32::from(style.scroll) * 0.01 } else { 0.0 };
		// 排布相对整个分区，玻璃画面相对看得见的部分。
		let (whole, shown) = (f.whole(), areas[index]);
		let (dx, dy) = (m.margin + whole.left - shown.left, m.margin + whole.top - shown.top);
		let area = |r: Rect| {
			let r = r.offset(dx, dy);
			[r.left as f32, r.top as f32, r.right as f32, r.bottom as f32]
		};
		let (mut icon, mut tint) = (Vec4::default(), [0.0; 3]);
		if let Some(Spot::Item(item)) = f.hover
			&& let Some(place) = f.items()[item].icon
			&& style.glow > 0
			&& !f.tab().mask.on
		{
			let picture = frame.picture(frame.cell(&f.flow, scroll, item));
			if picture.intersect(frame.view()).is_some() {
				let [left, top, right, bottom] = area(picture);
				icon = [f32::midpoint(left, right), f32::midpoint(top, bottom), (right - left).max(24.0 * scale), f32::from(style.glow) * 0.01];
				tint = painter.icon_tint(frame.icon(), place);
			}
		}
		let list = area(frame.list());
		Scene {
			manner: Manner { style, ..Default::default() },
			scale,
			place: (f.bounds.left, f.bounds.top),
			outer: shown.inflate(m.margin),
			over,
			pointer: cursor.map(|p| self.local(index, p)),
			approach: cursor.filter(|_| !over).map_or(0.0, |p| motion::approach(areas[index], p, scale)),
			target: f.highlight.is_some_and(|h| h != Highlight::Edge(false)),
			title: if f.collapsed || !frame.style.bare { area(frame.bar_inner()) } else { Vec4::default() },
			scroll: if most > 0 && style.scroll > 0 { [list[1], list[3], edge(scroll > 0), edge(scroll < most)] } else { Vec4::default() },
			icon,
			tint,
			capsule: f.strips.get(f.active).filter(|_| !f.tab().mask.on).map_or(Vec4::default(), |&strip| area(frame.tab_face(strip))),
			vertical: frame.vertical(),
			near: motion::neighbor(index, areas, scale),
		}
	}

	/// 屏幕上的一点在这个分区的玻璃画面里的位置。
	pub fn local(&self, index: usize, point: Point) -> [f32; 2] {
		let f = &self.fences[index];
		let (shown, margin) = (f.visible(), f.metrics(&self.metrics).margin);
		[(point.x - shown.left + margin) as f32, (point.y - shown.top + margin) as f32]
	}

	/// 画完所有变化：变了的分区的玻璃和位置，以及能透出它们的上层玻璃，每块只画一次。没有变化时返回假。
	pub fn flush(&mut self, gpu: &Gpu, painter: &Painter) -> Result<bool> {
		let loose = self.loose.flush(gpu, painter)?;
		self.fit_surfaces(gpu)?;
		self.hide_away()?;
		if self.changed.is_empty() && self.touched.is_empty() {
			return Ok(loose);
		}
		let (changed, touched) = (std::mem::take(&mut self.changed), std::mem::take(&mut self.touched));
		for index in 0..self.fences.len() {
			let parts: Vec<_> = touched.iter().filter(|t| t.0 == index).map(|t| t.1).collect();
			self.contents += parts.len() as u64;
			if !parts.is_empty() {
				self.fences[index].kept = None;
			}
			self.paint_content(gpu, painter, index, &parts)?;
		}
		let after = self.drawn();
		let mut list = repaint_order(&self.order, &self.shown, &after, &changed);
		for (index, _) in touched {
			list.extend(repaint_order(&self.order, &self.shown, &after, &[index]).into_iter().filter(|&i| i != index));
		}
		// 只有玻璃要自己画出下面的分区，别的透出来就行。
		let affected = |i: usize| changed.contains(&i) || list.contains(&i) && self.fences[i].skin().glass();
		let list: Vec<usize> = self.order.iter().copied().filter(|&i| affected(i) && !self.fences[i].away()).collect();
		self.paint_glasses(gpu, painter, &after, &list)?;
		let moved: HashSet<usize> = changed.iter().copied().collect();
		for index in changed {
			let f = &self.fences[index];
			let (whole, margin) = (f.whole(), f.metrics(&self.metrics).margin);
			let shown = f.visible().offset(-whole.left, -whole.top);
			unsafe {
				f.visual.SetOffsetX2((whole.left - self.area.left) as f32)?;
				f.visual.SetOffsetY2((whole.top - self.area.top) as f32)?;
				f.glass_visual.SetOffsetX2((shown.left - margin) as f32)?;
				f.glass_visual.SetOffsetY2((shown.top - margin) as f32)?;
				f.content_visual.SetClip2(&D2D_RECT_F { left: shown.left as f32, top: shown.top as f32, right: shown.right as f32, bottom: shown.bottom as f32 })?;
			}
		}
		self.shown = after;
		(0..self.fences.len()).filter(|i| moved.contains(i)).for_each(|i| self.seat(i));
		Ok(true)
	}

	/// 摆好一个分区的亚克力。
	fn seat(&mut self, index: usize) {
		if !self.opened {
			return;
		}
		let (at, alpha, area) = (now(), self.mist(now()), self.area);
		let f = &mut self.fences[index];
		if !f.tabs.iter().any(|t| t.skin.backdrop == Backdrop::Acrylic) {
			f.acrylic = None;
			return;
		}
		if f.acrylic.is_none() {
			f.acrylic = Acrylic::new().inspect_err(|error| log(format_args!("建不了亚克力窗口：{error}"))).ok();
		}
		let (skin, away, front) = (*f.skin(), f.away(), f.lifted);
		// 画布只有显示器这么大，露到外面的部分没有画面，不能单独留一块模糊。
		let shown = (if away { f.whole() } else { f.visible() }).intersect(area);
		let (Some(acrylic), Some(shown)) = (&mut f.acrylic, shown) else {
			return;
		};
		if skin.backdrop == Backdrop::Acrylic && !away && alpha > 0 {
			acrylic.show(shown, front, skin.radius, alpha);
		} else {
			acrylic.rest(shown, front, skin.radius, at);
		}
	}

	/// 分区一起淡入淡出到 `at` 这一刻时有多不透明。
	fn mist(&self, at: f64) -> u8 {
		acrylic::alpha(self.veiled, self.misted.map_or(f64::INFINITY, |start| at - start), crate::loose::FADE)
	}

	/// 亚克力正在淡入淡出，要一帧一帧地推。
	pub const fn misting(&self) -> bool {
		self.misted.is_some()
	}

	/// 窗口显示出来了。
	pub fn open(&mut self) {
		self.opened = true;
		(0..self.fences.len()).for_each(|i| self.seat(i));
	}

	/// 推进亚克力的淡入淡出，准备好的藏起来。返回什么时候再来看。
	pub fn tend_acrylic(&mut self) -> Option<f64> {
		let at = now();
		if let Some(start) = self.misted {
			let done = at - start >= crate::loose::FADE;
			(0..self.fences.len()).for_each(|i| self.seat(i));
			self.misted.take_if(|_| done);
		}
		self.fences.iter_mut().filter_map(|f| f.acrylic.as_mut()?.tend(at)).reduce(f64::min)
	}

	/// 显示着的亚克力窗口。
	pub fn backs(&self) -> Vec<HWND> {
		self.fences.iter().filter_map(|f| f.acrylic.as_ref()).filter(|a| a.layer().is_some()).map(Acrylic::window).collect()
	}

	/// 刚藏起来的去掉玻璃，刚露出来的放回去。
	fn hide_away(&mut self) -> Result<()> {
		for index in 0..self.fences.len() {
			let f = &mut self.fences[index];
			let away = f.away();
			if std::mem::replace(&mut f.gone, away) == away {
				continue;
			}
			unsafe {
				if away {
					f.glass_visual.SetContent(None::<&IUnknown>)?;
				} else {
					f.glass_visual.SetContent(&f.surfaces.glass)?;
				}
			}
			self.mark(index);
			self.mark_content(index, None);
		}
		Ok(())
	}

	/// 分区大小变了，合成表面放不下，或者调整完大小以后还留着多余的，就换新的。
	fn fit_surfaces(&mut self, gpu: &Gpu) -> Result<()> {
		/// 拖着调整大小时多留这么多像素。
		const SPARE: i32 = 160;
		for index in 0..self.fences.len() {
			let margin = self.fences[index].metrics(&self.metrics).margin;
			let f = &mut self.fences[index];
			let (size, room) = ((f.whole().width(), f.whole().height()), if f.surfaces.margin == margin { f.surfaces.room } else { (0, 0) });
			let fits = size.0 <= room.0 && size.1 <= room.1;
			if size == room || (fits && (f.roomy || f.fitted.is_some())) {
				continue;
			}
			let room = if f.roomy { (size.0 + SPARE, size.1 + SPARE) } else { size };
			f.surfaces = Surfaces::new(gpu, room, margin)?;
			unsafe {
				if !f.gone {
					f.glass_visual.SetContent(&f.surfaces.glass)?;
				}
				f.content_visual.SetContent(&f.surfaces.content)?;
			}
			self.scratch.fit(room, margin);
			self.mark(index);
			self.mark_content(index, None);
		}
		Ok(())
	}

	/// 删掉第 `index` 个分区之前，留下一个缩小着消失的空壳。不是玻璃的不留。
	pub fn leave_shell(&mut self, gpu: &Gpu, index: usize, at: f64) -> Result<()> {
		let f = &self.fences[index];
		if f.skin().glass() && !f.away() && self.paper().is_some() {
			let mut shell = Wisp::shell(gpu, self.root_of(index), f.visible(), f.metrics(&self.metrics), *f.skin(), at)?;
			shell.lifted = f.lifted;
			self.shells.push(shell);
		}
		Ok(())
	}

	/// 从第 `from` 个分区到 `to` 拉一道液桥，太远了就断开。
	pub fn link(&mut self, gpu: &Gpu, from: usize, to: Rect, at: f64) -> Result<()> {
		let f = &self.fences[from];
		let skin = *f.skin();
		let shape = if skin.glass() && !f.away() { motion::bridge(f.visible(), to, self.metrics.scale, skin.material.fusion) } else { None };
		let Some(shape) = shape.filter(|_| self.paper().is_some()) else {
			self.unlink(at);
			return Ok(());
		};
		if self.bridge.is_none() {
			let mut bridge = Wisp::bridge(gpu, self.root_of(from), f.metrics(&self.metrics), skin)?;
			bridge.lifted = f.lifted;
			self.bridge = Some(bridge);
		}
		self.bridge.as_mut().expect("刚建好").stretch(shape);
		Ok(())
	}

	/// 液桥开始断开。
	pub fn unlink(&mut self, at: f64) {
		self.bridge.iter_mut().for_each(|b| b.part(at));
	}

	/// 液桥画在哪里，还连着没有。
	pub fn linked(&self) -> Option<(Rect, bool)> {
		self.bridge.as_ref().map(|b| (b.area(), b.joined()))
	}

	/// 还有没有正在消失的玻璃。
	pub const fn wisping(&self) -> bool {
		!self.shells.is_empty() || self.bridge.is_some()
	}

	/// 推进空壳和液桥，返回画面有没有变。
	pub fn tend_wisps(&mut self, gpu: &Gpu, at: f64, pace: &Pace) -> Result<bool> {
		if !self.wisping() {
			return Ok(false);
		}
		let paper = self.paper().cloned().filter(|_| pace.detail != Detail::Still && !self.veiled);
		let Some(paper) = paper else {
			self.shells.clear();
			self.bridge = None;
			return Ok(true);
		};
		let room = self.shells.iter().chain(&self.bridge).map(Wisp::room).reduce(|a, b| (a.0.max(b.0), a.1.max(b.1))).unwrap_or_default();
		self.scratch.fit(room, 0);
		let (area, scratch) = (self.area, self.scratch.get(gpu)?);
		let above = self.aloft[1].as_ref();
		let paper = |wisp: &Wisp| above.filter(|_| wisp.lifted).unwrap_or(&paper);
		let mut left = Vec::new();
		for mut wisp in self.shells.drain(..) {
			if wisp.draw(gpu, scratch, paper(&wisp), area, at)? {
				left.push(wisp);
			}
		}
		self.shells = left;
		if let Some(bridge) = &mut self.bridge
			&& !bridge.draw(gpu, scratch, paper(bridge), area, at)?
		{
			self.bridge = None;
		}
		Ok(true)
	}

	/// 重画几块玻璃，`list` 从下到上排列。
	fn paint_glasses(&mut self, gpu: &Gpu, painter: &Painter, visible: &[Rect], list: &[usize]) -> Result<()> {
		let lowers: Vec<Vec<usize>> = list.iter().map(|&i| self.beneath(visible, i)).collect();
		if list.len() == self.fences.iter().filter(|f| !f.away()).count() {
			// 全部重画时才知道谁不再压在下面，留着的图标和文字可以放掉了。
			self.fences.iter_mut().enumerate().filter(|(i, _)| !lowers.iter().flatten().any(|l| l == i)).for_each(|(_, f)| f.kept = None);
		}
		// 叠放画面一次留够位置，往上的玻璃就能接着叠，不用每块都从头来。
		let room = lowers.iter().flatten().map(|&i| visible[i].inflate(self.fences[i].metrics(&self.metrics).margin)).reduce(Rect::union).unwrap_or_default();
		for (&index, lowers) in list.iter().zip(&lowers) {
			if !lowers.is_empty() {
				self.prepare_below(gpu, painter, visible, lowers, room)?;
			}
			self.paint_glass(gpu, visible[index], index, !lowers.is_empty())?;
		}
		Ok(())
	}

	fn paint_glass(&mut self, gpu: &Gpu, bounds: Rect, index: usize, overlapping: bool) -> Result<()> {
		let margin = self.fences[index].metrics(&self.metrics).margin;
		let below = self.below.as_ref().filter(|_| overlapping).map(|b| Stack { view: &b.layer.view, area: b.area });
		self.paint_panel(gpu, bounds, index, below.as_ref())?;
		let fence = &mut self.fences[index];
		let (size, before) = ((bounds.width() + 2 * margin, bounds.height() + 2 * margin), fence.surfaces.uploaded);
		gpu.upload(&fence.surfaces.glass, self.scratch.get(gpu)?, size.0.max(before.0), size.1.max(before.1))?;
		fence.surfaces.uploaded = size;
		fence.painted += 1;
		Ok(())
	}

	/// 把一个分区的背景画到草稿上：玻璃或者什么也不垫，再叠上背景颜色和边框。
	fn paint_panel(&self, gpu: &Gpu, bounds: Rect, index: usize, below: Option<&Stack>) -> Result<()> {
		let f = &self.fences[index];
		let panel = Panel { bounds, metrics: f.metrics(&self.metrics), skin: f.skin() };
		let scratch = self.scratch.get(gpu)?;
		match self.paper_of(index).filter(|_| panel.skin.glass()) {
			Some(paper) => gpu.draw_glass(scratch, &panel, paper, below, &f.look)?,
			None => gpu.clear(scratch),
		}
		gpu.draw_plate(scratch, &panel, f.look.title, self.backing(panel.skin));
		Ok(())
	}

	/// 备好 `lowers` 叠在一起的画面，没有变化就沿用上次的，只是上面多了几层就接着叠。纹理至少覆盖 `room`。
	fn prepare_below(&mut self, gpu: &Gpu, painter: &Painter, visible: &[Rect], lowers: &[usize], room: Rect) -> Result<()> {
		let parts: Vec<_> = lowers.iter().map(|&i| (i, visible[i], self.fences[i].revision)).collect();
		if self.below.as_ref().is_some_and(|b| b.parts == parts) {
			return Ok(());
		}
		if self.live.is_some() || self.aloft.iter().any(Option::is_some) {
			self.keep_contents(gpu, painter, lowers)?;
		}
		let old = self.below.take();
		if let Some(b) = old.as_ref().filter(|b| !b.parts.is_empty() && parts.starts_with(&b.parts) && b.area.encloses(room)) {
			self.stack(gpu, painter, visible, &lowers[b.parts.len()..], (&b.layer, b.area), true)?;
			self.below = old.map(|b| Below { parts, ..b });
			return Ok(());
		}
		let layer = reserve(gpu, old.map(|b| b.layer), room.width(), room.height())?;
		let area = Rect::new(room.left, room.top, layer.width, layer.height);
		gpu.clear(&layer);
		self.stack(gpu, painter, visible, lowers, (&layer, area), true)?;
		self.below = Some(Below { layer, area, parts });
		Ok(())
	}

	/// 把这几个分区的图标和文字各画成一张纹理留着，已经有的不用再画。
	///
	/// 动态壁纸每来一帧下层都要重新叠，图标和文字却没有变，重画它们比画玻璃还费 CPU。只在播放时留，平时不多占内存。
	fn keep_contents(&mut self, gpu: &Gpu, painter: &Painter, lowers: &[usize]) -> Result<()> {
		for &i in lowers {
			let f = &mut self.fences[i];
			if f.kept.is_none() {
				let size = (f.whole().width(), f.whole().height());
				let layer = gpu.create_temporary_layer(size.0, size.1)?;
				let region = Region { at: (0, 0), clip: Rect::new(0, 0, size.0, size.1) };
				painter.paint(gpu, &layer.texture.cast()?, &region, true, &f.content(&self.metrics, self.line))?;
				f.kept = Some(layer);
			}
		}
		Ok(())
	}

	/// 把几个分区从下到上叠到纹理已有的画面上，每层玻璃都能透出它下面的。
	///
	/// `use_kept` 为真时，图标和文字有留着的就直接用。
	fn stack(&self, gpu: &Gpu, painter: &Painter, visible: &[Rect], order: &[usize], (layer, area): (&gpu::Layer, Rect), use_kept: bool) -> Result<()> {
		let surface: IDXGISurface = layer.texture.cast()?;
		for &i in order {
			let inner = visible[i].offset(-area.left, -area.top);
			let outer = inner.inflate(self.fences[i].metrics(&self.metrics).margin);
			self.paint_panel(gpu, visible[i], i, Some(&Stack { view: &layer.view, area }))?;
			let scratch = self.scratch.get(gpu)?;
			gpu.draw_layer(layer, &scratch.view, (scratch.width, scratch.height), (outer.left, outer.top), outer);
			let f = &self.fences[i];
			// 卷起一半时只画看得见的部分，布局仍按展开时的大小算。
			let (whole, shown) = (f.whole(), visible[i]);
			if let Some(kept) = f.kept.as_ref().filter(|_| use_kept) {
				gpu.draw_layer(layer, &kept.view, (kept.width, kept.height), (whole.left - area.left, whole.top - area.top), inner);
				continue;
			}
			let region = Region { at: (inner.left, inner.top), clip: shown.offset(-whole.left, -whole.top) };
			painter.paint(gpu, &surface, &region, false, &f.content(&self.metrics, self.line))?;
		}
		Ok(())
	}

	/// 拖动和动画都结束后，叠放画面不再需要，先放掉。
	pub fn release_below(&mut self, gpu: &Gpu) -> Result<()> {
		self.fences.iter_mut().for_each(|f| f.kept = None);
		if self.below.take().is_some() {
			gpu.reclaim()?;
		}
		Ok(())
	}

	/// 画玻璃的草稿还留着。
	pub fn has_scratch(&self) -> bool {
		self.scratch.layer.get().is_some()
	}

	/// 停下来一阵子以后，草稿也用不着了。返回有没有放掉。
	pub fn release_scratch(&mut self) -> bool {
		self.scratch.layer.take().is_some()
	}

	/// 选框画在哪里，空的是收起。`fence` 是在哪个分区里框选，它在置顶的窗口里时选框也要在那里。返回有没有变。
	pub fn show_marquee(&mut self, gpu: &Gpu, fence: Option<usize>, area: Option<Rect>) -> Result<bool> {
		let Some(area) = area.filter(|a| !a.is_empty()) else {
			return Ok(self.marquee.take().is_some());
		};
		let front = self.front.root.as_ref().filter(|_| fence.is_some_and(|f| self.fences[f].lifted)).map(|r| &r.1);
		// 置顶的窗口里用窗口自己的坐标。
		let place = if front.is_some() { area.offset(-self.area.left, -self.area.top) } else { area };
		if self.marquee.is_none() {
			self.marquee = Some(match front {
				Some(root) => Marquee::new(gpu, root)?,
				None => Marquee::new(gpu, self.sky()?)?,
			});
		}
		self.marquee.as_mut().map_or(Ok(false), |m| m.place(gpu, place, self.metrics.border))
	}

	/// 选框现在画在哪里，没有时为空。
	pub fn marquee(&self) -> Option<Rect> {
		self.marquee.as_ref().map(Marquee::placed)
	}

	/// 拖着 `fence` 时的提示线，画在它所在的那一层窗口里。返回有没有变。
	pub fn show_guides(&mut self, gpu: &Gpu, fence: usize, mut guides: Vec<Guide>) -> Result<bool> {
		if guides.is_empty() {
			return Ok(self.hide_guides());
		}
		let front = self.front.root.as_ref().filter(|_| self.fences[fence].lifted).map(|r| &r.1);
		if front.is_some() {
			guides.iter_mut().for_each(|g| *g = g.offset(-self.area.left, -self.area.top));
		}
		if self.guides.is_none() {
			self.guides = Some(match front {
				Some(root) => Guides::new(gpu, root)?,
				None => Guides::new(gpu, self.sky()?)?,
			});
		}
		self.guides.as_mut().map_or(Ok(false), |g| g.show(gpu, guides, self.metrics.scale))
	}

	/// 收起提示线，返回原来有没有。
	pub fn hide_guides(&mut self) -> bool {
		self.guides.take().is_some()
	}

	/// 画着的提示线，检查用。
	pub fn guides(&self) -> &[Guide] {
		self.guides.as_ref().map_or(&[], Guides::shown)
	}

	/// 这个位置是什么。分区都藏着时只有桌面。
	pub fn hit(&self, point: Point) -> Hit {
		if self.veiled { Hit::Desktop } else { hit_test(&self.order, &self.shapes(), self.area, point) }
	}

	/// 全部分区一起淡入或者淡出，藏着时不接鼠标。`slowly` 为假时马上到位。返回有没有变。
	pub fn veil(&mut self, gpu: &Gpu, hidden: bool, slowly: bool) -> Result<bool> {
		if self.veiled == hidden {
			return Ok(false);
		}
		self.veiled = hidden;
		for root in std::iter::once(&self.zones).chain(self.front.root.as_ref().map(|r| &r.1)) {
			crate::loose::fade(gpu, root, hidden, slowly)?;
		}
		let slowly = slowly && self.fences.iter().any(|f| f.acrylic.is_some());
		self.misted = slowly.then(now);
		(0..self.fences.len()).for_each(|i| self.seat(i));
		self.update_region();
		Ok(true)
	}

	pub const fn veiled(&self) -> bool {
		self.veiled
	}

	/// 完全显示出来以后去掉淡入的效果，不然合成器要一直多留一张中间画面。
	pub fn settle(&self) -> Result<()> {
		if !self.veiled {
			for root in std::iter::once(&self.zones).chain(self.front.root.as_ref().map(|r| &r.1)) {
				unsafe { root.SetEffect(None)? };
			}
		}
		self.loose.settle()
	}

	/// 临时用置顶的窗口接住整个显示器上的鼠标。
	pub fn catch(&mut self, on: bool) {
		if std::mem::replace(&mut self.catching, on) == on {
			return;
		}
		self.update_region();
		let input = self.front.input;
		let show = |after| unsafe { SetWindowPos(input, Some(after), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_SHOWWINDOW) };
		if on {
			// 任务栏上松开的也要接住。
			let _ = exactly(|| show(HWND_TOPMOST));
		} else if self.front.shown {
			let _ = show(HWND_TOP);
		} else {
			let _ = unsafe { ShowWindow(input, SW_HIDE) };
		}
	}

	/// 提到最上层，临时展开的除外，它们总在别的上面。
	pub fn bring_to_front(&mut self, index: usize) -> Result<()> {
		let raised: Vec<bool> = self.fences.iter().map(|f| f.lifted).collect();
		let order = raise(&self.order, index, &raised);
		if order == self.order {
			return Ok(());
		}
		let bounds = self.drawn();
		// 原来压在它上面的分区不再透出它，也要重画。
		self.changed.extend(repaint_order(&self.order, &bounds, &bounds, &[index]));
		unsafe { self.root_of(index).RemoveVisual(&self.fences[index].visual)? };
		self.order = order;
		self.attach(index)
	}

	/// 临时展开的分区搬到置顶的窗口里，盖住别的程序。
	pub fn lift(&mut self, gpu: &Gpu, index: usize) -> Result<()> {
		if self.fences[index].lifted {
			return Ok(());
		}
		if self.front.root.is_none() {
			self.front.root = Some(unsafe {
				let target = gpu.composition.CreateTargetForHwnd(self.front.canvas, true)?;
				let root: IDCompositionVisual = gpu.composition.CreateVisual()?.cast()?;
				target.SetRoot(&root)?;
				(target, root)
			});
		}
		self.move_between(index, true)?;
		if !std::mem::replace(&mut self.front.shown, true) {
			for window in [self.front.canvas, self.front.input] {
				unsafe { SetWindowPos(window, Some(HWND_TOP), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_SHOWWINDOW)? };
			}
		}
		Ok(())
	}

	/// 正盖着应用的那一对窗口，先画面后鼠标。没有显示就没有。
	pub fn front_windows(&self) -> Vec<HWND> {
		if self.front.shown { vec![self.front.canvas, self.front.input] } else { Vec::new() }
	}

	/// 收起以后放回原来的窗口。
	pub fn lower(&mut self, index: usize) -> Result<()> {
		if self.fences[index].lifted { self.move_between(index, false) } else { Ok(()) }
	}

	fn move_between(&mut self, index: usize, lifted: bool) -> Result<()> {
		unsafe { self.root_of(index).RemoveVisual(&self.fences[index].visual)? };
		self.fences[index].lifted = lifted;
		let raised: Vec<bool> = self.fences.iter().map(|f| f.lifted).collect();
		let bounds = self.drawn();
		self.changed.extend(repaint_order(&self.order, &bounds, &bounds, &[index]));
		self.order = raise(&self.order, index, &raised);
		self.attach(index)
	}

	/// 置顶的窗口里没有分区了就藏起来。要等分区搬回去的画面真的上了屏幕再藏，不然会闪一下。
	pub fn rest_front(&mut self) {
		if self.front.shown && !self.catching && !self.fences.iter().any(|f| f.lifted) {
			self.front.shown = false;
			for window in [self.front.input, self.front.canvas] {
				let _ = unsafe { ShowWindow(window, SW_HIDE) };
			}
		}
	}

	/// 把分区 `from` 的标签全部接到 `to` 后面，当前标签是 `from` 原来的那个。返回 `to` 的新编号。
	pub fn merge(&mut self, gpu: &Gpu, painter: &Painter, from: usize, to: usize) -> Result<usize> {
		let above = self.above(from);
		let dragged = self.take_out(gpu, painter, from)?;
		self.changed.extend(above);
		let to = if to > from { to - 1 } else { to };
		self.bring_to_front(to)?;
		self.mark(to);
		let f = &mut self.fences[to];
		f.put_away();
		let Style { edge, bare, hides, .. } = *f.style();
		f.active = f.tabs.len() + dragged.active;
		// 标题栏的位置和显示跟着并进去的分区。
		f.tabs.extend(dragged.tabs.into_iter().map(|mut t| {
			(t.style.edge, t.style.bare, t.style.hides) = (edge, bare, hides);
			t
		}));
		self.reflow(painter, to);
		Ok(to)
	}

	/// 拿走一个分区，后面的编号都往前挪一个。不重画原来透出它的分区，由调用方决定要不要。
	fn take_out(&mut self, gpu: &Gpu, painter: &Painter, index: usize) -> Result<Fence> {
		// 编号会变，按旧编号记下的先画完。
		self.flush(gpu, painter)?;
		let fence = self.fences.remove(index);
		self.shown.remove(index);
		self.order = without(&self.order, index);
		if let Some(below) = &mut self.below {
			// 编号变了，叠好的画面不能再按编号对。
			below.parts.clear();
		}
		let root = self.front.root.as_ref().filter(|_| fence.lifted).map_or(&self.zones, |r| &r.1);
		unsafe { root.RemoveVisual(&fence.visual)? };
		Ok(fence)
	}

	/// 压在这个分区上面、透出它的分区，编号按拿走它以后算。
	fn above(&self, index: usize) -> Vec<usize> {
		let bounds = self.drawn();
		repaint_order(&self.order, &bounds, &bounds, &[index]).into_iter().filter(|&i| i != index).map(|i| if i > index { i - 1 } else { i }).collect()
	}

	/// 新建一个分区，放在最上层。返回它的编号。
	pub fn add(&mut self, gpu: &Gpu, painter: &Painter, plan: Plan) -> Result<usize> {
		let fence = create_fence(gpu, painter, &self.metrics, plan)?;
		self.scratch.fit(fence.surfaces.room, fence.surfaces.margin);
		let new = self.fences.len();
		self.shown.push(fence.drawn());
		self.fences.push(fence);
		let raised: Vec<bool> = self.fences.iter().map(|f| f.lifted).collect();
		self.order.push(new);
		self.order = raise(&self.order, new, &raised);
		self.attach(new)?;
		self.mark_content(new, None);
		self.changed.push(new);
		Ok(new)
	}

	/// 去掉一个分区，返回它的标签。
	pub fn remove(&mut self, gpu: &Gpu, painter: &Painter, index: usize) -> Result<Vec<Tab>> {
		self.give(gpu, painter, index).map(|fence| fence.tabs)
	}

	/// 拿走一个分区，准备交给别的显示器。
	pub fn give(&mut self, gpu: &Gpu, painter: &Painter, index: usize) -> Result<Fence> {
		let above = self.above(index);
		let fence = self.take_out(gpu, painter, index)?;
		self.changed.extend(above);
		Ok(fence)
	}

	/// 接过别的显示器的分区，放在最上层，展开、收着和玻璃的动效都接着原来的。返回它的编号。
	pub fn receive(&mut self, gpu: &Gpu, painter: &Painter, from: Fence) -> Result<usize> {
		let Fence { tabs, active, bounds, rolled_up, collapsed, locked, collapse_at, buttons, fade_at, motion, look, lifted, chosen, acrylic, .. } = from;
		let index = self.add(gpu, painter, Plan { tabs, active, bounds, rolled_up, locked })?;
		let f = &mut self.fences[index];
		(f.collapsed, f.collapse_at, f.buttons, f.fade_at, f.motion, f.look, f.chosen, f.acrylic) = (collapsed, collapse_at, buttons, fade_at, motion, look, chosen, acrylic);
		let frame = f.frame(&self.metrics);
		f.extent = if collapsed { frame.strip() } else { frame.extent() };
		if lifted {
			self.lift(gpu, index)?;
		}
		self.reflow(painter, index);
		Ok(index)
	}

	/// 把第 `tab` 个标签拆成独立的分区，放在最上层的 `bounds` 处。返回它的编号。
	pub fn detach(&mut self, gpu: &Gpu, painter: &Painter, index: usize, tab: usize, bounds: Rect) -> Result<usize> {
		let taken = self.take_tab(painter, index, tab);
		let rolled_up = self.fences[index].rolled_up;
		self.add(gpu, painter, Plan { tabs: vec![taken], active: 0, bounds, rolled_up, locked: false })
	}

	/// 从标签组里拿走第 `tab` 个，剩下的至少还有一个。
	pub fn take_tab(&mut self, painter: &Painter, index: usize, tab: usize) -> Tab {
		let f = &mut self.fences[index];
		f.put_away();
		let taken = f.tabs.remove(tab);
		f.active = active_after(f.active, tab, f.tabs.len());
		self.reflow(painter, index);
		taken
	}

	/// 分区的视觉对象放在哪个窗口里。
	fn root_of(&self, index: usize) -> &IDCompositionVisual {
		self.front.root.as_ref().filter(|_| self.fences[index].lifted).map_or(&self.zones, |r| &r.1)
	}

	/// 按叠放顺序把视觉对象加在下面那个分区的正上方。
	fn attach(&self, index: usize) -> Result<()> {
		let (visual, lifted, root) = (&self.fences[index].visual, self.fences[index].lifted, self.root_of(index));
		match self.order.iter().copied().take_while(|&i| i != index).filter(|&i| self.fences[i].lifted == lifted).last() {
			Some(below) => unsafe { root.AddVisual(visual, true, &self.fences[below].visual) },
			// 下面没有分区。这时它是这一层里唯一的，放到最上面，盖住空壳和液桥。
			None => unsafe { root.AddVisual(visual, false, None) },
		}
	}

	/// 拖着本程序的东西时整个显示器都接鼠标，结束以后还原。
	pub fn capture(&mut self, on: bool) {
		self.capture = on;
		self.update_region();
	}

	/// 按分区和图标当前的位置更新可以接鼠标的范围，其余地方直接落到桌面。位置没变就不动。
	pub fn update_region(&mut self) {
		let wanted = if self.capture {
			(vec![(self.area, 0)], Vec::new())
		} else {
			let icons = if self.loose.hidden() { Vec::new() } else { self.loose.icons().iter().map(|i| i.bounds).collect() };
			(self.reach(false), icons)
		};
		if self.region != wanted {
			Self::shape_window(self.input, self.area, &wanted);
			self.region = wanted;
		}
		let wanted = if self.catching { (vec![(self.area, 0)], Vec::new()) } else { (self.reach(true), Vec::new()) };
		if self.front.region != wanted {
			// 它盖在别的程序上面，只留刚好包住分区的大小：铺满屏幕的置顶窗口会被动态壁纸软件当成全屏的程序。
			let around = wanted.0.iter().map(|r| r.0).reduce(Rect::union).unwrap_or(Rect::new(self.area.left, self.area.top, 1, 1));
			let flags = SWP_NOZORDER | SWP_NOACTIVATE | SWP_NOREDRAW | SWP_NOCOPYBITS;
			let _ = unsafe { SetWindowPos(self.front.input, None, around.left, around.top, around.width(), around.height(), flags) };
			Self::shape_window(self.front.input, around, &wanted);
			self.front.region = wanted;
		}
	}

	/// 分区能接鼠标的范围。正在展开的先按展开以后算，鼠标追着边走时不会漏到桌面上。
	fn reach(&self, lifted: bool) -> Vec<(Rect, i32)> {
		if self.veiled {
			return Vec::new();
		}
		let reach = |f: &Fence| f.roll.map_or(f.extent, |r| r.to.max(f.extent));
		self.fences.iter().filter(|f| f.lifted == lifted).map(|f| (reveal(f.whole(), f.style().edge, reach(f)), (f.metrics(&self.metrics).radius * 2.0) as i32)).collect()
	}

	/// 把接鼠标的窗口裁成这些形状，`area` 是窗口的范围。
	fn shape_window(window: HWND, area: Rect, (fences, icons): &Reach) {
		unsafe {
			let all = CreateRectRgn(0, 0, 0, 0);
			for (r, corner) in fences.iter().copied().chain(icons.iter().map(|&r| (r, 0))) {
				let r = r.offset(-area.left, -area.top);
				// 圆角区域的右边和下边不含在内，要多给一像素。
				let one = if corner > 0 { CreateRoundRectRgn(r.left, r.top, r.right + 1, r.bottom + 1, corner, corner) } else { CreateRectRgn(r.left, r.top, r.right, r.bottom) };
				CombineRgn(Some(all), Some(all), Some(one), RGN_OR);
				let _ = DeleteObject(one.into());
			}
			// 成功后区域归系统所有。
			if SetWindowRgn(window, Some(all), false) == 0 {
				let _ = DeleteObject(all.into());
			}
		}
	}

	/// `front` 那一层最上面的一块玻璃分区里的标题、图标和文字，没画的地方是透明的，还有它在屏幕上的左上角。
	pub fn face(&self, gpu: &Gpu, painter: &Painter, front: bool) -> Result<Option<(gpu::Layer, Point)>> {
		let Some(f) = self.order.iter().rev().map(|&i| &self.fences[i]).find(|f| f.lifted == front && !f.away()).filter(|f| f.skin().glass() && f.visible() == f.whole()) else {
			return Ok(None);
		};
		let whole = f.whole();
		let layer = gpu.create_temporary_layer(whole.width(), whole.height())?;
		gpu.clear(&layer);
		let clip = Rect::new(0, 0, layer.width, layer.height);
		painter.paint(gpu, &layer.texture.cast()?, &Region { at: (0, 0), clip }, false, &f.content(&self.metrics, self.line))?;
		Ok(Some((layer, Point { x: whole.left, y: whole.top })))
	}

	/// 把一个分区单独画在深色底上，不碰屏幕，只用来看画得对不对。`backed` 时连背景一起画。
	pub fn sketch(&self, gpu: &Gpu, painter: &Painter, fence: usize, backed: bool) -> Result<gpu::Layer> {
		let f = &self.fences[fence];
		let layer = gpu.create_layer(f.whole().width(), f.whole().height())?;
		unsafe { gpu.context.ClearRenderTargetView(&layer.target, &[0.16, 0.2, 0.28, 1.0]) };
		if backed {
			let (whole, shown, margin) = (f.whole(), f.visible(), f.metrics(&self.metrics).margin);
			self.paint_panel(gpu, shown, fence, None)?;
			let outer = shown.offset(-whole.left, -whole.top).inflate(margin);
			let scratch = self.scratch.get(gpu)?;
			gpu.draw_layer(&layer, &scratch.view, (scratch.width, scratch.height), (outer.left, outer.top), outer);
		}
		let clip = Rect::new(0, 0, layer.width, layer.height);
		painter.paint(gpu, &layer.texture.cast()?, &Region { at: (0, 0), clip }, false, &f.content(&self.metrics, self.line))?;
		Ok(layer)
	}

	/// 把壁纸和全部分区叠成一张图，只用来检查画面。
	pub fn compose(&self, gpu: &Gpu, painter: &Painter) -> Result<gpu::Layer> {
		let size = (self.area.width(), self.area.height());
		let whole = Rect::new(0, 0, size.0, size.1);
		let fences = gpu.create_layer(size.0, size.1)?;
		gpu.clear(&fences);
		let order: Vec<usize> = self.order.iter().copied().filter(|&i| !self.fences[i].away()).collect();
		self.stack(gpu, painter, &self.visible(), &order, (&fences, self.area), false)?;
		let picture = gpu.create_layer(size.0, size.1)?;
		if let Some(paper) = self.paper() {
			gpu.draw_paper(&picture, paper, self.area)?;
		}
		self.loose.compose(painter, &picture.texture.cast()?)?;
		gpu.draw_layer(&picture, &fences.view, size, (0, 0), whole);
		Ok(picture)
	}
}

/// 画玻璃用的草稿，放得下最大的分区。用到才建，停下来一阵子就放掉。
struct Scratch {
	size: (i32, i32),
	layer: OnceCell<gpu::Layer>,
}

impl Scratch {
	/// 放得下这么大的分区，不够大就换一张。
	fn fit(&mut self, room: (i32, i32), margin: i32) {
		let size = (self.size.0.max(room.0 + 2 * margin), self.size.1.max(room.1 + 2 * margin));
		if size != self.size {
			*self = Self { size, layer: OnceCell::new() };
		}
	}

	fn get(&self, gpu: &Gpu) -> Result<&gpu::Layer> {
		if self.layer.get().is_none() {
			// 带共享标志才能整块归还，见 `create_temporary_layer`。
			let _ = self.layer.set(gpu.create_temporary_layer(self.size.0, self.size.1)?);
		}
		Ok(self.layer.get().expect("刚建好"))
	}
}

/// 取一张至少这么大的纹理。尺寸按 64 取整，拖动时不必每帧重建。
fn reserve(gpu: &Gpu, old: Option<gpu::Layer>, width: i32, height: i32) -> Result<gpu::Layer> {
	let round = |v: i32| (v + 63) / 64 * 64;
	match old {
		Some(layer) if layer.width >= width && layer.height >= height && layer.width * layer.height <= 4 * round(width) * round(height) => Ok(layer),
		_ => gpu.create_temporary_layer(round(width), round(height)),
	}
}

fn create_fence(gpu: &Gpu, painter: &Painter, metrics: &Metrics, plan: Plan) -> Result<Fence> {
	let Plan { tabs, active, bounds, rolled_up, locked } = plan;
	let surfaces = Surfaces::new(gpu, (bounds.width(), bounds.height()), tabs[active].skin.margin(metrics.scale))?;
	let (visual, glass_visual, content_visual) = unsafe {
		let visual = gpu.composition.CreateVisual()?;
		let glass_visual = gpu.composition.CreateVisual()?;
		glass_visual.SetContent(&surfaces.glass)?;
		let content_visual = gpu.composition.CreateVisual()?;
		content_visual.SetContent(&surfaces.content)?;
		visual.AddVisual(&glass_visual, false, None)?;
		visual.AddVisual(&content_visual, true, &glass_visual)?;
		(visual, glass_visual, content_visual)
	};
	let mut fence = Fence {
		tabs,
		active,
		bounds,
		fitted: None,
		rolled_up,
		collapsed: rolled_up,
		locked,
		roll: None,
		extent: 0,
		flow: Flow::default(),
		open: None,
		strips: Vec::new(),
		locks: Vec::new(),
		crumbs: Vec::new(),
		scrolling: None,
		hover: None,
		buttons: 0.0,
		fade_at: None,
		bar: Fade::default(),
		bar_shown: 0.0,
		grabbed: None,
		collapse_at: None,
		peek_at: None,
		slide: None,
		hint: None,
		highlight: None,
		bared: false,
		marker: None,
		chosen: false,
		motion: Motion::default(),
		look: Look::default(),
		painted: 0,
		revision: 0,
		lifted: false,
		yielded: false,
		gone: false,
		roomy: false,
		visual,
		glass_visual,
		content_visual,
		surfaces,
		acrylic: None,
		kept: None,
	};
	let frame = fence.frame(metrics);
	fence.extent = if rolled_up { frame.strip() } else { frame.extent() };
	fence.reflow(painter, metrics);
	Ok(fence)
}
