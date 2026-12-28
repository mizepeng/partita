//! 「使用说明」「致谢」「关于」三页。

use super::super::parts::*;
use super::super::supporter::Links;
use super::general::mark;
use super::*;

/// 致谢名单里的一个人。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Person {
	name: String,
	source: String,
	summary: String,
}

/// 名单和正式版用同一份，只取表格，按表头的列名找列。
const THANKS: &str = include_str!("../../../../../docs/THANKS.md");

const WEBSITE: &str = "https://mizepeng.github.io/partita/";
const ISSUES: &str = "https://github.com/mizepeng/partita/issues/new/choose";

pub fn people(text: &str) -> std::result::Result<Vec<Person>, String> {
	let cells = |row: &str| -> Vec<String> { row.trim_matches('|').split('|').map(|c| c.trim().to_owned()).collect() };
	let rows: Vec<&str> = text.lines().map(str::trim).filter(|l| l.starts_with('|')).collect();
	let [header, _, rows @ ..] = rows.as_slice() else {
		return Err("没有找到名单表格".into());
	};
	let header = cells(header);
	let column = |name: &str| header.iter().position(|h| h == name).ok_or_else(|| format!("表头里没有「{name}」这一列"));
	let (name, source, summary) = (column("昵称")?, column("来自")?, column("简述")?);
	let people = rows.iter().enumerate().map(|(i, row)| {
		let cells = cells(row);
		if cells.len() != header.len() || [name, source, summary].iter().any(|&c| cells[c].is_empty()) {
			return Err(format!("名单第 {} 行不完整：{row}", i + 1));
		}
		Ok(Person { name: cells[name].clone(), source: cells[source].clone(), summary: cells[summary].clone() })
	});
	let people = people.collect::<std::result::Result<Vec<_>, _>>()?;
	if people.is_empty() { Err("名单表格里没有人".into()) } else { Ok(people) }
}

impl Window {
	/// 名单读不出来时是原因，不显示成空的名单。
	fn people(&self) -> &std::result::Result<Vec<Person>, String> {
		self.credits.get_or_init(|| people(THANKS).inspect_err(|error| log(format_args!("读不出致谢名单：{error}"))))
	}

	pub(super) fn help(&self) -> Vec<N> {
		let dot = || stack(vec![nothing()]).fixed(5.0).tall(5.0).back(Back::Fill(Tone::Accent, false)).corner(2.5).margin(1.0, 8.0, 12.0, 0.0).at(Align::Start);
		let mut page = vec![page_title(Page::Help.name())];
		for (title, items) in t::help_sections() {
			let lines = items.into_iter().map(|item| row(vec![dot(), text(item).line_height(21.0).fill()]).margin(0.0, 4.0, 0.0, 4.0));
			page.extend([section(title), card(column(lines.collect()))]);
		}
		page
	}

	pub(super) fn credits_page(&self) -> Vec<N> {
		let mut page = vec![page_title(Page::Credits.name()), hint(t::credits_hint())];
		match self.people() {
			Err(error) => page.push(caution(t::thanks_load_failed(error)).margin(0.0, 12.0, 0.0, 0.0)),
			Ok(people) => {
				let person = |p: &Person| {
					let first = row(vec![text(&p.name).bold().trimmed().fill(), text(&p.source).faint(0.7).unwrapped().margin(8.0, 0.0, 0.0, 0.0)]);
					card(column(vec![first, hint(&p.summary)])).fill().at(Align::Stretch).margin(0.0, 0.0, 4.0, 4.0)
				};
				// 单数时最后一行右边空着。
				let pairs = people.chunks(2).map(|pair| row(vec![person(&pair[0]), pair.get(1).map_or_else(|| nothing().fill(), person)]));
				page.push(column(pairs.collect()).margin(0.0, 16.0, 0.0, 0.0));
			}
		}
		page
	}

	pub(super) fn about(&self) -> Vec<N> {
		let thanks = self.people().as_ref().map_or_else(|_| t::thanks_load_failed_link().to_owned(), |people| t::thanks_link(people.len()));
		let website: Act<Self> = Rc::new(|w: &mut Self| _ = w.open(&if text::language() == Language::Chinese { WEBSITE.to_owned() } else { format!("{WEBSITE}en/") }));
		let credits: Act<Self> = Rc::new(|w: &mut Self| w.go(Page::Credits));
		let links = linked(vec![
			(t::website_link().to_owned(), Some(website.clone())),
			(" · ".to_owned(), None),
			(thanks.clone(), Some(credits.clone())),
		]);
		let brand = row(vec![
			self.icon.as_ref().map_or_else(nothing, |icon| picture(icon.clone(), 56.0, 56.0)).at(Align::Center),
			column(vec![text(t::product_full_name()).size(18.0).bold(), hint(t::version_label(env!("CARGO_PKG_VERSION"))), links.margin(0.0, 4.0, 0.0, 0.0)]).fill().margin(16.0, 0.0, 0.0, 0.0).at(Align::Center),
		]);
		let folder = self.state.folder.to_string_lossy().into_owned();
		let auto = mark(t::auto_update_label(), t::auto_update_hint(), self.settings.auto_check_updates, |s, on| s.auto_check_updates = on);
		vec![
			page_title(Page::About.name()),
			self.support_card(card(brand), Links { website, thanks: (thanks, credits) }).margin(0.0, 12.0, 0.0, 4.0),
			self.activation(),
			section(t::section_updates()),
			card(auto),
			section(t::section_data()),
			card(beside(words(t::data_dir_label(), &folder), {
				let folder = folder.clone();
				button(t::open(), move |w: &mut Self| _ = w.open(&folder)).named(format!("{} · {}", t::open(), t::data_dir_label()))
			})),
			section(t::section_feedback()),
			card(beside(words(t::feedback_label(), t::feedback_hint()), button(t::feedback_button(), |w: &mut Self| _ = w.open(ISSUES)))),
		]
	}
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn everyone_in_the_list_is_thanked() {
		let people = people(THANKS).unwrap();
		assert!(people.len() >= 30);
		assert_eq!((people[0].name.as_str(), people[0].source.as_str()), ("lzk2652", "GitHub"));
	}

	#[test]
	fn broken_list_is_reported() {
		assert!(people("# 致谢").is_err());
		assert!(people("| 昵称 | 来自 |\n| --- | --- |\n| 甲 | 乙 |").is_err());
		assert!(people("| 昵称 | 来自 | 简述 |\n| --- | --- | --- |\n| 甲 | 乙 |").is_err());
		assert!(people("| 昵称 | 来自 | 简述 |\n| --- | --- | --- |\n| 甲 |  | 丙 |").is_err());
		// 列的次序可以换。
		let found = people("| 来自 | 简述 | 昵称 |\n| --- | --- | --- |\n| 乙 | 丙 | 甲 |").unwrap();
		assert_eq!(found, [Person { name: "甲".into(), source: "乙".into(), summary: "丙".into() }]);
	}
}
