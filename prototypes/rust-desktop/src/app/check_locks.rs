//! 在隔离桌面和替身桌面上检查分区密码锁：上锁、验证、到点锁上、换解锁方式和密码。Windows Hello 的结果由检查给，不弹真的验证框。只动自己生成的测试文件夹。

use super::check::*;
use super::check_commands::{choose, empty, number, yes};
use super::check_fences::*;
use super::check_settings::{finds, look, now as current, pick, probe, shows, tap};
use super::*;
use crate::hello::Hello;
use crate::panel::{Reply, Sent};
use crate::settings::FenceLockMethod;
use crate::text::lock as words;
use crate::text::settings::{self as t, Page};
use crate::ui::window::{Probe, Stroke};

/// 检查用的密码。
const FIRST: &str = "只供检查";
const SECOND: &str = "另一个";

pub fn prepare_locks(root: &Path) -> Result<Takeover> {
	prepare_with(root, false, |settings| {
		settings.fences[3].members = settings.fences[2].members.split_off(1);
		settings.fences[3].password_locked = true;
		settings.fence_lock_password = Some(crate::password::hash(FIRST));
		settings.fence_relock_seconds = 0.2;
	})
}

fn sealed(app: &App, title: &str) -> bool {
	app.sealed(number(app, title))
}

/// 在开着的对话框里填上这几个框，按回车。
fn enter(app: &mut App, boxes: &[(&'static str, &str)]) -> Result<()> {
	app.replies.clear();
	for (name, text) in boxes {
		app.tell_panel(Sent::Probe(Probe::Write((*name).to_owned(), (*text).to_owned())));
	}
	app.tell_panel(Sent::Probe(Probe::Press(Stroke { code: 0x0D, ..Default::default() })));
	look(app)
}

fn hello(app: &mut App, results: &[Hello]) {
	for &state in results {
		app.tell_panel(Sent::Reply(Some(Reply::Hello(state))));
	}
}

fn see(app: &mut App, name: &str) -> Result<()> {
	if let Some(folder) = app.sketches.clone() {
		app.tell_panel(Sent::Probe(Probe::Sketch(folder.join(format!("密码锁-{name}.png")))));
	}
	look(app)
}

/// 点锁着的内容正中。
fn knock(app: &mut App, title: &str) -> Result<()> {
	app.replies.clear();
	press(app, middle(fence(app, title).visible()))
}

/// 点标题栏上的密码锁按钮，`tab` 是第几个标签。
fn press_lock(app: &mut App, title: &str, tab: usize) -> Result<()> {
	app.replies.clear();
	let f = fence(app, title);
	let whole = f.whole();
	press(app, middle(f.locks[tab].expect("有密码锁按钮").offset(whole.left, whole.top)))
}

fn away(app: &App) -> Result<()> {
	leave(app)?;
	pointer::HELD.set(Some(blank(app)));
	Ok(())
}

fn asking(app: &App) -> bool {
	!app.panels.is_empty() && finds(app, |l| l.starts_with(words::password_current()))
}

pub fn locks() -> VecDeque<Step> {
	let check = Step::Check;
	let act = Step::Do;
	let mut steps = VecDeque::new();
	steps.push_back(act("鼠标放在空白处", |a| {
		pointer::HELD.set(Some(blank(a)));
		Ok(())
	}));
	steps.extend(settled());
	steps.extend([
		check("启动时有密码锁的锁着", |a| sealed(a, "后一个") && !sealed(a, "工作") && fence(a, "后一个").locks.iter().map(Option::is_some).eq([false, true]), 0.5),
		act("菜单里给一个分区上锁", |a| {
			let point = empty(a, "工作");
			choose(a, point, "choose:密码锁（验证后才显示内容）")
		}),
		check("马上锁上，存下来了", |a| sealed(a, "工作") && fence(a, "工作").locks[0].is_some() && saved(a).fences[0].password_locked && a.panels.is_empty(), 3.0),
		act("存图，往里面放一个图标", |a| {
			portrait(a, "工作", "密码锁-锁着")?;
			let at = a.places().into_iter().find(|p| p.home == Home::Desktop && a.item(*p).file).expect("有散放图标");
			NOTED.set(count_loose(a) as u64);
			let to = middle(fence(a, "工作").visible());
			carry(a, &[at], to);
			Ok(())
		}),
		Step::Wait(0.5),
		check("放不进去", |a| count_loose(a) as u64 == NOTED.get() && settings(a, "工作").members.len() == 8, 0.0),
		act("按筛选的快捷键", |a| {
			send(a, WM_MOUSEMOVE, middle(fence(a, "工作").visible()))?;
			a.open_filter(number(a, "工作"))
		}),
		check("筛选框打不开", |a| a.field.is_none(), 0.3),
		// 用密码解锁。
		act("点锁着的内容", |a| knock(a, "工作")),
		check("要密码", asking, 5.0),
		act("存图", |a| see(a, "要密码")),
		act("输错", |a| enter(a, &[(words::password_current(), SECOND)])),
		check("说不对，还锁着", |a| shows(a, &format!("文字：{}", words::password_wrong(false))) && sealed(a, "工作"), 3.0),
		act("存图", |a| see(a, "输错了")),
		act("输对", |a| enter(a, &[(words::password_current(), FIRST)])),
		check("对话框关了，内容露出来", |a| a.panels.is_empty() && !sealed(a, "工作"), 3.0),
		Step::Wait(1.0),
		check("鼠标在里面就一直开着", |a| !sealed(a, "工作"), 0.0),
		act("移开鼠标", |a| away(a)),
		check("一会儿就锁上", |a| sealed(a, "工作"), 0.8),
		act("再解开，鼠标先移开", |a| {
			knock(a, "工作")?;
			away(a)
		}),
		check("要密码", asking, 5.0),
		act("输对", |a| enter(a, &[(words::password_current(), FIRST)])),
		check("解开了", |a| !sealed(a, "工作"), 3.0),
		act("记下时间", |_| {
			NOTED.set((now() * 1000.0) as u64);
			Ok(())
		}),
		check("鼠标没回来，过几秒锁上", |a| sealed(a, "工作"), 7.0),
		check("等了大约 5 秒", |_| (now() * 1000.0) as u64 - NOTED.get() > 4000, 0.0),
		act("再解开", |a| knock(a, "工作")),
		check("要密码", asking, 5.0),
		act("输对", |a| enter(a, &[(words::password_current(), FIRST)])),
		check("解开了", |a| !sealed(a, "工作"), 3.0),
		act("点锁按钮", |a| press_lock(a, "工作", 0)),
		check("马上锁上", |a| sealed(a, "工作") && a.panels.is_empty(), 0.5),
		// 验证的时候改点别的。
		act("又要解开它", |a| press_lock(a, "工作", 0)),
		check("要密码", asking, 5.0),
		act("再点别的标签的锁", |a| press_lock(a, "后一个", 1)),
		check("切过去了，还是同一个对话框", |a| a.panels.len() == 1 && fence(a, "后一个").active == 1, 0.5),
		act("输对", |a| enter(a, &[(words::password_current(), FIRST)])),
		check("只解开最后点的", |a| !sealed(a, "后一个") && sealed(a, "工作"), 3.0),
		act("卷起它", |a| {
			let point = button_center(&a.screens[0], index(a, "后一个"), Button::Roll);
			press(a, point)
		}),
		check("卷起就锁上", |a| sealed(a, "后一个") && fence(a, "后一个").collapsed, 1.0),
		act("展开", |a| {
			let point = button_center(&a.screens[0], index(a, "后一个"), Button::Roll);
			press(a, point)
		}),
		check("还锁着", |a| still(a) && !fence(a, "后一个").collapsed && sealed(a, "后一个"), 1.0),
		act("锁着时取消密码锁", |a| {
			let point = empty(a, "工作");
			choose(a, point, "choose:密码锁（验证后才显示内容）")
		}),
		check("要先验证", asking, 5.0),
		act("按 Esc", |a| {
			away(a)?;
			probe(a, Probe::Press(Stroke { code: 0x1B, ..Default::default() }))
		}),
		check("没有取消", |a| a.panels.is_empty() && sealed(a, "工作") && settings(a, "工作").password_locked, 2.0),
		// 换成 Windows Hello。
		act("打开设置的隐私页", |a| {
			a.open_settings(Some(Page::Privacy));
			look(a)
		}),
		check("写着用密码解锁", |a| shows(a, &format!("{}：下拉 {}", t::lock_method_label(), t::lock_method_password())), 5.0),
		act("改用 Windows Hello", |a| pick(a, t::lock_method_label(), "Windows Hello")),
		check("先验证一次", |a| a.panels.len() == 2, 2.0),
		act("取消验证", |a| {
			hello(a, &[Hello::Ready, Hello::Canceled]);
			Ok(())
		}),
		check("没有换", |a| a.panels.len() == 1 && current(a).fence_lock_method == FenceLockMethod::Password, 3.0),
		act("再来一次", |a| pick(a, t::lock_method_label(), "Windows Hello")),
		check("又要验证", |a| a.panels.len() == 2, 2.0),
		act("通过", |a| {
			hello(a, &[Hello::Ready, Hello::Verified]);
			Ok(())
		}),
		check("换了，密码留作备用", |a| a.panels.len() == 1 && current(a).fence_lock_method == FenceLockMethod::WindowsHello && current(a).fence_lock_password.is_some(), 3.0),
		act("看一眼", |a| see(a, "设置")),
		check("设置里跟着变", |a| shows(a, &format!("{}：下拉 Windows Hello", t::lock_method_label())), 2.0),
		act("点锁着的内容", |a| knock(a, "工作")),
		check("开始验证", |a| a.panels.len() == 2, 2.0),
		act("通过", |a| {
			hello(a, &[Hello::Ready, Hello::Verified]);
			Ok(())
		}),
		check("解开了", |a| a.panels.len() == 1 && !sealed(a, "工作"), 3.0),
		act("锁上，再点", |a| {
			press_lock(a, "工作", 0)?;
			press_lock(a, "工作", 0)
		}),
		check("开始验证", |a| a.panels.len() == 2, 2.0),
		act("设备正忙", |a| {
			hello(a, &[Hello::Busy]);
			look(a)
		}),
		check("改要备用密码", |a| asking(a) && shows(a, &format!("文字：{}", words::use_backup(Hello::Busy))), 5.0),
		act("输对", |a| enter(a, &[(words::password_current(), FIRST)])),
		check("解开了", |a| a.panels.len() == 1 && !sealed(a, "工作"), 3.0),
		act("移开鼠标", |a| away(a)),
		// 换密码、清除密码。
		act("设置里改密码", |a| tap(a, t::fence_lock_password_button(true, true))),
		check("要三个框", |a| a.panels.len() == 2 && finds(a, |l| l.starts_with(words::password_confirm())), 5.0),
		act("两遍不一样", |a| enter(a, &[(words::password_current(), FIRST), (words::password_new(), SECOND), (words::password_confirm(), FIRST)])),
		check("说不一样", |a| shows(a, &format!("文字：{}", words::password_mismatch())), 3.0),
		act("存图", |a| see(a, "改密码")),
		act("记下原来的，填对", |a| {
			NOTED.set(current(a).fence_lock_password.as_ref().map_or(0, |p| p.len() as u64));
			enter(a, &[(words::password_confirm(), SECOND)])
		}),
		check("换成了新的", |a| a.panels.len() == 1 && current(a).fence_lock_password.as_ref().is_some_and(|p| crate::password::verify(SECOND, p) == Some(true)), 3.0),
		check("文件里没有明文", |a| std::fs::read_to_string(desk(a).store_folder().join("settings.json")).is_ok_and(|s| !s.contains(SECOND) && !s.contains(FIRST) && s.contains("FenceLockPassword")), 3.0),
		act("改回用密码", |a| pick(a, t::lock_method_label(), t::lock_method_password())),
		check("有密码就直接换", |a| current(a).fence_lock_method == FenceLockMethod::Password && a.panels.len() == 1, 3.0),
		act("清除密码", |a| tap(a, t::clear_password())),
		check("要先输现在的", |a| a.panels.len() == 2 && asking(a), 5.0),
		act("输对", |a| enter(a, &[(words::password_current(), SECOND)])),
		check("密码没了，各分区的锁也取消了", |a| {
			let s = current(a);
			a.panels.len() == 1 && s.fence_lock_password.is_none() && s.fences.iter().all(|f| !f.password_locked) && !sealed(a, "工作") && !sealed(a, "后一个")
		}, 3.0),
		act("关掉设置", |a| {
			probe(a, Probe::Press(Stroke { code: 0x1B, ..Default::default() }))?;
			a.tell_panel(Sent::Close);
			Ok(())
		}),
		check("关了", |a| a.panels.is_empty(), 2.0),
		act("没有密码时上锁", |a| {
			yes(a);
			let point = empty(a, "工作");
			choose(a, point, "choose:密码锁（验证后才显示内容）")
		}),
		check("先设一个", |a| finds(a, |l| l.starts_with(words::password_new())), 5.0),
		act("设好", |a| enter(a, &[(words::password_new(), FIRST), (words::password_confirm(), FIRST)])),
		check("设好就锁上了", |a| a.panels.is_empty() && sealed(a, "工作") && current(a).fence_lock_password.is_some(), 3.0),
		act("移开鼠标", |a| away(a)),
		Step::Wait(0.5),
		Step::Quiet(1.0, 1.0),
		Step::Quit,
	]);
	steps
}
