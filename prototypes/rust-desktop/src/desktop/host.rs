//! 找到资源管理器的桌面窗口，隐藏和恢复它的图标列表。
//!
//! 只做不会等待对方的查询和异步调用。绝不能把自己的窗口挂到这些窗口名下，否则两个进程会互相等待而死锁。

use std::sync::atomic::{AtomicIsize, Ordering};

use windows::Win32::Foundation::{HANDLE, HWND, LPARAM, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::InvalidateRect;
use windows::Win32::System::Registry::HKEY_CURRENT_USER;
use windows::Win32::System::RemoteDesktop::{WTS_CURRENT_SESSION, WTS_SESSIONSTATE_UNLOCK, WTSActive, WTSFreeMemory, WTSINFOEXW, WTSQuerySessionInformationW, WTSSessionInfoEx};
use windows::Win32::System::StationsAndDesktops::{GetThreadDesktop, GetUserObjectInformationW, UOI_NAME};
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{BOOL, PCWSTR, PWSTR, w};

use super::handoff::Layer;
use crate::metrics::log;
use crate::model::Rect;
use crate::registry;

/// 「显示桌面图标」「隐藏的项目」「文件扩展名」等设置都在这个键里。
pub const ADVANCED: PCWSTR = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Explorer\\Advanced");

/// 桌面图标视图自己的编辑命令，编号取自 shell32 的菜单资源。
pub const PASTE: u32 = 0x701A;
pub const UNDO: u32 = 0x701B;
pub const REDO: u32 = 0x7020;

/// 资源管理器的桌面窗口。资源管理器重启、换动态壁纸都会换掉它们，用之前重新找。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Desktop {
	pub process: u32,
	/// 装着图标视图的顶层窗口，通常是 `Progman`，用过动态壁纸以后可能是某个 `WorkerW`。
	pub host: HWND,
	pub view: HWND,
	pub list: HWND,
}

pub fn process_of(window: HWND) -> u32 {
	let mut process = 0;
	unsafe { GetWindowThreadProcessId(window, Some(&mut process)) };
	process
}

fn is_top_level(window: HWND) -> bool {
	unsafe { GetAncestor(window, GA_PARENT) == GetDesktopWindow() }
}

pub fn class_is(window: HWND, name: &str) -> bool {
	let mut text = [0u16; 64];
	let length = unsafe { GetClassNameW(window, &mut text) } as usize;
	text[..length].iter().copied().eq(name.encode_utf16())
}

/// 直接的子窗口。父窗口为空时系统会改成查找顶层窗口，要在这里拦住。
fn child(parent: HWND, class: PCWSTR, process: u32) -> Option<HWND> {
	if parent.is_invalid() {
		return None;
	}
	let found = unsafe { FindWindowExW(Some(parent), None, class, None) }.ok()?;
	(process_of(found) == process && unsafe { GetAncestor(found, GA_PARENT) } == parent).then_some(found)
}

/// 资源管理器登记的桌面窗口，以及它的进程。
///
/// 重启时别的进程的同名窗口可能先出现，所以先认系统登记的，登记以前要和任务栏是同一个进程。
pub fn progman() -> Option<(HWND, u32)> {
	let registered = unsafe { GetShellWindow() };
	let shell = if registered.is_invalid() { unsafe { FindWindowW(w!("Shell_TrayWnd"), None) }.ok()? } else { registered };
	let process = process_of(shell);
	if process == 0 || !is_top_level(shell) {
		return None;
	}
	let mut found = None;
	while let Ok(next) = unsafe { FindWindowExW(None, found, w!("Progman"), None) } {
		if next == shell || (process_of(next) == process && is_top_level(next)) {
			return Some((next, process));
		}
		found = Some(next);
	}
	None
}

/// 上次在 `Progman` 以外找到的那个 `WorkerW`，它还装着图标视图时直接用。
///
/// Windows 10 换过壁纸以后，图标视图会一直留在 `WorkerW` 里，要枚举全部顶层窗口才找得到。
/// 资源管理器的每个界面事件之后都要找一次桌面，次次枚举的话 CPU 一直降不下来（WPF 版 1.0.12 修过）。
static WORKER: AtomicIsize = AtomicIsize::new(0);

fn is_worker(window: HWND, process: u32) -> bool {
	process_of(window) == process && is_top_level(window) && class_is(window, "WorkerW")
}

/// 图标视图还没建好时返回空。
pub fn find() -> Option<Desktop> {
	struct Search {
		process: u32,
		found: Option<(HWND, HWND)>,
	}
	unsafe extern "system" fn visit(window: HWND, data: LPARAM) -> BOOL {
		let search = unsafe { &mut *(data.0 as *mut Search) };
		// 文件对话框也可能直接带着同名的视图，只认资源管理器自己的 `WorkerW`。
		if is_worker(window, search.process)
			&& let Some(view) = child(window, w!("SHELLDLL_DefView"), search.process)
		{
			search.found = Some((window, view));
			return false.into();
		}
		true.into()
	}
	let (progman, process) = progman()?;
	let (host, view) = match child(progman, w!("SHELLDLL_DefView"), process) {
		Some(view) => (progman, view),
		None => {
			let known = HWND(WORKER.load(Ordering::Relaxed) as *mut _);
			// 窗口编号可能已经给了别的窗口，每次都核对。
			match child(known, w!("SHELLDLL_DefView"), process).filter(|_| is_worker(known, process)) {
				Some(view) => (known, view),
				None => {
					let mut search = Search { process, found: None };
					let _ = unsafe { EnumWindows(Some(visit), LPARAM(&raw mut search as isize)) };
					let found = search.found?;
					WORKER.store(found.0.0 as isize, Ordering::Relaxed);
					log(format_args!("桌面图标视图不在 Progman 里，在 WorkerW {:?} 里", found.0));
					found
				}
			}
		}
	};
	let list = child(view, w!("SysListView32"), process)?;
	Some(Desktop { process, host, view, list })
}

/// 盖住全部显示器。
pub fn is_whole(window: HWND) -> bool {
	let mut area = RECT::default();
	let (width, height) = unsafe { (GetSystemMetrics(SM_CXVIRTUALSCREEN), GetSystemMetrics(SM_CYVIRTUALSCREEN)) };
	unsafe { GetWindowRect(window, &mut area) }.is_ok() && area.right - area.left >= width && area.bottom - area.top >= height
}

/// 资源管理器铺在桌面上画壁纸的窗口：鼠标能穿过的 `WorkerW`。常驻的、临时的、淡入用的都是，普通的不是。
pub fn is_wallpaper_layer(window: HWND) -> bool {
	is_worker(window, process_of(window)) && unsafe { GetWindowLongPtrW(window, GWL_EXSTYLE) } as u32 & WS_EX_TRANSPARENT.0 != 0
}

/// 看得见的 `Progman` 和资源管理器的 `WorkerW`，从上到下。
pub fn layers() -> Vec<(HWND, Layer)> {
	struct Search {
		progman: HWND,
		process: u32,
		found: Vec<(HWND, Layer)>,
	}
	unsafe extern "system" fn visit(window: HWND, data: LPARAM) -> BOOL {
		let search = unsafe { &mut *(data.0 as *mut Search) };
		let progman = window == search.progman;
		if unsafe { IsWindowVisible(window) }.as_bool() && (progman || is_worker(window, search.process)) {
			let icons = child(window, w!("SHELLDLL_DefView"), search.process).is_some();
			search.found.push((window, Layer { progman, icons, full: is_whole(window) }));
		}
		true.into()
	}
	let Some((progman, process)) = progman() else {
		return Vec::new();
	};
	let mut search = Search { progman, process, found: Vec::new() };
	let _ = unsafe { EnumWindows(Some(visit), LPARAM(&raw mut search as isize)) };
	search.found
}

/// 是不是资源管理器的桌面，或者在它里面。只读窗口的属性，不发消息，可以在钩子里用。
///
/// 图标视图在 `WorkerW` 里时，前台可能落在 `Progman`、装着图标的或者画壁纸的 `WorkerW` 上，都算桌面。
/// 资源管理器还有别的 `WorkerW`，多半藏着，也不盖住全部显示器。别的程序的同名窗口不算。
pub fn is_desktop(window: HWND) -> bool {
	let root = unsafe { GetAncestor(window, GA_ROOT) };
	let worker = class_is(root, "WorkerW");
	if !worker && !class_is(root, "Progman") {
		return false;
	}
	let Some((desktop, process)) = progman() else {
		return false;
	};
	if !worker {
		return root == desktop;
	}
	is_worker(root, process) && (child(root, w!("SHELLDLL_DefView"), process).is_some() || unsafe { IsWindowVisible(root) }.as_bool() && is_whole(root))
}

impl Desktop {
	/// 只显示或隐藏图标列表，不改系统的「显示桌面图标」设置，资源管理器重启后自然恢复。
	/// 用异步的调用，资源管理器没有反应时不会等它。
	pub fn show(&self, visible: bool) -> bool {
		// 刚找到就换代了的话，窗口编号可能已经给了别的窗口。
		find() == Some(*self) && unsafe { ShowWindowAsync(self.list, if visible { SW_SHOWNA } else { SW_HIDE }) }.as_bool()
	}

	pub fn is_visible(&self) -> bool {
		unsafe { IsWindowVisible(self.list) }.as_bool()
	}

	/// 让桌面视图执行粘贴、撤销这类命令，和在系统桌面的右键菜单里点一样。
	pub fn command(&self, id: u32) -> bool {
		find() == Some(*self) && unsafe { PostMessageW(Some(self.view), WM_COMMAND, WPARAM(id as usize), LPARAM(0)) }.is_ok()
	}

	/// 让资源管理器重画图标视图的背景。返回有没有这么做。什么时候该做由 [`super::handoff`] 判断，这里只核对窗口。
	///
	/// Windows 10 上壁纸层撤走以后，铺满 `WorkerW` 的是图标视图，它不重画就是黑的：
	/// 图标列表还藏着，宿主自己重画时又会跳过子窗口。只标成要重画，由它在自己的消息循环里画。
	pub fn repaint(&self) -> bool {
		let bare = class_is(self.host, "WorkerW") && !self.is_visible() && !icons_turned_off() && unsafe { IsWindowVisible(self.view) }.as_bool();
		bare && find() == Some(*self) && unsafe { InvalidateRect(Some(self.view), None, true) }.as_bool()
	}

	/// 图标列表在屏幕上的范围。
	pub fn bounds(&self) -> Rect {
		let mut bounds = RECT::default();
		let _ = unsafe { GetWindowRect(self.list, &mut bounds) };
		Rect { left: bounds.left, top: bounds.top, right: bounds.right, bottom: bounds.bottom }
	}
}

/// 用户在系统里关掉了「显示桌面图标」。
pub fn icons_turned_off() -> bool {
	registry::number(HKEY_CURRENT_USER, ADVANCED, w!("HideIcons")).is_some_and(|v| v != 0)
}

/// 没设壁纸图片，背景色就是黑色：桌面本来就是黑的。
pub fn is_black() -> bool {
	let text = |path, name| registry::text(HKEY_CURRENT_USER, path, name).unwrap_or_default();
	text(r"Control Panel\Desktop", "WallPaper").is_empty() && text(r"Control Panel\Colors", "Background").trim() == "0 0 0"
}

/// 用户看得到桌面：会话连着，也没有锁屏。查不出来当作看不到。
///
/// 需要管理员确认的界面不算锁屏，它关掉时系统不发解锁的通知。
pub fn is_unlocked() -> bool {
	let (mut buffer, mut bytes) = (PWSTR::null(), 0);
	unsafe {
		if WTSQuerySessionInformationW(None, WTS_CURRENT_SESSION, WTSSessionInfoEx, &mut buffer, &mut bytes).is_err() {
			return false;
		}
		let info = (bytes as usize >= size_of::<WTSINFOEXW>()).then(|| buffer.0.cast::<WTSINFOEXW>().read_unaligned());
		WTSFreeMemory(buffer.0.cast());
		info.filter(|i| i.Level == 1).map(|i| i.Data.WTSInfoExLevel1).is_some_and(|i| i.SessionState == WTSActive && i.SessionFlags == WTS_SESSIONSTATE_UNLOCK as i32)
	}
}

/// 恢复系统图标。用户自己关掉的不去打开。
pub fn restore() -> bool {
	!icons_turned_off() && find().is_some_and(|desktop| desktop.show(true))
}

/// 当前线程是不是在用户平时用的那个桌面上。
pub fn on_real_desktop() -> bool {
	let mut name = [0u16; 256];
	let read = unsafe {
		GetThreadDesktop(GetCurrentThreadId()).and_then(|desktop| GetUserObjectInformationW(HANDLE(desktop.0), UOI_NAME, Some(name.as_mut_ptr().cast()), size_of_val(&name) as u32, None))
	};
	let end = name.iter().position(|&c| c == 0).unwrap_or(0);
	// 查不出来就当成是，宁可多拦一次。
	read.is_err() || String::from_utf16_lossy(&name[..end]).eq_ignore_ascii_case("Default")
}
