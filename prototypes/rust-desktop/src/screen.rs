//! 一个显示器上的窗口、分区和它们的视觉对象。

use windows::Win32::Foundation::{HWND, POINT, RECT};
use windows::Win32::Graphics::Direct2D::Common::D2D_RECT_F;
use windows::Win32::Graphics::DirectComposition::{IDCompositionSurface, IDCompositionTarget, IDCompositionVisual, IDCompositionVisual2};
use windows::Win32::Graphics::Dxgi::IDXGISurface;
use windows::Win32::Graphics::Gdi::{CombineRgn, CreateRectRgn, CreateRoundRectRgn, DeleteObject, RGN_OR, SetWindowRgn};
use windows::core::{Interface, Result};

use crate::content::{Content, Highlight, Painter, Region};
use crate::gpu::{self, Gpu, Stack, Wallpaper};
use crate::loose::Layer;
use crate::metrics::now;
use crate::model::{Metrics, Point, Rect, Roll, Spot, active_after, layers_below, raise, repaint_order, without};
use crate::motion::{self, Look, Motion, Scene, Vec4};
use crate::scene::{Item, Tab};

pub struct Fence {
	/// 合并在一起的标签，至少一个。只有当前标签的内容画在表面上。
	pub tabs: Vec<Tab>,
	pub active: usize,
	/// 展开时的屏幕范围。
	pub bounds: Rect,
	pub collapsed: bool,
	pub roll: Option<Roll>,
	/// 当前看得见的高度，卷起动画期间逐帧变化。
	pub height: i32,
	/// 当前标签的滚动动画，从哪里滚到哪里。
	pub scrolling: Option<Roll>,
	pub hover: Option<Spot>,
	pub highlight: Option<Highlight>,
	/// 拖着图标时的插入标记，坐标相对分区左上角。
	pub marker: Option<Rect>,
	pub motion: Motion,
	/// 玻璃现在的样子。
	pub look: Look,
	/// 玻璃画过几次，检查有没有多画用。
	pub painted: u64,
	/// 内容或玻璃的样子每变一次加一，叠放画面据此判断要不要重新合成。
	revision: u64,
	visual: IDCompositionVisual2,
	content_visual: IDCompositionVisual2,
	glass_surface: IDCompositionSurface,
	content_surface: IDCompositionSurface,
	/// 合成表面里上次写到的高度，变矮时要把多出来的部分清掉。
	uploaded: i32,
	/// 图标和文字的画面，只在播放动态壁纸、并且压在别的分区下面时才有。
	kept: Option<gpu::Layer>,
}

impl Fence {
	pub const fn visible(&self) -> Rect {
		self.bounds.with_height(self.height)
	}

	/// 展开时的大小。
	pub const fn size(&self) -> (i32, i32) {
		(self.bounds.width(), self.bounds.height())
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

	/// 换成第 `index` 个标签。内容由调用方重画。
	pub fn activate(&mut self, index: usize) {
		self.put_away();
		self.active = index;
	}

	/// 把第 `from` 个标签挪到第 `to` 个，当前标签还是原来那个。
	pub fn move_tab(&mut self, from: usize, to: usize) {
		let active = self.tab().number;
		let tab = self.tabs.remove(from);
		self.tabs.insert(to, tab);
		self.active = self.tabs.iter().position(|t| t.number == active).expect("只换了顺序");
	}

	fn content(&self) -> Content<'_> {
		Content { tabs: &self.tabs, active: self.active, hover: self.hover, highlight: self.highlight, marker: self.marker, collapsed: self.collapsed }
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

pub struct Screen {
	/// 只负责显示，鼠标整个穿透。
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
	/// 静态壁纸。
	wallpaper: Wallpaper,
	/// 动态壁纸现在的画面，没有时用静态的。
	live: Option<Wallpaper>,
	/// 内容画过几次，检查播放动态壁纸时有没有多画用。
	pub contents: u64,
	/// 画玻璃的草稿，所有分区共用一张，画完复制进各自的合成表面。
	scratch: gpu::Layer,
	below: Option<Below>,
	root: IDCompositionVisual,
	_target: IDCompositionTarget,
	/// 上次画出来的范围，用来判断上层玻璃要不要跟着重画。
	shown: Vec<Rect>,
	/// 现在能接鼠标的范围是按哪些位置算的，前面是分区，后面是图标。
	region: (Vec<Rect>, Vec<Rect>),
	/// 正拖着本程序的东西，整个显示器都要接住，不能落到资源管理器藏着的图标列表上。
	capture: bool,
	/// 玻璃或位置变了、还没画的分区。
	changed: Vec<usize>,
	/// 内容里还没画的几块，空的是整个分区。能透出它们的上层玻璃也要重画。
	touched: Vec<(usize, Option<Rect>)>,
}

/// 建一个显示器所需的窗口和位置。
pub struct Setup {
	pub canvas: HWND,
	pub input: HWND,
	pub area: Rect,
	pub work: Rect,
	pub metrics: Metrics,
}

/// 要建的一个分区。
pub struct Plan {
	pub tabs: Vec<Tab>,
	pub active: usize,
	pub bounds: Rect,
	pub collapsed: bool,
}

impl Screen {
	pub fn new(gpu: &Gpu, painter: &Painter, setup: Setup, wallpaper: Wallpaper, plans: Vec<Plan>) -> Result<Self> {
		let Setup { canvas, input, area, work, metrics } = setup;
		let (target, root) = unsafe {
			let target = gpu.composition.CreateTargetForHwnd(canvas, true)?;
			let root: IDCompositionVisual = gpu.composition.CreateVisual()?.cast()?;
			target.SetRoot(&root)?;
			(target, root)
		};
		let fences = plans.into_iter().map(|plan| create_fence(gpu, &metrics, plan)).collect::<Result<Vec<_>>>()?;
		let loose = Layer::new(gpu, area)?;
		unsafe { root.AddVisual(&loose.visual, true, None)? };
		let mut screen = Self {
			canvas,
			input,
			area,
			work,
			metrics,
			order: (0..fences.len()).collect(),
			shown: fences.iter().map(Fence::visible).collect(),
			scratch: {
				let size = |f: fn(&Fence) -> i32| fences.iter().map(f).max().unwrap_or(1) + 2 * metrics.margin;
				gpu.create_layer(size(|f| f.bounds.width()), size(|f| f.bounds.height()))?
			},
			below: None,
			changed: (0..fences.len()).collect(),
			touched: Vec::new(),
			region: Default::default(),
			capture: false,
			loose,
			fences,
			wallpaper,
			live: None,
			contents: 0,
			root,
			_target: target,
		};
		for i in 0..screen.fences.len() {
			screen.mark_content(i, None);
			screen.put_on_top(i, i.checked_sub(1))?;
		}
		screen.update_looks(painter, now(), None, None);
		screen.flush(gpu, painter)?;
		screen.update_region();
		Ok(screen)
	}

	pub fn visible(&self) -> Vec<Rect> {
		self.fences.iter().map(Fence::visible).collect()
	}

	/// 玻璃现在透出的壁纸。
	pub fn paper(&self) -> &Wallpaper {
		self.live.as_ref().unwrap_or(&self.wallpaper)
	}

	/// 换动态壁纸的画面，空的是换回静态壁纸，全部玻璃都要重画。
	pub fn show_live(&mut self, paper: Option<Wallpaper>) {
		self.live = paper;
		for (index, fence) in self.fences.iter_mut().enumerate() {
			fence.revision += 1;
			self.changed.push(index);
		}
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
	fn paint_content(&self, painter: &Painter, index: usize, parts: &[Option<Rect>]) -> Result<()> {
		let f = &self.fences[index];
		let size = f.size();
		let whole = Rect::new(0, 0, size.0, size.1);
		let parts: Vec<Rect> = parts.iter().copied().collect::<Option<_>>().unwrap_or_else(|| vec![whole]);
		for (i, part) in parts.iter().enumerate() {
			let Some(clip) = part.intersect(whole).filter(|_| !parts[..i].contains(part)) else {
				continue;
			};
			let area = RECT { left: clip.left, top: clip.top, right: clip.right, bottom: clip.bottom };
			let mut origin = POINT::default();
			unsafe {
				let surface: IDXGISurface = f.content_surface.BeginDraw(Some(&area), &mut origin)?;
				let painted = painter.paint(&surface, &Region { at: (origin.x, origin.y), size, clip }, true, &self.metrics, &f.content());
				f.content_surface.EndDraw()?;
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
	pub fn update_looks(&mut self, painter: &Painter, at: f64, cursor: Option<Point>, over: Option<usize>) -> bool {
		let areas = self.visible();
		let mut running = false;
		for index in 0..self.fences.len() {
			let scene = self.scene(painter, &areas, index, cursor, over == Some(index));
			let f = &mut self.fences[index];
			let (look, moving) = f.motion.look(&scene, at);
			running |= moving;
			if look != f.look {
				f.look = look;
				f.revision += 1;
				self.changed.push(index);
			}
		}
		running
	}

	fn scene(&self, painter: &Painter, areas: &[Rect], index: usize, cursor: Option<Point>, over: bool) -> Scene {
		let (f, m) = (&self.fences[index], &self.metrics);
		let (size, scale, scroll) = (f.size(), m.scale, f.tab().scroll);
		let most = if f.height > m.title { m.max_scroll(size, f.items().len()) } else { 0 };
		let edge = |more: bool| if more { 0.5 } else { 0.0 };
		let (mut icon, mut tint) = (Vec4::default(), [0.0; 3]);
		if let Some(Spot::Item(item)) = f.hover
			&& let Some(place) = f.items()[item].icon
		{
			let area = m.picture(m.cell(size.0, item).offset(0, -scroll));
			if area.intersect(m.body(size)).is_some() {
				let (width, margin) = (m.icon as f32, m.margin as f32);
				icon = [margin + area.left as f32 + width / 2.0, margin + area.top as f32 + width / 2.0, width.max(24.0 * scale), 0.55];
				tint = painter.icon_tint(m.icon, place);
			}
		}
		Scene {
			scale,
			place: (f.bounds.left, f.bounds.top),
			over,
			pointer: cursor.map(|p| self.local(index, p)),
			approach: cursor.filter(|_| !over).map_or(0.0, |p| motion::approach(areas[index], p, scale)),
			target: f.highlight.is_some(),
			scroll: if most > 0 { [(m.margin + m.title) as f32, (m.margin + size.1) as f32, edge(scroll > 0), edge(scroll < most)] } else { Vec4::default() },
			icon,
			tint,
			capsule: if f.tabs.len() > 1 { self.capsule(index) } else { Vec4::default() },
			near: motion::neighbor(index, areas, scale),
		}
	}

	/// 当前标签的胶囊在玻璃画面里的位置。
	fn capsule(&self, index: usize) -> Vec4 {
		let (f, m) = (&self.fences[index], &self.metrics);
		let r = m.tab_face(m.tab(f.bounds.width(), f.tabs.len(), f.active)).offset(m.margin, m.margin);
		[r.left as f32, r.top as f32, r.right as f32, r.bottom as f32]
	}

	/// 屏幕上的一点在这个分区的玻璃画面里的位置。
	pub fn local(&self, index: usize, point: Point) -> [f32; 2] {
		let (f, margin) = (&self.fences[index], self.metrics.margin);
		[(point.x - f.bounds.left + margin) as f32, (point.y - f.bounds.top + margin) as f32]
	}

	/// 画完所有变化：变了的分区的玻璃和位置，以及能透出它们的上层玻璃，每块只画一次。没有变化时返回假。
	pub fn flush(&mut self, gpu: &Gpu, painter: &Painter) -> Result<bool> {
		let loose = self.loose.flush(gpu, painter)?;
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
			self.paint_content(painter, index, &parts)?;
		}
		let after = self.visible();
		let mut list = repaint_order(&self.order, &self.shown, &after, &changed);
		for (index, _) in touched {
			list.extend(repaint_order(&self.order, &self.shown, &after, &[index]).into_iter().filter(|&i| i != index));
		}
		let list: Vec<usize> = self.order.iter().copied().filter(|i| list.contains(i)).collect();
		self.paint_glasses(gpu, painter, &after, &list)?;
		for index in changed {
			let f = &self.fences[index];
			let height = f.height as f32;
			unsafe {
				f.visual.SetOffsetX2((f.bounds.left - self.area.left) as f32)?;
				f.visual.SetOffsetY2((f.bounds.top - self.area.top) as f32)?;
				f.content_visual.SetClip2(&D2D_RECT_F { left: 0.0, top: 0.0, right: f.bounds.width() as f32, bottom: height })?;
			}
		}
		self.shown = after;
		Ok(true)
	}

	/// 重画几块玻璃，`list` 从下到上排列。
	fn paint_glasses(&mut self, gpu: &Gpu, painter: &Painter, visible: &[Rect], list: &[usize]) -> Result<()> {
		let lowers: Vec<Vec<usize>> = list.iter().map(|&i| layers_below(&self.order, visible, i)).collect();
		if list.len() == self.fences.len() {
			// 全部重画时才知道谁不再压在下面，留着的图标和文字可以放掉了。
			self.fences.iter_mut().enumerate().filter(|(i, _)| !lowers.iter().flatten().any(|l| l == i)).for_each(|(_, f)| f.kept = None);
		}
		// 叠放画面一次留够位置，往上的玻璃就能接着叠，不用每块都从头来。
		let room = lowers.iter().flatten().map(|&i| visible[i].inflate(self.metrics.margin)).reduce(Rect::union).unwrap_or_default();
		for (&index, lowers) in list.iter().zip(&lowers) {
			if !lowers.is_empty() {
				self.prepare_below(gpu, painter, visible, lowers, room)?;
			}
			self.paint_glass(gpu, visible[index], index, !lowers.is_empty())?;
		}
		Ok(())
	}

	fn paint_glass(&mut self, gpu: &Gpu, bounds: Rect, index: usize, overlapping: bool) -> Result<()> {
		let margin = self.metrics.margin;
		let below = self.below.as_ref().filter(|_| overlapping).map(|b| Stack { view: &b.layer.view, area: b.area });
		gpu.draw_glass(&self.scratch, bounds, &self.metrics, self.paper(), below.as_ref(), &self.fences[index].look);
		let fence = &mut self.fences[index];
		let height = bounds.height() + 2 * margin;
		gpu.upload(&fence.glass_surface, &self.scratch, bounds.width() + 2 * margin, height.max(fence.uploaded))?;
		fence.uploaded = height;
		fence.painted += 1;
		Ok(())
	}

	/// 备好 `lowers` 叠在一起的画面，没有变化就沿用上次的，只是上面多了几层就接着叠。纹理至少覆盖 `room`。
	fn prepare_below(&mut self, gpu: &Gpu, painter: &Painter, visible: &[Rect], lowers: &[usize], room: Rect) -> Result<()> {
		let parts: Vec<_> = lowers.iter().map(|&i| (i, visible[i], self.fences[i].revision)).collect();
		if self.below.as_ref().is_some_and(|b| b.parts == parts) {
			return Ok(());
		}
		if self.live.is_some() {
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
				let size = f.size();
				let layer = gpu.create_temporary_layer(size.0, size.1)?;
				let region = Region { at: (0, 0), size, clip: Rect::new(0, 0, size.0, size.1) };
				painter.paint(&layer.texture.cast()?, &region, true, &self.metrics, &f.content())?;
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
			let outer = inner.inflate(self.metrics.margin);
			let below = Stack { view: &layer.view, area };
			gpu.draw_glass(&self.scratch, visible[i], &self.metrics, self.paper(), Some(&below), &self.fences[i].look);
			gpu.draw_layer(layer, &self.scratch.view, (self.scratch.width, self.scratch.height), (outer.left, outer.top), outer);
			let f = &self.fences[i];
			if let Some(kept) = f.kept.as_ref().filter(|_| use_kept) {
				gpu.draw_layer(layer, &kept.view, (kept.width, kept.height), (inner.left, inner.top), inner);
				continue;
			}
			// 卷起一半时只画看得见的高度，布局仍按展开时的大小算。
			let region = Region { at: (inner.left, inner.top), size: f.size(), clip: Rect::new(0, 0, inner.width(), inner.height()) };
			painter.paint(&surface, &region, false, &self.metrics, &f.content())?;
		}
		Ok(())
	}

	/// 拖动和动画都结束后，叠放画面不再需要，先放掉。
	pub fn release_below(&mut self, gpu: &Gpu) -> Result<()> {
		self.fences.iter_mut().for_each(|f| f.kept = None);
		if self.below.take().is_some() {
			gpu.reclaim(&self.scratch)?;
		}
		Ok(())
	}

	/// 刚放掉大块纹理，让驱动马上收回。
	pub fn reclaim(&self, gpu: &Gpu) -> Result<()> {
		gpu.reclaim(&self.scratch)
	}

	/// 提到最上层。
	pub fn bring_to_front(&mut self, index: usize) -> Result<()> {
		if self.order.last() == Some(&index) {
			return Ok(());
		}
		let bounds = self.visible();
		// 原来压在它上面的分区不再透出它，也要重画。
		self.changed.extend(repaint_order(&self.order, &bounds, &bounds, &[index]));
		let top = self.order.last().copied();
		self.order = raise(&self.order, index);
		unsafe { self.root.RemoveVisual(&self.fences[index].visual)? };
		self.put_on_top(index, top)
	}

	/// 把分区 `from` 的标签全部接到 `to` 后面，当前标签是 `from` 原来的那个。返回 `to` 的新编号。
	///
	/// `from` 必须在最上层，这样没有别的分区透出它，不用另外重画。
	pub fn merge(&mut self, gpu: &Gpu, painter: &Painter, from: usize, to: usize) -> Result<usize> {
		debug_assert_eq!(self.order.last(), Some(&from), "拖着的分区总在最上层");
		let dragged = self.take_out(gpu, painter, from)?;
		let to = if to > from { to - 1 } else { to };
		self.bring_to_front(to)?;
		self.mark(to);
		let f = &mut self.fences[to];
		f.put_away();
		f.active = f.tabs.len() + dragged.active;
		f.tabs.extend(dragged.tabs);
		let size = f.size();
		for tab in &mut f.tabs {
			tab.scroll = tab.scroll.min(self.metrics.max_scroll(size, tab.group.items.len()));
		}
		self.mark_content(to, None);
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
		unsafe { self.root.RemoveVisual(&fence.visual)? };
		Ok(fence)
	}

	/// 新建一个分区，放在最上层。返回它的编号。
	pub fn add(&mut self, gpu: &Gpu, plan: Plan) -> Result<usize> {
		let fence = create_fence(gpu, &self.metrics, plan)?;
		let (width, height) = (fence.bounds.width() + 2 * self.metrics.margin, fence.bounds.height() + 2 * self.metrics.margin);
		if width > self.scratch.width || height > self.scratch.height {
			self.scratch = gpu.create_layer(width.max(self.scratch.width), height.max(self.scratch.height))?;
		}
		let new = self.fences.len();
		self.shown.push(fence.visible());
		self.fences.push(fence);
		self.put_on_top(new, self.order.last().copied())?;
		self.order.push(new);
		self.mark_content(new, None);
		self.changed.push(new);
		Ok(new)
	}

	/// 去掉一个分区，返回它的标签。
	#[expect(dead_code, reason = "删除分区时用，下一步接上")]
	pub fn remove(&mut self, gpu: &Gpu, painter: &Painter, index: usize) -> Result<Vec<Tab>> {
		let bounds = self.visible();
		// 压在它上面的分区不再透出它。
		let above: Vec<usize> = repaint_order(&self.order, &bounds, &bounds, &[index]).into_iter().filter(|&i| i != index).map(|i| if i > index { i - 1 } else { i }).collect();
		let fence = self.take_out(gpu, painter, index)?;
		self.changed.extend(above);
		Ok(fence.tabs)
	}

	/// 把第 `tab` 个标签拆成独立的分区，放在最上层的 `bounds` 处。返回它的编号。
	pub fn detach(&mut self, gpu: &Gpu, index: usize, tab: usize, bounds: Rect) -> Result<usize> {
		let f = &mut self.fences[index];
		f.put_away();
		let taken = f.tabs.remove(tab);
		f.active = active_after(f.active, tab, f.tabs.len());
		let collapsed = f.collapsed;
		self.mark_content(index, None);
		self.changed.push(index);
		self.add(gpu, Plan { tabs: vec![taken], active: 0, bounds, collapsed })
	}

	/// 把视觉对象加在 `below` 的正上方，最下面的分区也压在散放图标上面。总是给出参照，不依赖参照为空时的先后约定。
	fn put_on_top(&self, index: usize, below: Option<usize>) -> Result<()> {
		let visual = &self.fences[index].visual;
		match below {
			Some(below) => unsafe { self.root.AddVisual(visual, true, &self.fences[below].visual) },
			None => unsafe { self.root.AddVisual(visual, true, &self.loose.visual) },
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
			(vec![self.area], Vec::new())
		} else {
			let icons = if self.loose.hidden() { Vec::new() } else { self.loose.icons().iter().map(|i| i.bounds).collect() };
			(self.visible(), icons)
		};
		if self.region == wanted {
			return;
		}
		unsafe {
			let all = CreateRectRgn(0, 0, 0, 0);
			let round = if self.capture { 0 } else { (self.metrics.radius * 2.0) as i32 };
			for (r, corner) in wanted.0.iter().map(|r| (r, round)).chain(wanted.1.iter().map(|r| (r, 0))) {
				let r = r.offset(-self.area.left, -self.area.top);
				// 圆角区域的右边和下边不含在内，要多给一像素。
				let one = if corner > 0 { CreateRoundRectRgn(r.left, r.top, r.right + 1, r.bottom + 1, corner, corner) } else { CreateRectRgn(r.left, r.top, r.right, r.bottom) };
				CombineRgn(Some(all), Some(all), Some(one), RGN_OR);
				let _ = DeleteObject(one.into());
			}
			// 成功后区域归系统所有。
			if SetWindowRgn(self.input, Some(all), false) == 0 {
				let _ = DeleteObject(all.into());
			}
		}
		self.region = wanted;
	}

	/// 把壁纸和全部分区叠成一张图，只用来检查画面。
	pub fn compose(&self, gpu: &Gpu, painter: &Painter) -> Result<gpu::Layer> {
		let size = (self.area.width(), self.area.height());
		let whole = Rect::new(0, 0, size.0, size.1);
		let fences = gpu.create_layer(size.0, size.1)?;
		gpu.clear(&fences);
		self.stack(gpu, painter, &self.visible(), &self.order, (&fences, self.area), false)?;
		let picture = gpu.create_layer(size.0, size.1)?;
		let paper = self.paper();
		gpu.draw_layer(&picture, &paper.view, (paper.width, paper.height), (paper.left - self.area.left, paper.top - self.area.top), whole);
		self.loose.compose(painter, &picture.texture.cast()?)?;
		gpu.draw_layer(&picture, &fences.view, size, (0, 0), whole);
		Ok(picture)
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

fn create_fence(gpu: &Gpu, metrics: &Metrics, plan: Plan) -> Result<Fence> {
	let Plan { tabs, active, bounds, collapsed } = plan;
	let outer = bounds.inflate(metrics.margin);
	let glass_surface = gpu.create_surface(outer.width(), outer.height())?;
	let content_surface = gpu.create_surface(bounds.width(), bounds.height())?;
	let (visual, content_visual) = unsafe {
		let visual = gpu.composition.CreateVisual()?;
		let glass_visual = gpu.composition.CreateVisual()?;
		glass_visual.SetContent(&glass_surface)?;
		glass_visual.SetOffsetX2(-metrics.margin as f32)?;
		glass_visual.SetOffsetY2(-metrics.margin as f32)?;
		let content_visual = gpu.composition.CreateVisual()?;
		content_visual.SetContent(&content_surface)?;
		visual.AddVisual(&glass_visual, true, None)?;
		visual.AddVisual(&content_visual, true, &glass_visual)?;
		(visual, content_visual)
	};
	Ok(Fence {
		tabs,
		active,
		bounds,
		collapsed,
		roll: None,
		height: if collapsed { metrics.title } else { bounds.height() },
		scrolling: None,
		hover: None,
		highlight: None,
		marker: None,
		motion: Motion::default(),
		look: Look::default(),
		painted: 0,
		revision: 0,
		visual,
		content_visual,
		glass_surface,
		content_surface,
		// 系统要求第一次把表面画满，卷起的分区也一样。
		uploaded: outer.height(),
		kept: None,
	})
}
