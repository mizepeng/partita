//! 在隔离桌面上检查试用时的界面：托盘菜单和设置里不给开机启动、更新，最后从托盘结束试用。由 [`crate::trial::check`] 启动。

use super::check::*;
use super::check_settings::{look, shows, tap};
use super::*;
use crate::text::settings::{self as t, Page};

fn offers(app: &App, name: &str) -> bool {
	app.tray_entries().is_some_and(|(entries, _)| entries.iter().any(|e| e.text == name))
}

pub fn trying() -> VecDeque<Step> {
	let check = Step::Check;
	let act = Step::Do;
	let mut steps = VecDeque::from(settled());
	steps.extend([
		check("托盘菜单里没有开机启动和检查更新，退出写的是结束试用", |a| {
			offers(a, text::end_trial()) && [text::menu_exit(), text::menu_autostart(), text::check_for_updates()].iter().all(|name| !offers(a, name))
		}, 1.0),
		check("接管好以后说明怎么回到正式版", |a| a.notices.iter().any(|(title, said)| title == text::trying_title() && said == text::trying_text()), 3.0),
		act("打开设置的常规页", |a| {
			a.open_settings(Some(Page::General));
			look(a)
		}),
		check("说明开机启动在正式版里设置", |a| shows(a, &format!("文字：{}", t::auto_start_in_trial())), 3.0),
		act("换到关于页", |a| {
			tap(a, Page::About.name())?;
			look(a)
		}),
		check("说明新的试用版在正式版里下载，没有检查更新的按钮", |a| shows(a, &format!("文字：{}", t::update_in_trial())) && !shows(a, &format!("{}：按钮", t::check_update())), 3.0),
		act("从托盘结束试用", |a| {
			a.tell_panel(crate::panel::Sent::Close);
			a.probe = Box::leak(format!("choose:{}", text::end_trial()).into_boxed_str());
			a.tray_menu(blank(a));
			Ok(())
		}),
		// 上面应该已经退出了，走到这里就是没有。
		Step::Wait(5.0),
		check("结束试用以后退出", |_| false, 0.0),
		Step::Quit,
	]);
	steps
}
