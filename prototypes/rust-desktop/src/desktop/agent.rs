//! 桌面助手：一个单独的进程，和资源管理器打交道的事都在这里做。
//!
//! 主程序不用加载外壳组件，资源管理器卡住时也不会跟着卡。主程序不管是正常退出还是被强制结束，
//! 管道都会断开，助手据此恢复系统图标，所以它同时是守护进程。

use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet, VecDeque};
use std::io::{BufRead, BufReader, Write};
use std::os::windows::io::AsRawHandle;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command as Program, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex};

use serde::{Deserialize, Serialize};
use windows::Win32::Foundation::{E_FAIL, ERROR_FILE_NOT_FOUND, ERROR_PATH_NOT_FOUND, GetLastError, HANDLE, HWND, LPARAM, LRESULT, WAIT_OBJECT_0, WPARAM};
use windows::Win32::Storage::FileSystem::GetFileAttributesW;
use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE, CoInitializeEx, CoTaskMemFree};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Registry::{HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE};
use windows::Win32::System::Threading::{CREATE_NO_WINDOW, CreateEventW, ExitProcess, SetEvent, WaitForSingleObject};
use windows::Win32::UI::Accessibility::{HWINEVENTHOOK, SetWinEventHook, UnhookWinEvent};
use windows::Win32::UI::Controls::LVM_CANCELEDITLABEL;
use windows::Win32::UI::Shell::Common::ITEMIDLIST;
use windows::Win32::UI::Shell::{
	FOLDERID_Desktop, GPFIDL_DEFAULT, SHCNE_ASSOCCHANGED, SHCNE_ID, SHCNE_UPDATEDIR, SHCNE_UPDATEIMAGE, SHCNE_UPDATEITEM, SHCNRF_NewDelivery, SHCNF_PATHW, SHCNRF_ShellLevel,
	SHChangeNotification_Lock, SHChangeNotification_Unlock, SHChangeNotify, SHChangeNotifyEntry, SHChangeNotifyRegister, SHGetKnownFolderIDList, SHGetPathFromIDListEx,
};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{Error, HSTRING, PCWSTR, Result, w};

use super::folder::{Watch, is_replacement};
use super::host::{self, Desktop};
use super::layout::Snapshot;
use super::view::{Source, View, desktop_folders};
use crate::badges::Stale;
use crate::clock::is_windows_10;
use crate::metrics::{self, log, now};
use crate::model::Point;
use crate::registry::KeyWatch;
use crate::text::fold;
use crate::{rescue, trial};

/// 主程序让助手做的事，一行一条。
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Command {
	/// 藏起系统的图标列表，之后一直看住。
	Hide,
	/// 恢复显示。
	Show,
	Move {
		keys: Vec<String>,
		points: Vec<Point>,
	},
	/// 过一会儿重新读两次，资源管理器更新得没那么快。
	Refresh,
	/// 用户按了 F5：视图里有磁盘上已经没有的项目时，立即让资源管理器重新列一遍。
	Repair,
	ClearSelection,
	/// 桌面视图的命令，编号见 [`host`]。
	Run(u32),
	/// 缩放变了：让系统列表显示出来重新排好，再藏回去。
	Relayout,
	/// 主程序只是要重启自己。试用时据此知道不用把正式版开回来。
	Stay,
	/// 自动测试用：发一条角标变化的通知。隔离桌面上没有外壳转发，只能收到自己进程发的。
	Notify { path: PathBuf, folder: bool },
}

/// 助手告诉主程序的事，一行一条。
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Event {
	/// 桌面有变化，这是最新的样子。
	Snapshot(Snapshot),
	/// 资源管理器重启过。接下来的快照是全新的，不要和以前的比。
	Replaced,
	/// 用户在系统里开关了「显示桌面图标」，或改了隐藏文件、扩展名这些设置。
	Settings {
		icons_off: bool,
	},
	/// 资源管理器想在藏起来的列表里改名（右键新建之后），已经替它取消，要在自己的界面上接着改。
	Renaming(String),
	Renamed {
		from: PathBuf,
		to: PathBuf,
	},
	/// 这些文件的内容变了，快照看不出来，图标和提示要重新取。
	Touched(Vec<PathBuf>),
	/// 文件没变，角标或者盾牌变了，这些图标要重新取。
	Stale(Stale),
	/// [`Command::Relayout`] 做完了。
	Relaid,
}

/// 兜底的定时检查。有些变化没有通知，比如在「查看」里改图标大小。
const POLL: f64 = 3.0;
/// 文件变动以后先尽快读一次，再补读一次。
const SOON: f64 = 0.3;
const LATER: f64 = 1.2;
/// 资源管理器刚重启、图标还没出来时，隔这么久看一次。
const RETRY: f64 = 0.2;
/// 等系统列表按新的缩放排好，最多等这么久。
const RELAYOUT_MOST: f64 = 4.0;
/// 角标变化的通知常常一来一大批，攒这么久再一起说。
const GATHER: f64 = 0.5;

/// 临时的壁纸窗口最多存在这么久。用户的日志里是 38 到 102 毫秒，留得久的是常驻的壁纸层。
const PASSING: f64 = 1.0;
/// 临时的壁纸窗口撤走以后，等这么久再让桌面重画。
const SETTLED: f64 = 0.3;
/// 两次重画至少隔这么久。
const REPAINT_EVERY: f64 = 3.0;

/// 系统的角标变化通知送来的消息。
const CHANGED: u32 = WM_APP + 1;

/// 快捷方式属性里勾的「以管理员身份运行此程序」记在这里，快捷方式文件本身不变。
const LAYERS: PCWSTR = w!(r"Software\Microsoft\Windows NT\CurrentVersion\AppCompatFlags\Layers");

/// 列表是不是由我们藏起来的。管道断开时由另一个线程恢复，所以放在这里。
static HIDDEN: AtomicBool = AtomicBool::new(false);
/// 系统广播「任务栏建好了」用的消息编号。
static TASKBAR_CREATED: AtomicU32 = AtomicU32::new(0);

/// 资源管理器那边发生的事，由系统回调记下，回到循环里再处理。
#[derive(Clone, Copy, PartialEq)]
enum Seen {
	ListShown(HWND),
	Editing(HWND),
	MenuClosed,
	Restarted,
}

thread_local! {
	static SEEN: RefCell<VecDeque<Seen>> = const { RefCell::new(VecDeque::new()) };
	/// 攒着的角标变化，和什么时候说。
	static STALE: RefCell<Option<(f64, Stale)>> = const { RefCell::new(None) };
	/// Windows 10 上盖住桌面的临时壁纸窗口，和出现的时刻。
	static COVER: Cell<Option<(HWND, f64)>> = const { Cell::new(None) };
	/// 它撤走以后什么时候让桌面重画。
	static BARE: Cell<f64> = const { Cell::new(f64::MAX) };
}

/// Windows 10 上换壁纸、切回桌面时，资源管理器会临时铺一个壁纸窗口：盖住全部显示器、鼠标能穿过、不激活。
/// 淡入用的分层窗口不算，它撤走时系统自己会画好。
fn is_passing(window: HWND) -> bool {
	let style = WINDOW_EX_STYLE(unsafe { GetWindowLongPtrW(window, GWL_EXSTYLE) } as u32);
	style & (WS_EX_TRANSPARENT | WS_EX_NOACTIVATE | WS_EX_LAYERED) == WS_EX_TRANSPARENT | WS_EX_NOACTIVATE && host::is_whole(window)
}

unsafe extern "system" fn on_event(_: HWINEVENTHOOK, event: u32, window: HWND, object: i32, _: i32, _: u32, _: u32) {
	if window.is_invalid() {
		return;
	}
	if object == OBJID_WINDOW.0 && matches!(event, EVENT_OBJECT_DESTROY | EVENT_OBJECT_HIDE) {
		if let Some((_, shown)) = COVER.get().filter(|c| c.0 == window) {
			COVER.set(None);
			let lasted = now() - shown;
			if lasted < PASSING {
				BARE.set(now() + SETTLED);
			}
			log(format_args!("桌面助手：盖住桌面的壁纸窗口 {window:?} 撤走了，存在 {:.0} 毫秒{}", lasted * 1000.0, if lasted < PASSING { "" } else { "，不当作临时的" }));
		}
		return;
	}
	if object == OBJID_WINDOW.0 && event == EVENT_OBJECT_SHOW && host::class_is(window, "WorkerW") && is_windows_10() {
		COVER.set(is_passing(window).then(|| (window, now())));
		BARE.set(f64::MAX);
	}
	// 任务栏的界面事件很多，先用只看这个窗口的条件筛掉。
	let seen = match event {
		EVENT_SYSTEM_MENUPOPUPEND => Seen::MenuClosed,
		EVENT_OBJECT_SHOW if object == OBJID_WINDOW.0 && host::class_is(window, "SysListView32") => Seen::ListShown(window),
		// 藏着的列表里的改名框不会触发「显示」，要靠创建和获得焦点来发现。
		EVENT_OBJECT_CREATE | EVENT_OBJECT_SHOW | EVENT_OBJECT_FOCUS if host::class_is(window, "Edit") => Seen::Editing(window),
		_ => return,
	};
	SEEN.with_borrow_mut(|list| {
		if !list.contains(&seen) {
			list.push_back(seen);
		}
	});
}

unsafe extern "system" fn procedure(window: HWND, message: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
	if message != 0 && message == TASKBAR_CREATED.load(Ordering::Relaxed) {
		SEEN.with_borrow_mut(|list| list.push_back(Seen::Restarted));
	}
	if message == CHANGED {
		note_change(HANDLE(wparam.0 as *mut _), lparam.0 as u32);
		return LRESULT(0);
	}
	unsafe { DefWindowProcW(window, message, wparam, lparam) }
}

/// 角标软件发来的一条通知：git 提交、网盘同步完成以后，文件没变，角标变了。资源管理器也是靠它刷新的。
fn note_change(change: HANDLE, process: u32) {
	let (mut ids, mut event) = (std::ptr::null_mut::<*mut ITEMIDLIST>(), 0);
	let lock = unsafe { SHChangeNotification_Lock(change, process, Some(&mut ids), Some(&mut event)) };
	if lock.is_invalid() {
		return;
	}
	let event = SHCNE_ID(event as u32);
	let mut path = [0u16; 1024];
	let all = event.0 & (SHCNE_UPDATEIMAGE.0 | SHCNE_ASSOCCHANGED.0) != 0;
	// 不在文件系统里的没有路径，不管。
	let found = !all && !ids.is_null() && unsafe { !(*ids).is_null() && SHGetPathFromIDListEx(*ids, &mut path, GPFIDL_DEFAULT).as_bool() };
	let _ = unsafe { SHChangeNotification_Unlock(lock) };
	if !all && !found {
		return;
	}
	STALE.with_borrow_mut(|stale| {
		let (_, stale) = stale.get_or_insert_with(|| (now() + GATHER, Stale::Some { items: HashSet::new(), folders: HashSet::new() }));
		if all {
			*stale = Stale::All;
		} else if let Stale::Some { items, folders } = stale {
			let length = path.iter().position(|&c| c == 0).unwrap_or(path.len());
			let path = fold(String::from_utf16_lossy(&path[..length]).trim_end_matches('\\'));
			if event.0 & SHCNE_UPDATEDIR.0 != 0 { folders } else { items }.insert(path);
		}
	});
}

/// 接收所有位置的角标变化通知。收不到只是角标更新得慢，图标照常显示。
fn listen_for_changes(window: HWND) -> Result<()> {
	unsafe {
		// 以管理员身份运行时，放行资源管理器发来的。
		let _ = ChangeWindowMessageFilterEx(window, CHANGED, MSGFLT_ALLOW, None);
		let desktop = SHGetKnownFolderIDList(&FOLDERID_Desktop, 0, None)?;
		let entry = SHChangeNotifyEntry { pidl: desktop, fRecursive: true.into() };
		let events = SHCNE_UPDATEITEM.0 | SHCNE_UPDATEDIR.0 | SHCNE_UPDATEIMAGE.0 | SHCNE_ASSOCCHANGED.0;
		let registered = SHChangeNotifyRegister(window, SHCNRF_ShellLevel | SHCNRF_NewDelivery, events as i32, CHANGED, 1, &entry);
		CoTaskMemFree(Some(desktop.cast_const().cast()));
		if registered == 0 { Err(Error::new(E_FAIL, "注册失败")) } else { Ok(()) }
	}
}

/// 收广播用的窗口，从不显示。
fn listen_for_taskbar() -> Result<HWND> {
	unsafe {
		TASKBAR_CREATED.store(RegisterWindowMessageW(w!("TaskbarCreated")), Ordering::Relaxed);
		let instance = GetModuleHandleW(None)?.into();
		RegisterClassW(&WNDCLASSW { lpfnWndProc: Some(procedure), hInstance: instance, lpszClassName: w!("PartitaRustDesktopAgent"), ..Default::default() });
		CreateWindowExW(WS_EX_TOOLWINDOW, w!("PartitaRustDesktopAgent"), None, WS_POPUP, 0, 0, 0, 0, None, None, Some(instance), None)
	}
}

/// 视图里列着、磁盘上却没有了的项目。改名、删除之后资源管理器偶尔没跟上，图标就成了点不动的幽灵。
#[derive(Default)]
struct Ghosts {
	since: HashMap<String, f64>,
	/// 让资源管理器刷新过几次。
	tries: HashMap<String, u32>,
	last: Option<f64>,
}

impl Ghosts {
	/// 视图落后这么久才算没跟上。
	const GRACE: f64 = 5.0;
	/// 两次自动修复至少隔这么久。
	const GAP: f64 = 30.0;
	/// 修过这么多次还在，就不再自动修，免得没完没了地刷新。
	const TRIES: u32 = 2;

	/// 要不要现在让资源管理器刷新。`asked` 是用户按了 F5，不等也不限次数。
	fn due(&mut self, missing: &[String], now: f64, asked: bool) -> bool {
		self.since.retain(|key, _| missing.contains(key));
		self.tries.retain(|key, _| missing.contains(key));
		for key in missing {
			self.since.entry(key.clone()).or_insert(now);
		}
		let waiting = |key: &&String| asked || (now - self.since[*key] >= Self::GRACE && self.tries.get(*key).copied().unwrap_or(0) < Self::TRIES);
		let due: Vec<String> = missing.iter().filter(waiting).cloned().collect();
		if due.is_empty() || (!asked && self.last.is_some_and(|last| now - last < Self::GAP)) {
			return false;
		}
		self.last = Some(now);
		for key in due {
			*self.tries.entry(key).or_default() += 1;
		}
		true
	}
}

/// 磁盘上确实没有。网络断开、没有权限这些不算。
fn is_missing(path: &str) -> bool {
	// 加前缀按原样查，名称末尾的点和空格不会被去掉。
	let literal = path.strip_prefix(r"\\").map_or_else(|| format!(r"\\?\{path}"), |rest| format!(r"\\?\UNC\{rest}"));
	unsafe {
		if GetFileAttributesW(&HSTRING::from(literal)) != u32::MAX {
			return false;
		}
		let code = GetLastError();
		code == ERROR_FILE_NOT_FOUND || code == ERROR_PATH_NOT_FOUND
	}
}

/// 等系统列表按新的缩放重新排好。
struct Settling {
	before: Option<Snapshot>,
	last: Option<Snapshot>,
	started: f64,
}

struct Agent {
	source: Source,
	view: Option<View>,
	hooks: Vec<HWINEVENTHOOK>,
	/// 挂着钩子的那个资源管理器。
	hooked: Option<Desktop>,
	last: Option<Snapshot>,
	/// 什么时候再读，从早到晚。
	reads: Vec<f64>,
	next_poll: f64,
	folders: Vec<Watch>,
	/// 「显示桌面图标」等设置所在的键。
	settings: Option<KeyWatch>,
	/// 当前用户和所有用户的 [`LAYERS`]。
	layers: Vec<KeyWatch>,
	touched: HashSet<PathBuf>,
	/// 正在处理的改名框，同一个会触发好几次。
	editing: Option<HWND>,
	ghosts: Ghosts,
	repair: bool,
	settling: Option<Settling>,
	/// 上次让桌面重画是什么时候。
	repainted: f64,
	failed: bool,
}

fn tell(event: &Event) {
	let mut line = serde_json::to_vec(event).expect("事件都能转成文本");
	line.push(b'\n');
	let mut out = std::io::stdout().lock();
	// 主程序没了时，读命令的线程会负责收尾。
	let _ = out.write_all(&line).and_then(|()| out.flush());
}

/// 收尾：恢复系统图标，然后退出。主线程这时可能正卡在资源管理器的调用里，所以不经过它。
fn finish(main: Option<&trial::Main>, start: Option<&rescue::Main>) -> ! {
	// 先改标记，主线程就算正要隐藏，也会看到它再恢复回来。
	if HIDDEN.swap(false, Ordering::SeqCst) {
		let restored = host::restore();
		// 主线程可能刚好在这之间又藏了一次。
		std::thread::sleep(std::time::Duration::from_millis(50));
		log(if restored && host::restore() { "桌面助手：主程序已经退出，恢复了系统图标" } else { "桌面助手：主程序已经退出，没有恢复系统图标（用户关掉了，或桌面还没准备好）" });
	}
	if let Some(main) = main {
		main.see_off();
	}
	if let Some(start) = start {
		start.look_after();
	}
	unsafe { ExitProcess(0) }
}

/// 助手进程的入口。
pub fn serve(source: Source) -> Result<()> {
	unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE) }.ok()?;
	let commands: Arc<Mutex<VecDeque<Command>>> = Arc::default();
	let arrived = unsafe { CreateEventW(None, false, false, None)? };
	let (queue, signal) = (commands.clone(), arrived.0 as isize);
	let (main, start) = (trial::Main::open(), rescue::Main::open());
	std::thread::spawn(move || {
		for line in BufReader::new(std::io::stdin().lock()).lines().map_while(std::result::Result::ok) {
			match serde_json::from_str(&line) {
				Ok(command) => {
					// 退出以前可能来不及处理，先记下，恢复时才知道要不要管。
					match command {
						Command::Hide => HIDDEN.store(true, Ordering::SeqCst),
						Command::Show => HIDDEN.store(false, Ordering::SeqCst),
						Command::Stay => trial::stay(),
						_ => {}
					}
					queue.lock().expect("没有线程会在持有时崩溃").push_back(command);
					let _ = unsafe { SetEvent(HANDLE(signal as *mut _)) };
				}
				Err(error) => log(format_args!("桌面助手：看不懂的命令：{error}")),
			}
		}
		finish(main.as_ref(), start.as_ref());
	});
	let window = listen_for_taskbar()?;
	if let Err(error) = listen_for_changes(window) {
		log(format_args!("桌面助手：收不到角标变化的通知，角标不会随状态及时更新：{error}"));
	}
	let mut agent = Agent::new(source);
	loop {
		agent.connect();
		let mut handles = vec![arrived];
		handles.extend(agent.settings.as_ref().map(|s| s.ready));
		handles.extend(agent.layers.iter().map(|l| l.ready));
		handles.extend(agent.folders.iter().map(|f| f.ready));
		let wait = ((agent.next_time() - now()).max(0.0) * 1000.0).ceil() as u32;
		unsafe { MsgWaitForMultipleObjectsEx(Some(&handles), wait, QS_ALLINPUT, MWMO_INPUTAVAILABLE) };
		let mut message = MSG::default();
		while unsafe { PeekMessageW(&mut message, None, 0, 0, PM_REMOVE) }.as_bool() {
			unsafe { DispatchMessageW(&message) };
		}
		loop {
			let next = commands.lock().expect("没有线程会在持有时崩溃").pop_front();
			let Some(command) = next else {
				break;
			};
			agent.obey(command);
		}
		while let Some(seen) = SEEN.with_borrow_mut(VecDeque::pop_front) {
			agent.notice(seen);
		}
		agent.check_folders();
		agent.check_settings();
		agent.check_badges();
		agent.repaint();
		agent.tick();
	}
}

/// 等到的事件要看是哪一个，`MsgWait` 只告诉最前面的，这里逐个问。
fn is_set(event: HANDLE) -> bool {
	unsafe { WaitForSingleObject(event, 0) == WAIT_OBJECT_0 }
}

impl Agent {
	fn new(source: Source) -> Self {
		let settings = KeyWatch::open(HKEY_CURRENT_USER, host::ADVANCED, false).inspect_err(|error| log(format_args!("桌面助手：无法监视资源管理器的设置：{error}"))).ok();
		// 替身桌面只用来测试，不动注册表。所有用户的那个键没有也很正常。
		let layers = [KeyWatch::open(HKEY_CURRENT_USER, LAYERS, source == Source::Explorer), KeyWatch::open(HKEY_LOCAL_MACHINE, LAYERS, false)];
		Self {
			source,
			layers: layers.into_iter().flatten().collect(),
			view: None,
			hooks: Vec::new(),
			hooked: None,
			last: None,
			reads: vec![0.0],
			next_poll: 0.0,
			folders: Vec::new(),
			settings,
			touched: HashSet::new(),
			editing: None,
			ghosts: Ghosts::default(),
			repair: false,
			settling: None,
			repainted: f64::MIN,
			failed: false,
		}
	}

	/// 资源管理器第一次出现或者重启以后，重新挂钩子、换视图。
	fn connect(&mut self) {
		let found = host::find();
		if found == self.hooked {
			return;
		}
		if let (Some(old), Some(new)) = (self.hooked, found)
			&& (Desktop { host: new.host, ..old }) == new
		{
			// 只是换了个地方放，视图还是那一个。
			log(format_args!("桌面助手：图标视图从 {:?} 搬到了 {:?}", old.host, new.host));
			self.hooked = found;
			return;
		}
		for hook in self.hooks.drain(..) {
			let _ = unsafe { UnhookWinEvent(hook) };
		}
		let replaced = self.hooked.is_some() || self.last.is_some();
		self.view = None;
		self.editing = None;
		self.hooked = found;
		let Some(desktop) = found else {
			log("桌面助手：资源管理器的桌面不见了，等它回来");
			self.next_poll = now() + RETRY;
			return;
		};
		// 只挂这一个进程。进程编号为 0 会变成监视所有程序。
		let last = if is_windows_10() { EVENT_OBJECT_HIDE } else { EVENT_OBJECT_SHOW };
		for (first, last) in [(EVENT_OBJECT_CREATE, last), (EVENT_OBJECT_FOCUS, EVENT_OBJECT_FOCUS), (EVENT_SYSTEM_MENUPOPUPEND, EVENT_SYSTEM_MENUPOPUPEND)] {
			let hook = unsafe { SetWinEventHook(first, last, None, Some(on_event), desktop.process, 0, WINEVENT_OUTOFCONTEXT) };
			if !hook.is_invalid() {
				self.hooks.push(hook);
			}
		}
		log(format_args!("桌面助手：找到桌面，进程 {}，图标在 {:?} 里", desktop.process, desktop.host));
		if replaced {
			self.last = None;
			tell(&Event::Replaced);
		}
		self.keep_hidden();
		self.soon();
		self.reads.insert(0, now());
	}

	fn soon(&mut self) {
		self.reads = vec![now() + SOON, now() + LATER];
	}

	fn next_time(&self) -> f64 {
		let retry = if self.hooked.is_none() { now() + RETRY } else { f64::MAX };
		let stale = STALE.with_borrow(|stale| stale.as_ref().map_or(f64::MAX, |s| s.0));
		self.reads.first().copied().unwrap_or(f64::MAX).min(self.next_poll).min(retry).min(stale).min(BARE.get())
	}

	/// 临时的壁纸窗口撤走了，图标列表又是我们藏的，桌面的背景要有人来画。
	fn repaint(&mut self) {
		if now() < BARE.get() {
			return;
		}
		BARE.set(f64::MAX);
		// 有用户说桌面变成全黑时，要从日志里看出重画了没有，没有的话为什么。
		let skipped = if !HIDDEN.load(Ordering::SeqCst) {
			"系统图标没有藏起来"
		} else if now() - self.repainted <= REPAINT_EVERY {
			"刚重画过"
		} else if crate::live::is_animated() {
			// 动态壁纸画在图标视图上面，重画会闪一下。
			"正在用动态壁纸"
		} else if !self.hooked.is_some_and(|desktop| desktop.repaint()) {
			"图标视图不在单独的 WorkerW 里"
		} else {
			self.repainted = now();
			log("桌面助手：临时的壁纸窗口撤走了，让桌面重画背景");
			return;
		};
		log(format_args!("桌面助手：临时的壁纸窗口撤走了，没有让桌面重画背景：{skipped}"));
	}

	/// 该藏的时候系统又把列表显示出来了，藏回去。
	fn keep_hidden(&mut self) {
		if HIDDEN.load(Ordering::SeqCst)
			&& self.settling.is_none()
			&& let Some(desktop) = self.hooked
			&& desktop.is_visible()
			&& !host::icons_turned_off()
		{
			desktop.show(false);
			// 检查和隐藏之间主程序要求恢复，或者已经退出。
			if !HIDDEN.load(Ordering::SeqCst) {
				desktop.show(true);
			}
		}
	}

	fn obey(&mut self, command: Command) {
		match command {
			Command::Hide => self.keep_hidden(),
			Command::Show => {
				if !host::icons_turned_off() {
					self.hooked.inspect(|desktop| _ = desktop.show(true));
				}
			}
			Command::Move { keys, points } => {
				self.with_view("写回图标位置", |view| {
					let found = view.place(&keys, &points)?;
					if found < keys.len() {
						log(format_args!("桌面助手：要挪 {} 个图标，桌面上只有 {found} 个，都没有挪", keys.len()));
					}
					Ok(())
				});
				self.read();
				self.reads.push(now() + SOON);
			}
			Command::Refresh => self.soon(),
			Command::Repair => {
				self.repair = true;
				self.read();
			}
			Command::ClearSelection => _ = self.with_view("取消选择", View::clear_selection),
			Command::Run(id) => {
				if !self.hooked.is_some_and(|desktop| desktop.command(id)) {
					log(format_args!("桌面助手：桌面视图没有接到命令 {id:#X}"));
				}
				self.soon();
			}
			// 读命令的线程收到时就记下了。
			Command::Stay => {}
			Command::Notify { path, folder } => {
				let path = HSTRING::from(path.as_path());
				unsafe { SHChangeNotify(if folder { SHCNE_UPDATEDIR } else { SHCNE_UPDATEITEM }, SHCNF_PATHW, Some(path.as_ptr().cast()), None) };
			}
			Command::Relayout => {
				self.settling = Some(Settling { before: self.last.clone(), last: None, started: now() });
				if !host::icons_turned_off() {
					self.hooked.inspect(|desktop| _ = desktop.show(true));
				}
				self.reads = vec![now() + RETRY];
			}
		}
	}

	fn notice(&mut self, seen: Seen) {
		match seen {
			Seen::Restarted => self.next_poll = 0.0,
			Seen::MenuClosed => self.soon(),
			Seen::ListShown(window) if self.hooked.is_some_and(|d| d.list == window) => {
				self.keep_hidden();
				self.soon();
			}
			Seen::Editing(window) if self.editing != Some(window) => {
				let ours = |d: &Desktop| HIDDEN.load(Ordering::SeqCst) && unsafe { GetParent(window) }.is_ok_and(|parent| parent == d.list);
				let Some(desktop) = self.hooked.filter(ours) else {
					return;
				};
				self.editing = Some(window);
				let _ = unsafe { PostMessageW(Some(desktop.list), LVM_CANCELEDITLABEL, WPARAM(0), LPARAM(0)) };
				let mut key = None;
				self.with_view("查正在改名的项目", |view| {
					key = view.focused();
					Ok(())
				});
				match key {
					Some(key) => tell(&Event::Renaming(key)),
					None => log("桌面助手：资源管理器开始改名，但不知道改的是哪个"),
				}
				self.soon();
			}
			Seen::ListShown(_) | Seen::Editing(_) => {}
		}
	}

	fn check_folders(&mut self) {
		let mut lost = false;
		let mut changed = false;
		for folder in &mut self.folders {
			if !is_set(folder.ready) {
				continue;
			}
			changed = true;
			match folder.take() {
				Ok(changes) => {
					for (from, to) in changes.renamed {
						if !is_replacement(&from, &to) {
							tell(&Event::Renamed { from, to });
						}
					}
					self.touched.extend(changes.touched);
				}
				Err(error) => {
					log(format_args!("桌面助手：{} 无法继续监视：{error}", folder.folder.display()));
					lost = true;
				}
			}
		}
		if lost {
			self.folders.clear();
		}
		if changed {
			self.soon();
		}
	}

	fn check_settings(&mut self) {
		if let Some(settings) = &self.settings
			&& is_set(settings.ready)
		{
			if settings.listen().is_err() {
				self.settings = None;
			}
			tell(&Event::Settings { icons_off: host::icons_turned_off() });
			self.keep_hidden();
			self.soon();
		}
	}

	/// 盾牌和角标攒够了时间，告诉主程序重新取图标。
	fn check_badges(&mut self) {
		let changed = self.layers.iter().filter(|l| is_set(l.ready)).fold(false, |_, layer| {
			let _ = layer.listen();
			true
		});
		STALE.with_borrow_mut(|stale| {
			if changed {
				*stale = Some((now() + GATHER, Stale::All));
			}
			if let Some((_, stale)) = stale.take_if(|s| s.0 <= now()) {
				tell(&Event::Stale(stale));
			}
		});
	}

	/// 桌面文件夹可能被 OneDrive 等搬走，换了就改为监视新的。
	fn follow_folders(&mut self) {
		let wanted = match &self.source {
			Source::Explorer => desktop_folders(),
			Source::StandIn(bridge) => vec![bridge.with_extension("")],
		};
		if self.folders.iter().map(|f| &f.folder).eq(&wanted) {
			return;
		}
		self.folders.clear();
		for folder in wanted {
			match Watch::open(&folder) {
				Ok(watch) => self.folders.push(watch),
				Err(error) => log(format_args!("桌面助手：无法监视 {}：{error}", folder.display())),
			}
		}
		self.soon();
	}

	fn tick(&mut self) {
		if now() >= self.next_poll {
			self.next_poll = now() + POLL;
			self.follow_folders();
			self.keep_hidden();
			self.reads.insert(0, 0.0);
		}
		if self.reads.first().is_none_or(|&at| now() < at) {
			return;
		}
		let time = now();
		self.reads.retain(|&at| at > time);
		self.read();
		// 补读的那次过后资源管理器已经跟上，再说哪些文件变了内容。
		if self.reads.is_empty() && !self.touched.is_empty() {
			tell(&Event::Touched(self.touched.drain().collect()));
		}
	}

	/// 用一下桌面视图。资源管理器重启后旧的接口全部失效，出错就扔掉，下次重新取。
	fn with_view(&mut self, what: &str, work: impl FnOnce(&View) -> Result<()>) -> bool {
		let Some(desktop) = self.hooked else {
			return false;
		};
		let result = (|| {
			if self.view.is_none() {
				self.view = Some(View::open(&self.source, desktop)?);
			}
			work(self.view.as_ref().expect("刚刚取得"))
		})();
		if let Err(error) = &result {
			// 一直取不到时每次检查都会失败，只记第一次。
			if !self.failed {
				log(format_args!("桌面助手：{what}失败：{error}"));
			}
			self.view = None;
		}
		self.failed = result.is_err();
		!self.failed
	}

	fn read(&mut self) {
		let mut read = None;
		self.with_view("读取桌面图标", |view| {
			read = Some(view.read()?);
			Ok(())
		});
		let Some(snapshot) = read else {
			return;
		};
		if self.settle(&snapshot) {
			return;
		}
		self.repair_ghosts(&snapshot);
		if self.last.as_ref() != Some(&snapshot) {
			tell(&Event::Snapshot(snapshot.clone()));
			self.last = Some(snapshot);
		}
	}

	/// 等列表重新排好。返回真表示还在等，这次读到的先不报。
	fn settle(&mut self, snapshot: &Snapshot) -> bool {
		let Some(settling) = &mut self.settling else {
			return false;
		};
		let stable = settling.last.as_ref() == Some(snapshot) && settling.before.as_ref() != Some(snapshot);
		if !stable && now() - settling.started < RELAYOUT_MOST {
			settling.last = Some(snapshot.clone());
			self.reads = vec![now() + RETRY];
			return true;
		}
		self.settling = None;
		self.keep_hidden();
		tell(&Event::Snapshot(snapshot.clone()));
		self.last = Some(snapshot.clone());
		tell(&Event::Relaid);
		true
	}

	fn repair_ghosts(&mut self, snapshot: &Snapshot) {
		let missing: Vec<String> = snapshot.items.iter().filter(|e| e.file && is_missing(&e.key)).map(|e| fold(&e.key)).collect();
		let asked = std::mem::take(&mut self.repair);
		if !self.ghosts.due(&missing, now(), asked) || missing.is_empty() {
			return;
		}
		log(format_args!("桌面助手：桌面上有 {} 个项目在磁盘上已经没有了，让资源管理器刷新", missing.len()));
		// 手上的视图可能已经被换掉，一直读到旧内容，先重新取。
		self.view = None;
		self.with_view("刷新桌面", View::refresh);
		self.reads = vec![now() + 1.0];
	}
}

/// 主程序这一侧。丢弃时管道断开，助手恢复系统图标后自己退出。
pub struct Link {
	child: Child,
	commands: ChildStdin,
}

impl Link {
	/// `report` 在后台线程里调用，助手没了时给空值。
	pub fn start(source: &Source, report: impl Fn(Option<Event>) + Send + 'static) -> std::io::Result<Self> {
		let mut program = Program::new(std::env::current_exe()?);
		program.arg("--desktop").arg(metrics::log_path());
		if let Source::StandIn(bridge) = source {
			program.arg(bridge);
		}
		program.envs(rescue::charge());
		let mut child = program.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()).creation_flags(CREATE_NO_WINDOW.0).spawn()?;
		let (commands, events) = (child.stdin.take().expect("已要求建管道"), child.stdout.take().expect("已要求建管道"));
		std::thread::Builder::new().name("desktop".to_owned()).spawn(move || {
			for line in BufReader::new(events).lines().map_while(std::result::Result::ok) {
				match serde_json::from_str(&line) {
					Ok(event) => report(Some(event)),
					Err(error) => log(format_args!("看不懂桌面助手的话：{error}")),
				}
			}
			report(None);
		})?;
		Ok(Self { child, commands })
	}

	/// 助手没了时什么也不做，由 `report` 收到的空值来处理。
	pub fn send(&mut self, command: &Command) {
		let mut line = serde_json::to_vec(command).expect("命令都能转成文本");
		line.push(b'\n');
		let _ = self.commands.write_all(&line).and_then(|()| self.commands.flush());
	}

	pub fn process(&self) -> HANDLE {
		HANDLE(self.child.as_raw_handle())
	}
}

/// 桥接文件放在测试文件夹旁边，去掉扩展名就是文件夹。
pub fn bridge_for(folder: &Path) -> PathBuf {
	folder.with_added_extension("bridge")
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn messages_take_one_line_each() {
		let event = Event::Renamed { from: "C:\\桌面\\a\nb.txt".into(), to: "C:\\桌面\\\"山谷\".txt".into() };
		let line = serde_json::to_string(&event).unwrap();
		assert!(!line.contains('\n'));
		assert_eq!(serde_json::from_str::<Event>(&line).unwrap(), event);
		let command = Command::Move { keys: vec!["::{645FF040-5081-101B-9F08-00AA002F954E}".to_owned()], points: vec![Point { x: -3, y: 4 }] };
		assert_eq!(serde_json::from_str::<Command>(&serde_json::to_string(&command).unwrap()).unwrap(), command);
	}

	/// 经过真的外壳转一圈。只说一个临时文件变了，别的程序收到也不会做什么。
	#[test]
	fn badge_changes_come_through_the_shell() {
		let folder = std::env::temp_dir().join(format!("partita-rust-badge-{}", std::process::id()));
		std::fs::create_dir_all(&folder).unwrap();
		let file = folder.join("变了.txt");
		std::fs::write(&file, "一").unwrap();
		let window = listen_for_taskbar().unwrap();
		listen_for_changes(window).unwrap();
		let name = HSTRING::from(file.as_path());
		unsafe { SHChangeNotify(SHCNE_UPDATEITEM, SHCNF_PATHW, Some(name.as_ptr().cast()), None) };
		// 临时文件夹可能写成短名称，只比最后一段。同时也会有别的程序在发。
		let heard = || STALE.with_borrow(|s| s.as_ref().is_some_and(|(_, s)| *s == Stale::All || matches!(s, Stale::Some { items, .. } if items.iter().any(|i| i.ends_with(&fold("变了.txt"))))));
		let start = now();
		while !heard() && now() - start < 5.0 {
			let mut message = MSG::default();
			while unsafe { PeekMessageW(&mut message, None, 0, 0, PM_REMOVE) }.as_bool() {
				unsafe { DispatchMessageW(&message) };
			}
			std::thread::sleep(std::time::Duration::from_millis(10));
		}
		let heard = heard();
		let _ = unsafe { DestroyWindow(window) };
		std::fs::remove_dir_all(&folder).unwrap();
		assert!(heard);
	}

	#[test]
	fn ghosts_wait_then_give_up() {
		let mut ghosts = Ghosts::default();
		let gone = ["a".to_owned()];
		assert!(!ghosts.due(&gone, 0.0, false));
		assert!(!ghosts.due(&gone, 4.0, false));
		assert!(ghosts.due(&gone, 5.0, false));
		assert!(!ghosts.due(&gone, 20.0, false));
		assert!(ghosts.due(&gone, 36.0, false));
		// 修过两次还在，不再自动修，用户按 F5 仍然管用。
		assert!(!ghosts.due(&gone, 100.0, false));
		assert!(ghosts.due(&gone, 101.0, true));
		// 消失以后重新开始计时。
		assert!(!ghosts.due(&[], 200.0, false));
		assert!(!ghosts.due(&gone, 201.0, false));
		assert!(ghosts.due(&gone, 206.0, false));
	}

	#[test]
	fn missing_means_really_gone() {
		let exe = std::env::current_exe().unwrap();
		assert!(!is_missing(&exe.to_string_lossy()));
		assert!(is_missing(&exe.with_extension("没有").to_string_lossy()));
	}
}
