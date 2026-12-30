//! 文本框里的编辑：光标、选择、输入、删除和撤销。只管文字，光标画在哪里由外面算。

/// 文字和光标，位置都按 UTF-16 算，和 DirectWrite 一致。
#[derive(Clone, Debug, Default)]
pub struct Editor {
	text: Vec<u16>,
	caret: usize,
	/// 选择从哪里开始，和光标一样就是没有选中。
	anchor: usize,
	/// 能换行。
	pub multiline: bool,
	/// 最多多少个 UTF-16 单元，0 是不限。
	pub limit: usize,
	undo: Vec<Step>,
	redo: Vec<Step>,
	/// 接着打字时并进上一步，一次撤销一段。
	typing: bool,
}

#[derive(Clone, Debug)]
struct Step {
	text: Vec<u16>,
	caret: usize,
	anchor: usize,
}

/// 最多能撤销多少步。
const DEPTH: usize = 100;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Go {
	Left,
	Right,
	WordLeft,
	WordRight,
	Start,
	End,
}

/// 不能单独停在它前面的：代理对的后一半、变体选择符、零宽连接符和组合符号。
pub fn joined(before: Option<u16>, at: u16) -> bool {
	matches!(at, 0xDC00..=0xDFFF | 0xFE00..=0xFE0F | 0x200D | 0x0300..=0x036F | 0x20D0..=0x20FF) || before == Some(0x200D)
}

/// 按词跳时分成几类：空白、标点、其他。
pub fn sort(unit: u16) -> u8 {
	match char::from_u32(unit.into()) {
		Some(c) if c.is_whitespace() => 0,
		Some(c) if !c.is_alphanumeric() && c != '_' => 1,
		_ => 2,
	}
}

impl Editor {
	pub fn new(text: &str, multiline: bool, limit: usize) -> Self {
		let text: Vec<u16> = text.encode_utf16().collect();
		Self { caret: text.len(), anchor: text.len(), text, multiline, limit, ..Default::default() }
	}

	pub fn text(&self) -> String {
		String::from_utf16_lossy(&self.text)
	}

	pub fn units(&self) -> usize {
		self.text.len()
	}

	pub fn caret(&self) -> usize {
		self.caret
	}

	/// 选中的一段，没有选中时首尾相同。
	pub fn selection(&self) -> (usize, usize) {
		(self.caret.min(self.anchor), self.caret.max(self.anchor))
	}

	pub fn selected(&self) -> String {
		let (from, to) = self.selection();
		String::from_utf16_lossy(&self.text[from..to])
	}

	/// 外面换了内容。和现在的一样就不动光标。
	pub fn replace(&mut self, text: &str) {
		if self.text() == text {
			return;
		}
		*self = Self::new(text, self.multiline, self.limit);
	}

	fn remember(&mut self, typing: bool) {
		if !(typing && self.typing) {
			self.undo.push(Step { text: self.text.clone(), caret: self.caret, anchor: self.anchor });
			if self.undo.len() > DEPTH {
				self.undo.remove(0);
			}
		}
		self.redo.clear();
		self.typing = typing;
	}

	/// 换掉选中的一段。返回有没有变。
	pub fn insert(&mut self, text: &str, typing: bool) -> bool {
		let clean: String = text
			.replace("\r\n", "\n")
			.chars()
			.map(|c| if c == '\r' { '\n' } else { c })
			.filter(|c| if *c == '\n' { self.multiline } else { !c.is_control() || *c == '\t' && self.multiline })
			.collect();
		let mut units: Vec<u16> = clean.encode_utf16().collect();
		let (from, to) = self.selection();
		if self.limit > 0 {
			units.truncate(self.limit.saturating_sub(self.text.len() - (to - from)));
			// 不要留下半个字。
			if units.last().is_some_and(|u| (0xD800..0xDC00).contains(u)) {
				units.pop();
			}
		}
		if units.is_empty() && from == to {
			return false;
		}
		self.remember(typing && from == to);
		let end = from + units.len();
		self.text.splice(from..to, units);
		(self.caret, self.anchor) = (end, end);
		true
	}

	/// 往 `go` 的方向删，有选中的就只删选中的。
	pub fn erase(&mut self, go: Go) -> bool {
		if self.caret == self.anchor {
			let to = self.reach(go);
			if to == self.caret {
				return false;
			}
			self.remember(false);
			self.anchor = to;
		} else {
			self.remember(false);
		}
		let (from, to) = self.selection();
		self.text.drain(from..to);
		(self.caret, self.anchor) = (from, from);
		true
	}

	fn reach(&self, go: Go) -> usize {
		let text = &self.text;
		let left = |mut at: usize| {
			while at > 0 {
				at -= 1;
				if !joined(at.checked_sub(1).map(|b| text[b]), text[at]) {
					break;
				}
			}
			at
		};
		let right = |mut at: usize| {
			while at < text.len() {
				at += 1;
				if at == text.len() || !joined(Some(text[at - 1]), text[at]) {
					break;
				}
			}
			at
		};
		match go {
			Go::Left => left(self.caret),
			Go::Right => right(self.caret),
			Go::WordLeft => {
				let mut at = self.caret;
				while at > 0 && sort(text[at - 1]) == 0 {
					at = left(at);
				}
				let kind = at.checked_sub(1).map(|b| sort(text[b]));
				while at > 0 && Some(sort(text[at - 1])) == kind {
					at = left(at);
				}
				at
			}
			Go::WordRight => {
				let mut at = self.caret;
				let kind = text.get(at).map(|u| sort(*u));
				while at < text.len() && Some(sort(text[at])) == kind {
					at = right(at);
				}
				while at < text.len() && sort(text[at]) == 0 {
					at = right(at);
				}
				at
			}
			Go::Start => 0,
			Go::End => text.len(),
		}
	}

	/// 移动光标，`extend` 是同时扩大选择。
	pub fn go(&mut self, go: Go, extend: bool) {
		let (from, to) = self.selection();
		let at = match go {
			// 有选中的时，左右键只是停到这一段的两头。
			Go::Left if from != to && !extend => from,
			Go::Right if from != to && !extend => to,
			_ => self.reach(go),
		};
		self.put(at, extend);
	}

	/// 光标放到第几个单元前面。
	pub fn put(&mut self, at: usize, extend: bool) {
		self.caret = at.min(self.text.len());
		if !extend {
			self.anchor = self.caret;
		}
		self.typing = false;
	}

	pub fn select_all(&mut self) {
		(self.anchor, self.caret) = (0, self.text.len());
		self.typing = false;
	}

	/// 选中这个位置上的一个词。
	pub fn select_word(&mut self, at: usize) {
		let at = at.min(self.text.len());
		let kind = self.text.get(at).or(self.text.last()).map(|u| sort(*u));
		let same = |i: usize| self.text.get(i).map(|u| sort(*u)) == kind;
		let mut from = at;
		while from > 0 && same(from - 1) {
			from -= 1;
		}
		let mut to = at;
		while to < self.text.len() && same(to) {
			to += 1;
		}
		(self.anchor, self.caret) = (from, to);
		self.typing = false;
	}

	/// 撤销，`again` 是重做。
	pub fn undo(&mut self, again: bool) -> bool {
		let now = Step { text: self.text.clone(), caret: self.caret, anchor: self.anchor };
		let (from, to) = if again { (&mut self.redo, &mut self.undo) } else { (&mut self.undo, &mut self.redo) };
		let Some(step) = from.pop() else {
			return false;
		};
		to.push(now);
		(self.text, self.caret, self.anchor) = (step.text, step.caret, step.anchor);
		self.typing = false;
		true
	}
}

#[cfg(test)]
mod tests {
	use super::*;

	fn typed(text: &str) -> Editor {
		let mut e = Editor::new("", false, 0);
		for c in text.chars() {
			e.insert(&c.to_string(), true);
		}
		e
	}

	#[test]
	fn typing_undoes_as_one_step() {
		let mut e = typed("你好 abc");
		assert_eq!((e.text().as_str(), e.caret()), ("你好 abc", 6));
		assert!(e.undo(false));
		assert_eq!(e.text(), "");
		assert!(e.undo(true));
		assert_eq!(e.text(), "你好 abc");
		assert!(!e.undo(true));
	}

	#[test]
	fn selection_is_replaced() {
		let mut e = typed("一二三四");
		e.go(Go::Left, true);
		e.go(Go::Left, true);
		assert_eq!(e.selected(), "三四");
		e.insert("五", true);
		assert_eq!((e.text().as_str(), e.caret()), ("一二五", 3));
		e.undo(false);
		assert_eq!((e.text().as_str(), e.selected().as_str()), ("一二三四", "三四"));
	}

	#[test]
	fn arrows_leave_a_selection_at_its_ends() {
		let mut e = typed("abcd");
		e.select_all();
		e.go(Go::Left, false);
		assert_eq!(e.caret(), 0);
		e.select_all();
		e.go(Go::Right, false);
		assert_eq!(e.caret(), 4);
	}

	#[test]
	fn emoji_moves_and_erases_whole() {
		let mut e = typed("a👨‍👩‍👧b");
		e.go(Go::Left, false);
		e.erase(Go::Left);
		assert_eq!(e.text(), "ab");
		let mut e = typed("字❤️");
		e.go(Go::Left, false);
		assert_eq!(e.caret(), 1);
	}

	#[test]
	fn words_jump_and_erase() {
		let mut e = typed("*.txt; *.docx");
		e.go(Go::WordLeft, false);
		assert_eq!(e.caret(), 9);
		e.erase(Go::WordLeft);
		assert_eq!(e.text(), "*.txt; docx");
		e.go(Go::Start, false);
		e.go(Go::WordRight, false);
		assert_eq!(e.caret(), 2);
		e.go(Go::WordRight, false);
		assert_eq!(e.caret(), 5);
		e.erase(Go::WordRight);
		assert_eq!(e.text(), "*.txtdocx");
	}

	#[test]
	fn double_click_takes_a_word() {
		let mut e = typed("报告 v2.docx");
		e.select_word(4);
		assert_eq!(e.selected(), "v2");
		e.select_word(99);
		assert_eq!(e.selected(), "docx");
	}

	#[test]
	fn single_line_drops_breaks_and_keeps_the_limit() {
		let mut e = Editor::new("", false, 5);
		e.insert("ab\r\ncd\nefg", false);
		assert_eq!(e.text(), "abcde");
		assert!(!e.insert("x", true));
		let mut e = Editor::new("abcd", false, 5);
		e.insert("😀", true);
		assert_eq!(e.text(), "abcd");
		let mut e = Editor::new("", true, 0);
		e.insert("a\r\nb\rc", false);
		assert_eq!(e.text(), "a\nb\nc");
	}

	#[test]
	fn same_text_from_outside_keeps_the_caret() {
		let mut e = typed("abc");
		e.go(Go::Start, false);
		e.replace("abc");
		assert_eq!(e.caret(), 0);
		e.replace("xyz");
		assert_eq!(e.caret(), 3);
	}
}
