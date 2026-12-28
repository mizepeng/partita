//! 只读 ZIP 的目录和里面的个别部件，不解压到磁盘。分卷和 ZIP64 不读。

use std::io::{Error, ErrorKind, Read, Result, Seek, SeekFrom};

use super::inflate::{self, Fault};

/// 最多有这么多个部件，目录最大这么多字节，超过的当作太大。
const MOST: usize = 12_000;
const LARGEST: u32 = 4 << 20;

pub struct Part {
	pub name: String,
	/// 解压以后写着多长。
	pub size: u32,
	packed: u32,
	method: u16,
	flags: u16,
	check: u32,
	/// 部件的头在文件里的位置。
	at: u32,
}

impl Part {
	pub fn folder(&self) -> bool {
		self.name.ends_with(['/', '\\'])
	}
}

pub struct Zip<R> {
	file: R,
	pub parts: Vec<Part>,
}

fn broken() -> Error {
	ErrorKind::InvalidData.into()
}

fn word(data: &[u8], at: usize) -> u16 {
	u16::from_le_bytes([data[at], data[at + 1]])
}

fn long(data: &[u8], at: usize) -> u32 {
	u32::from_le_bytes([data[at], data[at + 1], data[at + 2], data[at + 3]])
}

impl<R: Read + Seek> Zip<R> {
	/// 目录太大时为空。先核对每一条记录，不信声明的条数。
	pub fn open(mut file: R, length: u64) -> Result<Option<Self>> {
		let tail = length.min(65_557);
		let mut end = vec![0; tail as usize];
		file.seek(SeekFrom::Start(length - tail))?;
		file.read_exact(&mut end)?;
		let found = (0..(end.len() + 1).saturating_sub(22)).rev().find(|&i| long(&end, i) == 0x0605_4B50 && usize::from(word(&end, i + 20)) == end.len() - i - 22);
		let last = &end[found.ok_or_else(broken)?..];
		let (count, size, at) = (usize::from(word(last, 10)), long(last, 12), long(last, 16));
		if long(last, 4) != 0 || count != usize::from(word(last, 8)) || count > MOST || size > LARGEST || u64::from(at) + u64::from(size) != length - last.len() as u64 {
			return Ok(None);
		}
		let mut index = vec![0; size as usize];
		file.seek(SeekFrom::Start(u64::from(at)))?;
		file.read_exact(&mut index)?;
		let mut parts = Vec::with_capacity(count);
		let mut rest = &index[..];
		for _ in 0..count {
			if rest.len() < 46 || long(rest, 0) != 0x0201_4B50 {
				return Err(broken());
			}
			let (name, extra, note) = (usize::from(word(rest, 28)), usize::from(word(rest, 30)), usize::from(word(rest, 32)));
			if rest.len() < 46 + name + extra + note {
				return Err(broken());
			}
			let flags = word(rest, 8);
			parts.push(Part {
				name: read_name(&rest[46..46 + name]),
				size: long(rest, 24),
				packed: long(rest, 20),
				method: word(rest, 10),
				flags,
				check: long(rest, 16),
				at: long(rest, 42),
			});
			rest = &rest[46 + name + extra + note..];
		}
		Ok(rest.is_empty().then_some(Self { file, parts }))
	}

	pub fn find(&self, name: &str) -> Option<&Part> {
		self.parts.iter().find(|p| p.name == name)
	}

	/// 解出一个部件，最长 `limit` 字节。写着的长度不对、校验和不对都当作坏了。
	pub fn read(&mut self, name: &str, limit: usize) -> Result<Vec<u8>> {
		let part = self.parts.iter().find(|p| p.name == name).ok_or_else(broken)?;
		// 加了密的读不了。
		if part.flags & 1 != 0 || part.size as usize > limit || part.packed as usize > limit + 1024 {
			return Err(broken());
		}
		let mut head = [0; 30];
		self.file.seek(SeekFrom::Start(u64::from(part.at)))?;
		self.file.read_exact(&mut head)?;
		if long(&head, 0) != 0x0403_4B50 {
			return Err(broken());
		}
		self.file.seek(SeekFrom::Current(i64::from(word(&head, 26)) + i64::from(word(&head, 28))))?;
		let mut packed = vec![0; part.packed as usize];
		self.file.read_exact(&mut packed)?;
		let data = match part.method {
			0 => packed,
			8 => {
				let mut out = Vec::with_capacity(part.size as usize);
				inflate::inflate(&packed, &mut out, part.size as usize).map_err(|_: Fault| broken())?;
				out
			}
			_ => return Err(broken()),
		};
		if data.len() == part.size as usize && inflate::crc(&data) == part.check { Ok(data) } else { Err(broken()) }
	}
}

/// 名称按 UTF-8 读，读不通的多半是中文版 Windows 压的，按 GB18030 读。
fn read_name(bytes: &[u8]) -> String {
	let text = std::str::from_utf8(bytes).map(str::to_owned).ok().or_else(|| super::decode::gb18030(bytes));
	text.unwrap_or_else(|| String::from_utf8_lossy(bytes).into_owned())
}

#[cfg(test)]
pub mod tests {
	use std::io::Cursor;

	use super::*;

	/// 拼一个不压缩的包，给别的检查用。
	pub fn pack(parts: &[(&str, &[u8])]) -> Vec<u8> {
		let (mut out, mut index) = (Vec::new(), Vec::new());
		for (name, data) in parts {
			let at = out.len() as u32;
			let facts = [&inflate::crc(data).to_le_bytes()[..], &(data.len() as u32).to_le_bytes(), &(data.len() as u32).to_le_bytes(), &(name.len() as u16).to_le_bytes(), &[0, 0]].concat();
			out.extend([&b"PK\x03\x04\x14\0\0\0\0\0\0\0\0\0"[..], &facts, name.as_bytes(), data].concat());
			index.extend([&b"PK\x01\x02\x14\0\x14\0\0\0\0\0\0\0\0\0"[..], &facts, &[0; 10], &at.to_le_bytes(), name.as_bytes()].concat());
		}
		let count = (parts.len() as u16).to_le_bytes();
		let (at, size) = (out.len() as u32, index.len() as u32);
		out.extend([&index[..], b"PK\x05\x06\0\0\0\0", &count, &count, &size.to_le_bytes(), &at.to_le_bytes(), &[0, 0]].concat());
		out
	}

	fn open(data: &[u8]) -> Result<Option<Zip<Cursor<&[u8]>>>> {
		Zip::open(Cursor::new(data), data.len() as u64)
	}

	#[test]
	fn parts_are_listed_and_read() {
		let data = pack(&[("资料/", b""), ("资料/说明.txt", "你好".as_bytes())]);
		let mut zip = open(&data).unwrap().unwrap();
		assert_eq!(zip.parts.iter().map(|p| (p.name.as_str(), p.size, p.folder())).collect::<Vec<_>>(), [("资料/", 0, true), ("资料/说明.txt", 6, false)]);
		assert_eq!(zip.read("资料/说明.txt", 100).unwrap(), "你好".as_bytes());
		assert!(zip.read("资料/说明.txt", 5).is_err() && zip.read("没有", 100).is_err());
	}

	#[test]
	fn damaged_packages_are_refused() {
		let mut data = pack(&[("甲", b"123")]);
		assert!(open(&data[..data.len() - 1]).is_err());
		// 多写了一条，核对不上。
		let end = data.len() - 14;
		(data[end], data[end + 2]) = (2, 2);
		assert!(open(&data).is_err());
		(data[end], data[end + 2]) = (0, 0);
		assert!(open(&data).unwrap().is_none());
		assert!(open(b"").is_err());
	}

	#[test]
	fn wrong_contents_are_noticed() {
		let mut data = pack(&[("a", b"123")]);
		let at = data.windows(3).position(|w| w == b"123").unwrap();
		data[at] = b'9';
		assert!(open(&data).unwrap().unwrap().read("a", 10).is_err());
	}

	#[test]
	fn old_chinese_names_are_read() {
		assert_eq!(read_name(&[0xD7, 0xCA, 0xC1, 0xCF]), "资料");
		assert_eq!(read_name("资料".as_bytes()), "资料");
	}
}
