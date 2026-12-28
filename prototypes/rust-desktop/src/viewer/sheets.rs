//! PDF 连续阅读：一段里的各页按大小从上到下排成一列，滚动条贯穿整段。
//! 只给看得见的和上下各一页要像素，滚出去就放掉。规则与 WPF 版 `Views/FilePreviewWindow.Sheets.cs` 一致。

use std::collections::BTreeMap;
use std::rc::Rc;

use windows::core::Result;

use super::letters::{Hit, KEPT, Layer, Letters, Place};
use super::look::Ink;
use super::pane::{BAR, Pane};
use super::picture::ZOOM;
use crate::preview::LONGEST_EDGE;
use crate::ui::{Canvas, Picture};
use crate::ui::window::Turn;
use crate::ui::{Area, Phase, Touch};

/// 页边和页与页之间的空。
const EDGE: f32 = 8.0;
const GAP: f32 = 12.0;

#[derive(Clone, Default)]
struct Page {
	picture: Option<Rc<Picture>>,
	/// 已经要过多少像素，没要到也不对同一个大小反复要。
	asked: u32,
}

pub struct Sheets {
	/// 各页的宽和高，DIP。
	sizes: Vec<(f32, f32)>,
	tops: Vec<f32>,
	widest: f32,
	pub zoom: f32,
	factor: f32,
	pub pane: Pane,
	pages: BTreeMap<usize, Page>,
	/// 看得见的一块多大和屏幕缩放。
	room: (f32, f32),
	scale: f32,
	/// 点目录、翻页跳到的那一页，自己滚动以前一直当作当前页，免得短的一页被旁边的抢走。
	target: Option<usize>,
	pub current: usize,
	drag: Option<(f32, f32)>,
	/// 第一页是整份文档的第几页，和整份文档有几页。
	from: usize,
	total: usize,
	pub layer: Layer,
	/// 正在拖着选字，鼠标在哪里。
	selecting: Option<(f32, f32)>,
}

impl Sheets {
	/// `at` 是先看第几页，`picture` 是它已经读好的画面。`whole` 是第一页在整份文档里是第几页，和整份文档有几页。
	pub fn new(sizes: Vec<(f32, f32)>, at: usize, picture: Rc<Picture>, zoom: f32, whole: (usize, usize)) -> Self {
		let widest = sizes.iter().map(|s| s.0).fold(1.0, f32::max);
		let asked = picture.width.max(picture.height);
		let pages = BTreeMap::from([(at, Page { picture: Some(picture), asked })]);
		Self { tops: Vec::new(), widest, zoom, factor: 0.0, pane: Pane::default(), pages, room: (0.0, 0.0), scale: 1.0, target: Some(at), current: at, drag: None, from: whole.0, total: whole.1, layer: Layer::default(), selecting: None, sizes }
	}

	pub fn count(&self) -> usize {
		self.sizes.len()
	}

	/// 最宽的一页撑满宽度，别的按同一比例缩放。多减 1 吸收取整的误差，免得出现横的滚动条。
	fn lay(&mut self) {
		self.factor = ((self.room.0 - 2.0 * EDGE - BAR - 1.0) / self.widest).max(0.001) * self.zoom;
		self.tops.clear();
		let mut down = EDGE;
		for size in &self.sizes {
			self.tops.push(down);
			down += size.1 * self.factor + GAP;
		}
		self.pane.fit(self.room, (self.widest * self.factor + 2.0 * EDGE, down - GAP + EDGE));
	}

	/// 看得见的一块换了大小。画面上原来在最上面的内容留在原处。
	fn resize(&mut self, room: (f32, f32), scale: f32) {
		if (room, scale) == (self.room, self.scale) && !self.tops.is_empty() {
			return;
		}
		let kept = (!self.tops.is_empty()).then(|| self.anchor(0.0, 0.0));
		(self.room, self.scale) = (room, scale);
		self.lay();
		match (self.target, kept) {
			(Some(target), _) => self.jump(target),
			(None, Some(kept)) => self.restore(kept, 0.0, 0.0),
			_ => {}
		}
		self.follow();
	}

	/// 窗口里的一个位置在第几页、页里的什么比例、离左边多远。
	fn anchor(&self, x: f32, y: f32) -> (usize, f32, f32) {
		let page = self.at(self.pane.y.at + y);
		let down = (self.pane.y.at + y - self.tops[page]) / (self.sizes[page].1 * self.factor);
		(page, down, (self.pane.x.at + x - self.left() - EDGE) / self.factor)
	}

	fn restore(&mut self, (page, down, across): (usize, f32, f32), x: f32, y: f32) {
		self.pane.y.to(self.tops[page] + down * self.sizes[page].1 * self.factor - y);
		self.pane.x.to(EDGE + across * self.factor - x);
	}

	/// 整列比窗口窄时居中，左边空多少。
	fn left(&self) -> f32 {
		((self.pane.x.view - self.pane.x.whole) / 2.0).max(0.0)
	}

	/// 这一页在窗口里哪里。
	pub fn place(&self, page: usize) -> Area {
		let (width, height) = self.sizes[page];
		let left = self.left() + EDGE - self.pane.x.at + (self.widest - width) * self.factor / 2.0;
		Area::new(left, self.tops.get(page).copied().unwrap_or(0.0) - self.pane.y.at, width * self.factor, height * self.factor)
	}

	/// 上边不低于 `y` 的最后一页。
	fn at(&self, y: f32) -> usize {
		self.tops.partition_point(|&t| t <= y).saturating_sub(1)
	}

	pub fn jump(&mut self, page: usize) {
		let page = page.min(self.sizes.len() - 1);
		self.target = Some(page);
		if let Some(top) = self.tops.get(page) {
			self.pane.y.to(top - EDGE);
		}
		self.follow();
	}

	/// 滚动以后算出现在是第几页，放掉滚远了的。
	fn follow(&mut self) {
		if self.tops.is_empty() {
			self.current = self.target.unwrap_or(0);
			return;
		}
		let (top, bottom) = (self.pane.y.at, self.pane.y.at + self.pane.y.view);
		let mut first = self.at(top);
		if self.tops[first] + self.sizes[first].1 * self.factor < top && first + 1 < self.tops.len() {
			first += 1;
		}
		let last = self.at(bottom).max(first);
		let (from, to) = (first.saturating_sub(1), (last + 1).min(self.tops.len() - 1));
		self.pages.retain(|page, _| (from..=to).contains(page));
		for page in from..=to {
			self.pages.entry(page).or_default();
		}
		self.target = self.target.filter(|t| (first..=last).contains(t));
		self.current = self.target.unwrap_or_else(|| self.most_visible(first, last, top, bottom));
	}

	/// 露出比例最大的一页，一样大取靠前的，滚到底取最后一页。
	fn most_visible(&self, first: usize, last: usize, top: f32, bottom: f32) -> usize {
		if self.pane.y.furthest() >= 1.0 && self.pane.y.at_edge(true) {
			return last;
		}
		let mut best = (first, -1.0);
		for page in first..=last {
			let height = self.sizes[page].1 * self.factor;
			let shown = (bottom.min(self.tops[page] + height) - top.max(self.tops[page])) / height;
			if shown > best.1 + 0.01 {
				best = (page, shown);
			}
		}
		best.0
	}

	/// 这一页在屏幕上最长的边有多少像素，按 64 取整，免得每缩放一级都重画。
	fn edge(&self, page: usize) -> u32 {
		let (width, height) = self.sizes[page];
		let pixels = width.max(height) * self.factor * self.scale;
		((pixels / 64.0).ceil() as u32 * 64).clamp(256, LONGEST_EDGE)
	}

	/// 下一个要像素的页和最长的边，离当前页近的在前。现有的不够八成就重新要。
	pub fn wanted(&self) -> Option<(usize, u32)> {
		if self.tops.is_empty() {
			return None;
		}
		let mut pages: Vec<usize> = self.pages.keys().copied().collect();
		pages.sort_by_key(|p| p.abs_diff(self.current));
		pages.into_iter().map(|p| (p, self.edge(p))).find(|&(p, edge)| (self.pages[&p].asked as f32) < edge as f32 * 0.8)
	}

	pub fn asked(&mut self, page: usize, edge: u32) {
		if let Some(page) = self.pages.get_mut(&page) {
			page.asked = edge;
		}
	}

	pub fn arrived(&mut self, page: usize, picture: Rc<Picture>) {
		if let Some(page) = self.pages.get_mut(&page) {
			page.asked = page.asked.max(picture.width.max(picture.height));
			page.picture = Some(picture);
		}
	}

	/// 离当前页最近、留得下的这些页。缩得很小时看得见的可能更多，都去读的话新读的挤掉还要显示的，没完没了。
	fn near(&self) -> Vec<usize> {
		let mut pages: Vec<usize> = self.pages.keys().copied().collect();
		pages.sort_by_key(|p| p.abs_diff(self.current));
		pages.truncate(KEPT);
		pages.iter_mut().for_each(|p| *p += self.from);
		pages
	}

	/// 下一个要读文字的页，整份文档里的页码。
	pub fn unread(&self) -> Option<usize> {
		if self.tops.is_empty() { None } else { self.layer.wanted(self.near()) }
	}

	/// 读到了一页的文字。
	pub fn read(&mut self, page: usize, letters: Letters) {
		let near = self.near();
		self.layer.put(page, letters, &near);
	}

	/// 窗口里的一个位置点到哪一页的哪个字。
	fn hit(&self, (x, y): (f32, f32), nearest: bool) -> Option<(usize, Hit)> {
		if self.tops.is_empty() {
			return None;
		}
		let mut page = self.at(self.pane.y.at + y);
		// 在两页中间的空白里，靠近下一页就算下一页的开头。
		if page + 1 < self.tops.len() && y > self.place(page).bottom() + GAP / 2.0 {
			page += 1;
		}
		let place = self.place(page);
		let hit = self.layer.of(self.from + page)?.hit((x - place.x, y - place.y), (place.width, place.height), nearest)?;
		Some((self.from + page, hit))
	}

	/// 鼠标在字上。
	pub fn over_text(&self, x: f32, y: f32) -> bool {
		self.selecting.is_some() || self.drag.is_none() && self.pane.free() && self.hit((x, y), false).is_some_and(|(_, hit)| hit.on)
	}

	/// 从字上按下时开始选，返回真。双击选词，三击选行。不在字上就撤掉选区。
	fn select(&mut self, touch: &Touch) -> bool {
		let Some((page, hit)) = self.hit((touch.x, touch.y), false).filter(|(_, hit)| hit.on) else {
			self.layer.unselect();
			return false;
		};
		self.layer.used(page);
		let whole = match (touch.clicks, self.layer.of(page)) {
			(2, Some(letters)) => Some(letters.word(hit.at)),
			(3.., Some(letters)) => Some(letters.line(hit.at)),
			_ => None,
		};
		if let Some((from, to)) = whole {
			self.layer.choose((page, from), (page, to));
		} else {
			self.layer.choose((page, hit.caret), (page, hit.caret));
			self.selecting = Some((touch.x, touch.y));
		}
		true
	}

	/// 选到鼠标那里，在外面时算到最近的边上。
	fn extend(&mut self) {
		let Some((x, y)) = self.selecting else {
			return;
		};
		let within = (x.clamp(0.0, self.pane.x.view), y.clamp(0.0, self.pane.y.view));
		if let Some((page, hit)) = self.hit(within, true) {
			self.layer.used(page);
			self.layer.extend((page, hit.caret));
		}
	}

	/// 拖着选字拖出了边，往外多少。
	fn outside(&self) -> (f32, f32) {
		let past = |at: f32, view: f32| if at < 0.0 { at } else { (at - view).max(0.0) };
		self.selecting.map_or((0.0, 0.0), |(x, y)| (past(x, self.pane.x.view), past(y, self.pane.y.view)))
	}

	/// 该不该隔一会儿滚一点。
	pub fn crawling(&self) -> bool {
		self.outside() != (0.0, 0.0)
	}

	/// 拖着选字拖在外面时，往那边滚一点，选区跟着长。
	pub fn crawl(&mut self) {
		let (x, y) = self.outside();
		self.pane.x.by((x / 2.0).clamp(-40.0, 40.0));
		self.pane.y.by((y / 2.0).clamp(-40.0, 40.0));
		self.follow();
		self.extend();
	}

	/// 选中整份文档的字。
	pub fn select_all(&mut self) {
		if !self.layer.off {
			self.layer.choose((0, 0), (self.total.max(1) - 1, usize::MAX));
		}
	}

	pub fn chosen(&self) -> Option<(Place, Place)> {
		self.layer.chosen()
	}

	/// 有字可以选，或者已经选着。
	pub fn readable(&self) -> bool {
		!self.layer.off && (self.layer.count() > 0 || self.layer.chosen().is_some())
	}

	pub fn draw(&mut self, canvas: &Canvas, area: Area, ink: &Ink) -> Result<()> {
		self.resize((area.width, area.height), canvas.scale());
		let [r, g, b, _] = ink.accent;
		for (&page, held) in &self.pages {
			let place = self.place(page);
			let to = Area { x: area.x + place.x, y: area.y + place.y, ..place };
			if to.bottom() < area.y || to.y > area.bottom() {
				continue;
			}
			// 页面都是白底的，还没读好时也用白色，画面到了不会闪。
			match &held.picture {
				Some(picture) => canvas.stretch(picture, None, to)?,
				None => canvas.fill(canvas.snapped(to), 0.0, [1.0; 4]),
			}
			for run in self.layer.runs(self.from + page) {
				canvas.fill(Area::new(to.x + run.x * to.width, to.y + run.y * to.height, run.width * to.width, run.height * to.height), 0.0, [r, g, b, 0.35]);
			}
		}
		self.pane.draw(canvas, area, ink)
	}

	pub fn magnify(&mut self, by: f32, at: Option<(f32, f32)>) {
		if self.tops.is_empty() {
			return;
		}
		self.target = None;
		let (x, y) = at.unwrap_or((self.pane.x.view / 2.0, self.pane.y.view / 2.0));
		let kept = self.anchor(x, y);
		self.zoom = (self.zoom * by).clamp(ZOOM.0, ZOOM.1);
		self.lay();
		self.restore(kept, x, y);
		self.follow();
	}

	pub fn reset(&mut self) {
		let page = self.current;
		self.zoom = 1.0;
		self.lay();
		self.pane.x.to(0.0);
		self.jump(page);
	}

	pub fn wheel(&mut self, turn: &Turn, at: (f32, f32)) {
		if turn.control {
			self.magnify(if turn.notches > 0.0 { 1.15 } else { 1.0 / 1.15 }, Some(at));
			return;
		}
		self.target = None;
		if turn.across {
			self.pane.x.by(turn.notches * Turn::step(self.pane.x.view));
		} else if turn.shift {
			self.pane.x.by(-turn.notches * Turn::step(self.pane.x.view));
		} else {
			self.pane.y.by(-turn.notches * Turn::step(self.pane.y.view));
		}
		self.follow();
	}

	pub fn roll(&mut self, by: f32) {
		self.target = None;
		self.pane.y.by(by);
		self.follow();
	}

	pub fn touch(&mut self, touch: &Touch) {
		if self.drag.is_none() && self.selecting.is_none() && self.pane.touch(touch) {
			if matches!(touch.phase, Phase::Down | Phase::Move) {
				self.target = None;
				self.follow();
			}
			return;
		}
		match touch.phase {
			Phase::Down => {
				self.target = None;
				if self.select(touch) {
					return;
				}
				if touch.clicks == 2 {
					self.reset();
				} else {
					self.drag = Some((touch.x, touch.y));
				}
			}
			Phase::Move if self.selecting.is_some() => {
				self.selecting = Some((touch.x, touch.y));
				self.extend();
			}
			Phase::Move if self.drag.is_some() => {
				if let Some((x, y)) = self.drag.replace((touch.x, touch.y)) {
					self.pane.x.by(x - touch.x);
					self.pane.y.by(y - touch.y);
					self.follow();
				}
			}
			Phase::Up => (self.drag, self.selecting) = (None, None),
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

	fn sheets(count: usize) -> Sheets {
		let mut made = Sheets::new(vec![(600.0, 800.0); count], 0, Rc::new(Picture::new(600, 800, Vec::new())), 1.0, (0, count));
		// 宽度正好让一页占 600。
		made.resize((600.0 + 2.0 * EDGE + BAR + 1.0, 500.0), 1.0);
		made
	}

	#[test]
	fn pages_stack_with_gaps() {
		let made = sheets(3);
		assert_eq!((made.factor, &*made.tops), (1.0, &[8.0, 820.0, 1632.0][..]));
		assert_eq!(made.pane.y.whole, 2440.0);
	}

	#[test]
	fn only_nearby_pages_are_kept() {
		let mut made = sheets(10);
		assert_eq!(made.pages.keys().copied().collect::<Vec<_>>(), [0, 1]);
		made.jump(5);
		assert_eq!((made.current, made.pages.keys().copied().collect::<Vec<_>>()), (5, vec![4, 5, 6]));
		assert_eq!(made.wanted(), Some((5, 832)));
		made.asked(5, 832);
		assert_eq!(made.wanted().map(|w| w.0), Some(4));
	}

	#[test]
	fn current_page_is_the_most_visible() {
		let mut made = sheets(3);
		made.roll(500.0);
		assert_eq!(made.current, 0);
		made.roll(200.0);
		assert_eq!(made.current, 1);
		made.roll(1e6);
		assert_eq!(made.current, 2);
		// 跳过去的那一页算当前页，直到自己滚动。
		made.jump(1);
		assert_eq!(made.current, 1);
	}

	/// 每页中间有一行「abcd」，每个字宽 60、高 80。
	fn letters() -> Letters {
		let place = |part: f32| ((part * 65535.0).round() as u16).to_le_bytes();
		let mut data: Vec<u8> = b"abcd".iter().flat_map(|c| [*c, 0]).collect();
		(0..4).for_each(|n| data.extend([0.1 * n as f32, 0.5, 0.1 * (n + 1) as f32, 0.6].map(place).as_flattened()));
		Letters::read(&data).expect("长度对")
	}

	fn touch(phase: Phase, x: f32, y: f32) -> Touch {
		Touch { phase, x, y, area: Area::new(0.0, 0.0, 627.0, 500.0), clicks: 1, shift: false, control: false }
	}

	#[test]
	fn text_is_read_after_pictures_and_selected_by_dragging() {
		let mut made = sheets(10);
		assert_eq!(made.unread(), Some(0));
		made.read(0, letters());
		made.read(1, letters());
		assert_eq!(made.unread(), None);
		// 页面从 (8, 8) 起，第一行在 408 到 488。
		made.touch(&touch(Phase::Down, 8.0 + 70.0, 450.0));
		assert!(made.over_text(300.0, 300.0) && !made.dragging());
		made.touch(&touch(Phase::Move, 8.0 + 170.0, 450.0));
		assert_eq!(made.chosen(), Some(((0, 1), (0, 3))));
		assert!(!made.crawling());
		// 拖出下边就往下滚，选到下一页。
		made.touch(&touch(Phase::Move, 8.0 + 130.0, 600.0));
		assert!(made.crawling());
		for _ in 0..30 {
			made.crawl();
		}
		assert_eq!((made.pane.y.at, made.chosen()), (1200.0, Some(((0, 1), (1, 2)))));
		made.touch(&touch(Phase::Up, 0.0, 600.0));
		assert!(!made.crawling());
		// 从空白处按下就撤掉，改成拖动页面。
		made.touch(&touch(Phase::Down, 300.0, 100.0));
		assert!(made.chosen().is_none() && made.dragging());
	}

	#[test]
	fn whole_document_can_be_selected() {
		let mut made = sheets(3);
		(made.from, made.total) = (1000, 1003);
		made.select_all();
		assert_eq!(made.chosen(), Some(((0, 0), (1002, usize::MAX))));
		assert_eq!(made.unread(), Some(1000));
		made.layer.off = true;
		assert!(!made.readable() && made.unread().is_none());
	}

	#[test]
	fn zooming_and_resizing_keep_the_place() {
		let mut made = sheets(5);
		made.roll(1000.0);
		let before = made.anchor(100.0, 100.0);
		made.magnify(2.0, Some((100.0, 100.0)));
		let after = made.anchor(100.0, 100.0);
		assert_eq!(before.0, after.0);
		assert!((before.1 - after.1).abs() < 1e-3 && (before.2 - after.2).abs() < 0.1, "{before:?} {after:?}");
		let before = made.anchor(0.0, 0.0);
		made.resize((900.0, 700.0), 1.5);
		let after = made.anchor(0.0, 0.0);
		assert!(before.0 == after.0 && (before.1 - after.1).abs() < 1e-3, "{before:?} {after:?}");
	}
}
