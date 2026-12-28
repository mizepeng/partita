//! PDF 的文件结构：交叉引用表、对象流、加密和页面树，只读。
//! 交叉引用坏了就扫一遍全文件找「编号 代数 obj」。对象按编号记着，流用到时才解压。

use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use super::crypt::Crypt;
use super::fonts::Font;
use super::syntax::{Dict, Lexer, Object, Stream, Token, is_delimiter, is_white};
use crate::preview::inflate::inflate;

const MOST_PAGES: usize = 100_000;
/// 一个流解开以后最多多少。
const LARGEST_STREAM: usize = 64 << 20;
/// 一次请求总共最多解开多少，免得压缩炸弹撑满解码进程。
const BUDGET: usize = 192 << 20;

/// 一页在默认坐标里看得见的一块（裁剪框和媒体框相交的部分），和顺时针转了多少度。
#[derive(Debug)]
pub struct Page {
	pub dict: Rc<Dict>,
	pub resources: Option<Rc<Dict>>,
	/// 左、下、右、上。
	pub area: [f64; 4],
	pub turn: i32,
}

/// 对象在哪里。
#[derive(Clone, Copy, Debug, PartialEq)]
enum Place {
	Free,
	At(usize),
	/// 在哪个对象流的第几个。
	Packed(u32, usize),
}

/// 解开的对象流：数据，各个对象的编号和起点。
struct Pack {
	data: Vec<u8>,
	items: Vec<(u32, usize)>,
}

pub struct File {
	data: Rc<Vec<u8>>,
	places: HashMap<u32, Place>,
	objects: HashMap<u32, Object>,
	packs: HashMap<u32, Option<Rc<Pack>>>,
	loading: HashSet<u32>,
	scanned: Option<Rc<HashMap<u32, usize>>>,
	trailer: Dict,
	crypt: Option<Crypt>,
	/// 要密码，或者加密的办法不认识。结构读得出，内容解不开，不给文字。
	pub locked: bool,
	pages: Option<Rc<Vec<Page>>>,
	/// 按字典的地址记着，字典留着，地址就不会给别的用。
	fonts: HashMap<*const Dict, (Rc<Dict>, Rc<Font>)>,
	budget: usize,
	/// 预算用完了，后面的都读不出来。
	pub spent: bool,
}

fn find(data: &[u8], what: &[u8]) -> Option<usize> {
	data.windows(what.len()).position(|w| w[0] == what[0] && w == what)
}

fn find_last(data: &[u8], what: &[u8]) -> Option<usize> {
	data.windows(what.len()).rposition(|w| w == what)
}

fn field(data: &[u8]) -> u64 {
	data.iter().fold(0, |value, &b| value << 8 | u64::from(b))
}

impl File {
	pub fn new(data: Vec<u8>) -> Self {
		let mut file = Self {
			data: data.into(),
			places: HashMap::new(),
			objects: HashMap::new(),
			packs: HashMap::new(),
			loading: HashSet::new(),
			scanned: None,
			trailer: Dict::default(),
			crypt: None,
			locked: false,
			pages: None,
			fonts: HashMap::new(),
			budget: BUDGET,
			spent: false,
		};
		file.read_places();
		file.renew_budget();
		// 加密要先弄清楚，对象流整个是加密的，先读到的对象会是乱码。
		file.set_up_crypt();
		if file.root().is_none() {
			file.rebuild();
			file.set_up_crypt();
		}
		file
	}

	/// 留着的文件每次请求重新给一份预算。
	pub fn renew_budget(&mut self) {
		(self.budget, self.spent) = (BUDGET, false);
	}

	fn trailer_entry(&mut self, key: &str) -> Object {
		let value = self.trailer.get(key).clone();
		self.resolve(&value)
	}

	fn root(&mut self) -> Option<Rc<Dict>> {
		self.trailer_entry("Root").dict().cloned()
	}

	fn set_up_crypt(&mut self) {
		if self.crypt.is_some() || self.locked {
			return;
		}
		if let Some(encrypt) = self.trailer_entry("Encrypt").dict() {
			let id = self.trailer_entry("ID").array().and_then(|ids| ids.first().cloned()).map(|id| self.resolve(&id));
			self.crypt = Crypt::new(encrypt, id.as_ref().and_then(Object::text).unwrap_or_default(), self);
			self.locked = self.crypt.is_none();
			self.objects.clear();
			self.packs.clear();
		}
	}

	pub fn resolve(&mut self, value: &Object) -> Object {
		let mut value = value.clone();
		for _ in 0..32 {
			let Object::Reference(number, _) = value else {
				return value;
			};
			value = self.load(number);
		}
		Object::Null
	}

	pub fn dict(&mut self, value: &Object) -> Option<Rc<Dict>> {
		self.resolve(value).dict().cloned()
	}

	pub fn array(&mut self, value: &Object) -> Option<Rc<Vec<Object>>> {
		self.resolve(value).array().cloned()
	}

	pub fn number(&mut self, value: &Object) -> Option<f64> {
		self.resolve(value).number().filter(|n| n.is_finite())
	}

	pub fn name(&mut self, value: &Object) -> Option<Rc<str>> {
		if let Object::Name(name) = self.resolve(value) { Some(name) } else { None }
	}

	/// 全是数、个数正好的一组。
	pub fn numbers<const N: usize>(&mut self, value: &Object) -> Option<[f64; N]> {
		let array = self.array(value).filter(|a| a.len() == N)?;
		let mut all = [0.0; N];
		for (to, from) in all.iter_mut().zip(array.iter()) {
			*to = self.number(from)?;
		}
		Some(all)
	}

	fn load(&mut self, number: u32) -> Object {
		if let Some(known) = self.objects.get(&number) {
			return known.clone();
		}
		// 一环套一环的长度会一层层读下去，太深就不读了。
		if self.loading.len() > 64 || !self.loading.insert(number) {
			return Object::Null;
		}
		let place = self.places.get(&number).copied();
		let mut value = match place {
			Some(Place::At(at)) => self.direct(number, at),
			Some(Place::Packed(pack, index)) => self.packed(number, pack, index),
			Some(Place::Free) | None => Object::Null,
		};
		// 位置写错或者漏了的，按扫出来的再找一次。写明了没有的、在对象流里的不找。
		if value.is_null()
			&& matches!(place, None | Some(Place::At(_)))
			&& let Some(&at) = self.scan().get(&number)
			&& place != Some(Place::At(at))
		{
			value = self.direct(number, at);
		}
		self.loading.remove(&number);
		self.objects.insert(number, value.clone());
		value
	}

	/// 加密文件里的文字按所在的对象解开。对象流里的随着流一起解过了。
	fn direct(&mut self, number: u32, at: usize) -> Object {
		let Some((owner, value)) = self.indirect(at).filter(|(owner, _)| owner.0 == number) else {
			return Object::Null;
		};
		let Some(crypt) = &self.crypt else {
			return value;
		};
		match value {
			Object::Stream(stream) => {
				let dict = crypt.strings(Object::Dict(stream.dict.clone()), owner);
				let dict = dict.dict().unwrap_or(&stream.dict).clone();
				Object::Stream(Stream { dict, ..*stream }.into())
			}
			value => crypt.strings(value, owner),
		}
	}

	fn packed(&mut self, number: u32, container: u32, index: usize) -> Object {
		if !self.packs.contains_key(&container) {
			let pack = self.unpack(container);
			self.packs.insert(container, pack.map(Rc::new));
		}
		let Some(Some(pack)) = self.packs.get(&container) else {
			return Object::Null;
		};
		// 写的序号对不上时按编号找，有的生成器写得不对。
		let item = pack.items.get(index).filter(|item| item.0 == number).or_else(|| pack.items.iter().find(|item| item.0 == number));
		item.filter(|item| item.1 < pack.data.len()).map_or(Object::Null, |item| Lexer::new(&pack.data, item.1).object())
	}

	fn unpack(&mut self, container: u32) -> Option<Pack> {
		let Object::Stream(stream) = self.load(container) else {
			return None;
		};
		if self.name(stream.dict.get("Type")).as_deref() != Some("ObjStm") {
			return None;
		}
		let data = self.decode(&stream);
		let count = self.number(stream.dict.get("N")).unwrap_or(0.0).clamp(0.0, 1e6) as usize;
		let first = self.number(stream.dict.get("First")).unwrap_or(0.0) as usize;
		let mut lexer = Lexer::new(&data[..first.min(data.len())], 0);
		let mut items = Vec::new();
		for _ in 0..count {
			let (Token::Value(Object::Number(number)), Token::Value(Object::Number(at))) = (lexer.token(), lexer.token()) else {
				break;
			};
			items.push((number as u32, first.saturating_add(at as usize)));
		}
		Some(Pack { data, items })
	}

	/// 读「编号 代数 obj」和后面的对象。
	fn indirect(&mut self, at: usize) -> Option<((u32, u32), Object)> {
		let data = self.data.clone();
		let mut lexer = Lexer::new(&data, at);
		let (Token::Value(Object::Number(number)), Token::Value(Object::Number(generation)), Token::Word(b"obj")) = (lexer.token(), lexer.token(), lexer.token()) else {
			return None;
		};
		let owner = (number as u32, generation as u32);
		let mut value = lexer.object();
		if let Object::Dict(dict) = &value
			&& matches!(lexer.token(), Token::Word(b"stream"))
		{
			let mut start = lexer.at;
			start += usize::from(data.get(start) == Some(&b'\r'));
			start += usize::from(data.get(start) == Some(&b'\n'));
			let length = self.stream_length(dict, start);
			value = Object::Stream(Stream { dict: dict.clone(), start, length, owner }.into());
		}
		Some((owner, value))
	}

	/// 先信写明的长度，后面紧跟着 `endstream` 才算数，不然往后找。
	fn stream_length(&mut self, dict: &Dict, start: usize) -> usize {
		let data = self.data.clone();
		if let Some(length) = self.number(dict.get("Length")).filter(|&n| n >= 0.0)
			&& let Some(rest) = start.checked_add(length as usize).and_then(|end| data.get(end..))
		{
			let gap = rest.iter().take(4).take_while(|&&b| is_white(b)).count();
			if rest[gap..].starts_with(b"endstream") {
				return length as usize;
			}
		}
		let rest = data.get(start..).unwrap_or_default();
		let Some(end) = find(rest, b"endstream") else {
			return rest.len();
		};
		let body = &rest[..end];
		let body = body.strip_suffix(b"\n").unwrap_or(body);
		body.strip_suffix(b"\r").unwrap_or(body).len()
	}

	fn read_places(&mut self) {
		let data = self.data.clone();
		let tail = data.len().saturating_sub(4096);
		let Some(mark) = find_last(&data[tail..], b"startxref") else {
			return;
		};
		let mut next = Lexer::new(&data, tail + mark + 9).object().number();
		let mut visited = HashSet::new();
		while let Some(at) = next.map(|n| n as usize).filter(|&at| at < data.len()) {
			if !visited.insert(at) || visited.len() > 512 {
				return;
			}
			let mut lexer = Lexer::new(&data, at);
			lexer.skip_white();
			let trailer = if lexer.rest().starts_with(b"xref") {
				lexer.at += 4;
				self.read_table(&mut lexer)
			} else {
				self.read_place_stream(at)
			};
			let Some(trailer) = trailer else {
				return;
			};
			for (key, value) in &trailer.0 {
				self.trailer.0.entry(key.clone()).or_insert_with(|| value.clone());
			}
			// 两种写法混着用的文件，传统的表以外还有一个流，补上压缩的对象。
			if let Some(hybrid) = trailer.get("XRefStm").number() {
				self.read_place_stream(hybrid as usize);
			}
			next = trailer.get("Prev").number().filter(|&n| n >= 0.0);
		}
	}

	fn read_table(&mut self, lexer: &mut Lexer) -> Option<Rc<Dict>> {
		loop {
			let first = match lexer.token() {
				Token::Word(b"trailer") => return lexer.object().dict().cloned(),
				Token::Value(Object::Number(first)) => first as u32,
				_ => return None,
			};
			let Token::Value(Object::Number(count @ 0.0..=1e7)) = lexer.token() else {
				return None;
			};
			for i in 0..count as u32 {
				let (Token::Value(Object::Number(at)), Token::Value(Object::Number(_)), Token::Word(kind)) = (lexer.token(), lexer.token(), lexer.token()) else {
					return None;
				};
				let place = match kind {
					b"n" if at > 0.0 => Place::At(at as usize),
					b"f" => Place::Free,
					_ => continue,
				};
				self.places.entry(first.saturating_add(i)).or_insert(place);
			}
		}
	}

	fn read_place_stream(&mut self, at: usize) -> Option<Rc<Dict>> {
		let (_, Object::Stream(stream)) = self.indirect(at)? else {
			return None;
		};
		if stream.dict.get("Type").name() != Some("XRef") {
			return None;
		}
		let widths = stream.dict.get("W").array()?.iter().map(|w| w.number().filter(|w| (0.0..=8.0).contains(w)).map(|w| w as usize)).collect::<Option<Vec<_>>>()?;
		let [a, b, c] = *widths else {
			return None;
		};
		let size = stream.dict.get("Size").number().unwrap_or(0.0).clamp(0.0, 1e7);
		let index: Vec<_> = stream.dict.get("Index").array().map_or_else(|| vec![Some(0.0), Some(size)], |index| index.iter().map(Object::number).collect());
		let data = self.decode(&stream);
		let mut rows = data.chunks_exact((a + b + c).max(1));
		for pair in index.as_chunks::<2>().0 {
			let [Some(first), Some(count)] = *pair else {
				break;
			};
			for (i, row) in rows.by_ref().take(count as usize).enumerate() {
				let (second, third) = (field(&row[a..a + b]), field(&row[a + b..a + b + c]));
				let place = match if a == 0 { 1 } else { field(&row[..a]) } {
					0 => Place::Free,
					1 => Place::At(second as usize),
					2 => Place::Packed(second as u32, third as usize),
					_ => continue,
				};
				self.places.entry((first as u32).saturating_add(i as u32)).or_insert(place);
			}
		}
		Some(stream.dict.clone())
	}

	/// 全文件找一遍，同一个编号后面的盖过前面的，和增量更新的意思一样。
	fn scan(&mut self) -> Rc<HashMap<u32, usize>> {
		if let Some(scanned) = &self.scanned {
			return scanned.clone();
		}
		let data = &self.data[..];
		let mut found = HashMap::new();
		let mut at = 0;
		while let Some(next) = find(&data[at..], b"obj") {
			let mark = at + next;
			at = mark + 3;
			if data.get(at).is_some_and(|&b| !is_white(b) && !is_delimiter(b)) {
				continue;
			}
			// 从 `obj` 往回走：空白、代数、空白、编号，每一样至少一个。
			let back = |end: usize, fits: fn(u8) -> bool| {
				let length = data[..end].iter().rev().take_while(|&&b| fits(b)).count();
				(length > 0).then(|| end - length)
			};
			let digit = |b: u8| b.is_ascii_digit();
			let Some(end) = back(mark, is_white).and_then(|end| back(end, digit)).and_then(|end| back(end, is_white)) else {
				continue;
			};
			let Some(start) = back(end, digit).filter(|start| end - start <= 9) else {
				continue;
			};
			if start > 0 && !is_white(data[start - 1]) && !is_delimiter(data[start - 1]) {
				continue;
			}
			let number = data[start..end].iter().fold(0, |n, b| n * 10 + u32::from(b - b'0'));
			found.insert(number, start);
		}
		let found = Rc::new(found);
		self.scanned = Some(found.clone());
		found
	}

	fn rebuild(&mut self) {
		let data = self.data.clone();
		let scanned = self.scan();
		// 先看末尾的 trailer，没有就找交叉引用流或者目录对象。
		if let Some(at) = find_last(&data, b"trailer")
			&& let Some(trailer) = Lexer::new(&data, at + 7).object().dict()
		{
			for (key, value) in &trailer.0 {
				self.trailer.0.entry(key.clone()).or_insert_with(|| value.clone());
			}
		}
		for (&number, &at) in scanned.iter() {
			let known = if let Some(&Place::At(at)) = self.places.get(&number) { self.indirect(at) } else { None };
			let right = known.is_some_and(|(owner, _)| owner.0 == number);
			if !right {
				self.places.insert(number, Place::At(at));
				self.objects.remove(&number);
			}
		}
		if self.root().is_some() {
			return;
		}
		let mut numbers: Vec<_> = scanned.keys().copied().collect();
		numbers.sort_unstable();
		for number in numbers {
			let Some(dict) = self.load(number).dict().cloned() else {
				continue;
			};
			match dict.get("Type").name() {
				Some("XRef") if self.dict(dict.get("Root")).is_some() => {
					self.trailer.0.insert("Root".to_owned(), dict.get("Root").clone());
					for key in ["Encrypt", "ID"] {
						self.trailer.0.entry(key.to_owned()).or_insert_with(|| dict.get(key).clone());
					}
					return;
				}
				Some("Catalog") => {
					self.trailer.0.insert("Root".to_owned(), Object::Reference(number, 0));
					return;
				}
				_ => {}
			}
		}
	}

	pub fn pages(&mut self) -> Rc<Vec<Page>> {
		if let Some(pages) = &self.pages {
			return pages.clone();
		}
		let mut pages = Vec::new();
		if let Some(top) = self.root().and_then(|root| self.dict(root.get("Pages"))) {
			self.walk(top, &Inherited::default(), 0, &mut pages, &mut HashSet::new());
		}
		let pages = Rc::new(pages);
		self.pages = Some(pages.clone());
		pages
	}

	fn walk(&mut self, node: Rc<Dict>, above: &Inherited, depth: u32, pages: &mut Vec<Page>, visited: &mut HashSet<*const Dict>) {
		if depth > 64 || pages.len() >= MOST_PAGES || !visited.insert(Rc::as_ptr(&node)) {
			return;
		}
		let own = Inherited {
			resources: self.dict(node.get("Resources")).or_else(|| above.resources.clone()),
			media: self.area(node.get("MediaBox")).or(above.media),
			crop: self.area(node.get("CropBox")).or(above.crop),
			turn: self.number(node.get("Rotate")).map_or(above.turn, |turn| turn as i32),
		};
		if self.name(node.get("Type")).as_deref() != Some("Page")
			&& let Some(kids) = self.array(node.get("Kids"))
		{
			for kid in kids.iter() {
				if let Some(kid) = self.dict(kid) {
					self.walk(kid, &own, depth + 1, pages, visited);
				}
			}
			return;
		}
		let media = own.media.unwrap_or([0.0, 0.0, 612.0, 792.0]);
		let area = own.crop.map_or(media, |crop| [media[0].max(crop[0]), media[1].max(crop[1]), media[2].min(crop[2]), media[3].min(crop[3])]);
		let area = if area[2] - area[0] < 1.0 || area[3] - area[1] < 1.0 { media } else { area };
		pages.push(Page { dict: node, resources: own.resources, area, turn: own.turn.rem_euclid(360) / 90 * 90 });
	}

	fn area(&mut self, value: &Object) -> Option<[f64; 4]> {
		self.numbers(value).map(|[a, b, c, d]| [a.min(c), b.min(d), a.max(c), b.max(d)])
	}

	pub fn font(&mut self, dict: &Rc<Dict>) -> Rc<Font> {
		let key = Rc::as_ptr(dict);
		if let Some((_, font)) = self.fonts.get(&key) {
			return font.clone();
		}
		let font = Rc::new(Font::load(self, dict));
		self.fonts.insert(key, (dict.clone(), font.clone()));
		font
	}

	/// 解密，再按写明的次序解码。只认得文字用得着的几种，图片用的遇到就算空的。
	/// 数据坏了时留着已经解出来的。
	pub fn decode(&mut self, stream: &Stream) -> Vec<u8> {
		let source = self.data.clone();
		let source = source.get(stream.start..).unwrap_or_default();
		let source = &source[..stream.length.min(source.len())];
		let filters: Vec<Option<Rc<str>>> = match self.resolve(stream.dict.get("Filter")) {
			Object::Name(name) => vec![Some(name)],
			Object::Array(array) => array.iter().map(|filter| self.name(filter)).collect(),
			_ => Vec::new(),
		};
		let options = Some(stream.dict.get("DecodeParms")).filter(|o| !o.is_null()).unwrap_or(stream.dict.get("DP")).clone();
		let options = self.resolve(&options);
		let mut data = source.to_vec();
		if self.crypt.is_some() && self.name(stream.dict.get("Type")).as_deref() != Some("XRef") && !filters.iter().any(|f| f.as_deref() == Some("Crypt")) {
			data = self.crypt.as_ref().map(|crypt| crypt.stream(std::mem::take(&mut data), stream.owner)).unwrap_or_default();
		}
		for (i, filter) in filters.iter().enumerate() {
			let options = match &options {
				Object::Array(all) => all.get(i).and_then(|o| self.dict(o)),
				Object::Dict(dict) => Some(dict.clone()),
				_ => None,
			}
			.unwrap_or_default();
			data = match filter.as_deref() {
				Some("FlateDecode" | "Fl") => {
					let data = self.inflate(&data);
					self.predict(data, &options)
				}
				Some("LZWDecode" | "LZW") => {
					let early = self.number(options.get("EarlyChange")).unwrap_or(1.0) as usize;
					let data = self.lzw(&data, early.min(1));
					self.predict(data, &options)
				}
				Some("ASCIIHexDecode" | "AHx") => hexadecimal(&data),
				Some("ASCII85Decode" | "A85") => ascii85(&data),
				Some("RunLengthDecode" | "RL") => runs(&data),
				Some("Crypt") => data,
				_ => Vec::new(),
			};
			if data.is_empty() {
				break;
			}
		}
		data
	}

	/// 解开了这么多。超过预算的不要，后面的也不再读。
	fn spend(&mut self, data: Vec<u8>, over: bool) -> Vec<u8> {
		if over || data.len() > self.budget {
			(self.budget, self.spent) = (0, true);
			return Vec::new();
		}
		self.budget -= data.len();
		data
	}

	fn inflate(&mut self, data: &[u8]) -> Vec<u8> {
		let limit = LARGEST_STREAM.min(self.budget);
		let mut out = Vec::new();
		let mut done = inflate(data.get(2..).unwrap_or_default(), &mut out, limit);
		// 少数生成器省掉了开头的两个字节。
		if out.is_empty() && data.len() > 2 {
			done = inflate(data, &mut out, limit);
		}
		self.spend(out, done == Err(crate::preview::inflate::Fault::TooLong))
	}

	fn lzw(&mut self, input: &[u8], early: usize) -> Vec<u8> {
		let limit = LARGEST_STREAM.min(self.budget);
		// 表里的每一项是输出里的一段，前 258 项是单个字节和两个记号。
		let mut table: Vec<(usize, usize)> = Vec::new();
		let mut out: Vec<u8> = Vec::new();
		let mut previous: Option<(usize, usize)> = None;
		let (mut width, mut held, mut count) = (9, 0u32, 0);
		'all: for &b in input {
			held = held << 8 | u32::from(b);
			count += 8;
			while count >= width {
				let code = (held >> (count - width)) as usize & ((1 << width) - 1);
				count -= width;
				if code == 256 {
					table.clear();
					(width, previous) = (9, None);
					continue;
				}
				let start = out.len();
				match code {
					0..=255 => out.push(code as u8),
					257 => break 'all,
					_ => {
						// 正要加进去的那一项：上一段再加上它自己的头一个字节。
						let (from, length) = match (table.get(code - 258), previous) {
							(Some(&item), _) => item,
							(None, Some((from, length))) if code - 258 == table.len() => (from, length + 1),
							_ => break 'all,
						};
						for i in from..from + length {
							out.push(out[i]);
						}
					}
				}
				if out.len() > limit {
					return self.spend(out, true);
				}
				// 上一段在输出里紧挨着这一段，多取一个字节就是新的一项。
				if let Some((from, length)) = previous
					&& table.len() + 258 < 4096
				{
					table.push((from, length + 1));
				}
				previous = Some((start, out.len() - start));
				if table.len() + 258 + early >= 1 << width && width < 12 {
					width += 1;
				}
			}
		}
		self.spend(out, false)
	}

	fn predict(&mut self, mut data: Vec<u8>, options: &Dict) -> Vec<u8> {
		let mut option = |key: &str, other: f64| self.number(options.get(key)).unwrap_or(other);
		let kind = option("Predictor", 1.0) as i32;
		if kind < 2 || data.is_empty() {
			return data;
		}
		let colors = option("Colors", 1.0).clamp(1.0, 32.0) as usize;
		let bits = option("BitsPerComponent", 8.0).clamp(1.0, 16.0) as usize;
		let columns = option("Columns", 1.0).clamp(1.0, f64::from(1 << 20)) as usize;
		let stride = (colors * bits * columns).div_ceil(8);
		let pixel = (colors * bits / 8).max(1);
		if kind == 2 {
			if bits == 8 {
				for row in data.chunks_exact_mut(stride) {
					for i in pixel..stride {
						row[i] = row[i].wrapping_add(row[i - pixel]);
					}
				}
			}
			return data;
		}
		let mut out: Vec<u8> = Vec::with_capacity(data.len());
		let mut previous = vec![0; stride];
		for row in data.chunks_exact(stride + 1) {
			let mut line = row[1..].to_vec();
			for i in 0..stride {
				let (left, corner) = if i >= pixel { (line[i - pixel], previous[i - pixel]) } else { (0, 0) };
				let up = previous[i];
				line[i] = line[i].wrapping_add(match row[0] {
					1 => left,
					2 => up,
					3 => ((u16::from(left) + u16::from(up)) / 2) as u8,
					4 => paeth(left, up, corner),
					_ => 0,
				});
			}
			out.extend(&line);
			previous = line;
		}
		out
	}
}

/// 页面从上级继承来的。
#[derive(Default)]
struct Inherited {
	resources: Option<Rc<Dict>>,
	media: Option<[f64; 4]>,
	crop: Option<[f64; 4]>,
	turn: i32,
}

fn paeth(a: u8, b: u8, c: u8) -> u8 {
	let p = i32::from(a) + i32::from(b) - i32::from(c);
	let far = |v: u8| (p - i32::from(v)).abs();
	if far(a) <= far(b) && far(a) <= far(c) {
		a
	} else if far(b) <= far(c) {
		b
	} else {
		c
	}
}

fn hexadecimal(input: &[u8]) -> Vec<u8> {
	let text = [b"<", input, b">"].concat();
	Lexer::new(&text, 0).object().text().map(<[u8]>::to_vec).unwrap_or_default()
}

fn ascii85(input: &[u8]) -> Vec<u8> {
	let mut out = Vec::with_capacity(input.len());
	let (mut group, mut count) = (0u32, 0);
	for &b in input.iter().take_while(|&&b| b != b'~') {
		match b {
			b'z' if count == 0 => out.extend([0; 4]),
			b'!'..=b'u' => {
				group = group.wrapping_mul(85).wrapping_add(u32::from(b - b'!'));
				count += 1;
				if count == 5 {
					out.extend(group.to_be_bytes());
					(group, count) = (0, 0);
				}
			}
			_ => {}
		}
	}
	if count > 1 {
		for _ in count..5 {
			group = group.wrapping_mul(85).wrapping_add(84);
		}
		out.extend(&group.to_be_bytes()[..count - 1]);
	}
	out
}

fn runs(input: &[u8]) -> Vec<u8> {
	let mut out = Vec::with_capacity(input.len() * 2);
	let mut rest = input;
	while let [length, tail @ ..] = rest {
		match *length {
			128 => break,
			length @ 0..128 => {
				let (run, after) = tail.split_at((usize::from(length) + 1).min(tail.len()));
				out.extend(run);
				rest = after;
			}
			length => {
				let Some((&byte, after)) = tail.split_first() else {
					break;
				};
				out.extend(std::iter::repeat_n(byte, 257 - usize::from(length)));
				rest = after;
			}
		}
	}
	out
}

#[cfg(test)]
mod tests {
	use super::*;

	fn empty() -> File {
		File::new(Vec::new())
	}

	#[test]
	fn simple_filters() {
		assert_eq!(hexadecimal(b"48 65 6C 6C 6F>zz"), b"Hello");
		assert_eq!(ascii85(b"87cURDZ~>"), b"Hello");
		assert_eq!(ascii85(b"z!!"), [0, 0, 0, 0, 0]);
		assert_eq!(runs(&[2, 1, 2, 3, 254, 9, 128, 7]), [1, 2, 3, 9, 9, 9]);
	}

	#[test]
	fn lzw_follows_the_specification() {
		// PDF 规范里的例子。
		assert_eq!(empty().lzw(&[0x80, 0x0B, 0x60, 0x50, 0x22, 0x0C, 0x0C, 0x85, 0x01], 1), [45, 45, 45, 45, 45, 65, 45, 45, 45, 66]);
	}

	#[test]
	fn png_predictor() {
		let options = Lexer::new(b"<< /Predictor 12 /Columns 3 >>", 0).object();
		assert_eq!(empty().predict(vec![2, 1, 2, 3, 2, 1, 1, 1, 1, 5, 1, 1], options.dict().unwrap()), [1, 2, 3, 2, 3, 4, 5, 6, 7]);
	}

	#[test]
	fn a_file_without_its_table_is_rebuilt() {
		let data = b"%PDF-1.4\n1 0 obj << /Type /Catalog /Pages 2 0 R >> endobj\n2 0 obj << /Type /Pages /Kids [3 0 R 3 0 R 4 0 R] /MediaBox [0 0 200 100] /Rotate -90 >> endobj\n\
			3 0 obj << /Type /Page /CropBox [10 10 500 50] >> endobj\n4 0 obj << /Type /Page /Rotate 180 >> endobj\nstartxref\n99999\n%%EOF";
		let mut file = File::new(data.to_vec());
		let pages = file.pages();
		assert_eq!(pages.iter().map(|p| (p.area, p.turn)).collect::<Vec<_>>(), [([10.0, 10.0, 200.0, 50.0], 270), ([0.0, 0.0, 200.0, 100.0], 180)]);
		assert!(!file.locked);
	}

	#[test]
	fn lengths_that_point_at_themselves_end() {
		let mut file = File::new(b"1 0 obj << /Length 1 0 R >> stream\nabc\nendstream endobj".to_vec());
		let Object::Stream(stream) = file.load(1) else {
			panic!("应该是流");
		};
		assert_eq!(file.decode(&stream), b"abc");
	}
}
