//! 抽取文字要用的字体信息：编码怎么切分，每个编码是什么文字、多宽，字形往上往下伸多少。
//! 宽度和伸展都以字号为单位。

use std::borrow::Cow;
use std::collections::HashMap;

use crate::preview::decode::GB18030;
use super::file::File;
use super::syntax::{Dict, Lexer, Object, Token};
use super::tables::{self, Table};

/// 一张对照表最多多少条。
const MOST_ENTRIES: usize = 400_000;
const MOST_WIDTHS: usize = 200_000;

/// 一段连着的编码和它的值。
type Range<T> = (u32, u32, T);

/// 对照表：多字节的编码怎么切分，编码对应的文字，和编码对应的字形编号。
/// 连着的一段不展开，按起点二分查找。
#[derive(Default)]
struct Map {
	space: Vec<(Vec<u8>, Vec<u8>)>,
	texts: HashMap<u32, Vec<u16>>,
	/// 一段里的文字，最后一个单元逐个加一。
	runs: Vec<Range<Vec<u16>>>,
	lists: Vec<Range<Vec<Vec<u16>>>>,
	glyphs: HashMap<u32, i32>,
	glyph_runs: Vec<Range<i32>>,
	vertical: bool,
	/// 以哪一张内置的表为底。
	base: Option<String>,
}

fn code(bytes: &[u8]) -> u32 {
	bytes.iter().take(4).fold(0, |code, &b| code << 8 | u32::from(b))
}

pub fn utf16(bytes: &[u8]) -> Vec<u16> {
	bytes.as_chunks().0.iter().map(|b| u16::from_be_bytes(*b)).collect()
}

/// 目标是大端的 UTF-16，偶尔是字形名。
fn target(value: &Object) -> Option<Vec<u16>> {
	match value {
		Object::Text(text) => match text.as_slice() {
			[] => None,
			&[byte] => Some(vec![byte.into()]),
			bytes => Some(utf16(bytes)),
		},
		Object::Name(name) => tables::glyph(name),
		_ => None,
	}
}

fn within<T>(ranges: &[Range<T>], code: u32) -> Option<&Range<T>> {
	let at = ranges.partition_point(|r| r.0 <= code).checked_sub(1)?;
	ranges.get(at).filter(|r| code <= r.1)
}

impl Map {
	fn parse(data: &[u8]) -> Self {
		let mut map = Self::default();
		let mut lexer = Lexer::new(data, 0);
		let mut held: Vec<Object> = Vec::new();
		let mut entries = 0;
		while entries < MOST_ENTRIES {
			let word = match lexer.token() {
				Token::End => break,
				Token::Word(word) => word,
				token => {
					held.push(lexer.complete(token, false));
					if held.len() > 4096 {
						held.drain(..2048);
					}
					continue;
				}
			};
			match word {
				b"endcodespacerange" => {
					for pair in held.as_chunks::<2>().0 {
						if let [Object::Text(low), Object::Text(high)] = pair
							&& (1..=4).contains(&low.len())
							&& high.len() == low.len()
						{
							map.space.push((low.to_vec(), high.to_vec()));
						}
					}
				}
				b"endbfchar" => {
					for pair in held.as_chunks::<2>().0 {
						entries += 1;
						if let (Some(from), Some(to)) = (pair[0].text(), target(&pair[1])) {
							map.texts.insert(code(from), to);
						}
					}
				}
				b"endbfrange" => {
					for part in held.as_chunks::<3>().0 {
						entries += 1;
						let Some((low, high)) = span(part) else {
							continue;
						};
						if let Object::Array(each) = &part[2] {
							map.lists.push((low, high, each.iter().map(|t| target(t).unwrap_or_default()).collect()));
						} else if let Some(start) = target(&part[2]).filter(|t| !t.is_empty()) {
							map.runs.push((low, high, start));
						}
					}
				}
				b"endcidchar" => {
					for pair in held.as_chunks::<2>().0 {
						entries += 1;
						if let (Some(from), Some(glyph)) = (pair[0].text(), pair[1].number()) {
							map.glyphs.insert(code(from), glyph as i32);
						}
					}
				}
				b"endcidrange" => {
					for part in held.as_chunks::<3>().0 {
						entries += 1;
						if let (Some((low, high)), Some(glyph)) = (span(part), part[2].number()) {
							map.glyph_runs.push((low, high, glyph as i32));
						}
					}
				}
				b"usecmap" => map.base = held.last().and_then(Object::name).map(str::to_owned).or(map.base),
				b"def" => {
					if let [.., Object::Name(name), Object::Number(mode)] = &held[..]
						&& &**name == "WMode"
					{
						map.vertical = *mode == 1.0;
					}
				}
				_ => {}
			}
			held.clear();
		}
		map.runs.sort_by_key(|r| r.0);
		map.glyph_runs.sort_by_key(|r| r.0);
		map
	}

	/// 从头取一个编码有几个字节。哪一段都对不上时按最短的跳过。
	fn length(&self, text: &[u8]) -> usize {
		let fits = |length: usize| {
			let head = &text[..length];
			self.space.iter().any(|(low, high)| low.len() == length && head.iter().zip(low.iter().zip(high)).all(|(b, (low, high))| (low..=high).contains(&b)))
		};
		let shortest = self.space.iter().map(|(low, _)| low.len()).min().unwrap_or(4);
		(1..=text.len().min(4)).find(|&length| fits(length)).unwrap_or(shortest.min(text.len()))
	}

	fn text(&self, code: u32) -> Option<Cow<'_, [u16]>> {
		if let Some(text) = self.texts.get(&code) {
			return Some(text.into());
		}
		if let Some((low, _, start)) = within(&self.runs, code) {
			let mut text = start.clone();
			if let Some(last) = text.last_mut() {
				*last = last.wrapping_add((code - low) as u16);
			}
			return Some(text.into());
		}
		let (low, _, each) = self.lists.iter().find(|(low, high, each)| (low..=high).contains(&&code) && ((code - low) as usize) < each.len())?;
		Some((&each[(code - low) as usize]).into())
	}

	fn glyph(&self, code: u32) -> Option<i32> {
		self.glyphs.get(&code).copied().or_else(|| within(&self.glyph_runs, code).map(|(low, _, start)| start.wrapping_add((code - low) as i32)))
	}
}

/// 前两个是一段的起点和终点。
fn span(part: &[Object]) -> Option<(u32, u32)> {
	let (low, high) = (code(part[0].text()?), code(part[1].text()?));
	(low <= high).then_some((low, high))
}

/// 复合字体的编码是什么。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Codes {
	/// 两个字节就是字形编号。
	Identity,
	/// 编码本身就是 Unicode。
	Unicode,
	/// 系统的代码页。
	Page(u32),
}

/// 内置的编码只看名字。
fn predefined(name: &str) -> Codes {
	if name.starts_with("Identity") {
		return Codes::Identity;
	}
	if name.contains("UCS2") || name.contains("UTF16") {
		return Codes::Unicode;
	}
	if name.starts_with("GBK2K") {
		Codes::Page(GB18030)
	} else if name.starts_with("GB") {
		Codes::Page(936)
	} else if name.contains("RKSJ") {
		Codes::Page(932)
	} else if name.contains("B5") || name.starts_with("ETen") {
		Codes::Page(950)
	} else if name.starts_with("KSC") {
		Codes::Page(949)
	} else {
		Codes::Identity
	}
}

fn legacy_length(page: u32, text: &[u8]) -> usize {
	let lead = text[0];
	match page {
		GB18030 if lead >= 0x81 && text.len() >= 4 && text[1].is_ascii_digit() => 4,
		932 => 1 + usize::from(matches!(lead, 0x81..=0x9F | 0xE0..=0xFC)),
		_ => 1 + usize::from(lead >= 0x81),
	}
}

/// 每个编码占不止一个字节的字体。
#[derive(Default)]
struct Composite {
	/// 字体自带的编码。
	own: Option<Map>,
	/// 内置的编码，自带的又没说以哪张为底时为空。
	base: Option<Codes>,
	widths: HashMap<i32, f64>,
	usual: f64,
}

pub struct Font {
	table: Table,
	widths: Vec<Option<f64>>,
	composite: Option<Composite>,
	texts: Option<Map>,
	name: Option<String>,
	pub vertical: bool,
	pub ascent: f64,
	pub descent: f64,
	/// 竖排时一个字往下走多少，是负的。
	pub down: f64,
}

/// 一段文字里的一个编码：值、从第几个字节起、几个字节。
pub type Unit = (u32, usize, usize);

impl Font {
	pub fn load(file: &mut File, dict: &Dict) -> Self {
		let kind = file.name(dict.get("Subtype"));
		let mut font = Self {
			table: Vec::new(),
			widths: Vec::new(),
			composite: None,
			texts: None,
			name: file.name(dict.get("BaseFont")).map(|n| n.to_string()),
			vertical: false,
			ascent: 0.8,
			descent: -0.2,
			down: -1.0,
		};
		if let Object::Stream(stream) = file.resolve(dict.get("ToUnicode")) {
			font.texts = Some(Map::parse(&file.decode(&stream)));
		}
		if kind.as_deref() == Some("Type0") {
			font.load_composite(file, dict);
		} else {
			font.load_simple(file, dict, kind.as_deref().unwrap_or_default());
		}
		font
	}

	fn load_simple(&mut self, file: &mut File, dict: &Dict, kind: &str) {
		let descriptor = file.dict(dict.get("FontDescriptor")).unwrap_or_default();
		let mut scale = 0.001;
		let matrix = (kind == "Type3").then_some(dict.get("FontMatrix")).and_then(|m| file.array(m)).filter(|m| m.len() == 6);
		if let Some(matrix) = matrix {
			scale = file.number(&matrix[0]).unwrap_or(0.001).abs();
			let high = file.number(&matrix[3]).unwrap_or(0.001).abs();
			if let Some([_, bottom, _, top]) = file.numbers(dict.get("FontBBox")).filter(|[_, bottom, _, top]| top > bottom) {
				self.extend(top * high, bottom * high);
			}
		} else {
			self.extend_as(file, &descriptor);
		}
		// 符号字体没有写编码时用 Symbol 的表，不然 Type1 用标准编码，TrueType 用 Windows 的。
		let symbolic = file.number(descriptor.get("Flags")).unwrap_or(0.0) as i32 & 4 != 0;
		let named = self.name.as_ref().is_some_and(|n| n.contains("Symbol"));
		let encoding = file.resolve(dict.get("Encoding"));
		let mut base = match &encoding {
			Object::Name(name) => Some(name.clone()),
			Object::Dict(dict) => file.name(dict.get("BaseEncoding")),
			_ => None,
		};
		if base.is_none() && kind == "TrueType" && !symbolic {
			base = Some("WinAnsiEncoding".into());
		}
		let symbol = named || symbolic && base.is_none() && !matches!(kind, "TrueType" | "Type3");
		self.table = tables::base(base.as_deref(), symbol);
		if let Some(changes) = encoding.dict().and_then(|e| file.array(e.get("Differences"))) {
			let mut at = 0;
			for item in changes.iter() {
				match file.resolve(item) {
					Object::Number(number) => at = number as usize,
					Object::Name(name) => {
						if let Some(place) = self.table.get_mut(at) {
							*place = tables::glyph(&name);
							at += 1;
						}
					}
					_ => {}
				}
			}
		}
		let first = file.number(dict.get("FirstChar")).unwrap_or(0.0) as i64;
		let missing = file.number(descriptor.get("MissingWidth")).map(|w| w * scale).filter(|&w| w > 0.0);
		let widths = file.array(dict.get("Widths")).unwrap_or_default();
		self.widths = (0..256)
			.map(|code: i64| {
				let width = usize::try_from(code - first).ok().and_then(|i| widths.get(i)).and_then(|w| file.number(w));
				width.map(|w| w * scale).or(missing)
			})
			.collect();
	}

	fn load_composite(&mut self, file: &mut File, dict: &Dict) {
		let inner = file.array(dict.get("DescendantFonts")).and_then(|all| file.dict(all.first()?)).unwrap_or_default();
		let descriptor = file.dict(inner.get("FontDescriptor")).unwrap_or_default();
		self.extend_as(file, &descriptor);
		let mut composite = Composite { usual: file.number(inner.get("DW")).unwrap_or(1000.0) / 1000.0, ..Default::default() };
		composite.widths = widths(file, inner.get("W"));
		if let Some([_, down]) = file.numbers(inner.get("DW2")) {
			self.down = down / 1000.0;
		}
		let base = match file.resolve(dict.get("Encoding")) {
			Object::Name(name) => Some(name.to_string()),
			Object::Stream(stream) => {
				let map = Map::parse(&file.decode(&stream));
				self.vertical = map.vertical;
				let base = map.base.clone();
				composite.own = Some(map);
				base
			}
			_ => Some("Identity-H".to_owned()),
		};
		self.vertical |= base.as_ref().is_some_and(|b| b.ends_with("-V"));
		composite.base = base.as_deref().map(predefined);
		self.composite = Some(composite);
	}

	fn extend_as(&mut self, file: &mut File, descriptor: &Dict) {
		let mut ascent = file.number(descriptor.get("Ascent")).unwrap_or(0.0);
		let mut descent = file.number(descriptor.get("Descent")).unwrap_or(0.0);
		if ascent <= 0.0
			&& let Some([_, bottom, _, top]) = file.numbers(descriptor.get("FontBBox"))
		{
			(ascent, descent) = (top, bottom);
		}
		if ascent > 0.0 {
			self.extend(ascent / 1000.0, descent / 1000.0);
		}
	}

	/// 写着的伸展常有离谱的，限制在合理的范围里，选中的高度和一行差不多就行。
	fn extend(&mut self, ascent: f64, descent: f64) {
		self.ascent = ascent.clamp(0.5, 1.2);
		self.descent = (-descent.abs()).clamp(-0.5, 0.0);
	}

	/// 把一段切成一个个编码。
	pub fn split(&self, text: &[u8]) -> Vec<Unit> {
		let mut units = Vec::new();
		let mut at = 0;
		while at < text.len() {
			let length = self.length(&text[at..]);
			units.push((code(&text[at..at + length]), at, length));
			at += length;
		}
		units
	}

	fn length(&self, rest: &[u8]) -> usize {
		let Some(composite) = &self.composite else {
			return 1;
		};
		// 自带的编码最可靠。两个字节就是编号的固定两字节，不信对照表里写错的单字节范围。
		let length = match (&composite.own, composite.base, &self.texts) {
			(Some(own), ..) if !own.space.is_empty() => own.length(rest),
			(_, Some(Codes::Identity), _) => 2,
			(_, Some(Codes::Unicode), _) => 2 + 2 * usize::from(rest.len() >= 4 && matches!(rest[0], 0xD8..=0xDB)),
			(_, Some(Codes::Page(page)), _) => legacy_length(page, rest),
			(_, None, Some(texts)) if !texts.space.is_empty() => texts.length(rest),
			_ => 2,
		};
		length.clamp(1, rest.len().min(4))
	}

	pub fn text(&self, code: u32, raw: &[u8]) -> Option<Cow<'_, [u16]>> {
		if let Some(text) = self.texts.as_ref().and_then(|t| t.text(code)) {
			return Some(text);
		}
		match self.composite.as_ref().map(|c| c.base) {
			None => self.table.get(code as usize)?.as_ref().map(Cow::from),
			Some(Some(Codes::Unicode)) => Some(utf16(raw).into()),
			Some(Some(Codes::Page(page))) => tables::legacy(page, raw).map(Cow::from),
			_ => None,
		}
	}

	/// 写完以后往前走多少。内置的 Unicode 和代码页编码拿不到字形编号，按半角、全角估计。
	pub fn width(&self, code: u32, text: Option<&[u16]>) -> f64 {
		let Some(composite) = &self.composite else {
			let known = self.widths.get(code as usize).copied().flatten();
			return known.unwrap_or_else(|| self.name.as_ref().map_or(0.5, |name| tables::width(name, text.unwrap_or_default())));
		};
		let direct = composite.own.is_some() || composite.base == Some(Codes::Identity);
		let glyph = composite.own.as_ref().and_then(|own| own.glyph(code)).or(direct.then_some(code as i32));
		if let Some(&width) = glyph.and_then(|glyph| composite.widths.get(&glyph)) {
			return width;
		}
		let narrow = text.and_then(|t| t.first()).is_some_and(|&c| c < 0x2E80 || (0xFF61..=0xFFDC).contains(&c));
		if glyph.is_none() && narrow { 0.5 } else { composite.usual }
	}
}

/// 宽度表有两种写法：起点和一串宽度，或者起点、终点和同一个宽度。
fn widths(file: &mut File, value: &Object) -> HashMap<i32, f64> {
	let mut widths = HashMap::new();
	let all = file.array(value).unwrap_or_default();
	let mut rest = &all[..];
	while let [first, second, tail @ ..] = rest {
		if widths.len() >= MOST_WIDTHS {
			break;
		}
		let Some(first) = file.number(first).map(|n| n as i32) else {
			break;
		};
		if let Some(each) = file.array(second) {
			for (i, width) in each.iter().enumerate() {
				if let Some(width) = file.number(width) {
					widths.insert(first.saturating_add(i as i32), width / 1000.0);
				}
			}
			rest = tail;
		} else if let (Some(last), Some(width)) = (file.number(second), tail.first().and_then(|w| file.number(w))) {
			let room = MOST_WIDTHS - widths.len();
			widths.extend((first..=last as i32).take(room).map(|glyph| (glyph, width / 1000.0)));
			rest = &tail[1..];
		} else {
			break;
		}
	}
	widths
}

#[cfg(test)]
mod tests {
	use super::*;

	fn text(map: &Map, code: u32) -> Option<String> {
		map.text(code).map(|t| String::from_utf16_lossy(&t))
	}

	#[test]
	fn maps_give_text() {
		let map = Map::parse(
			b"1 begincodespacerange <00> <7F> <8140> <FEFE> endcodespacerange 2 beginbfchar <01> <4E2D> <02> /fi endbfchar\n\
			2 beginbfrange <10> <12> <0041> <20> <21> [<0058> <0059005A>] endbfrange /WMode 1 def",
		);
		assert_eq!([1, 2, 0x10, 0x12, 0x13, 0x20, 0x21].map(|c| text(&map, c)), [Some("中"), Some("\u{FB01}"), Some("A"), Some("C"), None, Some("X"), Some("YZ")].map(|t| t.map(str::to_owned)));
		assert_eq!((map.length(b"\x41\x41"), map.length(b"\x81\x40\x41"), map.length(b"\x90"), map.vertical), (1, 2, 1, true));
	}

	#[test]
	fn maps_give_glyphs() {
		let map = Map::parse(b"/GBK-EUC-V usecmap 1 begincidchar <05> 700 endcidchar 1 begincidrange <0100> <01FF> 1000 endcidrange");
		assert_eq!([5, 0x100, 0x110, 0x200].map(|c| map.glyph(c)), [Some(700), Some(1000), Some(1016), None]);
		assert_eq!(map.base.as_deref(), Some("GBK-EUC-V"));
	}

	fn font(text: &str) -> Font {
		let mut file = File::new(Vec::new());
		Font::load(&mut file, Lexer::new(text.as_bytes(), 0).object().dict().unwrap())
	}

	fn read(font: &Font, bytes: &[u8]) -> Vec<(Option<String>, f64)> {
		font.split(bytes)
			.into_iter()
			.map(|(code, start, length)| {
				let text = font.text(code, &bytes[start..start + length]);
				(text.as_ref().map(|t| String::from_utf16_lossy(t)), font.width(code, text.as_deref()))
			})
			.collect()
	}

	#[test]
	fn simple_fonts() {
		let font = font("<< /Subtype /Type1 /BaseFont /Helvetica /Encoding << /Differences [66 /eacute /fi] >> /FirstChar 65 /Widths [500] >>");
		assert_eq!(read(&font, b"ABCD"), [(Some("A".to_owned()), 0.5), (Some("é".to_owned()), 0.556), (Some("\u{FB01}".to_owned()), 0.556), (Some("D".to_owned()), 0.722)]);
	}

	#[test]
	fn composite_fonts() {
		let gbk = font("<< /Subtype /Type0 /Encoding /GBK-EUC-H /DescendantFonts [<< /DW 1000 >>] >>");
		assert_eq!(read(&gbk, b"\xD6\xD0A"), [(Some("中".to_owned()), 1.0), (Some("A".to_owned()), 0.5)]);
		let unicode = font("<< /Subtype /Type0 /Encoding /UniGB-UCS2-V /DescendantFonts [<< /DW2 [880 -900] >>] >>");
		assert_eq!(read(&unicode, &[0x4E, 0x2D]), [(Some("中".to_owned()), 1.0)]);
		assert_eq!((unicode.vertical, unicode.down), (true, -0.9));
		let identity = font("<< /Subtype /Type0 /Encoding /Identity-H /DescendantFonts [<< /W [3 [250 300] 10 12 400] >>] >>");
		assert_eq!(read(&identity, &[0, 4, 0, 11, 0, 13]).iter().map(|r| r.1).collect::<Vec<_>>(), [0.3, 0.4, 1.0]);
	}
}
