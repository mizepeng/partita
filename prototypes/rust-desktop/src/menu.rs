//! 右键菜单的子进程：弹出资源管理器的经典菜单，执行选中的命令，然后退出。

use std::cell::RefCell;
use std::io::{BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicI32, Ordering};
use std::sync::mpsc::{TryRecvError, channel};

use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress, LoadLibraryW};
use windows::Win32::System::Ole::{OleFlushClipboard, OleInitialize};
use windows::Win32::System::Threading::GetCurrentProcess;
use windows::Win32::UI::Input::KeyboardAndMouse::{GetKeyState, VK_CONTROL, VK_SHIFT};
use windows::Win32::UI::Shell::{
	BHID_SFUIObject, CMF_EXTENDEDVERBS, CMF_ITEMMENU, CMF_NORMAL, CMINVOKECOMMANDINFOEX, IContextMenu, IContextMenu2, IContextMenu3, SHCreateThreadRef, SHSetInstanceExplorer,
	SHSetThreadRef,
};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{BOOL, Interface, PCSTR, PCWSTR, Result, s, w};

use crate::helper::{read_request, write_request};
use crate::metrics::{log, now, private_memory};
use crate::model::Point;
use crate::transfer::items;

const CLASS: PCWSTR = w!("PartitaRustMenu");
const FIRST: u32 = 1;
const LAST: u32 = 0x7FFF;
const MASK_UNICODE: u32 = 0x4000;
const MASK_SHIFT: u32 = 0x1000_0000;
const MASK_POINT: u32 = 0x2000_0000;
const MASK_CONTROL: u32 = 0x4000_0000;

/// 命令做完以后再等这么久才退出，给没有登记引用的扩展留点时间。
const LINGER: f64 = 1.0;

/// 提前加载好的菜单放了这么久就重新取一次，文件可能已经变了。
const FRESH: f64 = 3.0;

/// 自动测试时菜单显示这么久就自己关掉。
const PROBE_MS: u32 = 300;
const HIDE_TIMER: usize = 1;
const CRASH_TIMER: usize = 2;

/// 界面要求关掉菜单。
const CLOSE_MENU: u32 = WM_APP;
static CLOSED: AtomicBool = AtomicBool::new(false);

/// 还有几个 Shell 线程在用这个进程，比如开着的属性窗口。
static REFERENCES: AtomicI32 = AtomicI32::new(0);

thread_local! {
	static ACTIVE: RefCell<Option<IContextMenu>> = const { RefCell::new(None) };
	/// 正要弹出的菜单：松开右键的时刻，和自动测试要做的事。出现以后只留下后一项。
	static SHOWING: RefCell<Option<(f64, String)>> = const { RefCell::new(None) };
}

/// 界面发给菜单进程的请求。
pub struct Request {
	pub point: Point,
	/// 按住 Shift 点的右键，要显示扩展的命令。
	pub extended: bool,
	/// 松开右键的时刻。
	pub started: f64,
	/// 只给自动测试用，空的就是正常弹出：close 显示一会儿就关，hold 一直开着，properties 打开属性窗口，crash 中途崩溃。
	pub probe: String,
	pub paths: Vec<PathBuf>,
}

/// 管道里每条内容的种类：一个文件，全部文件写完以后的其余几项，或者要求关掉菜单。
const PATH: u8 = 1;
const SHOW: u8 = 2;
const CLOSE: u8 = 3;

pub fn write_path(to: &mut impl Write, path: &Path) -> std::io::Result<()> {
	write_request(to, PATH, path)
}

pub fn write_close(to: &mut impl Write) -> std::io::Result<()> {
	write_request(to, CLOSE, Path::new(""))
}

impl Request {
	pub fn write(&self, to: &mut impl Write) -> std::io::Result<()> {
		self.paths.iter().try_for_each(|path| write_path(to, path))?;
		let rest = format!("{} {} {} {} {}", self.point.x, self.point.y, u8::from(self.extended), self.started, self.probe);
		write_request(to, SHOW, Path::new(&rest))
	}

	/// 管道关了，或者内容不对，都当作没有请求。
	fn read(from: &mut impl Read) -> Option<Self> {
		let mut paths = Vec::new();
		loop {
			let (kind, path) = read_request(from).ok()??;
			if kind == PATH {
				paths.push(path);
				continue;
			}
			let rest = path.to_str()?.to_owned();
			let mut parts = rest.split(' ');
			let point = Point { x: parts.next()?.parse().ok()?, y: parts.next()?.parse().ok()? };
			let extended = parts.next()? == "1";
			let started = parts.next()?.parse().ok()?;
			return Some(Self { point, extended, started, probe: parts.next()?.to_owned(), paths });
		}
	}
}

/// 子进程这一侧：先按第一个文件加载扩展，等到请求再弹出。
///
/// 加载扩展在新进程里要半秒左右，同一个进程里第二次就快得多，所以值得提前做。
pub fn serve() -> Result<()> {
	let mut pipe = BufReader::new(std::io::stdin());
	let Ok(Some((_, first))) = read_request(&mut pipe) else {
		return Ok(());
	};
	unsafe {
		OleInitialize(None)?;
		let window = host()?;
		let (sender, receiver) = channel();
		let handle = window.0 as isize;
		std::thread::spawn(move || {
			let window = Some(HWND(handle as *mut _));
			let _ = sender.send(Request::read(&mut pipe));
			let _ = PostMessageW(window, WM_NULL, WPARAM(0), LPARAM(0));
			if let Ok(Some((CLOSE, _))) = read_request(&mut pipe) {
				CLOSED.store(true, Ordering::SeqCst);
				let _ = PostMessageW(window, CLOSE_MENU, WPARAM(0), LPARAM(0));
			}
		});
		follow_theme();
		let mut reference = None;
		SHCreateThreadRef(REFERENCES.as_ptr(), &mut reference)?;
		SHSetThreadRef(reference.as_ref())?;
		SHSetInstanceExplorer(reference.as_ref());
		let first = [first];
		let mut loaded = load(&first, false)?;
		let since = now();
		let request = loop {
			pump();
			match receiver.try_recv() {
				Ok(request) => break request,
				Err(TryRecvError::Disconnected) => break None,
				Err(TryRecvError::Empty) => {}
			}
			MsgWaitForMultipleObjectsEx(None, u32::MAX, QS_ALLINPUT, MWMO_INPUTAVAILABLE);
		};
		let Some(request) = request else {
			log(format_args!("〔菜单〕提前准备的没有用到，退出，私有内存 {:.1} MB", private_memory(GetCurrentProcess())));
			return Ok(());
		};
		// 刚加载好的就是这一个，直接用。
		if request.paths != first || request.extended || now() - since > FRESH {
			loaded = load(&request.paths, request.extended)?;
		}
		show(window, loaded, &request)?;
		let _ = SHSetThreadRef(None);
		SHSetInstanceExplorer(None);
		drop(reference);
		wait_until_idle(window, &request.probe);
		// 剪贴板里的文件由本进程提供，退出前要交给系统保管，不然「复制」之后粘贴不出来。
		let _ = OleFlushClipboard();
		log(format_args!("〔菜单〕退出，私有内存 {:.1} MB", private_memory(GetCurrentProcess())));
	}
	Ok(())
}

fn load(paths: &[PathBuf], extended: bool) -> Result<(IContextMenu, HMENU)> {
	unsafe {
		let menu: IContextMenu = items(paths)?.BindToHandler(None, &BHID_SFUIObject)?;
		let popup = CreatePopupMenu()?;
		menu.QueryContextMenu(popup, 0, FIRST, LAST, CMF_NORMAL | CMF_ITEMMENU | if extended { CMF_EXTENDEDVERBS } else { 0 }).ok()?;
		Ok((menu, popup))
	}
}

/// 弹出菜单，执行选中的命令。
fn show(window: HWND, (menu, popup): (IContextMenu, HMENU), request: &Request) -> Result<()> {
	if CLOSED.load(Ordering::SeqCst) {
		// 还没加载好，用户已经点了别处。
		return Ok(());
	}
	let point = POINT { x: request.point.x, y: request.point.y };
	SHOWING.set(Some((request.started, request.probe.clone())));
	ACTIVE.set(Some(menu.clone()));
	unsafe {
		let _ = ShowWindow(window, SW_SHOWNA);
		// 不在前台的话，点菜单外面它不会消失。自动测试时不抢前台。
		if request.probe.is_empty() {
			let _ = SetForegroundWindow(window);
		}
		let command = TrackPopupMenuEx(popup, (TPM_RETURNCMD | TPM_RIGHTBUTTON).0, point.x, point.y, window, None).0 as u32;
		ACTIVE.set(None);
		let by_number = |c: u32| (PCSTR(c as usize as *const u8), PCWSTR(c as usize as *const u16));
		let chosen = if request.probe == "properties" { Some((s!("properties"), w!("properties"))) } else { command.checked_sub(FIRST).map(by_number) };
		if let Some((verb, wide)) = chosen {
			let held = |key: u16, mask| if GetKeyState(i32::from(key)) < 0 { mask } else { 0 };
			let info = CMINVOKECOMMANDINFOEX {
				cbSize: size_of::<CMINVOKECOMMANDINFOEX>() as u32,
				fMask: MASK_UNICODE | MASK_POINT | held(VK_SHIFT.0, MASK_SHIFT) | held(VK_CONTROL.0, MASK_CONTROL),
				hwnd: window,
				lpVerb: verb,
				lpVerbW: wide,
				nShow: SW_SHOWNORMAL.0,
				ptInvoke: point,
				..Default::default()
			};
			if let Err(error) = menu.InvokeCommand((&raw const info).cast()) {
				log(format_args!("〔菜单〕执行命令失败：{error}"));
			}
		}
		DestroyMenu(popup)
	}
}

/// 菜单的主人，看不见。菜单消息由它转给扩展。
fn host() -> Result<HWND> {
	unsafe {
		let instance = GetModuleHandleW(None)?.into();
		let class = WNDCLASSW { lpfnWndProc: Some(procedure), hInstance: instance, lpszClassName: CLASS, ..Default::default() };
		RegisterClassW(&class);
		CreateWindowExW(WS_EX_TOOLWINDOW, CLASS, w!("格律 Rust 原型菜单"), WS_POPUP, 0, 0, 0, 0, None, None, Some(instance), None)
	}
}

unsafe extern "system" fn procedure(window: HWND, message: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
	match message {
		// 「发送到」「打开方式」等子菜单和自绘的菜单项要由扩展自己处理。
		WM_INITMENUPOPUP | WM_DRAWITEM | WM_MEASUREITEM | WM_MENUCHAR => {
			let active = ACTIVE.with_borrow(Clone::clone);
			let mut result = LRESULT(0);
			let handled = if let Some(menu) = active.as_ref().and_then(|m| m.cast::<IContextMenu3>().ok()) {
				unsafe { menu.HandleMenuMsg2(message, wparam, lparam, Some(&mut result)) }.is_ok()
			} else if let Some(menu) = active.as_ref().and_then(|m| m.cast::<IContextMenu2>().ok()) {
				unsafe { menu.HandleMenuMsg(message, wparam, lparam) }.is_ok()
			} else {
				false
			};
			if handled {
				return result;
			}
		}
		// 菜单画好以后开始等输入。
		WM_ENTERIDLE => {
			if let Some((started, probe)) = SHOWING.take() {
				log(format_args!("〔菜单〕出现，从松开右键起 {:.0} 毫秒", (now() - started) * 1000.0));
				if !probe.is_empty() && probe != "hold" {
					unsafe { SetTimer(Some(window), if probe == "crash" { CRASH_TIMER } else { HIDE_TIMER }, PROBE_MS, None) };
				}
			}
		}
		CLOSE_MENU => {
			let _ = unsafe { EndMenu() };
			return LRESULT(0);
		}
		WM_TIMER => {
			if wparam.0 == CRASH_TIMER {
				std::process::abort();
			}
			let _ = unsafe { KillTimer(Some(window), wparam.0) };
			let _ = unsafe { EndMenu() };
			return LRESULT(0);
		}
		_ => {}
	}
	unsafe { DefWindowProcW(window, message, wparam, lparam) }
}

fn pump() {
	let mut message = MSG::default();
	while unsafe { PeekMessageW(&mut message, None, 0, 0, PM_REMOVE) }.as_bool() {
		unsafe {
			let _ = TranslateMessage(&message);
			DispatchMessageW(&message);
		}
	}
}

/// 等命令真正做完：没有 Shell 线程在用，也没有开着的窗口。自动测试时把开着的窗口关掉。
fn wait_until_idle(host: HWND, probe: &str) {
	let start = now();
	let mut busy = start;
	let mut seen = false;
	loop {
		pump();
		let windows = own_windows(host);
		if REFERENCES.load(Ordering::SeqCst) > 0 || !windows.is_empty() {
			busy = now();
		} else if now() - busy > LINGER {
			break;
		}
		// 开着至少一秒，确认进程不会先退出。
		if !probe.is_empty() && now() - start > 1.0 {
			for window in windows {
				if !seen {
					log("〔菜单〕命令打开的窗口还在，进程没有提前退出");
				}
				seen = true;
				let _ = unsafe { PostMessageW(Some(window), WM_CLOSE, WPARAM(0), LPARAM(0)) };
			}
		}
		unsafe { MsgWaitForMultipleObjectsEx(None, 250, QS_ALLINPUT, MWMO_INPUTAVAILABLE) };
	}
	if probe == "properties" && !seen {
		log("〔菜单〕命令没有打开窗口");
	}
}

/// 本进程看得见的窗口，不含菜单的主人。
fn own_windows(host: HWND) -> Vec<HWND> {
	unsafe extern "system" fn collect(window: HWND, state: LPARAM) -> BOOL {
		let mut id = 0;
		unsafe {
			GetWindowThreadProcessId(window, Some(&mut id));
			if id == std::process::id() && IsWindowVisible(window).as_bool() {
				(*(state.0 as *mut Vec<HWND>)).push(window);
			}
		}
		true.into()
	}
	let mut found: Vec<HWND> = Vec::new();
	let _ = unsafe { EnumWindows(Some(collect), LPARAM((&raw mut found) as isize)) };
	found.retain(|w| *w != host);
	found
}

/// 菜单跟随系统的深色、浅色。接口没有公开，只能按序号取，取不到就保持浅色。
fn follow_theme() {
	const ALLOW_DARK: i32 = 1;
	unsafe {
		let Ok(library) = LoadLibraryW(w!("uxtheme.dll")) else {
			return;
		};
		if let Some(set) = GetProcAddress(library, PCSTR(135 as *const u8)) {
			let set: unsafe extern "system" fn(i32) -> i32 = std::mem::transmute(set);
			set(ALLOW_DARK);
		}
		if let Some(flush) = GetProcAddress(library, PCSTR(136 as *const u8)) {
			let flush: unsafe extern "system" fn() = std::mem::transmute(flush);
			flush();
		}
	}
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn a_request_survives_the_pipe() {
		let request = Request { point: Point { x: -1920, y: 40 }, extended: true, started: 12.5, probe: String::new(), paths: vec!["C:\\甲 乙.txt".into(), "D:\\丙".into()] };
		let mut pipe = Vec::new();
		request.write(&mut pipe).unwrap();
		let read = Request::read(&mut pipe.as_slice()).unwrap();
		assert_eq!((read.point, read.extended, read.started, read.probe, read.paths), (request.point, true, 12.5, request.probe, request.paths));
		// 没写完就断了，当作没有请求。
		assert!(Request::read(&mut &pipe[..pipe.len() - 1]).is_none());
	}
}
