//! 和内置的 Everything 1.4.1 说话：`WM_COPYDATA` 里的 QUERY2W 请求和回复。规则与 WPF 版 `EverythingSearch` 一致。

use crate::search::{Found, abbreviation};

/// `WM_COPYDATA` 里查询的编号。
pub const QUERY: usize = 18;
/// 一次最多要多少个结果。
pub const LIMIT: u32 = 32;
/// 首字母另外查一次，从上面的名额里分出来。
pub const EXTRA: u32 = 8;
const MOST: usize = 1024 * 1024;
const FULL_NAME: u32 = 4;
const MODIFIED: u32 = 64;
const HEADER: usize = 20;
const ITEM: usize = 8;

/// 按名称搜文件的表达式，输入已经检查过没有引号。
pub fn literal(text: &str) -> String {
	format!("file:\"{text}\"")
}

/// 普通的查询找不到首字母，对快捷方式和程序用正则另外查一次。输入只有英文字母，不会变成别的表达式。
pub fn programs(text: &str) -> String {
	debug_assert!(abbreviation(text));
	let letter = |c: char| format!("[{}{}]", c.to_ascii_uppercase(), c.to_ascii_lowercase());
	let mut letters = text.chars();
	let mut pattern = format!("(?-i)(?:^|[^A-Za-z0-9]){}", letters.next().map(letter).unwrap_or_default());
	for c in letters {
		pattern += &format!("(?:[A-Za-z0-9]*[^A-Za-z0-9]+{}|[a-z0-9]*{})", letter(c), c.to_ascii_uppercase());
	}
	format!("file: ext:lnk;exe regex:\"{pattern}\"")
}

/// 七个 32 位数再加上表达式。窗口句柄只用得到低 32 位。
pub fn request(expression: &str, receiver: isize, id: u32, limit: u32) -> Vec<u8> {
	let head = [receiver as u32, id, 0, 0, limit, FULL_NAME | MODIFIED, 1];
	let mut out: Vec<u8> = head.iter().flat_map(|v| v.to_le_bytes()).collect();
	out.extend(expression.encode_utf16().chain([0]).flat_map(u16::to_le_bytes));
	out
}

/// 回复里的文件，和是不是还有没列出来的。格式不对时为空。
pub fn reply(data: &[u8]) -> Option<(Vec<Found>, bool)> {
	let read = |at: usize| Some(u32::from_le_bytes(data.get(at..at + 4)?.try_into().ok()?));
	if data.len() > MOST {
		return None;
	}
	let (total, count, first, fields) = (read(0)?, read(4)?, read(8)?, read(12)?);
	let table = HEADER + count as usize * ITEM;
	if count > LIMIT || total < count || first != 0 || ![FULL_NAME, FULL_NAME | MODIFIED].contains(&fields) || data.len() < table {
		return None;
	}
	let mut found = Vec::new();
	for row in (HEADER..table).step_by(ITEM) {
		// 前两位是文件夹和磁盘。
		if read(row)? & 3 != 0 {
			continue;
		}
		let at = read(row + 4)? as usize;
		let length = read(at).filter(|&l| at >= table && (1..=32_767).contains(&l))? as usize;
		let end = at + 4 + 2 * length;
		let text: Vec<u16> = data.get(at + 4..end)?.as_chunks().0.iter().map(|c| u16::from_le_bytes(*c)).collect();
		if data.get(end..end + 2)? != [0, 0] {
			return None;
		}
		let modified = if fields & MODIFIED != 0 { Some(u64::from_le_bytes(data.get(end + 2..end + 10)?.try_into().ok()?)) } else { None };
		found.push(Found { path: String::from_utf16(&text).ok()?, modified: modified.filter(|&m| m > 0 && m < 1 << 62) });
	}
	Some((found, total > count))
}

/// 照格式写一份回复，自动检查里代替真的 Everything。每项是路径、修改时间和是不是文件夹。
pub fn reply_with(found: &[(&str, u64, u32)], total: u32) -> Vec<u8> {
	let mut out: Vec<u8> = [total, found.len() as u32, 0, FULL_NAME | MODIFIED, 0].iter().flat_map(|v| v.to_le_bytes()).collect();
	let mut at = HEADER + found.len() * ITEM;
	let mut tail = Vec::new();
	for &(path, modified, flags) in found {
		out.extend(flags.to_le_bytes());
		out.extend((at as u32).to_le_bytes());
		let text: Vec<u16> = path.encode_utf16().collect();
		let before = tail.len();
		tail.extend((text.len() as u32).to_le_bytes());
		tail.extend(text.iter().chain(&[0]).flat_map(|c| c.to_le_bytes()));
		tail.extend(modified.to_le_bytes());
		at += tail.len() - before;
	}
	out.extend(tail);
	out
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn requests_have_seven_numbers_first() {
		let packet = request("file:\"甲\"", 0x1_2345_6789, 7, 24);
		let numbers: Vec<u32> = packet[..28].as_chunks().0.iter().map(|c| u32::from_le_bytes(*c)).collect();
		assert_eq!(numbers, [0x2345_6789, 7, 0, 0, 24, 68, 1]);
		assert_eq!(packet.len(), 28 + 2 * 9);
		assert_eq!(packet[packet.len() - 2..], [0, 0]);
	}

	#[test]
	fn replies_round_trip() {
		let data = reply_with(&[(r"C:\资料\甲.txt", 133_000_000_000_000_000, 0), (r"C:\资料", 1, 1), (r"D:\乙", 0, 0)], 9);
		let (found, more) = reply(&data).unwrap();
		assert_eq!(found, [Found { path: r"C:\资料\甲.txt".into(), modified: Some(133_000_000_000_000_000) }, Found { path: r"D:\乙".into(), modified: None }]);
		assert!(more);
		assert!(!reply(&reply_with(&[(r"D:\乙", 5, 0)], 1)).unwrap().1);
	}

	#[test]
	fn broken_replies_are_refused() {
		let good = reply_with(&[(r"C:\甲", 5, 0)], 1);
		for length in 0..good.len() {
			assert_eq!(reply(&good[..length]), None, "{length}");
		}
		for (at, value) in [(4, 33u32), (0, 0), (8, 1), (12, 5), (24, 4), (24, u32::MAX), (28, 0), (28, 40_000)] {
			let mut bad = good.clone();
			bad[at..at + 4].copy_from_slice(&value.to_le_bytes());
			assert_eq!(reply(&bad), None, "{at} {value}");
		}
	}

	#[test]
	fn initials_become_a_pattern() {
		assert_eq!(programs("vs"), "file: ext:lnk;exe regex:\"(?-i)(?:^|[^A-Za-z0-9])[Vv](?:[A-Za-z0-9]*[^A-Za-z0-9]+[Ss]|[a-z0-9]*S)\"");
		assert_eq!(literal("a b"), "file:\"a b\"");
	}
}
