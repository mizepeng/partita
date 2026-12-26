//! 一个显示器上的窗口、分区和它们的视觉对象。

use windows::Win32::Foundation::{HWND, POINT, RECT};
use windows::Win32::Graphics::Direct2D::Common::D2D_RECT_F;
use windows::Win32::Graphics::DirectComposition::{IDCompositionSurface, IDCompositionTarget, IDCompositionVisual, IDCompositionVisual2};
use windows::Win32::Graphics::Dxgi::IDXGISurface;
use windows::Win32::Graphics::Gdi::{CombineRgn, CreateRectRgn, CreateRoundRectRgn, DeleteObject, RGN_OR, SetWindowRgn};
use windows::core::{Interface, Result};

use crate::content::{Content, Highlight, Painter, Region};
use crate::gpu::{Gpu, Layer, Stack, Wallpaper};
use crate::model::{Metrics, Rect, Roll, Spot, active_after, layers_below, raise, repaint_order, without};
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
	/// 内容每重画一次加一，叠放画面据此判断要不要重新合成。
	revision: u64,
	visual: IDCompositionVisual2,
	content_visual: IDCompositionVisual2,
	glass_surface: IDCompositionSurface,
	content_surface: IDCompositionSurface,
	/// 合成表面里上次写到的高度，变矮时要把多出来的部分清掉。
	uploaded: i32,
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
		Content { tabs: &self.tabs, active: self.active, hover: self.hover, highlight: self.highlight, collapsed: self.collapsed }
	}
}

/// 给上层玻璃取样用的下层画面。
///
/// 只要下层没变就一直能用，上层怎么移动都不用重叠。各分区不留自己的纹理，省下的正是这部分内存。
struct Below {
	layer: Layer,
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
	pub fences: Vec<Fence>,
	/// 从下到上的叠放顺序。
	pub order: Vec<usize>,
	wallpaper: Wallpaper,
	/// 画玻璃的草稿，所有分区共用一张，画完复制进各自的合成表面。
	scratch: Layer,
	below: Option<Below>,
	root: IDCompositionVisual,
	_target: IDCompositionTarget,
	/// 上次画出来的范围，用来判断上层玻璃要不要跟着重画。
	shown: Vec<Rect>,
}

/// 建一个显示器所需的窗口和位置。
pub struct Setup {
	pub canvas: HWND,
	pub input: HWND,
	pub area: Rect,
	pub work: Rect,
	pub metrics: Metrics,
}

impl Screen {
	pub fn new(gpu: &Gpu, painter: &Painter, setup: Setup, wallpaper: Wallpaper, tabs: Vec<(Tab, Rect)>) -> Result<Self> {
		let Setup { canvas, input, area, work, metrics } = setup;
		let (target, root) = unsafe {
			let target = gpu.composition.CreateTargetForHwnd(canvas, true)?;
			let root: IDCompositionVisual = gpu.composition.CreateVisual()?.cast()?;
			target.SetRoot(&root)?;
			(target, root)
		};
		let fences = tabs.into_iter().map(|(tab, bounds)| create_fence(gpu, &metrics, tab, bounds)).collect::<Result<Vec<_>>>()?;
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
			fences,
			wallpaper,
			root,
			_target: target,
		};
		for i in 0..screen.fences.len() {
			screen.paint_content(painter, i, None)?;
			screen.put_on_top(i, i.checked_sub(1))?;
		}
		let all: Vec<usize> = (0..screen.fences.len()).collect();
		screen.repaint(gpu, painter, &all, None)?;
		screen.update_region();
		Ok(screen)
	}

	pub fn visible(&self) -> Vec<Rect> {
		self.fences.iter().map(Fence::visible).collect()
	}

	/// 重画内容里的几块，`None` 是整个重画。只在内容、滚动或卷起状态变化时调用。
	pub fn paint_content(&mut self, painter: &Painter, index: usize, dirty: Option<&[Rect]>) -> Result<()> {
		let f = &mut self.fences[index];
		f.revision += 1;
		let size = f.size();
		let whole = [Rect::new(0, 0, size.0, size.1)];
		for clip in dirty.unwrap_or(&whole).iter().filter_map(|r| r.intersect(whole[0])) {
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

	/// 重画内容，连同能透出它的上层玻璃。
	pub fn refresh_content(&mut self, gpu: &Gpu, painter: &Painter, index: usize, dirty: Option<&[Rect]>, dragging: Option<usize>) -> Result<()> {
		self.paint_content(painter, index, dirty)?;
		let visible = self.visible();
		let uppers: Vec<usize> = repaint_order(&self.order, &visible, &visible, &[index]).into_iter().filter(|&i| i != index).collect();
		self.paint_glasses(gpu, painter, &visible, &uppers, dragging)
	}

	/// 重画变化了的分区的玻璃，以及能透出它们的上层玻璃，并更新位置。提交由调用方统一做一次。
	///
	/// 返回重画了几块玻璃。
	pub fn repaint(&mut self, gpu: &Gpu, painter: &Painter, changed: &[usize], dragging: Option<usize>) -> Result<usize> {
		let after = self.visible();
		let list = repaint_order(&self.order, &self.shown, &after, changed);
		self.paint_glasses(gpu, painter, &after, &list, dragging)?;
		for &index in changed {
			let f = &self.fences[index];
			let height = f.height as f32;
			unsafe {
				f.visual.SetOffsetX2((f.bounds.left - self.area.left) as f32)?;
				f.visual.SetOffsetY2((f.bounds.top - self.area.top) as f32)?;
				f.content_visual.SetClip2(&D2D_RECT_F { left: 0.0, top: 0.0, right: f.bounds.width() as f32, bottom: height })?;
			}
		}
		self.shown = after;
		Ok(list.len())
	}

	/// 重画几块玻璃，`list` 从下到上排列。
	fn paint_glasses(&mut self, gpu: &Gpu, painter: &Painter, visible: &[Rect], list: &[usize], dragging: Option<usize>) -> Result<()> {
		let lowers: Vec<Vec<usize>> = list.iter().map(|&i| layers_below(&self.order, visible, i)).collect();
		// 叠放画面一次留够位置，往上的玻璃就能接着叠，不用每块都从头来。
		let room = lowers.iter().flatten().map(|&i| visible[i].inflate(self.metrics.margin)).reduce(Rect::union).unwrap_or_default();
		for (&index, lowers) in list.iter().zip(&lowers) {
			if !lowers.is_empty() {
				self.prepare_below(gpu, painter, visible, lowers, room)?;
			}
			self.paint_glass(gpu, visible[index], index, !lowers.is_empty(), dragging == Some(index))?;
		}
		Ok(())
	}

	fn paint_glass(&mut self, gpu: &Gpu, bounds: Rect, index: usize, overlapping: bool, dragging: bool) -> Result<()> {
		let margin = self.metrics.margin;
		let below = self.below.as_ref().filter(|_| overlapping).map(|b| Stack { view: &b.layer.view, area: b.area });
		gpu.draw_glass(&self.scratch, bounds, &self.metrics, &self.wallpaper, below.as_ref(), dragging);
		let fence = &mut self.fences[index];
		let height = bounds.height() + 2 * margin;
		gpu.upload(&fence.glass_surface, &self.scratch, bounds.width() + 2 * margin, height.max(fence.uploaded))?;
		fence.uploaded = height;
		Ok(())
	}

	/// 备好 `lowers` 叠在一起的画面，没有变化就沿用上次的，只是上面多了几层就接着叠。纹理至少覆盖 `room`。
	fn prepare_below(&mut self, gpu: &Gpu, painter: &Painter, visible: &[Rect], lowers: &[usize], room: Rect) -> Result<()> {
		let parts: Vec<_> = lowers.iter().map(|&i| (i, visible[i], self.fences[i].revision)).collect();
		if self.below.as_ref().is_some_and(|b| b.parts == parts) {
			return Ok(());
		}
		let old = self.below.take();
		if let Some(b) = old.as_ref().filter(|b| !b.parts.is_empty() && parts.starts_with(&b.parts) && b.area.encloses(room)) {
			self.stack(gpu, painter, visible, &lowers[b.parts.len()..], &b.layer, b.area)?;
			self.below = old.map(|b| Below { parts, ..b });
			return Ok(());
		}
		let layer = reserve(gpu, old.map(|b| b.layer), room.width(), room.height())?;
		let area = Rect::new(room.left, room.top, layer.width, layer.height);
		gpu.clear(&layer);
		self.stack(gpu, painter, visible, lowers, &layer, area)?;
		self.below = Some(Below { layer, area, parts });
		Ok(())
	}

	/// 把几个分区从下到上叠到纹理已有的画面上，每层玻璃都能透出它下面的。
	fn stack(&self, gpu: &Gpu, painter: &Painter, visible: &[Rect], order: &[usize], layer: &Layer, area: Rect) -> Result<()> {
		let surface: IDXGISurface = layer.texture.cast()?;
		for &i in order {
			let inner = visible[i].offset(-area.left, -area.top);
			let outer = inner.inflate(self.metrics.margin);
			let below = Stack { view: &layer.view, area };
			gpu.draw_glass(&self.scratch, visible[i], &self.metrics, &self.wallpaper, Some(&below), false);
			gpu.draw_layer(layer, &self.scratch.view, (self.scratch.width, self.scratch.height), (outer.left, outer.top), outer);
			let f = &self.fences[i];
			// 卷起一半时只画看得见的高度，布局仍按展开时的大小算。
			let region = Region { at: (inner.left, inner.top), size: f.size(), clip: Rect::new(0, 0, inner.width(), inner.height()) };
			painter.paint(&surface, &region, false, &self.metrics, &f.content())?;
		}
		Ok(())
	}

	/// 拖动和动画都结束后，叠放画面不再需要，先放掉。
	pub fn release_below(&mut self, gpu: &Gpu) -> Result<()> {
		if self.below.take().is_some() {
			gpu.reclaim(&self.scratch)?;
		}
		Ok(())
	}

	/// 提到最上层，返回需要重画的分区。
	pub fn bring_to_front(&mut self, index: usize) -> Result<Vec<usize>> {
		if self.order.last() == Some(&index) {
			return Ok(Vec::new());
		}
		let bounds = self.visible();
		// 原来压在它上面的分区不再透出它，也要重画。
		let affected = repaint_order(&self.order, &bounds, &bounds, &[index]);
		let top = self.order.last().copied();
		self.order = raise(&self.order, index);
		unsafe { self.root.RemoveVisual(&self.fences[index].visual)? };
		self.put_on_top(index, top)?;
		Ok(affected)
	}

	/// 把分区 `from` 的标签全部接到 `to` 后面，当前标签是 `from` 原来的那个。返回 `to` 的新编号。
	///
	/// `from` 必须在最上层，这样没有别的分区透出它，不用另外重画。
	pub fn merge(&mut self, gpu: &Gpu, painter: &Painter, from: usize, to: usize) -> Result<usize> {
		debug_assert_eq!(self.order.last(), Some(&from), "拖着的分区总在最上层");
		let dragged = self.fences.remove(from);
		self.shown.remove(from);
		self.order = without(&self.order, from);
		if let Some(below) = &mut self.below {
			// 编号变了，叠好的画面不能再按编号对。
			below.parts.clear();
		}
		unsafe { self.root.RemoveVisual(&dragged.visual)? };
		let to = if to > from { to - 1 } else { to };
		let mut changed = self.bring_to_front(to)?;
		if !changed.contains(&to) {
			changed.push(to);
		}
		let f = &mut self.fences[to];
		f.put_away();
		f.active = f.tabs.len() + dragged.active;
		f.tabs.extend(dragged.tabs);
		let size = f.size();
		for tab in &mut f.tabs {
			tab.scroll = tab.scroll.min(self.metrics.max_scroll(size, tab.group.items.len()));
		}
		self.paint_content(painter, to, None)?;
		self.repaint(gpu, painter, &changed, None)?;
		Ok(to)
	}

	/// 把第 `tab` 个标签拆成独立的分区，放在最上层的 `bounds` 处。返回它的编号。
	pub fn detach(&mut self, gpu: &Gpu, painter: &Painter, index: usize, tab: usize, bounds: Rect) -> Result<usize> {
		let f = &mut self.fences[index];
		f.put_away();
		let taken = f.tabs.remove(tab);
		f.active = active_after(f.active, tab, f.tabs.len());
		let collapsed = f.collapsed;
		let mut fence = create_fence(gpu, &self.metrics, taken, bounds)?;
		if collapsed {
			(fence.collapsed, fence.height) = (true, self.metrics.title);
		}
		let new = self.fences.len();
		self.shown.push(fence.visible());
		self.fences.push(fence);
		self.put_on_top(new, self.order.last().copied())?;
		self.order.push(new);
		self.paint_content(painter, index, None)?;
		self.paint_content(painter, new, None)?;
		self.repaint(gpu, painter, &[index, new], Some(new))?;
		Ok(new)
	}

	/// 把视觉对象加在 `below` 的正上方。总是给出参照，不依赖参照为空时的先后约定。
	fn put_on_top(&self, index: usize, below: Option<usize>) -> Result<()> {
		let visual = &self.fences[index].visual;
		match below {
			Some(below) => unsafe { self.root.AddVisual(visual, true, &self.fences[below].visual) },
			None => unsafe { self.root.AddVisual(visual, true, None) },
		}
	}

	/// 按分区当前的位置更新可以接鼠标的范围，其余地方直接落到桌面。
	pub fn update_region(&self) {
		unsafe {
			let all = CreateRectRgn(0, 0, 0, 0);
			let corner = (self.metrics.radius * 2.0) as i32;
			for r in self.visible() {
				let r = r.offset(-self.area.left, -self.area.top);
				// 圆角区域的右边和下边不含在内，要多给一像素。
				let one = CreateRoundRectRgn(r.left, r.top, r.right + 1, r.bottom + 1, corner, corner);
				CombineRgn(Some(all), Some(all), Some(one), RGN_OR);
				let _ = DeleteObject(one.into());
			}
			// 成功后区域归系统所有。
			if SetWindowRgn(self.input, Some(all), false) == 0 {
				let _ = DeleteObject(all.into());
			}
		}
	}

	/// 把壁纸和全部分区叠成一张图，只用来检查画面。
	pub fn compose(&self, gpu: &Gpu, painter: &Painter) -> Result<Layer> {
		let size = (self.area.width(), self.area.height());
		let whole = Rect::new(0, 0, size.0, size.1);
		let fences = gpu.create_layer(size.0, size.1)?;
		gpu.clear(&fences);
		self.stack(gpu, painter, &self.visible(), &self.order, &fences, self.area)?;
		let picture = gpu.create_layer(size.0, size.1)?;
		for part in &self.wallpaper.parts {
			gpu.draw_layer(&picture, &part.view, (self.wallpaper.width, part.last - part.first), (0, part.first), whole);
		}
		gpu.draw_layer(&picture, &fences.view, size, (0, 0), whole);
		Ok(picture)
	}
}

/// 取一张至少这么大的纹理。尺寸按 64 取整，拖动时不必每帧重建。
fn reserve(gpu: &Gpu, old: Option<Layer>, width: i32, height: i32) -> Result<Layer> {
	let round = |v: i32| (v + 63) / 64 * 64;
	match old {
		Some(layer) if layer.width >= width && layer.height >= height && layer.width * layer.height <= 4 * round(width) * round(height) => Ok(layer),
		_ => gpu.create_temporary_layer(round(width), round(height)),
	}
}

fn create_fence(gpu: &Gpu, metrics: &Metrics, tab: Tab, bounds: Rect) -> Result<Fence> {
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
		tabs: vec![tab],
		active: 0,
		bounds,
		collapsed: false,
		roll: None,
		height: bounds.height(),
		scrolling: None,
		hover: None,
		highlight: None,
		revision: 0,
		visual,
		content_visual,
		glass_surface,
		content_surface,
		// 系统要求第一次把表面画满，卷起的分区也一样。
		uploaded: outer.height(),
	})
}
