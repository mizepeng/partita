//! 文字内容：纯文本、代码和排好版的文章。按段排、按段画，只画看得见的，能跨段选中和复制。

use std::rc::Rc;

use windows::Win32::Graphics::DirectWrite::{DWRITE_HIT_TEST_METRICS, IDWriteTextLayout};
use windows::core::{BOOL, Result};

use super::article::{self, Block, Rich, Style};
use super::code::{self, Token};
use super::look::{Ink, Look};
use super::pane::Pane;
use crate::preview::Figure;
use crate::ui::layout::Measure as _;
use crate::ui::{Canvas, Picture, boxes};
use crate::ui::theme::{Color, Tone};
use crate::ui::{Area, Face, Phase, Span, Touch, Words};

/// 四周的空，依次是左、上、右、下。
const EDGE: [f32; 4] = [24.0, 19.0, 26.0, 19.0];
/// 文章最宽多少。
const WIDEST: f32 = 870.0;
/// 行号和正文隔多远。
const NUMBERS_GAP: f32 = 22.0;

enum Body {
	Words(Words),
	Figure(usize),
	Rule,
}

/// 一段：一行文字、一个段落、表格里的一格或者一张插图。
struct Piece {
	body: Body,
	/// 段外的空，依次是上、下。
	outside: (f32, f32),
	/// 段内的空，底色画到这里。
	inside: [f32; 4],
	/// 底色和左边一道强调色。
	back: Option<Color>,
	bar: bool,
	/// 表格里的一格：第几行、第几列、一共几列。
	cell: Option<(usize, usize, usize)>,
	/// 排好以后在内容里的位置，连段内的空。
	area: Area,
}

impl Piece {
	fn new(body: Body) -> Self {
		Self { body, outside: (0.0, 0.0), inside: [0.0; 4], back: None, bar: false, cell: None, area: Area::default() }
	}

	fn words(&self) -> Option<&Words> {
		match &self.body {
			Body::Words(words) => Some(words),
			_ => None,
		}
	}

	/// 文字本身的位置。
	fn inner(&self) -> Area {
		self.area.shrink(self.inside)
	}

	/// 内容有几个 UTF-16 单元。
	fn units(&self) -> u32 {
		self.words().map_or(0, |w| w.text.encode_utf16().count() as u32)
	}
}

/// 第几段的第几个 UTF-16 单元。
type Spot = (usize, u32);

pub struct Prose {
	pieces: Vec<Piece>,
	pub pane: Pane,
	/// 按多宽、什么样子排的，变了就重排。
	laid: Option<(f32, f32)>,
	/// 代码不折行，前面有行号。
	numbers: Option<f32>,
	line: f32,
	size: f32,
	article: bool,
	/// 各个标题是第几段。
	pub headings: Vec<(usize, String, usize)>,
	/// 选中的一段，从按下的地方到现在的地方。
	chosen: Option<(Spot, Spot)>,
	dragging: bool,
	/// 双击以后按词选，三击按段选。
	grain: u32,
	pictures: Option<Rc<Picture>>,
	figures: Vec<Figure>,
	/// 目录里点中的标题。
	picked: usize,
	ink: Ink,
	/// 画在屏幕上的各段的排版，按鼠标时用。
	shown: Vec<(usize, IDWriteTextLayout)>,
}

impl Prose {
	fn empty(look: &Look, ink: &Ink) -> Self {
		Self {
			pieces: Vec::new(),
			pane: Pane::default(),
			laid: None,
			numbers: None,
			line: (look.body() * 1.68).ceil(),
			size: look.body(),
			article: false,
			headings: Vec::new(),
			chosen: None,
			dragging: false,
			grain: 1,
			pictures: None,
			figures: Vec::new(),
			picked: 0,
			ink: *ink,
			shown: Vec::new(),
		}
	}

	/// 照原样一行一行显示。`code` 用等宽字体、带行号、不折行，`hash` 不空时按词上色。
	pub fn plain(text: &str, code: bool, hash: Option<bool>, look: &Look, ink: &Ink) -> Self {
		let mut made = Self::empty(look, ink);
		let text = text.trim_end_matches(['\r', '\n']);
		let mut colors = hash.map(|hash| code::color(text, hash)).unwrap_or_default().into_iter();
		for line in text.split('\n') {
			let line = line.trim_end_matches('\r');
			let mut words = Words { wrap: !code, line: Some(made.line), tone: Tone::Fixed(ink.body), ..Words::new(line, made.size) };
			if code {
				words.face = Face::Mono;
			}
			for (start, end, token) in colors.next().unwrap_or_default() {
				let tone = match token {
					Token::Comment => ink.comment,
					Token::Text => ink.string,
					Token::Number => ink.number,
					Token::Keyword => ink.keyword,
				};
				words.spans.push(Span { start, end, tone: Some(Tone::Fixed(tone)), ..Default::default() });
			}
			made.pieces.push(Piece::new(Body::Words(words)));
		}
		if code {
			made.numbers = Some(0.0);
		}
		made
	}

	/// 排好版的文章。后一项是没有排完。
	pub fn article(text: &str, plain: bool, figures: Vec<Figure>, pictures: Option<Rc<Picture>>, look: &Look, ink: &Ink) -> (Self, bool) {
		let mut made = Self::empty(look, ink);
		(made.article, made.size) = (true, look.body() + 1.0);
		made.line = (made.size * 1.72).ceil();
		let (blocks, partial) = article::parse(text, &figures, plain);
		(made.figures, made.pictures) = (figures, pictures);
		for block in blocks {
			made.add(block);
		}
		(made, partial)
	}

	fn dress(&self, rich: Rich) -> Words {
		let mut words = Words { line: Some(self.line), tone: Tone::Fixed(self.ink.body), ..Words::new(rich.text, self.size) };
		words.spans = rich
			.marks
			.into_iter()
			.map(|(start, end, style)| {
				let span = Span { start, end, ..Default::default() };
				match style {
					Style::Bold => Span { bold: true, ..span },
					Style::Italic => Span { italic: true, ..span },
					Style::Code => Span { mono: true, shade: Some(Tone::Fixed(self.ink.selection)), ..span },
					Style::Link => Span { tone: Some(Tone::Fixed(self.ink.accent)), ..span },
				}
			})
			.collect();
		words
	}

	fn add(&mut self, block: Block) {
		let ink = self.ink;
		let piece = match block {
			Block::Heading(depth, rich) => {
				let size = self.size * [1.65, 1.32, 1.12][depth.min(3) - 1];
				self.headings.push((self.pieces.len(), rich.text.clone(), depth));
				let words = Words { weight: 600, size, line: Some((size * 1.42).ceil()), ..self.dress(rich) };
				Piece { inside: [0.0, if self.headings.len() == 1 { 0.0 } else { 16.0 }, 0.0, 10.0], ..Piece::new(Body::Words(words)) }
			}
			Block::Prose(rich) => Piece { inside: [0.0, 2.0, 0.0, 8.0], ..Piece::new(Body::Words(self.dress(rich))) },
			Block::Item(rich) => Piece { inside: [12.0, 0.0, 0.0, 3.0], ..Piece::new(Body::Words(self.dress(rich))) },
			Block::Quote(rich) => Piece { inside: [17.0, 6.0, 4.0, 6.0], outside: (4.0, 12.0), bar: true, ..Piece::new(Body::Words(self.dress(rich))) },
			Block::Code(text) => {
				let words = Words { face: Face::Mono, ..self.dress(Rich { text, marks: Vec::new() }) };
				Piece { inside: [14.0, 10.0, 14.0, 10.0], outside: (5.0, 15.0), back: Some(ink.side), ..Piece::new(Body::Words(words)) }
			}
			Block::Rule => Piece { outside: (10.0, 12.0), ..Piece::new(Body::Rule) },
			Block::Figure(figure) => Piece { outside: (8.0, 16.0), ..Piece::new(Body::Figure(figure)) },
			Block::Table(rows) => {
				let columns = rows.first().map_or(1, Vec::len);
				let last = rows.len() - 1;
				for (number, row) in rows.into_iter().enumerate() {
					for (column, rich) in row.into_iter().enumerate().take(columns) {
						let mut words = self.dress(rich);
						words.weight = if number == 0 { 600 } else { 400 };
						self.pieces.push(Piece {
							inside: [10.0, 5.0, 10.0, 6.0],
							outside: (0.0, if number == last { 12.0 } else { 0.0 }),
							back: (number == 0).then_some(ink.group),
							cell: Some((number, column, columns)),
							..Piece::new(Body::Words(words))
						});
					}
				}
				return;
			}
		};
		self.pieces.push(piece);
	}

	/// 按 `size` 大的一块排好每一段。
	fn lay(&mut self, canvas: &Canvas, size: (f32, f32)) -> Result<()> {
		if self.laid == Some((size.0, canvas.scale())) {
			self.pane.fit(size, (self.pane.x.whole, self.pane.y.whole));
			return Ok(());
		}
		// 换了宽度以后，最上面那一段留在原处。
		let kept = self.pieces.iter().position(|p| p.area.bottom() > self.pane.y.at + EDGE[1]).map(|i| (i, self.pane.y.at - self.pieces[i].area.y));
		let mut left = EDGE[0];
		let mut room = (size.0 - EDGE[0] - EDGE[2]).max(60.0);
		if let Some(numbers) = &mut self.numbers {
			let widest = Words { face: Face::Mono, wrap: false, ..Words::new(self.pieces.len().to_string(), self.size) };
			*numbers = canvas.text(&widest, f32::INFINITY).0.ceil();
			left += *numbers + NUMBERS_GAP;
			room = f32::INFINITY;
		} else {
			// 竖的滚动条占的地方先让出来，免得排完了又变窄。
			room = (room - super::pane::BAR).max(60.0);
			if self.article && room > WIDEST {
				left += (room - WIDEST) / 2.0;
				room = WIDEST;
			}
		}
		let mut down = EDGE[1];
		let mut widest: f32 = 0.0;
		let mut at = 0;
		while at < self.pieces.len() {
			// 表格的一行一起排，高度取最高的一格。
			let count = self.pieces[at].cell.map_or(1, |(number, ..)| 1 + self.pieces[at + 1..].iter().take_while(|p| p.cell.is_some_and(|(n, column, _)| n == number && column > 0)).count());
			let above = self.pieces[at].outside.0;
			let mut tallest: f32 = 0.0;
			for piece in &mut self.pieces[at..at + count] {
				let (x, width) = piece.cell.map_or((0.0, room), |(_, column, all)| (room / all as f32 * column as f32, room / all as f32));
				let inner = width - piece.inside[0] - piece.inside[2];
				let (wide, high) = match &piece.body {
					Body::Words(words) => canvas.text(words, inner),
					Body::Rule => (inner, 1.0),
					Body::Figure(figure) => {
						let figure = self.figures[*figure];
						let shrink = (inner / figure.width.max(1) as f32).min(1.0);
						(figure.width as f32 * shrink, figure.height as f32 * shrink)
					}
				};
				widest = widest.max(wide);
				let width = if width.is_finite() { width } else { wide };
				piece.area = Area::new(left + x, down + above, width, high + piece.inside[1] + piece.inside[3]);
				tallest = tallest.max(piece.area.height);
			}
			for piece in &mut self.pieces[at..at + count] {
				piece.area.height = tallest;
			}
			down += above + tallest + self.pieces[at].outside.1;
			at += count;
		}
		let wide = if self.numbers.is_some() { left + widest + self.size + EDGE[2] } else { 0.0 };
		self.pane.fit(size, (wide, down + EDGE[3]));
		if let Some((piece, below)) = kept.filter(|_| self.laid.is_some()) {
			self.pane.y.to(self.pieces[piece].area.y + below);
		}
		self.laid = Some((size.0, canvas.scale()));
		Ok(())
	}

	pub fn draw(&mut self, canvas: &Canvas, area: Area) -> Result<()> {
		self.lay(canvas, (area.width, area.height))?;
		let (x, y) = (area.x - self.pane.x.at, area.y - self.pane.y.at);
		let chosen = self.chosen();
		self.shown.clear();
		let first = self.pieces.partition_point(|p| p.area.bottom() < self.pane.y.at);
		for (i, piece) in self.pieces.iter().enumerate().skip(first) {
			if piece.area.y > self.pane.y.at + self.pane.y.view {
				break;
			}
			let whole = Area { x: piece.area.x + x, y: piece.area.y + y, ..piece.area };
			if let Some(back) = piece.back {
				canvas.fill(whole, 0.0, back);
			}
			if piece.bar {
				canvas.fill(Area { width: 3.0, ..whole }, 0.0, self.ink.accent);
			}
			if piece.cell.is_some() {
				canvas.fill(Area { y: whole.bottom() - canvas.hair(), height: canvas.hair(), ..whole }, 0.0, self.ink.stroke);
			}
			let inner = whole.shrink(piece.inside);
			match &piece.body {
				Body::Words(words) => {
					if self.numbers.is_some() {
						let number = Words { face: Face::Mono, wrap: false, align: crate::ui::Align::End, line: Some(self.line), ..Words::new((i + 1).to_string(), self.size) };
						let width = self.numbers.unwrap_or_default();
						canvas.words(&number, Area { x: area.x + EDGE[0] - self.pane.x.at, width, ..inner }, self.ink.comment)?;
					}
					// 不折行的不限宽度，和量的时候一样。
					let wide = if words.wrap { inner.width } else { f32::INFINITY };
					let layout = canvas.layout(words, wide)?;
					self.shown.push((i, layout.clone()));
					if let Some((from, to)) = chosen
						&& i >= from.0
						&& i <= to.0
					{
						let units = piece.units();
						let (start, end) = (if i == from.0 { from.1 } else { 0 }, if i == to.0 { to.1 } else { units });
						let [r, g, b, _] = self.ink.accent;
						if end > start {
							for part in boxes(&layout, start, end) {
								canvas.fill(Area { x: inner.x + part.x, y: inner.y + part.y, ..part }, 0.0, [r, g, b, 0.4]);
							}
						}
						// 换行也选中了，在行尾露出一小块。
						if i < to.0 && units == 0 {
							canvas.fill(Area { width: 5.0, height: self.line, ..inner }, 0.0, [r, g, b, 0.4]);
						}
					}
					canvas.words(words, Area { width: wide, ..inner }, self.ink.body)?;
				}
				Body::Rule => canvas.fill(Area { height: canvas.hair(), ..inner }, 0.0, self.ink.stroke),
				Body::Figure(figure) => {
					let figure = self.figures[*figure];
					let shrink = (inner.width / figure.width.max(1) as f32).min(1.0);
					let (wide, high) = (figure.width as f32 * shrink, figure.height as f32 * shrink);
					let to = Area::new(inner.x + (inner.width - wide) / 2.0, inner.y, wide, high);
					if let Some(pictures) = &self.pictures {
						canvas.stretch(pictures, Some(Area::new(0.0, figure.y as f32, figure.width as f32, figure.height as f32)), to)?;
					}
				}
			}
		}
		self.pane.draw(canvas, area, &self.ink)
	}

	/// 选中的一段，前面的在前。
	fn chosen(&self) -> Option<(Spot, Spot)> {
		self.chosen.map(|(a, b)| if a <= b { (a, b) } else { (b, a) }).filter(|(a, b)| a != b)
	}

	/// 内容里的这个位置是哪个字前面。
	fn spot(&self, x: f32, y: f32) -> Spot {
		let mut at = self.pieces.partition_point(|p| p.area.bottom() <= y).min(self.pieces.len().saturating_sub(1));
		// 表格的一行里按左右找到那一格。
		while at + 1 < self.pieces.len() && self.pieces[at + 1].area.y == self.pieces[at].area.y && x >= self.pieces[at + 1].area.x {
			at += 1;
		}
		let Some(piece) = self.pieces.get(at) else {
			return (0, 0);
		};
		let inner = piece.inner();
		if y < piece.area.y {
			return (at, 0);
		}
		let Some((_, layout)) = self.shown.iter().find(|(i, _)| *i == at) else {
			// 拖到看不见的地方，上面的从头选，下面的选到底。
			return (at, if self.shown.first().is_some_and(|(i, _)| at < *i) { 0 } else { piece.units() });
		};
		let (mut trailing, mut inside, mut hit) = (BOOL::default(), BOOL::default(), DWRITE_HIT_TEST_METRICS::default());
		let found = unsafe { layout.HitTestPoint(x - inner.x, y - inner.y, &mut trailing, &mut inside, &mut hit) };
		(at, if found.is_err() { 0 } else { hit.textPosition + if trailing.as_bool() { hit.length } else { 0 } })
	}

	/// 双击选一个词，三击选一段。
	fn around(&self, spot: Spot, clicks: u32) -> (Spot, Spot) {
		let units = self.pieces[spot.0].units();
		if clicks >= 3 {
			return ((spot.0, 0), (spot.0, units));
		}
		let text = self.pieces[spot.0].words().map(|w| w.text.clone()).unwrap_or_default();
		let mut editor = crate::ui::edit::Editor::new(&text, true, 0);
		editor.select_word(spot.1 as usize);
		let (from, to) = editor.selection();
		((spot.0, from as u32), (spot.0, to as u32))
	}

	pub fn touch(&mut self, touch: &Touch) {
		if self.pane.touch(touch) || self.pieces.is_empty() {
			return;
		}
		let (x, y) = (touch.x + self.pane.x.at, touch.y + self.pane.y.at);
		match touch.phase {
			Phase::Down => {
				let spot = self.spot(x, y);
				self.dragging = true;
				self.grain = touch.clicks;
				self.chosen = Some(match (touch.clicks, self.chosen) {
					(1, Some((from, _))) if touch.shift => (from, spot),
					(1, _) => (spot, spot),
					(clicks, _) => self.around(spot, clicks),
				});
			}
			Phase::Move if self.dragging => {
				// 拖出上下边就跟着滚。
				if touch.y < 0.0 {
					self.pane.y.by(touch.y);
				} else if touch.y > touch.area.height {
					self.pane.y.by(touch.y - touch.area.height);
				}
				let spot = self.spot(x, y);
				if let Some((from, to)) = self.chosen {
					self.chosen = Some(if self.grain > 1 {
						let (start, end) = self.around(spot, self.grain);
						if spot < from.min(to) { (from.max(to), start) } else { (from.min(to), end) }
					} else {
						(from, spot)
					});
				}
			}
			Phase::Up => self.dragging = false,
			_ => {}
		}
	}

	pub fn select_all(&mut self) {
		if let Some(last) = self.pieces.len().checked_sub(1) {
			self.chosen = Some(((0, 0), (last, self.pieces[last].units())));
		}
	}

	/// 全部文字，表格的一行里用制表符隔开。
	pub fn script(&self) -> String {
		let mut text = String::new();
		for (i, piece) in self.pieces.iter().enumerate() {
			if i > 0 {
				text.push(if piece.cell.is_some_and(|(_, column, _)| column > 0) { '\t' } else { '\n' });
			}
			if let Some(words) = piece.words() {
				text.push_str(&words.text);
			}
		}
		text
	}

	/// 选中的文字，用 Windows 的换行，表格的一行里用制表符隔开。
	pub fn copied(&self) -> Option<String> {
		let (from, to) = self.chosen()?;
		let mut text = String::new();
		for (i, piece) in self.pieces.iter().enumerate().take(to.0 + 1).skip(from.0) {
			let units: Vec<u16> = piece.words().map(|w| w.text.encode_utf16().collect()).unwrap_or_default();
			let (start, end) = (if i == from.0 { from.1 as usize } else { 0 }, if i == to.0 { to.1 as usize } else { units.len() });
			if i > from.0 {
				text.push_str(if piece.cell.is_some_and(|(_, column, _)| column > 0) { "\t" } else { "\r\n" });
			}
			text.push_str(&String::from_utf16_lossy(&units[start.min(units.len())..end.min(units.len())]).replace('\n', "\r\n"));
		}
		Some(text)
	}

	/// 滚到第几个标题。
	pub fn jump(&mut self, heading: usize) {
		if let Some(&(piece, ..)) = self.headings.get(heading) {
			self.pane.y.to(self.pieces[piece].area.y - 6.0);
			self.picked = heading;
		}
	}

	/// 现在看的是第几个标题下面的。滚到底时留着点中的，它看不见了才算最后一个。
	pub fn heading(&mut self) -> usize {
		if self.laid.is_none() || self.headings.is_empty() {
			return 0;
		}
		let top = |heading: usize| self.pieces[self.headings[heading].0].area.y;
		if self.pane.y.furthest() > 0.0 && self.pane.y.at >= self.pane.y.furthest() - 1.0 {
			if self.picked >= self.headings.len() || top(self.picked) < self.pane.y.at - 1.0 {
				self.picked = self.headings.len() - 1;
			}
		} else {
			self.picked = (0..self.headings.len()).take_while(|&i| top(i) <= self.pane.y.at + 10.0).last().unwrap_or(0);
		}
		self.picked
	}

	/// 能选中文字的地方鼠标是竖线，行号上不是。
	pub fn over_text(&self, x: f32, y: f32) -> bool {
		// 正文的框比字往左多 5，和 WPF 版一样。
		let from = self.numbers.map_or(0.0, |wide| EDGE[0] + wide + NUMBERS_GAP - 5.0 - self.pane.x.at);
		(from..self.pane.x.view).contains(&x) && y < self.pane.y.view
	}
}
