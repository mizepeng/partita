//! 一个显示器上散放的桌面图标，垫在所有分区下面。
//!
//! 画面是一张和显示器一样大的虚拟表面，只有画过的地方才占显存，图标挪走以后让出来。

use windows::Win32::Foundation::{POINT, RECT};
use windows::Win32::Graphics::DirectComposition::{IDCompositionEffectGroup, IDCompositionVirtualSurface, IDCompositionVisual2};
use windows::Win32::Graphics::Dxgi::IDXGISurface;
use windows::core::Result;

use crate::content::{LooseLook, Painter};
use crate::gpu::Gpu;
use crate::model::{Point, Rect};
use crate::scene::Item;
use crate::text::fold;

/// 图标层整个淡入淡出用多久。
pub const FADE: f64 = 0.18;

/// 文字阴影比范围多出来的像素。
const SPILL: i32 = 3;

pub struct Loose {
	pub item: Item,
	/// 格子左上角的屏幕位置。
	pub cell: Point,
	/// 能点中的屏幕范围。
	pub bounds: Rect,
}

impl Loose {
	/// 画到的屏幕范围。
	pub const fn painted(&self) -> Rect {
		self.bounds.inflate(SPILL)
	}

	/// 看上去和 `other` 一模一样。
	fn same(&self, other: &Self) -> bool {
		self.bounds == other.bounds && self.item.name == other.item.name && self.item.icon == other.item.icon && self.item.selected == other.item.selected && self.item.away == other.item.away
	}
}

pub struct Layer {
	icons: Vec<Loose>,
	look: LooseLook,
	hover: Option<usize>,
	/// 用户藏起了图标。
	hidden: bool,
	area: Rect,
	pub visual: IDCompositionVisual2,
	/// 第一次有图标时才创建。
	surface: Option<IDCompositionVirtualSurface>,
	/// 要重画的屏幕范围。
	dirty: Vec<Rect>,
	/// 有图标没了或者挪走了，画完以后收回它们占的显存。
	moved: bool,
	/// 画过几块，检查有没有多画用。
	pub painted: u64,
}

impl Layer {
	pub fn new(gpu: &Gpu, area: Rect) -> Result<Self> {
		let visual = unsafe { gpu.composition.CreateVisual()? };
		Ok(Self { icons: Vec::new(), look: LooseLook::default(), hover: None, hidden: false, area, visual, surface: None, dirty: Vec::new(), moved: false, painted: 0 })
	}

	pub fn icons(&self) -> &[Loose] {
		&self.icons
	}

	pub const fn look(&self) -> &LooseLook {
		&self.look
	}

	pub const fn hidden(&self) -> bool {
		self.hidden
	}

	/// 换成这些图标。每项是内容和格子的屏幕位置，原来就在的图标沿用选中状态和图标，只重画变了的地方。
	pub fn set(&mut self, painter: &Painter, look: LooseLook, items: Vec<(Item, Point)>) {
		let (fresh, resized) = (look != self.look, look.icon != self.look.icon);
		self.look = look;
		let mut old = std::mem::take(&mut self.icons);
		self.icons = items
			.into_iter()
			.map(|(mut item, cell)| {
				let before = old.iter().position(|o| o.item.path == item.path).map(|i| old.swap_remove(i));
				if let Some(before) = &before {
					item.selected = before.item.selected;
					item.icon = item.icon.or(before.item.icon.filter(|_| !resized));
				}
				let bounds = look.face(painter.lines(&item.name, &look)).offset(cell.x, cell.y);
				let icon = Loose { item, cell, bounds };
				match before {
					Some(before) if !fresh && before.same(&icon) => {}
					before => {
						self.dirty.push(icon.painted());
						self.moved |= before.as_ref().is_some_and(|b| b.bounds != icon.bounds);
						self.dirty.extend(before.map(|b| b.painted()));
					}
				}
				icon
			})
			.collect();
		self.moved |= !old.is_empty();
		self.dirty.extend(old.iter().map(Loose::painted));
		self.hover = None;
	}

	/// 这一点上的图标，后画的在上面。
	pub fn at(&self, point: Point) -> Option<usize> {
		if self.hidden { None } else { self.icons.iter().rposition(|i| i.bounds.contains(point)) }
	}

	/// 图标图像的屏幕范围。
	pub fn picture(&self, index: usize) -> Rect {
		let cell = self.icons[index].cell;
		self.look.picture().offset(cell.x, cell.y)
	}

	pub fn set_hover(&mut self, index: Option<usize>) {
		let before = std::mem::replace(&mut self.hover, index);
		if before != index {
			self.repaint(before);
			self.repaint(index);
		}
	}

	pub const fn hover(&self) -> Option<usize> {
		self.hover
	}

	/// 改选中状态，返回有没有变。
	pub fn select(&mut self, index: usize, selected: bool) -> bool {
		let changed = self.icons[index].item.selected != selected;
		if changed {
			self.icons[index].item.selected = selected;
			self.repaint(Some(index));
		}
		changed
	}

	/// 这些图标先不画，或者重新画出来。返回有没有变。
	pub fn set_away(&mut self, keys: &[String], away: bool) -> bool {
		let mut changed = false;
		for index in 0..self.icons.len() {
			let item = &mut self.icons[index].item;
			if item.away != away && item.path.as_ref().is_some_and(|p| keys.contains(&fold(&p.to_string_lossy()))) {
				item.away = away;
				self.repaint(Some(index));
				changed = true;
			}
		}
		changed
	}

	/// 拿走一个图标，别的不动。
	pub fn remove(&mut self, key: &str) {
		if let Some(index) = self.icons.iter().position(|i| i.item.path.as_ref().is_some_and(|p| fold(&p.to_string_lossy()) == key)) {
			let gone = self.icons.remove(index);
			self.dirty.push(gone.painted());
			self.moved = true;
			// 序号变了，等鼠标下次动再认。
			self.hover = None;
		}
	}

	pub fn set_icon(&mut self, index: usize, place: usize) {
		if self.icons[index].item.icon.replace(place) != Some(place) {
			self.repaint(Some(index));
		}
	}

	fn repaint(&mut self, index: Option<usize>) {
		self.dirty.extend(index.and_then(|i| self.icons.get(i)).map(Loose::painted));
	}

	/// 画完所有变化，没有变化时返回假。
	pub fn flush(&mut self, gpu: &Gpu, painter: &Painter) -> Result<bool> {
		if self.dirty.is_empty() {
			return Ok(false);
		}
		let dirty = std::mem::take(&mut self.dirty);
		if self.surface.is_none() {
			let surface = gpu.create_virtual_surface(self.area.width(), self.area.height())?;
			unsafe { self.visual.SetContent(&surface)? };
			self.surface = Some(surface);
		}
		let Some(surface) = &self.surface else {
			return Ok(false);
		};
		for (i, &part) in dirty.iter().enumerate() {
			// 超出屏幕的部分没有画面。
			let Some(clip) = part.intersect(self.area).filter(|_| !dirty[..i].contains(&part)) else {
				continue;
			};
			let area = local(clip, self.area);
			let mut origin = POINT::default();
			unsafe {
				let target: IDXGISurface = surface.BeginDraw(Some(&area), &mut origin)?;
				let painted = painter.paint_loose(&target, (origin.x, origin.y), clip, true, self);
				surface.EndDraw()?;
				painted?;
			}
			self.painted += 1;
		}
		if std::mem::take(&mut self.moved) {
			let kept: Vec<RECT> = self.icons.iter().filter_map(|i| i.painted().intersect(self.area)).map(|r| local(r, self.area)).collect();
			unsafe { surface.Trim(Some(&kept))? };
		}
		Ok(true)
	}

	/// 只用来检查画面：画到一张和显示器一样大的图上。
	pub fn compose(&self, painter: &Painter, surface: &IDXGISurface) -> Result<()> {
		if self.hidden { Ok(()) } else { painter.paint_loose(surface, (0, 0), self.area, false, self) }
	}

	/// 淡入或者淡出。动画由系统的合成器播放，本程序不用一帧一帧地推。
	pub fn fade(&mut self, gpu: &Gpu, hidden: bool) -> Result<bool> {
		if self.hidden == hidden {
			return Ok(false);
		}
		self.hidden = hidden;
		let to = if hidden { 0.0 } else { 1.0 };
		// 还没画过就不用淡出，免得刚建好的画面闪一下。
		let from = if self.surface.is_some() { 1.0 - to } else { to };
		unsafe {
			let group: IDCompositionEffectGroup = gpu.composition.CreateEffectGroup()?;
			let animation = gpu.composition.CreateAnimation()?;
			animation.AddCubic(0.0, from, (to - from) / FADE as f32, 0.0, 0.0)?;
			animation.End(FADE, to)?;
			group.SetOpacity(&animation)?;
			self.visual.SetEffect(&group)?;
		}
		Ok(true)
	}

	/// 完全显示出来以后去掉淡入的效果，不然合成器要一直多留一张中间画面。
	pub fn settle(&self) -> Result<()> {
		if self.hidden { Ok(()) } else { unsafe { self.visual.SetEffect(None) } }
	}
}

const fn local(r: Rect, area: Rect) -> RECT {
	let r = r.offset(-area.left, -area.top);
	RECT { left: r.left, top: r.top, right: r.right, bottom: r.bottom }
}
