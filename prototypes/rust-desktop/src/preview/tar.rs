//! 只读 TAR 的目录，跳过每个成员的内容。规则与 WPF 版 `PreviewArchive.Tar.cs` 一致，读不懂的交给系统自带的工具。

use std::io::{Read, Seek, SeekFrom};

use super::{Entry, Reply, Status};

/// 目录里全部名称加起来最多多少个字符。
const MOST: usize = 28_000;
/// 长名称和扩展头最大多少字节。
const LARGEST: u64 = 65_536;

fn octal(field: &[u8]) -> Option<u64> {
	let field = field.trim_ascii_start();
	let digits = &field[..field.iter().position(|b| matches!(b, 0 | b' ')).unwrap_or(field.len())];
	digits.iter().try_fold(0u64, |value, &digit| if matches!(digit, b'0'..=b'7') { value.checked_mul(8)?.checked_add(u64::from(digit - b'0')) } else { None })
}

fn words(field: &[u8]) -> Option<String> {
	let end = field.iter().position(|&b| b == 0).unwrap_or(field.len());
	String::from_utf8(field[..end].to_vec()).ok()
}

/// 扩展头里写着的完整路径。每条是「长度 名称=值」。
fn path_of(data: &[u8]) -> Option<Option<String>> {
	let (mut rest, mut path) = (data, None);
	while !rest.is_empty() && rest[0] != 0 {
		let gap = rest.iter().position(|&b| b == b' ')?;
		let length: usize = std::str::from_utf8(&rest[..gap]).ok()?.parse().ok()?;
		let line = rest.get(gap + 1..length)?.strip_suffix(b"\n")?;
		if let Some(value) = line.strip_prefix(b"path=") {
			path = Some(String::from_utf8(value.to_vec()).ok()?);
		}
		rest = &rest[length..];
	}
	Some(path)
}

/// 列出内容。编码不明、特殊的变体和坏了的都为空。
pub fn list(mut file: impl Read + Seek, length: u64, expired: impl Fn() -> bool) -> Option<Reply> {
	let (mut entries, mut left, mut at) = (Vec::new(), MOST, 0u64);
	let mut longer: Option<String> = None;
	let mut partial = false;
	loop {
		let mut head = [0; 512];
		file.seek(SeekFrom::Start(at)).ok()?;
		file.read_exact(&mut head).ok()?;
		if expired() {
			return None;
		}
		if head.iter().all(|&b| b == 0) {
			break;
		}
		// 算校验和时，校验和自己那几个字节当作空格。
		let sum: u64 = head.iter().enumerate().map(|(i, &b)| if (148..156).contains(&i) { 32 } else { u64::from(b) }).sum();
		let size = octal(&head[124..136])?;
		let next = at + 512 + size.div_ceil(512) * 512;
		if octal(&head[148..156]) != Some(sum) || next > length {
			return None;
		}
		let kind = head[156];
		at = next;
		if matches!(kind, b'x' | b'g' | b'L' | b'K') {
			if size > LARGEST {
				return None;
			}
			let mut data = vec![0; size as usize];
			file.read_exact(&mut data).ok()?;
			match kind {
				b'x' => longer = path_of(&data)?.or(longer),
				b'L' => longer = Some(words(&data)?),
				_ => {}
			}
			continue;
		}
		let name = match longer.take() {
			Some(name) => name,
			None => {
				let (name, prefix) = (words(&head[..100])?, if head[257..].starts_with(b"ustar\0") { words(&head[345..500])? } else { String::new() });
				if prefix.is_empty() { name } else { format!("{prefix}/{name}") }
			}
		};
		let units = name.encode_utf16().count();
		if entries.len() == super::MOST_ROWS || left < units + 2 {
			partial = true;
			break;
		}
		left -= units + 2;
		if units == 0 || units > super::LONGEST_NAME {
			partial = true;
			continue;
		}
		let folder = kind == b'5' || name.ends_with('/');
		entries.push(Entry { name: name.replace(['\r', '\n'], " "), folder, size: None });
	}
	Some(Reply { status: if partial { Status::Partial } else { Status::Complete }, ..Reply::entries(super::Kind::Archive, entries) })
}

#[cfg(test)]
pub mod tests {
	use std::io::Cursor;

	use super::*;

	/// 拼一个成员。
	fn member(name: &[u8], kind: u8, data: &[u8]) -> Vec<u8> {
		let mut head = [0u8; 512];
		head[..name.len()].copy_from_slice(name);
		head[124..135].copy_from_slice(format!("{:011o}", data.len()).as_bytes());
		head[156] = kind;
		head[257..263].copy_from_slice(b"ustar\0");
		head[148..156].fill(b' ');
		let sum: u32 = head.iter().map(|&b| u32::from(b)).sum();
		head[148..155].copy_from_slice(format!("{sum:06o}\0").as_bytes());
		let mut out = head.to_vec();
		out.extend(data);
		out.resize(out.len().div_ceil(512) * 512, 0);
		out
	}

	pub fn sample() -> Vec<u8> {
		let long = format!("很长的名称{}.txt", "啊".repeat(60));
		let mut extended = Vec::new();
		let body = " path=扩展😀.txt\n";
		extended.extend(format!("{}{body}", body.len() + 2).as_bytes());
		[
			member("资料/".as_bytes(), b'5', b""),
			member("资料/甲.txt".as_bytes(), b'0', b"123"),
			member(b"././@LongLink", b'L', format!("{long}\0").as_bytes()),
			member(b"short", b'0', b""),
			member(b"head", b'x', &extended),
			member(b"other", b'0', &[7; 600]),
			vec![0; 1024],
		]
		.concat()
	}

	fn listed(data: &[u8]) -> Option<Reply> {
		list(Cursor::new(data), data.len() as u64, || false)
	}

	#[test]
	fn members_are_listed_with_their_full_names() {
		let reply = listed(&sample()).unwrap();
		let names: Vec<(&str, bool)> = reply.entries.iter().map(|e| (e.name.as_str(), e.folder)).collect();
		assert_eq!(names[..2], [("资料/", true), ("资料/甲.txt", false)]);
		assert!(names[2].0.starts_with("很长的名称") && names[2].0.ends_with(".txt") && names[3] == ("扩展😀.txt", false) && names.len() == 4);
	}

	#[test]
	fn anything_unusual_is_left_to_the_system() {
		let mut data = sample();
		data[0] ^= 1;
		assert!(listed(&data).is_none());
		assert!(listed(&sample()[..700]).is_none());
		assert!(listed(&[member(&[0xD7, 0xCA], b'0', b""), vec![0; 1024]].concat()).is_none());
	}
}
