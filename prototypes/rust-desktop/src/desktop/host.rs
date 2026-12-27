//! 找到资源管理器的桌面窗口，隐藏和恢复它的图标列表。
//!
//! 只做不会等待对方的查询和异步调用。绝不能把自己的窗口挂到这些窗口名下，否则两个进程会互相等待而死锁。

use windows::Win32::Foundation::{ERROR_SUCCESS, HANDLE, HWND, LPARAM, RECT, WPARAM};
use windows::Win32::System::Registry::{HKEY_CURRENT_USER, RRF_RT_REG_DWORD, RegGetValueW};
use windows::Win32::System::StationsAndDesktops::{GetThreadDesktop, GetUserObjectInformationW, UOI_NAME};
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{BOOL, PCWSTR, w};

use crate::model::Rect;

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

fn process_of(window: HWND) -> u32 {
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
fn progman() -> Option<(HWND, u32)> {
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

/// 图标视图还没建好时返回空。
pub fn find() -> Option<Desktop> {
	struct Search {
		process: u32,
		found: Option<(HWND, HWND)>,
	}
	unsafe extern "system" fn visit(window: HWND, data: LPARAM) -> BOOL {
		let search = unsafe { &mut *(data.0 as *mut Search) };
		// 文件对话框也可能直接带着同名的视图，只认资源管理器自己的 `WorkerW`。
		if process_of(window) == search.process
			&& class_is(window, "WorkerW")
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
			let mut search = Search { process, found: None };
			let _ = unsafe { EnumWindows(Some(visit), LPARAM(&raw mut search as isize)) };
			search.found?
		}
	};
	let list = child(view, w!("SysListView32"), process)?;
	Some(Desktop { process, host, view, list })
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

	/// 图标列表在屏幕上的范围。
	pub fn bounds(&self) -> Rect {
		let mut bounds = RECT::default();
		let _ = unsafe { GetWindowRect(self.list, &mut bounds) };
		Rect { left: bounds.left, top: bounds.top, right: bounds.right, bottom: bounds.bottom }
	}
}

/// 用户在系统里关掉了「显示桌面图标」。
pub fn icons_turned_off() -> bool {
	let mut value = 0u32;
	let mut size = size_of::<u32>() as u32;
	let status = unsafe { RegGetValueW(HKEY_CURRENT_USER, ADVANCED, w!("HideIcons"), RRF_RT_REG_DWORD, None, Some((&raw mut value).cast()), Some(&mut size)) };
	status == ERROR_SUCCESS && value != 0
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
