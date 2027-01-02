//! 在隔离桌面和替身桌面上检查窗口层级：贴着桌面、跟着桌面上下、点击浮起和让位。
//!
//! 应用的窗口用本程序自己建的空窗口代替。隔离桌面上换不了前台，切换前台引起的让位没有检查到。

use windows::Win32::Foundation::E_FAIL;
use windows::Win32::UI::WindowsAndMessaging::{CallWindowProcW, GWLP_USERDATA, GWLP_WNDPROC, HWND_BOTTOM, IsWindowVisible, SW_SHOWMINNOACTIVE, SW_SHOWNOACTIVATE, WNDPROC};

use super::check::*;
use super::check_fences::*;
use super::check_peek::{kind, rows, toggle};
use super::*;
use crate::desktop::host;
use crate::hook::Seen;

thread_local! {
	/// 代替应用的窗口。
	static WINDOW: std::cell::Cell<HWND> = const { std::cell::Cell::new(HWND(std::ptr::null_mut())) };
	/// 多出来的亚克力窗口。
	static STRAY: std::cell::Cell<HWND> = const { std::cell::Cell::new(HWND(std::ptr::null_mut())) };
	/// 一说好插在它下面就不在原处了的窗口，是关掉还是提到最上面，和散放图标的窗口原来的过程。
	static FLEETING: std::cell::Cell<(HWND, bool, WNDPROC)> = const { std::cell::Cell::new((HWND(std::ptr::null_mut()), false, None)) };
}

pub(super) fn open_window(area: Rect) -> Result<()> {
	// 这一类窗口默认让鼠标穿过去，要加上 SS_NOTIFY 才挡得住。
	const SOLID: WINDOW_STYLE = WINDOW_STYLE(0x100);
	unsafe {
		let window = CreateWindowExW(WS_EX_NOACTIVATE, w!("Static"), w!("应用"), WS_POPUP | SOLID, area.left, area.top, area.width(), area.height(), None, None, None, None)?;
		WINDOW.set(window);
		SetWindowPos(window, Some(HWND_TOP), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_SHOWWINDOW)
	}
}

fn move_window(area: Rect) -> Result<()> {
	unsafe { SetWindowPos(WINDOW.get(), None, area.left, area.top, area.width(), area.height(), SWP_NOZORDER | SWP_NOACTIVATE) }
}

fn show_window(how: SHOW_WINDOW_CMD) {
	let _ = unsafe { ShowWindow(WINDOW.get(), how) };
}

/// 和显示桌面、再切回去以后的样子一样。这里不在前台，系统不让把窗口往上提，只能把另一个往下放。
fn show_desktop(on: bool) -> Result<()> {
	let desktop = host::find().expect("有替身桌面").host;
	let (window, after) = if on { (WINDOW.get(), desktop) } else { (desktop, HWND_BOTTOM) };
	unsafe { SetWindowPos(window, Some(after), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE) }
}

/// 从上往下数第几个。
fn rank(window: HWND) -> usize {
	let mut next = unsafe { GetTopWindow(None) };
	let mut count = 0;
	while let Ok(found) = next {
		if found == window {
			return count;
		}
		count += 1;
		next = unsafe { GetWindow(found, GW_HWNDNEXT) };
	}
	usize::MAX
}

fn on_top(window: HWND) -> bool {
	unsafe { GetWindowLongPtrW(window, GWL_EXSTYLE) as u32 & WS_EX_TOPMOST.0 != 0 }
}

fn taskbar() -> HWND {
	unsafe { windows::Win32::UI::WindowsAndMessaging::FindWindowW(w!("Shell_TrayWnd"), None) }.expect("有替身任务栏")
}

/// 贴着桌面的，或者盖住应用的那几个分区下面都垫着亚克力，正好和分区一样大，夹在 `above` 和 `below` 两个窗口之间。
fn backed(screen: &Screen, front: bool, above: HWND, below: HWND) -> bool {
	screen.fences.iter().filter(|f| f.lifted == front && !f.away()).all(|f| {
		f.acrylic().is_some_and(|a| {
			let (mut area, window) = (RECT::default(), a.window());
			let placed = unsafe { GetWindowRect(window, &mut area) }.is_ok() && Rect { left: area.left, top: area.top, right: area.right, bottom: area.bottom } == f.visible();
			placed && a.shown() == Some((f.visible(), 255)) && a.layer() == Some(front) && unsafe { IsWindowVisible(window) }.as_bool() && (rank(below) + 1..rank(above)).contains(&rank(window)) && on_top(window) == on_top(below)
		})
	})
}

/// 从下到上是桌面、散放图标、亚克力、分区那一对窗口，是不是在置顶那一层。
pub(super) fn above_desktop(app: &App, topmost: bool) -> bool {
	let desktop = host::find().expect("有替身桌面").host;
	app.screens.iter().all(|s| {
		let windows = [s.ground, s.canvas, s.input];
		windows.iter().all(|&w| unsafe { IsWindowVisible(w) }.as_bool() && rank(w) < rank(desktop) && on_top(w) == topmost && rank(w) > rank(taskbar())) && windows.is_sorted_by_key(|&w| std::cmp::Reverse(rank(w))) && backed(s, false, s.ground, s.canvas)
	})
}

fn under_window(app: &App) -> bool {
	let s = &app.screens[0];
	[s.ground, s.canvas, s.input].iter().all(|&w| rank(w) > rank(WINDOW.get()))
}

/// 盖住应用的那一对在应用上面、任务栏下面。
fn front_shown(app: &App) -> bool {
	let front = &app.screens[0].windows()[2..];
	front.iter().all(|&w| unsafe { IsWindowVisible(w) }.as_bool() && rank(w) < rank(WINDOW.get()) && rank(w) > rank(taskbar())) && backed(&app.screens[0], true, WINDOW.get(), front[0])
}

/// 「工作」露在应用外面的一处空白。
fn exposed(app: &App) -> Point {
	let r = fence(app, "工作").bounds;
	Point { x: r.left + 14, y: r.bottom - 14 }
}

/// 盖住「工作」的右边一大半。
pub(super) fn cover(app: &App) -> Rect {
	let r = fence(app, "工作").bounds;
	Rect { left: r.left + r.width() / 3, top: r.top - 40, right: r.right + 60, bottom: r.bottom + 60 }
}

pub(super) fn click_exposed(app: &App) -> Result<()> {
	let point = exposed(app);
	press(app, point)
}

fn raised(app: &App) -> bool {
	fence(app, "工作").lifted && app.raised.is_some() && front_shown(app)
}

fn lowered(app: &App) -> bool {
	!fence(app, "工作").lifted && app.raised.is_none()
}

pub(super) fn note_restacked(app: &mut App) -> Result<()> {
	NOTED.set(app.restacked);
	Ok(())
}

unsafe extern "system" fn fleeting(window: HWND, message: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
	let (other, closes, original) = FLEETING.get();
	let answer = unsafe { CallWindowProcW(original, window, message, wparam, lparam) };
	if message == WM_WINDOWPOSCHANGING && !other.is_invalid() && unsafe { (*(lparam.0 as *const WINDOWPOS)).hwndInsertAfter } == other {
		// 只有这一次。
		FLEETING.set((HWND::default(), closes, original));
		let _ = unsafe { if closes { DestroyWindow(other) } else { SetWindowPos(other, Some(HWND_TOP), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE) } };
		STRAY.set(other);
	}
	answer
}

/// 在应用下面、桌面上面开一个窗口，散放图标一说好插在它下面，它就关掉，或者提到最上面。
///
/// 别的程序随时会这样，退出速览时输入法和刚拿回前台的程序就是。
fn open_fleeting(app: &App, closes: bool) -> Result<()> {
	unsafe {
		let window = CreateWindowExW(WS_EX_NOACTIVATE, w!("Static"), w!("不在原处了"), WS_POPUP, 3000, 1500, 50, 50, None, None, None, None)?;
		SetWindowPos(window, Some(WINDOW.get()), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_SHOWWINDOW)?;
		let original = SetWindowLongPtrW(app.screens[0].ground, GWLP_WNDPROC, fleeting as *const () as isize);
		FLEETING.set((window, closes, std::mem::transmute::<isize, WNDPROC>(original)));
	}
	Ok(())
}

/// 那个窗口确实不在原处了。把散放图标的窗口恢复成原来的过程，那个窗口还在的话关掉。
fn fled(app: &App) -> Result<()> {
	let (waiting, _, original) = FLEETING.replace((HWND::default(), false, None));
	unsafe {
		SetWindowLongPtrW(app.screens[0].ground, GWLP_WNDPROC, original.map_or(0, |o| o as *const () as isize));
		let _ = DestroyWindow(STRAY.replace(HWND::default()));
	}
	if waiting.is_invalid() { Ok(()) } else { Err(Error::new(E_FAIL, "散放图标没有插在它下面")) }
}

/// 从 [`note_restacked`] 起没有再摆过。摆一次会引起一次次序变化，排不对又一直摆的话就停不下来。
pub(super) fn calm(app: &App) -> bool {
	app.restacked == NOTED.get()
}

pub fn layers() -> VecDeque<Step> {
	let check = Step::Check;
	let act = Step::Do;
	let mut steps = VecDeque::new();
	steps.extend(settled());
	steps.extend([
		check("没有别的窗口时，跟着桌面在任务栏的下面", |a| above_desktop(a, true), 1.0),
		// 只有几个窗口被挪开，别的还在位。光把那几个插回去，会插到还在位的上面，次序就乱了。
		act("散放图标和收消息的窗口还提在最上面，画布已经回到位", |a| {
			let s = &a.screens[0];
			[s.ground, s.input].into_iter().for_each(super::layers::top);
			Ok(())
		}),
		check("整组重新排好", |a| above_desktop(a, true), 1.0),
		act("记下摆过几次", note_restacked),
		Step::Wait(0.5),
		check("排好以后不反复摆", calm, 0.0),
		act("打开一个应用", |a| {
			// 底窗也算一个应用的窗口，会挡在桌面前面。
			let floor = unsafe { windows::Win32::UI::WindowsAndMessaging::FindWindowW(w!("PartitaFloor"), None)? };
			let _ = unsafe { ShowWindow(floor, SW_HIDE) };
			open_window(cover(a))
		}),
		check("让到应用下面", |a| above_desktop(a, false) && under_window(a), 1.0),
		act("显示桌面", |_| show_desktop(true)),
		check("跟着桌面盖住应用", |a| above_desktop(a, true) && !under_window(a), 1.0),
		act("再显示一次桌面", |_| show_desktop(true)),
		check("桌面盖不住分区", |a| above_desktop(a, true), 0.0),
		act("切回应用", |_| show_desktop(false)),
		check("又回到应用下面", |a| above_desktop(a, false) && under_window(a), 1.0),
		act("最小化应用", |_| {
			show_window(SW_SHOWMINNOACTIVE);
			Ok(())
		}),
		check("看不见别的窗口了，和显示桌面一样", |a| above_desktop(a, true), 1.0),
		act("还原应用", |_| {
			show_window(SW_SHOWNOACTIVATE);
			show_desktop(false)
		}),
		check("让到应用下面", |a| above_desktop(a, false) && under_window(a), 1.0),
		act("记下摆过几次", note_restacked),
		Step::Wait(0.5),
		check("在位置上时不反复摆", calm, 0.0),
		act("散放图标被单独挪到了分区上面", |a| {
			let (ground, flags) = (a.screens[0].ground, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
			exactly(|| unsafe { SetWindowPos(ground, Some(WINDOW.get()), 0, 0, 0, 0, flags) })
		}),
		check("又回到分区下面", |a| above_desktop(a, false) && under_window(a), 1.0),
		act("记下摆过几次", note_restacked),
		Step::Wait(0.5),
		check("排好以后不反复摆", calm, 0.0),
		// 摆到一半时别的窗口不在原处了。
		act("进入速览，搜一个图标", |a| {
			toggle(a)?;
			kind(a, "txt")
		}),
		check("有搜索结果", |a| !rows(a).is_empty(), 1.0),
		act("退出速览，同时有一个窗口正好关掉", |a| {
			open_fleeting(a, true)?;
			toggle(a)?;
			fled(a)
		}),
		check("散放图标、亚克力和分区都回到应用下面", |a| a.peeking.is_none() && above_desktop(a, false) && under_window(a), 1.0),
		act("再进一次，退出时有一个窗口正好提到最上面", |a| {
			toggle(a)?;
			open_fleeting(a, false)?;
			toggle(a)?;
			fled(a)
		}),
		check("都回到应用下面", |a| a.peeking.is_none() && above_desktop(a, false) && under_window(a), 1.0),
		act("记下摆过几次", note_restacked),
		Step::Wait(0.5),
		check("排好以后不反复摆", calm, 0.0),
		// 造一个怎么摆都不对的样子：散放图标下面多出一个不归它管的亚克力窗口。
		act("散放图标下面垫着一个多出来的亚克力窗口", |a| unsafe {
			let window = CreateWindowExW(WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW, w!("Static"), None, WS_POPUP, 3000, 1500, 50, 50, None, None, None, None)?;
			super::layers::back(window, false);
			STRAY.set(window);
			SetWindowPos(window, Some(a.screens[0].ground), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_SHOWWINDOW)
		}),
		Step::Wait(0.5),
		// 每轮三遍，头两轮隔四分之一秒。
		check("试过还是不对，就隔一阵再试", |a| (3..=6).contains(&(a.restacked - NOTED.get())) && a.stuck.is_some(), 0.0),
		act("别的窗口接连变了 20 次", |a| {
			(0..20).for_each(|_| a.shifted(Shift::Order));
			Ok(())
		}),
		check("不会跟着接连摆", |a| a.restacked - NOTED.get() <= 9, 0.0),
		Step::Wait(1.5),
		check("隔得越来越久", |a| a.restacked - NOTED.get() <= 12 && a.stuck.as_ref().is_some_and(|s| s.rounds >= 3), 0.0),
		// 没有别的窗口来提醒，到时候自己也会再看。
		act("多出来的那个不再算亚克力，谁也没有提醒", |_| {
			unsafe { SetWindowLongPtrW(STRAY.get(), GWLP_USERDATA, 0) };
			Ok(())
		}),
		check("自己发现次序已经对了", |a| a.stuck.is_none() && above_desktop(a, false) && under_window(a), 3.0),
		act("关掉多出来的", |_| unsafe { DestroyWindow(STRAY.replace(HWND::default())) }),
		// 点击浮起。
		act("点分区露出来的地方", |a| click_exposed(a)),
		check("整个分区浮到应用上面，任务栏还在它上面", |a| raised(a) && above_desktop(a, false) && under_window(a), 1.0),
		check("被挡住的地方也点得到", |a| ours(a, middle(fence(a, "工作").bounds)), 1.0),
		check("盖着应用的窗口只有分区那么大", |a| {
			let mut area = RECT::default();
			let _ = unsafe { GetWindowRect(a.screens[0].windows()[3], &mut area) };
			rect(area) == fence(a, "工作").visible() && screen_fillers(a).is_empty()
		}, 0.0),
		Step::Wait(0.7),
		check("鼠标还在上面就一直浮着", raised, 0.0),
		act("鼠标移开", |a| {
			pointer::HELD.set(Some(blank(a)));
			leave(a)
		}),
		check("过一会儿让位", lowered, 1.0),
		act("再点", |a| click_exposed(a)),
		check("又浮起来", raised, 1.0),
		act("按 Esc", |a| a.key(crate::keys::Key::Escape, Mods::default())),
		check("马上让位", lowered, 0.0),
		act("再点", |a| click_exposed(a)),
		check("又浮起来", raised, 1.0),
		act("点另一个分区", |a| {
			let point = title(a, "前一个");
			press(a, point)
		}),
		check("让位，没被挡住的那个不用浮", |a| lowered(a) && !fence(a, "前一个").lifted, 0.5),
		act("再点", |a| click_exposed(a)),
		check("又浮起来", raised, 1.0),
		act("点别的程序", |a| a.seen(Seen::Outside(Point { x: 3000, y: 1500 }))),
		check("马上让位", lowered, 0.0),
		act("按住标题栏，这时点了别的程序", |a| {
			let from = title(a, "工作");
			pull(a, from, shift(from, 3, 0))
		}),
		check("浮起来", raised, 1.0),
		act("点别的程序", |a| a.seen(Seen::Outside(Point { x: 3000, y: 1500 }))),
		Step::Wait(0.4),
		check("拖完之前不让", raised, 0.0),
		act("松手", |a| let_go(a)),
		check("松手以后让位", lowered, 1.0),
		act("关掉「点击分区时临时置顶」", |a| {
			a.desk.as_mut().expect("检查接管时一定有").settings.raise_fence_on_click = false;
			click_exposed(a)
		}),
		Step::Wait(0.2),
		check("点了也不浮", lowered, 0.0),
		act("鼠标移开", |a| {
			a.desk.as_mut().expect("检查接管时一定有").settings.raise_fence_on_click = true;
			pointer::HELD.set(Some(blank(a)));
			leave(a)
		}),
		// 临时展开的让位。
		act("卷起分区", |a| {
			let point = button_center(&a.screens[0], index(a, "映射"), Button::Roll);
			press(a, point)?;
			pointer::HELD.set(Some(blank(a)));
			leave(a)
		}),
		check("收成一条", |a| still(a) && fence(a, "映射").collapsed && a.over.is_none(), 2.0),
		act("鼠标移上去", |a| {
			let point = middle(fence(a, "映射").visible());
			send(a, WM_MOUSEMOVE, point)
		}),
		check("临时展开", |a| still(a) && fence(a, "映射").lifted, 2.0),
		act("打开一个图标", |a| {
			let at = inside(a, "映射", &names(a, "映射")[0]);
			a.open(at)
		}),
		check("不再盖住应用，还展开着", |a| !fence(a, "映射").lifted && !fence(a, "映射").collapsed, 0.0),
		Step::Wait(0.6),
		check("没有被盖住就不收", |a| !fence(a, "映射").collapsed, 0.0),
		act("打开的窗口盖住了它", |a| {
			let r = fence(a, "映射").visible();
			move_window(r)
		}),
		check("收起来", |a| still(a) && fence(a, "映射").collapsed && a.raised.is_none(), 2.0),
		act("关掉应用，前台换回桌面", |a| {
			unsafe { DestroyWindow(WINDOW.get())? };
			// 关掉窗口时系统只报前台变了，隔离桌面上没有前台，由这里代报。
			a.shifted(Shift::Foreground(host::find().expect("有替身桌面").host.0 as isize));
			Ok(())
		}),
		check("又进到置顶那一层", |a| above_desktop(a, true), 1.0),
		act("重启替身桌面", |a| restart_desktop(a)),
		check("重新藏起系统图标", |a| !list_visible() && desk(a).settled(), 8.0),
		check("散放图标、亚克力和分区的层次没有乱", |a| above_desktop(a, true), 3.0),
		Step::Wait(1.5),
		Step::Quit,
	]);
	steps
}
