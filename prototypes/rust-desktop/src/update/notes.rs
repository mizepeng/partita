//! 把更新日志和发行说明里的 Markdown 排成对话框的正文，规则和 WPF 版 `Updater.FormatNotes` 一致。

use crate::edition::Version;

/// 分隔线，[`crate::panel`] 里的正文认它。
const RULE: &str = "---";

/// 更新日志里条目的种类对应的小标题，不是这几种的照原样列出。
fn kind_title(kind: &str) -> Option<&'static str> {
	match kind {
		"新增" => Some("新增功能"),
		"改进" => Some("功能改进"),
		"修复" => Some("问题修复"),
		_ => None,
	}
}

/// 只取「本版更新」一节，没有时取开头几行，去掉 Markdown 记号。
pub fn format(markdown: &str) -> String {
	let lines: Vec<&str> = markdown.lines().collect();
	let start = lines.iter().position(|line| line.trim_start_matches(['#', ' ']).starts_with("本版更新"));
	let picked: Vec<&str> = match start {
		Some(start) => lines[start + 1..].iter().take_while(|line| !line.starts_with('#')).copied().collect(),
		None => lines.iter().filter(|line| !line.starts_with('#')).take(8).copied().collect(),
	};
	let (mut out, mut last): (Vec<String>, Option<&str>) = (Vec::new(), None);
	for line in picked.into_iter().filter(|line| !line.trim().is_empty()).take(12) {
		let plain = |text: &str| text.replace("**", "").replace('`', "");
		let line = line.trim();
		let Some(mut item) = line.strip_prefix("- ") else {
			out.push(plain(line));
			continue;
		};
		// 按冒号前面的种类分组，组与组之间加分隔线。
		if let Some((kind, rest)) = item.split_once('：')
			&& let Some(title) = kind_title(&plain(kind))
		{
			if last != Some(title) {
				out.extend(last.map(|_| RULE.to_owned()));
				out.push(format!("## {title}"));
				last = Some(title);
			}
			item = rest;
		}
		out.push(format!("• {}", plain(item)));
	}
	out.join("\n").trim_end().to_owned()
}

/// 隔了好几个版本没更新时，每一版前面加一行版本号，新的在前。只有一版时只列内容。
pub fn join(mut sections: Vec<(Version, String)>) -> String {
	sections.sort_by_key(|section| std::cmp::Reverse(section.0));
	match sections.as_slice() {
		[(_, only)] => only.clone(),
		all => all.iter().map(|(version, notes)| format!("# {version} 版\n{notes}")).collect::<Vec<_>>().join("\n\n"),
	}
}

/// 从更新日志里取 `current` 之后、到 `latest` 为止的每一版。没有 `latest` 这一版时是空的。
pub fn from_changelog(markdown: &str, current: Version, latest: Version) -> Option<String> {
	let mut sections: Vec<(Version, String)> = Vec::new();
	let mut open = false;
	for line in markdown.lines() {
		if let Some(head) = line.strip_prefix("## ") {
			// 每一版的标题形如「## 1.12.0（2026-11-21）」。
			let number = head.split('（').next().unwrap_or_default().trim();
			let version = Version::parse(number).filter(|version| *version > current && *version <= latest);
			open = version.is_some();
			sections.extend(version.map(|version| (version, "## 本版更新".to_owned())));
		} else if open && let Some((_, lines)) = sections.last_mut() {
			lines.push('\n');
			lines.push_str(line);
		}
	}
	sections.iter().any(|section| section.0 == latest).then(|| join(sections.into_iter().map(|(version, lines)| (version, format(&lines))).collect()))
}

#[cfg(test)]
mod tests {
	use super::*;

	const LOG: &str = "# 更新日志\r\n\r\n## 1.3.0（2026-03-01）\r\n- 新增：**甲**功能，按 `Ctrl` 用\r\n- 新增：乙\r\n- 修复：丙\r\n说明一行\r\n- 其他：丁\r\n## 1.2.1（2026-02-01）\n- 改进：戊\n## 1.2.0\n- 修复：己\n";

	fn version(text: &str) -> Version {
		Version::parse(text).unwrap()
	}

	#[test]
	fn entries_are_grouped_by_kind() {
		let notes = from_changelog(LOG, version("1.2.1"), version("1.3.0")).unwrap();
		assert_eq!(notes, "## 新增功能\n• 甲功能，按 Ctrl 用\n• 乙\n---\n## 问题修复\n• 丙\n说明一行\n• 其他：丁");
	}

	#[test]
	fn skipped_versions_are_all_listed() {
		let notes = from_changelog(LOG, version("1.2.0"), version("1.3.0")).unwrap();
		assert!(notes.starts_with("# 1.3.0 版\n## 新增功能\n"));
		assert!(notes.ends_with("\n\n# 1.2.1 版\n## 功能改进\n• 戊"));
		// 比要找的还新的不列，没有这一版时说不出来。
		assert_eq!(from_changelog(LOG, version("1.2.0"), version("1.2.1")).unwrap(), "## 功能改进\n• 戊");
		assert_eq!(from_changelog(LOG, version("1.2.0"), version("1.4.0")), None);
	}

	#[test]
	fn only_this_version_is_taken_from_release_notes() {
		assert_eq!(format("## 下载\n说明\n## 本版更新\n\n- 修复：甲\n\n## 安装\n- 乙"), "## 问题修复\n• 甲");
		assert_eq!(format("# 标题\n第一行\n- 甲"), "第一行\n• 甲");
		let long: String = std::iter::once("## 本版更新\n".to_owned()).chain((0..20).map(|i| format!("- 第 {i} 条\n"))).collect();
		assert_eq!(format(&long).lines().count(), 12);
	}
}
