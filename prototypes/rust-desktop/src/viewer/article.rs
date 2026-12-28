//! 把 Markdown 拆成一段一段的，只认常用的几种写法。规则与 WPF 版 `Views/FilePreviewWindow.Reading.cs` 一致：
//! 不打开链接、远程图片和引用的别的文件，只显示描述它们的文字。Word 文档解码出来也是这个样子。

use crate::preview::Figure;

/// 最多排多少段，更多的不显示。
const MOST_BLOCKS: usize = 550;
/// 最多多少处加粗、行内代码和链接，更多的照原样显示。
const MOST_MARKS: usize = 1000;
/// 表格最多多少列。
const MOST_COLUMNS: usize = 12;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Style {
	Bold,
	Italic,
	Code,
	Link,
}

/// 一段带样子的文字，位置按 UTF-16 算。
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Rich {
	pub text: String,
	pub marks: Vec<(u32, u32, Style)>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Block {
	/// 前一项是几级标题。
	Heading(usize, Rich),
	Prose(Rich),
	Item(Rich),
	Quote(Rich),
	Code(String),
	/// 第一行是表头。
	Table(Vec<Vec<Rich>>),
	Rule,
	/// 第几张插图。
	Figure(usize),
}

/// `plain` 是纯文本里的 Markdown，标题也可以用下一行的等号或者减号画出来。后一项是没有排完。
pub fn parse(text: &str, figures: &[Figure], plain: bool) -> (Vec<Block>, bool) {
	let lines: Vec<&str> = text.split('\n').collect();
	let mut blocks = Vec::new();
	let mut left = MOST_MARKS;
	let mut fence: Option<(&str, String)> = None;
	// 上一段是表格，这一行可以接着它。
	let mut table = false;
	let mut count = 0;
	let mut at = 0;
	while at < lines.len() {
		let here = at;
		at += 1;
		if let Some(figure) = figures.iter().position(|f| f.line == here) {
			blocks.push(Block::Figure(figure));
			continue;
		}
		let mut line = lines[here].trim();
		if let Some((mark, code)) = &mut fence {
			let ends = line.starts_with(*mark);
			if !ends {
				code.push_str(lines[here].trim_end_matches('\r'));
				code.push('\n');
			}
			if ends || at == lines.len() {
				let (_, code) = fence.take().expect("刚看过有");
				blocks.push(Block::Code(code.trim_end().to_owned()));
			}
			continue;
		}
		if line.is_empty() {
			table = false;
			continue;
		}
		count += 1;
		if count > MOST_BLOCKS {
			return (blocks, true);
		}
		if let Some(mark) = ["```", "~~~"].into_iter().find(|m| line.starts_with(m)) {
			fence = Some((mark, String::new()));
			continue;
		}
		let mut underlined = 0;
		if plain
			&& !line.starts_with(['#', '|'])
			&& let Some(below) = lines.get(at).map(|l| l.trim()).filter(|l| l.len() >= 2)
		{
			underlined = if below.bytes().all(|b| b == b'=') { 1 } else if below.bytes().all(|b| b == b'-') { 2 } else { 0 };
			at += usize::from(underlined > 0);
		}
		if let Some((depth, title)) = if underlined > 0 { Some((underlined, line)) } else { heading(line) } {
			table = false;
			blocks.push(Block::Heading(depth, rich(title, &mut left)));
		} else if line.starts_with('>') {
			table = false;
			blocks.push(Block::Quote(rich(line.trim_start_matches(['>', ' ']), &mut left)));
		} else if line.len() > 2 && line.starts_with('|') && line.ends_with('|') {
			if line.bytes().all(|b| matches!(b, b'-' | b'|' | b':' | b' ')) {
				continue;
			}
			let row = line[1..line.len() - 1].split('|').take(MOST_COLUMNS).map(|cell| rich(cell.trim(), &mut left)).collect();
			match blocks.last_mut() {
				Some(Block::Table(rows)) if table => rows.push(row),
				_ => blocks.push(Block::Table(vec![row])),
			}
			table = true;
		} else if matches!(line, "---" | "***" | "___") {
			table = false;
			blocks.push(Block::Rule);
		} else {
			table = false;
			let marker = marker(line);
			if marker == 0 {
				blocks.push(Block::Prose(rich(line, &mut left)));
				continue;
			}
			let numbered = line.starts_with(|c: char| c.is_ascii_digit());
			let (bullet, rest) = line.split_at(marker);
			line = rest;
			let head = match line.get(..3) {
				Some("[x]" | "[X]") => {
					line = &line[3..];
					"☑\u{FE0E}  "
				}
				Some("[ ]") => {
					line = &line[3..];
					"☐\u{FE0E}  "
				}
				_ if numbered => bullet,
				_ => "•   ",
			};
			blocks.push(Block::Item(rich(&format!("{head}{line}"), &mut left)));
		}
	}
	(blocks, false)
}

/// 一到六个井号开头的标题，去掉后面收尾的井号。
fn heading(line: &str) -> Option<(usize, &str)> {
	let rest = line.trim_start_matches('#');
	let depth = line.len() - rest.len();
	if !(1..=6).contains(&depth) || !rest.starts_with([' ', '\t']) {
		return None;
	}
	let title = rest.trim_start();
	let bare = title.trim_end_matches('#').trim_end();
	(!title.is_empty()).then_some((depth, if bare.is_empty() { title } else { bare }))
}

/// 列表的记号连后面的空格多长，不是列表是 0。
fn marker(line: &str) -> usize {
	let digits = line.bytes().take_while(u8::is_ascii_digit).count();
	let sign = match line.as_bytes().get(digits) {
		Some(b'-' | b'+' | b'*') if digits == 0 => 1,
		Some(b'.' | b')') if (1..=4).contains(&digits) => digits + 1,
		_ => return 0,
	};
	let rest = line[sign..].trim_start();
	if rest.len() == line.len() - sign { 0 } else { line.len() - rest.len() }
}

/// 找出加粗、斜体、行内代码和链接。`left` 是还能再找多少处。
pub fn rich(text: &str, left: &mut usize) -> Rich {
	let mut out = Rich::default();
	let mut units = 0;
	let mut rest = text;
	while let Some(next) = rest.chars().next() {
		if *left > 0
			&& let Some((length, inside, style)) = mark(rest)
		{
			*left -= 1;
			let wide = inside.encode_utf16().count() as u32;
			out.marks.push((units, units + wide, style));
			out.text.push_str(inside);
			units += wide;
			rest = &rest[length..];
		} else {
			out.text.push(next);
			units += next.len_utf16() as u32;
			rest = &rest[next.len_utf8()..];
		}
	}
	out
}

/// 开头是不是一处记号：整个多长、里面的文字、什么样子。
fn mark(text: &str) -> Option<(usize, &str, Style)> {
	let paired = |mark: &str, style| {
		let inside = text.strip_prefix(mark)?;
		let end = inside.find([mark.chars().next()?, '\n']).filter(|&e| e > 0 && inside[e..].starts_with(mark))?;
		Some((end + 2 * mark.len(), &inside[..end], style))
	};
	match text.as_bytes()[0] {
		b'*' => paired("**", Style::Bold).or_else(|| paired("*", Style::Italic)),
		b'`' => paired("`", Style::Code),
		b'!' | b'[' => {
			let from = if text.starts_with('!') { 1 } else { 0 };
			let inside = text[from..].strip_prefix('[')?;
			let end = inside.find([']', '\n']).filter(|&e| e > 0)?;
			let target = inside[end..].strip_prefix("](")?;
			let close = target.find(')').filter(|&c| c > 0)?;
			Some((from + 1 + end + 2 + close + 1, &inside[..end], Style::Link))
		}
		_ => None,
	}
}

#[cfg(test)]
mod tests {
	use super::*;

	fn plain(text: &str) -> Rich {
		Rich { text: text.to_owned(), marks: Vec::new() }
	}

	fn blocks(text: &str) -> Vec<Block> {
		parse(text, &[], true).0
	}

	#[test]
	fn headings_lose_their_marks() {
		assert_eq!(blocks("# 标题 #\n\n###### 六级\n####### 七个\n#没有空格"), [
			Block::Heading(1, plain("标题")),
			Block::Heading(6, plain("六级")),
			Block::Prose(plain("####### 七个")),
			Block::Prose(plain("#没有空格")),
		]);
		assert_eq!(blocks("一级\n====\n二级\n--\n正文\r\n"), [Block::Heading(1, plain("一级")), Block::Heading(2, plain("二级")), Block::Prose(plain("正文"))]);
		// Word 文档里的减号只是减号。
		assert_eq!(parse("一\n--", &[], false).0.len(), 2);
	}

	#[test]
	fn lists_and_tasks() {
		assert_eq!(blocks("- 甲\n* [x] 做完\n+ [ ] 没做\n12) 乙\n12345. 不是\n-不是"), [
			Block::Item(plain("•   甲")),
			Block::Item(plain("☑\u{FE0E}   做完")),
			Block::Item(plain("☐\u{FE0E}   没做")),
			Block::Item(plain("12) 乙")),
			Block::Prose(plain("12345. 不是")),
			Block::Prose(plain("-不是")),
		]);
	}

	#[test]
	fn tables_join_their_rows() {
		let made = blocks("| 甲 | 乙 |\n|---|:--|\n| 1 | **2** |\n\n| 另一张 |");
		let Block::Table(rows) = &made[0] else { panic!("{made:?}") };
		assert_eq!((rows.len(), rows[0][1].clone(), rows[1][1].marks.clone()), (2, plain("乙"), vec![(0, 1, Style::Bold)]));
		assert_eq!(made[1], Block::Table(vec![vec![plain("另一张")]]));
	}

	#[test]
	fn code_keeps_its_spaces() {
		assert_eq!(blocks("```rust\r\n\tlet a = 1;\r\n\r\n# 不是标题\r\n```\r\n后面"), [Block::Code("\tlet a = 1;\n\n# 不是标题".to_owned()), Block::Prose(plain("后面"))]);
		// 没有收尾的一直到最后。
		assert_eq!(blocks("~~~\n甲\n乙"), [Block::Code("甲\n乙".to_owned())]);
	}

	#[test]
	fn inline_marks_are_counted_in_utf16() {
		let made = rich("😀**粗**和*斜*、`码`、[链接](http://a)、![图](b.png)", &mut 100);
		assert_eq!(made.text, "😀粗和斜、码、链接、图");
		assert_eq!(made.marks, [(2, 3, Style::Bold), (4, 5, Style::Italic), (6, 7, Style::Code), (8, 10, Style::Link), (11, 12, Style::Link)]);
		assert_eq!(rich("2 * 3 = 6，没有收尾", &mut 100), plain("2 * 3 = 6，没有收尾"));
		assert_eq!(rich("**一****二**", &mut 1).text, "一**二**");
	}

	#[test]
	fn quotes_rules_and_figures() {
		let figures = [Figure { line: 1, ..Default::default() }];
		assert_eq!(parse("> > 引\n[图]\n---", &figures, false).0, [Block::Quote(plain("引")), Block::Figure(0), Block::Rule]);
	}

	#[test]
	fn long_documents_stop() {
		let (made, partial) = parse(&"段\n\n".repeat(600), &[], false);
		assert_eq!((made.len(), partial), (550, true));
	}
}
