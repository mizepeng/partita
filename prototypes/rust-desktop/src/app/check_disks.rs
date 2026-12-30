//! 在隔离桌面和替身桌面上检查 Windhawk 模组放的磁盘图标：名称、图标、菜单、打开、拖动，和不支持的操作。
//!
//! 图标是在快照里另加的，桌面上并没有。系统盘的卷只读出来看，不打开，也不写进日志。

use super::check::*;
use super::check_commands::choose;
use super::check_drops::{hover, mapped};
use super::check_fences::*;
use super::check_operations::first_loose;
use super::operations::holds_disk;
use super::*;
use crate::desktop::layout::Entry;
use crate::disk::{self, Disk};
use crate::keys::Key;
use crate::text::settings as t;
use crate::text::{fold, same};
use crate::transfer::{Keys, SHOWN};

/// 读得出卷的，和没有插着设备的。
fn letters() -> [char; 2] {
	let system = std::env::var("SystemDrive").ok().and_then(|d| d.chars().next()).unwrap_or('C');
	let empty = ('A'..='Z').rev().find(|&l| !Path::new(&disk::root(l)).exists()).expect("二十六个盘符不会都用上");
	[system, empty]
}

fn key(which: usize) -> PathBuf {
	disk::key_of(letters()[which]).into()
}

/// 在桌面上放两个磁盘图标。`again` 是当作换了设备，重新认一遍。
fn plant(app: &mut App, again: bool) {
	let snapshot = app.desk.as_mut().and_then(|d| d.snapshot.as_mut()).expect("已经接管");
	let spare: Vec<Point> = snapshot.items.iter().filter(|e| fold(&e.key).ends_with(".BMP")).map(|e| e.at).take(2).collect();
	for (which, letter) in letters().into_iter().enumerate() {
		let key = disk::key_of(letter);
		let known = snapshot.items.iter().position(|e| same(&e.key, &key));
		let disk = match known.and_then(|i| snapshot.items[i].disk.clone()) {
			Some(disk) if !again => disk,
			_ => Disk::new(letter, disk::read_volume(letter)),
		};
		let at = known.map_or(spare[which], |i| snapshot.items[i].at);
		let entry = Entry { name: disk.name(None), icon: Some(disk.version()), key, file: false, folder: true, at, can_rename: false, can_delete: false, hidden: false, disk: Some(disk) };
		match known {
			Some(index) => snapshot.items[index] = entry,
			None => snapshot.items.push(entry),
		}
	}
	app.lay_out();
}

fn at(app: &App, which: usize) -> At {
	app.find_item(&key(which)).expect("刚放进去")
}

/// 选中这个磁盘图标，再加上一个散放的文件。
fn mix(app: &mut App, which: usize) {
	plant(app, false);
	app.select(Some(at(app, which)), false);
	app.set_selected(first_loose(app, ".bmp"), true);
	(app.performed, app.invoked, app.questions) = Default::default();
}

/// 说了磁盘图标做不了，什么都没有动。
fn refused(app: &App) -> bool {
	let told = matches!(&app.questions[..], [Question::Message { title, text, .. }] if title == t::disk_icon() && text == t::disk_action_unavailable());
	told && app.performed.is_empty() && app.invoked.is_empty() && app.field.is_none()
}

/// 从本程序拖起选中的这些，停在 `to` 再松手。
fn carry(app: &mut App, from: At, to: Point) {
	let paths = app.gather(from);
	let start = center(app, from);
	app.begin_drag_out(from, &paths, start);
	hover(app, paths, to, Keys::default(), true);
}

fn owns(app: &App, title: &str, which: usize) -> bool {
	settings(app, title).members.iter().any(|m| Path::new(m) == key(which))
}

/// 最近弹出的菜单里的命令。
fn commands(app: &App) -> &[Command] {
	app.offered.back().map_or(&[], |o| &o.commands)
}

pub fn disks() -> VecDeque<Step> {
	let check = Step::Check;
	let act = Step::Do;
	let mut steps = VecDeque::new();
	steps.extend(settled());
	steps.extend([
		check("映射分区列出文件", |a| names(a, "映射").len() == 4, 3.0),
		act("桌面上多了两个磁盘图标", |a| {
			plant(a, false);
			Ok(())
		}),
		check("散放在桌面上，取到了图标", |a| (0..2).all(|i| a.find_item(&key(i)).is_some_and(|at| at.home == Home::Desktop && a.item(at).icon.is_some())), 5.0),
		check("读得出卷的用卷标加盘符，读不出的用通用的名称", |a| {
			let names: Vec<&str> = (0..2).map(|i| a.item(at(a, i)).name.as_str()).collect();
			names[0].ends_with(&format!(" ({})", letters()[0])) && names[1] == t::disk_icon()
		}, 0.0),
		// 菜单。
		act("在读得出卷的上面点右键，选打开", |a| {
			NOTED.set(a.opened as u64);
			let point = center(a, at(a, 0));
			choose(a, point, "choose:打开")
		}),
		check("交给资源管理器打开", |a| a.opened as u64 == NOTED.get() + 1 && a.popped.is_none(), 6.0),
		check("菜单里没有加整理规则", |a| !commands(a).is_empty() && !commands(a).iter().any(|c| matches!(c, Command::AddRule(..))), 0.0),
		act("在读不出卷的上面选打开", |a| {
			plant(a, false);
			NOTED.set(a.opened as u64);
			let point = center(a, at(a, 1));
			choose(a, point, "choose:打开")
		}),
		check("菜单弹出来了", |a| a.popped.is_some(), 3.0),
		Step::Wait(0.5),
		act("关掉菜单", |a| {
			a.close_menus();
			Ok(())
		}),
		check("「打开」是灰的，选不了", |a| a.popped.is_none() && a.opened as u64 == NOTED.get(), 3.0),
		act("再在读得出卷的上面选打开", |a| {
			plant(a, false);
			NOTED.set(a.opened as u64);
			let point = center(a, at(a, 0));
			choose(a, point, "choose:打开")
		}),
		check("菜单弹出来了", |a| a.popped.is_some(), 3.0),
		act("还没选，磁盘就换了", |a| {
			plant(a, true);
			Ok(())
		}),
		check("菜单关了", |a| a.popped.is_none(), 3.0),
		Step::Wait(0.3),
		check("选的命令不做", |a| a.opened as u64 == NOTED.get(), 0.0),
		// 和文件一起选中时不支持的操作。
		act("和一个文件一起选中，按 Delete", |a| {
			mix(a, 0);
			a.delete(false)
		}),
		check("说做不了，文件也没有动", refused, 0.0),
		act("复制", |a| {
			mix(a, 0);
			a.clip(false)
		}),
		check("说做不了", refused, 0.0),
		act("看属性", |a| {
			mix(a, 0);
			a.focus = None;
			a.key(Key::Properties, Mods::default())
		}),
		check("说做不了", refused, 0.0),
		act("按 F2", |a| {
			mix(a, 0);
			a.key(Key::Rename, Mods::default())
		}),
		check("什么也不发生", |a| a.field.is_none() && a.questions.is_empty(), 0.0),
		// 拖动。
		act("连同一个文件拖到映射分区", |a| {
			mix(a, 0);
			let (from, to) = (at(a, 0), middle(fence(a, "映射").bounds));
			carry(a, from, to);
			Ok(())
		}),
		check("放不进去，文件也留在原来的地方", |a| SHOWN.get() == (0, 0) && a.operating.is_empty() && a.find_item(&key(0)).is_some_and(|at| at.home == Home::Desktop) && names(a, "映射").len() == 4, 0.0),
		act("拖到散放的文件夹上", |a| {
			plant(a, false);
			let folder = a.screens[0].loose.icons().iter().position(|i| i.item.folder && i.item.file).expect("有散放的文件夹");
			let to = center(a, At { screen: 0, home: Home::Desktop, index: folder });
			a.select(Some(at(a, 0)), false);
			let from = at(a, 0);
			carry(a, from, to);
			Ok(())
		}),
		check("文件夹不接收，只在桌面上换位置", |a| SHOWN.get().0 == 2 && a.operating.is_empty() && a.find_item(&key(0)).is_some_and(|at| at.home == Home::Desktop), 0.0),
		act("从别的程序拖一个文件停在磁盘图标上", |a| {
			plant(a, false);
			let (paths, to) = (vec![mapped(a, "映射甲.txt")], center(a, at(a, 0)));
			hover(a, paths, to, Keys::default(), true);
			Ok(())
		}),
		check("磁盘图标不接收", |a| SHOWN.get() == (0, 0) && a.operating.is_empty() && a.aimed.is_none(), 0.0),
		act("拖进桌面分区", |a| {
			plant(a, false);
			let (from, to) = (at(a, 0), middle(fence(a, "工作").bounds));
			a.select(Some(from), false);
			carry(a, from, to);
			Ok(())
		}),
		check("归入这个分区", |a| SHOWN.get().0 == 2 && owns(a, "工作", 0) && a.operating.is_empty(), 0.5),
		act("在分区里的磁盘图标上停着一个文件", |a| {
			plant(a, false);
			let (paths, to) = (vec![mapped(a, "映射甲.txt")], center(a, at(a, 0)));
			hover(a, paths, to, Keys::default(), true);
			Ok(())
		}),
		check("不接收，也没有放进它所在的分区", |a| SHOWN.get() == (0, 0) && a.operating.is_empty() && names(a, "工作").len() == 9, 0.0),
		act("和分区里一个快捷方式一起点右键", |a| {
			plant(a, false);
			let disk = at(a, 0);
			a.select(Some(disk), false);
			let other = a.places().into_iter().find(|&p| p.home == disk.home && p != disk).expect("分区里还有别的");
			a.set_selected(other, true);
			let point = center(a, disk);
			choose(a, point, "choose:移出分区")
		}),
		check("两个都移出来了", |a| !owns(a, "工作", 0) && settings(a, "工作").members.len() == 7 && a.popped.is_none(), 6.0),
		check("菜单里有打开、移出和置顶，没有加整理规则", |a| {
			let has = |wanted: fn(&Command) -> bool| commands(a).iter().any(wanted);
			has(|c| matches!(c, Command::OpenItems(paths) if paths.len() == 2 && holds_disk(paths))) && has(|c| matches!(c, Command::MoveOut(..))) && has(|c| matches!(c, Command::Pin(..))) && !has(|c| matches!(c, Command::AddRule(..)))
		}, 0.0),
		act("一起打开两个磁盘和一个文件", |a| {
			plant(a, false);
			NOTED.set(a.opened as u64);
			let all = [at(a, 0), at(a, 1), first_loose(a, ".bmp")];
			a.open_all(&all)
		}),
		check("一起交出去，由子进程先核对", |a| a.opened as u64 == NOTED.get() + 3, 0.0),
		act("子进程说磁盘换了", |a| {
			a.questions.clear();
			let reporter = a.watcher.as_ref().expect("接管时一定有").reporter.clone();
			_ = reporter.send(Update::DiskChanged);
			Ok(())
		}),
		check("告诉用户", |a| matches!(&a.questions[..], [Question::Message { title, text, .. }] if title == crate::text::open_failed_title() && text == t::disk_changed()), 1.0),
		act("资源管理器重启", |a| {
			plant(a, false);
			let disk = a.disk(&key(0)).cloned().expect("刚放进去");
			a.desk.as_mut().expect("接管着").snapshot.iter_mut().flat_map(|s| &mut s.items).for_each(|e| e.disk = None);
			NOTED.set(u64::from(a.still_there(&[disk])));
			Ok(())
		}),
		check("原来的磁盘图标不能再用", |_| NOTED.get() == 0, 0.0),
		Step::Quit,
	]);
	steps
}
