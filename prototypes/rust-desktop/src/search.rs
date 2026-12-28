//! 速览里搜索用的纯函数：首字母、排序和两组结果怎么分行数。规则与 WPF 版 `SearchInitials`、`SearchRanking` 一致。

use std::collections::HashSet;
use std::path::Path;

use crate::files::compare_names;
use crate::pinyin;
use crate::text::{fold, same};

/// 能不能当作几个单词的首字母。
pub fn abbreviation(text: &str) -> bool {
	(2..=8).contains(&text.len()) && text.bytes().all(|b| b.is_ascii_alphabetic())
}

/// 名称里连续几个英文单词的首字母正好是输入的这几个。返回它们在名称里的字节位置，以及名称是不是只有这几个单词。
///
/// 分隔符和大小写的交界都算单词的开头，扩展名不参加。
pub fn initials(name: &str, text: &str) -> Option<(Vec<usize>, bool)> {
	if !abbreviation(text) {
		return None;
	}
	let letters: Vec<(usize, char)> = name.char_indices().collect();
	let before = |i: usize| i.checked_sub(1).map(|i| letters[i].1);
	let starts: Vec<usize> = (0..letters.len())
		.filter(|&i| {
			let c = letters[i].1;
			let next = letters.get(i + 1).is_some_and(|l| l.1.is_ascii_lowercase());
			c.is_ascii_alphabetic() && before(i).is_none_or(|b| !b.is_ascii_alphanumeric() || c.is_ascii_uppercase() && (b.is_ascii_lowercase() || next))
		})
		.collect();
	let found = starts.windows(text.len()).find(|w| w.iter().zip(text.chars()).all(|(&i, c)| letters[i].1.eq_ignore_ascii_case(&c)))?;
	Some((found.iter().map(|&i| letters[i].0).collect(), starts.len() == text.len()))
}

/// 名称里要着色的首字母，字节位置。整个输入本来就在名称里时不着色，除非首字母正好是全部单词。
pub fn highlights(name: &str, stem: &str, text: &str) -> Vec<usize> {
	match initials(stem, text) {
		Some((at, complete)) if complete || !fold(name).contains(&fold(text)) => at,
		_ => Vec::new(),
	}
}

fn stem(name: &str) -> &str {
	Path::new(name).file_stem().and_then(|s| s.to_str()).unwrap_or(name)
}

/// 2 是全部单词的首字母，3 和 4 是名称里有这几个字，5 是一部分单词的首字母。
fn name_rank(name: &str, stem: &str, text: &str) -> Option<u8> {
	let found = initials(stem, text);
	if found.as_ref().is_some_and(|f| f.1) {
		return Some(2);
	}
	match fold(name).find(&fold(text)) {
		Some(at) => Some(if at == 0 { 3 } else { 4 }),
		None => found.map(|_| 5),
	}
}

/// 桌面上可以搜的一个图标。
#[derive(Clone, Debug, PartialEq)]
pub struct Subject {
	/// 显示的名称。
	pub name: String,
	/// 文件名，系统图标是空的。
	pub file: String,
	/// 完整路径，系统图标是 `::{CLSID}`。
	pub key: String,
	pub folder: bool,
	/// 打开记录算出来的分数。
	pub score: f64,
}

impl Subject {
	/// 普通的文件，不是文件夹、快捷方式和系统图标。
	fn regular(&self) -> bool {
		let file = fold(&self.file);
		!self.folder && !self.file.is_empty() && !file.ends_with(".LNK") && !file.ends_with(".URL")
	}

	/// 显示的名称去掉扩展名。显示的不是文件名时没有扩展名可去。
	pub fn stem(&self) -> &str {
		if self.regular() && same(&self.name, &self.file) { stem(&self.name) } else { &self.name }
	}

	fn rank(&self, text: &str, query: &str) -> Option<u8> {
		let regular = self.regular();
		if same(if regular { &self.file } else { &self.name }, text) {
			return Some(0);
		}
		if regular && same(stem(&self.file), text) {
			return Some(1);
		}
		if same(&self.name, text) {
			return Some(0);
		}
		name_rank(&self.name, self.stem(), text).or_else(|| pinyin::rank(&self.name, query).map(|r| r + 4))
	}
}

/// 桌面图标里最符合的几个，返回第几个。`text` 是去掉两头空格的输入。
pub fn desktop(subjects: &[Subject], text: &str) -> Vec<usize> {
	const LIMIT: usize = 8;
	let query = pinyin::query(text);
	let mut found: Vec<(u8, usize)> = subjects.iter().enumerate().filter_map(|(i, s)| Some((s.rank(text, &query)?, i))).collect();
	found.sort_by(|a, b| {
		let (x, y) = (&subjects[a.1], &subjects[b.1]);
		a.0.cmp(&b.0)
			.then_with(|| y.score.total_cmp(&x.score))
			.then_with(|| x.name.encode_utf16().count().cmp(&y.name.encode_utf16().count()))
			.then_with(|| compare_names(&x.name, &y.name))
			.then_with(|| fold(&x.key).cmp(&fold(&y.key)))
	});
	found.into_iter().take(LIMIT).map(|f| f.1).collect()
}

/// 搜到的一个文件。
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Found {
	pub path: String,
	/// 修改时间，`FILETIME` 的刻度。
	pub modified: Option<u64>,
}

/// 文件的次序，去掉桌面上已经有的、不允许显示的。`score` 是打开记录算出来的分数。
pub fn files(found: Vec<Found>, text: &str, desktop: &[String], allows: impl Fn(&str) -> bool, score: impl Fn(&str) -> f64) -> Vec<Found> {
	struct Row {
		file: Found,
		name: String,
		stem: String,
		rank: u8,
		score: f64,
	}
	let mut seen: HashSet<String> = desktop.iter().map(|d| fold(d)).collect();
	let mut rows: Vec<Row> = Vec::new();
	for file in found {
		let name = Path::new(&file.path).file_name().map_or(String::new(), |n| n.to_string_lossy().into_owned());
		let stem = stem(&name).to_owned();
		let rank = if same(&name, text) {
			Some(0)
		} else if same(&stem, text) {
			Some(1)
		} else {
			name_rank(&name, &stem, text)
		};
		let Some(rank) = rank else {
			continue;
		};
		if seen.insert(fold(&file.path)) && allows(&file.path) {
			let score = score(&file.path);
			rows.push(Row { file, name, stem, rank, score });
		}
	}
	rows.sort_by(|x, y| {
		x.rank
			.cmp(&y.rank)
			.then_with(|| y.score.total_cmp(&x.score))
			.then_with(|| x.stem.encode_utf16().count().cmp(&y.stem.encode_utf16().count()))
			.then_with(|| compare_names(&x.stem, &y.stem))
			.then_with(|| compare_names(&x.name, &y.name))
	});
	// 同名又同分的，全都有修改时间才按时间排，缺一个就都按路径，免得次序前后矛盾。
	let twins = |x: &Row, y: &Row| same(&x.name, &y.name) && x.score == y.score;
	for group in rows.chunk_by_mut(twins) {
		let dated = group.iter().all(|r| r.file.modified.is_some());
		group.sort_by(|x, y| if dated { y.file.modified.cmp(&x.file.modified) } else { std::cmp::Ordering::Equal }.then_with(|| fold(&x.file.path).cmp(&fold(&y.file.path))));
	}
	rows.into_iter().map(|r| r.file).collect()
}

/// 桌面和文件两组一共八行，桌面至少四行。
pub fn split(desktop: usize, files: usize) -> (usize, usize) {
	let first = desktop.min(8usize.saturating_sub(files).max(4));
	(first, files.min(8 - first))
}

/// 太长的文件夹只留开头的盘符和后面几级。
pub fn short_folder(folder: &str) -> String {
	let letters: Vec<char> = folder.chars().collect();
	if letters.len() <= 56 {
		return folder.to_owned();
	}
	let at = letters.len() - 49;
	let from = letters[at..].iter().position(|&c| c == '\\').map_or(at + 1, |i| at + i);
	letters[..3].iter().chain(&['…']).chain(&letters[from..]).collect()
}

/// 输入可不可以拿去搜文件：至少两个字，没有文件名里不能有的字符。
pub fn searchable(text: &str) -> bool {
	(2..=255).contains(&text.encode_utf16().count()) && text.chars().filter(|c| !c.is_whitespace()).count() >= 2 && !text.chars().any(|c| c.is_control() || "\"<>|:*?\\/$".contains(c))
}

#[cfg(test)]
mod tests {
	use super::*;

	fn subject(name: &str, score: f64) -> Subject {
		let folder = !name.contains('.');
		Subject { name: name.trim_end_matches(".lnk").to_owned(), file: name.to_owned(), key: format!(r"C:\桌面\{name}"), folder, score }
	}

	fn order(names: &[&str], text: &str) -> Vec<String> {
		let subjects: Vec<Subject> = names.iter().map(|n| subject(n, 0.0)).collect();
		desktop(&subjects, text).into_iter().map(|i| subjects[i].name.clone()).collect()
	}

	#[test]
	fn words_start_after_separators_and_capitals() {
		assert_eq!(initials("Visual Studio Code", "vsc"), Some((vec![0, 7, 14], true)));
		assert_eq!(initials("Visual Studio Code", "sc"), Some((vec![7, 14], false)));
		assert_eq!(initials("PowerToysRun", "ptr"), Some((vec![0, 5, 9], true)));
		// 一串大写只有最后一个后面跟着小写时才开新的单词。
		assert_eq!(initials("HTMLParser", "hp"), Some((vec![0, 4], true)));
		assert_eq!(initials("网易 Cloud Music", "cm"), Some((vec![7, 13], true)));
		assert_eq!(initials("Visual Studio", "vc"), None);
		assert_eq!(initials("Visual Studio", "v"), None);
		assert_eq!(initials("Visual Studio", "v1"), None);
	}

	#[test]
	fn only_unseen_matches_are_marked() {
		assert_eq!(highlights("Visual Studio", "Visual Studio", "vs"), [0, 7]);
		// 名称里本来就有这几个字，不用解释为什么搜到。
		assert_eq!(highlights("Sc Visual Studio Code", "Sc Visual Studio Code", "sc"), [0usize; 0]);
		assert_eq!(highlights("Adobe", "Adobe", "ab"), [0usize; 0]);
	}

	#[test]
	fn better_matches_come_first() {
		assert_eq!(order(&["微信读书.lnk", "微信.lnk", "企业微信.lnk"], "微信"), ["微信", "微信读书", "企业微信"]);
		assert_eq!(order(&["VS 备份.txt", "Visual Studio.lnk", "avs.txt", "Visual Studio Code.lnk"], "vs"), ["Visual Studio", "VS 备份.txt", "avs.txt", "Visual Studio Code"]);
		assert_eq!(order(&["我的微信.lnk", "微信.lnk"], "wx"), ["微信", "我的微信"]);
		// 文件不打扩展名也算完全一样。
		assert_eq!(order(&["报告书.txt", "报告.txt"], "报告"), ["报告.txt", "报告书.txt"]);
		assert_eq!(order(&["报告.txt"], "没有"), [""; 0]);
	}

	#[test]
	fn used_ones_beat_shorter_names() {
		let subjects = [subject("计算.txt", 0.0), subject("计算器记录.txt", 2.0)];
		assert_eq!(desktop(&subjects, "计"), [1, 0]);
		let many: Vec<Subject> = (0..20).map(|i| subject(&format!("文件{i}.txt"), 0.0)).collect();
		assert_eq!(desktop(&many, "文件"), [0, 1, 2, 3, 4, 5, 6, 7]);
	}

	fn found(path: &str, modified: u64) -> Found {
		Found { path: path.to_owned(), modified: (modified > 0).then_some(modified) }
	}

	#[test]
	fn files_skip_the_desktop_and_the_locked() {
		let list = vec![found(r"C:\a\报告.docx", 5), found(r"C:\桌面\报告.docx", 9), found(r"C:\锁\报告.docx", 7), found(r"C:\a\无关.txt", 1), found(r"C:\A\报告.docx", 5)];
		let kept = files(list, "报告", &[r"c:\桌面\报告.DOCX".to_owned()], |p| !p.contains("锁"), |_| 0.0);
		assert_eq!(kept, [found(r"C:\a\报告.docx", 5)]);
	}

	#[test]
	fn same_names_go_by_date_only_when_all_have_one() {
		let paths = |list: Vec<Found>| files(list, "报告", &[], |_| true, |_| 0.0).into_iter().map(|f| f.path).collect::<Vec<_>>();
		assert_eq!(paths(vec![found(r"C:\a\报告.txt", 1), found(r"C:\b\报告.txt", 9), found(r"C:\c\报告.txt", 5)]), [r"C:\b\报告.txt", r"C:\c\报告.txt", r"C:\a\报告.txt"]);
		assert_eq!(paths(vec![found(r"C:\c\报告.txt", 5), found(r"C:\b\报告.txt", 0), found(r"C:\a\报告.txt", 1)]), [r"C:\a\报告.txt", r"C:\b\报告.txt", r"C:\c\报告.txt"]);
	}

	#[test]
	fn two_groups_share_eight_rows() {
		assert_eq!([split(0, 20), split(3, 20), split(8, 20), split(8, 2), split(8, 0)], [(0, 8), (3, 5), (4, 4), (6, 2), (8, 0)]);
	}

	#[test]
	fn long_folders_keep_both_ends() {
		assert_eq!(short_folder(r"C:\资料"), r"C:\资料");
		let long = format!(r"C:\{}\{}\最后一级", "a".repeat(30), "b".repeat(30));
		assert_eq!(short_folder(&long), format!(r"C:\…\{}\最后一级", "b".repeat(30)));
		assert_eq!(short_folder(&format!(r"D:\{}", "c".repeat(80))), format!(r"D:\…{}", "c".repeat(48)));
	}

	#[test]
	fn only_plain_names_are_searched() {
		assert!(searchable("报告") && searchable("a b"));
		assert!(!searchable("a") && !searchable("a ") && !searchable("a*b") && !searchable("$x1") && !searchable("a\"b"));
	}
}
