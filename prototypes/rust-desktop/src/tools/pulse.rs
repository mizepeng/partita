//! 把文件交给 Pulse 里的格律插件。规则与 WPF 版 `Core/PulsePreview.cs` 一致，插件的源码在 `src/PulsePreview`。
//!
//! 只向已经连上的插件发路径。Pulse 自带的定位和文件关联入口都会改动它的主窗口，不能用。

use std::os::windows::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, Sender, channel};

use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::System::DataExchange::COPYDATASTRUCT;
use windows::Win32::UI::WindowsAndMessaging::{AllowSetForegroundWindow, FindWindowExW, GetWindowThreadProcessId, HWND_MESSAGE, SMTO_ABORTIFHUNG, SendMessageTimeoutW, WM_COPYDATA};
use windows::core::{PCWSTR, w};

use crate::launch::image_of;
use crate::metrics::log;

/// 插件的消息窗口，和 `src/PulsePreview/Protocol.h` 里的一致，换了协议就换名称。
pub const CLASS: PCWSTR = w!("Partita.PulsePreview.v1");

/// 发的是要预览的文件。
const PREVIEW: usize = 0x5050_0001;

/// 路径最长这么多个字。
const LONGEST: usize = 32_767;

/// 插件连上了没有。
pub fn ready() -> bool {
	receiver().is_some()
}

/// 插件的窗口和它的进程。别的程序也能建同名的窗口，要核对是不是 Pulse。
fn receiver() -> Option<(HWND, u32)> {
	let window = unsafe { FindWindowExW(Some(HWND_MESSAGE), None, CLASS, None) }.ok()?;
	let mut process = 0;
	unsafe { GetWindowThreadProcessId(window, Some(&mut process)) };
	let image = image_of(process)?;
	image.file_name().is_some_and(|n| n.eq_ignore_ascii_case("pulse.exe")).then_some((window, process))
}

/// 开一个线程专门送。上一个还没送完时只留最新的一个，免得旧的盖住新的。
pub fn start() -> Sender<PathBuf> {
	let (sender, files): (_, Receiver<PathBuf>) = channel();
	std::thread::spawn(move || {
		while let Ok(first) = files.recv() {
			let file = files.try_iter().last().unwrap_or(first);
			if !send(&file) {
				log("Pulse 的预览插件没有就绪、不接受或者没有及时回答");
			}
		}
	});
	sender
}

/// 超时也不重发，免得同一个文件打开两次。
fn send(file: &Path) -> bool {
	let words: Vec<u16> = file.as_os_str().encode_wide().collect();
	if !file.is_absolute() || words.len() > LONGEST || words.contains(&0) {
		return false;
	}
	let Some((window, process)) = receiver() else {
		return false;
	};
	let data = COPYDATASTRUCT { dwData: PREVIEW, cbData: size_of_val(&words[..]) as u32, lpData: words.as_ptr().cast_mut().cast() };
	let mut answer = 0;
	unsafe {
		// 浮层由 Pulse 自己放到前面，按键也由它处理。
		let _ = AllowSetForegroundWindow(process);
		SendMessageTimeoutW(window, WM_COPYDATA, WPARAM(0), LPARAM(&raw const data as isize), SMTO_ABORTIFHUNG, 800, Some(&mut answer)).0 != 0 && answer == 1
	}
}
