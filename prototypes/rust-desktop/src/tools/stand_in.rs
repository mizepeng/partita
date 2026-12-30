//! 自动检查用的替身：把本程序复制成那几个工具的名字，放在一个准备好的文件夹里。它们只把收到的写下来，不打开任何文件。
//!
//! 文件夹由环境变量指明，子进程跟着继承。设了它就只认里面的工具，真的那几个不找、不启动，也不联系。

use std::fs::File;
use std::io::Write;
use std::os::windows::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::System::DataExchange::COPYDATASTRUCT;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::WindowsAndMessaging::{
	CreateWindowExW, DefWindowProcW, DispatchMessageW, GetMessageW, HWND_MESSAGE, MSG, PostQuitMessage, RegisterClassW, SW_SHOWNA, ShowWindow, WINDOW_EX_STYLE, WM_COPYDATA, WM_DESTROY, WNDCLASSW, WS_POPUP,
};
use windows::core::{HSTRING, PCWSTR, Result};

use super::{peek, pipe, pulse, quick_look_pipe};

const VARIABLE: &str = "PARTITA_STAND_IN_TOOLS";

/// 自己指定的程序的替身叫什么。
pub const CUSTOM: &str = "自定义预览.exe";

/// 收到的东西写在这个文件里，一行一件。
pub const RECORD: &str = "收到.txt";

/// 有了这个文件，还开着的替身都退出。
pub const OVER: &str = "结束";

/// 替身都放在哪个文件夹里，没有就是在用真的。
pub fn folder() -> Option<&'static Path> {
	static FOLDER: OnceLock<Option<PathBuf>> = OnceLock::new();
	FOLDER.get_or_init(|| std::env::var_os(VARIABLE).map(PathBuf::from)).as_deref()
}

/// 从现在起只用这个文件夹里的替身。要在建任何线程之前调用。
pub fn use_folder(folder: &Path) {
	unsafe { std::env::set_var(VARIABLE, folder) };
}

/// 本进程就是其中一个替身时，做完它的事再返回真。
pub fn serve() -> bool {
	// 平常的启动不要在这里就记下「没有」，后面还可能要用。
	if std::env::var_os(VARIABLE).is_none() {
		return false;
	}
	let (Some(folder), Ok(own)) = (folder(), std::env::current_exe()) else {
		return false;
	};
	let name = own.file_name().unwrap_or_default().to_string_lossy().into_owned();
	if !own.starts_with(folder) {
		return false;
	}
	let given: Vec<String> = std::env::args_os().skip(1).map(|a| a.to_string_lossy().into_owned()).collect();
	let place = std::env::current_dir().unwrap_or_default();
	record(&format!("{name} 打开 {} 在 {}", given.join("、"), place.display()));
	if crate::trial::active() {
		record(&format!("{name} 以为自己在试用"));
	}
	std::thread::spawn(|| {
		// 检查完了，或者检查半路停了，都不留在后台。
		for _ in 0..900 {
			std::thread::sleep(std::time::Duration::from_millis(100));
			if folder.join(OVER).exists() {
				break;
			}
		}
		std::process::exit(0);
	});
	let done = match name.as_str() {
		"PowerToys.Peek.UI.exe" => show(&given),
		"pulse.exe" => receive(),
		"QuickLook.exe" => listen(),
		_ => Ok(()),
	};
	if let Err(error) = done {
		record(&format!("{name} 出错 {error}"));
	}
	true
}

pub fn record(line: &str) {
	let Some(path) = folder().map(|f| f.join(RECORD)) else {
		return;
	};
	if let Ok(mut file) = File::options().create(true).append(true).open(path) {
		let _ = file.write_all(format!("{line}\n").as_bytes());
	}
}

/// Peek：显示一个窗口，关掉就退出。
fn show(given: &[String]) -> Result<()> {
	unsafe extern "system" fn procedure(window: HWND, message: u32, first: WPARAM, second: LPARAM) -> LRESULT {
		if message == WM_DESTROY {
			record("PowerToys.Peek.UI.exe 收起");
			unsafe { PostQuitMessage(0) };
		}
		unsafe { DefWindowProcW(window, message, first, second) }
	}
	// 文件名里带着「慢」的晚一点才出窗口，像第一次启动那样。
	if given.iter().any(|g| g.contains('慢')) {
		std::thread::sleep(std::time::Duration::from_millis(700));
	}
	run(peek::CLASS, None, procedure)
}

/// Pulse 的插件：等着别的进程发来路径。
fn receive() -> Result<()> {
	unsafe extern "system" fn procedure(window: HWND, message: u32, first: WPARAM, second: LPARAM) -> LRESULT {
		if message == WM_COPYDATA {
			let data = unsafe { &*(second.0 as *const COPYDATASTRUCT) };
			let words = unsafe { std::slice::from_raw_parts(data.lpData.cast::<u16>(), data.cbData as usize / 2) };
			record(&format!("pulse.exe 收到 {:X} {}", data.dwData, String::from_utf16_lossy(words)));
			return LRESULT(1);
		}
		unsafe { DefWindowProcW(window, message, first, second) }
	}
	run(pulse::CLASS, Some(HWND_MESSAGE), procedure)
}

type Procedure = unsafe extern "system" fn(HWND, u32, WPARAM, LPARAM) -> LRESULT;

/// 建一个窗口，一直处理消息到它没了为止。
fn run(class: PCWSTR, parent: Option<HWND>, procedure: Procedure) -> Result<()> {
	unsafe {
		let instance = GetModuleHandleW(None)?.into();
		RegisterClassW(&WNDCLASSW { lpfnWndProc: Some(procedure), hInstance: instance, lpszClassName: class, ..Default::default() });
		let window = CreateWindowExW(WINDOW_EX_STYLE(0), class, &HSTRING::from("替身"), WS_POPUP, 100, 100, 300, 200, parent, None, Some(instance), None)?;
		if parent.is_none() {
			let _ = ShowWindow(window, SW_SHOWNA);
		}
		let mut message = MSG::default();
		while GetMessageW(&mut message, None, 0, 0).0 > 0 {
			DispatchMessageW(&message);
		}
	}
	Ok(())
}

/// QuickLook：从管道里收几句话。
fn listen() -> Result<()> {
	loop {
		let mut server = pipe::Server::new(&quick_look_pipe()?)?;
		server.accept(std::time::Duration::from_secs(60))?;
		let line = server.line(std::time::Duration::from_secs(2))?;
		record(&format!("QuickLook.exe 收到 {}", line.trim_end()));
	}
}

/// 把本程序复制成 `path`，已经有了就不动。
pub fn put(path: &Path) -> std::io::Result<()> {
	if let Some(folder) = path.parent() {
		std::fs::create_dir_all(folder)?;
	}
	// 不能只加一个硬链接：两个名字是同一份程序，系统会把进程的程序路径报成另一个名字。
	std::fs::copy(std::env::current_exe()?, path).map(|_| ())
}

/// 管道的名称里不能有反斜杠，替身用的要和真的分开。
pub fn mark() -> String {
	let path = folder().map_or_else(Vec::new, |f| f.as_os_str().encode_wide().collect());
	path.iter().fold(0xCBF2_9CE4_8422_2325u64, |hash, &c| (hash ^ u64::from(c)).wrapping_mul(0x100_0000_01B3)).to_string()
}
