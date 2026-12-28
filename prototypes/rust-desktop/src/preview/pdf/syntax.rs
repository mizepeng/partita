//! PDF 的对象和词法，只留抽取文字用得着的部分。文件结构和内容流都用它。
//! 对坏了的数据尽量宽容：多余的括号跳过，嵌套超过 64 层的当作没有。

use std::collections::HashMap;
use std::rc::Rc;

/// 字典里没有的键读出来是 [`Object::Null`]。
#[derive(Debug, Default)]
pub struct Dict(pub HashMap<String, Object>);

impl Dict {
	pub fn get(&self, key: &str) -> &Object {
		self.0.get(key).unwrap_or(&Object::Null)
	}
}

/// 流只记下原始数据在文件里的位置，用到时再解密、解压。
#[derive(Debug)]
pub struct Stream {
	pub dict: Rc<Dict>,
	pub start: usize,
	pub length: usize,
	/// 属于哪个对象，解密时要用。
	pub owner: (u32, u32),
}

#[derive(Clone, Debug)]
pub enum Object {
	Null,
	Bool(bool),
	Number(f64),
	/// 去掉斜杠，按字节转成的文字。
	Name(Rc<str>),
	Text(Rc<Vec<u8>>),
	Array(Rc<Vec<Object>>),
	Dict(Rc<Dict>),
	/// 编号和代数。
	Reference(u32, u32),
	Stream(Rc<Stream>),
}

impl Object {
	pub fn is_null(&self) -> bool {
		matches!(self, Self::Null)
	}

	pub fn number(&self) -> Option<f64> {
		if let Self::Number(number) = self { Some(*number) } else { None }
	}

	pub fn name(&self) -> Option<&str> {
		if let Self::Name(name) = self { Some(name) } else { None }
	}

	pub fn text(&self) -> Option<&[u8]> {
		if let Self::Text(text) = self { Some(text) } else { None }
	}

	pub fn array(&self) -> Option<&Rc<Vec<Self>>> {
		if let Self::Array(array) = self { Some(array) } else { None }
	}

	/// 流的字典也算。
	pub fn dict(&self) -> Option<&Rc<Dict>> {
		match self {
			Self::Dict(dict) => Some(dict),
			Self::Stream(stream) => Some(&stream.dict),
			_ => None,
		}
	}
}

#[derive(Clone, Debug)]
pub enum Token<'a> {
	ArrayStart,
	ArrayEnd,
	DictStart,
	DictEnd,
	End,
	/// 关键字和内容流里的操作符。
	Word(&'a [u8]),
	Value(Object),
}

pub struct Lexer<'a> {
	data: &'a [u8],
	pub at: usize,
}

/// 按字节转成文字，每个字节一个字。
pub fn latin(bytes: &[u8]) -> String {
	bytes.iter().map(|&b| char::from(b)).collect()
}

pub fn is_white(b: u8) -> bool {
	matches!(b, 0 | 9 | 10 | 12 | 13 | 32)
}

pub fn is_delimiter(b: u8) -> bool {
	matches!(b, b'(' | b')' | b'<' | b'>' | b'[' | b']' | b'{' | b'}' | b'/' | b'%')
}

fn is_regular(b: u8) -> bool {
	!is_white(b) && !is_delimiter(b)
}

fn hex(b: u8) -> Option<u8> {
	char::from(b).to_digit(16).map(|d| d as u8)
}

fn number(word: &[u8]) -> f64 {
	let mut rest = word;
	let mut negative = false;
	while let [sign @ (b'+' | b'-'), tail @ ..] = rest {
		negative ^= *sign == b'-';
		rest = tail;
	}
	let mut value = 0.0;
	while let [digit @ b'0'..=b'9', tail @ ..] = rest {
		value = value * 10.0 + f64::from(digit - b'0');
		rest = tail;
	}
	if let [b'.', tail @ ..] = rest {
		let mut scale = 0.1;
		for digit in tail.iter().take_while(|b| b.is_ascii_digit()) {
			value += f64::from(digit - b'0') * scale;
			scale *= 0.1;
		}
	}
	if negative { -value } else { value }
}

impl<'a> Lexer<'a> {
	pub fn new(data: &'a [u8], at: usize) -> Self {
		Self { data, at: at.min(data.len()) }
	}

	fn peek(&self) -> Option<u8> {
		self.data.get(self.at).copied()
	}

	fn next(&mut self) -> Option<u8> {
		let byte = self.peek()?;
		self.at += 1;
		Some(byte)
	}

	/// 还没读的。
	pub fn rest(&self) -> &'a [u8] {
		&self.data[self.at..]
	}

	pub fn skip_white(&mut self) {
		while let Some(b) = self.peek() {
			if is_white(b) {
				self.at += 1;
			} else if b == b'%' {
				self.at += self.rest().iter().take_while(|b| !matches!(b, 10 | 13)).count();
			} else {
				return;
			}
		}
	}

	pub fn token(&mut self) -> Token<'a> {
		loop {
			self.skip_white();
			let Some(b) = self.peek() else {
				return Token::End;
			};
			let twice = self.data.get(self.at + 1) == Some(&b);
			match b {
				b'[' => {
					self.at += 1;
					return Token::ArrayStart;
				}
				b']' => {
					self.at += 1;
					return Token::ArrayEnd;
				}
				b'(' => return Token::Value(self.literal()),
				b'/' => return Token::Value(self.name()),
				b'<' if twice => {
					self.at += 2;
					return Token::DictStart;
				}
				b'<' => return Token::Value(self.hexadecimal()),
				b'>' if twice => {
					self.at += 2;
					return Token::DictEnd;
				}
				b'>' | b')' | b'{' | b'}' => self.at += 1,
				_ => {
					let length = self.rest().iter().take_while(|&&b| is_regular(b)).count();
					let word = &self.rest()[..length];
					self.at += length;
					return if matches!(b, b'+' | b'-' | b'.' | b'0'..=b'9') { Token::Value(Object::Number(number(word))) } else { Token::Word(word) };
				}
			}
		}
	}

	fn name(&mut self) -> Object {
		self.at += 1;
		let mut name = String::new();
		while let Some(b) = self.peek().filter(|&b| is_regular(b)) {
			self.at += 1;
			let escaped = match *self.rest() {
				[high, low, ..] if b == b'#' => hex(high).zip(hex(low)),
				_ => None,
			};
			name.push(char::from(escaped.map_or(b, |(high, low)| high << 4 | low)));
			self.at += if escaped.is_some() { 2 } else { 0 };
		}
		Object::Name(name.into())
	}

	fn hexadecimal(&mut self) -> Object {
		self.at += 1;
		let mut bytes = Vec::new();
		let mut high = None;
		while let Some(b) = self.next().filter(|&b| b != b'>') {
			let Some(digit) = hex(b) else {
				continue;
			};
			match high.take() {
				Some(high) => bytes.push(high << 4 | digit),
				None => high = Some(digit),
			}
		}
		bytes.extend(high.map(|high| high << 4));
		Object::Text(bytes.into())
	}

	fn literal(&mut self) -> Object {
		self.at += 1;
		let mut bytes = Vec::new();
		let mut depth = 1;
		while let Some(b) = self.next() {
			let byte = match b {
				b'(' => {
					depth += 1;
					b
				}
				b')' => {
					depth -= 1;
					if depth == 0 {
						break;
					}
					b
				}
				// 里面的换行一律算一个 LF。
				b'\r' => {
					self.at += usize::from(self.peek() == Some(b'\n'));
					b'\n'
				}
				b'\\' => match self.next() {
					None => b,
					Some(b'n') => b'\n',
					Some(b'r') => b'\r',
					Some(b't') => b'\t',
					Some(b'b') => 8,
					Some(b'f') => 12,
					Some(b'\r') => {
						self.at += usize::from(self.peek() == Some(b'\n'));
						continue;
					}
					Some(b'\n') => continue,
					Some(first @ b'0'..=b'7') => {
						let mut value = u32::from(first - b'0');
						for _ in 0..2 {
							let Some(digit) = self.peek().filter(|b| matches!(b, b'0'..=b'7')) else {
								break;
							};
							self.at += 1;
							value = value * 8 + u32::from(digit - b'0');
						}
						value as u8
					}
					Some(other) => other,
				},
				_ => b,
			};
			bytes.push(byte);
		}
		Object::Text(bytes.into())
	}

	/// 读一个完整的对象，认得「编号 代数 R」。
	pub fn object(&mut self) -> Object {
		let token = self.token();
		self.complete(token, true)
	}

	/// 把读到的记号补成完整的对象。内容流里没有引用，`references` 为假，不用往后多看两个记号。
	pub fn complete(&mut self, token: Token, references: bool) -> Object {
		self.nested(token, references, 0).unwrap_or(Object::Null)
	}

	/// 嵌套太深时为空。
	fn nested(&mut self, token: Token, references: bool, depth: u32) -> Option<Object> {
		if depth > 64 {
			return None;
		}
		Some(match token {
			Token::ArrayStart => {
				let mut array = Vec::new();
				loop {
					match self.token() {
						Token::ArrayEnd | Token::End => return Some(Object::Array(array.into())),
						Token::DictEnd => {}
						next => array.push(self.nested(next, references, depth + 1)?),
					}
				}
			}
			Token::DictStart => {
				let mut dict = HashMap::new();
				loop {
					let key = match self.token() {
						Token::DictEnd | Token::End => break,
						Token::Value(Object::Name(name)) => name,
						_ => continue,
					};
					let value = self.token();
					if matches!(value, Token::DictEnd) {
						break;
					}
					dict.insert(key.to_string(), self.nested(value, references, depth + 1)?);
				}
				Object::Dict(Dict(dict).into())
			}
			Token::Value(Object::Number(number)) if references => {
				let whole = |n: f64| (n >= 0.0 && n == n.floor() && n < f64::from(i32::MAX)).then_some(n as u32);
				let kept = self.at;
				if let Some(number) = whole(number)
					&& let Token::Value(Object::Number(generation)) = self.token()
					&& let Some(generation) = whole(generation)
					&& matches!(self.token(), Token::Word(b"R"))
				{
					return Some(Object::Reference(number, generation));
				}
				self.at = kept;
				Object::Number(number)
			}
			Token::Value(value) => value,
			Token::Word(b"true") => Object::Bool(true),
			Token::Word(b"false") => Object::Bool(false),
			Token::Word(_) | Token::ArrayEnd | Token::DictEnd | Token::End => Object::Null,
		})
	}
}

#[cfg(test)]
mod tests {
	use super::*;

	fn object(text: &[u8]) -> Object {
		Lexer::new(text, 0).object()
	}

	#[test]
	fn numbers_names_and_strings() {
		for (text, value) in [("12", 12.0), ("-.5", -0.5), ("+3.25", 3.25), ("--4", 4.0), ("6.", 6.0)] {
			assert!((object(text.as_bytes()).number().unwrap() - value).abs() < 1e-12, "{text}");
		}
		assert_eq!(object(b"/A#42c#zz").name(), Some("ABc#zz"));
		assert_eq!(object(b"<48 65 6C6C 6>").text(), Some(&b"Hell\x60"[..]));
		assert_eq!(object(b"(a(b)c\\)\\101\\n\\\r\nz\r\n)").text(), Some(&b"a(b)c)A\nz\n"[..]));
	}

	#[test]
	fn arrays_dictionaries_and_references() {
		let dict = object(b"<< /A [1 2 0 R 3] /B << /C true >> % note\n /D null >>");
		let dict = dict.dict().unwrap();
		let array = dict.get("A").array().unwrap();
		assert_eq!(array.len(), 3);
		assert!(matches!(array[1], Object::Reference(2, 0)));
		assert!(matches!(dict.get("B").dict().unwrap().get("C"), Object::Bool(true)));
		assert!(dict.get("D").is_null() && dict.get("E").is_null());
	}

	#[test]
	fn broken_data_ends() {
		assert!(object(&[b'['; 100]).is_null());
		assert_eq!(object(b") > } 7").number(), Some(7.0));
		assert_eq!(object(b"[1 2").array().unwrap().len(), 2);
		assert!(object(b"").is_null());
	}
}
