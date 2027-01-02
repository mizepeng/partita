//! 在隔离桌面和替身桌面上检查按类型排序：桌面分区、映射分区、子文件夹和标签。只动自己生成的测试文件夹。

use super::check::*;
use super::command::Change;
use super::*;
use crate::collate::Collator;
use crate::files::{ANY_FOLDER, KindName};
use crate::settings::SortField;
use crate::text::Language;

/// 名称和先后都是 WPF 版的，前一份是中文系统，后一份是英文系统。扩展名都是系统自带的或者没有程序认的，装了别的软件也不会变。
type Want = [&'static [&'static str]; 2];

/// 扩展名的先后是没有、dll、inf、lnk、txt、zzz，两种语言里都不是这样。
const FILES: Want = [
	&["设置.inf", "快捷.lnk", "9.txt", "10.txt", "无扩展名", "库.dll", ".gitignore", "未知.zzz"],
	&["库.dll", "无扩展名", ".gitignore", "设置.inf", "快捷.lnk", "9.txt", "10.txt", "未知.zzz"],
];

/// 子文件夹里的，都是别处没有的类型。
const INNER: Want = [&["甲.hlp", "乙.scr", "丙.sys", "丁.ocx"], &["丁.ocx", "甲.hlp", "乙.scr", "丙.sys"]];

/// 标签里的，也是别处没有的类型。
const TABBED: Want = [&["4.cpl", "2.reg", "3.msc", "1.ttf"], &["4.cpl", "3.msc", "2.reg", "1.ttf"]];

/// 文件夹的名称里有点，也不能当成扩展名。
const FOLDER: &str = "资料.zzz";
const JUNCTION: &str = "联接";

/// 新来的文件，类型也没有见过，中文、英文系统上都排在倒数第二。
const LATE: &str = "新来.cmd";

thread_local! {
	/// 内容已经齐了，次序却不对，哪怕只有一下。
	static STRAY: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

fn of(want: Want, language: Language) -> Vec<String> {
	want[usize::from(language == Language::English)].iter().map(|n| (*n).to_owned()).collect()
}

/// 在这个系统上该是什么样。
fn here(want: Want) -> Vec<String> {
	of(want, text::system_language())
}

/// 当作换了语言以后是哪一种。
fn other() -> Language {
	if text::system_language() == Language::Chinese { Language::English } else { Language::Chinese }
}

/// 「工作」和「映射」里是同样的文件，启动时就按类型排。映射的文件夹里另有一个子文件夹和一个联接。
pub fn prepare_sort(root: &Path) -> Result<Takeover> {
	let (desktop, library) = (root.join("桌面"), root.join("类型"));
	let mut made = Ok(());
	let takeover = prepare_with(root, false, |settings| {
		let key = |name: &str| desktop.join(name).to_string_lossy().into_owned();
		made = (|| {
			let link = PathBuf::from(&settings.fences[0].members[0]);
			std::fs::create_dir_all(library.join(FOLDER))?;
			std::fs::create_dir(desktop.join(FOLDER))?;
			for name in FILES[0] {
				for folder in [&desktop, &library] {
					if name.ends_with(".lnk") { std::fs::copy(&link, folder.join(name)).map(|_| ()) } else { std::fs::write(folder.join(name), "") }?;
				}
			}
			INNER[0].iter().try_for_each(|name| std::fs::write(library.join(FOLDER).join(name), ""))?;
			TABBED[0].iter().try_for_each(|name| std::fs::write(desktop.join(name), ""))?;
			std::process::Command::new("cmd").args(["/D", "/C", "mklink", "/J"]).arg(library.join(JUNCTION)).arg(library.join(FOLDER)).output().map(|_| ())
		})();
		settings.fences[0].members = FILES[0].iter().chain(&[FOLDER]).map(|n| key(n)).collect();
		settings.fences[1].folder_path = library.to_string_lossy().into_owned();
		settings.fences[2].members = TABBED[0].iter().map(|n| key(n)).collect();
		settings.fences[3].members.clear();
		for index in [0, 1] {
			(settings.fences[index].sort_by, settings.fences[index].sort_descending) = (SortField::Type, false);
		}
	})?;
	made.map_err(failed)?;
	Ok(takeover)
}

fn run(app: &mut App, title: &str, field: SortField, down: bool) -> Result<()> {
	STRAY.set(false);
	app.run(Command::Set(tab(app, title).number, Change::Sort(field, down)))
}

fn with(first: &[&str], rest: Vec<String>) -> Vec<String> {
	first.iter().map(|n| (*n).to_owned()).chain(rest).collect()
}

fn back(mut list: Vec<String>) -> Vec<String> {
	list.reverse();
	list
}

/// 排成了 `want`，中间也没有显示过别的次序。`before` 是还没动的时候的。
fn straight(app: &App, title: &str, want: &[String], before: &[String]) -> bool {
	let shown = names(app, title);
	if shown.len() == want.len() && shown != want && shown != before {
		STRAY.set(true);
	}
	shown == want && !STRAY.get()
}

/// 「映射」在这种语言的系统上排好的样子，文件夹在最前面。
fn portal(language: Language) -> Vec<String> {
	with(&[JUNCTION, FOLDER], of(FILES, language))
}

pub fn sorting_by_kind() -> VecDeque<Step> {
	let check = Step::Check;
	let act = Step::Do;
	let mut steps = VecDeque::new();
	steps.extend(settled());
	steps.extend([
		check("启动完，桌面分区按类型的名称排", |a| names(a, "工作") == with(&[FOLDER], here(FILES)), 0.0),
		check("映射分区也是，联接和文件夹在一起", |a| names(a, "映射") == portal(text::system_language()), 0.0),
		act("都倒着排", |a| run(a, "工作", SortField::Type, true).and_then(|()| run(a, "映射", SortField::Type, true))),
		check("桌面分区倒过来，文件夹还在前面", |a| names(a, "工作") == with(&[FOLDER], back(here(FILES))), 0.5),
		check("映射分区也是", |a| names(a, "映射") == with(&[FOLDER, JUNCTION], back(here(FILES))), 0.5),
		act("置顶一个，再正着排", |a| {
			a.run(Command::Pin(tab(a, "映射").number, vec!["无扩展名".to_owned()], true))?;
			run(a, "工作", SortField::Type, false).and_then(|()| run(a, "映射", SortField::Type, false))
		}),
		check("置顶的在文件夹前面，其余的不变", |a| names(a, "映射") == with(&["无扩展名"], portal(text::system_language()).into_iter().filter(|n| n != "无扩展名").collect()), 0.5),
		act("取消置顶", |a| a.run(Command::Pin(tab(a, "映射").number, vec!["无扩展名".to_owned()], false))),
		check("回到原来的次序", |a| names(a, "映射") == portal(text::system_language()) && names(a, "工作") == with(&[FOLDER], here(FILES)), 0.5),
		act("来一个没见过的类型", |a| {
			STRAY.set(false);
			std::fs::write(tab(a, "映射").group.folder.as_ref().expect("是映射分区").join(LATE), "").map_err(failed)
		}),
		check("直接排到该在的地方", |a| {
			let mut want = portal(text::system_language());
			want.insert(want.len() - 1, LATE.to_owned());
			straight(a, "映射", &want, &[])
		}, 3.0),
		act("拿走它，进子文件夹", |a| {
			STRAY.set(false);
			let folder = tab(a, "映射").group.folder.clone().expect("是映射分区");
			std::fs::remove_file(folder.join(LATE)).map_err(failed)?;
			let number = tab(a, "映射").number;
			a.navigate(number, Some(folder.join(FOLDER)));
			Ok(())
		}),
		check("子文件夹里也按类型，一出来就排好", |a| straight(a, "映射", &here(INNER), &[]), 3.0),
		act("返回上一级", |a| {
			let number = tab(a, "映射").number;
			a.navigate_up(number);
			Ok(())
		}),
		check("次序没有变", |a| names(a, "映射") == portal(text::system_language()), 3.0),
		check("标签里的按名称", |a| names(a, "前一个") == ["1.ttf", "2.reg", "3.msc", "4.cpl"], 0.0),
		act("改成按类型，倒着", |a| run(a, "前一个", SortField::Type, true)),
		check("都问到了再排，只动一次", |a| straight(a, "前一个", &back(here(TABBED)), &["1.ttf", "2.reg", "3.msc", "4.cpl"].map(str::to_owned)), 3.0),
		act("当作换了一种语言的系统", |a| {
			let (locale, kinds) = if other() == Language::English {
				("en-US", ["File folder", "File", "Application extension", "GITIGNORE File", "Setup Information", "Shortcut", "Text Document", "ZZZ File"])
			} else {
				("zh-CN", ["文件夹", "文件", "应用程序扩展", "GITIGNORE 文件", "安装信息", "快捷方式", "文本文档", "ZZZ 文件"])
			};
			let collator = Collator::new(locale);
			for (key, name) in [ANY_FOLDER, "", ".dll", ".gitignore", ".inf", ".lnk", ".txt", ".zzz"].into_iter().zip(kinds) {
				a.unsorted = true;
				a.name_kind(key.to_owned(), KindName { text: name.to_owned(), rank: collator.key(name) });
			}
			Ok(())
		}),
		check("按那种语言的名称排", |a| names(a, "映射") == portal(other()) && names(a, "工作") == with(&[FOLDER], of(FILES, other())), 0.5),
		Step::Wait(1.0),
		Step::Quiet(0.5, 1.0),
		Step::Quit,
	]);
	steps
}
