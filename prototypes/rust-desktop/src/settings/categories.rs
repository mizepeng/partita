//! 快捷方式分类表 `shortcut-categories.json`：类别对应哪些程序，用户可以直接编辑。
//! 类别名只按表里写的精确查，内置类别的中英两种写法在生成表时就对齐规则里的写法。

use std::fs;
use std::io;
use std::path::PathBuf;
use std::time::SystemTime;

use super::{AppSettings, Pairs};
use super::rules::{CATEGORIES, OrganizeRule};
use super::store::Store;
use crate::metrics::log;
use crate::text::{self, Language, same};

pub struct Categories {
	pub file: PathBuf,
	table: Pairs<Vec<String>>,
	loaded: Option<SystemTime>,
	/// 上次读表出的错。有错时按类别的规则都不生效，整理前要提示。
	pub error: Option<String>,
}

impl Categories {
	pub fn new(store: &Store) -> Self {
		Self { file: store.folder().join("shortcut-categories.json"), table: Pairs::default(), loaded: None, error: None }
	}

	pub fn programs(&self, name: &str) -> &[String] {
		self.table.get(name).map_or(&[], Vec::as_slice)
	}

	pub fn names(&self) -> impl Iterator<Item = &str> {
		self.table.0.iter().map(|(name, _)| name.as_str())
	}

	/// 整理前调用。没有这个文件就按规则生成，改过才重新读。
	pub fn load(&mut self, rules: &[OrganizeRule]) -> io::Result<()> {
		if !self.file.exists() {
			if let Some(folder) = self.file.parent() {
				fs::create_dir_all(folder)?;
			}
			fs::write(&self.file, built_in(rules))?;
		}
		self.refresh()
	}

	/// 只读已有的表，没有就当是空的。
	pub fn refresh(&mut self) -> io::Result<()> {
		let modified = fs::metadata(&self.file)?.modified()?;
		if self.loaded == Some(modified) {
			return Ok(());
		}
		self.loaded = Some(modified);
		match parse(&fs::read_to_string(&self.file)?) {
			Ok(table) => (self.table, self.error) = (table, None),
			Err(error) => {
				log(format_args!("快捷方式分类表读不出来：{error}"));
				(self.table, self.error) = (Pairs::default(), Some(error));
			}
		}
		Ok(())
	}

	/// 规则用到、表里却没有的类别。
	pub fn missing(&self, rules: &[OrganizeRule]) -> Vec<String> {
		let mut missing: Vec<String> = Vec::new();
		if self.error.is_none() {
			for name in used(rules).filter(|n| self.table.get(n).is_none()) {
				if !missing.iter().any(|m| same(m, name)) {
					missing.push(name.to_owned());
				}
			}
		}
		missing
	}

	/// 新建默认规则时用哪些类别：有表就用表里实际有的内置类别，没有表就用这种语言的写法。
	pub fn for_new_rules(&mut self, language: Language) -> Result<Vec<String>, String> {
		if !self.file.exists() {
			return Ok(CATEGORIES.iter().map(|c| c.name(language).to_owned()).collect());
		}
		self.refresh().map_err(|e| crate::text::reason(&e))?;
		match &self.error {
			Some(error) => Err(error.clone()),
			None => Ok(self.names().filter(|n| CATEGORIES.iter().any(|c| c.is_named(n))).map(str::to_owned).collect()),
		}
	}
}

/// 按类别归类的规则是后来才有的：新装的在这里换成完整的默认规则，升级上来的补一次。返回有没有改动。
pub fn catch_up(settings: &mut AppSettings, store: &Store, first: bool) -> bool {
	if settings.category_rules_migrated {
		return false;
	}
	settings.category_rules_migrated = true;
	// 升级上来的规则按名称找，旧配置里只有中文的。
	let names = match Categories::new(store).for_new_rules(if first { text::language() } else { Language::Chinese }) {
		Ok(names) => names,
		Err(error) => {
			log(format_args!("分类表读不出来，这次不补按类别的规则：{error}"));
			return true;
		}
	};
	if first {
		settings.rules = OrganizeRule::defaults(names.iter().map(String::as_str));
		return true;
	}
	match insert(&mut settings.rules, &names) {
		Some(added) => log(format_args!("补上按类别的规则：{}", if added.is_empty() { "都有了".to_owned() } else { added.join("、") })),
		None => log("没有名为「快捷方式」的规则，不补按类别的规则"),
	}
	true
}

/// 把还没有的类别各加一条，插在「快捷方式」前面，用户原有的不动。没有这条规则时不猜位置，返回空的。
fn insert(rules: &mut Vec<OrganizeRule>, names: &[String]) -> Option<Vec<String>> {
	let at = rules.iter().position(|r| !r.is_fallback && r.name == "快捷方式")?;
	let fresh: Vec<String> = names.iter().filter(|n| !rules.iter().any(|r| r.name == **n || same(r.shortcut_category.trim(), n))).cloned().collect();
	rules.splice(at..at, OrganizeRule::for_categories(fresh.iter().map(String::as_str)));
	Some(fresh)
}

fn used(rules: &[OrganizeRule]) -> impl Iterator<Item = &str> {
	rules.iter().map(|r| r.shortcut_category.trim()).filter(|c| !c.is_empty())
}

/// 同一个内置类别，规则把中英两种写法都用了，这时没法确定该生成哪一种。
pub fn ambiguous(rules: &[OrganizeRule]) -> Vec<String> {
	let uses = |name| used(rules).any(|u| same(u, name));
	CATEGORIES.iter().filter(|c| uses(c.chinese) && uses(c.english)).map(|c| format!("{} / {}", c.chinese, c.english)).collect()
}

/// 内置的分类表。类别用规则里的写法，没用到的按当前语言，两种写法都用了的不写。
fn built_in(rules: &[OrganizeRule]) -> String {
	let uses = |name| used(rules).any(|u| same(u, name));
	let table = CATEGORIES.iter().filter_map(|c| {
		let name = match (uses(c.chinese), uses(c.english)) {
			(true, true) => return None,
			(true, false) => c.chinese,
			(false, true) => c.english,
			(false, false) => c.name(text::language()),
		};
		Some((name.to_owned(), c.programs))
	});
	let json = serde_json::to_string_pretty(&Pairs(table.collect())).unwrap_or_default();
	format!("{}{json}\n", text::category_file_header())
}

fn parse(content: &str) -> Result<Pairs<Vec<String>>, String> {
	let json = strip_comments(content.trim_start_matches('\u{feff}'));
	if json.trim().is_empty() {
		return Err(text::category_table_empty().to_owned());
	}
	let read: Pairs<Vec<String>> = serde_json::from_str(&json).map_err(|e| e.to_string())?;
	let mut table = Pairs::default();
	for (name, programs) in read.0 {
		table.set(name.trim(), programs.iter().map(|p| p.trim()).filter(|p| !p.is_empty()).map(str::to_owned).collect());
	}
	Ok(table)
}

/// 去掉注释和多余的逗号，这两样标准 JSON 不允许。换行保留，报错时的行号才对得上。
fn strip_comments(text: &str) -> String {
	let mut result = String::with_capacity(text.len());
	let mut comma = None;
	let mut characters = text.chars().peekable();
	while let Some(c) = characters.next() {
		match (c, characters.peek()) {
			('"', _) => {
				comma = None;
				result.push(c);
				while let Some(c) = characters.next() {
					result.push(c);
					match c {
						'\\' => result.extend(characters.next()),
						'"' => break,
						_ => {}
					}
				}
			}
			('/', Some('/')) => {
				while characters.next_if(|c| *c != '\n').is_some() {}
			}
			('/', Some('*')) => {
				characters.next();
				let mut last = ' ';
				for c in characters.by_ref() {
					if c == '\n' {
						result.push(c);
					}
					if last == '*' && c == '/' {
						break;
					}
					last = c;
				}
			}
			_ => {
				if matches!(c, ']' | '}')
					&& let Some(at) = comma
				{
					result.replace_range(at..at + 1, " ");
				}
				if c == ',' {
					comma = Some(result.len());
				} else if !c.is_whitespace() {
					comma = None;
				}
				result.push(c);
			}
		}
	}
	result
}

#[cfg(test)]
mod tests {
	use super::*;

	fn rules(names: &[&str]) -> Vec<OrganizeRule> {
		OrganizeRule::for_categories(names.iter().copied())
	}

	#[test]
	fn the_built_in_table_can_be_read_back() {
		let table = parse(&built_in(&[])).unwrap();
		assert_eq!(table.0.len(), CATEGORIES.len());
		assert_eq!(table.0[0].0, "设计");
		assert_eq!(table.get("游戏").unwrap()[1], "steam://*");
	}

	#[test]
	fn old_rules_get_the_categories_once() {
		let rule = |name: &str, category: &str| OrganizeRule { name: name.to_owned(), shortcut_category: category.to_owned(), ..Default::default() };
		let mut old = vec![rule("我的", " 游戏 "), rule("快捷方式", ""), rule("其他", "")];
		let names = ["开发", "游戏", "办公"].map(str::to_owned);
		assert_eq!(insert(&mut old, &names).unwrap(), ["开发", "办公"]);
		assert_eq!(old.iter().map(|r| r.name.as_str()).collect::<Vec<_>>(), ["我的", "开发", "办公", "快捷方式", "其他"]);
		assert_eq!(insert(&mut old, &names).unwrap(), [""; 0]);
		assert_eq!(insert(&mut vec![rule("改了名", "")], &names), None);
	}

	#[test]
	fn names_follow_the_rules() {
		let both = rules(&["Games", "社交", "Design", "设计"]);
		let table = parse(&built_in(&both)).unwrap();
		assert!(table.get("Games").is_some() && table.get("社交").is_some());
		assert!(table.get("设计").is_none() && table.get("Design").is_none());
		assert_eq!(ambiguous(&both), ["设计 / Design"]);
	}

	#[test]
	fn comments_and_trailing_commas_are_allowed() {
		let table = parse("// 说明 \"x\"\n{ /* 一 */ \"A // 不是注释\": [\"b.exe\", \" \", ],\n \"C\\\"\": [], // 结尾\n}\n").unwrap();
		assert_eq!(table.0, [("A // 不是注释".to_owned(), vec!["b.exe".to_owned()]), ("C\"".to_owned(), vec![])]);
		assert!(parse("// 只有说明").is_err());
		assert!(parse("{ \"A\": 1 }").is_err());
		assert!(parse("{ , }").is_err() || parse("{ , }").unwrap().0.is_empty());
	}
}
