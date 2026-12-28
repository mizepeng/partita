//! 在隔离桌面和替身桌面上检查一键整理、自动整理和图标的飞行。只动自己生成的测试文件夹。

use std::os::windows::fs::FileTimesExt;
use std::time::SystemTime;

use windows::Win32::Graphics::Dxgi::IDXGISurface;
use windows::core::Interface;

use super::check::*;
use super::check_commands::{count, number};
use super::check_fences::*;
use super::*;
use crate::settings::rules::OrganizeRule;
use crate::text;

/// 在 `root` 下准备好测试用的桌面和配置：留一个快捷方式散放，另有几条按目标归类的规则。
pub fn prepare_organize(root: &Path) -> Result<Takeover> {
	let mut made = Ok(());
	let takeover = prepare_with(root, false, |settings| {
		let first = format!("{}.lnk", scene::FENCES[0].items[0]);
		settings.fences[0].members.retain(|m| !m.ends_with(&first));
		let rule = |name: &str, targets: &str, category: &str| OrganizeRule { name: name.to_owned(), target_patterns: targets.to_owned(), shortcut_category: category.to_owned(), ..Default::default() };
		settings.rules.splice(0..0, [rule("记事本", "notepad.exe", ""), rule("网址", "https://*", ""), rule("用不上", "", "没有的类别")]);
		made = std::fs::write(root.join("桌面").join("网站.url"), "[InternetShortcut]\r\nURL=https://example.com/\r\n");
	})?;
	made.map_err(failed)?;
	Ok(takeover)
}

fn grounded(app: &App) -> bool {
	let shown = |i: &Item| !i.away;
	!app.flying() && !app.organizer.busy() && desk(app).away.is_empty() && app.tabs().all(|t| t.group.items.iter().all(shown)) && app.screens.iter().all(|s| s.loose.icons().iter().all(|i| shown(&i.item)))
}

fn yes(app: &mut App, times: usize) {
	app.questions.clear();
	app.answers = std::iter::repeat_n(Answer::Button(0), times).collect();
}

/// 第几个问题写了什么。
fn asked(app: &App, index: usize) -> &str {
	match app.questions.get(index) {
		Some(Question::Message { text, .. }) => text,
		_ => "",
	}
}

fn exists(app: &App, title: &str) -> bool {
	app.tabs().any(|t| t.group.title == title)
}

/// 要求过的话，把飞行的图标存成图片，垫在浅色上看阴影。
fn sketch_flying(app: &App) -> Result<()> {
	let Some(folder) = &app.sketches else {
		return Ok(());
	};
	let look = app.screens[0].loose.look();
	let place = app.screens[0].loose.icons().iter().find_map(|i| i.item.icon).expect("图标取到了");
	let pad = (crate::flight::SHADOW * look.scale).round() as i32;
	let size = look.icon + 2 * pad;
	let layer = app.gpu.create_layer(size, size)?;
	app.painter.paint_flying_on(&layer.texture.cast::<IDXGISurface>()?, (0, 0), place, (look.icon, pad), look.scale, false)?;
	snapshot::save(&app.gpu, &layer, &folder.join("飞行的图标.png"))
}

pub fn organize() -> VecDeque<Step> {
	let check = Step::Check;
	let act = Step::Do;
	let mut steps = VecDeque::new();
	steps.extend(settled());
	steps.extend([
		check("分区里的图标从桌面原处起飞", |a| a.flying.iter().filter(|f| f.number() == Some(number(a, "工作"))).count() == 7 && tab(a, "工作").group.items.iter().all(|i| i.away), 0.5),
		check("全部落地，都显示出来", grounded, 4.0),
		act("一键整理，确认两次", |a| {
			sketch_flying(a)?;
			yes(a, 2);
			NOTED.set(count(a) as u64);
			a.organize();
			Ok(())
		}),
		check("先说有个类别不在分类表里，再问要不要开始", |a| a.questions.len() == 2 && asked(a, 0).contains("没有的类别") && asked(a, 1).contains("记事本：1 个"), 3.0),
		check("没轮到的留在桌面原处，已经归进分区", |a| {
			let Some(waiting) = a.boarding.back() else {
				return false;
			};
			let there = a.loose_picture(&waiting.key).is_some_and(|p| p.0 == waiting.from);
			there && a.tabs().find(|t| t.number == waiting.number).is_some_and(|t| t.group.items.iter().any(|i| i.away && flights::item_key(i) == waiting.key))
		}, 2.0),
		check("全部落地", grounded, 8.0),
		check("快捷方式按目标归类，其余按类型，桌面上不剩文件", |a| {
			let one = |title: &str| exists(a, title) && names(a, title).len() == 1;
			one("记事本") && names(a, "网址") == ["网站.url"] && !exists(a, "用不上") && names(a, text::rule_folders()).len() == 4 && names(a, text::rule_pictures()).iter().all(|n| n.ends_with(".bmp")) && count_loose(a) == 0
		}, 0.0),
		check("新分区互不重叠，规则记下了分区，先备份再整理", |a| {
			let rules = saved(a).rules;
			let noted = |name: &str| rules.iter().find(|r| r.name == name).and_then(|r| r.fence_id.clone());
			apart(a) && count(a) as u64 > NOTED.get() && noted("记事本").as_ref() == Some(&settings(a, "记事本").id) && noted("用不上").is_none() && desk(a).backups() == 1
		}, 3.0),
		act("再整理一次", |a| {
			yes(a, 1);
			a.organize();
			Ok(())
		}),
		check("说没有要整理的", |a| a.questions.len() == 2 && asked(a, 1) == text::tidy_up_nothing(), 2.0),
		act("删除图片分区", |a| {
			NOTED.set(names(a, text::rule_pictures()).len() as u64);
			yes(a, 1);
			let command = Command::Delete(number(a, text::rule_pictures()));
			a.run(command)
		}),
		check("图标起飞，桌面上先不画", |a| a.flying.len() as u64 == NOTED.get() && count_loose(a) as u64 == NOTED.get() && a.screens[0].loose.icons().iter().all(|i| i.item.away), 0.0),
		check("全部飞回桌面", |a| grounded(a) && clear(a), 3.0),
		act("只剩隐藏的标签有位置时整理进标签组", |a| {
			// 先把同名的分区换成组里没显示的标签。
			let id = settings(a, "后一个").id.clone();
			let desk = a.desk.as_mut().expect("接管着");
			desk.settings.rules.iter_mut().filter(|r| r.name == text::rule_pictures()).for_each(|r| r.fence_id = Some(id.clone()));
			yes(a, 2);
			a.organize();
			Ok(())
		}),
		check("切到那个标签，图标飞进去", |a| fence(a, "后一个").tab().group.title == "后一个" && a.flying.iter().any(|f| f.number() == Some(number(a, "后一个"))), 3.0),
		check("落在标签里", |a| grounded(a) && names(a, "后一个").len() as u64 == NOTED.get(), 4.0),
		act("关掉动画，打开自动整理，来了几个新文件", |a| {
			let desk = a.desk.as_mut().expect("接管着");
			(desk.settings.auto_organize, desk.settings.flight_animation) = (true, false);
			write(a, "新到.bmp")?;
			write(a, "下载中.zip.crdownload")?;
			write(a, "旧的.txt")?;
			let old = SystemTime::now() - Duration::from_hours(1);
			let file = std::fs::File::options().write(true).open(path(a, "旧的.txt")).map_err(failed)?;
			file.set_times(std::fs::FileTimes::new().set_created(old)).map_err(failed)
		}),
		check("先放在桌面上", |a| ["新到.bmp", "下载中.zip.crdownload", "旧的.txt"].iter().all(|n| loose(a, n).is_some()), 3.0),
		act("下载完成", |a| std::fs::rename(path(a, "下载中.zip.crdownload"), path(a, "下载中.zip")).map_err(failed)),
		check("内容稳定以后归类，不用飞", |a| has(a, "后一个", "新到.bmp") && has(a, text::rule_archives(), "下载中.zip") && a.flying.is_empty(), 14.0),
		check("从别处移来的旧文件不动", |a| loose(a, "旧的.txt").is_some() && a.organizer.settled(), 0.0),
		act("飞到一半显示器变了", |a| {
			a.desk.as_mut().expect("接管着").settings.flight_animation = true;
			yes(a, 1);
			let command = Command::Delete(number(a, text::rule_folders()));
			a.run(command)?;
			a.ground();
			Ok(())
		}),
		check("直接落地", |a| grounded(a) && a.tabs().all(|t| t.group.title != text::rule_folders()) && a.screens[0].loose.icons().iter().filter(|i| i.item.folder).count() == 4, 0.0),
		Step::Wait(1.5),
		Step::Quiet(0.5, 1.0),
		Step::Quit,
	]);
	steps
}
