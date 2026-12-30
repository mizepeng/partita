//! 按名称或拼音匹配：名称里的汉字可以用全拼、首字母或者全拼的前几个字母代替，并且可以混着输。规则与 WPF 版 `Core/PinyinMatcher.cs` 一致。
//!
//! 拼音表取自 Unicode 汉字数据库 Unihan 18.0，© 2026 Unicode, Inc.，按 Unicode License v3 使用：<https://www.unicode.org/license.txt>。

use std::sync::LazyLock;

/// 和 WPF 版共用一份。
const SOURCE: &str = include_str!("../../../src/MyDesktop/Assets/pinyin.txt");

/// 第一次匹配时才建，约 100 KB。
static TABLE: LazyLock<Table> = LazyLock::new(Table::new);

struct Table {
	syllables: Vec<&'static str>,
	/// 每个字的每个读音一项，按字排好，后一项是第几个音节。表里的字都在基本区。
	readings: Vec<(u16, u16)>,
}

impl Table {
	fn new() -> Self {
		let (mut syllables, mut readings) = (Vec::new(), Vec::with_capacity(24_000));
		for (syllable, letters) in SOURCE.lines().filter(|l| !l.starts_with('#')).filter_map(|l| l.split_once(' ')) {
			let index = syllables.len() as u16;
			readings.extend(letters.chars().filter_map(|c| Some((u16::try_from(u32::from(c)).ok()?, index))));
			syllables.push(syllable);
		}
		readings.sort_unstable();
		Self { syllables, readings }
	}

	fn of(&self, letter: char) -> impl Iterator<Item = &'static str> {
		let code = u16::try_from(u32::from(letter)).unwrap_or(0);
		let start = self.readings.partition_point(|r| r.0 < code);
		self.readings[start..].iter().take_while(move |r| r.0 == code).map(|r| self.syllables[usize::from(r.1)])
	}
}

/// 单元测试用：这个字的一种读音，不是汉字的没有。
#[cfg(test)]
pub fn first(letter: char) -> Option<&'static str> {
	TABLE.of(letter).next()
}

/// 去掉空白并转成小写，作为 [`rank`] 的输入。
pub fn query(text: &str) -> String {
	text.chars().filter(|c| !c.is_whitespace()).collect::<String>().to_lowercase()
}

/// 匹配的程度，越小越靠前，不匹配时为空：0 名称以输入开头，1 名称包含输入，2 从名称开头按拼音匹配，3 从名称中间按拼音匹配。
pub fn rank(name: &str, query: &str) -> Option<u8> {
	if query.is_empty() {
		return None;
	}
	let name = name.to_lowercase();
	if let Some(at) = name.find(query) {
		return Some(u8::from(at > 0));
	}
	let (text, query): (Vec<char>, Vec<char>) = (name.chars().collect(), query.chars().collect());
	let mut search = Search { failed: vec![false; (text.len() + 1) * (query.len() + 1)], text: &text, query: &query };
	(0..text.len()).find(|&start| search.matches(start, 0)).map(|start| if start == 0 { 2 } else { 3 })
}

struct Search<'a> {
	text: &'a [char],
	query: &'a [char],
	/// 从名称的第几个字、输入的第几个字母起已经试过，匹配不上。
	failed: Vec<bool>,
}

impl Search<'_> {
	/// 从名称第 `at` 个字、输入第 `typed` 个字母起，能不能把剩下的输入匹配完。名称可以有剩余。
	fn matches(&mut self, at: usize, typed: usize) -> bool {
		if typed == self.query.len() {
			return true;
		}
		let Some(&letter) = self.text.get(at) else {
			return false;
		};
		let place = at * (self.query.len() + 1) + typed;
		if self.failed[place] {
			return false;
		}
		let found = (letter == self.query[typed] && self.matches(at + 1, typed + 1))
			|| TABLE.of(letter).any(|syllable| {
				// 全拼的前几个字母都可以代表这个字，先试最长的。
				let most = syllable.chars().zip(&self.query[typed..]).take_while(|&(sound, &key)| sound == key || (sound == 'v' && key == 'u')).count();
				(1..=most).rev().any(|n| self.matches(at + 1, typed + n))
			})
			// 名称里的空格、标点可以跳过。
			|| (!letter.is_alphanumeric() && self.matches(at + 1, typed));
		self.failed[place] = !found;
		found
	}
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn names_come_before_sounds() {
		let of = |name: &str, typed: &str| rank(name, &query(typed));
		assert_eq!([of("Report.txt", "rep"), of("My Report", "REPORT"), of("记事本", "jsb"), of("我的记事本", "jsb")], [Some(0), Some(1), Some(2), Some(3)]);
		assert_eq!([of("记事本", "xyz"), of("记事本", ""), of("", "a")], [None; 3]);
	}

	#[test]
	fn sounds_can_be_shortened_and_mixed() {
		let hits = |name: &str, typed: &str| rank(name, &query(typed)).is_some();
		assert!(["jishiben", "jishib", "记事b", "jshb", "ji shi ben"].iter().all(|t| hits("记事本", t)));
		assert!(hits("旅行 vlog", "lxvlog") && hits("绿", "lv") && hits("绿", "lu"));
		// 多音字每个读音都算。
		assert!(hits("重庆", "cq") && hits("重庆", "zhongq"));
		assert!(!hits("记事本", "jishibenn"));
	}
}
