//! 图片、幻灯片，和拿不到页面大小的 PDF：一次显示一张，能缩放、拖动。
//! 规则与 WPF 版 `Views/FilePreviewWindow.xaml.cs` 一致。

use std::rc::Rc;

use windows::core::Result;

use super::look::Ink;
use super::pane::Pane;
use crate::ui::{Canvas, Picture};
use crate::ui::window::Turn;
use crate::ui::{Area, Phase, Touch};

/// 能缩到多小、放到多大，相对适应窗口的大小。
pub const ZOOM: (f32, f32) = (0.25, 8.0);
/// 图片四周至少留多少。
const EDGE: f32 = 8.0;
/// 两串滚轮之间停这么久才算新的一次，毫秒。触摸板惯性的间隔远小于它。
const PAUSE: i32 = 200;
/// 一直滚时最快多久翻一页。
const REPEAT: i32 = 300;

/// 滚轮滚到页边以后翻页的节奏，触摸板的惯性最多多翻一两页。
#[derive(Clone, Copy, Debug, Default)]
struct Rhythm {
	last: i32,
	held: Option<i32>,
	pushed: f32,
}

impl Rhythm {
	/// 滚轮又来了一下。
	fn arrived(&mut self, time: i32) {
		if time.wrapping_sub(self.last) >= PAUSE {
			(self.held, self.pushed) = (None, 0.0);
		}
		self.last = time;
	}

	fn hold(&mut self, time: i32) {
		(self.held, self.pushed) = (Some(time), 0.0);
	}

	/// 在页边又滚了 `notches` 格，攒够一格返回往哪边翻。
	fn push(&mut self, notches: f32, time: i32) -> Option<bool> {
		if self.held.is_some_and(|at| time.wrapping_sub(at) < REPEAT) {
			return None;
		}
		self.held = None;
		if self.pushed.signum() != notches.signum() {
			self.pushed = 0.0;
		}
		self.pushed += notches;
		if self.pushed.abs() < 0.999 {
			return None;
		}
		self.pushed = 0.0;
		Some(notches < 0.0)
	}
}

pub struct View {
	picture: Rc<Picture>,
	/// 原图最长的边，页面没有原图，是 0。
	source: u32,
	pub zoom: f32,
	pub pane: Pane,
	/// 图片画多大，DIP。
	size: (f32, f32),
	/// 看得见的一块多大和屏幕缩放。
	room: (f32, f32),
	scale: f32,
	drag: Option<(f32, f32)>,
	rhythm: Rhythm,
}

/// 滚轮滚过以后要不要翻页。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Roll {
	None,
	Page(bool),
}

impl View {
	pub fn new(picture: Rc<Picture>, source: u32) -> Self {
		Self { picture, source, zoom: 1.0, pane: Pane::default(), size: (0.0, 0.0), room: (0.0, 0.0), scale: 1.0, drag: None, rhythm: Rhythm::default() }
	}

	/// 翻到下一张，滚轮的节奏接着算。
	pub fn turn(&mut self, picture: Rc<Picture>) {
		*self = Self { rhythm: self.rhythm, room: self.room, scale: self.scale, ..Self::new(picture, self.source) };
		self.fit();
	}

	/// 一个像素画多大。适应窗口时不放大。
	fn factor(&self) -> f32 {
		let (width, height) = (self.picture.width as f32, self.picture.height as f32);
		let fit = ((self.room.0 - 2.0 * EDGE) / width).min((self.room.1 - 2.0 * EDGE) / height);
		fit.min(1.0 / self.scale).max(0.001) * self.zoom
	}

	fn fit(&mut self) {
		let factor = self.factor();
		self.size = ((self.picture.width as f32 * factor).max(1.0), (self.picture.height as f32 * factor).max(1.0));
		self.pane.fit(self.room, self.size);
	}

	/// 现在是原图的几成。
	pub fn percent(&self) -> f32 {
		if self.source == 0 {
			return self.zoom;
		}
		self.picture.width.max(self.picture.height) as f32 * self.factor() * self.scale / self.source as f32
	}

	pub fn draw(&mut self, canvas: &Canvas, area: Area, ink: &Ink) -> Result<()> {
		(self.room, self.scale) = ((area.width, area.height), canvas.scale());
		self.fit();
		canvas.stretch(&self.picture, None, self.place(area.x, area.y))?;
		self.pane.draw(canvas, area, ink)
	}

	/// 图片在哪里，比看得见的小就居中。
	fn place(&self, x: f32, y: f32) -> Area {
		let free = |view: f32, whole: f32, at: f32| if whole < view { (view - whole) / 2.0 } else { -at };
		Area::new(x + free(self.pane.x.view, self.size.0, self.pane.x.at), y + free(self.pane.y.view, self.size.1, self.pane.y.at), self.size.0, self.size.1)
	}

	/// 放大 `by` 倍，`at` 处的画面不动，空的是正中间。
	pub fn magnify(&mut self, by: f32, at: Option<(f32, f32)>) {
		let (x, y) = at.unwrap_or((self.room.0 / 2.0, self.room.1 / 2.0));
		let before = self.place(0.0, 0.0);
		let old = self.zoom;
		self.zoom = (self.zoom * by).clamp(ZOOM.0, ZOOM.1);
		self.fit();
		let grown = self.zoom / old;
		self.pane.x.to((x - before.x) * grown - x);
		self.pane.y.to((y - before.y) * grown - y);
	}

	pub fn reset(&mut self) {
		self.zoom = 1.0;
		self.fit();
		self.pane.x.to(0.0);
		self.pane.y.to(0.0);
	}

	/// 滚轮。图片直接缩放，页面上下滚，滚到头再滚就翻页。
	pub fn wheel(&mut self, turn: &Turn, at: (f32, f32), pages: bool) -> Roll {
		if turn.across {
			self.pane.x.by(turn.notches * Turn::step(self.pane.x.view));
			return Roll::None;
		}
		if !pages || turn.control {
			self.magnify(1.15f32.powf(if turn.notches > 0.0 { 1.0 } else { -1.0 }), Some(at));
			return Roll::None;
		}
		self.rhythm.arrived(turn.time);
		if turn.shift {
			self.pane.x.by(-turn.notches * Turn::step(self.pane.x.view));
			return Roll::None;
		}
		let down = turn.notches < 0.0;
		if !self.pane.y.at_edge(down) {
			self.pane.y.by(-turn.notches * Turn::step(self.pane.y.view));
			self.rhythm.pushed = 0.0;
			if self.pane.y.at_edge(down) {
				self.rhythm.hold(turn.time);
			}
			return Roll::None;
		}
		self.rhythm.push(turn.notches, turn.time).map_or(Roll::None, Roll::Page)
	}

	/// 翻过页了，歇一下再翻。
	pub fn turned(&mut self) {
		self.rhythm.hold(self.rhythm.last);
	}

	pub fn touch(&mut self, touch: &Touch) {
		if self.drag.is_none() && self.pane.touch(touch) {
			return;
		}
		match touch.phase {
			Phase::Down if self.place(0.0, 0.0).contains(touch.x, touch.y) => {
				if touch.clicks == 2 {
					self.reset();
				} else {
					self.drag = Some((touch.x, touch.y));
				}
			}
			Phase::Move if self.drag.is_some() => {
				if let Some((x, y)) = self.drag.replace((touch.x, touch.y)) {
					self.pane.x.by(x - touch.x);
					self.pane.y.by(y - touch.y);
				}
			}
			Phase::Up => self.drag = None,
			_ => {}
		}
	}

	pub fn dragging(&self) -> bool {
		self.drag.is_some()
	}
}

#[cfg(test)]
mod tests {
	use super::*;

	fn view(width: u32, height: u32) -> View {
		let mut made = View::new(Rc::new(Picture::new(width, height, Vec::new())), width.max(height));
		made.room = (416.0, 316.0);
		made.fit();
		made
	}

	#[test]
	fn small_pictures_are_not_enlarged() {
		assert_eq!((view(100, 50).size, view(100, 50).percent()), ((100.0, 50.0), 1.0));
		let large = view(800, 600);
		assert_eq!((large.size, large.percent()), ((400.0, 300.0), 0.5));
	}

	#[test]
	fn zooming_keeps_the_spot_under_the_pointer() {
		let mut made = view(800, 600);
		made.magnify(4.0, Some((108.0, 108.0)));
		let place = made.place(0.0, 0.0);
		assert_eq!(((108.0 - place.x) / place.width, (108.0 - place.y) / place.height), (0.25, 1.0 / 3.0));
		made.magnify(100.0, None);
		assert_eq!(made.zoom, 8.0);
		made.reset();
		assert_eq!((made.zoom, made.pane.x.at), (1.0, 0.0));
	}

	#[test]
	fn slides_turn_at_the_edge() {
		let mut made = view(800, 600);
		let mut roll = |notches: f32, time: i32| {
			let rolled = made.wheel(&Turn { notches, time, ..Default::default() }, (0.0, 0.0), true);
			if rolled != Roll::None {
				made.turned();
			}
			rolled
		};
		assert_eq!(roll(-1.0, 1000), Roll::Page(true));
		// 连着滚要歇一会儿才翻下一页。
		assert_eq!([roll(-1.0, 1100), roll(-1.0, 1250), roll(-1.0, 1310)], [Roll::None, Roll::None, Roll::Page(true)]);
		// 触摸板攒够一格才翻。
		assert_eq!([roll(0.4, 2000), roll(0.4, 2050), roll(0.4, 2100)], [Roll::None, Roll::None, Roll::Page(false)]);
	}
}
