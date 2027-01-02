//! 在隔离桌面和替身桌面上检查速览和搜索框。隔离桌面上没有别的程序，快捷键也不真的注册，打开图标只记次数。只动自己生成的测试文件夹。

use windows::Win32::UI::WindowsAndMessaging::GW_HWNDPREV;

use super::check::*;
use super::check_fences::*;
use super::check_settings::{finds, look, now as current, tap};
use super::search_box::{QUERY, SearchBox};
use super::*;
use crate::hotkey::Hotkey;
use crate::text::settings as t;
use crate::ui::window::{Probe, Stroke};

pub fn prepare_peek(root: &Path) -> Result<Takeover> {
	prepare_with(root, false, |settings| {
		// 「工作」藏着，「映射」没有标题栏，「后一个」设了密码。
		settings.fences[0].auto_hide = Some(true);
		settings.fences[0].rolled_up = true;
		settings.fences[1].show_title_bar = Some(false);
		settings.fences[3].members = settings.fences[2].members.split_off(1);
		settings.fences[3].password_locked = true;
		settings.peek_search_locked_zones = true;
		settings.fence_lock_password = Some("只供检查".to_owned());
		settings.auto_hide_reveal_delay = 100;
	})
}

pub(super) fn finder<R>(app: &App, act: impl FnOnce(&crate::ui::window::Window<SearchBox>) -> R) -> Option<R> {
	app.peeking.as_ref()?.finder.as_ref().map(act)
}

pub(super) fn rows(app: &App) -> Vec<String> {
	finder(app, |f| f.look(SearchBox::rows)).unwrap_or_default()
}

fn chosen(app: &App) -> String {
	finder(app, |f| f.look(SearchBox::chosen_row)).flatten().unwrap_or_default()
}

fn act_on(app: &App, probe: &Probe) -> Result<()> {
	finder(app, |f| f.probe(probe));
	Ok(())
}

pub(super) fn press(app: &App, code: u16, control: bool) -> Result<()> {
	act_on(app, &Probe::Press(Stroke { code, control, ..Default::default() }))
}

pub(super) fn key(app: &App, code: u16) -> Result<()> {
	press(app, code, false)
}

pub(super) fn kind(app: &App, text: &str) -> Result<()> {
	act_on(app, &Probe::Write(QUERY.to_owned(), text.to_owned()))
}

pub(super) fn picture(app: &App, name: &str) -> Result<()> {
	match &app.sketches {
		Some(folder) => act_on(app, &Probe::Sketch(folder.join(name).with_extension("png"))),
		None => Ok(()),
	}
}

/// `above` 排在 `below` 上面。
fn over(above: HWND, below: HWND) -> bool {
	let mut window = below;
	while let Ok(next) = unsafe { GetWindow(window, GW_HWNDPREV) } {
		if next == above {
			return true;
		}
		window = next;
	}
	false
}

fn shade(app: &App) -> Option<HWND> {
	app.peeking.as_ref()?.shade()
}

fn topmost(window: HWND) -> bool {
	WINDOW_EX_STYLE(unsafe { GetWindowLongPtrW(window, GWL_EXSTYLE) } as u32).contains(WS_EX_TOPMOST)
}

/// 从下到上依次是遮罩、散放图标、亚克力、分区、搜索框，都在置顶那一层。
fn layered(app: &App) -> bool {
	let (Some(shade), Some(box_)) = (shade(app), finder(app, |f| f.handle())) else {
		return false;
	};
	let s = &app.screens[0];
	let windows = [shade, s.ground, s.canvas, s.input, box_];
	let backs = s.backs().into_iter().filter(|&b| unsafe { IsWindowVisible(b) }.as_bool()).all(|b| topmost(b) && over(b, s.ground) && over(s.canvas, b));
	backs && windows.windows(2).all(|w| over(w[1], w[0])) && windows.into_iter().all(topmost)
}

pub(super) fn toggle(app: &mut App) -> Result<()> {
	app.hotkey(super::peek::PEEK_KEY);
	Ok(())
}

fn held(app: &App, id: i32) -> bool {
	app.tray.as_ref().is_some_and(|t| t.keys.borrow().contains_key(&id))
}

/// 搜索框里各行的位置都在分区外面，要找一个分区上、又在搜索框下面的点。
fn beneath(app: &App) -> Point {
	middle(fence(app, "映射").visible())
}

pub fn peek_and_search() -> VecDeque<Step> {
	let check = Step::Check;
	let act = Step::Do;
	let mut steps = VecDeque::new();
	steps.push_back(act("鼠标放在空白处", |a| {
		pointer::HELD.set(Some(blank(a)));
		Ok(())
	}));
	steps.extend(settled());
	steps.extend([
		check("启动时注册了速览的快捷键", |a| held(a, super::peek::PEEK_KEY) && !held(a, super::peek::ESCAPE_KEY) && a.notices.iter().all(|n| !n.0.contains("占用")), 1.0),
		check("平时藏着的藏着，没有标题栏的没有", |a| fence(a, "工作").away() && fence(a, "映射").style().bare, 1.0),
		Step::Wait(0.3),
		act("按快捷键", toggle),
		check("遮罩、分区、搜索框依次在最上面", layered, 0.5),
		check("藏着的分区和标题栏都露出来了", |a| !fence(a, "工作").away() && !fence(a, "映射").style().bare && held(a, super::peek::ESCAPE_KEY), 0.5),
		check("搜索框列出全部图标，锁着的分区里的不列", |a| {
			let rows = rows(a);
			rows.len() == 11 && rows[0] == "#全部" && chosen(a) == rows[1] && !rows.iter().any(|r| r.contains("后一个"))
		}, 0.5),
		Step::Wait(0.3),
		act("存图", |a| picture(a, "搜索框")),
		act("往下走一行", |a| key(a, 0x28)),
		check("选中第二行", |a| chosen(a) == rows(a)[2], 0.5),
		act("往上走两行", |a| key(a, 0x26).and_then(|()| key(a, 0x26))),
		check("从头走到了最后一行", |a| chosen(a) == *rows(a).last().unwrap(), 0.5),
		act("输入文字", |a| kind(a, "txt")),
		check("没有输入的不再列出来", |a| rows(a).iter().all(|r| !r.starts_with('#')), 0.5),
		act("输入锁着的分区里的名称", |a| {
			let name = Path::new(&settings(a, "后一个").members[0]).file_stem().unwrap().to_string_lossy().into_owned();
			kind(a, &name)
		}),
		check("输入以后找得到它", |a| rows(a).iter().any(|r| r.contains("后一个")), 0.5),
		act("输入找不到的", |a| kind(a, "没有这样的图标")),
		check("一行也没有", |a| rows(a).is_empty() && chosen(a).is_empty(), 0.5),
		Step::Wait(0.2),
		act("存图", |a| picture(a, "搜索框-没有结果")),
		act("清空", |a| kind(a, "")),
		check("又是全部图标", |a| rows(a).len() == 11, 0.5),
		// 在搜索框里打字以后，鼠标要再挪开几个像素才算到了分区上，等这次打字处理完再挪。
		Step::Wait(0.2),
		act("把鼠标移到分区上", |a| {
			pointer::HELD.set(Some(beneath(a)));
			send(a, WM_MOUSEMOVE, beneath(a))
		}),
		check("分区盖住搜索框", |a| {
			let front = a.screens[0].front_windows();
			fence(a, "映射").lifted && !front.is_empty() && finder(a, |f| front.iter().all(|&w| over(w, f.handle()))) == Some(true)
		}, 0.5),
		act("把鼠标移开", |a| {
			pointer::HELD.set(Some(blank(a)));
			leave(a)
		}),
		check("过一会儿搜索框回到上面", |a| !fence(a, "映射").lifted && finder(a, |f| a.screens[0].front_windows().iter().all(|&w| over(f.handle(), w))) == Some(true) && layered(a), 1.0),
		act("按 Esc 收起搜索框", |a| key(a, 0x1B)),
		check("搜索框没了，仍在速览", |a| a.peeking.is_some() && finder(a, |_| ()).is_none(), 0.5),
		act("按全局的 Esc", |a| {
			a.hotkey(super::peek::ESCAPE_KEY);
			Ok(())
		}),
		check("退出速览，分区回到桌面上面", |a| a.peeking.is_none() && shade(a).is_none() && !held(a, super::peek::ESCAPE_KEY) && fence(a, "映射").style().bare, 0.5),
		check("不再置顶，仍贴着桌面", |a| super::layers::describe_place().contains("桌面") && super::check_layers::above_desktop(a, true), 0.5),
		act("记下摆过几次窗口", super::check_layers::note_restacked),
		check("藏着的又藏起来", |a| fence(a, "工作").away(), 2.0),
		Step::Wait(0.5),
		check("退出以后不反复摆窗口", super::check_layers::calm, 0.0),
		act("再进一次，点遮罩", |a| {
			toggle(a)?;
			unsafe { PostMessageW(shade(a), WM_LBUTTONDOWN, WPARAM(0), LPARAM(0)) }
		}),
		check("退出了", |a| a.peeking.is_none(), 0.5),
		act("再进一次，按回车打开第一个", |a| {
			toggle(a)?;
			NOTED.set(a.opened as u64);
			key(a, 0x0D)
		}),
		check("打开了一个，速览结束", |a| a.opened as u64 == NOTED.get() + 1 && a.peeking.is_none(), 0.5),
		check("打开记录写进文件", |a| desk(a).store_folder().join("usage.json").exists(), 1.0),
		act("再进一次", toggle),
		check("刚打开的排在常用里", |a| {
			let rows = rows(a);
			rows.len() == 12 && rows[0] == "#常用" && rows[1].ends_with("常用") && rows[2] == "#全部"
		}, 0.5),
		Step::Wait(0.2),
		act("存图", |a| picture(a, "搜索框-常用")),
		act("锁屏", |a| {
			EVENTS.with_borrow_mut(|e| e.push_back(Event::Interrupted));
			let _ = a;
			Ok(())
		}),
		check("锁屏时退出", |a| a.peeking.is_none(), 0.5),
		act("再进一次，拖一个图标到桌面空白处", |a| {
			toggle(a)?;
			let (at, to) = (inside(a, "工作", &names(a, "工作")[0]), blank(a));
			carry(a, &[at], to);
			NOTED.set(u64::from(shade(a).is_none() && finder(a, |_| ()).is_none() && fence(a, "映射").lifted && a.peeking.is_some()));
			Ok(())
		}),
		check("拖的时候遮罩和搜索框让开，分区仍在上面", |_| NOTED.get() == 1, 0.0),
		check("松手以后退出速览", |a| a.peeking.is_none() && !fence(a, "映射").lifted && names(a, "工作").len() == 7, 1.0),
		act("设成不弹搜索框", |a| {
			a.desk.as_mut().expect("接管着").settings.peek_show_search = false;
			toggle(a)
		}),
		check("只有遮罩，键盘归小窗口", |a| shade(a).is_some() && finder(a, |_| ()).is_none() && focus::held() && screen_fillers(a).is_empty(), 0.5),
		act("按 End", |a| super::check_keyboard::key(a, 0x23)),
		Step::Wait(0.2),
		check("没有点分区时按键不管用", |a| selected(a) == 0, 0.0),
		act("点一下分区，再按 End", |a| {
			a.focus = Some(tab(a, "映射").number);
			super::check_keyboard::ask_to_activate(a.screens[0].input);
			super::check_keyboard::key(a, 0x23)
		}),
		check("管用了", |a| selected(a) == 1, 1.0),
		act("再按一次快捷键", toggle),
		check("也能退出", |a| a.peeking.is_none(), 0.5),
		act("再进一次，按 Alt+F4", |a| {
			toggle(a)?;
			unsafe { PostMessageW(Some(focus::window()), WM_SYSKEYDOWN, WPARAM(0x73), LPARAM(1 << 29)) }
		}),
		check("退出速览，程序还在", |a| a.peeking.is_none() && !a.quit, 0.5),
		act("不在速览时按 Alt+F4", |_| unsafe { PostMessageW(Some(focus::window()), WM_SYSKEYDOWN, WPARAM(0x73), LPARAM(1 << 29)) }),
		Step::Wait(0.2),
		check("什么也不发生", |a| a.peeking.is_none() && !a.quit, 0.0),
		act("快捷键被别的程序占用了，在设置里换一个", |a| {
			a.tray.as_ref().expect("接管着").taken.set(true);
			a.open_settings(None);
			look(a)
		}),
		check("设置窗口打开了", |a| finds(a, |l| l.contains(t::peek_hotkey_label())), 5.0),
		act("点录快捷键的框", |a| tap(a, t::peek_hotkey_label())),
		check("录的时候停用原来的", |a| a.recording && !held(a, super::peek::PEEK_KEY), 2.0),
		act("按下新的组合", |a| super::check_settings::probe(a, Probe::Press(Stroke { code: 0x50, control: true, alt: true, ..Default::default() }))),
		check("设置改了", |a| current(a).peek_hotkey == "Ctrl+Alt+P", 2.0),
		act("点别处", |a| tap(a, t::page_general())),
		check("录完了，提示被占用", |a| !a.recording && a.peek_taken && finds(a, |l| l.contains(&t::hotkey_in_use("Ctrl+Alt+P"))), 3.0),
		act("别的程序不占用了，再录一次", |a| {
			a.tray.as_ref().expect("接管着").taken.set(false);
			tap(a, t::peek_hotkey_label())
		}),
		check("又在录", |a| a.recording, 2.0),
		act("关掉设置窗口", |a| {
			a.tell_panel(crate::panel::Sent::Close);
			Ok(())
		}),
		check("关掉以后注册上了新的", |a| a.panels.is_empty() && !a.peek_taken && a.tray.as_ref().is_some_and(|t| t.keys.borrow().get(&super::peek::PEEK_KEY) == Hotkey::parse("Ctrl+Alt+P").as_ref()), 3.0),
		Step::Quiet(0.5, 1.0),
		Step::Quit,
	]);
	steps
}
