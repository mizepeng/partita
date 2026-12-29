//! 左边的目录：标题、工作表，或者各页的缩略图。

use std::collections::VecDeque;
use std::rc::Rc;

use windows::core::Result;

use super::look::{Ink, Look};
use super::pane::Pane;
use crate::ui::layout::Measure as _;
use crate::ui::{Canvas, Picture};
use crate::ui::theme::Tone;
use crate::ui::{Align, Area, Line, Phase, Touch, Words};

/// 缩略图最长的边多少像素。
pub const TILE: u32 = 240;
/// 最多留多少张缩略图。
const KEPT: usize = 24;
/// 列表四周和每一项外面、里面的空。
const EDGE: [f32; 4] = [6.0, 0.0, 4.0, 8.0];
const OUTSIDE: [f32; 4] = [1.0, 2.0, 3.0, 2.0];
const INSIDE: [f32; 4] = [9.0, 8.0, 9.0, 8.0];

struct Section {
	text: String,
	indent: f32,
	picture: Option<Rc<Picture>>,
	/// 要过缩略图了，没要到也不再要。
	asked: bool,
}

pub struct Side {
	pub title: &'static str,
	sections: Vec<Section>,
	/// 还没有缩略图时占多高，0 是没有缩略图。
	tile: f32,
	pub pane: Pane,
	pub chosen: usize,
	/// 换了选中的，下次画的时候滚过去。
	reveal: bool,
	over: Option<usize>,
	recent: VecDeque<usize>,
	/// 上次要的是哪一张，接着要旁边的。
	last: usize,
	tops: Vec<f32>,
	view: f32,
	font: f32,
	corner: f32,
	ink: Ink,
}

impl Side {
	pub fn new(title: &'static str, texts: impl IntoIterator<Item = (String, f32)>, tile: f32, look: &Look, ink: &Ink) -> Self {
		Self {
			title,
			sections: texts.into_iter().map(|(text, indent)| Section { text, indent, picture: None, asked: false }).collect(),
			tile,
			pane: Pane::default(),
			chosen: 0,
			reveal: true,
			over: None,
			recent: VecDeque::new(),
			last: 0,
			tops: Vec::new(),
			view: 0.0,
			font: look.font(),
			corner: look.button(),
			ink: *ink,
		}
	}

	/// 换了外观。
	pub fn dress(&mut self, look: &Look, ink: &Ink) {
		(self.font, self.corner, self.ink) = (look.font(), look.button(), *ink);
	}

	pub fn count(&self) -> usize {
		self.sections.len()
	}

	pub fn texts(&self) -> impl Iterator<Item = &str> {
		self.sections.iter().map(|s| &*s.text)
	}

	/// 给屏幕阅读器的各项。`area` 是目录在窗口里的哪里。
	pub fn lines(&self, area: Area) -> Vec<Line> {
		let place = |i: usize| match (self.tops.get(i), self.tops.get(i + 1)) {
			(Some(top), Some(next)) => Area::new(area.x + EDGE[0], area.y + top - self.pane.y.at, self.pane.x.view - EDGE[0] - EDGE[2], next - top).shrink(OUTSIDE),
			_ => Area::default(),
		};
		self.sections.iter().enumerate().map(|(i, s)| Line { name: s.text.clone(), help: String::new(), area: place(i), chosen: i == self.chosen }).collect()
	}

	pub fn choose(&mut self, at: usize) {
		if at < self.sections.len() && self.chosen != at {
			(self.chosen, self.reveal) = (at, true);
		}
	}

	fn high(&self, section: &Section, line: f32) -> f32 {
		let tile = match &section.picture {
			_ if self.tile == 0.0 => 0.0,
			Some(picture) => 6.0 + (120.0_f32 * picture.height as f32 / picture.width.max(1) as f32).clamp(52.0, 146.0),
			None => 6.0 + self.tile,
		};
		OUTSIDE[1] + INSIDE[1] + tile + line + INSIDE[3] + OUTSIDE[3]
	}

	pub fn draw(&mut self, canvas: &Canvas, area: Area) -> Result<()> {
		let words = |text: &str, chosen: bool| Words {
			wrap: false,
			trim: true,
			weight: if chosen { 600 } else { 400 },
			align: if self.tile > 0.0 { Align::Center } else { Align::Start },
			tone: Tone::Fixed(self.ink.body),
			..Words::new(text, self.font)
		};
		let line = canvas.text(&words("Ag国", false), f32::INFINITY).1;
		// 上面的缩略图到了会变高，看着的地方不能跟着跳。
		let kept = self.tops.partition_point(|&t| t <= self.pane.y.at).checked_sub(1).filter(|&i| i < self.sections.len()).map(|i| (i, self.pane.y.at - self.tops[i]));
		self.tops.clear();
		let mut down = EDGE[1];
		for section in &self.sections {
			self.tops.push(down);
			down += self.high(section, line);
		}
		self.tops.push(down);
		self.view = area.height;
		self.pane.fit((area.width, area.height), (0.0, down + EDGE[3]));
		if let Some((i, below)) = kept {
			self.pane.y.to(self.tops[i] + below);
		}
		if std::mem::take(&mut self.reveal) && self.chosen < self.sections.len() {
			self.pane.y.show(self.tops[self.chosen], self.tops[self.chosen + 1]);
		}
		let width = self.pane.x.view - EDGE[0] - EDGE[2];
		for (i, section) in self.sections.iter().enumerate().skip(self.tops.partition_point(|&t| t <= self.pane.y.at).saturating_sub(1)) {
			let top = area.y + self.tops[i] - self.pane.y.at;
			if top > area.bottom() {
				break;
			}
			let whole = Area::new(area.x + EDGE[0], top, width, self.tops[i + 1] - self.tops[i]).shrink(OUTSIDE);
			let chosen = i == self.chosen;
			if chosen {
				canvas.fill(whole, self.corner, self.ink.selection);
				canvas.outline(whole, self.corner, self.ink.accent, 1.0);
			} else if self.over == Some(i) {
				canvas.fill(whole, self.corner, self.ink.hover);
			}
			let inner = whole.shrink(INSIDE).shrink([section.indent, 0.0, 0.0, 0.0]);
			let text = Area { y: inner.bottom() - line, height: line, ..inner };
			if let Some(picture) = &section.picture {
				canvas.picture(picture, Area { height: inner.height - line - 6.0, ..inner })?;
			}
			canvas.words(&words(&section.text, chosen), text, self.ink.body)?;
		}
		self.pane.draw(canvas, area, &self.ink)
	}

	fn at(&self, touch: &Touch) -> Option<usize> {
		let y = touch.y + self.pane.y.at;
		let at = self.tops.partition_point(|&t| t <= y).checked_sub(1)?;
		(at < self.sections.len() && touch.x < self.pane.x.view).then_some(at)
	}

	/// 点了哪一项。
	pub fn touch(&mut self, touch: &Touch) -> Option<usize> {
		if self.pane.touch(touch) {
			self.over = None;
			return None;
		}
		let at = self.at(touch);
		self.over = at.filter(|_| touch.phase != Phase::Leave);
		at.filter(|_| touch.phase == Phase::Down)
	}

	/// 看得见的和前后一屏里还没有缩略图的，离上次要的最近的一张。
	pub fn wanted(&mut self) -> Option<usize> {
		if self.tile == 0.0 || self.tops.len() < 2 {
			return None;
		}
		let (from, to) = (self.pane.y.at - 160.0, self.pane.y.at + self.view + 160.0);
		let next = (0..self.sections.len()).filter(|&i| self.tops[i + 1] > from && self.tops[i] < to && !self.sections[i].asked).take(20).min_by_key(|i| i.abs_diff(self.last))?;
		self.last = next;
		self.sections[next].asked = true;
		Some(next)
	}

	/// 缩略图到了，太多就放掉最早的。
	pub fn arrived(&mut self, at: usize, picture: Rc<Picture>) {
		let Some(section) = self.sections.get_mut(at) else {
			return;
		};
		section.picture = Some(picture);
		self.recent.push_back(at);
		if self.recent.len() > KEPT
			&& let Some(old) = self.recent.pop_front()
		{
			(self.sections[old].picture, self.sections[old].asked) = (None, false);
		}
	}

	pub fn hovering(&self) -> bool {
		self.over.is_some()
	}
}
