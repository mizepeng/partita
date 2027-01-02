//! 在隔离桌面和替身桌面上检查没有人动它的时候，主循环真的停下来等着，不空转。
//!
//! 主循环按最早的「下次时刻」等待。有一个停在了过去又不往前走，每次就只等 0 毫秒，一直占满一个核，别的检查看不出来。

use super::check::*;
use super::check_browse::{button, crumb, filtering, library, prepare_browse, typing};
use super::check_commands::{empty, number};
use super::check_fences::*;
use super::check_settings::over;
use super::*;
use crate::settings::store::Store;
use crate::text::settings::{self as t, Page};

/// 比现在的版本早的一个版本，启动时当作刚更新完。
const BEFORE: &str = "0.0.1";

/// 和 [`prepare_browse`] 一样，当作刚从旧版更新过来。
pub fn prepare_idle(root: &Path) -> Result<Takeover> {
	let takeover = prepare_browse(root)?;
	let store = Store::new(&takeover.data).map_err(failed)?;
	let mut settings = store.peek().map_err(failed)?;
	settings.last_run_version = Some(BEFORE.to_owned());
	store.save(&settings).map_err(failed)?;
	Ok(takeover)
}

/// 「书库」左边外面，隔这么远的空白桌面。
fn beside(app: &App, distance: i32) -> Point {
	let r = fence(app, "书库").visible();
	Point { x: r.left - distance, y: middle(r).y }
}

/// 鼠标在桌面上，不经过窗口消息。
fn rest(point: Point) -> Result<()> {
	pointer::HELD.set(Some(point));
	Ok(())
}

/// 鼠标停在分区里的这个位置。
fn enter(app: &App, point: Point) -> Result<()> {
	rest(point)?;
	send(app, WM_MOUSEMOVE, point)
}

/// 鼠标从分区里出来，到了这个位置。
fn exit(app: &App, point: Point) -> Result<()> {
	rest(point)?;
	unsafe { PostMessageW(Some(app.screens[0].input), WM_MOUSELEAVE, WPARAM(0), LPARAM(0)) }
}

/// 动效都做完了。
fn calm(app: &App) -> bool {
	!app.animating() && !app.dirty
}

pub fn idling() -> VecDeque<Step> {
	let check = Step::Check;
	let act = Step::Do;
	// 悬停提示、按钮淡出和收起都做完再量。
	let still = |what| [Step::Wait(1.0), check("动效做完了", calm, 3.0), Step::Still(what, 2.0)];
	let mut steps = VecDeque::new();
	steps.push_back(act("鼠标放在离分区很远的空白桌面上", |a| {
		pointer::WATCHED.set(true);
		rest(blank(a))
	}));
	steps.extend(settled());
	steps.push_back(check("当作刚更新完，提示过了", |a| !a.notices.is_empty(), 3.0));
	steps.extend(still("刚更新完第一次启动，鼠标离分区很远"));
	// 每 10 毫秒挪 10 像素，不停。
	steps.extend((0..40).flat_map(|_| [act("一路经过分区旁边", |a| {
		let point = pointer::HELD.get().filter(|p| *p != blank(a)).unwrap_or_else(|| beside(a, 200));
		rest(shift(point, if point.x < beside(a, 10).x { 10 } else { 0 }, -10))
	}), Step::Wait(0.01)]));
	steps.extend([act("走远", |a| rest(blank(a))), check("光没留下", |a| a.cursor.is_none(), 0.5)]);
	steps.extend(still("不停地经过分区旁边以后"));
	steps.extend([
		act("挪到分区外面 30 像素", |a| rest(beside(a, 30))),
		check("分区先亮起来", |a| a.pointer.is_none() && a.cursor == Some(beside(a, 30)), 1.0),
	]);
	steps.extend(still("鼠标停在分区旁边的空白桌面上"));
	steps.extend([
		act("停了一会儿再挪近一点", |a| rest(beside(a, 10))),
		check("光跟着过来", |a| a.cursor == Some(beside(a, 10)), 0.5),
	]);
	steps.extend(still("又停在分区旁边"));
	steps.extend([
		act("别的窗口盖住鼠标那里", |a| a.cover(70)),
		check("光没了", |a| a.cursor.is_none(), 0.5),
	]);
	steps.extend(still("鼠标那里被别的窗口盖住"));
	steps.extend([
		act("关掉那个窗口", |a| a.cover(0)),
		check("光又亮起来", |a| a.cursor == Some(beside(a, 10)), 0.5),
	]);
	steps.extend(still("关掉盖住的窗口以后"));
	steps.push_back(act("移进分区", |a| enter(a, empty(a, "书库"))));
	steps.extend(still("鼠标停在分区里"));
	steps.extend([
		act("移出来，又停在旁边", |a| exit(a, beside(a, 30))),
		check("光还在", |a| a.pointer.is_none() && a.cursor == Some(beside(a, 30)), 1.0),
	]);
	steps.extend(still("从分区里出来停在旁边"));
	steps.extend([act("走远", |a| rest(blank(a))), check("光没了", |a| a.cursor.is_none(), 0.5)]);
	steps.extend(still("走远以后"));
	steps.push_back(act("停在标题上", |a| enter(a, title(a, "书库"))));
	steps.extend(still("鼠标停在标题栏上"));
	steps.push_back(act("停在卷起按钮上", |a| enter(a, button_center(&a.screens[0], index(a, "书库"), Button::Roll))));
	steps.extend(still("鼠标停在标题栏的按钮上"));
	steps.extend([
		act("打开里面的文件夹", |a| {
			let (one, folder) = (number(a, "书库"), library(a).join("甲"));
			a.navigate(one, Some(folder.join("乙")));
			Ok(())
		}),
		check("标题上有路径", |a| fence(a, "书库").crumbs.iter().any(|c| c.text == "甲"), 5.0),
		act("停在路径的链接上", |a| enter(a, crumb(a, "书库", "甲"))),
	]);
	steps.extend(still("鼠标停在路径的链接上"));
	steps.extend([
		act("打开筛选框", |a| button(a, "书库", Button::Filter)),
		check("打开了", filtering, 1.0),
		act("输入", |a| typing(a, "二")),
		act("点别处", |a| press(a, middle(fence(a, "后一个").bounds))),
		check("输入框没了，标题上写着筛选文字", |a| a.field.is_none() && tab(a, "书库").typed.is_some(), 1.0),
		act("停在筛选文字上", |a| enter(a, title(a, "书库"))),
	]);
	steps.extend(still("鼠标停在筛选框上"));
	steps.extend([act("移开，打开设置", |a| {
		exit(a, blank(a))?;
		a.open_settings(Some(Page::About));
		Ok(())
	})]);
	steps.extend(still("开着设置窗口"));
	steps.push_back(act("鼠标停在设置窗口的按钮上", |a| over(a, t::feedback_button())));
	steps.extend(still("鼠标停在设置窗口的按钮上"));
	steps.push_back(act("鼠标停在设置窗口的链接上", |a| over(a, t::website_link())));
	steps.extend(still("鼠标停在设置窗口的链接上"));
	steps.extend([
		act("关掉设置", |a| {
			a.close_panels(|_| true);
			Ok(())
		}),
		check("关了", |a| a.panels.is_empty(), 2.0),
	]);
	steps.extend(still("关掉设置窗口以后"));
	steps.push_back(Step::Quit);
	steps
}
