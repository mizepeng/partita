//! 在隔离桌面上检查资源管理器右键菜单里的子菜单。真的开一个服务进程，像资源管理器那样跨进程来要，但不登记类、不装扩展包、不写注册表。

use super::check::*;
use super::check_commands::{count, exists};
use super::check_preview::change;
use super::*;
use crate::explorer_menu::check::{Spot, ask, desktop, heard};
use crate::settings::HideTarget;

pub fn prepare_explorer(root: &Path) -> Result<Takeover> {
	let takeover = prepare_with(root, false, |_| {})?;
	std::fs::create_dir_all(root.join("要映射的")).map_err(failed)?;
	Ok(takeover)
}

fn folder(app: &App, name: &str) -> PathBuf {
	desk(app).store_folder().parent().expect("数据在测试文件夹里").join(name)
}

/// 在桌面空白处右键，新版菜单那样只给站点。
fn at_desktop(choice: Option<&'static str>) -> Result<()> {
	ask(Spot::Site(desktop()), choice);
	Ok(())
}

fn is(lines: &[&str]) -> bool {
	let got = heard();
	if !got.is_empty() && got != lines && NOTED.replace(1) == 0 {
		log(format_args!("右键菜单和要求的不一样：{got:#?}"));
	}
	got == lines
}

/// 新读到的有一行是这样的。
fn has(line: &str) -> bool {
	heard().iter().any(|l| l == line)
}

pub fn explorer() -> VecDeque<Step> {
	let check = Step::Check;
	let act = Step::Do;
	let mut steps = VecDeque::new();
	steps.extend(settled());
	steps.extend([
		check("启动时登记过一次", |a| a.invoked.iter().filter(|i| i.0 == "explorer-menu true").count() == 1, 1.0),
		act("新式菜单", |_| {
			NOTED.set(0);
			at_desktop(None)
		}),
		check("双击隐藏的几项直接展开，分隔线单独占一项", |_| {
			is(&["格律|0|1|54873389|图标", ">新建分区|0|0||", ">新建文件夹映射分区…|0|0||", ">新建智能分区…|0|0||", ">一键整理桌面…|0|0||", ">|0|8||", ">双击桌面隐藏：图标和分区|24|0||", ">双击桌面隐藏：只有桌面图标|0|0||", ">双击桌面隐藏：只有分区|0|0||", ">|0|8||", ">隐私模式|0|0||", ">设置…|0|0||"])
		}, 5.0),
		act("「显示更多选项」", |_| {
			NOTED.set(0);
			ask(Spot::Inside(desktop()), None);
			Ok(())
		}),
		check("双击隐藏是下一级", |_| {
			is(&["格律|0|1|54873389|图标", ">新建分区|0|0||", ">新建文件夹映射分区…|0|0||", ">新建智能分区…|0|0||", ">一键整理桌面…|0|0||", ">双击桌面隐藏|0|33||", ">>图标和分区|24|0||", ">>只有桌面图标|0|0||", ">>只有分区|0|0||", ">隐私模式|0|0||", ">设置…|0|32||"])
		}, 5.0),
		act("别的文件夹的空白处", |a| {
			ask(Spot::Site(folder(a, "映射")), None);
			Ok(())
		}),
		check("不显示", |_| heard() == ["格律|2|1|54873389|图标"], 5.0),
		act("别的文件夹，给选中项", |a| {
			ask(Spot::Inside(folder(a, "映射")), None);
			Ok(())
		}),
		check("也不显示", |_| heard() == ["格律|2|1|54873389|图标"], 5.0),
		act("选中一个文件", |a| {
			ask(Spot::On(vec![folder(a, "映射").join("映射甲.txt")]), None);
			Ok(())
		}),
		check("文件夹的菜单不显示", |_| heard() == ["格律|2|1|8E0A5C1D|图标"], 5.0),
		act("选中文件和文件夹，点映射", |a| {
			NOTED.set(count(a) as u64);
			ask(Spot::On(vec![folder(a, "映射").join("映射甲.txt"), folder(a, "要映射的")]), Some("映射到桌面分区"));
			Ok(())
		}),
		check("菜单是这两项", |_| heard() == ["格律|0|1|8E0A5C1D|图标", ">映射到桌面分区|0|0|EAA4F2F7|图标", ">用这个文件夹新建智能分区|0|0|7E9F5D03|图标"], 5.0),
		check("只有文件夹映射成了分区", |a| count(a) as u64 == NOTED.get() + 1 && exists(a, "要映射的") && settings_folder(a, "要映射的") == folder(a, "要映射的"), 3.0),
		act("点新建分区", |a| {
			NOTED.set(count(a) as u64);
			at_desktop(Some("新建分区"))
		}),
		check("多了一个", |a| count(a) as u64 == NOTED.get() + 1, 5.0),
		act("点隐私模式", |a| {
			a.leave_field();
			at_desktop(Some("隐私模式"))
		}),
		check("打开了", |a| a.private(), 5.0),
		Step::Wait(0.8),
		act("再看一次", |_| at_desktop(None)),
		check("打着勾", |_| has(">隐私模式|8|0||"), 5.0),
		act("点只藏图标", |_| at_desktop(Some("双击桌面隐藏：只有桌面图标"))),
		check("设置改了", |a| desk(a).settings.double_click_target == HideTarget::Icons, 5.0),
		Step::Wait(0.8),
		act("关掉双击隐藏", |a| {
			change(a, |s| (s.double_click_to_hide, s.privacy_mode) = (false, false))?;
			at_desktop(None)
		}),
		check("三项都变灰，当前的还勾着", |_| has(">双击桌面隐藏：图标和分区|1|0||") && has(">双击桌面隐藏：只有桌面图标|25|0||") && has(">隐私模式|0|0||"), 5.0),
		act("换成英文", |a| {
			text::set_language(text::Language::English);
			a.stand();
			at_desktop(None)
		}),
		check("服务进程跟着用英文", |_| has("Partita|0|1|54873389|图标") && has(">New folder zone…|0|0||") && has(">Double-click to hide: Zones only|1|0||"), 5.0),
		act("在设置里关掉桌面右键菜单", |a| {
			text::set_language(text::Language::Chinese);
			change(a, |s| s.desktop_context_menu = false)
		}),
		check("撤掉登记", |a| a.invoked.last().is_some_and(|i| i.0 == "explorer-menu false"), 1.0),
		act("马上再右键", |_| at_desktop(None)),
		check("已经不显示了", |_| heard() == ["格律|2|1|54873389|图标"], 5.0),
		act("文件夹的菜单", |a| {
			ask(Spot::On(vec![folder(a, "要映射的")]), None);
			Ok(())
		}),
		check("和这个开关无关", |_| heard().len() == 3, 5.0),
		Step::Quit,
	]);
	steps
}

fn settings_folder(app: &App, title: &str) -> PathBuf {
	desk(app).settings.fences.iter().find(|f| f.title == title).map_or_else(PathBuf::new, |f| PathBuf::from(&f.folder_path))
}
