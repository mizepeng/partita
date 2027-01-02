//! 提示连着两次没能正常启动的进程，换回经典版也在这里做完，不用主程序。
//!
//! 用系统自带的任务对话框：本程序自己的窗口要用显卡画，显卡出问题时正好打不开。
//! 查找、下载、核对、启动安装程序还是 [`crate::update`] 的子进程，步骤和「关于」页里的一样：用户看过说明、答应了才下载，备份好了才启动安装程序。

use std::cell::RefCell;
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{ChildStdin, Command};
use std::sync::mpsc::{Receiver, TryRecvError, channel};

use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, S_FALSE, S_OK, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Controls::{
	PBST_NORMAL, TASKDIALOG_BUTTON, TASKDIALOG_ELEMENTS, TASKDIALOG_FLAGS, TASKDIALOG_MESSAGES, TASKDIALOG_NOTIFICATIONS, TASKDIALOGCONFIG, TASKDIALOGCONFIG_0, TD_WARNING_ICON, TDE_CONTENT, TDF_ALLOW_DIALOG_CANCELLATION, TDF_CALLBACK_TIMER,
	TDF_CAN_BE_MINIMIZED, TDF_SHOW_MARQUEE_PROGRESS_BAR, TDF_SIZE_TO_CONTENT, TDF_USE_COMMAND_LINKS, TDF_USE_HICON_MAIN, TDM_CLICK_BUTTON, TDM_ENABLE_BUTTON, TDM_SET_ELEMENT_TEXT, TDM_SET_MARQUEE_PROGRESS_BAR, TDM_SET_PROGRESS_BAR_MARQUEE,
	TDM_SET_PROGRESS_BAR_POS, TDM_SET_PROGRESS_BAR_STATE, TDN_BUTTON_CLICKED, TDN_CREATED, TDN_TIMER, TaskDialogIndirect,
};
use windows::Win32::UI::WindowsAndMessaging::{
	CreateWindowExW, DefWindowProcW, FindWindowW, HWND_NOTOPMOST, HWND_TOPMOST, ICON_BIG, ICON_SMALL, IDI_WARNING, LoadIconW, RegisterClassW, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SendMessageW, SetForegroundWindow, SetWindowPos, WINDOW_EX_STYLE,
	WM_SETICON, WNDCLASSW, WS_POPUP,
};
use windows::core::{HRESULT, HSTRING, PCWSTR, Result, w};

use super::write;
use crate::edition::Version;
use crate::metrics::{self, log};
use crate::replace::patiently;
use crate::settings::AppSettings;
use crate::settings::store::{FILE_NAME, Store};
use crate::settings::switch::Backup;
use crate::text::settings as words;
use crate::text::switch as swap;
use crate::text::{self, Language};
use crate::update::{Errand, Order, Rehearsal, Release, Said, Sent, Status, Verdict, verdict};
use crate::{desktop, jobs, single};

/// 按钮的编号从这里开始。
const FIRST: i32 = 100;

/// 最多等主程序退出这么多秒。
const PATIENCE: f64 = 10.0;

/// 自动检查用：这个文件里写着替身服务器，每次换之前都重新读。只在隔离桌面上算数。
pub const REHEARSAL: &str = "PARTITA_RESCUE_REHEARSAL";

/// 一个对话框。
struct Dialog<'a> {
	heading: &'a str,
	text: &'a str,
	/// 从上到下或者从左到右。
	buttons: &'a [&'a str],
	/// 按钮写成一行一个，换行以后是小字的说明。
	links: bool,
	/// 带进度条，由它推进，做完就关。
	work: Option<&'a RefCell<Work>>,
}

fn send(window: HWND, message: TASKDIALOG_MESSAGES, first: usize, second: isize) {
	unsafe { SendMessageW(window, message.0 as u32, Some(WPARAM(first)), Some(LPARAM(second))) };
}

fn set_text(window: HWND, element: TASKDIALOG_ELEMENTS, text: &str) {
	let text = HSTRING::from(text);
	send(window, TDM_SET_ELEMENT_TEXT, element.0 as usize, text.as_ptr() as isize);
}

unsafe extern "system" fn follow(window: HWND, event: u32, _: WPARAM, _: LPARAM, work: isize) -> HRESULT {
	// 这个进程不在前台时，对话框可能被别的窗口挡着。提到最上面再放下来，不抢正在用的键盘。
	if event == TDN_CREATED.0 as u32 {
		unsafe {
			for after in [HWND_TOPMOST, HWND_NOTOPMOST] {
				let _ = SetWindowPos(window, Some(after), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
			}
			let icon = GetModuleHandleW(None).and_then(|own| LoadIconW(Some(own.into()), PCWSTR(std::ptr::without_provenance(1))));
			for size in [ICON_SMALL, ICON_BIG] {
				SendMessageW(window, WM_SETICON, Some(WPARAM(size as usize)), icon.as_ref().ok().map(|icon| LPARAM(icon.0 as isize)));
			}
		}
	}
	let Some(work) = (unsafe { (work as *const RefCell<Work>).as_ref() }) else {
		return S_OK;
	};
	// 改文字、点按钮时会再进来一次，那时正借着。
	let Ok(mut work) = work.try_borrow_mut() else {
		return S_OK;
	};
	match TASKDIALOG_NOTIFICATIONS(event as i32) {
		TDN_CREATED => {
			work.show(window);
			S_OK
		}
		TDN_TIMER => {
			let over = work.tend(window);
			drop(work);
			if over {
				send(window, TDM_ENABLE_BUTTON, FIRST as usize, 1);
				send(window, TDM_CLICK_BUTTON, FIRST as usize, 0);
			}
			S_OK
		}
		TDN_BUTTON_CLICKED if work.verdict.is_none() => {
			// 子进程说取消了再关。安装程序已经启动的，要等它。
			work.cancel();
			S_FALSE
		}
		_ => S_OK,
	}
}

/// 警告图标，和要另外加上的标记。叫系统自己去取的，弹出时会响一声提示音，正式使用时要的就是这样。
/// 自动检查在后台跑，`silent` 时自己取好同一个图标交给它，看起来一样，不出声。
fn warning(silent: bool) -> (TASKDIALOGCONFIG_0, TASKDIALOG_FLAGS) {
	match silent.then(|| unsafe { LoadIconW(None, IDI_WARNING) }) {
		Some(Ok(icon)) => (TASKDIALOGCONFIG_0 { hMainIcon: icon }, TDF_USE_HICON_MAIN),
		Some(Err(_)) => Default::default(),
		None => (TASKDIALOGCONFIG_0 { pszMainIcon: TD_WARNING_ICON }, TASKDIALOG_FLAGS(0)),
	}
}

impl Dialog<'_> {
	/// 返回点了第几个按钮，关掉的是空的。
	fn show(&self) -> Result<Option<usize>> {
		let labels: Vec<HSTRING> = self.buttons.iter().map(|&label| label.into()).collect();
		let buttons: Vec<TASKDIALOG_BUTTON> = labels.iter().zip(FIRST..).map(|(label, id)| TASKDIALOG_BUTTON { nButtonID: id, pszButtonText: PCWSTR(label.as_ptr()) }).collect();
		let (title, heading, content) = (HSTRING::from(text::product()), HSTRING::from(self.heading), HSTRING::from(self.text));
		let mut flags = TDF_ALLOW_DIALOG_CANCELLATION | TDF_CAN_BE_MINIMIZED | TDF_SIZE_TO_CONTENT;
		if self.links {
			flags |= TDF_USE_COMMAND_LINKS;
		}
		if self.work.is_some() {
			flags |= TDF_SHOW_MARQUEE_PROGRESS_BAR | TDF_CALLBACK_TIMER;
		}
		let (icon, own) = if self.links { warning(!desktop::host::on_real_desktop()) } else { Default::default() };
		flags |= own;
		let config = TASKDIALOGCONFIG {
			cbSize: size_of::<TASKDIALOGCONFIG>() as u32,
			dwFlags: flags,
			pszWindowTitle: PCWSTR(title.as_ptr()),
			Anonymous1: icon,
			pszMainInstruction: PCWSTR(heading.as_ptr()),
			pszContent: PCWSTR(content.as_ptr()),
			cButtons: buttons.len() as u32,
			pButtons: buttons.as_ptr(),
			nDefaultButton: FIRST,
			pfCallback: Some(follow),
			lpCallbackData: self.work.map_or(0, |work| std::ptr::from_ref(work) as isize),
			..Default::default()
		};
		log(format_args!("对话框：{}：{}〔{}〕", self.heading, self.text.replace('\n', "／"), self.buttons.iter().map(|b| b.lines().next().unwrap_or_default()).collect::<Vec<_>>().join("、")));
		let mut clicked = 0;
		unsafe { TaskDialogIndirect(&config, Some(&mut clicked), None, None) }?;
		Ok(usize::try_from(clicked - FIRST).ok())
	}
}

/// 正在跑的一个更新子进程，做到哪一步。
struct Work {
	data: PathBuf,
	/// 断开以后它就结束。
	to: Option<ChildStdin>,
	said: Receiver<Said>,
	release: Option<Release>,
	/// 换之前刚写的备份，没有换成就删掉。
	backup: Option<Backup>,
	status: Status,
	verdict: Option<Verdict>,
}

fn rehearsal() -> Option<Rehearsal> {
	let file = std::env::var_os(REHEARSAL).filter(|_| !desktop::host::on_real_desktop())?;
	serde_json::from_slice(&std::fs::read(file).ok()?).ok()
}

impl Work {
	fn start(data: &Path, errand: Errand, release: Option<Release>) -> std::io::Result<Self> {
		let order = Order { errand, english: text::language() == Language::English, folder: single::switch_folder(data), rehearsal: rehearsal() };
		let mut child = jobs::spawn(&["--update"], true, true)?;
		let (sender, said) = channel();
		let output = BufReader::new(child.stdout.take().expect("已要求建管道"));
		let to = child.stdin.take();
		std::thread::spawn(move || {
			for one in output.lines().map_while(std::result::Result::ok).filter_map(|line| serde_json::from_str(&line).ok()) {
				let _ = sender.send(one);
			}
			let _ = child.wait();
		});
		let status = if release.is_some() { Status::Downloading } else { Status::Checking };
		let mut work = Self { data: data.to_owned(), to, said, release, backup: None, status, verdict: None };
		work.tell(&Sent::Start(Box::new(order)));
		Ok(work)
	}

	fn tell(&mut self, sent: &Sent) {
		if let Some(to) = &mut self.to {
			let _ = writeln!(to, "{}", serde_json::to_string(sent).expect("只有文字和数")).and_then(|()| to.flush());
		}
	}

	fn cancel(&mut self) {
		if matches!(self.status, Status::Checking | Status::Downloading) {
			self.tell(&Sent::Cancel);
			// 查找的那一步它不听取消，断开就行。
			if self.status == Status::Checking {
				(self.to, self.verdict) = (None, Some(Verdict::Stay(String::new())));
			}
		}
	}

	/// 现在到了哪一步的说法。
	fn words(&self) -> String {
		match self.status {
			Status::Downloading => self.release.as_ref().map(|r| swap::downloading(r.version)).unwrap_or_default(),
			Status::Verifying => swap::verifying().to_owned(),
			Status::BackingUp => swap::backing_up().to_owned(),
			Status::Installing => swap::installing().to_owned(),
			Status::Idle | Status::Checking | Status::UpToDate | Status::Available | Status::Failed => swap::checking().to_owned(),
		}
	}

	fn show(&self, window: HWND) {
		set_text(window, TDE_CONTENT, &self.words());
		let known = self.status == Status::Downloading;
		send(window, TDM_SET_MARQUEE_PROGRESS_BAR, usize::from(!known), 0);
		if known {
			send(window, TDM_SET_PROGRESS_BAR_STATE, PBST_NORMAL as usize, 0);
			send(window, TDM_SET_PROGRESS_BAR_POS, 0, 0);
		} else {
			send(window, TDM_SET_PROGRESS_BAR_MARQUEE, 1, 0);
		}
		send(window, TDM_ENABLE_BUTTON, FIRST as usize, isize::from(known || self.status == Status::Checking));
	}

	/// 听子进程说到哪里了，有了结果返回真。
	fn tend(&mut self, window: HWND) -> bool {
		while self.verdict.is_none() {
			let said = match self.said.try_recv() {
				Ok(said) => Some(said),
				Err(TryRecvError::Empty) => return false,
				Err(TryRecvError::Disconnected) => None,
			};
			match said {
				Some(Said::Stage(status)) => {
					self.status = status;
					self.show(window);
				}
				Some(Said::Progress(done)) => send(window, TDM_SET_PROGRESS_BAR_POS, (done * 100.0) as usize, 0),
				Some(Said::Ready) => {
					self.status = Status::BackingUp;
					self.show(window);
					self.back_up();
				}
				Some(Said::Started) => log("启动了经典版的安装程序"),
				said => {
					// 不知道安装程序后来怎样，备份留着。
					if said.is_none() && self.status == Status::Installing {
						self.backup = None;
					}
					self.verdict = Some(verdict(said));
				}
			}
		}
		if let Some(backup) = self.backup.take() {
			backup.delete();
		}
		true
	}

	/// 整套备份磁盘上的设置，好了才让子进程启动安装程序。主程序不在，没有更新的了。
	fn back_up(&mut self) {
		let Some(version) = self.release.as_ref().map(|r| r.version) else {
			return;
		};
		let written = Store::new(&self.data).and_then(|store| {
			let settings = match patiently(|| std::fs::read(store.folder().join(FILE_NAME))) {
				Err(error) if error.kind() == std::io::ErrorKind::NotFound => AppSettings::default().to_json()?.into_bytes(),
				read => read?,
			};
			store.back_up_switch(&settings, Version::own(), version)
		});
		match written {
			Ok(backup) => {
				self.backup = Some(backup);
				self.tell(&Sent::Go);
			}
			Err(error) => {
				self.to = None;
				self.verdict = Some(Verdict::Failed { reason: swap::failed(&swap::backup_failed(&text::reason(&error))), spare: false });
			}
		}
	}
}

/// 做一件事，开着带进度条的对话框等它做完。
fn wait(data: &Path, errand: Errand, release: Option<Release>) -> Result<Verdict> {
	let work = match Work::start(data, errand, release) {
		Ok(work) => RefCell::new(work),
		Err(error) => return Ok(Verdict::Failed { reason: swap::failed(&error.to_string()), spare: false }),
	};
	let first = work.borrow().words();
	Dialog { heading: swap::label(), text: &first, buttons: &[text::cancel()], links: false, work: Some(&work) }.show()?;
	Ok(work.into_inner().verdict.unwrap_or_else(|| Verdict::Stay(String::new())))
}

/// 换回经典版。能走到底时安装程序会让本进程退出，回来了就是没有换成，返回要说的话，用户自己取消的是空的。
fn go_back(data: &Path, spare: &mut bool) -> Result<String> {
	let release = match wait(data, Errand::FindClassic { spare: *spare }, None)? {
		Verdict::Found(release) => release,
		Verdict::Stay(words) => return Ok(words),
		Verdict::Failed { reason, .. } => return Ok(reason),
	};
	let ready = single::switch_folder(data).join(release.version.installer()).exists();
	let (title, text) = (swap::consent_title(release.version), swap::consent(release.megabytes().as_deref(), ready, Version::own()));
	let answer = Dialog { heading: &title, text: &text, buttons: &[if ready { swap::start_ready() } else { swap::start() }, text::cancel()], links: false, work: None }.show()?;
	if answer != Some(0) {
		return Ok(String::new());
	}
	log(format_args!("用户同意换回经典版 {}", release.version));
	match wait(data, Errand::Install(release.clone()), Some(release))? {
		Verdict::Failed { reason, spare: another } => {
			*spare = another;
			Ok(reason)
		}
		Verdict::Stay(words) => Ok(words),
		Verdict::Found(_) => Ok(String::new()),
	}
}

/// 和主程序用一样的语言。配置可能正是启动不了的原因，所以只看这一项，读不出来就跟随系统。
fn speak(data: &Path) {
	let saved: Option<serde_json::Value> = std::fs::read(data.join(FILE_NAME)).ok().and_then(|text| serde_json::from_slice(&text).ok());
	text::set_language(match saved.as_ref().and_then(|s| s.get("Language")).and_then(serde_json::Value::as_str) {
		Some("Chinese") => Language::Chinese,
		Some("English") => Language::English,
		_ => text::system_language(),
	});
}

/// 安装程序要换文件时会让正在运行的都退出，本进程也要听。
unsafe extern "system" fn obey(window: HWND, message: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
	if message == single::message() && single::Order::from_number(wparam.0) == Some(single::Order::Exit) {
		log("安装程序要换文件，提示启动情况的进程退出");
		std::process::exit(0);
	}
	unsafe { DefWindowProcW(window, message, wparam, lparam) }
}

fn listen() -> Result<()> {
	unsafe {
		let class = WNDCLASSW { lpfnWndProc: Some(obey), lpszClassName: w!("PartitaRescue"), hInstance: GetModuleHandleW(None)?.into(), ..Default::default() };
		RegisterClassW(&class);
		CreateWindowExW(WINDOW_EX_STYLE(0), class.lpszClassName, None, WS_POPUP, 0, 0, 0, 0, None, None, Some(class.hInstance), None).map(|_| ())
	}
}

/// 进程的入口，第一个参数是数据文件夹。
pub fn serve(arguments: &[String]) -> Result<()> {
	let Some(data) = arguments.first().map(PathBuf::from) else {
		return Ok(());
	};
	speak(&data);
	let Some(only) = single::claim(&data.join(super::FILE), 0.0)? else {
		log("已经在问了");
		unsafe {
			if let Ok(window) = FindWindowW(w!("#32770"), &HSTRING::from(text::product())) {
				let _ = SetForegroundWindow(window);
			}
		}
		return Ok(());
	};
	listen()?;
	// 让主程序先退干净，再试一次时才不会以为它还在运行。
	drop(single::claim(&data, PATIENCE)?);
	let (mut said, mut spare) = (String::new(), false);
	loop {
		let text = if said.is_empty() { swap::rescue_text().to_owned() } else { format!("{said}\n\n{}", swap::rescue_text()) };
		let heading = if said.is_empty() { swap::rescue_title() } else { swap::rescue_failed() };
		match (Dialog { heading, text: &text, buttons: &[swap::rescue_back(), swap::rescue_again(), swap::rescue_close()], links: true, work: None }).show()? {
			Some(0) => said = go_back(&data, &mut spare)?,
			answer => {
				// 问过了。再有一次没能正常启动，就再问。
				write(&data, super::MOST - 1);
				drop(only);
				if answer == Some(1) {
					log("用户要再试一次");
					let started = std::env::current_exe().and_then(|exe| Command::new(exe).arg("--data").arg(&data).arg("--log").arg(metrics::log_path()).spawn());
					if let Err(error) = started {
						log(format_args!("重新打开失败：{error}"));
						crate::ask::say(&words::update_installer_failed(&error.to_string()));
					}
				} else {
					log("用户先不管");
				}
				return Ok(());
			}
		}
	}
}

#[cfg(test)]
mod tests {
	use super::*;
	use std::ffi::c_void;
	use std::sync::atomic::{AtomicU32, Ordering};
	use windows::Win32::System::LibraryLoader::{GetProcAddress, LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW};
	use windows::Win32::System::Memory::{PAGE_EXECUTE_READWRITE, VirtualProtect};
	use windows::Win32::System::StationsAndDesktops::{CloseDesktop, CreateDesktopW, DESKTOP_CONTROL_FLAGS, SetThreadDesktop};
	use windows::core::s;

	static RUNG: AtomicU32 = AtomicU32::new(0);

	extern "system" fn ring(_: *const c_void, _: *const c_void, _: u32) -> i32 {
		RUNG.fetch_add(1, Ordering::SeqCst);
		1
	}

	/// 把系统出声的函数换成只记次数的，只在这个测试进程里有效，真的不会响。
	fn gag() {
		unsafe {
			for (library, name) in [(w!("user32.dll"), s!("MessageBeep")), (w!("win32u.dll"), s!("NtUserMessageBeep")), (w!("winmm.dll"), s!("PlaySoundW")), (w!("winmm.dll"), s!("PlaySoundA"))] {
				let library = LoadLibraryExW(library, None, LOAD_LIBRARY_SEARCH_SYSTEM32).unwrap();
				let at = GetProcAddress(library, name).unwrap() as *mut u8;
				// 跳到后面八个字节写着的地址。
				let mut jump = [0xFF, 0x25, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0];
				jump[6..].copy_from_slice(&(ring as *const () as u64).to_le_bytes());
				let mut before = Default::default();
				VirtualProtect(at.cast(), jump.len(), PAGE_EXECUTE_READWRITE, &mut before).unwrap();
				std::ptr::copy_nonoverlapping(jump.as_ptr(), at, jump.len());
				VirtualProtect(at.cast(), jump.len(), before, &mut before).unwrap();
			}
		}
	}

	/// 出来以后自己点第一个按钮。
	unsafe extern "system" fn close(window: HWND, event: u32, _: WPARAM, _: LPARAM, _: isize) -> HRESULT {
		if event == TDN_TIMER.0 as u32 {
			send(window, TDM_CLICK_BUTTON, FIRST as usize, 0);
		}
		S_OK
	}

	/// 弹一次带警告图标的，返回响了几声。
	fn rings(silent: bool) -> u32 {
		let before = RUNG.load(Ordering::SeqCst);
		let (icon, own) = warning(silent);
		let button = TASKDIALOG_BUTTON { nButtonID: FIRST, pszButtonText: w!("好") };
		let config = TASKDIALOGCONFIG {
			cbSize: size_of::<TASKDIALOGCONFIG>() as u32,
			dwFlags: TDF_CALLBACK_TIMER | own,
			Anonymous1: icon,
			pszMainInstruction: w!("测试"),
			cButtons: 1,
			pButtons: &button,
			pfCallback: Some(close),
			..Default::default()
		};
		let mut clicked = 0;
		unsafe { TaskDialogIndirect(&config, Some(&mut clicked), None, None) }.unwrap();
		assert_eq!(clicked, FIRST);
		RUNG.load(Ordering::SeqCst) - before
	}

	#[test]
	fn only_checks_are_silent() {
		gag();
		// 窗口开在另建的桌面上，正在用电脑的人看不到。
		std::thread::spawn(|| unsafe {
			let desktop = CreateDesktopW(&HSTRING::from(format!("PartitaDialog-{}", std::process::id())), PCWSTR::null(), None, DESKTOP_CONTROL_FLAGS(0), 0x1FF, None).unwrap();
			SetThreadDesktop(desktop).unwrap();
			let (usual, silent) = (rings(false), rings(true));
			let _ = CloseDesktop(desktop);
			assert!(usual > 0, "正式使用时应该有提示音");
			assert_eq!(silent, 0, "自动检查时不能出声");
		})
		.join()
		.unwrap();
	}
}
