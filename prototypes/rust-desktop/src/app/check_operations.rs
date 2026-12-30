//! 在隔离桌面和替身桌面上检查改名、新建文件夹、删除和剪贴板。只动自己生成的测试文件夹。
//!
//! 删除、剪贴板和系统图标的命令会动到真实桌面，只核对要做什么，不真的做。

use windows::Win32::UI::Controls::{EM_REPLACESEL, EM_SETSEL};
use windows::Win32::UI::Input::KeyboardAndMouse::{VK_DELETE, VK_ESCAPE, VK_F2, VK_RETURN};
use windows::core::HSTRING;

use super::check::*;
use super::check_commands::{choose, empty, number, write, yes};
use super::check_fences::*;
use super::check_keyboard::key;
use super::command::Change as Set;
use super::edit::Purpose;
use super::operations::stem;
use super::*;
use crate::desktop::agent;
use crate::desktop::layout::Entry;
use crate::keys::Key;
use crate::operate::{Outcome, Task};
use crate::settings::SortField;
use crate::text::same;

/// 假装桌面上有的系统图标，名称是虚构的。
const SYSTEM: &str = "::{00000000-0000-0000-0000-000000000001}";

/// 这次运行的日志里有几行写着这个，菜单进程写的也在里面。
fn said(what: &str) -> usize {
	std::fs::read_to_string(crate::metrics::log_path()).unwrap_or_default().lines().filter(|l| l.contains(what)).count()
}

/// 有几次属性是核对清楚以后交出去的。
fn handed() -> usize {
	said("已经请资源管理器执行 properties")
}

/// 正在给哪个文件改名。
fn renaming(app: &App) -> Option<String> {
	match &app.field.as_ref()?.purpose {
		Purpose::Name(path) => Some(path.file_name()?.to_string_lossy().into_owned()),
		_ => None,
	}
}

/// 输入框开在这个图标的名称上，里面是显示的名称，只选中扩展名前面，画面上不再画原来的名称。
fn editing(app: &App, at: At) -> bool {
	let item = app.item(at);
	let Some(field) = app.field.as_ref().filter(|f| f.purpose == Purpose::Name(item.path.clone().unwrap_or_default())) else {
		return false;
	};
	let chosen = stem(&item.name, item.folder).unwrap_or(item.name.encode_utf16().count());
	let (cell, bounds) = (app.icon_area(at), field.bounds());
	item.editing && item.selected && selected(app) == 1 && field.text() == item.name && field.chosen() == (0, chosen) && bounds.left >= cell.left - 1 && bounds.right <= cell.right + 1 && bounds.top > cell.top
}

/// 名称正中。
fn on_name(app: &App, at: At) -> Point {
	middle(app.name_text(at))
}

/// 分区里第几个图标。
fn nth(app: &App, title: &str, index: usize) -> At {
	let (screen, fence, _) = app.locate(number(app, title));
	At { screen, home: Home::Fence(fence), index }
}

/// 散放的第一个文件，名称以 `kind` 结尾。
pub(super) fn first_loose(app: &App, kind: &str) -> At {
	let find = |i: &crate::loose::Loose| i.item.path.as_ref().is_some_and(|p| p.to_string_lossy().ends_with(kind));
	At { screen: 0, home: Home::Desktop, index: app.screens[0].loose.icons().iter().position(find).expect("有这种文件散放着") }
}

fn file(app: &App, at: At) -> String {
	app.item(at).path.as_ref().and_then(|p| p.file_name()).map_or(String::new(), |n| n.to_string_lossy().into_owned())
}

/// 映射的文件夹里的一个文件。
fn mapped(app: &App, name: &str) -> PathBuf {
	Path::new(&settings(app, "映射").folder_path).join(name)
}

/// 新的显示名称：显示着扩展名时要一起写上。
pub(super) fn typed(app: &App, at: At, name: &str) -> String {
	let path = app.item(at).path.clone().unwrap_or_default();
	let extension = path.extension().map_or(String::new(), |e| format!(".{}", e.to_string_lossy()));
	if app.item(at).name.ends_with(&extension) { format!("{name}{extension}") } else { name.to_owned() }
}

/// 像打字一样换掉全部内容。直接设置内容时，换行的编辑框不会说它变了。
fn put(app: &App, text: &str) -> Result<()> {
	let edit = app.field.as_ref().expect("输入框开着").edit();
	unsafe {
		SendMessageW(edit, EM_SETSEL, Some(WPARAM(0)), Some(LPARAM(-1)));
		SendMessageW(edit, EM_REPLACESEL, Some(WPARAM(1)), Some(LPARAM(HSTRING::from(text).as_ptr() as isize)));
	}
	Ok(())
}

fn escape(app: &App) -> Result<()> {
	unsafe { PostMessageW(Some(app.field.as_ref().expect("输入框开着").edit()), WM_KEYDOWN, WPARAM(usize::from(VK_ESCAPE.0)), LPARAM(0)) }
}

/// 在桌面上添一个假的系统图标，并选中它和映射分区外的一个散放文件。
fn mix(app: &mut App) {
	let snapshot = app.desk.as_mut().and_then(|d| d.snapshot.as_mut()).expect("已经接管");
	if snapshot.find(SYSTEM).is_none() {
		let at = snapshot.items[0].at;
		snapshot.items.push(Entry { key: SYSTEM.to_owned(), name: "虚构的系统图标".to_owned(), file: false, folder: false, at, icon: None, can_rename: true, can_delete: true, hidden: false, disk: None });
	}
	app.lay_out();
	app.select(None, false);
	let system = app.find_item(Path::new(SYSTEM)).expect("刚放进去");
	app.set_selected(system, true);
	app.set_selected(first_loose(app, ".bmp"), true);
	(app.performed, app.invoked, app.questions) = Default::default();
}

pub fn operations() -> VecDeque<Step> {
	let check = Step::Check;
	let act = Step::Do;
	let mut steps = VecDeque::new();
	steps.extend(settled());
	steps.extend([
		check("映射分区列出文件", |a| names(a, "映射").len() == 4, 3.0),
		// 映射分区。
		act("映射分区改成自定义排序，置顶一个，选中它按 F2", |a| {
			let number = number(a, "映射");
			a.run(Command::Set(number, Set::Sort(SortField::Custom, false)))?;
			a.run(Command::Pin(number, vec!["映射丙.txt".to_owned()], true))?;
			let at = inside(a, "映射", "映射丙.txt");
			a.focus = Some(number);
			a.select(Some(at), false);
			key(a, VK_F2.0)
		}),
		check("输入框开在名称上，只选中扩展名前面", |a| editing(a, inside(a, "映射", "映射丙.txt")), 1.0),
		act("存成图片", |a| sketch(a, "映射", "operations-editing")),
		act("写新名称，按回车", |a| {
			let text = typed(a, inside(a, "映射", "映射丙.txt"), "改了名");
			write(a, &text, VK_RETURN.0)
		}),
		check("文件改了名，还在第一个，仍然选中", |a| {
			let at = nth(a, "映射", 0);
			mapped(a, "改了名.txt").exists() && !mapped(a, "映射丙.txt").exists() && file(a, at) == "改了名.txt" && a.item(at).selected && !a.item(at).editing && names(a, "映射").len() == 4
		}, 5.0),
		check("置顶和次序跟着换了名称", |a| {
			let own = settings(a, "映射");
			own.pinned == ["改了名.txt"] && own.custom_order.iter().any(|k| k == "改了名.txt") && !own.custom_order.iter().any(|k| k == "映射丙.txt")
		}, 1.0),
		act("再按 F2，写了又按 Esc", |a| {
			key(a, VK_F2.0)?;
			Ok(())
		}),
		check("输入框开了", |a| renaming(a).is_some(), 1.0),
		act("写了按 Esc", |a| write(a, "不要这个", VK_ESCAPE.0)),
		check("没有改", |a| a.field.is_none() && mapped(a, "改了名.txt").exists() && !a.item(nth(a, "映射", 0)).editing, 1.0),
		act("再按 F2", |a| key(a, VK_F2.0)),
		check("输入框开了", |a| renaming(a).is_some(), 1.0),
		act("写不能用的字符", |a| {
			a.questions.clear();
			write(a, "甲?乙", VK_RETURN.0)
		}),
		check("说明哪些字符不能用，没有改", |a| {
			a.field.is_none() && matches!(a.questions.last(), Some(Question::Message { text, .. }) if text == text::rename_invalid_chars()) && mapped(a, "改了名.txt").exists()
		}, 1.0),
		act("再按 F2，写一个很长的名称", |a| key(a, VK_F2.0)),
		check("输入框开了", |a| renaming(a).is_some(), 1.0),
		act("写一个很长的名称", |a| {
			NOTED.set(a.field.as_ref().map_or(0, |f| f.bounds().height()) as u64);
			put(a, "一个写不进一行的很长很长的名称.txt")
		}),
		check("输入框换行变高", |a| a.field.as_ref().is_some_and(|f| f.bounds().height() as u64 > NOTED.get() * 3 / 2), 1.0),
		act("改短", |a| put(a, "短.txt")),
		check("又变回一行", |a| a.field.as_ref().is_some_and(|f| f.bounds().height() as u64 == NOTED.get()), 1.0),
		act("点分区空白处", |a| press(a, empty(a, "映射"))),
		check("写的算数", |a| a.field.is_none() && mapped(a, "短.txt").exists() && has(a, "映射", "短.txt") && !has(a, "映射", "改了名.txt"), 5.0),
		act("换成详细信息视图，再按 F2", |a| {
			let number = number(a, "映射");
			a.run(Command::Set(number, Set::View(crate::settings::FenceView::Details, None)))?;
			let at = inside(a, "映射", "短.txt");
			a.focus = Some(number);
			a.select(Some(at), false);
			key(a, VK_F2.0)
		}),
		check("输入框只在名称那一列", |a| editing(a, inside(a, "映射", "短.txt")) && a.field.as_ref().is_some_and(|f| f.bounds().width() < a.icon_area(nth(a, "映射", 0)).width() / 2 + 40), 1.0),
		act("放弃，换回图标视图", |a| {
			escape(a)?;
			let number = number(a, "映射");
			a.run(Command::Set(number, Set::View(crate::settings::FenceView::Icons, None)))
		}),
		check("收起了", |a| a.field.is_none(), 1.0),
		// 桌面分区。
		act("桌面分区里点第二个，按 F2", |a| {
			let at = nth(a, "前一个", 1);
			click(a, at, false)?;
			key(a, VK_F2.0)
		}),
		check("输入框开着", |a| editing(a, nth(a, "前一个", 1)), 1.0),
		act("写新名称，按回车", |a| {
			NOTED.set(names(a, "前一个").len() as u64);
			let text = typed(a, nth(a, "前一个", 1), "桌面分区里的");
			write(a, &text, VK_RETURN.0)
		}),
		check("留在分区里，仍然选中", |a| {
			has(a, "前一个", "桌面分区里的.txt") && path(a, "桌面分区里的.txt").exists() && names(a, "前一个").len() as u64 == NOTED.get() && {
				let at = inside(a, "前一个", "桌面分区里的.txt");
				a.item(at).selected && a.item(at).icon.is_some() && a.item(at).name.starts_with("桌面分区里的")
			}
		}, 5.0),
		check("成员写进配置", |a| saved(a).fences.iter().any(|f| f.title == "前一个" && f.members.iter().any(|m| m.ends_with("桌面分区里的.txt"))), 3.0),
		// 散放的。
		act("点散放的图标，按 F2", |a| {
			click(a, first_loose(a, ".bmp"), false)?;
			key(a, VK_F2.0)
		}),
		check("输入框开在桌面上", |a| editing(a, first_loose(a, ".bmp")), 1.0),
		act("写新名称，按回车", |a| {
			let at = first_loose(a, ".bmp");
			NOTED.set(count_loose(a) as u64);
			let text = typed(a, at, "散放的");
			write(a, &text, VK_RETURN.0)
		}),
		check("改了名，仍然选中", |a| loose(a, "散放的.bmp").is_some_and(|at| a.item(at).selected && a.item(at).icon.is_some() && !a.item(at).editing) && count_loose(a) as u64 == NOTED.get() && path(a, "散放的.bmp").exists(), 5.0),
		act("改名以前的列表晚到了", |a| {
			let mut late = desk(a).snapshot.clone().expect("已经接管");
			let entry = late.items.iter_mut().find(|e| e.key.ends_with("散放的.bmp")).expect("刚改的");
			entry.key = path(a, "原来的.bmp").to_string_lossy().into_owned();
			let (from, to) = (entry.key.clone(), path(a, "散放的.bmp").to_string_lossy().into_owned());
			let desk = a.desk.as_mut().expect("已经接管");
			// 真正的改名也记在里面，电脑忙的时候它的旧列表也可能晚到。
			desk.renames.push(crate::desktop::layout::Renamed { from, to, shown: "散放的.bmp".to_owned(), until: now() + 1.0 });
			let turn = desk.turns();
			a.told(turn, Some(agent::Event::Snapshot(late)));
			Ok(())
		}),
		check("画面不退回原来的名称", |a| loose(a, "散放的.bmp").is_some_and(|at| a.item(at).selected) && loose(a, "原来的.bmp").is_none(), 0.0),
		// 单击名称。
		act("点一下已经选中的图标的名称", |a| press(a, on_name(a, loose(a, "散放的.bmp").expect("刚改的")))),
		check("过了双击的时间开始改名", |a| loose(a, "散放的.bmp").is_some_and(|at| editing(a, at)), 1.5),
		act("放弃", |a| escape(a)),
		check("收起了", |a| a.field.is_none(), 1.0),
		act("点图标的图像", |a| {
			press(a, middle(a.screens[0].loose.picture(loose(a, "散放的.bmp").expect("还在").index)))
		}),
		Step::Wait(0.7),
		check("没有开始改名", |a| a.field.is_none() && a.name_click.is_none(), 0.0),
		act("双击名称", |a| {
			NOTED.set(a.opened as u64);
			let at = on_name(a, loose(a, "散放的.bmp").expect("还在"));
			press(a, at)?;
			send(a, WM_LBUTTONDBLCLK, at)?;
			send(a, WM_LBUTTONUP, at)
		}),
		Step::Wait(0.7),
		check("是打开，不是改名", |a| a.field.is_none() && a.opened as u64 == NOTED.get() + 1, 0.0),
		act("右键菜单里选重命名", |a| {
			let at = center(a, loose(a, "散放的.bmp").expect("还在"));
			choose(a, at, "verb:rename")
		}),
		check("输入框开着", |a| renaming(a).as_deref() == Some("散放的.bmp"), 6.0),
		act("放弃", |a| escape(a)),
		check("收起了", |a| a.field.is_none(), 1.0),
		// 新建文件夹。
		act("标题栏的菜单里选新建文件夹", |a| choose(a, title(a, "映射"), "choose:新建文件夹")),
		check("新文件夹出现，正在改名", |a| has(a, "映射", "新建文件夹") && editing(a, inside(a, "映射", "新建文件夹")), 6.0),
		act("写个名称", |a| write(a, "资料.库", VK_RETURN.0)),
		check("文件夹改了名", |a| mapped(a, "资料.库").is_dir() && has(a, "映射", "资料.库"), 5.0),
		act("在桌面分区里新建文件夹", |a| {
			let number = number(a, "工作");
			a.run(Command::NewFolder(number))
		}),
		check("直接出现在分区里，正在改名", |a| has(a, "工作", "新建文件夹") && loose(a, "新建文件夹").is_none() && editing(a, inside(a, "工作", "新建文件夹")), 6.0),
		act("不改，直接回车", |a| unsafe { PostMessageW(Some(a.field.as_ref().expect("开着").edit()), WM_KEYDOWN, WPARAM(usize::from(VK_RETURN.0)), LPARAM(0)) }),
		check("名称没变", |a| a.field.is_none() && path(a, "新建文件夹").is_dir() && has(a, "工作", "新建文件夹"), 1.0),
		act("当作资源管理器自己开始改名，图标还没出现", |a| {
			let turn = desk(a).turns();
			let key = path(a, "晚到的.txt").to_string_lossy().into_owned();
			a.told(turn, Some(agent::Event::Renaming(key)));
			super::check::write(a, "晚到的.txt")
		}),
		check("出现以后由本程序接着改名", |a| renaming(a).as_deref() == Some("晚到的.txt"), 5.0),
		act("放弃", |a| escape(a)),
		check("收起了", |a| a.field.is_none(), 1.0),
	]);
	steps.extend([
		// 重名。
		act("在同一个文件夹里复制", |a| {
			NOTED.set(0);
			let (one, folder) = (mapped(a, "映射甲.txt"), mapped(a, "资料.库"));
			std::fs::write(folder.join("里面的.txt"), "").map_err(failed)?;
			let into = PathBuf::from(&settings(a, "映射").folder_path);
			a.operate(Task::Copy { paths: vec![one, folder], folder: into }, |_, outcome| {
				let new = outcome.made.iter().all(|(from, to)| from != to && from.parent() == to.parent() && to.exists());
				NOTED.set(if new && !outcome.aborted { outcome.made.len() as u64 } else { 100 });
				Ok(())
			})
		}),
		check("自动取了新名称，只报告两项", |a| NOTED.get() == 2 && names(a, "映射").len() == 7, 6.0),
		// 删除。
		act("选中两个，按 Delete", |a| {
			let (one, two) = (inside(a, "映射", "短.txt"), inside(a, "映射", "映射甲.txt"));
			a.focus = Some(number(a, "映射"));
			a.select(Some(one), false);
			a.set_selected(two, true);
			key(a, VK_DELETE.0)
		}),
		check("要删的正好是这两个，进回收站", |a| {
			matches!(&a.performed[..], [Task::Delete { paths, erase: false, confirmed: false }] if paths.len() == 2 && paths.contains(&mapped(a, "短.txt")) && paths.contains(&mapped(a, "映射甲.txt"))) && a.questions.len() == 1
		}, 1.0),
		act("真实文件和系统图标一起删，问的时候取消", |a| {
			mix(a);
			a.key(Key::Erase, Mods::default())
		}),
		check("问了一次，什么也没做", |a| a.questions.len() == 1 && a.performed.is_empty() && a.invoked.is_empty(), 0.0),
		act("再来一次，点删除", |a| {
			mix(a);
			yes(a);
			a.outcomes.push_back(Outcome::default());
			a.key(Key::Erase, Mods::default())
		}),
		check("文件不再问一遍，系统图标用它自己的命令", |a| {
			matches!(&a.performed[..], [Task::Delete { paths, erase: true, confirmed: true }] if paths.len() == 1) && a.invoked == [("delete".to_owned(), vec![PathBuf::from(SYSTEM)])]
		}, 0.0),
		act("文件没删成", |a| {
			mix(a);
			yes(a);
			a.outcomes.push_back(Outcome { aborted: true, ..Default::default() });
			a.key(Key::Delete, Mods::default())
		}),
		check("系统图标也不动", |a| a.performed.len() == 1 && a.invoked.is_empty(), 0.0),
		act("给系统图标改名", |a| {
			mix(a);
			let at = a.find_item(Path::new(SYSTEM)).expect("刚放进去");
			a.begin_rename(at)?;
			write(a, "另起的名称", VK_RETURN.0)
		}),
		check("改显示的名称，路径不变", |a| matches!(&a.performed[..], [Task::Retitle { path, name }] if path == Path::new(SYSTEM) && name == "另起的名称"), 1.0),
		// 剪贴板。
		act("剪切", |a| {
			mix(a);
			a.key(Key::Cut, Mods::default())
		}),
		check("只剪切真实文件", |a| matches!(&a.performed[..], [Task::Clip { paths, cut: true }] if paths.len() == 1 && paths[0].is_absolute()), 0.0),
		act("复制", |a| {
			mix(a);
			a.key(Key::Copy, Mods::default())
		}),
		check("只复制真实文件", |a| matches!(&a.performed[..], [Task::Clip { paths, cut: false }] if paths.len() == 1), 0.0),
		act("当作剪贴板里有剪切的两个文件", |a| {
			let cut = [mapped(a, "短.txt"), path(a, "散放的.bmp")];
			a.show_cut(cut.iter().map(|p| text::fold(&p.to_string_lossy())).collect());
			sketch(a, "映射", "operations-cut")
		}),
		check("这两个变淡，别的不变", |a| a.places().iter().filter(|&&at| a.item(at).dim).count() == 2 && a.item(inside(a, "映射", "短.txt")).dim && loose(a, "散放的.bmp").is_some_and(|at| a.item(at).dim), 0.0),
		act("列表更新一次", |a| {
			std::fs::write(mapped(a, "又一个.txt"), "").map_err(failed)?;
			super::check::write(a, "又一个.txt")
		}),
		check("更新以后还是淡的", |a| has(a, "映射", "又一个.txt") && loose(a, "又一个.txt").is_some() && a.places().iter().filter(|&&at| a.item(at).dim).count() == 2, 5.0),
		act("剪贴板换了别的", |a| {
			a.show_cut(HashSet::new());
			Ok(())
		}),
		check("都恢复了", |a| a.places().iter().all(|&at| !a.item(at).dim), 0.0),
		act("在桌面分区里粘贴", |a| {
			a.performed.clear();
			let to = path(a, "又一个.txt");
			a.outcomes.push_back(Outcome { made: vec![(mapped(a, "又一个.txt"), to)], ..Default::default() });
			let number = number(a, "工作");
			a.run(Command::Paste(number))
		}),
		check("粘贴到桌面，新文件归入这个分区", |a| matches!(&a.performed[..], [Task::Paste { folder }] if *folder == desk(a).folders[0]) && has(a, "工作", "又一个.txt") && loose(a, "又一个.txt").is_none(), 1.0),
		act("在桌面上粘贴、撤销，再看属性", |a| {
			(a.invoked, a.focus) = (Vec::new(), None);
			let at = loose(a, "散放的.bmp").expect("还在");
			a.select(Some(at), false);
			[Key::Paste, Key::Undo, Key::Redo, Key::Properties].into_iter().try_for_each(|key| a.key(key, Mods::default()))
		}),
		check("前三样交给资源管理器，属性是选中的那个", |a| {
			let asked: Vec<&str> = a.invoked.iter().map(|i| i.0.as_str()).collect();
			asked == ["desktop 701A", "desktop 701B", "desktop 7020", "properties"] && a.invoked[3].1.iter().all(|p| same(&p.to_string_lossy(), &path(a, "散放的.bmp").to_string_lossy())) && a.invoked[3].1.len() == 1
		}, 0.0),
		// 系统菜单里的「打开」和「属性」。
		act("右键菜单里选打开", |a| {
			NOTED.set(a.opened as u64);
			let at = center(a, inside(a, "映射", "短.txt"));
			choose(a, at, "verb:open")
		}),
		check("交给主程序打开，和双击一样", |a| a.opened as u64 == NOTED.get() + 1 && a.popped.is_none(), 6.0),
		act("看一个文件的属性", |a| {
			let at = center(a, inside(a, "映射", "短.txt"));
			choose(a, at, "verb:properties")
		}),
		check("核对清楚，由外壳打开", |a| handed() == 1 && a.menus == 0, 12.0),
		act("看两个文件合起来的属性", |a| {
			let (one, two) = (inside(a, "映射", "短.txt"), inside(a, "映射", "又一个.txt"));
			a.select(Some(one), false);
			a.set_selected(two, true);
			let at = center(a, one);
			choose(a, at, "verb:properties")
		}),
		check("两个一起交出去", |a| handed() == 2 && a.menus == 0, 12.0),
		act("看文件夹自己的属性", |a| {
			let at = empty(a, "映射");
			choose(a, at, "verb:properties")
		}),
		check("是文件夹的，不是选中的那两个", |a| handed() == 3 && a.menus == 0, 12.0),
		act("看两个快捷方式合起来的属性", |a| {
			let all: Vec<At> = names(a, "工作").iter().filter(|n| n.ends_with(".lnk")).take(2).map(|n| inside(a, "工作", n)).collect();
			a.select(Some(all[0]), false);
			a.set_selected(all[1], true);
			let at = center(a, all[0]);
			choose(a, at, "verb:properties")
		}),
		check("对不上，由原来的菜单打开", |a| handed() == 3 && said("由原来的菜单执行 properties") == 1 && a.menus == 0, 12.0),
		check("文件操作的进程都正常结束", |a| a.operating.is_empty() && a.finished.2 == 0, 3.0),
		Step::Quit,
	]);
	steps
}
