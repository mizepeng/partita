//! 代码着色：只按词分，不分析语法。规则与 WPF 版 `Views/FilePreviewWindow.Reading.cs` 一致。

/// 最多给多少处上色，更多的照普通文字显示。
const MOST: usize = 600;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Token {
	Comment,
	Text,
	Number,
	Keyword,
}

const KEYWORDS: &[&str] = &[
	"as", "async", "await", "break", "case", "catch", "class", "const", "continue", "def", "do", "else", "enum", "export", "false", "False", "finally", "fn", "for", "foreach", "from", "func", "function", "if",
	"import", "in", "interface", "let", "match", "namespace", "new", "None", "null", "package", "private", "public", "raise", "return", "static", "struct", "switch", "throw", "true", "True", "try", "using",
	"var", "void", "while", "with", "yield",
];

/// 要不要上色，要的话注释是不是用井号。
pub fn language(extension: &str) -> Option<bool> {
	match extension {
		"cs" | "c" | "cpp" | "h" | "java" | "js" | "jsx" | "tsx" | "ts" | "go" | "rs" | "json" | "php" => Some(false),
		"py" | "ps1" | "sh" | "rb" | "yaml" | "yml" | "toml" => Some(true),
		_ => None,
	}
}

/// 每一行里要上色的几处，位置按 UTF-16 算。
pub fn color(text: &str, hash: bool) -> Vec<Vec<(u32, u32, Token)>> {
	let mut left = MOST;
	text.split('\n')
		.map(|line| {
			let mut found = Vec::new();
			let chars: Vec<char> = line.trim_end_matches('\r').chars().collect();
			let (mut at, mut units) = (0, 0u32);
			while at < chars.len() && left > 0 {
				let (length, token) = next(&chars[at..], hash);
				let wide = chars[at..at + length].iter().map(|c| c.len_utf16() as u32).sum::<u32>();
				if let Some(token) = token {
					found.push((units, units + wide, token));
					left -= 1;
				}
				at += length;
				units += wide;
			}
			found
		})
		.collect()
}

fn word(c: char) -> bool {
	c.is_alphanumeric() || c == '_'
}

/// 下一个词有几个字，是不是要上色。
fn next(rest: &[char], hash: bool) -> (usize, Option<Token>) {
	let comment = if hash { rest[0] == '#' } else { rest.starts_with(&['/', '/']) };
	if comment {
		return (rest.len(), Some(Token::Comment));
	}
	if let quote @ ('"' | '\'') = rest[0] {
		let mut at = 1;
		while at < rest.len() {
			match rest[at] {
				'\\' => at += 2,
				c if c == quote => return (at + 1, Some(Token::Text)),
				_ => at += 1,
			}
		}
		// 这一行里没有收尾，引号只当普通字符。
		return (1, None);
	}
	if !word(rest[0]) {
		return (1, None);
	}
	let length = rest.iter().take_while(|&&c| word(c)).count();
	if rest[0].is_ascii_digit() {
		if !rest[..length].iter().all(char::is_ascii_digit) {
			return (length, None);
		}
		// 小数点后面的一段。
		let part = if rest.get(length) == Some(&'.') { rest[length + 1..].iter().take_while(|&&c| word(c)).count() } else { 0 };
		let decimal = part > 0 && rest[length + 1..][..part].iter().all(char::is_ascii_digit);
		return (if decimal { length + 1 + part } else { length }, Some(Token::Number));
	}
	let text: String = rest[..length].iter().collect();
	(length, KEYWORDS.contains(&&*text).then_some(Token::Keyword))
}

#[cfg(test)]
mod tests {
	use super::*;

	fn line(text: &str, hash: bool) -> Vec<(u32, u32, Token)> {
		color(text, hash).remove(0)
	}

	#[test]
	fn words_numbers_and_strings() {
		assert_eq!(line("let a1 = 3.14 + 2; // 说明 if", false), [(0, 3, Token::Keyword), (9, 13, Token::Number), (16, 17, Token::Number), (19, 27, Token::Comment)]);
		assert_eq!(line(r#"s = "a\"b" + 'c'"#, false), [(4, 10, Token::Text), (13, 16, Token::Text)]);
		assert_eq!(line("12ab letter 变量if", false), []);
	}

	#[test]
	fn hash_languages_use_their_own_comments() {
		assert_eq!(line("x = 1 # 注", true), [(4, 5, Token::Number), (6, 9, Token::Comment)]);
		assert_eq!(line("#include", false), []);
		assert_eq!(line("a // b", true), []);
		assert_eq!([language("rs"), language("py"), language("ini")], [Some(false), Some(true), None]);
	}

	#[test]
	fn open_quotes_stop_at_the_line() {
		let made = color("don't if\r\n\"开\r\n😀 return", false);
		assert_eq!(made, [vec![(6, 8, Token::Keyword)], vec![], vec![(3, 9, Token::Keyword)]]);
	}

	#[test]
	fn colors_only_so_many() {
		assert_eq!(color(&"if\n".repeat(700), false).iter().map(Vec::len).sum::<usize>(), 600);
	}
}
