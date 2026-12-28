//! 抽取 PDF 里的文字和每个字的位置，给预览窗口选中和复制用。只在解码进程里用。
//! 只看和文字有关的操作符，图形、颜色、裁剪都不管。页面由系统的渲染器画，页码以页面树的次序为准。
//! 规则与 WPF 版 `PdfText.cs` 一致。

mod crypt;
mod file;
mod fonts;
mod syntax;
mod tables;

use std::cell::RefCell;
use std::collections::HashSet;
use std::io::{Read, Seek, SeekFrom};
use std::os::windows::fs::MetadataExt;
use std::rc::Rc;
use std::time::{Duration, Instant};

use file::{File, Page};
use fonts::Font;
use syntax::{Dict, Lexer, Object, Stream, Token, is_delimiter, is_white, latin};

use super::{Ask, Kind, Reply, Status};

/// 一页最多多少个字。
const MOST_ON_PAGE: usize = 200_000;
/// 一次最多给多少个字。
const MOST: usize = 2_000_000;
/// 表单套表单最多几层。
const DEEPEST: u32 = 12;
/// 一次请求用多久，给 [`super::worker`] 的 4 秒留足余量，免得连画页面的一起重启。
const BUDGET: Duration = Duration::from_millis(1800);
/// 更大的文件每次重新读，不一直占着内存。
const LARGEST_KEPT: usize = 32 << 20;

/// 先做前一个变换，再做后一个。
#[derive(Clone, Copy, Debug, PartialEq)]
struct Matrix([f64; 6]);

impl Matrix {
	const SAME: Self = Self([1.0, 0.0, 0.0, 1.0, 0.0, 0.0]);

	fn shift(x: f64, y: f64) -> Self {
		Self([1.0, 0.0, 0.0, 1.0, x, y])
	}

	fn then(self, Self([a, b, c, d, e, f]): Self) -> Self {
		let m = self.0;
		Self([m[0] * a + m[1] * c, m[0] * b + m[1] * d, m[2] * a + m[3] * c, m[2] * b + m[3] * d, m[4] * a + m[5] * c + e, m[4] * b + m[5] * d + f])
	}

	fn apply(&self, x: f64, y: f64) -> (f64, f64) {
		let [a, b, c, d, e, f] = self.0;
		(a * x + c * y + e, b * x + d * y + f)
	}

	fn finite(self) -> Option<Self> {
		self.0.iter().all(|v| v.is_finite()).then_some(self)
	}
}

#[derive(Clone)]
struct State {
	space: Matrix,
	between: f64,
	between_words: f64,
	scale: f64,
	leading: f64,
	size: f64,
	rise: f64,
	font: Option<Rc<Font>>,
}

/// 上一个字的基线从哪里到哪里、往哪个方向、字号多大，用来推断空格和换行。
#[derive(Clone, Copy)]
struct Last {
	from: (f64, f64),
	to: (f64, f64),
	along: (f64, f64),
	em: f64,
	wide: bool,
}

/// 左、上、右、下，按页面显示的方向，从 0 到 1。
type Spot = [f32; 4];

/// 一页的文字，按内容流的次序，推断出来的空格和换行也在里面。
#[derive(Default)]
struct Words {
	text: Vec<u16>,
	spots: Vec<Spot>,
	complete: bool,
}

struct Reader<'a> {
	file: &'a mut File,
	page: &'a Page,
	until: Instant,
	words: Words,
	saved: Vec<State>,
	/// 正在画的表单，免得自己套自己。
	forms: HashSet<*const Stream>,
	/// 做了标记的内容从第几个字起，和要换成什么文字。
	marked: Vec<(usize, Option<Vec<u16>>)>,
	state: State,
	at: Matrix,
	line: Matrix,
	last: Option<Last>,
	steps: u32,
	stopped: bool,
}

fn is_wide(c: u16) -> bool {
	matches!(c, 0x2E80..=0x9FFF | 0xAC00..=0xD7AF | 0xF900..=0xFAFF | 0xFF00..=0xFFEF)
}

fn is_space(c: u16) -> bool {
	char::from_u32(c.into()).is_some_and(char::is_whitespace)
}

/// 带记号的 UTF-16 或者 UTF-8，不然每个字节一个字。
fn text_of(bytes: &[u8]) -> Vec<u16> {
	match bytes {
		[0xFE, 0xFF, rest @ ..] => fonts::utf16(rest),
		[0xEF, 0xBB, 0xBF, rest @ ..] => String::from_utf8_lossy(rest).encode_utf16().collect(),
		_ => latin(bytes).encode_utf16().collect(),
	}
}

/// 从末尾往前数的几个数，不够的算 0。
fn numbers<const N: usize>(held: &[Object]) -> [f64; N] {
	std::array::from_fn(|i| (held.len() + i).checked_sub(N).and_then(|at| held[at].number()).filter(|n| n.is_finite()).unwrap_or(0.0))
}

/// 读一页。到了时间就停下，算作不完整。
fn read(file: &mut File, index: usize, until: Instant) -> Words {
	let pages = file.pages();
	let Some(page) = pages.get(index).filter(|_| !file.locked) else {
		return Words { complete: true, ..Default::default() };
	};
	let state = State { space: Matrix::SAME, between: 0.0, between_words: 0.0, scale: 1.0, leading: 0.0, size: 0.0, rise: 0.0, font: None };
	let mut reader = Reader {
		file,
		page,
		until,
		words: Words::default(),
		saved: Vec::new(),
		forms: HashSet::new(),
		marked: Vec::new(),
		state,
		at: Matrix::SAME,
		line: Matrix::SAME,
		last: None,
		steps: 0,
		stopped: false,
	};
	let content = reader.content();
	reader.run(&content, page.resources.as_ref(), 0);
	let complete = !reader.stopped && !reader.file.spent;
	Words { complete, ..reader.words }
}

impl Reader<'_> {
	/// 几段内容按次序接起来，中间补空白，免得前一段的末尾和后一段的开头连成一个记号。
	fn content(&mut self) -> Vec<u8> {
		let parts = match self.file.resolve(self.page.dict.get("Contents")) {
			Object::Stream(stream) => return self.file.decode(&stream),
			Object::Array(parts) => parts,
			_ => return Vec::new(),
		};
		let mut all = Vec::new();
		for part in parts.iter() {
			if let Object::Stream(stream) = self.file.resolve(part) {
				all.extend(self.file.decode(&stream));
				all.push(b'\n');
			}
		}
		all
	}

	fn run(&mut self, content: &[u8], resources: Option<&Rc<Dict>>, depth: u32) {
		let mut lexer = Lexer::new(content, 0);
		let mut held = Vec::new();
		while !self.stopped {
			let word = match lexer.token() {
				Token::End => return,
				Token::Word(word) if !matches!(word, b"true" | b"false" | b"null") => word,
				token => {
					held.push(lexer.complete(token, false));
					// 坏了的内容可能堆起一大堆，只留最近的。
					if held.len() > 1024 {
						held.drain(..512);
					}
					continue;
				}
			};
			self.steps += 1;
			if self.steps.is_multiple_of(256) && Instant::now() > self.until {
				self.stopped = true;
				return;
			}
			if word == b"BI" {
				skip_picture(&mut lexer, content);
			} else {
				self.step(word, &held, resources, depth);
			}
			held.clear();
		}
	}

	/// 资源里某一类的某一个。
	fn resource(&mut self, resources: Option<&Rc<Dict>>, kind: &str, name: &Object) -> Object {
		let (Some(resources), Some(name)) = (resources, name.name()) else {
			return Object::Null;
		};
		self.file.dict(resources.get(kind)).map_or(Object::Null, |all| self.file.resolve(all.get(name)))
	}

	fn step(&mut self, word: &[u8], held: &[Object], resources: Option<&Rc<Dict>>, depth: u32) {
		let last = held.last().unwrap_or(&Object::Null);
		match word {
			b"q" if self.saved.len() < 256 => self.saved.push(self.state.clone()),
			b"Q" => self.state = self.saved.pop().unwrap_or_else(|| self.state.clone()),
			b"cm" => self.state.space = Matrix(numbers(held)).then(self.state.space).finite().unwrap_or(self.state.space),
			b"BT" => (self.at, self.line) = (Matrix::SAME, Matrix::SAME),
			b"Tc" => [self.state.between] = numbers(held),
			b"Tw" => [self.state.between_words] = numbers(held),
			b"Tz" => self.state.scale = numbers::<1>(held)[0] / 100.0,
			b"TL" => [self.state.leading] = numbers(held),
			b"Ts" => [self.state.rise] = numbers(held),
			b"Tf" => {
				[self.state.size] = numbers(held);
				if let [.., name @ Object::Name(_), _] = held {
					let font = self.resource(resources, "Font", name);
					self.state.font = font.dict().map(|dict| self.file.font(dict));
				}
			}
			b"gs" => {
				let setting = self.resource(resources, "ExtGState", last).dict().and_then(|dict| self.file.array(dict.get("Font")));
				if let Some([font, size]) = setting.as_ref().map(|s| &s[..]) {
					self.state.font = self.file.dict(font).map(|dict| self.file.font(&dict));
					self.state.size = self.file.number(size).unwrap_or(self.state.size);
				}
			}
			b"Td" | b"TD" => {
				let [x, y] = numbers(held);
				if word == b"TD" {
					self.state.leading = -y;
				}
				self.move_line(x, y);
			}
			b"Tm" => {
				if let Some(matrix) = Matrix(numbers(held)).finite() {
					(self.at, self.line) = (matrix, matrix);
				}
			}
			b"T*" => self.move_line(0.0, -self.state.leading),
			b"Tj" => self.show(last),
			b"'" | b"\"" => {
				if word == b"\"" && held.len() >= 3 {
					[self.state.between_words, self.state.between, _] = numbers(held);
				}
				self.move_line(0.0, -self.state.leading);
				self.show(last);
			}
			b"TJ" => {
				for part in last.array().map(|parts| &parts[..]).unwrap_or_default() {
					match part.number().filter(|n| n.is_finite()) {
						Some(adjust) => self.advance(-adjust / 1000.0 * self.state.size),
						None => self.show(part),
					}
				}
			}
			b"Do" => {
				if let Object::Stream(form) = self.resource(resources, "XObject", last) {
					self.form(&form, resources, depth);
				}
			}
			b"BMC" => self.marked.push((self.words.text.len(), None)),
			b"BDC" => {
				let properties = match last {
					Object::Dict(dict) => Some(dict.clone()),
					name => self.resource(resources, "Properties", name).dict().cloned(),
				};
				let actual = properties.and_then(|p| self.file.resolve(p.get("ActualText")).text().map(text_of));
				self.marked.push((self.words.text.len(), actual));
			}
			b"EMC" => {
				// 外面一层也要换的话，里面的随着外面一起换掉。
				if let Some((start, Some(actual))) = self.marked.pop()
					&& self.marked.iter().all(|m| m.1.is_none())
				{
					self.replace(start, &actual);
				}
			}
			_ => {}
		}
	}

	fn form(&mut self, form: &Rc<Stream>, resources: Option<&Rc<Dict>>, depth: u32) {
		if depth >= DEEPEST || self.file.name(form.dict.get("Subtype")).as_deref() != Some("Form") || !self.forms.insert(Rc::as_ptr(form)) {
			return;
		}
		let kept = (self.state.clone(), self.at, self.line, self.saved.len());
		if let Some(matrix) = self.file.numbers(form.dict.get("Matrix")) {
			self.state.space = Matrix(matrix).then(self.state.space).finite().unwrap_or(self.state.space);
		}
		let content = self.file.decode(form);
		let own = self.file.dict(form.dict.get("Resources"));
		self.run(&content, own.as_ref().or(resources), depth + 1);
		self.forms.remove(&Rc::as_ptr(form));
		self.saved.truncate(kept.3);
		(self.state, self.at, self.line, _) = kept;
	}

	fn move_line(&mut self, x: f64, y: f64) {
		self.line = Matrix::shift(x, y).then(self.line);
		self.at = self.line;
	}

	/// 两个字之间的调整：横排沿着行走，算上横向的缩放，竖排往下走。
	fn advance(&mut self, by: f64) {
		let vertical = self.state.font.as_ref().is_some_and(|f| f.vertical);
		self.at = if vertical { Matrix::shift(0.0, by) } else { Matrix::shift(by * self.state.scale, 0.0) }.then(self.at);
	}

	fn show(&mut self, text: &Object) {
		let (Some(bytes), Some(font)) = (text.text(), self.state.font.clone()) else {
			return;
		};
		let (size, scale) = (self.state.size, self.state.scale);
		for (code, start, length) in font.split(bytes) {
			let text = font.text(code, &bytes[start..start + length]);
			let width = font.width(code, text.as_deref());
			let between = self.state.between + if length == 1 && code == 32 { self.state.between_words } else { 0.0 };
			let place = Matrix([size * scale, 0.0, 0.0, size, 0.0, self.state.rise]).then(self.at).then(self.state.space);
			let text = text.as_deref().unwrap_or_default();
			if font.vertical {
				self.put(text, place, [-width / 2.0, font.down, width / 2.0, 0.0], true);
				self.at = Matrix::shift(0.0, font.down * size + between).then(self.at);
			} else {
				self.put(text, place, [0.0, font.descent, width, font.ascent], false);
				self.at = Matrix::shift((width * size + between) * scale, 0.0).then(self.at);
			}
			if self.words.text.len() >= MOST_ON_PAGE {
				self.stopped = true;
				return;
			}
		}
	}

	/// 放一个字形的文字。`shape` 是它在字形坐标里的左、下、右、上，横排的基线和竖排的中线都在零的位置。
	fn put(&mut self, text: &[u16], place: Matrix, shape: [f64; 4], vertical: bool) {
		let ([left, low, right, high], [first, .., _] | [first]) = (shape, text) else {
			return;
		};
		if place.finite().is_none() {
			return;
		}
		let spot = self.spot([(left, low), (right, low), (left, high), (right, high)].map(|(x, y)| place.apply(x, y)));
		// 整个在页面外面的不要。
		if spot[2] < 0.0 || spot[0] > 1.0 || spot[3] < 0.0 || spot[1] > 1.0 {
			return;
		}
		let [a, b, c, d, ..] = place.0;
		let (em, (x, y)) = if vertical { (a.hypot(b), (-c, -d)) } else { (c.hypot(d), (a, b)) };
		let length = x.hypot(y);
		if length < 1e-9 || em < 1e-9 {
			return;
		}
		let along = (x / length, y / length);
		let from = place.apply(0.0, 0.0);
		let to = if vertical { place.apply(0.0, low) } else { place.apply(right, 0.0) };
		let before = self.words.text.len();
		if let Some(last) = self.last.filter(|_| before > 0) {
			self.separate(&last, from, along, is_wide(*first), spot);
			// 推断出来的空格和换行算在标记前面，要换的只是标记里的字。
			let after = self.words.text.len();
			for (start, _) in &mut self.marked {
				if *start == before {
					*start = after;
				}
			}
		}
		self.append(text, spot);
		self.last = Some(Last { from, to, along, em, wide: text.last().is_some_and(|&c| is_wide(c)) });
	}

	/// 和上一个字比：换了行或者方向就补换行，同一行里隔得远就补空格。
	fn separate(&mut self, last: &Last, at: (f64, f64), along: (f64, f64), wide: bool, spot: Spot) {
		let (Some(&previous), Some(&place)) = (self.words.text.last(), self.words.spots.last()) else {
			return;
		};
		// 沿着行走了多少，往旁边偏了多少。
		let measure = |from: (f64, f64)| {
			let (x, y) = (at.0 - from.0, at.1 - from.1);
			(x * last.along.0 + y * last.along.1, last.along.0 * y - last.along.1 * x)
		};
		let (gap, aside) = measure(last.to);
		let (shift, down) = measure(last.from);
		let em = last.em;
		let wide = last.wide && wide;
		let turned = last.along.0 * along.0 + last.along.1 * along.1 < 0.95;
		// 浏览器打印的竖排是横排的字一个个往下摆，算同一列，不补换行。
		if !turned && wide && shift.abs() < 0.3 * em && down < -0.5 * em && down > -1.8 * em {
			return;
		}
		if turned || aside.abs() > 0.6 * em || gap < -2.0 * em {
			if previous != 10 {
				self.add(10, [place[2], place[1], place[2], place[3]]);
			}
		} else if gap > if wide { 0.5 } else { 0.12 } * em && !is_space(previous) {
			self.add(32, [place[2], place[1], place[2].max(spot[0]), place[3]]);
		}
	}

	fn spot(&self, corners: [(f64, f64); 4]) -> Spot {
		let [left, low, right, high] = self.page.area;
		let mut all = [f64::MAX, f64::MAX, f64::MIN, f64::MIN];
		for (x, y) in corners {
			let (u, v) = ((x - left) / (right - left), (high - y) / (high - low));
			let (u, v) = match self.page.turn {
				90 => (1.0 - v, u),
				180 => (1.0 - u, 1.0 - v),
				270 => (v, 1.0 - u),
				_ => (u, v),
			};
			all = [all[0].min(u), all[1].min(v), all[2].max(u), all[3].max(v)];
		}
		all.map(|v| v as f32)
	}

	/// 一个字形是好几个字时，沿着书写的方向平分它的位置。
	fn append(&mut self, text: &[u16], [left, top, right, bottom]: Spot) {
		let count = text.len() as f32;
		let across = right - left >= bottom - top || text.len() == 1;
		for (i, &c) in text.iter().enumerate() {
			// 别的控制字符复制出来是乱码。
			if c < 32 && !matches!(c, 9 | 10) {
				continue;
			}
			let part = |from: f32, to: f32| [i as f32, i as f32 + 1.0].map(|i| from + (to - from) / count * i);
			if across {
				let [from, to] = part(left, right);
				self.add(c, [from, top, to, bottom]);
			} else {
				let [from, to] = part(top, bottom);
				self.add(c, [left, from, right, to]);
			}
		}
	}

	fn add(&mut self, c: u16, spot: Spot) {
		self.words.text.push(c);
		self.words.spots.push(spot.map(|v| v.clamp(0.0, 1.0)));
	}

	/// 从第 `start` 个字起换成 `actual`，位置取原来那些字合起来的一块。
	fn replace(&mut self, start: usize, actual: &[u16]) {
		let Some(spots) = self.words.spots.get(start..).filter(|s| !s.is_empty()) else {
			return;
		};
		let whole = spots.iter().fold([1.0f32, 1.0, 0.0, 0.0], |all, s| [all[0].min(s[0]), all[1].min(s[1]), all[2].max(s[2]), all[3].max(s[3])]);
		self.words.text.truncate(start);
		self.words.spots.truncate(start);
		self.append(actual, [whole[0], whole[1], whole[2].max(whole[0]), whole[3].max(whole[1])]);
	}
}

/// 写在内容里的图片是二进制，不能按记号读，找到前后都是空白的 `EI` 为止。
fn skip_picture(lexer: &mut Lexer, content: &[u8]) {
	while !matches!(lexer.token(), Token::End | Token::Word(b"ID")) {}
	let start = (lexer.at + 1).min(content.len());
	let ends = |at: &usize| {
		let at = *at;
		content[at..].starts_with(b"EI") && is_white(content[at - 1]) && content.get(at + 2).is_none_or(|&b| is_white(b) || is_delimiter(b))
	};
	lexer.at = (start..content.len()).find(ends).map_or(content.len(), |at| at + 2);
}

thread_local! {
	/// 上次读的文件：路径、长度、修改时间。连着要各页时不用反复解析。
	static KEPT: RefCell<Option<(String, u64, u64, File)>> = const { RefCell::new(None) };
}

/// 按 [`Ask::words`] 给一页的文字和位置，或者从这一页起几页的文字。
pub fn answer(source: &mut std::fs::File, ask: &Ask) -> std::io::Result<Reply> {
	let until = Instant::now() + BUDGET;
	let facts = source.metadata()?;
	let (length, modified) = (facts.len(), facts.last_write_time());
	let kept = KEPT.take().filter(|(path, size, time, _)| (path, *size, *time) == (&ask.path, length, modified));
	let mut file = match kept {
		Some((.., file)) => file,
		None => {
			let mut data = Vec::with_capacity(length as usize);
			source.seek(SeekFrom::Start(0))?;
			source.take(length).read_to_end(&mut data)?;
			File::new(data)
		}
	};
	file.renew_budget();
	let reply = give(&mut file, ask, until);
	if length as usize <= LARGEST_KEPT {
		KEPT.set(Some((ask.path.clone(), length, modified, file)));
	}
	Ok(reply)
}

fn give(file: &mut File, ask: &Ask, until: Instant) -> Reply {
	let pages = file.pages().len();
	let first = ask.page as usize;
	if first >= pages || file.spent {
		return Reply::info(Status::Invalid);
	}
	let reply = |words, data, complete| Reply { kind: Kind::Pdf, pages: pages as u32, words, data, ..Default::default() }.partly(!complete);
	if ask.words == 1 {
		let words = read(file, first, until);
		let mut data = bytes(&words.text);
		data.extend(words.spots.iter().flatten().flat_map(|v| ((v * 65535.0).round() as u16).to_le_bytes()));
		return reply((1, true), data, words.complete);
	}
	// 至少给一页，后面的到了时间或者字数够了就停，那边从下一页接着要。
	let mut text = Vec::new();
	let mut count = 0;
	let mut complete = true;
	for index in first..pages.min(first + ask.words as usize) {
		if count > 0 && (Instant::now() > until || text.len() > MOST - MOST_ON_PAGE - 1) {
			break;
		}
		let words = read(file, index, until);
		// 后面的没读完就不要了，下次排在头一个，有完整的时间。
		if count > 0 && !words.complete {
			break;
		}
		if count > 0 {
			text.push(12);
		}
		text.extend(words.text);
		count += 1;
		complete = words.complete;
		if !complete {
			break;
		}
	}
	reply((count, false), bytes(&text), complete)
}

fn bytes(units: &[u16]) -> Vec<u8> {
	units.iter().flat_map(|u| u.to_le_bytes()).collect()
}

#[cfg(test)]
mod tests {
	use super::*;

	/// 一页 200×100，字体是没有宽度表的 Helvetica。
	fn page(content: &str, more: &str) -> Words {
		let data = format!(
			"1 0 obj << /Type /Catalog /Pages 2 0 R >> endobj 2 0 obj << /Kids [3 0 R] /MediaBox [0 0 200 100] {more} >> endobj\n\
			3 0 obj << /Type /Page /Contents 4 0 R /Resources << /Font << /F 5 0 R /V 6 0 R >> /XObject << /X 7 0 R >> >> >> endobj\n\
			4 0 obj << >> stream\n{content}\nendstream endobj\n5 0 obj << /Type /Font /Subtype /Type1 /BaseFont /Helvetica >> endobj\n\
			6 0 obj << /Subtype /Type0 /Encoding /UniGB-UCS2-V /DescendantFonts [<< >>] >> endobj\n\
			7 0 obj << /Subtype /Form /Matrix [1 0 0 1 100 0] >> stream\nBT /F 10 Tf (in) Tj ET /X Do\nendstream endobj"
		);
		read(&mut File::new(data.into_bytes()), 0, Instant::now() + BUDGET)
	}

	fn text(content: &str) -> String {
		let words = page(content, "");
		assert!(words.complete && words.text.len() == words.spots.len());
		String::from_utf16(&words.text).unwrap()
	}

	#[test]
	fn spaces_and_lines_are_worked_out() {
		assert_eq!(text("BT /F 10 Tf 10 80 Td (Hello) Tj 40 0 Td (you) Tj 0 -12 TD [(a) -500 (b) 20 (c)] TJ T* (d) Tj ET"), "Hello you\na bc\nd");
		assert_eq!(text("BT /F 10 Tf 1 0 0 1 10 50 Tm (a) Tj 0 1 -1 0 100 50 Tm (b) Tj ET"), "a\nb");
		assert_eq!(text("BT /F 10 Tf 10 -50 Td (outside) Tj ET BT /F 10 Tf 10 50 Td (in) ' ET"), "in");
	}

	#[test]
	fn forms_pictures_and_replacements() {
		assert_eq!(text("BI /W 1 ID \u{1}(EI) EI q /X Do Q BT /F 10 Tf 10 50 Td (out) Tj ET"), "in\nout");
		assert_eq!(text("BT /F 10 Tf 10 50 Td (a) Tj /Span << /ActualText <FEFF4E2D6587> >> BDC ( b) Tj EMC (c) Tj ET"), "a中文c");
	}

	#[test]
	fn places_follow_the_page() {
		let near = |spot: Spot, to: Spot| spot.iter().zip(to).all(|(a, b)| (a - b).abs() < 1e-4);
		let content = "BT /F 10 Tf 20 50 Td (0) Tj ET";
		let spot = page(content, "").spots[0];
		assert!(near(spot, [0.1, 0.42, 0.1278, 0.52]), "{spot:?}");
		// 顺时针转 90 度，左边到了上边，上边到了右边。
		let spot = page(content, "/Rotate 90").spots[0];
		assert!(near(spot, [0.48, 0.1, 0.58, 0.1278]), "{spot:?}");
	}

	#[test]
	fn upright_text_runs_down() {
		let words = page("BT /V 10 Tf 100 90 Td <4E2D6587> Tj ET", "");
		assert_eq!(String::from_utf16(&words.text).unwrap(), "中文");
		assert!((words.spots[0][3] - words.spots[1][1]).abs() < 1e-4 && words.spots[0][0] == words.spots[1][0]);
	}
}
