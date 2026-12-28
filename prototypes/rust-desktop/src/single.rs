//! 同一份数据只开一个实例，后来的把要做的事交给先开的。规则与 WPF 版 `App.xaml.cs`、`Core/AppCommand.cs` 一致。
//!
//! 先开的有一个看不见的顶层窗口，标题里写着数据文件夹的标识，后来的按类名和标题找到它，直接给它发消息，不用广播。

use std::ffi::OsString;
use std::os::windows::ffi::{OsStrExt, OsStringExt};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::time::Duration;

use windows::Win32::Foundation::{CloseHandle, ERROR_ALREADY_EXISTS, GetLastError, HANDLE, HWND, LPARAM, WAIT_ABANDONED, WAIT_OBJECT_0, WPARAM};
use windows::Win32::System::DataExchange::COPYDATASTRUCT;
use windows::Win32::System::Threading::{CreateMutexW, ReleaseMutex, WaitForSingleObject};
use windows::Win32::UI::WindowsAndMessaging::{ASFW_ANY, AllowSetForegroundWindow, FindWindowW, GetWindowTextW, PostMessageW, RegisterWindowMessageW, SMTO_ABORTIFHUNG, SMTO_BLOCK, SendMessageTimeoutW, WM_COPYDATA};
use windows::core::{HSTRING, PCWSTR, Result, w};

use crate::metrics::now;
use crate::text;

/// 先开的那个实例的窗口。
pub const CLASS: PCWSTR = w!("PartitaRustHost");

/// 交过来的文件夹要映射成分区，还是建智能分区。
const MAP: usize = 0x5052_0001;
const SMART: usize = 0x5052_0002;

/// 先开的实例忙的时候隔这么久再送一次，一共等这么久。
const EVERY: Duration = Duration::from_millis(500);
const PATIENCE: f64 = 70.0;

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
	std::env::var_os("APPDATA").filter(|_| installed()).map(|folder| Path::new(&folder).join("MyDesktop"))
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

/// 命令消息，`wParam` 是编号。
pub fn message() -> u32 {
	static MESSAGE: OnceLock<u32> = OnceLock::new();
	*MESSAGE.get_or_init(|| unsafe { RegisterWindowMessageW(w!("PartitaRust.Command")) })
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

fn mutex(data: &Path) -> HSTRING {
	HSTRING::from(format!("Local\\{}", mark(data)))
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
	fn the_mark_ignores_case() {
		assert_eq!(mark(Path::new("C:\\Data")), mark(Path::new("c:\\dATA")));
		assert_ne!(mark(Path::new("C:\\Data")), mark(Path::new("C:\\Data2")));
	}
}
