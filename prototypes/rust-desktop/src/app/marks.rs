//! 图标的高亮，和从图标直接添加整理规则。规则与 WPF 版 `FenceManager` 的同名功能一致。

use super::command::{Command, Offer, open, when};
use super::*;
use crate::entries::Entry;
use crate::files::{Fact, Purpose, Request};
use crate::settings::rules::OrganizeRule;
use crate::settings::{Pairs, parse_color};
use crate::text::{self, fold, same};

type Named = fn() -> &'static str;

/// 可选的颜色。
const COLORS: [(Named, &str); 6] = [
	(text::highlight_red, "#E5484D"),
	(text::highlight_orange, "#F76B15"),
	(text::highlight_yellow, "#FFC53D"),
	(text::highlight_green, "#30A46C"),
	(text::highlight_blue, "#0090FF"),
	(text::highlight_purple, "#8E4EC6"),
];

/// 飞过的图标全部落定以后，高亮用这么久一起淡入。
const REVEAL: f64 = 0.3;
/// 淡入时隔这么久画一次。
const FRAME: f64 = 1.0 / 60.0;

fn swatch(color: &str) -> Option<[u8; 3]> {
	parse_color(color).map(|[r, g, b, _]| [r, g, b].map(|c| (c * 255.0).round() as u8))
}

/// 从配置里读出每个图标的颜色，写坏了的不算。
pub(super) fn read(highlights: &Pairs<String>) -> HashMap<String, [f32; 3]> {
	highlights.0.iter().filter_map(|(path, color)| parse_color(color).map(|[r, g, b, _]| (fold(path), [r, g, b]))).collect()
}

/// 改名以后高亮跟着走。改的是文件夹时，记在它里面的一起改。返回有没有变。
fn rename(highlights: &mut Pairs<String>, from: &str, to: &str) -> bool {
	let inside = format!("{}\\", fold(from.trim_end_matches('\\')));
	let mut changed = false;
	for (key, color) in std::mem::take(highlights).0 {
		let hit = same(&key, from) || fold(&key).starts_with(&inside);
		// 折叠大小写可能改变字节数，按字数截。
		let key = if hit { format!("{to}{}", key.chars().skip(from.chars().count()).collect::<String>()) } else { key };
		changed |= hit;
		highlights.set(&key, color);
	}
	changed
}

/// 启动时清掉已经删除的文件的，免得以后出现同名文件时被高亮。所在的文件夹也不在的可能只是暂时接不上，先留着。返回有没有变。
pub(super) fn prune(highlights: &mut Pairs<String>, exists: impl Fn(&Path) -> bool) -> bool {
	let before = highlights.0.len();
	highlights.0.retain(|(key, _)| {
		let path = Path::new(key);
		!path.is_absolute() || exists(path) || !path.parent().is_some_and(&exists)
	});
	highlights.0.len() != before
}

/// 按选中的这些项目能建哪些规则，以及怎么向用户说明。
fn rules_from(facts: &[Fact], title: &str, fence: &str) -> (Vec<OrganizeRule>, Vec<String>) {
	fn add(list: &mut Vec<String>, text: String) {
		if !list.iter().any(|l| same(l, &text)) {
			list.push(text);
		}
	}
	let (mut extensions, mut targets) = (Vec::new(), Vec::new());
	let folders = facts.iter().any(|f| f.folder);
	for fact in facts.iter().filter(|f| !f.folder) {
		if let Some(target) = pattern(fact) {
			add(&mut targets, target);
		} else if let Some(extension) = fact.path.extension().filter(|e| !e.is_empty()) {
			add(&mut extensions, format!(".{}", extension.to_string_lossy().to_lowercase()));
		}
	}
	let base = OrganizeRule { name: title.to_owned(), fence_id: Some(fence.to_owned()), ..Default::default() };
	let (mut rules, mut lines) = (Vec::new(), Vec::new());
	if !extensions.is_empty() || folders {
		rules.push(OrganizeRule { extensions: extensions.join("; "), match_folders: folders, ..base.clone() });
		if !extensions.is_empty() {
			lines.push(text::add_rule_extensions(&extensions));
		}
		if folders {
			lines.push(text::add_rule_folders().to_owned());
		}
	}
	if !targets.is_empty() {
		rules.push(OrganizeRule { target_patterns: targets.join("; "), ..base });
		lines.push(text::add_rule_targets(&targets));
	}
	(rules, lines)
}

/// 快捷方式按目标建规则：取目标的文件名，不是网页的网址取「协议://*」。不是快捷方式、读不出目标或者是普通网页时为空，改按扩展名。
fn pattern(fact: &Fact) -> Option<String> {
	let target = fact.target.as_deref()?;
	if fact.path.extension().is_some_and(|e| e.eq_ignore_ascii_case("lnk")) {
		let name = target.trim_end_matches(['\\', '/']).rsplit(['\\', '/']).next()?;
		return (!name.is_empty()).then(|| name.to_owned());
	}
	let (scheme, _) = target.split_once(':')?;
	let scheme = scheme.to_lowercase();
	let valid = scheme.starts_with(|c: char| c.is_ascii_alphabetic()) && scheme.chars().all(|c| c.is_ascii_alphanumeric() || "+-.".contains(c));
	(valid && !["http", "https", "file"].contains(&scheme.as_str())).then(|| format!("{scheme}://*"))
}

impl App {
	/// 图标右键菜单里的「高亮」。选中的都是同一种颜色时那一项打勾，不在预设里的勾在「自定义颜色」上。
	pub(super) fn highlight_entry(&self, offer: &mut Offer, paths: &[PathBuf]) -> Option<Entry> {
		let highlights = &self.desk.as_ref()?.settings.highlights;
		let now: Vec<Option<&String>> = paths.iter().map(|p| highlights.get(&p.to_string_lossy())).collect();
		let shared = now.first().copied().flatten().filter(|first| now.iter().all(|c| c.is_some_and(|c| same(c, first))));
		let mut entries: Vec<Entry> = COLORS
			.into_iter()
			.map(|(name, color)| Entry { swatch: swatch(color), ..offer.radio(name(), shared.is_some_and(|s| same(s, color)), Command::Highlight(paths.to_vec(), Some(color.to_owned()))) })
			.collect();
		let custom = shared.filter(|s| !COLORS.iter().any(|c| same(c.1, s)));
		let start = shared.map_or(COLORS[0].1, String::as_str).to_owned();
		entries.push(Entry { swatch: custom.and_then(|c| swatch(c)), ..offer.radio(text::menu_custom_color(), custom.is_some(), Command::PickHighlight(paths.to_vec(), start)) });
		entries.push(Entry::default());
		entries.push(when(now.iter().any(Option::is_some), offer.item(text::remove_highlight(), Command::Highlight(paths.to_vec(), None))));
		Some(open(text::menu_highlight(), entries))
	}

	/// 设上高亮，没有颜色就是取消。
	pub(super) fn set_highlight(&mut self, paths: &[PathBuf], color: Option<&str>) {
		self.change_highlights(|all| {
			for path in paths.iter().map(|p| p.to_string_lossy()) {
				match color {
					Some(color) => all.set(&path, color.to_owned()),
					None => {
						all.remove(&path);
					}
				}
			}
			true
		});
	}

	pub(super) fn pick_highlight(&mut self, paths: Vec<PathBuf>, start: &str) -> Result<()> {
		self.ask(Question::Color { start: swatch(start).unwrap_or_default() }, move |app, answer| {
			if let Answer::Color([r, g, b]) = answer {
				app.set_highlight(&paths, Some(&format!("#{r:02X}{g:02X}{b:02X}")));
			}
			Ok(())
		})
	}

	/// 文件或文件夹改了名。
	pub(super) fn rename_highlight(&mut self, from: &str, to: &str) {
		self.change_highlights(|all| rename(all, from, to));
	}

	/// `change` 返回有没有变。
	fn change_highlights(&mut self, change: impl FnOnce(&mut Pairs<String>) -> bool) {
		let Some(desk) = &mut self.desk else {
			return;
		};
		if change(&mut desk.settings.highlights) {
			desk.save_soon();
			desk.marks = read(&desk.settings.highlights);
			self.apply_marks();
		}
	}

	/// 各个图标换上现在的颜色。
	fn apply_marks(&mut self) {
		let marks = self.desk.as_ref().map(|d| d.marks.clone()).unwrap_or_default();
		let of = |item: &Item| item.path.as_ref().and_then(|p| marks.get(&fold(&p.to_string_lossy()))).copied();
		self.alter_items(|item| {
			let mark = of(item);
			std::mem::replace(&mut item.mark, mark) != mark
		});
	}

	/// 逐个改全部图标的样子，不影响占的范围。`change` 返回要不要重画。
	fn alter_items(&mut self, mut change: impl FnMut(&mut Item) -> bool) {
		for s in 0..self.screens.len() {
			self.dirty |= self.screens[s].loose.alter(&mut change);
			for f in 0..self.screens[s].fences.len() {
				let fence = &mut self.screens[s].fences[f];
				// 没有显示的只改，不用重画。
				let active = fence.active;
				for (t, tab) in fence.tabs.iter_mut().enumerate() {
					tab.unseen_mut(t == active).for_each(|item| {
						change(item);
					});
				}
				let changed: Vec<usize> = fence.tab_mut().group.items.iter_mut().enumerate().filter_map(|(i, item)| change(item).then_some(i)).collect();
				if !changed.is_empty() {
					let areas: Vec<Rect> = changed.into_iter().map(|i| self.cell(s, f, i)).filter(|r| !r.is_empty()).collect();
					self.refresh(s, f, Some(&areas));
				}
			}
		}
	}

	/// 飞过的图标全部落定以后，它们的高亮一起淡入。返回下次要看的时刻。
	pub(super) fn tend_marks(&mut self) -> Option<f64> {
		if !self.veiled || self.flying() {
			self.unveil = None;
			return None;
		}
		let at = now();
		let start = *self.unveil.get_or_insert(at);
		let veil = 1.0 - ((at - start) / REVEAL).min(1.0) as f32;
		let mut shown = false;
		let mut waiting = false;
		self.alter_items(|item| {
			if item.veil == 0.0 || item.away {
				waiting |= item.away;
				return false;
			}
			item.veil = if item.mark.is_some() { veil } else { 0.0 };
			shown |= item.mark.is_some();
			item.mark.is_some()
		});
		if shown && veil > 0.0 {
			return Some(at + FRAME);
		}
		(self.veiled, self.unveil) = (waiting, None);
		None
	}

	/// 「以后把这类文件都放到这里」：先在后台看看它们是什么。
	pub(super) fn add_rule(&mut self, number: usize, paths: Vec<PathBuf>) {
		if let Some(watcher) = &mut self.watcher {
			watcher.ask(Request::Survey { paths, purpose: Purpose::Rule(number) });
		}
	}

	/// 看完了，说清楚会加什么规则，用户同意就排在最前面。
	pub(super) fn confirm_rule(&mut self, number: usize, facts: &[Fact]) -> Result<()> {
		let Some(own) = self.settings_of(number) else {
			return Ok(());
		};
		let (rules, lines) = rules_from(facts, &own.title, &own.id);
		if rules.is_empty() {
			return self.tell(text::add_rule_title(), text::add_rule_no_type().to_owned());
		}
		let question = Question::Message {
			title: text::add_rule_title().to_owned(),
			text: text::add_rule_confirm(&own.title, &lines),
			buttons: vec![text::add_rule_button().to_owned(), text::cancel().to_owned()],
			probe: false,
		};
		self.ask(question, move |app, answer| {
			if let Some(desk) = app.desk.as_mut().filter(|_| answer == Answer::Button(0)) {
				log(format_args!("从图标右键菜单添加整理规则：{}", lines.join("；")));
				desk.settings.rules.splice(0..0, rules);
				desk.save_soon();
			}
			Ok(())
		})
	}
}

#[cfg(test)]
mod tests {
	use super::*;

	fn pairs(all: &[(&str, &str)]) -> Pairs<String> {
		Pairs(all.iter().map(|(k, v)| ((*k).to_owned(), (*v).to_owned())).collect())
	}

	#[test]
	fn highlights_follow_renames() {
		let mut all = pairs(&[(r"C:\桌面\A.txt", "1"), (r"C:\桌面\文件夹\里面.txt", "2"), (r"C:\桌面\文件夹2", "3")]);
		assert!(rename(&mut all, r"c:\桌面\a.txt", r"C:\桌面\b.txt"));
		assert!(rename(&mut all, r"C:\桌面\文件夹", r"D:\新"));
		assert!(!rename(&mut all, r"C:\桌面\没有", r"C:\桌面\有"));
		assert_eq!(all, pairs(&[(r"C:\桌面\b.txt", "1"), (r"D:\新\里面.txt", "2"), (r"C:\桌面\文件夹2", "3")]));
	}

	#[test]
	fn only_deleted_files_lose_their_highlight() {
		let mut all = pairs(&[(r"C:\桌面\在.txt", "1"), (r"C:\桌面\没了.txt", "2"), (r"E:\拔掉的\a.txt", "3"), ("::{645FF040}", "4")]);
		let there = [r"C:\桌面", r"C:\桌面\在.txt"].map(Path::new);
		assert!(prune(&mut all, |p| there.contains(&p)));
		assert_eq!(all, pairs(&[(r"C:\桌面\在.txt", "1"), (r"E:\拔掉的\a.txt", "3"), ("::{645FF040}", "4")]));
	}

	#[test]
	fn rules_come_from_extensions_folders_and_targets() {
		let fact = |path: &str, target: Option<&str>| Fact { path: path.into(), folder: !path.contains('.'), hidden: false, created: None, print: None, target: target.map(str::to_owned) };
		let all = [
			fact(r"C:\a.TXT", None),
			fact(r"C:\b.txt", None),
			fact(r"C:\文件夹", None),
			fact(r"C:\程序.lnk", Some(r"C:\Games\Play.exe")),
			fact(r"C:\盘.lnk", Some(r"D:\")),
			fact(r"C:\游戏.url", Some("steam://rungameid/1")),
			fact(r"C:\网页.url", Some("https://example.com")),
		];
		let (rules, lines) = rules_from(&all, "工作", "id");
		assert_eq!(rules.len(), 2);
		assert_eq!((rules[0].extensions.as_str(), rules[0].match_folders), (".txt; .url", true));
		assert_eq!(rules[1].target_patterns, "Play.exe; D:; steam://*");
		assert!(rules.iter().all(|r| r.name == "工作" && r.fence_id.as_deref() == Some("id")));
		assert_eq!(lines.len(), 3);
		assert!(rules_from(&[fact(r"C:\没有扩展名.", None)], "工作", "id").0.is_empty());
	}
}
