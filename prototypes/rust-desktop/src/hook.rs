//! 桌面空白处的鼠标和资源管理器桌面在前台时的键盘。规则与 WPF 版 `Core/DesktopMouseWatcher.cs` 一致。
//!
//! 图标列表藏起来以后，资源管理器自己的框选和快捷键都用不上了，由这里看着。鼠标只看不扣：右键菜单、别的软件的手势照常。
//! 每个鼠标事件都要等钩子返回才交给前台程序，所以钩子有自己的线程，用最高的优先级，用不到的消息连内容都不读。

use std::cell::RefCell;
use std::sync::atomic::{AtomicBool, Ordering};

use windows::Win32::Foundation::{HINSTANCE, HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::{GetCurrentThread, GetCurrentThreadId, SetThreadPriority, THREAD_PRIORITY_TIME_CRITICAL};
use windows::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, GetDoubleClickTime, VIRTUAL_KEY, VK_CONTROL, VK_LWIN, VK_MENU, VK_RWIN, VK_SHIFT};
use windows::Win32::UI::WindowsAndMessaging::{
	CallNextHookEx, DispatchMessageW, GA_ROOT, GUI_INMENUMODE, GUI_POPUPMENUMODE, GUITHREADINFO, GetAncestor, GetClassNameW, GetForegroundWindow, GetGUIThreadInfo, GetMessageW, GetSystemMetrics,
	GetWindowThreadProcessId, HHOOK, KBDLLHOOKSTRUCT, MSG, MSLLHOOKSTRUCT, PostThreadMessageW, SM_CXDOUBLECLK, SM_CXDRAG, SM_CYDOUBLECLK, SM_CYDRAG, SetWindowsHookExW, UnhookWindowsHookEx, WH_KEYBOARD_LL, WH_MOUSE_LL, WM_KEYDOWN,
	WM_KEYUP, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MBUTTONDOWN, WM_MOUSEMOVE, WM_QUIT, WM_RBUTTONDOWN, WM_RBUTTONUP, WM_SYSKEYDOWN, WM_SYSKEYUP, WM_XBUTTONDOWN, WindowFromPoint,
};
use windows::core::Result;

use crate::files::{Reporter, Update};
use crate::keys::{self, Key, Mods};
use crate::metrics::log;
use crate::model::Point;

/// 钩子看到的事，交给界面线程处理。
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Seen {
	/// 在桌面空白处按下，`add` 是按着 Ctrl 或 Shift，`twice` 是双击的第二下。
	Pressed { right: bool, at: Point, add: bool, twice: bool },
	/// 按着挪开了，开始框选。
	Banding { right: bool },
	/// 松开了。
	Released { right: bool, at: Point, alt: bool },
	Key(Key, Mods),
	/// 空格没有接下来，留给了资源管理器。
	Spared,
	Letter(char),
	/// 有分区浮在应用上面时，在别的程序的窗口上按下了鼠标。
	Outside(Point),
}

/// 有分区浮在应用上面，要知道鼠标按在了哪里。
pub static OUTSIDE: AtomicBool = AtomicBool::new(false);

/// 选中了能预览的文件，预览工具也能用，桌面在前台时的空格归本程序。不然留给资源管理器。
pub static SPACE: AtomicBool = AtomicBool::new(false);

/// 鼠标在桌面空白处按下以后到松开之前。
#[derive(Default)]
struct Watch {
	/// 按着右键没有、按下的位置、挪开了没有。
	held: Option<(bool, Point, bool)>,
	/// 上一次在桌面空白处按下左键的时刻和位置。双击以后重新算起。
	last: Option<(u32, Point)>,
}

/// 系统设置里的几个限度。
#[derive(Clone, Copy)]
struct Limits {
	/// 按着挪开这么远才算拖动。
	drag: (i32, i32),
	/// 双击的两下最多隔多少毫秒、离多远。
	time: u32,
	double: (i32, i32),
}

impl Limits {
	fn read() -> Self {
		unsafe {
			Self {
				drag: (GetSystemMetrics(SM_CXDRAG), GetSystemMetrics(SM_CYDRAG)),
				time: GetDoubleClickTime(),
				// 系统给的是整个范围，按下的位置在正中间。
				double: (GetSystemMetrics(SM_CXDOUBLECLK) / 2, GetSystemMetrics(SM_CYDOUBLECLK) / 2),
			}
		}
	}
}

/// 一条鼠标消息在哪里、什么时候。
#[derive(Clone, Copy)]
struct Moment {
	at: Point,
	time: u32,
}

impl Watch {
	/// 来了一条鼠标消息。`blank` 判断露着的是不是桌面空白处，只在按下时才问。
	fn mouse(&mut self, message: u32, Moment { at, time }: Moment, limits: Limits, mods: impl FnOnce() -> Mods, blank: impl FnOnce() -> bool) -> Option<Seen> {
		let right = matches!(message, WM_RBUTTONDOWN | WM_RBUTTONUP);
		match message {
			WM_LBUTTONDOWN | WM_RBUTTONDOWN => {
				// 按着一个键又按另一个，不再算框选。
				self.held = None;
				let last = self.last.take();
				if !blank() {
					return None;
				}
				self.held = Some((right, at, false));
				let near = |(since, from): (u32, Point)| time.wrapping_sub(since) <= limits.time && (at.x - from.x).abs() <= limits.double.0 && (at.y - from.y).abs() <= limits.double.1;
				let twice = !right && last.is_some_and(near);
				self.last = (!right && !twice).then_some((time, at));
				Some(Seen::Pressed { right, at, add: !right && mods().adds(), twice })
			}
			WM_MOUSEMOVE => {
				let (right, from, moved) = self.held.as_mut()?;
				if *moved || ((at.x - from.x).abs() < limits.drag.0 && (at.y - from.y).abs() < limits.drag.1) {
					return None;
				}
				*moved = true;
				Some(Seen::Banding { right: *right })
			}
			WM_LBUTTONUP | WM_RBUTTONUP => self.held.take_if(|h| h.0 == right).map(|_| Seen::Released { right, at, alt: mods().alt }),
			_ => None,
		}
	}
}

/// 按着没松的那些键，只记 [`keys::is_once`] 的。
#[derive(Default)]
struct Held(Vec<u16>);

impl Held {
	/// 这个键按着没松，又来了一次。看的是物理键，中途松开 Alt 也还是同一次。
	fn repeats(&mut self, code: u16) -> bool {
		if !keys::is_once(code) {
			return false;
		}
		let again = self.0.contains(&code);
		if !again {
			self.0.push(code);
		}
		again
	}

	fn release(&mut self, code: u16) {
		self.0.retain(|&k| k != code);
	}
}

struct Hooked {
	reporter: Reporter,
	watch: Watch,
	held: Held,
}

thread_local! {
	static HOOKED: RefCell<Option<Hooked>> = const { RefCell::new(None) };
}

/// 丢弃时摘掉钩子，等线程结束。
pub struct Hook {
	thread: u32,
	running: Option<std::thread::JoinHandle<()>>,
}

impl Hook {
	pub fn start(reporter: Reporter) -> Result<Self> {
		let (ready, started) = std::sync::mpsc::channel();
		let running = std::thread::spawn(move || {
			HOOKED.set(Some(Hooked { reporter, watch: Watch::default(), held: Held::default() }));
			let hooks = install();
			let _ = ready.send((unsafe { GetCurrentThreadId() }, hooks.as_ref().map(|_| ()).map_err(Clone::clone)));
			let Ok(hooks) = hooks else {
				return;
			};
			let mut message = MSG::default();
			// 低级钩子要求装它的线程一直处理消息。
			while unsafe { GetMessageW(&mut message, None, 0, 0) }.0 > 0 {
				unsafe { DispatchMessageW(&message) };
			}
			for hook in hooks {
				let _ = unsafe { UnhookWindowsHookEx(hook) };
			}
		});
		let (thread, installed) = started.recv().expect("线程一开始就会回话");
		installed.map(|()| Self { thread, running: Some(running) })
	}
}

impl std::ops::Drop for Hook {
	fn drop(&mut self) {
		let _ = unsafe { PostThreadMessageW(self.thread, WM_QUIT, WPARAM(0), LPARAM(0)) };
		if let Some(running) = self.running.take() {
			let _ = running.join();
		}
	}
}

fn install() -> Result<[HHOOK; 2]> {
	unsafe {
		// 电脑忙的时候也要马上轮到它，免得拖慢所有程序的鼠标。
		if let Err(error) = SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_TIME_CRITICAL) {
			log(format_args!("提高钩子线程的优先级失败：{error}"));
		}
		let instance = HINSTANCE(GetModuleHandleW(None)?.0);
		let mouse = SetWindowsHookExW(WH_MOUSE_LL, Some(on_mouse), Some(instance), 0)?;
		let keyboard = SetWindowsHookExW(WH_KEYBOARD_LL, Some(on_key), Some(instance), 0).inspect_err(|_| _ = UnhookWindowsHookEx(mouse))?;
		Ok([mouse, keyboard])
	}
}

fn held(key: VIRTUAL_KEY) -> bool {
	unsafe { GetAsyncKeyState(i32::from(key.0)) < 0 }
}

fn mods() -> Mods {
	Mods { control: held(VK_CONTROL), shift: held(VK_SHIFT), alt: held(VK_MENU) }
}

unsafe extern "system" fn on_mouse(code: i32, message: WPARAM, data: LPARAM) -> LRESULT {
	if code >= 0 {
		let message = message.0 as u32;
		HOOKED.with_borrow_mut(|hooked| {
			let Some(hooked) = hooked.as_mut().filter(|h| message != WM_MOUSEMOVE || h.watch.held.is_some()) else {
				return;
			};
			let pressed = matches!(message, WM_LBUTTONDOWN | WM_RBUTTONDOWN | WM_MBUTTONDOWN | WM_XBUTTONDOWN) && OUTSIDE.load(Ordering::Relaxed);
			if !pressed && !matches!(message, WM_MOUSEMOVE | WM_LBUTTONDOWN | WM_LBUTTONUP | WM_RBUTTONDOWN | WM_RBUTTONUP) {
				return;
			}
			let MSLLHOOKSTRUCT { pt: at, time, .. } = unsafe { *(data.0 as *const MSLLHOOKSTRUCT) };
			// 按在本程序的窗口上的，界面线程自己收得到。
			if pressed && !is_own(unsafe { WindowFromPoint(at) }) {
				let _ = hooked.reporter.send(Update::Seen(Seen::Outside(Point { x: at.x, y: at.y })));
			}
			if let Some(seen) = hooked.watch.mouse(message, Moment { at: Point { x: at.x, y: at.y }, time }, Limits::read(), mods, || is_desktop(unsafe { WindowFromPoint(at) })) {
				let _ = hooked.reporter.send(Update::Seen(seen));
			}
		});
	}
	unsafe { CallNextHookEx(None, code, message, data) }
}

unsafe extern "system" fn on_key(code: i32, message: WPARAM, data: LPARAM) -> LRESULT {
	let down = matches!(message.0 as u32, WM_KEYDOWN | WM_SYSKEYDOWN);
	let up = matches!(message.0 as u32, WM_KEYUP | WM_SYSKEYUP);
	// 不排除模拟的按键：屏幕键盘、触摸键盘发出的删除同样会作用到藏起来的图标上。
	let taken = code >= 0 && (down || up) && HOOKED.with_borrow_mut(|hooked| hooked.as_mut().is_some_and(|h| h.key(unsafe { (*(data.0 as *const KBDLLHOOKSTRUCT)).vkCode } as u16, down)));
	if taken { LRESULT(1) } else { unsafe { CallNextHookEx(None, code, message, data) } }
}

impl Hooked {
	/// 返回要不要扣下这个按键。
	fn key(&mut self, code: u16, down: bool) -> bool {
		if !down {
			self.held.release(code);
			return false;
		}
		// 带着 Win 键的组合键属于系统。
		if held(VK_LWIN) || held(VK_RWIN) {
			return false;
		}
		let mods = mods();
		let seen = match (keys::command(code, mods), keys::letter(code, mods)) {
			(Some(key), _) if key.caught() => Seen::Key(key, mods),
			(None, Some(letter)) => Seen::Letter(letter),
			_ => return false,
		};
		if !desktop_has_focus() {
			return false;
		}
		let space = seen == Seen::Key(Key::Preview, mods);
		let again = self.held.repeats(code);
		let taken = !space || SPACE.load(Ordering::Relaxed);
		if !again {
			let _ = self.reporter.send(Update::Seen(if taken { seen } else { Seen::Spared }));
		}
		taken
	}
}

fn class(window: HWND) -> String {
	let mut name = [0u16; 32];
	let length = unsafe { GetClassNameW(window, &mut name) } as usize;
	String::from_utf16_lossy(&name[..length])
}

fn is_own(window: HWND) -> bool {
	let mut process = 0;
	unsafe { GetWindowThreadProcessId(window, Some(&mut process)) };
	process == std::process::id()
}

/// 是不是资源管理器的桌面。只读窗口的属性，不发消息，可以在钩子里用。
pub fn is_desktop(window: HWND) -> bool {
	matches!(class(unsafe { GetAncestor(window, GA_ROOT) }).as_str(), "Progman" | "WorkerW")
}

/// 桌面在前台，并且没有开着菜单，也没有在编辑框里打字。
fn desktop_has_focus() -> bool {
	let front = unsafe { GetForegroundWindow() };
	if !is_desktop(front) {
		return false;
	}
	let mut info = GUITHREADINFO { cbSize: size_of::<GUITHREADINFO>() as u32, ..Default::default() };
	if unsafe { GetGUIThreadInfo(GetWindowThreadProcessId(front, None), &mut info) }.is_err() {
		return true;
	}
	(info.flags & (GUI_INMENUMODE | GUI_POPUPMENUMODE)).0 == 0 && class(info.hwndFocus) != "Edit"
}

#[cfg(test)]
mod tests {
	use windows::Win32::UI::Input::KeyboardAndMouse::{VK_DELETE, VK_RETURN};

	use super::*;

	const NONE: Mods = Mods { control: false, shift: false, alt: false };

	const LIMITS: Limits = Limits { drag: (4, 4), time: 500, double: (2, 2) };

	fn at(watch: &mut Watch, message: u32, x: i32, time: u32, blank: bool) -> Option<Seen> {
		watch.mouse(message, Moment { at: Point { x, y: 0 }, time }, LIMITS, || NONE, || blank)
	}

	fn send(watch: &mut Watch, message: u32, x: i32, mods: Mods, blank: bool) -> Option<Seen> {
		watch.mouse(message, Moment { at: Point { x, y: 0 }, time: 0 }, LIMITS, || mods, || blank)
	}

	fn twice(watch: &mut Watch, x: i32, time: u32) -> bool {
		let seen = at(watch, WM_LBUTTONDOWN, x, time, true);
		at(watch, WM_LBUTTONUP, x, time, true);
		matches!(seen, Some(Seen::Pressed { twice: true, .. }))
	}

	#[test]
	fn held_keys_count_once() {
		let mut held = Held::default();
		let (enter, delete) = (VK_RETURN.0, VK_DELETE.0);
		assert_eq!([held.repeats(enter), held.repeats(enter), held.repeats(delete), held.repeats(delete)], [false, true, false, false]);
		// 别的键松开不影响，自己松开以后重新算。
		held.release(delete);
		assert!(held.repeats(enter));
		held.release(enter);
		assert!(!held.repeats(enter));
	}

	#[test]
	fn two_quick_presses_make_a_double_click() {
		let mut watch = Watch::default();
		assert_eq!([(10, 1000), (11, 1400), (11, 1500), (11, 1900)].map(|(x, time)| twice(&mut watch, x, time)), [false, true, false, true]);
		// 太慢、太远都不算。
		assert_eq!([(10, 5000), (10, 5600), (14, 5700), (14, 5800)].map(|(x, time)| twice(&mut watch, x, time)), [false, false, false, true]);
	}

	#[test]
	fn presses_in_between_break_a_double_click() {
		let mut watch = Watch::default();
		assert!(!twice(&mut watch, 10, 1000));
		at(&mut watch, WM_LBUTTONDOWN, 10, 1100, false);
		assert!(!twice(&mut watch, 10, 1200));
		at(&mut watch, WM_RBUTTONDOWN, 10, 1300, true);
		assert!(!twice(&mut watch, 10, 1400));
		// 毫秒数每 49 天回到零。
		assert!(!twice(&mut watch, 50, u32::MAX - 100));
		assert!(twice(&mut watch, 50, 100));
	}

	#[test]
	fn dragging_from_a_blank_spot_selects() {
		let mut watch = Watch::default();
		assert_eq!(send(&mut watch, WM_LBUTTONDOWN, 10, Mods { control: true, ..NONE }, true), Some(Seen::Pressed { right: false, at: Point { x: 10, y: 0 }, add: true, twice: false }));
		assert_eq!(send(&mut watch, WM_MOUSEMOVE, 12, NONE, true), None);
		assert_eq!(send(&mut watch, WM_MOUSEMOVE, 14, NONE, true), Some(Seen::Banding { right: false }));
		// 后面的移动由界面线程自己读鼠标。
		assert_eq!(send(&mut watch, WM_MOUSEMOVE, 40, NONE, true), None);
		assert_eq!(send(&mut watch, WM_LBUTTONUP, 50, Mods { alt: true, ..NONE }, true), Some(Seen::Released { right: false, at: Point { x: 50, y: 0 }, alt: true }));
		assert_eq!(send(&mut watch, WM_MOUSEMOVE, 90, NONE, true), None);
	}

	#[test]
	fn presses_elsewhere_are_ignored() {
		let mut watch = Watch::default();
		assert_eq!(send(&mut watch, WM_LBUTTONDOWN, 10, NONE, false), None);
		assert_eq!(send(&mut watch, WM_MOUSEMOVE, 90, NONE, true), None);
		assert_eq!(send(&mut watch, WM_LBUTTONUP, 90, NONE, true), None);
	}

	#[test]
	fn buttons_do_not_mix() {
		let mut watch = Watch::default();
		// 右键不追加选择，松开的必须是同一个键。
		assert_eq!(send(&mut watch, WM_RBUTTONDOWN, 10, Mods { shift: true, ..NONE }, true), Some(Seen::Pressed { right: true, at: Point { x: 10, y: 0 }, add: false, twice: false }));
		assert_eq!(send(&mut watch, WM_LBUTTONUP, 10, NONE, true), None);
		assert_eq!(send(&mut watch, WM_MOUSEMOVE, 30, NONE, true), Some(Seen::Banding { right: true }));
		assert!(matches!(send(&mut watch, WM_RBUTTONUP, 30, NONE, true), Some(Seen::Released { right: true, .. })));
	}
}
