//! 同一份数据只开一个实例，后来的把要做的事交给先开的。规则与 WPF 版 `App.xaml.cs`、`Core/AppCommand.cs` 一致。
//!
//! 先开的有一个看不见的顶层窗口，标题里写着数据文件夹的标识，后来的按类名和标题找到它，直接给它发消息。
//!
//! 安装程序换文件以前，会用新版的程序让正在运行的退出，正在运行的可能是 WPF 版，换回去时也可能反过来。
//! 所以占用数据的互斥体和安装好以后的命令消息，都和 WPF 版用同一个名字。

use std::ffi::OsString;
use std::os::windows::ffi::{OsStrExt, OsStringExt};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::time::Duration;

use windows::Win32::Foundation::{CloseHandle, ERROR_ALREADY_EXISTS, GetLastError, HANDLE, HWND, LPARAM, WAIT_ABANDONED, WAIT_OBJECT_0, WPARAM};
use windows::Win32::System::DataExchange::COPYDATASTRUCT;
use windows::Win32::System::RemoteDesktop::ProcessIdToSessionId;
use windows::Win32::System::Threading::{
	CreateMutexW, OpenProcess, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SYNCHRONIZE, PROCESS_TERMINATE, QueryFullProcessImageNameW, ReleaseMutex, TerminateProcess, WaitForSingleObject,
};
use windows::Win32::UI::WindowsAndMessaging::{ASFW_ANY, AllowSetForegroundWindow, FindWindowW, GetWindowTextW, HWND_BROADCAST, PostMessageW, RegisterWindowMessageW, SMTO_ABORTIFHUNG, SMTO_BLOCK, SendMessageTimeoutW, WM_COPYDATA};
use windows::core::{HSTRING, Owned, PCWSTR, PWSTR, Result, w};

use crate::metrics::now;
use crate::tools::processes;
use crate::{digest, text};

/// 先开的那个实例的窗口。
pub const CLASS: PCWSTR = w!("PartitaRustHost");

/// 交过来的文件夹要映射成分区，还是建智能分区。
const MAP: usize = 0x5052_0001;
const SMART: usize = 0x5052_0002;

/// 先开的实例忙的时候隔这么久再送一次，一共等这么久。
const EVERY: Duration = Duration::from_millis(500);
const PATIENCE: f64 = 70.0;

/// 正式版的主程序退出以后，最多等它的服务进程这么多秒。
const LINGER: f64 = 10.0;

/// 可以从命令行、托盘和别的进程要求做的事，编号两边都要认，不能改。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Order {
	Settings,
	NewFence,
	Organize,
	Toggle,
	HideAll,
	HideIcons,
	HideFences,
	Exit,
	NewPortal,
	NewSmart,
	Privacy,
}

/// 安装好的程序叫这个名字，默认用 `%APPDATA%\\MyDesktop` 里的数据。
/// 编译出来的原型叫别的，不读写那份数据，也不往系统里登记东西。
const INSTALLED: &str = "MyDesktop.exe";

/// 正式的日志在数据文件夹里叫这个名字。
pub const LOG: &str = "app.log";

pub fn installed() -> bool {
	std::env::current_exe().is_ok_and(|exe| exe.file_name().is_some_and(|name| name.eq_ignore_ascii_case(INSTALLED)))
}

/// 默认的数据文件夹，不是安装好的程序就没有。
pub fn home() -> Option<PathBuf> {
	default_home().filter(|_| installed())
}

/// `data` 就是安装好的程序默认用的那个文件夹。
pub fn is_home(data: &Path) -> bool {
	home().is_some_and(|home| text::same(&home.to_string_lossy(), &data.to_string_lossy()))
}

/// 换版本用的安装包放在哪里，两版共用，卸载时删掉。数据不在默认位置的放在自己的数据文件夹里，互不影响。
pub fn switch_folder(data: &Path) -> PathBuf {
	let local = std::env::var_os("LOCALAPPDATA").filter(|_| is_home(data)).map(|local| Path::new(&local).join("MyDesktop"));
	local.unwrap_or_else(|| data.to_owned()).join("Switch")
}

fn default_home() -> Option<PathBuf> {
	std::env::var_os("APPDATA").map(|folder| Path::new(&folder).join("MyDesktop"))
}

/// 编号、命令行里的写法和对应的事。
const ORDERS: [(&str, Order); 11] = [
	("settings", Order::Settings),
	("new-fence", Order::NewFence),
	("organize", Order::Organize),
	("toggle", Order::Toggle),
	("double-click-all", Order::HideAll),
	("double-click-icons", Order::HideIcons),
	("double-click-fences", Order::HideFences),
	("exit", Order::Exit),
	("new-portal-fence", Order::NewPortal),
	("new-smart-fence", Order::NewSmart),
	("toggle-privacy", Order::Privacy),
];

impl Order {
	pub fn parse(text: &str) -> Option<Self> {
		ORDERS.iter().find(|o| o.0.eq_ignore_ascii_case(text)).map(|o| o.1)
	}

	/// 命令行里的写法。
	pub fn name(self) -> &'static str {
		ORDERS[self.number()].0
	}

	pub fn from_number(number: usize) -> Option<Self> {
		ORDERS.get(number).map(|o| o.1)
	}

	fn number(self) -> usize {
		ORDERS.iter().position(|o| o.1 == self).expect("表里都有")
	}
}

/// 交给实例做的一件事。
#[derive(Clone, Debug, PartialEq)]
pub enum Task {
	Order(Order),
	/// 把这些文件夹映射成分区，前一项为真时建智能分区。
	Folders(bool, Vec<PathBuf>),
}

/// 数据文件夹的标识，不分大小写，同一个文件夹每次都一样。
fn mark(data: &Path) -> String {
	let mut hash: u64 = 0xCBF2_9CE4_8422_2325;
	for byte in text::fold(&data.to_string_lossy()).bytes() {
		hash = (hash ^ u64::from(byte)).wrapping_mul(0x100_0000_01B3);
	}
	format!("PartitaRust-{hash:016X}")
}

/// 窗口的标题。
pub fn title(data: &Path) -> HSTRING {
	HSTRING::from(mark(data))
}

/// 没有安装的程序听的命令消息，试用版也是。
const PREVIEW: PCWSTR = w!("PartitaRust.Command");

/// 命令消息，`wParam` 是编号。原型用自己的名字，不会听到正式版的命令，也不会让正式版做事。
pub fn message() -> u32 {
	static MESSAGE: OnceLock<u32> = OnceLock::new();
	*MESSAGE.get_or_init(|| unsafe { RegisterWindowMessageW(if installed() { w!("MyDesktop.Command") } else { PREVIEW }) })
}

/// 问情况的消息，回答见 `explorer_menu::Standing`。
pub fn state_message() -> u32 {
	static MESSAGE: OnceLock<u32> = OnceLock::new();
	*MESSAGE.get_or_init(|| unsafe { RegisterWindowMessageW(w!("PartitaRust.State")) })
}

/// 占着这份数据，丢弃时让出来。
pub struct Claim(HANDLE);

impl Drop for Claim {
	fn drop(&mut self) {
		unsafe {
			let _ = ReleaseMutex(self.0);
			let _ = CloseHandle(self.0);
		}
	}
}

/// 全部换成大写，和 .NET 的 `ToUpperInvariant` 一样：只换一个字对一个字的，土耳其语没有点的 i 也不换。
fn upper(text: &str) -> String {
	let one = |c: char| {
		let mut upper = c.to_uppercase();
		if upper.len() == 1 && c != 'ı' { upper.next().unwrap_or(c) } else { c }
	};
	text.chars().map(one).collect()
}

/// 占用一份数据的互斥体，名字和 WPF 版 `App.InstanceMutexName` 一样。
fn mutex(data: &Path) -> HSTRING {
	let hash = digest::sha256(upper(&data.to_string_lossy()).as_bytes()).map(|h| digest::hex(&h[..8])).unwrap_or_default();
	HSTRING::from(format!("Local\\MyDesktop-{hash}"))
}

/// 这份数据没有别的实例在用就占住，最多等这么多秒。
pub fn claim(data: &Path, seconds: f64) -> Result<Option<Claim>> {
	unsafe {
		let handle = CreateMutexW(None, false, &mutex(data))?;
		// 上一个实例是被强行结束的也算让出来了。
		if [WAIT_OBJECT_0, WAIT_ABANDONED].contains(&WaitForSingleObject(handle, (seconds * 1000.0) as u32)) {
			return Ok(Some(Claim(handle)));
		}
		let _ = CloseHandle(handle);
		Ok(None)
	}
}

/// 有没有实例在用这份数据。只看，不占。
pub fn is_running(data: &Path) -> bool {
	unsafe {
		let Ok(handle) = CreateMutexW(None, false, &mutex(data)) else {
			return false;
		};
		let taken = GetLastError() == ERROR_ALREADY_EXISTS;
		let _ = CloseHandle(handle);
		taken
	}
}

fn host(data: &Path) -> Option<HWND> {
	unsafe { FindWindowW(CLASS, &title(data)) }.ok().filter(|w| !w.is_invalid())
}

/// 不管用的是哪份数据，正在运行的实例的窗口。右键菜单的服务进程用它，它不知道数据在哪里。
pub fn running() -> Option<HWND> {
	unsafe { FindWindowW(CLASS, None) }.ok().filter(|w| !w.is_invalid())
}

/// 问一个实例现在的情况，右键菜单按它来写。很久没回答就是空的。
pub fn state(window: HWND) -> Option<usize> {
	let mut answer = 0;
	let sent = unsafe { SendMessageTimeoutW(window, state_message(), WPARAM(0), LPARAM(0), SMTO_ABORTIFHUNG, 300, Some(&mut answer)) };
	(sent.0 != 0).then_some(answer)
}

/// 交给一个实例去做，不等它。返回送出去没有。
pub fn post(window: HWND, order: Order) -> bool {
	unsafe {
		let _ = AllowSetForegroundWindow(ASFW_ANY);
		PostMessageW(Some(window), message(), WPARAM(order.number()), LPARAM(0)).is_ok()
	}
}

/// 交给一个实例去做，等它收下。返回它收下没有。
pub fn pass(window: HWND, task: &Task) -> bool {
	let mut title = [0; 64];
	let length = unsafe {
		let _ = AllowSetForegroundWindow(ASFW_ANY);
		GetWindowTextW(window, &mut title)
	};
	deliver(window, &String::from_utf16_lossy(&title[..length.max(0) as usize]), task)
}

/// `to` 是对方用的那份数据的标识，它核对过才收文件夹。
fn deliver(window: HWND, to: &str, task: &Task) -> bool {
	let send = |message, first, second| {
		let mut answer = 0;
		let sent = unsafe { SendMessageTimeoutW(window, message, first, second, SMTO_ABORTIFHUNG | SMTO_BLOCK, 5000, Some(&mut answer)) };
		sent.0 != 0 && answer == 1
	};
	match task {
		Task::Order(order) => send(message(), WPARAM(order.number()), LPARAM(0)),
		Task::Folders(smart, folders) => {
			let mut content = pack(to, folders);
			let packet = COPYDATASTRUCT { dwData: if *smart { SMART } else { MAP }, cbData: (content.len() * 2) as u32, lpData: content.as_mut_ptr().cast() };
			send(WM_COPYDATA, WPARAM(0), LPARAM(&raw const packet as isize))
		}
	}
}

/// 交给已经开着的实例，它忙就过一会儿再送。返回送到没有。
pub fn hand_over(data: &Path, task: &Task) -> bool {
	// 它接着要打开的窗口才能到最前面。
	let _ = unsafe { AllowSetForegroundWindow(ASFW_ANY) };
	let start = now();
	loop {
		if host(data).is_some_and(|window| deliver(window, &mark(data), task)) {
			return true;
		}
		if now() - start >= PATIENCE || !is_running(data) {
			return false;
		}
		std::thread::sleep(EVERY);
	}
}

/// 请用这份数据的试用版退出，不等它。它刚启动时还没有窗口，送不到。
pub fn dismiss_preview(data: &Path) {
	if let Some(window) = host(data) {
		let _ = unsafe { PostMessageW(Some(window), RegisterWindowMessageW(PREVIEW), WPARAM(Order::Exit.number()), LPARAM(0)) };
	}
}

/// 要求正在运行的都做这件事，不管用的是哪份数据，也不等它们。
pub fn broadcast(order: Order) {
	unsafe {
		let _ = AllowSetForegroundWindow(ASFW_ANY);
		let _ = PostMessageW(Some(HWND_BROADCAST), message(), WPARAM(order.number()), LPARAM(0));
	}
}

/// 本次登录里其余文件名符合条件的进程。
fn others(wanted: impl Fn(&str) -> bool) -> Vec<u32> {
	let session = |process| {
		let mut session = 0;
		unsafe { ProcessIdToSessionId(process, &mut session) }.ok().map(|()| session)
	};
	let own = std::process::id();
	processes(wanted).into_iter().filter(|&p| p != own && session(p) == session(own)).collect()
}

/// 自己是原型，正式版却还开着。两边用两份数据，互斥体拦不住，会一起藏起系统图标、各画一份。
///
/// 正式版的主程序恢复了图标才让出数据，它的服务进程过几秒才退出，所以只剩服务进程时等一等。
pub fn crowded() -> bool {
	if installed() {
		return false;
	}
	if default_home().is_some_and(|data| is_running(&data)) {
		return true;
	}
	let until = now() + LINGER;
	while !others(|name| text::same(name, INSTALLED)).is_empty() {
		if now() >= until {
			return true;
		}
		std::thread::sleep(EVERY);
	}
	false
}

/// 等本次登录里其余叫这个名字的进程退出，这么多秒还没退出的直接结束。返回直接结束了几个。
///
/// 主程序让出数据以后还要收尾，右键菜单的服务进程过几秒才发现它不在了。它们占着文件，安装程序就换不了。
pub fn close_others(name: &str, seconds: f64) -> usize {
	close(others(|other| text::same(other, name)), |_| true, seconds)
}

/// 和 [`close_others`] 一样，等的是这个文件夹里、名字以 `start` 开头的程序。
pub fn close_under(folder: &Path, start: &str, seconds: f64) -> usize {
	let (folder, start) = (text::fold(&folder.to_string_lossy()), text::fold(start));
	let inside = |process: HANDLE| program_of(process).is_some_and(|program| program.parent().is_some_and(|p| text::fold(&p.to_string_lossy()) == folder));
	close(others(|name| text::fold(name).starts_with(&start)), inside, seconds)
}

/// 一个进程运行的是哪个文件。
fn program_of(process: HANDLE) -> Option<PathBuf> {
	let mut path = [0; 1024];
	let mut length = path.len() as u32;
	unsafe { QueryFullProcessImageNameW(process, PROCESS_NAME_WIN32, PWSTR(path.as_mut_ptr()), &mut length) }.ok()?;
	Some(OsString::from_wide(&path[..length as usize]).into())
}

fn close(processes: Vec<u32>, wanted: impl Fn(HANDLE) -> bool, seconds: f64) -> usize {
	let until = now() + seconds;
	let rights = PROCESS_SYNCHRONIZE | PROCESS_TERMINATE | PROCESS_QUERY_LIMITED_INFORMATION;
	// 打不开的要么已经退出，要么没有权限。先全打开，编号就不会换给别的进程。
	let opened: Vec<_> = processes.into_iter().filter_map(|p| unsafe { OpenProcess(rights, false, p).ok().map(|h| Owned::new(h)) }).filter(|h| wanted(**h)).collect();
	let stuck = |process: &&Owned<HANDLE>| unsafe {
		let left = ((until - now()).max(0.0) * 1000.0) as u32;
		WaitForSingleObject(***process, left) != WAIT_OBJECT_0 && TerminateProcess(***process, 1).is_ok() && {
			WaitForSingleObject(***process, 2000);
			true
		}
	};
	opened.iter().filter(stuck).count()
}

/// 数据的标识和各个文件夹，中间用空字符隔开。
fn pack(to: &str, folders: &[PathBuf]) -> Vec<u16> {
	std::iter::once(Path::new(to)).chain(folders.iter().map(PathBuf::as_path)).flat_map(|p| p.as_os_str().encode_wide().chain([0])).collect()
}

fn unpack(content: &[u16], data: &Path) -> Option<Vec<PathBuf>> {
	let mut parts = content.split(|&c| c == 0).filter(|p| !p.is_empty()).map(|p| PathBuf::from(OsString::from_wide(p)));
	parts.next().filter(|to| *to == Path::new(&mark(data))).map(|_| parts.collect()).filter(|all: &Vec<PathBuf>| !all.is_empty())
}

/// 读出别的进程用 `WM_COPYDATA` 送来的文件夹，不是给这份数据的不要。
pub fn receive(packet: LPARAM, data: &Path) -> Option<Task> {
	let packet = unsafe { (packet.0 as *const COPYDATASTRUCT).as_ref() }?;
	let smart = match packet.dwData {
		MAP => false,
		SMART => true,
		_ => return None,
	};
	if packet.lpData.is_null() {
		return None;
	}
	let content = unsafe { std::slice::from_raw_parts(packet.lpData.cast::<u16>(), packet.cbData as usize / 2) };
	unpack(content, data).map(|folders| Task::Folders(smart, folders))
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn orders_keep_their_numbers() {
		for (number, (name, order)) in ORDERS.iter().enumerate() {
			assert_eq!((order.number(), Order::from_number(number), Order::parse(&name.to_uppercase())), (number, Some(*order), Some(*order)));
		}
		assert_eq!((Order::Exit.number(), Order::Privacy.number()), (7, 10));
		assert_eq!((Order::from_number(11), Order::parse("别的")), (None, None));
	}

	#[test]
	fn folders_survive_the_trip() {
		let (data, folders) = (Path::new("C:\\数据"), vec![PathBuf::from("D:\\一 个"), PathBuf::from("E:\\")]);
		let content = pack(&mark(data), &folders);
		assert_eq!(unpack(&content, Path::new("c:\\数据")), Some(folders));
		assert_eq!(unpack(&content, Path::new("C:\\别的")), None);
		assert_eq!(unpack(&pack(&mark(data), &[]), data), None);
	}

	#[test]
	fn the_mutex_is_the_one_wpf_uses() {
		// 期望值是用 .NET 算的。
		assert_eq!(mutex(Path::new(r"C:\Users\someone\AppData\Roaming\MyDesktop")), r"Local\MyDesktop-2B166F1398A9FFDB");
		assert_eq!(mutex(Path::new(r"D:\资料\ıß é\数据")), r"Local\MyDesktop-2E3F446A29EF8575");
	}

	#[test]
	fn leftovers_are_closed() {
		use std::os::windows::process::CommandExt;
		use std::process::{Command, Stdio};
		let name = format!("partita-leftover-{}.exe", std::process::id());
		let copy = std::env::temp_dir().join(&name);
		std::fs::copy(Path::new(&std::env::var_os("SystemRoot").unwrap()).join(r"System32\cmd.exe"), &copy).unwrap();
		// 不显示窗口，标准输入关掉才退出。
		let start = || Command::new(&copy).args(["/d", "/q", "/k"]).creation_flags(0x0800_0000).stdin(Stdio::piped()).stdout(Stdio::null()).stderr(Stdio::null()).spawn().unwrap();
		let mut good = start();
		let leaving = good.stdin.take();
		let waiter = std::thread::spawn(move || {
			std::thread::sleep(Duration::from_millis(200));
			drop(leaving);
		});
		// 会自己退出的就等它，退出了马上往下走。电脑很忙时，关掉标准输入以后过几秒才退出。
		assert_eq!(close_others(&name, 60.0), 0);
		waiter.join().unwrap();
		assert_eq!(good.wait().unwrap().code(), Some(0));
		// 一直不退出的才直接结束。
		let mut stuck = start();
		assert_eq!(close_others(&name, 0.5), 1);
		assert_eq!(stuck.wait().unwrap().code(), Some(1));
		assert_eq!(close_others(&name, 1.0), 0);
		// 只管指定的那个文件夹里的。
		let mut other = start();
		assert_eq!(close_under(&copy.with_file_name("别处"), "partita-leftover", 0.0), 0);
		assert!(other.try_wait().unwrap().is_none());
		assert_eq!(close_under(copy.parent().unwrap(), &format!("PARTITA-leftover-{}", std::process::id()), 0.0), 1);
		assert_eq!(other.wait().unwrap().code(), Some(1));
		// 进程刚结束时，系统可能还占着它的文件。
		let removed = (0..50).any(|_| std::fs::remove_file(&copy).is_ok() || {
			std::thread::sleep(Duration::from_millis(100));
			false
		});
		assert!(removed);
	}

	#[test]
	fn the_mark_ignores_case() {
		assert_eq!(mark(Path::new("C:\\Data")), mark(Path::new("c:\\dATA")));
		assert_ne!(mark(Path::new("C:\\Data")), mark(Path::new("C:\\Data2")));
	}
}
