//! 把 CSV、TSV 和工作表的文字拆成行和列。规则与 WPF 版 `Views/FilePreviewWindow.Reading.cs` 一致，只当纯文字，不算公式。

pub const MOST_COLUMNS: usize = 64;
pub const MOST_ROWS: usize = 500;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Cells {
	/// 每一行的列数一样多。
	pub rows: Vec<Vec<String>>,
	pub columns: usize,
	/// 太多了没有全部列出，或者引号没有收尾。
	pub partial: bool,
}

/// `quotes` 是引号里可以有分隔符和换行，工作表的不用。
pub fn split(text: &str, separator: char, quotes: bool) -> Cells {
	let mut rows: Vec<Vec<String>> = Vec::new();
	let (mut cells, mut cell) = (Vec::new(), String::new());
	let (mut quoted, mut partial) = (false, false);
	let mut rest = text.chars().peekable();
	loop {
		let next = rest.next();
		match next {
			None if cells.is_empty() && cell.is_empty() => break,
			Some('"') if quotes && (quoted || cell.is_empty()) => {
				if quoted && rest.next_if_eq(&'"').is_some() {
					cell.push('"');
				} else {
					quoted = !quoted;
				}
				continue;
			}
			Some(c) if quoted || c != separator && c != '\n' => {
				cell.push(c);
				continue;
			}
			_ => {}
		}
		// 一格到这里为止。
		if cells.len() < MOST_COLUMNS {
			cells.push(std::mem::take(&mut cell));
		} else {
			cell.clear();
			partial = true;
		}
		if next.is_none_or(|c| c == '\n') {
			if rows.len() >= MOST_ROWS {
				partial = true;
				break;
			}
			if let Some(last) = cells.last_mut()
				&& last.ends_with('\r')
			{
				last.pop();
			}
			rows.push(std::mem::take(&mut cells));
		}
		if next.is_none() {
			break;
		}
	}
	let columns = rows.iter().map(Vec::len).max().unwrap_or(0);
	rows.iter_mut().for_each(|row| row.resize(columns, String::new()));
	Cells { rows, columns, partial: partial || quoted }
}

/// 第几列叫什么：A 到 Z，然后是 AA。
pub fn label(column: usize) -> String {
	let letter = |n: usize| char::from(b'A' + n as u8);
	if column < 26 { letter(column).to_string() } else { format!("{}{}", letter(column / 26 - 1), letter(column % 26)) }
}

#[cfg(test)]
mod tests {
	use super::*;

	fn rows(text: &str) -> Vec<Vec<String>> {
		split(text, ',', true).rows
	}

	#[test]
	fn quotes_hold_separators_and_breaks() {
		assert_eq!(rows("甲,\"乙,丙\"\r\n\"第一行\n第二行\",\"说\"\"好\"\"\"\n"), [["甲", "乙,丙"], ["第一行\n第二行", "说\"好\""]]);
		assert_eq!(rows("a\"b,c"), [["a\"b", "c"]]);
	}

	#[test]
	fn short_rows_are_filled() {
		let made = split("1\t2\t3\n4\n\n", '\t', false);
		assert_eq!((made.columns, made.rows.len(), made.partial), (3, 3, false));
		assert_eq!(made.rows[1], ["4", "", ""]);
	}

	#[test]
	fn too_much_is_cut() {
		let wide = split(&"x,".repeat(70), ',', true);
		assert_eq!((wide.columns, wide.partial), (64, true));
		let long = split(&"x\n".repeat(600), ',', true);
		assert_eq!((long.rows.len(), long.partial), (500, true));
		assert!(split("\"没有收尾", ',', true).partial);
		assert_eq!(split("", ',', true), Cells::default());
	}

	#[test]
	fn columns_are_lettered() {
		assert_eq!([0, 25, 26, 63].map(label), ["A", "Z", "AA", "BL"]);
	}
}
