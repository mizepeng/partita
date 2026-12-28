//! 「整理规则」页。

use super::super::parts::*;
use super::general::switch;
use super::*;
use crate::settings::categories::Categories;
use crate::settings::rules::{OrganizeRule, has_extension};

/// 从快捷方式分类表里看到的。
#[derive(Default)]
pub struct Table {
	/// 表里有哪些类别。还没有这个文件或者读不出来时为空，不提示缺哪个。
	known: Option<Vec<String>>,
}

type Part = fn(&mut OrganizeRule) -> &mut String;

impl Window {
	/// 分类表可能刚在记事本里改过，进来和切回窗口时都重新看。
	pub(super) fn read_categories(&mut self) {
		self.rules.known = self.store.as_ref().map(Categories::new).filter(|c| c.file.exists()).and_then(|mut c| {
			c.refresh().ok()?;
			c.error.is_none().then(|| c.names().map(str::to_owned).collect())
		});
	}

	fn edit_rules(&mut self, change: impl FnOnce(&mut Vec<OrganizeRule>)) {
		self.settle();
		self.change(|s| change(&mut s.rules));
	}

	/// 整份默认规则，类别用分类表里实际有的。分类表读不出来时说明原因，不动现在的规则。
	pub(super) fn default_rules(&mut self) -> Option<Vec<OrganizeRule>> {
		let names = Categories::new(self.store.as_ref()?).for_new_rules(text::language());
		match names {
			Ok(names) => Some(OrganizeRule::defaults(names.iter().map(String::as_str))),
			Err(error) => {
				let file = self.state.folder.join("shortcut-categories.json");
				self.tell(t::reset_rules(), t::category_table_unreadable(&file.to_string_lossy(), &error));
				None
			}
		}
	}

	/// 新规则放在兜底规则前面，不然永远轮不到。
	fn add_rule(&mut self) {
		self.edit_rules(|rules| {
			let at = rules.iter().position(|r| r.is_fallback).unwrap_or(rules.len());
			rules.insert(at, OrganizeRule { name: t::new_rule_name().to_owned(), ..Default::default() });
		});
	}

	fn add_fallback(&mut self) {
		self.edit_rules(|rules| rules.extend(OrganizeRule::defaults([]).into_iter().filter(|r| r.is_fallback)));
	}

	/// 给还没有规则的类别各加一条，排在收快捷方式的规则前面：排在后面的话快捷方式先被那条收走。
	fn add_categories(&mut self) {
		self.settle();
		let Some(store) = &self.store else {
			return;
		};
		let mut table = Categories::new(store);
		let error = table.load(&self.settings.rules).err().map(|e| text::reason(&e)).or_else(|| table.error.clone());
		if let Some(error) = error {
			return self.tell(t::add_category_rules(), t::category_table_unreadable(&table.file.to_string_lossy(), &error));
		}
		let covered = |name: &str| self.settings.rules.iter().any(|r| text::same(r.shortcut_category.trim(), name));
		let added = OrganizeRule::for_categories(table.names().filter(|n| !covered(n)));
		if added.is_empty() {
			return self.tell(t::add_category_rules(), t::all_categories_have_rules());
		}
		self.edit_rules(|rules| {
			let shortcuts = rules.iter().position(|r| !r.is_fallback && has_extension(&r.extensions, Path::new("一.lnk")));
			let at = shortcuts.or_else(|| rules.iter().position(|r| r.is_fallback)).unwrap_or(rules.len());
			rules.splice(at..at, added);
		});
		self.read_categories();
	}

	/// 没有分类表就先生成，再用记事本打开。
	fn edit_categories(&mut self) {
		self.settle();
		let Some(store) = &self.store else {
			return;
		};
		let mut table = Categories::new(store);
		match table.load(&self.settings.rules) {
			Ok(()) => _ = self.open_with("notepad.exe", &format!("\"{}\"", table.file.display())),
			Err(error) => self.tell(t::edit_categories_title(), t::edit_categories_failed(&text::reason(&error))),
		}
		self.read_categories();
	}

	/// 规则里的一个输入框，离开才生效。
	fn rule_field(&self, index: usize, part: &str, hint: &str, tip: &str, now: &str, pick: Part) -> N {
		let shown = Field { text: now.to_owned(), hint: hint.to_owned(), lines: 1, ..Default::default() };
		let made = self.late_field(format!("rule {index} {part}"), &format!("{part} {}", index + 1), shown, move |w, text| {
			w.change(|s| {
				if let Some(rule) = s.rules.get_mut(index) {
					*pick(rule) = text.to_owned();
				}
			});
		});
		if tip.is_empty() { made } else { made.tip(tip) }
	}

	fn rule(&self, index: usize, rule: &OrganizeRule) -> N {
		let name = self.rule_field(index, "name", "", "", &rule.name, |r| &mut r.name).fixed(140.0).margin(0.0, 0.0, 8.0, 0.0);
		let fixed = if rule.is_fallback { Some(t::rule_fallback_hint()) } else { rule.match_folders.then(t::rule_folders_hint) };
		let kinds = match fixed {
			Some(words) => text(words).faint(0.7).margin(4.0, 0.0, 4.0, 0.0),
			None => self.rule_field(index, "extensions", t::rule_extensions_placeholder(), "", &rule.extensions, |r| &mut r.extensions),
		};
		let remove = icon_button('\u{E74D}', format!("{} {}", t::delete_rule(), index + 1), move |w: &mut Self| w.edit_rules(|rules| _ = rules.remove(index)));
		let first = row(vec![name, kinds.fill().at(Align::Center), remove.tip(t::delete_rule()).margin(8.0, 0.0, 0.0, 0.0).at(Align::Center)]);
		if rule.is_fallback {
			return card(first);
		}
		let more = row(vec![
			self.rule_field(index, "names", t::rule_name_placeholder(), t::rule_name_tip(), &rule.name_patterns, |r| &mut r.name_patterns).fill().margin(0.0, 0.0, 6.0, 0.0),
			self.rule_field(index, "targets", t::rule_target_placeholder(), t::rule_target_tip(), &rule.target_patterns, |r| &mut r.target_patterns).fill().margin(0.0, 0.0, 6.0, 0.0),
			self.rule_field(index, "category", t::rule_category_placeholder(), t::rule_category_tip(), &rule.shortcut_category, |r| &mut r.shortcut_category).fixed(140.0),
		]);
		let category = rule.shortcut_category.trim();
		let lost = !category.is_empty() && self.rules.known.as_ref().is_some_and(|known| !known.iter().any(|k| text::same(k, category)));
		// 第二行和扩展名那一格对齐，右边空出删除按钮的宽度。
		card(column(vec![first, more.margin(148.0, 6.0, 44.0, 0.0), caution(t::category_missing_hint()).aligned(Align::End).margin(148.0, 4.0, 44.0, 0.0).when(lost)]))
	}

	pub(super) fn rules_page(&self) -> Vec<N> {
		let rules = &self.settings.rules;
		let act = |name: &str, act: fn(&mut Self)| button(name, act);
		let mut page = vec![
			page_title(Page::Rules.name()),
			hint(t::rules_page_hint()),
			switch(t::auto_organize_label(), t::auto_organize_hint(), self.settings.auto_organize, |s, on| s.auto_organize = on).margin(0.0, 16.0, 0.0, 4.0),
			section(t::section_rule_list()),
		];
		page.extend(rules.iter().enumerate().map(|(i, rule)| self.rule(i, rule)));
		let changes = vec![
			act(text::add_rule_button(), Self::add_rule),
			act(t::add_fallback_rule(), Self::add_fallback).tip(t::add_fallback_rule_tip()).when(!rules.iter().any(|r| r.is_fallback)),
			act(t::reset_rules(), |w| {
				w.confirm(t::reset_rules(), t::reset_rules_confirm(), t::reset_page_button(), |w| {
					if let Some(rules) = w.default_rules() {
						w.edit_rules(|old| *old = rules);
					}
				});
			}),
			act(t::tidy_up_now(), |w| w.deed(Deed::TidyUp)),
		];
		let table = vec![act(t::add_category_rules(), Self::add_categories).tip(t::add_category_rules_tip()), act(t::edit_categories(), Self::edit_categories)];
		page.extend([
			wrap(changes, 8.0, 8.0).margin(0.0, 8.0, 0.0, 0.0),
			section(t::section_categories()),
			hint(t::categories_hint()),
			wrap(table, 8.0, 8.0).margin(0.0, 8.0, 0.0, 0.0),
		]);
		page
	}
}
