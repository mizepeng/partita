//! 预览窗口中间的一块：左边的目录和右边的内容，都自己画、自己滚。

use std::cell::OnceCell;
use std::sync::Arc;

use windows::core::Result;

use super::grid::Grid;
use super::list::{List, Pick};
use super::look::{Ink, Look};
use super::media::Movie;
use super::picture::{Roll, View};
use super::prose::Prose;
use super::sheets::Sheets;
use super::side::Side;
use crate::preview::Kind;
use crate::ui::layout::Measure as _;
use crate::ui::Canvas;
use crate::ui::theme::Tone;
use crate::ui::window::{Poster, Turn};
use crate::ui::{Align, Aloud, Area, Face, Lines, Phase, Touch, Words};

pub enum Content {
	None,
	Prose(Prose),
	Grid(Grid),
	List(List),
	View(View),
	Sheets(Sheets),
}

/// 画出来以后才知道的大小变了：该补哪些画面、目录停在哪一项，要重新看一遍。
pub struct Laid;

/// 放在正中间的说明。
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Notice {
	pub symbol: char,
	pub text: String,
	pub detail: String,
}

pub struct Stage {
	pub content: Content,
	pub side: Option<Side>,
	/// 目录开着。
	pub open: bool,
	pub notice: Option<Notice>,
	pub movie: Option<Movie>,
	pub kind: Kind,
	pub look: Look,
	pub ink: Ink,
	/// 上次画的时候，目录和内容在窗口里哪里。
	side_area: Area,
	area: Area,
	/// 按着的是目录。
	held: Option<bool>,
	pub poster: Option<Poster>,
	/// 换过内容，还没有画。
	pub renewed: bool,
	scale: f32,
	/// 给屏幕阅读器的全部正文，有人来问才整理。
	script: OnceCell<Option<Arc<[u16]>>>,
}

/// 按了鼠标以后要窗口做的事。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Act {
	None,
	/// 点了目录里的第几项。
	Section(usize),
	/// 进选中的文件夹，或者打开选中的文件。
	Enter,
}

/// 鼠标的形状。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pointer {
	Arrow,
	Hand,
	Text,
}

impl Stage {
	pub fn new(look: Look, ink: Ink) -> Self {
		Self { content: Content::None, side: None, open: true, notice: None, movie: None, kind: Kind::Information, look, ink, side_area: Area::default(), area: Area::default(), held: None, poster: None, renewed: false, scale: 0.0, script: OnceCell::new() }
	}

	/// 换上新的内容。
	pub fn put(&mut self, content: Content) {
		(self.content, self.renewed, self.script) = (content, true, OnceCell::new());
	}

	/// 换了外观。正文的字号在排版时就定了，要另外重新排。
	pub fn dress(&mut self, look: &Look, ink: &Ink) {
		(self.look, self.ink, self.renewed) = (look.clone(), *ink, true);
		if let Some(side) = &mut self.side {
			side.dress(look, ink);
		}
		match &mut self.content {
			Content::List(list) => list.dress(look, ink),
			Content::Grid(grid) => grid.dress(look.body(), ink),
			Content::None | Content::Prose(_) | Content::View(_) | Content::Sheets(_) => {}
		}
	}

	/// 窗口里的这个位置在不在这一块上。
	pub fn covers(&self, (x, y): (f32, f32)) -> bool {
		self.area.contains(x, y) || self.side_shown() && self.side_area.contains(x, y) || self.held.is_some()
	}

	pub fn side_shown(&self) -> bool {
		self.open && self.side.is_some()
	}

	/// 目录多宽，`width` 是窗口多宽。
	fn side_width(&self, width: f32) -> f32 {
		(width * 0.29).max(116.0).min(if matches!(self.kind, Kind::Slides | Kind::Pdf) { 170.0 } else { 205.0 })
	}

	pub fn draw(&mut self, canvas: &Canvas, area: Area) -> Result<()> {
		let (corner, hair) = (self.look.paper(), canvas.hair());
		let inner = area.shrink([hair; 4]);
		canvas.rounded(inner, (corner - hair).max(0.0), || self.fill(canvas, inner))?;
		canvas.outline(area, corner, self.ink.stroke, hair);
		Ok(())
	}

	fn fill(&mut self, canvas: &Canvas, area: Area) -> Result<()> {
		let before = (self.side_area, self.area, self.scale);
		let mut stage = area;
		let wide = self.side_width(area.width + 28.0);
		self.side_area = Area::default();
		if self.open
			&& let Some(side) = &mut self.side
		{
			let place = Area { width: wide, ..area };
			stage = area.shrink([wide, 0.0, 0.0, 0.0]);
			canvas.fill(place, 0.0, self.ink.tool);
			canvas.fill(Area { x: place.right() - canvas.hair(), width: canvas.hair(), ..place }, 0.0, self.ink.stroke);
			let title = Words { wrap: false, trim: true, weight: 600, ..Words::new(side.title, self.look.font()) };
			let room = place.shrink([16.0, 13.0, 8.0, 0.0]);
			let high = canvas.text(&title, room.width).1;
			canvas.words(&title, room, self.ink.quiet)?;
			let list = place.shrink([0.0, 13.0 + high + 8.0, canvas.hair(), 0.0]);
			self.side_area = list;
			canvas.clipped(list, || side.draw(canvas, list))?;
		}
		self.area = stage;
		canvas.fill(stage, 0.0, if self.kind == Kind::Pdf { self.ink.desk } else { self.ink.stage });
		let ink = self.ink;
		canvas.clipped(stage, || {
			match &mut self.content {
				Content::None => {}
				Content::Prose(prose) => prose.draw(canvas, stage)?,
				Content::Grid(grid) => grid.draw(canvas, stage)?,
				Content::List(list) => list.draw(canvas, stage)?,
				Content::View(view) => view.draw(canvas, stage, &ink)?,
				Content::Sheets(sheets) => sheets.draw(canvas, stage, &ink)?,
			}
			if let Some(movie) = &mut self.movie {
				movie.draw(canvas, stage)?;
			}
			self.notice.as_ref().map_or(Ok(()), |notice| self.say(notice, canvas, stage))
		})?;
		self.scale = canvas.scale();
		if (std::mem::take(&mut self.renewed) || before != (self.side_area, self.area, self.scale))
			&& let Some(poster) = &self.poster
		{
			poster.send(Laid);
		}
		Ok(())
	}

	/// 图标、一行说明和小字，放在正中间。地方不够时缩小图标，再不够就不画图标。
	fn say(&self, notice: &Notice, canvas: &Canvas, area: Area) -> Result<()> {
		let room = area.shrink([20.0, 8.0, 20.0, 8.0]);
		let text = Words { weight: 600, align: Align::Center, tone: Tone::Fixed(self.ink.body), ..Words::new(&*notice.text, self.look.font() + 3.0) };
		let detail = Words { align: Align::Center, ..Words::new(&*notice.detail, self.look.font()) };
		let high = canvas.text(&text, room.width).1;
		let below = if notice.detail.is_empty() { 0.0 } else { 6.0 + canvas.text(&detail, room.width).1 };
		let free = room.height - high - below;
		let icon = if free >= 92.0 { 74.0 } else if free >= 44.0 { (free - 10.0).floor().min(56.0) } else { 0.0 };
		let gap = if icon == 74.0 { 16.0 } else if icon > 0.0 { 8.0 } else { 0.0 };
		let top = room.y + ((room.height - icon - gap - high - below) / 2.0).max(0.0);
		if icon > 0.0 {
			let badge = Area::new(room.x + (room.width - icon) / 2.0, top, icon, icon);
			canvas.fill(badge, self.look.paper() * icon / 74.0, self.ink.badge);
			let symbol = Words { face: Face::Symbol, wrap: false, align: Align::Center, ..Words::new(notice.symbol, 34.0 * icon / 74.0) };
			canvas.line(&symbol, badge, self.ink.accent)?;
		}
		let at = Area { y: top + icon + gap, height: high, ..room };
		canvas.words(&text, at, self.ink.body)?;
		canvas.words(&detail, Area { y: at.bottom() + 6.0, height: below, ..room }, self.ink.quiet)
	}

	pub fn touch(&mut self, touch: Touch) -> Act {
		let (x, y) = (touch.area.x + touch.x, touch.area.y + touch.y);
		let over = self.side_shown() && self.side_area.contains(x, y);
		if touch.phase == Phase::Down {
			self.held = Some(over);
		}
		let to_side = self.held.unwrap_or(over);
		if touch.phase == Phase::Up {
			self.held = None;
		}
		let within = |area: Area, phase: Phase| Touch { x: x - area.x, y: y - area.y, area, phase, ..touch };
		// 鼠标从一边移到另一边，原来那边要当作移走了。
		let away = |to_side: bool, mine: bool| if touch.phase == Phase::Hover && to_side != mine { Phase::Leave } else { touch.phase };
		let mut act = Act::None;
		if (to_side || matches!(touch.phase, Phase::Hover | Phase::Leave))
			&& let Some(side) = self.side.as_mut().filter(|_| self.open)
			&& let Some(section) = side.touch(&within(self.side_area, away(to_side, true)))
		{
			act = Act::Section(section);
		}
		if to_side && !matches!(touch.phase, Phase::Hover | Phase::Leave) {
			return act;
		}
		let touch = within(self.area, away(to_side, false));
		if touch.phase == Phase::Down && !self.area.contains(x, y) {
			return act;
		}
		match &mut self.content {
			Content::None => {}
			Content::Prose(prose) => prose.touch(&touch),
			Content::Grid(grid) => grid.touch(&touch),
			Content::View(view) => view.touch(&touch),
			Content::Sheets(sheets) => sheets.touch(&touch),
			Content::List(list) => {
				if list.touch(&touch) == Pick::Enter {
					act = Act::Enter;
				}
			}
		}
		act
	}

	/// 滚轮，返回要不要翻页、往下还是往上。
	pub fn wheel(&mut self, turn: &Turn) -> Option<bool> {
		if self.side_shown() && self.side_area.contains(turn.at.0, turn.at.1) {
			if let Some(side) = self.side.as_mut().filter(|_| !turn.across) {
				let page = side.pane.y.view;
				side.pane.y.by(-turn.notches * Turn::step(page));
			}
			return None;
		}
		if !self.area.contains(turn.at.0, turn.at.1) {
			return None;
		}
		let at = (turn.at.0 - self.area.x, turn.at.1 - self.area.y);
		let pages = self.kind != Kind::Image;
		let pane = match &mut self.content {
			Content::None => return None,
			Content::View(view) => {
				return match view.wheel(turn, at, pages) {
					Roll::Page(down) => Some(down),
					Roll::None => None,
				};
			}
			Content::Sheets(sheets) => {
				sheets.wheel(turn, at);
				return None;
			}
			Content::Prose(prose) => &mut prose.pane,
			Content::Grid(grid) => &mut grid.pane,
			Content::List(list) => &mut list.pane,
		};
		if turn.across || turn.shift {
			let page = pane.x.view;
			pane.x.by(turn.notches * Turn::step(page) * if turn.across { 1.0 } else { -1.0 });
		} else {
			let page = pane.y.view;
			pane.y.by(-turn.notches * Turn::step(page));
		}
		None
	}

	/// 鼠标在这里该是什么形状。
	pub fn pointer(&self, (x, y): (f32, f32)) -> Pointer {
		if let Some(side) = self.side.as_ref().filter(|_| self.open)
			&& self.side_area.contains(x, y)
		{
			return if side.hovering() { Pointer::Hand } else { Pointer::Arrow };
		}
		if !self.area.contains(x, y) && self.held != Some(false) {
			return Pointer::Arrow;
		}
		match &self.content {
			Content::Prose(prose) if prose.over_text(x - self.area.x, y - self.area.y) => Pointer::Text,
			Content::List(list) if list.pointed().is_some_and(|r| r.opens()) => Pointer::Hand,
			Content::View(view) if view.dragging() => Pointer::Hand,
			Content::Sheets(sheets) if sheets.dragging() => Pointer::Hand,
			Content::Sheets(sheets) if sheets.over_text(x - self.area.x, y - self.area.y) => Pointer::Text,
			_ => Pointer::Arrow,
		}
	}

	/// 鼠标停着的一行的完整位置，名称显示不全时当提示。
	pub fn tip(&self) -> Option<String> {
		match &self.content {
			Content::List(list) => list.pointed().map(|r| r.path.clone()),
			_ => None,
		}
	}

	/// 给屏幕阅读器看：目录、清单和正文。
	pub fn aloud(&self) -> Aloud {
		let mut lists = Vec::new();
		if self.side_shown()
			&& let Some(side) = &self.side
		{
			lists.push(Lines { name: side.title.to_owned(), main: false, area: self.side_area, lines: side.lines(self.side_area) });
		}
		if let Content::List(list) = &self.content {
			lists.push(Lines { name: String::new(), main: true, area: self.area, lines: list.lines(self.area) });
		}
		let words = self.script.get_or_init(|| match &self.content {
			Content::Prose(prose) => Some(prose.script().encode_utf16().collect()),
			Content::Grid(grid) => Some(grid.script().encode_utf16().collect()),
			_ => None,
		});
		let words = match (&self.content, &self.notice) {
			(Content::Sheets(sheets), _) if sheets.layer.count() > 0 => Some(sheets.layer.script().into()),
			(_, Some(notice)) if words.is_none() => Some(format!("{}\n{}", notice.text, notice.detail).trim_end().encode_utf16().collect()),
			_ => words.clone(),
		};
		Aloud { words, lists }
	}

	/// 屏幕阅读器选中了第几个列表的第几项，返回接着要做的事。
	pub fn pick(&mut self, (list, at): (usize, usize), open: bool) -> Act {
		if list == 0 && self.side_shown() {
			return Act::Section(at);
		}
		let Content::List(rows) = &mut self.content else {
			return Act::None;
		};
		rows.pick(at);
		if open { Act::Enter } else { Act::None }
	}

	/// 自动检查时说说画了什么。
	pub fn describe(&self) -> String {
		let mut lines = Vec::new();
		let place = |a: Area| format!("{:.0},{:.0},{:.0},{:.0}", a.x, a.y, a.width, a.height);
		if self.side_shown()
			&& let Some(side) = &self.side
		{
			lines.push(format!("目录：{} 第 {} 项，共 {} 项 [{}]", side.title, side.chosen + 1, side.count(), place(self.side_area)));
			lines.push(format!("目录各项：{}", side.texts().take(12).collect::<Vec<_>>().join("、")));
		}
		let pane = |p: &super::pane::Pane| format!("{:.0}/{:.0} {:.0}/{:.0}", p.x.at, p.x.furthest(), p.y.at, p.y.furthest());
		let what = match &self.content {
			Content::None => "空".to_owned(),
			Content::Prose(prose) => format!("文字 {}", pane(&prose.pane)),
			Content::Grid(grid) => format!("表格 {}", pane(&grid.pane)),
			Content::List(list) => {
				let row = |i: usize| list.get(i).map(|r| r.name.clone()).unwrap_or_default();
				lines.push(format!("清单各行：{}", (0..list.count().min(20)).map(row).collect::<Vec<_>>().join("、")));
				format!("清单 选中 {} {}", list.chosen.map(row).unwrap_or_default(), pane(&list.pane))
			}
			Content::View(view) => format!("图片 {:.3} {}", view.zoom, pane(&view.pane)),
			Content::Sheets(sheets) => {
				let page = sheets.place(sheets.current);
				lines.push(format!("这一页：{:.2} {:.2} {:.2} {:.2}", self.area.x + page.x, self.area.y + page.y, page.width, page.height));
				lines.push(if sheets.layer.off { "文字层：没有".to_owned() } else { format!("文字层：{} 页有字", sheets.layer.count()) });
				if let Some((from, to)) = sheets.chosen() {
					let end = if to.1 == usize::MAX { "末尾".to_owned() } else { to.1.to_string() };
					lines.push(format!("选中：{} 页 {} 到 {} 页 {end}", from.0 + 1, from.1, to.0 + 1));
				}
				format!("连续 {:.3} 第 {} 页 {}", sheets.zoom, sheets.current + 1, pane(&sheets.pane))
			}
		};
		lines.push(format!("内容：{what} [{}]", place(self.area)));
		if let Some(notice) = &self.notice {
			lines.push(format!("说明：{}|{}", notice.text, notice.detail));
		}
		if let Some(movie) = &self.movie {
			lines.push(format!("解码：{}，{}", if movie.borrowed() { "借来的" } else { "系统的" }, if movie.seen() { "有画面" } else { "没有画面" }));
			lines.push(format!("播放：{}{}", if movie.playing { "在播" } else { "停着" }, movie.time().map(|(a, b)| format!(" {a:.1}/{b:.1}")).unwrap_or_default()));
		}
		lines.join("\n")
	}
}
