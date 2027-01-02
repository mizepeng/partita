//! 看不见的顶层窗口：托盘图标、通知、全局快捷键和别的实例交来的事都从这里进来。规则与 WPF 版 `Core/TrayIcon.cs` 一致。

use std::cell::{Cell, OnceCell};

use windows::Win32::Foundation::ERROR_HOTKEY_ALREADY_REGISTERED;
use windows::Win32::System::RemoteDesktop::{NOTIFY_FOR_THIS_SESSION, WTSRegisterSessionNotification, WTSUnRegisterSessionNotification};
use windows::Win32::UI::Shell::{NIF_ICON, NIF_INFO, NIF_MESSAGE, NIF_TIP, NIIF_INFO, NIM_ADD, NIM_DELETE, NIM_MODIFY, NOTIFY_ICON_DATA_FLAGS, NOTIFYICONDATAW, Shell_NotifyIconW};

use super::*;
use crate::explorer_menu::Standing;
use crate::hotkey::{self, Hotkey};
use crate::single;

const CALLBACK: u32 = WM_APP + 1;

/// 用户点了通知，在通知中心里点也算。
const BALLOON_CLICKED: u32 = 0x0405;

/// 加不上图标时隔这么久再试一次，最多试这么多次。登录以后任务栏可能还没就绪。
const RETRY: f64 = 3.0;
const TRIES: usize = 20;

/// 自动测试用：把托盘图标收到的消息发给窗口。
pub(super) const fn callback(message: u32) -> (u32, WPARAM, LPARAM) {
	(CALLBACK, WPARAM(1), LPARAM(message as isize))
}

thread_local! {
	/// 这个实例用的是哪份数据，别的实例交来的文件夹要对得上。
	static DATA: OnceCell<PathBuf> = const { OnceCell::new() };
	/// 右键菜单的服务进程来问时回答什么，见 `explorer_menu::Standing`。
	static STATE: Cell<usize> = const { Cell::new(0) };
	/// 资源管理器重新建了任务栏。
	static TASKBAR: Cell<u32> = const { Cell::new(0) };
}

/// 换掉给右键菜单的回答。
pub(super) fn stand(standing: Standing) {
	STATE.set(standing.encode());
}

pub(super) struct Tray {
	pub(super) window: HWND,
	icon: HICON,
	/// 隔离桌面上不真的加图标。
	silent: bool,
	/// 下次再试着加图标的时刻，和试过几次。
	retry: Option<f64>,
	tries: usize,
	/// 用户点了最近一条通知以后做什么。
	pub(super) clicked: Option<global::Clicked>,
	/// 隔离桌面上不真的注册快捷键，只记下来。
	pub(super) keys: RefCell<HashMap<i32, Hotkey>>,
	/// 自动检查：假装快捷键已经被别的程序占用。
	pub(super) taken: Cell<bool>,
}

impl Tray {
	pub(super) fn new(data: &Path, silent: bool) -> Result<Self> {
		let _ = DATA.with(|d| d.set(data.to_owned()));
		unsafe {
			TASKBAR.set(RegisterWindowMessageW(w!("TaskbarCreated")));
			let instance = GetModuleHandleW(None)?.into();
			let class = WNDCLASSW { lpfnWndProc: Some(procedure), hInstance: instance, lpszClassName: single::CLASS, ..Default::default() };
			if RegisterClassW(&class) == 0 {
				return Err(Error::from_thread());
			}
			// 只收消息的窗口收不到广播，要用普通的顶层窗口，一直不显示。
			let window = CreateWindowExW(WS_EX_TOOLWINDOW, single::CLASS, &single::title(data), WINDOW_STYLE(0), 0, 0, 0, 0, None, None, Some(instance), None)?;
			// 以管理员身份运行时，普通权限的程序发来的也要收。
			for message in [TASKBAR.get(), single::message(), single::state_message(), WM_COPYDATA] {
				let _ = ChangeWindowMessageFilterEx(window, message, MSGFLT_ALLOW, None);
			}
			// 锁屏时要退出速览。
			if !silent && let Err(error) = WTSRegisterSessionNotification(window, NOTIFY_FOR_THIS_SESSION) {
				log(format_args!("收不到锁屏的通知：{error}"));
			}
			let icon = if silent { HICON::default() } else { own_icon() };
			let mut tray = Self { window, icon, silent, retry: None, tries: 0, clicked: None, keys: RefCell::default(), taken: Cell::new(false) };
			tray.add();
			Ok(tray)
		}
	}

	fn data(&self, flags: NOTIFY_ICON_DATA_FLAGS) -> NOTIFYICONDATAW {
		let mut data = NOTIFYICONDATAW {
			cbSize: size_of::<NOTIFYICONDATAW>() as u32,
			hWnd: self.window,
			uID: 1,
			uFlags: flags,
			uCallbackMessage: CALLBACK,
			hIcon: self.icon,
			..Default::default()
		};
		put(&mut data.szTip, text::product());
		data
	}

	/// 加上图标，资源管理器重建任务栏以后也要再加一次。
	pub(super) fn add(&mut self) {
		(self.retry, self.tries) = (None, 0);
		if !self.try_add() {
			log(format_args!("添加托盘图标失败，{RETRY} 秒后重试"));
			self.retry = Some(now() + RETRY);
		}
	}

	fn try_add(&self) -> bool {
		let data = self.data(NIF_MESSAGE | NIF_ICON | NIF_TIP);
		// 任务栏忙的时候，加上了也可能说没加上，再加就会失败。改得动就说明已经在了。
		self.silent || unsafe { Shell_NotifyIconW(NIM_ADD, &data).as_bool() || Shell_NotifyIconW(NIM_MODIFY, &data).as_bool() }
	}

	/// 到点再试着加图标。返回下次要看的时刻。
	pub(super) fn tend(&mut self) -> Option<f64> {
		if self.retry.take_if(|t| now() >= *t).is_some() {
			self.tries += 1;
			if self.try_add() {
				log(format_args!("第 {} 次重试，加上了托盘图标", self.tries));
			} else if self.tries < TRIES {
				self.retry = Some(now() + RETRY);
			} else {
				log("一直加不上托盘图标，等资源管理器重建任务栏时再试");
			}
		}
		self.retry
	}

	/// 在通知区弹出通知，后一条代替前一条。
	pub(super) fn notify(&self, title: &str, text: &str) {
		if self.silent {
			return;
		}
		let mut data = self.data(NIF_INFO);
		data.dwInfoFlags = NIIF_INFO;
		put(&mut data.szInfoTitle, title);
		put(&mut data.szInfo, text);
		let _ = unsafe { Shell_NotifyIconW(NIM_MODIFY, &data) };
	}

	/// 换编号为 `id` 的快捷键，空的是不用。被别的程序占用时出错。
	pub(super) fn set_hotkey(&self, id: i32, hotkey: Option<Hotkey>) -> Result<()> {
		if self.silent {
			let mut keys = self.keys.borrow_mut();
			keys.remove(&id);
			if hotkey.is_some() && self.taken.get() {
				return Err(ERROR_HOTKEY_ALREADY_REGISTERED.into());
			}
			keys.extend(hotkey.map(|h| (id, h)));
			return Ok(());
		}
		hotkey::unregister(self.window, id);
		hotkey.map_or(Ok(()), |h| h.register(self.window, id))
	}
}

impl std::ops::Drop for Tray {
	fn drop(&mut self) {
		unsafe {
			if !self.silent {
				let _ = WTSUnRegisterSessionNotification(self.window);
				let _ = Shell_NotifyIconW(NIM_DELETE, &self.data(NOTIFY_ICON_DATA_FLAGS(0)));
			}
			let _ = DestroyWindow(self.window);
			if !self.icon.is_invalid() {
				let _ = DestroyIcon(self.icon);
			}
		}
	}
}

/// 放进固定长度的字段，太长就截断，末尾总有结束符。
fn put(to: &mut [u16], text: &str) {
	let room = to.len() - 1;
	let mut length = 0;
	for c in text.chars() {
		let mut pair = [0; 2];
		let units = c.encode_utf16(&mut pair);
		if length + units.len() > room {
			break;
		}
		to[length..length + units.len()].copy_from_slice(units);
		length += units.len();
	}
	to[length] = 0;
}

/// 程序自己的图标，按通知区要的大小取。
fn own_icon() -> HICON {
	let size = unsafe { GetSystemMetrics(SM_CXSMICON) };
	let mut name = [0u16; 260];
	let path = std::env::current_exe().unwrap_or_default();
	put(&mut name, &path.to_string_lossy());
	let mut icons = [HICON::default()];
	unsafe { PrivateExtractIconsW(&name, 0, size, size, Some(&mut icons), None, 0) };
	icons[0]
}

unsafe extern "system" fn procedure(window: HWND, message: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
	let push = |event| {
		EVENTS.with_borrow_mut(|events| events.push_back(event));
		// 直接送来的消息不会叫醒主循环。
		let _ = unsafe { PostMessageW(Some(window), WM_NULL, WPARAM(0), LPARAM(0)) };
	};
	match message {
		CALLBACK => match lparam.0 as u32 {
			WM_LBUTTONUP => push(Event::Order(Order::Settings)),
			WM_RBUTTONUP => {
				let mut p = POINT::default();
				let _ = unsafe { GetCursorPos(&mut p) };
				push(Event::TrayMenu(Point { x: p.x, y: p.y }));
			}
			BALLOON_CLICKED => push(Event::NoticeClicked),
			_ => {}
		},
		WM_WTSSESSION_CHANGE => {
			let what = ["", "接上控制台", "断开控制台", "接上远程", "断开远程", "登录", "注销", "锁屏", "解锁"].get(wparam.0).copied().filter(|what| !what.is_empty());
			log(format_args!("会话变化：{}", what.unwrap_or("其他")));
			if matches!(wparam.0, 2 | 4 | 6 | 7) {
				push(Event::Interrupted);
			}
		}
		// 只为排查：桌面变黑、画面不对常常是睡眠唤醒以后才有的。
		WM_POWERBROADCAST if matches!(wparam.0 as u32, PBT_APMSUSPEND | PBT_APMRESUMEAUTOMATIC) => {
			log(if wparam.0 as u32 == PBT_APMSUSPEND { "系统要睡眠了" } else { "系统从睡眠中醒来" });
			return unsafe { DefWindowProcW(window, message, wparam, lparam) };
		}
		WM_HOTKEY => push(Event::Hotkey(wparam.0 as i32)),
		WM_COPYDATA => {
			let task = DATA.with(|d| d.get().and_then(|data| single::receive(lparam, data)));
			let taken = task.is_some();
			task.map(Event::Task).into_iter().for_each(push);
			return LRESULT(taken as isize);
		}
		// 商店更新、卸载或者注销时系统要关掉本程序。返回以后随时可能被结束，要在这里收拾好。
		WM_ENDSESSION if wparam.0 != 0 => {
			log(format_args!("系统要结束本程序，标志 0x{:X}", lparam.0));
			crate::rescue::settle();
			if !transfer::leave() {
				push(Event::Quit);
			}
		}
		m if m == single::message() => {
			let Some(order) = Order::from_number(wparam.0) else {
				return LRESULT(0);
			};
			push(Event::Order(order));
			return LRESULT(1);
		}
		// 右键菜单的服务进程等着回答，不能放到主循环里再说。
		m if m == single::state_message() => return LRESULT(STATE.get() as isize),
		m if m != 0 && m == TASKBAR.get() => push(Event::Taskbar),
		_ => return unsafe { DefWindowProcW(window, message, wparam, lparam) },
	}
	LRESULT(0)
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn long_text_is_cut_between_characters() {
		let mut field = [7u16; 4];
		put(&mut field, "一二三四");
		assert_eq!(field, [0x4E00, 0x4E8C, 0x4E09, 0]);
		// 占两个单元的字符不能切成一半。
		put(&mut field, "一二😀");
		assert_eq!(field[..3], [0x4E00, 0x4E8C, 0]);
	}
}
