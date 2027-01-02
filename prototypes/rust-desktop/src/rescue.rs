//! 安装好的 Rust 版连着两次没能正常启动时，问用户「换回经典版」还是「再试一次」。只问，不自动换：换版本要管理员确认。
//!
//! 每次启动先在数据文件夹里记一笔，正常运行一分钟、正常退出或者注销时划掉，所以还在的就是没能正常启动的次数。
//! 主程序没了由桌面助手来看，它恢复了系统图标以后再问。助手还没有启动时由主程序自己看，
//! 连主程序都来不及看的（比如显卡驱动里崩溃），下次启动时先问再启动。
//!
//! 问的是单独的进程，见 [`dialog`]。试用版不管：它结束以后自动回到正式版。

pub mod dialog;

use std::ffi::OsString;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, Ordering};

use serde::{Deserialize, Serialize};
use windows::Win32::Foundation::{HANDLE, WAIT_OBJECT_0};
use windows::Win32::System::Threading::{CREATE_NO_WINDOW, GetExitCodeProcess, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SYNCHRONIZE, WaitForSingleObject};
use windows::Win32::UI::WindowsAndMessaging::{AllowSetForegroundWindow, GetSystemMetrics, SM_SHUTTINGDOWN};
use windows::core::Owned;

use crate::edition::Version;
use crate::metrics::{self, log, now};
use crate::trial;

/// 问的进程的参数，后面是数据文件夹。
pub const ARGUMENT: &str = "--rescue";

/// 记录放在数据文件夹里。两版共用那个文件夹，所以名称里写明是 Rust 版的。
const FILE: &str = "rust-starts.json";

/// 连着几次就问。
const MOST: u32 = 2;

/// 正常运行这么多秒就算启动好了。
const STEADY: f64 = 60.0;

/// 主程序断开以后，最多等它退出这么多毫秒。
const LEAVING: u32 = 30_000;

/// 交给桌面助手的：主程序的进程编号和数据文件夹。
const MAIN: &str = "PARTITA_START_MAIN";
const DATA: &str = "PARTITA_START_DATA";

#[derive(Serialize, Deserialize)]
struct Record {
	version: String,
	failures: u32,
}

/// 这一次启动用的数据文件夹和开始的时刻，不用管的没有。
static STARTED: OnceLock<(PathBuf, f64)> = OnceLock::new();
static SETTLED: AtomicBool = AtomicBool::new(false);

/// 连着几次没能正常启动。别的版本记的不算，更新以后重新数。
fn read(data: &Path) -> u32 {
	let record = std::fs::read(data.join(FILE)).ok().and_then(|text| serde_json::from_slice::<Record>(&text).ok());
	record.filter(|r| r.version == Version::own().to_string()).map_or(0, |r| r.failures)
}

/// 写不进去只记日志，照常启动。
fn write(data: &Path, failures: u32) {
	let file = data.join(FILE);
	let written = if failures == 0 {
		if file.exists() { std::fs::remove_file(&file) } else { Ok(()) }
	} else {
		let record = Record { version: Version::own().to_string(), failures };
		std::fs::create_dir_all(data).and_then(|()| std::fs::write(&file, serde_json::to_vec(&record).expect("只有文字和数")))
	};
	if let Err(error) = written {
		log(format_args!("记不下启动的情况：{error}"));
	}
}

/// 该问了。
pub fn due(data: &Path) -> bool {
	read(data) >= MOST
}

/// 这次启动记一笔。
pub fn begin(data: &Path) {
	let failures = read(data) + 1;
	if failures > 1 {
		log(format_args!("之前连着 {} 次没能正常启动", failures - 1));
	}
	write(data, failures);
	let _ = STARTED.set((data.to_owned(), now()));
}

/// 已经正常运行了一会儿，或者是正常退出的，之前的都不算了。
pub fn settle() {
	if let Some((data, _)) = STARTED.get()
		&& !SETTLED.swap(true, Ordering::SeqCst)
	{
		write(data, 0);
	}
}

/// 界面转了一分钟就算启动好了。返回下次看的时刻。
pub fn tend() -> Option<f64> {
	let steady = STARTED.get().filter(|_| !SETTLED.load(Ordering::SeqCst)).map(|(_, start)| start + STEADY)?;
	if now() < steady {
		return Some(steady);
	}
	log("启动已经稳定");
	settle();
	None
}

/// 主程序要结束了，`clean` 是正常退出。助手开着就留给它看，那时系统图标已经恢复了。
pub fn finish(clean: bool) {
	if clean {
		settle();
	} else if let Some((data, _)) = STARTED.get()
		&& !trial::entrusted()
		&& due(data)
	{
		open(data);
	}
}

/// 另开一个进程来问。已经开着的，它只把那一个带到前面。
pub fn open(data: &Path) {
	let mut command = match std::env::current_exe() {
		Ok(exe) => Command::new(exe),
		Err(error) => return log(format_args!("找不到自己的程序：{error}")),
	};
	command.arg(ARGUMENT).arg(data).arg("--log").arg(metrics::log_path()).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).creation_flags(CREATE_NO_WINDOW.0);
	match command.spawn() {
		Ok(child) => {
			log("连着两次没能正常启动，问用户怎么办");
			let _ = unsafe { AllowSetForegroundWindow(child.id()) };
		}
		Err(error) => log(format_args!("连着两次没能正常启动，可是打不开提示：{error}")),
	}
}

/// 桌面助手要继承的环境变量。只给助手，不给从分区里打开的程序。
pub fn charge() -> Vec<(&'static str, OsString)> {
	STARTED.get().map(|(data, _)| vec![(MAIN, std::process::id().to_string().into()), (DATA, data.clone().into())]).unwrap_or_default()
}

/// 助手盯着的主程序。
pub struct Main {
	process: Owned<HANDLE>,
	data: PathBuf,
}

// 句柄整个进程都能用。
unsafe impl Send for Main {}

impl Main {
	/// 不用管的没有。要在主程序还开着的时候打开，编号才不会换给别的进程。
	pub fn open() -> Option<Self> {
		let data = std::env::var_os(DATA)?.into();
		let id = std::env::var(MAIN).ok()?.parse().ok()?;
		let process = unsafe { OpenProcess(PROCESS_SYNCHRONIZE | PROCESS_QUERY_LIMITED_INFORMATION, false, id) };
		process.inspect_err(|error| log(format_args!("桌面助手：打不开主程序，它启动不了时不能提示：{error}"))).ok().map(|process| Self { process: unsafe { Owned::new(process) }, data })
	}

	/// 主程序断开了，系统图标也恢复了。它要是意外退出的，又连着两次了，就问用户。
	pub fn look_after(&self) {
		if unsafe { WaitForSingleObject(*self.process, LEAVING) } != WAIT_OBJECT_0 {
			return;
		}
		let mut code = 1;
		let _ = unsafe { GetExitCodeProcess(*self.process, &mut code) };
		if code == 0 {
			return;
		}
		if unsafe { GetSystemMetrics(SM_SHUTTINGDOWN) } != 0 {
			return write(&self.data, 0);
		}
		if due(&self.data) {
			open(&self.data);
		}
	}
}

#[cfg(test)]
mod tests {
	use super::*;
	use crate::settings::store::tests::Folder;

	#[test]
	fn failures_add_up_until_it_starts_well() {
		let folder = Folder::new("starts");
		let data = folder.0.folder();
		assert!(!due(data));
		write(data, read(data) + 1);
		assert!(!due(data));
		write(data, read(data) + 1);
		assert!(due(data));
		write(data, 0);
		assert!(!due(data) && !data.join(FILE).exists());
		// 没有记过的时候再划掉一次也没事。
		write(data, 0);
	}

	#[test]
	fn other_versions_and_broken_records_do_not_count() {
		let folder = Folder::new("starts-other");
		let data = folder.0.folder();
		std::fs::write(data.join(FILE), r#"{"version":"1.0.0","failures":9}"#).unwrap();
		assert_eq!(read(data), 0);
		std::fs::write(data.join(FILE), "坏的").unwrap();
		assert_eq!(read(data), 0);
	}
}
