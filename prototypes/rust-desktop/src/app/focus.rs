//! 接键盘的小窗口：1×1，看不见，鼠标穿得过去。点了分区和图标，前台和焦点都归它。
//!
//! 接鼠标的窗口和显示器一样大，让它当前台窗口，动态壁纸软件会以为有全屏的程序，把壁纸停下来。

use std::cell::Cell;

use windows::Win32::Foundation::E_FAIL;
use windows::Win32::Graphics::Gdi::{GetMonitorInfoW as monitor_info, MONITOR_DEFAULTTONEAREST, MonitorFromWindow};
use windows::Win32::UI::Input::Ime::{HIMC, ImmAssociateContext};
use windows::Win32::UI::Input::KeyboardAndMouse::{GetFocus, KEYEVENTF_KEYUP, SetActiveWindow, SetFocus, VK_F4, VK_F10, VK_LEFT, VK_NONAME, VK_RETURN, keybd_event};
use windows::core::HSTRING;

use super::*;
use crate::desktop::host::on_real_desktop;
use crate::keys;
use crate::reader;

thread_local! {
	/// 窗口过程里要用，那时候可能正占着 [`App`]。
	static WINDOW: Cell<HWND> = const { Cell::new(HWND(std::ptr::null_mut())) };
	/// 只占着键盘，按了什么都不管。不弹搜索框的速览用它挡住底下的程序。
	static DEAF: Cell<bool> = const { Cell::new(false) };
}

/// 小窗口，扔掉就关上。
pub(super) struct Focus(HWND);

impl Focus {
	pub(super) fn new() -> Result<Self> {
		if !WINDOW.get().is_invalid() {
			return Err(Error::new(E_FAIL, "接键盘的窗口已经有了"));
		}
		unsafe {
			let instance = GetModuleHandleW(None)?.into();
			let class = WNDCLASSW { lpfnWndProc: Some(procedure), hInstance: instance, lpszClassName: w!("PartitaRustFocus"), ..Default::default() };
			if RegisterClassW(&class) == 0 {
				return Err(Error::from_thread());
			}
			let style = WS_EX_TOOLWINDOW | WS_EX_LAYERED | WS_EX_TRANSPARENT;
			let window = CreateWindowExW(style, class.lpszClassName, &HSTRING::from(text::product()), WS_POPUP, 0, 0, 1, 1, None, None, Some(instance), None)?;
			let own = Self(window);
			SetLayeredWindowAttributes(window, COLORREF(0), 0, LWA_ALPHA)?;
			// 打字是用来找图标的，不经过输入法。
			ImmAssociateContext(window, HIMC::default());
			// 藏着的窗口当不了前台。
			let _ = ShowWindow(window, SW_SHOWNA);
			WINDOW.set(window);
			Ok(own)
		}
	}
}

impl std::ops::Drop for Focus {
	fn drop(&mut self) {
		WINDOW.set(HWND::default());
		let _ = unsafe { DestroyWindow(self.0) };
	}
}

pub(super) fn window() -> HWND {
	WINDOW.get()
}

/// 键盘正归这里。
pub(super) fn held() -> bool {
	let window = WINDOW.get();
	!window.is_invalid() && unsafe { GetFocus() } == window
}

/// 小窗口在屏幕上的位置。
pub(super) fn place() -> Point {
	let mut bounds = RECT::default();
	let _ = unsafe { GetWindowRect(WINDOW.get(), &mut bounds) };
	Point { x: bounds.left, y: bounds.top }
}

/// 点了接鼠标的窗口 `clicked`，接下来的按键归这里。
fn clicked(clicked: HWND) {
	let mut info = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
	let _ = unsafe { monitor_info(MonitorFromWindow(clicked, MONITOR_DEFAULTTONEAREST), &mut info) };
	take(rect(info.rcMonitor));
}

/// 接下来的按键归这里。`area` 是正在用的那个显示器：打开的程序会照前台窗口来挑显示器，小窗口要跟过去。
pub(super) fn take(area: Rect) {
	let window = WINDOW.get();
	DEAF.set(false);
	if window.is_invalid() {
		return;
	}
	unsafe {
		if place() != (Point { x: area.left, y: area.top }) {
			let _ = SetWindowPos(window, None, area.left, area.top, 0, 0, SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE);
		}
		if !on_real_desktop() {
			let _ = SetActiveWindow(window);
			let _ = SetFocus(Some(window));
			return;
		}
		if GetForegroundWindow() == window || SetForegroundWindow(window).as_bool() && GetForegroundWindow() == window {
			return;
		}
		// 系统只让最近有输入的程序换前台，发一个没人用的键就算有过。
		keybd_event(VK_NONAME.0 as u8, 0, KEYEVENTF_KEYUP, 0);
		if !SetForegroundWindow(window).as_bool() || GetForegroundWindow() != window {
			log(format_args!("点了分区，但没能让它收到按键，前台是 {:?}", crate::hook::class(GetForegroundWindow())));
		}
	}
}

/// 占住键盘，按了什么都不管，直到点了分区或者 [`listen`]。
pub(super) fn deafen(area: Rect) {
	take(area);
	DEAF.set(true);
}

pub(super) fn listen() {
	DEAF.set(false);
}

/// 点一下接鼠标的窗口时系统会来问要不要激活它。
pub(super) fn activate(window: HWND) -> LRESULT {
	clicked(window);
	LRESULT(MA_NOACTIVATE as isize)
}

/// 屏幕阅读器来问，或者要做一件事。两种窗口一样回答，不是这些消息的返回空。
pub(super) fn answer_reader(window: HWND, message: u32, wparam: WPARAM, lparam: LPARAM) -> Option<LRESULT> {
	match message {
		reader::ASKED => {
			let ask = unsafe { reader::Ask::take(lparam) };
			EVENTS.with_borrow_mut(|events| events.push_back(Event::Asked(window, ask)));
			Some(LRESULT(0))
		}
		WM_GETOBJECT if reader::asks(lparam) => {
			// 这里拿不到现在的样子，叫醒主循环去整理，问的那一边会等一会儿。
			let _ = unsafe { PostMessageW(Some(window), WM_NULL, WPARAM(0), LPARAM(0)) };
			Some(reader::answer(window, wparam, lparam, None).unwrap_or_default())
		}
		WM_DESTROY => {
			reader::forget(window);
			Some(LRESULT(0))
		}
		_ => None,
	}
}

unsafe extern "system" fn procedure(window: HWND, message: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
	let push = |event| EVENTS.with_borrow_mut(|events| events.push_back(event));
	if let Some(answer) = answer_reader(window, message, wparam, lparam) {
		return answer;
	}
	let code = wparam.0 as u16;
	match message {
		// 速览的遮罩不能激活，要关掉它的 Alt+F4 到了这里。
		WM_SYSKEYDOWN if DEAF.get() && code == VK_F4.0 => push(Event::PeekOver),
		WM_KEYDOWN | WM_SYSKEYDOWN if DEAF.get() => {}
		// 按住不放时，预览会开了又关，文件会打开好几次。
		WM_KEYDOWN | WM_SYSKEYDOWN if keys::is_once(code) && lparam.0 & 1 << 30 != 0 => {}
		WM_KEYDOWN => push(Event::Key(code)),
		// 吞掉 Alt+F4，分区不能被这样关掉。其余带 Alt 的归系统，只有这几个是本程序的。
		WM_SYSKEYDOWN if code == VK_F4.0 => {}
		WM_SYSKEYDOWN if [VK_RETURN, VK_LEFT, VK_F10].iter().any(|k| code == k.0) => push(Event::Key(code)),
		// 不吞掉的话，按 Alt+回车会响一声。
		WM_SYSCHAR => {}
		// 系统关掉了「悬停在非活动窗口上方时对其进行滚动」，滚轮就到这里来，要转给鼠标下面的那个。
		WM_MOUSEWHEEL => {
			let at = Point { x: i32::from(lparam.0 as i16), y: i32::from((lparam.0 >> 16) as i16) };
			let under = unsafe { WindowFromPoint(POINT { x: at.x, y: at.y }) };
			if layers::role(under) != 0 {
				push(Event::Wheel(under, at, i32::from((wparam.0 >> 16) as i16)));
			}
		}
		// 当了前台也不动层级。
		WM_WINDOWPOSCHANGING => unsafe { (*(lparam.0 as *mut WINDOWPOS)).flags |= SWP_NOZORDER },
		WM_CLOSE => push(Event::Quit),
		_ => return unsafe { DefWindowProcW(window, message, wparam, lparam) },
	}
	LRESULT(0)
}
