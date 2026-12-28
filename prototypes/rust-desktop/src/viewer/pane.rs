//! 自己滚动的一块：滚到哪里、滚动条画在哪里、按住滚动条怎么拖。内容由各个视图自己画。

use windows::core::Result;

use super::look::Ink;
use crate::ui::Canvas;
use crate::ui::{Area, Phase, Touch};

/// 滚动条占多宽。
pub const BAR: f32 = 11.0;
/// 滑块四周留的空。
const GAP: f32 = 2.0;
/// 滑块最短多长。
const SHORTEST: f32 = 24.0;

/// 一个方向上的滚动。
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Scroll {
	pub at: f32,
	/// 内容多长。
	pub whole: f32,
	/// 看得见多长。
	pub view: f32,
}

impl Scroll {
	pub fn furthest(&self) -> f32 {
		(self.whole - self.view).max(0.0)
	}

	/// 返回有没有动。
	pub fn to(&mut self, at: f32) -> bool {
		let to = at.clamp(0.0, self.furthest());
		let before = std::mem::replace(&mut self.at, to);
		before != self.at
	}

	pub fn by(&mut self, by: f32) -> bool {
		self.to(self.at + by)
	}

	/// 滚到这一段看得见，已经看得见就不动。
	pub fn show(&mut self, from: f32, to: f32) {
		if from < self.at {
			self.to(from);
		} else if to > self.at + self.view {
			self.to((to - self.view).min(from));
		}
	}

	pub fn at_edge(&self, forward: bool) -> bool {
		if forward { self.at >= self.furthest() - 1.0 } else { self.at <= 1.0 }
	}

	/// 滑块在 `track` 长的轨道里从哪里起、多长。
	fn thumb(&self, track: f32) -> (f32, f32) {
		let length = (track * self.view / self.whole.max(1.0)).clamp(SHORTEST.min(track), track);
		let share = if self.furthest() > 0.0 { self.at / self.furthest() } else { 0.0 };
		((track - length) * share, length)
	}
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Grip {
	Across,
	Down,
}

#[derive(Clone, Debug, Default)]
pub struct Pane {
	pub x: Scroll,
	pub y: Scroll,
	/// 整块多大，连滚动条。
	size: (f32, f32),
	/// 哪个方向要滚动条。
	bars: (bool, bool),
	/// 按住的滚动条，和按在滑块的哪里。
	grab: Option<(Grip, f32)>,
	over: Option<Grip>,
}

impl Pane {
	/// 重新算能滚多远。`whole` 是内容多大，两个方向的滚动条会互相占地方。
	pub fn fit(&mut self, size: (f32, f32), whole: (f32, f32)) {
		let mut bars = (whole.0 > size.0 + 0.5, whole.1 > size.1 + 0.5);
		bars.0 |= bars.1 && whole.0 > size.0 - BAR + 0.5;
		bars.1 |= bars.0 && whole.1 > size.1 - BAR + 0.5;
		(self.size, self.bars) = (size, bars);
		self.x = Scroll { at: self.x.at, whole: whole.0, view: (size.0 - if bars.1 { BAR } else { 0.0 }).max(1.0) };
		self.y = Scroll { at: self.y.at, whole: whole.1, view: (size.1 - if bars.0 { BAR } else { 0.0 }).max(1.0) };
		self.x.by(0.0);
		self.y.by(0.0);
	}

	fn track(&self, grip: Grip) -> Area {
		match grip {
			Grip::Down => Area::new(self.size.0 - BAR + GAP, GAP, BAR - 2.0 * GAP, self.y.view - 2.0 * GAP),
			Grip::Across => Area::new(GAP, self.size.1 - BAR + GAP, self.x.view - 2.0 * GAP, BAR - 2.0 * GAP),
		}
	}

	fn thumb(&self, grip: Grip) -> Area {
		let track = self.track(grip);
		match grip {
			Grip::Down => {
				let (from, length) = self.y.thumb(track.height);
				Area { y: track.y + from, height: length, ..track }
			}
			Grip::Across => {
				let (from, length) = self.x.thumb(track.width);
				Area { x: track.x + from, width: length, ..track }
			}
		}
	}

	fn bar_at(&self, x: f32, y: f32) -> Option<Grip> {
		if self.bars.1 && x >= self.size.0 - BAR && y < self.y.view {
			Some(Grip::Down)
		} else if self.bars.0 && y >= self.size.1 - BAR && x < self.x.view {
			Some(Grip::Across)
		} else {
			None
		}
	}

	/// 鼠标没有停在滚动条上，也没有拖着它。
	pub fn free(&self) -> bool {
		self.over.is_none() && self.grab.is_none()
	}

	/// 鼠标在滚动条上按、拖、松开，或者移过。返回真就不要再当成点了内容。
	pub fn touch(&mut self, touch: &Touch) -> bool {
		self.over = if touch.phase == Phase::Leave { None } else { self.bar_at(touch.x, touch.y) };
		match touch.phase {
			Phase::Down => {
				let Some(grip) = self.over else {
					return false;
				};
				let thumb = self.thumb(grip);
				let (at, from, length) = if grip == Grip::Down { (touch.y, thumb.y, thumb.height) } else { (touch.x, thumb.x, thumb.width) };
				if at >= from && at <= from + length {
					self.grab = Some((grip, at - from));
				} else {
					// 点在轨道上翻一屏。
					let scroll = if grip == Grip::Down { &mut self.y } else { &mut self.x };
					scroll.by(if at < from { -scroll.view } else { scroll.view });
				}
				true
			}
			Phase::Move => {
				let Some((grip, held)) = self.grab else {
					return false;
				};
				let (track, thumb) = (self.track(grip), self.thumb(grip));
				let (at, room, scroll) = match grip {
					Grip::Down => (touch.y - track.y - held, track.height - thumb.height, &mut self.y),
					Grip::Across => (touch.x - track.x - held, track.width - thumb.width, &mut self.x),
				};
				scroll.to(at / room.max(1.0) * scroll.furthest());
				true
			}
			Phase::Up => self.grab.take().is_some(),
			Phase::Hover => self.over.is_some(),
			Phase::Leave => false,
		}
	}

	pub fn draw(&self, canvas: &Canvas, area: Area, ink: &Ink) -> Result<()> {
		for grip in [Grip::Down, Grip::Across] {
			if !(if grip == Grip::Down { self.bars.1 } else { self.bars.0 }) {
				continue;
			}
			let lit = self.over == Some(grip) || self.grab.is_some_and(|(g, _)| g == grip);
			let thumb = self.thumb(grip);
			let [r, g, b, _] = ink.quiet;
			canvas.fill(Area { x: area.x + thumb.x, y: area.y + thumb.y, ..thumb }, 3.5, [r, g, b, if lit { 0.85 } else { 0.42 }]);
		}
		Ok(())
	}
}

#[cfg(test)]
mod tests {
	use super::*;

	fn touch(phase: Phase, x: f32, y: f32) -> Touch {
		Touch { phase, x, y, area: Area::new(0.0, 0.0, 200.0, 100.0), clicks: 1, shift: false, control: false }
	}

	#[test]
	fn bars_take_room_from_each_other() {
		let mut pane = Pane::default();
		pane.fit((200.0, 100.0), (195.0, 400.0));
		// 竖的滚动条占了地方，横着也放不下了。
		assert_eq!((pane.bars, pane.x.view, pane.y.view), ((true, true), 189.0, 89.0));
		pane.fit((200.0, 100.0), (180.0, 400.0));
		assert_eq!(pane.bars, (false, true));
		pane.fit((200.0, 100.0), (200.0, 100.0));
		assert_eq!((pane.bars, pane.x.view), ((false, false), 200.0));
	}

	#[test]
	fn position_stays_in_range() {
		let mut pane = Pane::default();
		pane.fit((200.0, 100.0), (100.0, 400.0));
		pane.y.to(1000.0);
		assert_eq!(pane.y.at, 300.0);
		pane.fit((200.0, 100.0), (100.0, 150.0));
		assert_eq!(pane.y.at, 50.0);
		assert!(pane.y.at_edge(true) && !pane.y.at_edge(false));
		pane.y.show(0.0, 20.0);
		assert_eq!(pane.y.at, 0.0);
		pane.y.show(110.0, 130.0);
		assert_eq!(pane.y.at, 30.0);
	}

	#[test]
	fn thumb_can_be_dragged_to_the_end() {
		let mut pane = Pane::default();
		pane.fit((200.0, 100.0), (100.0, 1000.0));
		assert!(!pane.touch(&touch(Phase::Down, 100.0, 5.0)));
		assert!(pane.touch(&touch(Phase::Down, 195.0, 5.0)));
		pane.touch(&touch(Phase::Move, 100.0, 500.0));
		assert_eq!(pane.y.at, 900.0);
		assert!(pane.touch(&touch(Phase::Up, 100.0, 500.0)));
		// 点轨道翻一屏。
		pane.touch(&touch(Phase::Down, 195.0, 5.0));
		assert_eq!(pane.y.at, 800.0);
	}
}
