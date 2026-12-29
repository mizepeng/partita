//! PDF 的文字层：每个字在页面上哪里，点到哪个字，选中的一段要涂哪几块。
//! 规则与 WPF 版 `Views/FilePreviewWindow.PdfText.cs` 一致。

use std::collections::{BTreeMap, BTreeSet};

use crate::ui::Area;

/// 最多留几页的文字，更多时丢掉最久没用的。复制时缺的页另外读，不靠这里。
pub const KEPT: usize = 48;

const BREAK: u16 = b'\n' as u16;

fn units(data: &[u8]) -> Vec<u16> {
	data.as_chunks().0.iter().map(|b| u16::from_le_bytes(*b)).collect()
}

/// 整份文档里的一个位置：第几页，这一页里第几个字前面。
pub type Place = (usize, usize);

/// 点到的字。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Hit {
	/// 第几个字。
	pub at: usize,
	/// 插入点在第几个字前面，落在字的后半边时是下一个字前面。
	pub caret: usize,
	/// 正好落在字上。
	pub on: bool,
}

/// 一页的文字，按 UTF-16 数，和每个字的左、上、右、下，占整页的六万五千五百三十五分之几。
#[derive(Default)]
pub struct Letters {
	text: Vec<u16>,
	spots: Vec<[u16; 4]>,
}

impl Letters {
	/// 解码进程给的先是全部文字，再是每个字的位置。
	pub fn read(data: &[u8]) -> Option<Self> {
		if !data.len().is_multiple_of(10) {
			return None;
		}
		let units = units(data);
		let (text, spots) = units.split_at(units.len() / 5);
		Some(Self { text: text.to_vec(), spots: spots.as_chunks().0.to_vec() })
	}

	/// 这个字占整页的哪一块，从 0 到 1。
	fn spot(&self, at: usize) -> Area {
		let [left, top, right, bottom] = self.spots[at].map(|v| f32::from(v) / 65535.0);
		Area::new(left, top, (right - left).max(0.0), (bottom - top).max(0.0))
	}

	/// 页面上的一个位置点到哪个字，`size` 是整页多大。`nearest` 是不在字上时取最近的字。
	///
	/// 先找最近的一行：竖直距离近的优先，一样近（比如同一高度的两栏）再比水平距离。再在这一行里找最近的字，
	/// 这样拖到行尾右边的空白处就选到这一行的末尾，而不是跳到上一行。
	pub fn hit(&self, (x, y): (f32, f32), size: (f32, f32), nearest: bool) -> Option<Hit> {
		// 字的上下放宽一点，行间的细缝也算在字上。
		let away = |at: usize| {
			let spot = self.spot(at);
			let (left, top, wide, high) = (spot.x * size.0, spot.y * size.1, spot.width * size.0, spot.height * size.1);
			let slack = high * 0.15;
			((left - x).max(x - left - wide).max(0.0), (top - slack - y).max(y - top - high - slack).max(0.0))
		};
		let (mut best, mut line) = (None::<(usize, usize, f32, f32)>, (0, f32::MAX, f32::MAX));
		for at in 0..=self.text.len() {
			if self.text.get(at).is_none_or(|&c| c == BREAK) {
				let (from, across, down) = line;
				if best.is_none_or(|(_, _, dx, dy)| down < dy - 0.5 || down <= dy + 0.5 && across < dx) && from < at {
					best = Some((from, at, across, down));
				}
				line = (at + 1, f32::MAX, f32::MAX);
				continue;
			}
			let (across, down) = away(at);
			if across == 0.0 && down == 0.0 && self.spot(at).width > 0.0 {
				return Some(self.caret(at, (x, y), size, true));
			}
			line = (line.0, line.1.min(across), line.2.min(down));
		}
		let (from, to, ..) = best.filter(|_| nearest)?;
		let far = |at: &usize| {
			let (across, down) = away(*at);
			across + down
		};
		let at = (from..to).min_by(|a, b| far(a).total_cmp(&far(b)))?;
		Some(self.caret(at, (x, y), size, false))
	}

	/// 在这个字的前半边还是后半边。竖排看同一行里相邻的字：相邻的在上下方向就按上下半边算，一个字成行按横排算。
	/// 不能按字的高宽比判断，横排里 i、l 这类窄字母也是瘦高的。
	fn caret(&self, at: usize, (x, y): (f32, f32), size: (f32, f32), on: bool) -> Hit {
		let middle = |at: usize| {
			let (x, y) = self.spot(at).middle();
			(x * size.0, y * size.1)
		};
		let here = middle(at);
		let beside = |other: usize| self.text.get(other).is_some_and(|&c| c != BREAK).then_some(other);
		let vertical = beside(at + 1).or_else(|| at.checked_sub(1).and_then(beside)).is_some_and(|other| {
			let other = middle(other);
			(other.1 - here.1).abs() > (other.0 - here.0).abs()
		});
		let after = if vertical { y > here.1 } else { x > here.0 };
		let caret = at + usize::from(after);
		// 不停在一个字的两半中间。
		Hit { at, caret: caret + usize::from(self.within_pair(caret)), on }
	}

	/// 这个位置在用两个单位表示的字中间。
	fn within_pair(&self, at: usize) -> bool {
		at > 0 && self.text.get(at).is_some_and(|c| (0xDC00..0xE000).contains(c)) && (0xD800..0xDC00).contains(&self.text[at - 1])
	}

	/// 这个字所在的词：空白、字母数字、中日韩文字各自连成一串，标点只算自己。
	pub fn word(&self, at: usize) -> (usize, usize) {
		let sort = |c: u16| match char::from_u32(u32::from(c)) {
			Some(c) if c.is_whitespace() => 0,
			Some('\u{2E80}'..='\u{9FFF}' | '\u{AC00}'..='\u{D7AF}') => 2,
			Some(c) if c.is_alphanumeric() || matches!(c, '_' | '\'') => 1,
			_ => 3,
		};
		let own = sort(self.text[at]);
		if own == 3 {
			return (at - usize::from(self.within_pair(at)), at + 1 + usize::from(self.within_pair(at + 1)));
		}
		let same = |c: &&u16| sort(**c) == own && **c != BREAK;
		(at - self.text[..at].iter().rev().take_while(same).count(), at + 1 + self.text[at + 1..].iter().take_while(same).count())
	}

	/// 这个字所在的一行。
	pub fn line(&self, at: usize) -> (usize, usize) {
		let start = self.text[..at].iter().rposition(|&c| c == BREAK).map_or(0, |i| i + 1);
		(start, self.text[at..].iter().position(|&c| c == BREAK).map_or(self.text.len(), |i| at + i))
	}

	/// 选中的这些字要涂哪几块，占整页的比例。同一行里相邻的字合成一块，不会被字间的缝切碎。
	pub fn runs(&self, from: usize, to: usize) -> Vec<Area> {
		let mut runs: Vec<Area> = Vec::new();
		for at in from..to.min(self.text.len()) {
			let spot = self.spot(at);
			if spot.width <= 0.0 || spot.height <= 0.0 {
				continue;
			}
			match runs.last_mut() {
				Some(run) if joined(run, &spot) => {
					let (left, top) = (run.x.min(spot.x), run.y.min(spot.y));
					*run = Area::new(left, top, run.right().max(spot.right()) - left, run.bottom().max(spot.bottom()) - top);
				}
				_ => runs.push(spot),
			}
		}
		runs
	}
}

/// 两块在同一行，或者竖排时在同一列。
fn joined(a: &Area, b: &Area) -> bool {
	let (down, across) = (a.bottom().min(b.bottom()) - a.y.max(b.y), a.right().min(b.right()) - a.x.max(b.x));
	let (high, wide) = (a.height.min(b.height), a.width.min(b.width));
	down >= high * 0.5 && -across <= high * 0.6 || across >= wide * 0.5 && -down <= wide * 0.6
}

/// 各页的文字，和选中的一段。页码都是整份文档里的。
#[derive(Default)]
pub struct Layer {
	/// 读到的，和上次用到它的次序。
	pages: BTreeMap<usize, (u64, Letters)>,
	asked: BTreeSet<usize>,
	turn: u64,
	/// 读不出文字，或者和画面对不上，这份文档不再读。
	pub off: bool,
	/// 从哪里按下、现在到哪里，不分先后。
	chosen: Option<(Place, Place)>,
}

impl Layer {
	pub fn of(&self, page: usize) -> Option<&Letters> {
		self.pages.get(&page).map(|p| &p.1)
	}

	/// 刚用到这一页。
	pub fn used(&mut self, page: usize) {
		self.turn += 1;
		if let Some(held) = self.pages.get_mut(&page) {
			held.0 = self.turn;
		}
	}

	/// 读到的各页文字，一页接一页。
	pub fn script(&self) -> Vec<u16> {
		let pages: Vec<Vec<u16>> = self.pages.values().map(|p| p.1.text.iter().map(|&c| if c == BREAK { u16::from(b'\n') } else { c }).collect()).collect();
		pages.join(&u16::from(b'\n'))
	}

	/// 几页读到了文字，里面有没有字。
	pub fn count(&self) -> usize {
		self.pages.values().filter(|p| !p.1.text.is_empty()).count()
	}

	/// 这几页里还没要过的第一页。
	pub fn wanted(&self, pages: impl IntoIterator<Item = usize>) -> Option<usize> {
		if self.off { None } else { pages.into_iter().find(|p| !self.asked.contains(p)) }
	}

	pub fn ask(&mut self, page: usize) {
		self.asked.insert(page);
	}

	/// 收下一页。放不下时先丢最久没用、而且现在用不着的，都用得着才丢最久没用的。
	pub fn put(&mut self, page: usize, letters: Letters, needed: &[usize]) {
		self.turn += 1;
		self.asked.insert(page);
		self.pages.insert(page, (self.turn, letters));
		while self.pages.len() > KEPT {
			let Some(oldest) = self.pages.iter().min_by_key(|(page, held)| (needed.contains(page), held.0)).map(|(page, _)| *page) else {
				return;
			};
			self.pages.remove(&oldest);
			self.asked.remove(&oldest);
		}
	}

	pub fn choose(&mut self, from: Place, to: Place) {
		self.chosen = Some((from, to));
	}

	/// 拖着的一头换到这里。
	pub fn extend(&mut self, to: Place) {
		if let Some(chosen) = &mut self.chosen {
			chosen.1 = to;
		}
	}

	pub fn unselect(&mut self) {
		self.chosen = None;
	}

	/// 选中的一段，前面的在前。没有选中任何字时没有。
	pub fn chosen(&self) -> Option<(Place, Place)> {
		self.chosen.filter(|(a, b)| a != b).map(|(a, b)| (a.min(b), a.max(b)))
	}

	/// 这一页上选中的几块。
	pub fn runs(&self, page: usize) -> Vec<Area> {
		match (self.chosen(), self.of(page)) {
			(Some((from, to)), Some(letters)) if (from.0..=to.0).contains(&page) => {
				let (start, end) = part(letters.text.len(), page, from, to);
				letters.runs(start, end)
			}
			_ => Vec::new(),
		}
	}
}

/// 选中的一段在这一页里从第几个字到第几个字，`count` 是这一页有几个字。
fn part(count: usize, page: usize, from: Place, to: Place) -> (usize, usize) {
	let start = if page == from.0 { from.1.min(count) } else { 0 };
	(start, if page == to.0 { to.1.min(count).max(start) } else { count })
}

/// 正在复制的一段，和已经有了的各页文字。缺的页分批向解码进程要。
pub struct Copying {
	pub asked: u64,
	from: Place,
	to: Place,
	texts: BTreeMap<usize, Vec<u16>>,
}

impl Copying {
	pub fn new(layer: &Layer) -> Option<Self> {
		let (from, to) = layer.chosen()?;
		let texts = layer.pages.range(from.0..=to.0).map(|(page, held)| (*page, held.1.text.clone())).collect();
		Some(Self { asked: 0, from, to, texts })
	}

	/// 还缺的第一页，和从它起到最后有几页。
	pub fn lacks(&self) -> Option<(usize, usize)> {
		(self.from.0..=self.to.0).find(|p| !self.texts.contains_key(p)).map(|p| (p, self.to.0 - p + 1))
	}

	/// 收下从 `page` 起的几页，各页之间用换页符隔开。
	pub fn put(&mut self, page: usize, count: usize, data: &[u8]) {
		for (i, text) in units(data).split(|&c| c == 0x0C).take(count).enumerate() {
			self.texts.entry(page + i).or_insert_with(|| text.to_vec());
		}
	}

	/// 拼成一段，各页之间换行。
	pub fn text(&self) -> String {
		let mut joined: Vec<u16> = Vec::new();
		for page in self.from.0..=self.to.0 {
			let text = self.texts.get(&page).map_or(&[][..], |t| t);
			let (start, end) = part(text.len(), page, self.from, self.to);
			if joined.last().is_some_and(|&c| c != BREAK) {
				joined.push(BREAK);
			}
			joined.extend(&text[start..end]);
		}
		String::from_utf16_lossy(&joined).replace('\n', "\r\n")
	}
}

#[cfg(test)]
mod tests {
	use super::*;

	/// 一页 100×100，每个字宽 5、高 10，行距 20；`columns` 是各行从哪里起、在多高。
	fn page(lines: &[(&str, f32, f32)]) -> Letters {
		let mut made = Letters::default();
		for (i, (text, left, top)) in lines.iter().enumerate() {
			if i > 0 {
				made.text.push(BREAK);
				made.spots.push([0; 4]);
			}
			for (n, unit) in text.encode_utf16().enumerate() {
				let x = left + n as f32 * 5.0;
				made.text.push(unit);
				made.spots.push([x, *top, x + 5.0, top + 10.0].map(|v| (v * 655.35).round() as u16));
			}
		}
		made
	}

	const SIZE: (f32, f32) = (100.0, 100.0);

	fn at(letters: &Letters, x: f32, y: f32, nearest: bool) -> Option<(usize, usize, bool)> {
		letters.hit((x, y), SIZE, nearest).map(|h| (h.at, h.caret, h.on))
	}

	#[test]
	fn reads_text_and_places() {
		let data: Vec<u8> = [u16::from(b'a'), u16::from(b'b'), 0, 0, 100, 200, 100, 0, 300, 200].iter().flat_map(|v| v.to_le_bytes()).collect();
		let made = Letters::read(&data).expect("长度对");
		assert_eq!((made.text, made.spots), (vec![97, 98], vec![[0, 0, 100, 200], [100, 0, 300, 200]]));
		assert!(Letters::read(&data[1..]).is_none());
		assert!(Letters::read(&[]).is_some_and(|l| l.text.is_empty()));
	}

	#[test]
	fn points_at_letters() {
		let made = page(&[("hello", 10.0, 10.0), ("world", 10.0, 30.0)]);
		assert_eq!(at(&made, 11.0, 15.0, false), Some((0, 0, true)));
		assert_eq!(at(&made, 14.0, 15.0, false), Some((0, 1, true)));
		// 上下放宽一点。
		assert_eq!(at(&made, 11.0, 21.0, false), Some((0, 0, true)));
		assert_eq!(at(&made, 11.0, 23.0, false), None);
		// 行尾右边的空白选到这一行的末尾，左边的选到开头。
		assert_eq!(at(&made, 90.0, 12.0, true), Some((4, 5, false)));
		assert_eq!(at(&made, 2.0, 38.0, true), Some((6, 6, false)));
		assert_eq!(at(&made, 90.0, 95.0, true), Some((10, 11, false)));
		assert_eq!(at(&page(&[]), 5.0, 5.0, true), None);
	}

	#[test]
	fn nearest_line_wins_between_columns() {
		// 同一高度的两栏，比左右远近。
		let made = page(&[("ab", 10.0, 10.0), ("cd", 60.0, 10.0)]);
		assert_eq!(at(&made, 25.0, 15.0, true), Some((1, 2, false)));
		assert_eq!(at(&made, 55.0, 15.0, true), Some((3, 3, false)));
	}

	#[test]
	fn vertical_text_uses_upper_and_lower_halves() {
		let mut made = page(&[("ab", 10.0, 10.0)]);
		made.spots = vec![[6554, 6554, 13107, 13107], [6554, 13107, 13107, 19661]];
		assert_eq!(at(&made, 19.0, 11.0, false), Some((0, 0, true)));
		assert_eq!(at(&made, 11.0, 19.0, false), Some((0, 1, true)));
	}

	#[test]
	fn words_and_lines() {
		let made = page(&[("it's a 中文字，x", 0.0, 10.0), ("下一行", 0.0, 30.0)]);
		let text = |(from, to): (usize, usize)| String::from_utf16_lossy(&made.text[from..to]);
		assert_eq!(text(made.word(2)), "it's");
		assert_eq!(text(made.word(4)), " ");
		assert_eq!(text(made.word(8)), "中文字");
		assert_eq!(text(made.word(10)), "，");
		assert_eq!(text(made.word(12)), "\n");
		assert_eq!(text(made.line(8)), "it's a 中文字，x");
		assert_eq!(text(made.line(14)), "下一行");
		// 用两个单位表示的字不拆开。
		let made = page(&[("a😀b", 0.0, 10.0)]);
		assert_eq!((made.word(1), made.word(2)), ((1, 3), (1, 3)));
		assert_eq!(at(&made, 9.0, 15.0, false), Some((1, 3, true)));
	}

	#[test]
	fn letters_on_a_line_are_painted_together() {
		let made = page(&[("ab cd", 10.0, 10.0), ("ef", 10.0, 30.0)]);
		let runs = made.runs(1, 100);
		assert_eq!(runs.len(), 2);
		assert!((runs[0].x - 0.15).abs() < 1e-3 && (runs[0].width - 0.2).abs() < 1e-3, "{runs:?}");
		assert!(made.runs(3, 3).is_empty());
	}

	#[test]
	fn selection_spans_pages() {
		let mut layer = Layer::default();
		layer.put(3, page(&[("first", 0.0, 10.0)]), &[]);
		layer.put(5, page(&[("last", 0.0, 10.0)]), &[]);
		layer.choose((5, 2), (3, 1));
		assert_eq!(layer.chosen(), Some(((3, 1), (5, 2))));
		assert_eq!((layer.runs(3).len(), layer.runs(4).len(), layer.runs(5).len()), (1, 0, 1));
		let mut copying = Copying::new(&layer).expect("选着");
		assert_eq!(copying.lacks(), Some((4, 2)));
		let data: Vec<u8> = "中间\n一页\u{c}不用这个".encode_utf16().flat_map(u16::to_le_bytes).collect();
		copying.put(4, 2, &data);
		assert_eq!(copying.lacks(), None);
		assert_eq!(copying.text(), "irst\r\n中间\r\n一页\r\nla");
		layer.extend((5, 2));
		assert!(layer.chosen().is_none() && Copying::new(&layer).is_none());
	}

	#[test]
	fn oldest_unneeded_page_is_dropped() {
		let mut layer = Layer::default();
		for n in 0..KEPT {
			layer.put(n, Letters::default(), &[]);
		}
		layer.used(1);
		layer.put(100, Letters::default(), &[0, 100]);
		// 0 还用得着，1 刚用过，丢的是 2。
		assert!(layer.of(0).is_some() && layer.of(1).is_some() && layer.of(2).is_none());
		assert_eq!(layer.wanted([0, 1, 2]), Some(2));
		layer.off = true;
		assert_eq!(layer.wanted([2]), None);
	}
}
