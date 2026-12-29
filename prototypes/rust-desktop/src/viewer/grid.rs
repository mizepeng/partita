//! 表格内容：CSV、TSV 和工作表。只画看得见的格子，能选一片复制。

use std::collections::BTreeSet;

use windows::core::Result;

use super::cells::{Cells, label};
use super::look::Ink;
use super::pane::Pane;
use crate::ui::layout::Measure as _;
use crate::ui::Canvas;
use crate::ui::theme::Tone;
use crate::ui::{Align, Area, Phase, Touch, Words};

/// 一列最窄、最宽多少。
const COLUMN: (f32, f32) = (95.0, 330.0);
/// 格子里的字四周的空，加上格子自己的边。
const INSET: (f32, f32) = (11.0, 8.0);

pub struct Grid {
	cells: Cells,
	pub pane: Pane,
	/// 各列的左边，最后一项是总宽。
	columns: Vec<f32>,
	row: f32,
	head: f32,
	font: f32,
	/// 量的时候的缩放，变了就重新量。
	laid: Option<f32>,
	/// 选中的格子，行在前。
	chosen: BTreeSet<(usize, usize)>,
	/// 从哪一格开始选、现在在哪一格。
	from: Option<(usize, usize)>,
	at: (usize, usize),
	dragging: bool,
	/// 点过表格以后，方向键归它。
	pub focused: bool,
	ink: Ink,
}

impl Grid {
	pub fn new(cells: Cells, font: f32, ink: &Ink) -> Self {
		Self {
			cells,
			pane: Pane::default(),
			columns: Vec::new(),
			row: 0.0,
			head: 0.0,
			font,
			laid: None,
			chosen: BTreeSet::new(),
			from: None,
			at: (0, 0),
			dragging: false,
			focused: false,
			ink: *ink,
		}
	}

	/// 换了外观，下次画的时候重新量。
	pub fn dress(&mut self, font: f32, ink: &Ink) {
		(self.font, self.ink, self.laid) = (font, *ink, None);
	}

	fn words(&self, text: &str) -> Words {
		// 一格里有几行时只显示第一行，和表格控件不换行的样子一样。
		Words { wrap: false, trim: true, tone: Tone::Fixed(self.ink.body), ..Words::new(text.lines().next().unwrap_or_default(), self.font) }
	}

	fn lay(&mut self, canvas: &Canvas, size: (f32, f32)) {
		if self.laid != Some(canvas.scale()) {
			let high = canvas.text(&self.words("Ag国"), f32::INFINITY).1;
			(self.row, self.head) = ((high + 2.0 * INSET.1).ceil(), (high + 17.0).ceil());
			self.columns = vec![0.0];
			for column in 0..self.cells.columns {
				// 每列只量最长的几格，几百行都量太慢。
				let mut texts: Vec<&str> = self.cells.rows.iter().map(|r| r[column].lines().next().unwrap_or_default()).collect();
				texts.sort_by_key(|t| std::cmp::Reverse(t.chars().map(|c| if c.is_ascii() { 1 } else { 2 }).sum::<usize>()));
				let widest = texts.iter().take(12).map(|t| canvas.text(&Words { trim: false, ..self.words(t) }, f32::INFINITY).0).fold(0.0, f32::max);
				let left = self.columns[column];
				self.columns.push(left + (widest + 2.0 * INSET.0).ceil().clamp(COLUMN.0, COLUMN.1));
			}
			self.laid = Some(canvas.scale());
		}
		let whole = (self.columns.last().copied().unwrap_or_default(), self.head + self.row * self.cells.rows.len() as f32);
		self.pane.fit(size, whole);
	}

	pub fn draw(&mut self, canvas: &Canvas, area: Area) -> Result<()> {
		self.lay(canvas, (area.width, area.height));
		let (x, y) = (area.x - self.pane.x.at, area.y + self.head - self.pane.y.at);
		let hair = canvas.hair();
		let body = Area { y: area.y + self.head, width: self.pane.x.view, height: (self.pane.y.view - self.head).max(0.0), ..area };
		let first = (self.pane.y.at / self.row) as usize;
		let last = (first + (body.height / self.row) as usize + 2).min(self.cells.rows.len());
		let left = self.columns.partition_point(|&c| c <= self.pane.x.at).saturating_sub(1);
		let right = self.columns.partition_point(|&c| c < self.pane.x.at + self.pane.x.view).min(self.cells.columns);
		canvas.clipped(body, || {
			for row in first..last {
				let top = y + row as f32 * self.row;
				if row % 2 == 1 {
					canvas.fill(Area::new(x, top, self.pane.x.whole, self.row), 0.0, self.ink.side);
				}
				for column in left..right {
					let cell = Area::new(x + self.columns[column], top, self.columns[column + 1] - self.columns[column], self.row);
					if self.chosen.contains(&(row, column)) {
						canvas.fill(cell, 0.0, self.ink.selection);
						canvas.outline(cell.shrink([0.0, 0.0, hair, hair]), 0.0, self.ink.accent, 1.0);
					}
					let words = self.words(&self.cells.rows[row][column]);
					canvas.line(&words, cell.shrink([INSET.0, 0.0, INSET.0, 0.0]), self.ink.body)?;
					canvas.fill(Area { x: cell.right() - hair, width: hair, ..cell }, 0.0, self.ink.stroke);
				}
				canvas.fill(Area::new(x, top + self.row - hair, self.pane.x.whole, hair), 0.0, self.ink.stroke);
			}
			Ok(())
		})?;
		// 表头一直在上面。
		let head = Area { height: self.head, width: self.pane.x.view, ..area };
		canvas.clipped(head, || {
			canvas.fill(head, 0.0, self.ink.group);
			for column in left..right {
				let cell = Area::new(x + self.columns[column], area.y, self.columns[column + 1] - self.columns[column], self.head);
				let words = Words { weight: 600, align: Align::Center, ..self.words(&label(column)) };
				canvas.line(&words, cell.shrink([12.0, 0.0, 12.0, 0.0]), self.ink.ink)?;
				canvas.fill(Area { x: cell.right() - hair, width: hair, ..cell }, 0.0, self.ink.stroke);
			}
			canvas.fill(Area { y: head.bottom() - hair, height: hair, ..head }, 0.0, self.ink.stroke);
			Ok(())
		})?;
		self.pane.draw(canvas, area, &self.ink)
	}

	fn cell_at(&self, x: f32, y: f32) -> (usize, usize) {
		let row = ((y - self.head + self.pane.y.at) / self.row.max(1.0)).max(0.0) as usize;
		let column = self.columns.partition_point(|&c| c <= x + self.pane.x.at).saturating_sub(1);
		(row.min(self.cells.rows.len() - 1), column.min(self.cells.columns - 1))
	}

	fn choose(&mut self, to: (usize, usize)) {
		let from = self.from.unwrap_or(to);
		self.chosen = (from.0.min(to.0)..=from.0.max(to.0)).flat_map(|r| (from.1.min(to.1)..=from.1.max(to.1)).map(move |c| (r, c))).collect();
		self.at = to;
	}

	pub fn touch(&mut self, touch: &Touch) {
		if self.pane.touch(touch) || self.cells.rows.is_empty() || self.columns.is_empty() {
			return;
		}
		let inside = touch.y >= self.head && touch.x + self.pane.x.at < self.pane.x.whole && touch.y - self.head + self.pane.y.at < self.row * self.cells.rows.len() as f32;
		match touch.phase {
			Phase::Down => {
				self.focused = true;
				if !inside {
					return;
				}
				let at = self.cell_at(touch.x, touch.y);
				self.dragging = true;
				if touch.control {
					if !self.chosen.remove(&at) {
						self.chosen.insert(at);
					}
					(self.from, self.at) = (Some(at), at);
					self.dragging = false;
				} else {
					if !touch.shift || self.from.is_none() {
						self.from = Some(at);
					}
					self.choose(at);
				}
			}
			Phase::Move if self.dragging => {
				if touch.y > self.pane.y.view {
					self.pane.y.by(self.row);
				} else if touch.y < self.head {
					self.pane.y.by(-self.row);
				}
				if touch.x > self.pane.x.view {
					self.pane.x.by(24.0);
				} else if touch.x < 0.0 {
					self.pane.x.by(-24.0);
				}
				let at = self.cell_at(touch.x, touch.y);
				self.choose(at);
			}
			Phase::Up => self.dragging = false,
			_ => {}
		}
	}

	pub fn select_all(&mut self) {
		if !self.cells.rows.is_empty() {
			self.from = Some((0, 0));
			self.choose((self.cells.rows.len() - 1, self.cells.columns - 1));
		}
	}

	/// 光标往下 `down` 行、往右 `across` 列，`extend` 是接着选。
	pub fn step(&mut self, down: isize, across: isize, extend: bool) {
		if self.cells.rows.is_empty() || self.columns.len() < 2 {
			return;
		}
		let to = (self.at.0.saturating_add_signed(down).min(self.cells.rows.len() - 1), self.at.1.saturating_add_signed(across).min(self.cells.columns - 1));
		if !extend {
			self.from = Some(to);
		}
		self.choose(to);
		let top = to.0 as f32 * self.row;
		// 表头盖住上面一条，能滚的范围要把它算进去。
		if top < self.pane.y.at {
			self.pane.y.to(top);
		} else if top + self.row + self.head > self.pane.y.at + self.pane.y.view {
			self.pane.y.to(top + self.row + self.head - self.pane.y.view);
		}
		self.pane.x.show(self.columns[to.1], self.columns[to.1 + 1]);
	}

	/// 全部格子，一行里用制表符隔开。
	pub fn script(&self) -> String {
		self.cells.rows.iter().map(|row| row.join("\t")).collect::<Vec<_>>().join("\n")
	}

	/// 选中的格子，一行里用制表符隔开。没选中的空着。
	pub fn copied(&self) -> Option<String> {
		let (left, right) = (self.chosen.iter().map(|c| c.1).min()?, self.chosen.iter().map(|c| c.1).max()?);
		let rows: BTreeSet<usize> = self.chosen.iter().map(|c| c.0).collect();
		let line = |row: usize| (left..=right).map(|c| if self.chosen.contains(&(row, c)) { &*self.cells.rows[row][c] } else { "" }).collect::<Vec<_>>().join("\t");
		Some(rows.into_iter().map(line).collect::<Vec<_>>().join("\r\n") + "\r\n")
	}
}
