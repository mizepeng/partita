//! 短暂出现的玻璃：两个分区之间的液桥，和删掉的分区留下的空壳。只有玻璃，没有图标和文字。

use windows::Win32::Graphics::DirectComposition::{IDCompositionEffectGroup, IDCompositionSurface, IDCompositionVisual, IDCompositionVisual2};
use windows::core::Result;

use crate::gpu::{Gpu, Layer, Panel, Wallpaper};
use crate::model::{Metrics, Rect};
use crate::motion::{self, Look, Vec4};
use crate::skin::Skin;

/// 哪一种，以及到了哪一步。
enum Kind {
	/// 缩小着消失的空壳。
	Shell { start: f64 },
	/// 液桥：没断开时的形状，断开的时刻。
	Bridge { shape: Vec4, broken: Option<f64> },
}

pub struct Wisp {
	kind: Kind,
	/// 屏幕上的范围，不含余量。
	bounds: Rect,
	metrics: Metrics,
	skin: Skin,
	/// 在盖住应用的窗口里，跟着那里的分区透出下面的应用。
	pub lifted: bool,
	parent: IDCompositionVisual,
	visual: IDCompositionVisual2,
	effect: IDCompositionEffectGroup,
	surface: IDCompositionSurface,
	/// 上次写到的大小，变小时要把多出来的部分清掉。
	uploaded: (i32, i32),
	/// 上次画的样子和不透明度，没变就不用再画。
	drawn: Option<(Rect, Look, f32)>,
}

impl Wisp {
	fn new(gpu: &Gpu, parent: &IDCompositionVisual, kind: Kind, (bounds, room): (Rect, (i32, i32)), metrics: Metrics, skin: Skin) -> Result<Self> {
		let surface = gpu.create_surface(room.0, room.1)?;
		unsafe {
			let (visual, effect) = (gpu.composition.CreateVisual()?, gpu.composition.CreateEffectGroup()?);
			effect.SetOpacity2(0.0)?;
			visual.SetEffect(&effect)?;
			visual.SetContent(&surface)?;
			// 没有参照时，真是放到最下面：和正式版一样垫在所有分区下面。
			parent.AddVisual(&visual, true, None)?;
			Ok(Self { kind, bounds, metrics, skin, lifted: false, parent: parent.clone(), visual, effect, surface, uploaded: room, drawn: None })
		}
	}

	/// 删掉的分区原来在 `bounds`。
	pub fn shell(gpu: &Gpu, parent: &IDCompositionVisual, bounds: Rect, metrics: Metrics, skin: Skin, at: f64) -> Result<Self> {
		let outer = bounds.inflate(metrics.margin);
		Self::new(gpu, parent, Kind::Shell { start: at }, (bounds, (outer.width(), outer.height())), metrics, skin)
	}

	/// 液桥最多有多大，`scale` 是缩放比例。
	pub fn bridge_room(scale: f32) -> (i32, i32) {
		let size = (motion::BRIDGE_ROOM * scale).ceil() as i32 + 2;
		(size, size)
	}

	/// 液桥，还没有形状，接着用 [`Self::stretch`] 给。材质用 `skin` 的。
	pub fn bridge(gpu: &Gpu, parent: &IDCompositionVisual, metrics: Metrics, skin: Skin) -> Result<Self> {
		let kind = Kind::Bridge { shape: Vec4::default(), broken: None };
		// 液桥画到范围的边上，不留余量。
		Self::new(gpu, parent, kind, (Rect::default(), Self::bridge_room(metrics.scale)), Metrics { margin: 0, ..metrics }, skin)
	}

	/// 液桥连着，换成新的位置和形状。
	pub fn stretch(&mut self, (area, shape): (Rect, Vec4)) {
		self.bounds = area;
		self.kind = Kind::Bridge { shape, broken: None };
	}

	/// 液桥从 `at` 开始断开。
	pub fn part(&mut self, at: f64) {
		if let Kind::Bridge { broken, .. } = &mut self.kind {
			broken.get_or_insert(at);
		}
	}

	/// 液桥还连着。
	pub const fn joined(&self) -> bool {
		matches!(self.kind, Kind::Bridge { broken: None, .. })
	}

	/// 现在的范围。
	pub const fn area(&self) -> Rect {
		self.bounds
	}

	/// 换成 `at` 这一刻的样子。已经消失了就返回假。
	pub fn draw(&mut self, gpu: &Gpu, scratch: &Layer, paper: &Wallpaper, origin: Rect, at: f64) -> Result<bool> {
		let speed = f32::from(self.skin.material.speed) * 0.01;
		let age = |start: f64| (at - start).max(0.0) as f32 * speed;
		let (look, opacity) = match self.kind {
			Kind::Shell { start } => {
				let t = age(start) * 3.7;
				(Look { travel: [0.0, 0.0, 0.0, t * t], ..Default::default() }, 1.0 - t)
			}
			Kind::Bridge { shape, broken } => {
				let t = broken.map_or(0.0, |start| age(start) * 3.5);
				let [x, y, half, thickness] = shape;
				(Look { link: [x, y, half, thickness * (1.0 - t * 1.85)], ..Default::default() }, 1.0 - t * t)
			}
		};
		if opacity <= 0.0 {
			return Ok(false);
		}
		let next = (self.bounds, look, opacity);
		if self.drawn == Some(next) {
			return Ok(true);
		}
		let outer = self.bounds.inflate(self.metrics.margin);
		gpu.draw_glass(scratch, &Panel { bounds: self.bounds, metrics: self.metrics, skin: &self.skin }, paper, None, &look)?;
		let size = (outer.width(), outer.height());
		gpu.upload(&self.surface, scratch, size.0.max(self.uploaded.0), size.1.max(self.uploaded.1))?;
		self.uploaded = size;
		unsafe {
			self.visual.SetOffsetX2((outer.left - origin.left) as f32)?;
			self.visual.SetOffsetY2((outer.top - origin.top) as f32)?;
			self.effect.SetOpacity2(opacity)?;
		}
		self.drawn = Some(next);
		Ok(true)
	}

	/// 草稿要多大才放得下它。
	pub fn room(&self) -> (i32, i32) {
		let outer = self.bounds.inflate(self.metrics.margin);
		(outer.width().max(self.uploaded.0), outer.height().max(self.uploaded.1))
	}
}

impl Drop for Wisp {
	fn drop(&mut self) {
		let _ = unsafe { self.parent.RemoveVisual(&self.visual) };
	}
}
