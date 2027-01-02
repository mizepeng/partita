//! 右键菜单的子进程：弹出资源管理器的经典菜单或者分区自己的菜单，执行选中的命令，然后退出。
//!
//! 选中的是本程序的条目时不在这里做，编号写到标准输出，由主程序去做。

use std::cell::RefCell;
use std::io::{BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicI32, Ordering};
use std::sync::mpsc::{Receiver, TryRecvError, channel};

use serde::{Deserialize, Serialize};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, S_OK, WPARAM};
use windows::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress, LoadLibraryW};
use windows::Win32::System::Ole::{OleFlushClipboard, OleInitialize};
use windows::Win32::System::Threading::{GetCurrentProcess, GetProcessIoCounters, IO_COUNTERS, TerminateProcess};
use windows::Win32::UI::Input::KeyboardAndMouse::{GetKeyState, VIRTUAL_KEY, VK_CONTROL, VK_MENU, VK_SHIFT};
use windows::Win32::UI::Shell::{
	BHID_SFUIObject, CMF_CANRENAME, CMF_EXTENDEDVERBS, CMF_ITEMMENU, CMF_NORMAL, CMINVOKECOMMANDINFOEX, IContextMenu, IContextMenu2, IContextMenu3, SHCreateThreadRef, SHSetInstanceExplorer,
	SHSetThreadRef,
};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{BOOL, HSTRING, IUnknown, Interface, PCSTR, PCWSTR, Result, w};

use crate::background;
use crate::entries::{Entry, OWN, Swatches, insert, verb};
use crate::helper::{read_request, write_request};
use crate::desktop::host::on_real_desktop;
use crate::desktop::view::across_desktops;
use crate::metrics::{cpu_seconds, log, now, private_memory};
use crate::model::Point;
use crate::transfer::items;
use crate::verbs::{Aim, Verb, aim, hand_over};

const CLASS: PCWSTR = w!("PartitaRustMenu");
const FIRST: u32 = 1;
const LAST: u32 = 0x7FFF;
const MASK_UNICODE: u32 = 0x4000;
const MASK_SHIFT: u32 = 0x1000_0000;
const MASK_POINT: u32 = 0x2000_0000;
const MASK_CONTROL: u32 = 0x4000_0000;

/// 命令做完以后再等这么久才退出，给没有登记引用的扩展留点时间。
const LINGER: f64 = 1.0;

/// 命令的线程没结束，又这么久什么都没做，就不再等它。
const STUCK: f64 = 20.0;

/// 提前加载好的菜单放了这么久就重新取一次，文件可能已经变了。
const FRESH: f64 = 3.0;

/// 加载一次超过这么多毫秒就记进日志，头一次要半秒左右是正常的。
const SLOW: f64 = 1000.0;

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

/// 让 Shell 开的线程记着这个进程还在用，它们没做完时 `wait_until_idle` 不会返回。
pub struct References(Option<IUnknown>);

impl References {
	pub fn hold() -> Result<Self> {
		let mut reference = None;
		unsafe {
			SHCreateThreadRef(REFERENCES.as_ptr(), &mut reference)?;
			SHSetThreadRef(reference.as_ref())?;
			SHSetInstanceExplorer(reference.as_ref());
		}
		Ok(Self(reference))
	}
}

impl Drop for References {
	fn drop(&mut self) {
		unsafe {
			let _ = SHSetThreadRef(None);
			SHSetInstanceExplorer(None);
		}
		self.0 = None;
	}
}

/// 菜单是关于什么的。
#[derive(Clone, Debug, Default, PartialEq)]
pub enum Subject {
	/// 只有本程序的条目。
	#[default]
	Own,
	/// 这些文件或者系统图标。
	Items(Vec<PathBuf>),
	/// 这个文件夹的空白处。
	Inside(PathBuf),
}

impl Subject {
	fn paths(&self) -> &[PathBuf] {
		match self {
			Self::Own => &[],
			Self::Items(paths) => paths,
			Self::Inside(folder) => std::slice::from_ref(folder),
		}
	}
}

/// 界面发给菜单进程的请求。
#[derive(Default, Serialize, Deserialize)]
pub struct Request {
	pub point: Point,
	/// 按住 Shift 点的右键，要显示扩展的命令。
	pub extended: bool,
	/// 菜单的下边对齐 `point`，不是上边。
	pub above: bool,
	/// 松开右键的时刻。
	pub started: f64,
	/// 只给自动测试用，空的就是正常弹出：close 显示一会儿就关，hold 一直开着，crash 中途崩溃，`choose:文字` 当作选了本程序的这一条，
	/// `verb:动词` 当作选了系统菜单里的这条命令。
	pub probe: String,
	/// 不弹出菜单，直接执行系统菜单里的这条命令。
	pub verb: String,
	/// 加进去的条目。
	pub entries: Vec<Entry>,
	/// 里面有此电脑这样的系统图标。
	#[serde(default)]
	pub system: bool,
	/// 文件名可能不是合法的 Unicode，另外传。
	#[serde(skip)]
	pub subject: Subject,
}

/// 用户选了什么，菜单进程写到标准输出的一行。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Choice {
	/// 本程序的第几条。
	Own(u32),
	/// 系统菜单里的「重命名」，要由界面来做。
	Rename,
	/// 选了「打开」「属性」这样会到别的窗口去的命令，浮在应用上面的分区该让开了。
	Leave,
	/// 系统菜单里的「打开」，由主程序请资源管理器去做，和双击走同一条路。
	Open,
	/// 菜单已经关了，选没选都会说。命令打开的窗口可能还开着，进程还在。
	Closed,
}

/// 管道里每条内容的种类。先写全部路径，再写要对它们做什么。
const ITEM: u8 = 1;
const FOLDER: u8 = 2;
const SHOW: u8 = 3;
const CLOSE: u8 = 4;
const LOAD: u8 = 5;

/// 菜单进程收到的一条要求。
enum Message {
	/// 先把菜单加载好，不弹出。`Own` 是还不知道哪个文件，随便加载一个。
	Load(Subject),
	Show(Request),
	Close,
}

fn write_subject(to: &mut impl Write, subject: &Subject) -> std::io::Result<()> {
	let kind = if matches!(subject, Subject::Inside(_)) { FOLDER } else { ITEM };
	subject.paths().iter().try_for_each(|path| write_request(to, kind, path))
}

pub fn write_load(to: &mut impl Write, subject: &Subject) -> std::io::Result<()> {
	write_subject(to, subject)?;
	write_request(to, LOAD, Path::new(""))
}

pub fn write_close(to: &mut impl Write) -> std::io::Result<()> {
	write_request(to, CLOSE, Path::new(""))
}

impl Request {
	pub fn write(&self, to: &mut impl Write) -> std::io::Result<()> {
		write_subject(to, &self.subject)?;
		write_request(to, SHOW, Path::new(&serde_json::to_string(self)?))
	}
}

/// 读一条要求。管道关了，或者内容不对，都返回空。
fn read(from: &mut impl Read) -> Option<Message> {
	let mut subject = Subject::Own;
	loop {
		let (kind, rest) = read_request(from).ok()??;
		match kind {
			ITEM => match &mut subject {
				Subject::Items(paths) => paths.push(rest),
				_ => subject = Subject::Items(vec![rest]),
			},
			FOLDER => subject = Subject::Inside(rest),
			LOAD => return Some(Message::Load(subject)),
			SHOW => return Some(Message::Show(Request { subject, ..serde_json::from_str(rest.to_str()?).ok()? })),
			CLOSE => return Some(Message::Close),
			_ => return None,
		}
	}
}

/// 加载好的菜单，和它是关于什么的、什么时候加载的。
struct Loaded {
	subject: Subject,
	since: f64,
	/// 加载用了几毫秒。
	took: f64,
	/// 系统的菜单，只有本程序的条目时为空。
	menu: Option<IContextMenu>,
	popup: HMENU,
}

impl Loaded {
	fn new(owner: HWND, subject: Subject, extended: bool) -> Result<Self> {
		let start = now();
		unsafe {
			let (menu, flags) = match &subject {
				Subject::Own => (None, 0),
				Subject::Items(paths) => {
					let items = across_desktops(paths).map_or_else(|| items(paths), Ok)?;
					(Some(items.BindToHandler(None, &BHID_SFUIObject)?), CMF_ITEMMENU | CMF_CANRENAME)
				}
				Subject::Inside(folder) => (Some(background::menu(owner, folder)?), 0),
			};
			let mut loaded = Self { subject, since: start, took: 0.0, menu, popup: CreatePopupMenu()? };
			if let Some(menu) = &loaded.menu {
				menu.QueryContextMenu(loaded.popup, 0, FIRST, LAST, CMF_NORMAL | flags | if extended { CMF_EXTENDEDVERBS } else { 0 }).ok()?;
			}
			loaded.since = now();
			loaded.took = (loaded.since - start) * 1000.0;
			if loaded.took > SLOW {
				let paths = loaded.subject.paths();
				let kind = paths[0].extension().unwrap_or_default().to_string_lossy();
				log(format_args!("〔菜单〕加载 {} 个 {kind} 文件的菜单用了 {:.0} 毫秒", paths.len(), loaded.took));
			}
			Ok(loaded)
		}
	}

	/// 正好是关于它的，而且刚加载不久。
	fn fits(&self, subject: &Subject) -> bool {
		self.subject == *subject && now() - self.since < FRESH
	}
}

impl Drop for Loaded {
	fn drop(&mut self) {
		if let (Subject::Inside(_), Some(menu)) = (&self.subject, &self.menu) {
			background::release(menu);
		}
		let _ = unsafe { DestroyMenu(self.popup) };
	}
}

/// 子进程这一侧：鼠标停在哪个文件上就先加载哪个的菜单，等到请求再弹出。
///
/// 加载扩展在新进程里要半秒左右，同一个进程里第二次就快得多，所以值得提前做。
pub fn serve() -> Result<()> {
	let mut pipe = BufReader::new(std::io::stdin());
	unsafe {
		OleInitialize(None)?;
		let window = host()?;
		let (sender, receiver) = channel();
		let handle = window.0 as isize;
		std::thread::spawn(move || {
			let window = Some(HWND(handle as *mut _));
			while let Some(message) = read(&mut pipe) {
				let wake = if matches!(message, Message::Close) { CLOSE_MENU } else { WM_NULL };
				if wake == CLOSE_MENU {
					CLOSED.store(true, Ordering::SeqCst);
				}
				let _ = sender.send(message);
				let _ = PostMessageW(window, wake, WPARAM(0), LPARAM(0));
			}
			drop(sender);
			// 主程序没了，菜单不能还开着。
			CLOSED.store(true, Ordering::SeqCst);
			let _ = PostMessageW(window, CLOSE_MENU, WPARAM(0), LPARAM(0));
		});
		follow_theme();
		let references = References::hold()?;
		let (request, loaded, times) = wait_for_request(window, &receiver);
		let Some(request) = request else {
			log(format_args!("〔菜单〕提前准备的没有用到，加载过 {times} 次，退出，私有内存 {:.1} MB", private_memory(GetCurrentProcess())));
			return Ok(());
		};
		let ready = loaded.is_some();
		let loaded = match loaded.filter(|l| !request.extended && l.fits(&request.subject)) {
			Some(loaded) => loaded,
			None if request.subject == Subject::Own => Loaded::new(window, Subject::Own, false)?,
			None => {
				let loaded = Loaded::new(window, request.subject.clone(), request.extended)?;
				log(format_args!("〔菜单〕松开右键后才加载这个文件，用了 {:.0} 毫秒，{}", loaded.took, if ready { "扩展已经加载过" } else { "扩展也是现加载" }));
				loaded
			}
		};
		let invoked = show(window, &loaded, &request);
		drop(loaded);
		drop(references);
		if invoked {
			wait_until_idle(window, &request.probe);
		}
		// 剪贴板里的文件由本进程提供，退出前要交给系统保管，不然「复制」之后粘贴不出来。
		let _ = OleFlushClipboard();
		log(format_args!("〔菜单〕退出，私有内存 {:.1} MB", private_memory(GetCurrentProcess())));
	}
	Ok(())
}

/// 等到要弹出为止，中间按要求提前加载。返回请求、最后加载好的菜单和一共加载了几次。界面不要它了时没有请求。
fn wait_for_request(owner: HWND, receiver: &Receiver<Message>) -> (Option<Request>, Option<Loaded>, usize) {
	let mut loaded: Option<Loaded> = None;
	let mut times = 0;
	loop {
		pump();
		// 鼠标一路划过几个图标时，只加载最后一个。
		let mut wanted = None;
		loop {
			match receiver.try_recv() {
				Ok(Message::Load(subject)) => wanted = Some(subject),
				Ok(Message::Show(request)) => return (Some(request), loaded, times),
				Ok(Message::Close) => {}
				Err(TryRecvError::Empty) => break,
				Err(TryRecvError::Disconnected) => return (None, loaded, times),
			}
		}
		if let Some(mut subject) = wanted {
			times += 1;
			if subject == Subject::Own {
				// 拿本程序自己练一遍：头一次多花的时间大多和具体哪个文件无关。
				subject = Subject::Items(std::env::current_exe().into_iter().collect());
			}
			if !loaded.as_ref().is_some_and(|l| l.fits(&subject)) {
				// 文件可能刚被删掉。加载不了就空着，真的要弹出时再试。
				loaded = Loaded::new(owner, subject, false).ok();
			}
			continue;
		}
		unsafe { MsgWaitForMultipleObjectsEx(None, u32::MAX, QS_ALLINPUT, MWMO_INPUTAVAILABLE) };
	}
}

/// 弹出菜单，执行选中的命令。返回有没有执行 Shell 的命令。
fn show(window: HWND, Loaded { menu, popup, subject, .. }: &Loaded, request: &Request) -> bool {
	if let Some(menu) = menu.as_ref().filter(|_| !request.verb.is_empty()) {
		// 打开的窗口要在最前面。
		let _ = unsafe { SetForegroundWindow(window) };
		let (verb, wide) = (std::ffi::CString::new(request.verb.as_str()).unwrap_or_default(), HSTRING::from(&request.verb));
		return delegate(&request.verb, subject, request.system, Held::default()).unwrap_or_else(|| {
			invoke(window, menu, subject, (PCSTR(verb.as_ptr().cast()), PCWSTR(wide.as_ptr())), None);
			true
		});
	}
	if CLOSED.load(Ordering::SeqCst) {
		// 还没加载好，用户已经点了别处。
		return false;
	}
	let point = POINT { x: request.point.x, y: request.point.y };
	let mut swatches = Swatches::default();
	let mut entries = request.entries.clone();
	Entry::settle(&mut entries, &crate::autostart::is_on);
	if let Err(error) = insert(*popup, menu.as_ref(), &entries, &mut swatches) {
		log(format_args!("〔菜单〕加不进本程序的条目：{error}"));
	}
	SHOWING.set(Some((request.started, request.probe.clone())));
	ACTIVE.set(menu.clone());
	unsafe {
		let _ = ShowWindow(window, SW_SHOWNA);
		// 不在前台的话，点菜单外面它不会消失。自动测试时不抢前台。
		if request.probe.is_empty() {
			let _ = SetForegroundWindow(window);
		}
		let command = TrackPopupMenuEx(*popup, (TPM_RETURNCMD | TPM_RIGHTBUTTON | if request.above { TPM_BOTTOMALIGN } else { TPM_TOPALIGN }).0, point.x, point.y, window, None).0 as u32;
		// 接下来要问动词、联系资源管理器，用户可能已经松开了，按选中的那一刻算。
		// 自动测试时没有人按键，用户这时可能正按着键做别的事，不算。
		let held = if request.probe.is_empty() { Held::now() } else { Held::default() };
		ACTIVE.set(None);
		answer(Choice::Closed);
		let command = request.probe.strip_prefix("choose:").and_then(|text| Entry::find(&request.entries, text)).map_or(command, |number| OWN + number);
		// 子菜单里的，比如「打开方式」，动词也可能是「打开」，要按原来的编号执行。
		let named = |menu: &IContextMenu| if (FIRST..OWN).contains(&command) && is_on_top(*popup, command) { verb(menu, command - FIRST) } else { String::new() };
		let probed = request.probe.strip_prefix("verb:");
		let chosen = menu.as_ref().map_or_else(String::new, |menu| probed.map_or_else(|| named(menu), str::to_owned));
		let rename = chosen.eq_ignore_ascii_case("rename");
		if (command >= OWN || rename) && request.probe.is_empty() {
			// 接下来主程序可能要打开输入框，把「可以切到前台」的资格转给它。
			let _ = AllowSetForegroundWindow(ASFW_ANY);
		}
		if command >= OWN {
			answer(Choice::Own(command - OWN));
			return false;
		}
		if rename {
			answer(Choice::Rename);
			return false;
		}
		let Some(menu) = menu else {
			return false;
		};
		if command < FIRST && chosen.is_empty() {
			return false;
		}
		delegate(&chosen, subject, request.system, held).unwrap_or_else(|| {
			let number = command.saturating_sub(FIRST) as usize;
			let (narrow, wide) = (std::ffi::CString::new(chosen.as_str()).unwrap_or_default(), HSTRING::from(&chosen));
			let by_name = probed.is_some();
			let verb = if by_name { (PCSTR(narrow.as_ptr().cast()), PCWSTR(wide.as_ptr())) } else { (PCSTR(number as *const u8), PCWSTR(number as *const u16)) };
			invoke(window, menu, subject, verb, Some((point, held)));
			true
		})
	}
}

/// 选中命令的那一刻按着哪些键。
#[derive(Clone, Copy, Default)]
struct Held {
	shift: bool,
	control: bool,
	alt: bool,
}

impl Held {
	fn now() -> Self {
		let held = |key: VIRTUAL_KEY| unsafe { GetKeyState(i32::from(key.0)) } < 0;
		Self { shift: held(VK_SHIFT), control: held(VK_CONTROL), alt: held(VK_MENU) }
	}
}

/// 是不是菜单最外面一层的命令。
fn is_on_top(popup: HMENU, command: u32) -> bool {
	unsafe { (0..GetMenuItemCount(Some(popup))).any(|i| GetMenuItemID(popup, i) == command) }
}

/// 「打开」「属性」「以管理员身份运行」交给资源管理器。返回这个进程还要不要等命令做完，没有就是由原来的菜单执行。
fn delegate(verb: &str, subject: &Subject, system: bool, held: Held) -> Option<bool> {
	let verb = Verb::named(verb)?;
	answer(Choice::Leave);
	// 按着键选的意思可能不一样，扩展自己会看。
	let aim = aim(verb, subject, system).filter(|_| !held.shift && !held.control && !held.alt);
	if let (Verb::Open, Some(Aim::One(_))) = (verb, &aim) {
		let _ = unsafe { AllowSetForegroundWindow(ASFW_ANY) };
		answer(Choice::Open);
		return Some(false);
	}
	// 自动测试绝不真的启动什么，原来的菜单也不行。
	if verb != Verb::Properties && !on_real_desktop() {
		log("〔菜单〕隔离桌面上不打开任何文件");
		return Some(false);
	}
	let aim = aim?;
	// 隔离桌面上属性窗口是本进程自己打开的，要等它关掉。
	hand_over(verb, &aim).then(|| !on_real_desktop())
}

/// 执行一条命令。`chosen` 是在哪里选中的和那时按着的键，不是从弹出的菜单里选的就没有。
fn invoke(window: HWND, menu: &IContextMenu, subject: &Subject, (verb, wide): (PCSTR, PCWSTR), chosen: Option<(POINT, Held)>) {
	let keys = chosen.map_or(0, |(_, held)| MASK_POINT | if held.shift { MASK_SHIFT } else { 0 } | if held.control { MASK_CONTROL } else { 0 });
	// 注册表里用 %V 取当前文件夹的命令靠它，比如「通过 Code 打开」。
	let folder = if let Subject::Inside(folder) = subject { Some(HSTRING::from(folder.as_path())) } else { None };
	let info = CMINVOKECOMMANDINFOEX {
		cbSize: size_of::<CMINVOKECOMMANDINFOEX>() as u32,
		fMask: MASK_UNICODE | keys,
		hwnd: window,
		lpVerb: verb,
		lpVerbW: wide,
		lpDirectoryW: folder.as_ref().map_or(PCWSTR::null(), |f| PCWSTR(f.as_ptr())),
		nShow: SW_SHOWNORMAL.0,
		ptInvoke: chosen.unwrap_or_default().0,
		..Default::default()
	};
	if let Err(error) = unsafe { menu.InvokeCommand((&raw const info).cast()) } {
		log(format_args!("〔菜单〕执行命令失败：{error}"));
	}
}

/// 选中的不在这里做，交给主程序。
fn answer(choice: Choice) {
	let _ = writeln!(std::io::stdout(), "{}", serde_json::to_string(&choice).expect("只有编号"));
}

/// 菜单的主人，看不见。菜单消息由它转给扩展。
pub fn host() -> Result<HWND> {
	unsafe {
		let instance = GetModuleHandleW(None)?.into();
		let class = WNDCLASSW { lpfnWndProc: Some(procedure), hInstance: instance, lpszClassName: CLASS, ..Default::default() };
		RegisterClassW(&class);
		CreateWindowExW(WS_EX_TOOLWINDOW, CLASS, &HSTRING::from(crate::text::product()), WS_POPUP, 0, 0, 0, 0, None, None, Some(instance), None)
	}
}

unsafe extern "system" fn procedure(window: HWND, message: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
	match message {
		// 「发送到」「打开方式」等子菜单和自绘的菜单项要由扩展自己处理。
		WM_INITMENUPOPUP | WM_DRAWITEM | WM_MEASUREITEM | WM_MENUCHAR => {
			if let Some(result) = forward(message, wparam, lparam) {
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
				// 和扩展崩溃一样，什么都不收拾就没了。直接结束自己，不惊动 Windows 的错误报告。
				let _ = unsafe { TerminateProcess(GetCurrentProcess(), 0xC000_0005) };
			}
			let _ = unsafe { KillTimer(Some(window), wparam.0) };
			let _ = unsafe { EndMenu() };
			return LRESULT(0);
		}
		_ => {}
	}
	unsafe { DefWindowProcW(window, message, wparam, lparam) }
}

/// 菜单消息交给扩展处理。它说不处理的就没有，由系统按默认的来。
fn forward(message: u32, wparam: WPARAM, lparam: LPARAM) -> Option<LRESULT> {
	let draws = matches!(message, WM_DRAWITEM | WM_MEASUREITEM);
	// 这两条消息里有控件编号的是控件要自己画，和菜单无关。
	let menu = ACTIVE.with_borrow(Clone::clone).filter(|_| !draws || wparam.0 == 0)?;
	// 扩展用「成功但没有处理」回答时也要当作没处理，所以看原始的返回值。
	unsafe {
		if let Ok(menu) = menu.cast::<IContextMenu3>() {
			let mut result = LRESULT(0);
			return ((menu.vtable().HandleMenuMsg2)(menu.as_raw(), message, wparam, lparam, &mut result) == S_OK).then_some(result);
		}
		let menu = menu.cast::<IContextMenu2>().ok()?;
		((menu.vtable().HandleMenuMsg)(menu.as_raw(), message, wparam, lparam) == S_OK).then_some(LRESULT(isize::from(draws)))
	}
}

pub fn pump() {
	let mut message = MSG::default();
	while unsafe { PeekMessageW(&mut message, None, 0, 0, PM_REMOVE) }.as_bool() {
		unsafe {
			let _ = TranslateMessage(&message);
			DispatchMessageW(&message);
		}
	}
}

/// 等命令真正做完：没有 Shell 线程在用，也没有开着的窗口。自动测试时把开着的窗口关掉。
///
/// 有的扩展的线程一直占着引用不放，这时没有窗口、[`STUCK`] 秒里什么都没做，也当作做完了。
pub fn wait_until_idle(host: HWND, probe: &str) {
	let start = now();
	let mut busy = start;
	let mut seen = false;
	let (mut worked, mut last) = (activity(), start);
	loop {
		pump();
		let windows = own_windows(host);
		let work = activity();
		if work.0 - worked.0 > 0.05 || work.1 != worked.1 || !windows.is_empty() {
			(worked, last) = (work, now());
		}
		// 看文件夹自己的属性时，窗口关了外壳还占着引用。自动测试里已经看到过窗口，不用再等它。
		if REFERENCES.load(Ordering::SeqCst) > 0 && !seen || !windows.is_empty() {
			busy = now();
			if now() - last > STUCK {
				log("〔菜单〕还有 Shell 线程没结束，但很久没做什么了，不再等");
				break;
			}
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
	if probe == "verb:properties" && !seen {
		log("〔菜单〕命令没有打开窗口");
	}
}

/// 本进程到现在用了多少处理器时间，读写过多少次。
fn activity() -> (f64, u64) {
	let mut io = IO_COUNTERS::default();
	let _ = unsafe { GetProcessIoCounters(GetCurrentProcess(), &mut io) };
	(cpu_seconds(), io.ReadOperationCount + io.WriteOperationCount + io.OtherOperationCount)
}

/// 本进程看得见的窗口，不含菜单的主人。
///
/// 不能激活的不算：实测进程里会冒出 `UAC_InputIndicatorOverlayWnd` 这样的浮层，不是命令打开的，也不会自己关，
/// 等它们的话进程就永远不退出。
fn own_windows(host: HWND) -> Vec<HWND> {
	unsafe extern "system" fn collect(window: HWND, state: LPARAM) -> BOOL {
		let mut id = 0;
		unsafe {
			GetWindowThreadProcessId(window, Some(&mut id));
			let style = GetWindowLongPtrW(window, GWL_EXSTYLE) as u32;
			if id == std::process::id() && IsWindowVisible(window).as_bool() && style & WS_EX_NOACTIVATE.0 == 0 {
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
		let subject = Subject::Items(vec!["C:\\甲 乙.txt".into(), "D:\\丙".into()]);
		let entries = vec![Entry { text: "丁".to_owned(), ..Default::default() }];
		let request = Request { point: Point { x: -1920, y: 40 }, above: true, extended: true, started: 12.5, probe: String::new(), verb: "delete".to_owned(), entries, system: true, subject };
		let inside = Subject::Inside("C:\\甲 乙".into());
		let mut pipe = Vec::new();
		write_load(&mut pipe, &inside).unwrap();
		write_load(&mut pipe, &Subject::Own).unwrap();
		request.write(&mut pipe).unwrap();
		write_close(&mut pipe).unwrap();
		let mut from = pipe.as_slice();
		assert!(matches!(read(&mut from), Some(Message::Load(subject)) if subject == inside));
		assert!(matches!(read(&mut from), Some(Message::Load(Subject::Own))));
		let Some(Message::Show(got)) = read(&mut from) else {
			panic!("应当是弹出菜单的请求");
		};
		assert_eq!((got.point, got.extended, got.started, got.probe, got.verb, got.entries, got.system, got.subject), (request.point, true, 12.5, request.probe, request.verb, request.entries, true, request.subject));
		assert!(matches!(read(&mut from), Some(Message::Close)));
		assert!(read(&mut from).is_none());
		// 没写完就断了，当作没有请求。
		assert!(read(&mut &pipe[..3]).is_none());
	}
}
