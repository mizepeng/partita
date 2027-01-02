//! 从正式版里点「试用 Rust 版」打开的这一次运行。约定与 WPF 版 `Services/RustTrial.cs` 一致，两边要一起改。
//!
//! 正式版下载、核对以后先让这里自查（[`CHECK`]），通过了才保存并复制自己的配置，用
//! `--trial 正式版的程序 正式版的数据文件夹 --data 复制出来的数据文件夹` 启动这里，然后退出。
//!
//! 这里等正式版退出以后再接管桌面。结束时桌面助手恢复系统图标，再把正式版开回来，主程序崩溃或者被强行结束也一样。
//! 正在注销、关机，或者正式版已经在运行时不开。重启电脑以后打开的是正式版。
//!
//! 本程序自己作为正式版安装时在另一头：启动和给安装程序让路时先让试用版退出（[`end_preview`]），也认得它开回来时带的参数。
//!
//! 情况写在环境变量里，助手、设置窗口这些子进程和重启以后的自己跟着继承。

pub mod check;

use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use windows::Win32::Foundation::{CloseHandle, HANDLE, WAIT_OBJECT_0};
use windows::Win32::System::Threading::{
	CreateProcessW, GetExitCodeProcess, OpenProcess, PROCESS_CREATION_FLAGS, PROCESS_INFORMATION, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SYNCHRONIZE, STARTUPINFOW, WaitForSingleObject,
};
use windows::Win32::UI::WindowsAndMessaging::{GetSystemMetrics, SM_SHUTTINGDOWN};
use windows::core::{HSTRING, Owned, PWSTR, Result};

use crate::autostart::quote;
use crate::metrics::{log, now};
use crate::settings::store::TRIAL;
use crate::{gpu, single};

/// 只看能不能在这台电脑上运行，不建窗口，退出码是零就行。后面跟着约定的版本。
pub const CHECK: &str = "--trial-check";

/// 约定的版本。参数的写法或者意思变了就加一，正式版据此知道下载到的能不能用。
const AGREEMENT: &str = "1";

/// 把正式版开回来时带的参数，后面是 [`ENDED`] 或者 [`CRASHED`]。
pub const RETURNED: &str = "--trial-ended";
const ENDED: &str = "ok";
pub const CRASHED: &str = "crashed";

/// 试用版的文件名开头，后面是版本号。
const PROGRAM: &str = "Partita-Rust-Preview-";

/// 正式版的程序、数据文件夹和主程序的进程编号，各占一个。
const EXE: &str = "PARTITA_TRIAL_EXE";
const HOME: &str = "PARTITA_TRIAL_HOME";
const MAIN: &str = "PARTITA_TRIAL_MAIN";

/// 最多等正式版退出这么多秒，它要保存配置、恢复系统图标。
const PATIENCE: f64 = 30.0;

/// 让试用版退出时，最多等它恢复系统图标、保存配置这么多秒，再等它的各个进程这么多秒。
const FAREWELL: (f64, f64) = (20.0, 3.0);

/// 主程序断开以后，最多等它退出这么多毫秒。
const LEAVING: u32 = 30_000;

/// 正式版。
#[derive(Debug, PartialEq)]
pub struct Official {
	pub exe: PathBuf,
	pub home: PathBuf,
}

/// 桌面助手开着，由它负责把正式版开回来。
static ENTRUSTED: AtomicBool = AtomicBool::new(false);

/// 主程序只是重启，不用开正式版。
static STAYING: AtomicBool = AtomicBool::new(false);

/// 从现在起是在试用。要在建任何线程之前调用，也不能先问过 [`official`]。
pub fn begin(exe: &Path, home: &Path) {
	unsafe {
		std::env::set_var(EXE, exe);
		std::env::set_var(HOME, home);
	}
}

/// 安装好的程序从来不是试用版。从试用版的分区里打开它时会继承那些环境变量，要先去掉。同样要在建线程、问 [`official`] 之前调用。
pub fn forget() {
	for name in [EXE, HOME, MAIN] {
		unsafe { std::env::remove_var(name) };
	}
}

/// 正式版的数据在 `data` 时，它的试用版把数据放在哪里，程序在上一级。和 `Services/RustTrial.cs` 的 `DataFolder` 一致。
fn preview(data: &Path) -> Option<PathBuf> {
	let local = if single::is_home(data) { Path::new(&std::env::var_os("LOCALAPPDATA")?).join("MyDesktop") } else { data.to_owned() };
	Some(local.join(TRIAL).join("data"))
}

/// 本程序是正式版，还在试用就让试用版退出，等它恢复系统图标、各个进程都结束。
///
/// 要先占住正式版的数据，它的助手看到正式版在运行，就不会再打开一个。
pub fn end_preview(data: &Path) {
	let Some(preview) = preview(data).filter(|preview| single::is_running(preview)) else {
		return;
	};
	log("正在试用 Rust 版，先让它退出");
	let until = now() + FAREWELL.0;
	while single::is_running(&preview) && now() < until {
		// 它刚启动时还没有接收命令的窗口，隔一会儿再送一次。
		single::dismiss_preview(&preview);
		std::thread::sleep(Duration::from_millis(300));
	}
	let closed = preview.parent().map_or(0, |folder| single::close_under(folder, PROGRAM, FAREWELL.1));
	log(format_args!("试用版已经退出，直接结束了 {closed} 个进程"));
}

/// 主程序启动时记下自己，助手据此知道它什么时候退出。重启以后要换成新的。同样要在建线程之前调用。
pub fn take_charge() {
	if active() {
		unsafe { std::env::set_var(MAIN, std::process::id().to_string()) };
	}
}

/// 在试用时是哪个正式版打开的。
pub fn official() -> Option<&'static Official> {
	static OFFICIAL: OnceLock<Option<Official>> = OnceLock::new();
	OFFICIAL.get_or_init(|| Some(Official { exe: std::env::var_os(EXE)?.into(), home: std::env::var_os(HOME)?.into() })).as_ref()
}

pub fn active() -> bool {
	official().is_some()
}

/// 看这台电脑能不能运行：约定对得上，显卡设备和合成器都建得起来。
pub fn check(agreement: Option<&str>) -> Result<bool> {
	if agreement != Some(AGREEMENT) {
		return Ok(false);
	}
	renders().map(|()| true)
}

/// 显卡设备和合成器都建得起来。
pub fn renders() -> Result<()> {
	let options = gpu::DeviceOptions::default();
	let (device, context) = gpu::create_device(&options)?;
	gpu::Gpu::new(device, context, &options).map(|_| ())
}

/// 等正式版退出。返回它退出了没有。
pub fn wait(official: &Official, seconds: f64) -> bool {
	matches!(single::claim(&official.home, seconds), Ok(Some(_)))
}

/// 等打开这里的正式版退出。
pub fn wait_for_official(official: &Official) -> bool {
	wait(official, PATIENCE)
}

/// 桌面助手启动了，或者没了。
pub fn entrust(there: bool) {
	ENTRUSTED.store(there, Ordering::SeqCst);
}

/// 桌面助手开着。
pub fn entrusted() -> bool {
	ENTRUSTED.load(Ordering::SeqCst)
}

/// 主程序马上要重启自己。主程序和助手里都要记。
pub fn stay() {
	STAYING.store(true, Ordering::SeqCst);
}

/// 主程序要退出了，助手却没有开着，由主程序自己把正式版开回来。`clean` 是正常退出。
pub fn give_up(clean: bool) {
	if let Some(official) = official().filter(|_| !entrusted() && !STAYING.load(Ordering::SeqCst)) {
		go_back(official, if clean { ENDED } else { CRASHED });
	}
}

/// 助手盯着的主程序。
pub struct Main(Owned<HANDLE>);

// 句柄整个进程都能用。
unsafe impl Send for Main {}

impl Main {
	/// 不在试用时没有。要在主程序还开着的时候打开，编号才不会换给别的进程。
	pub fn open() -> Option<Self> {
		official()?;
		let id = std::env::var(MAIN).ok()?.parse().ok()?;
		let handle = unsafe { OpenProcess(PROCESS_SYNCHRONIZE | PROCESS_QUERY_LIMITED_INFORMATION, false, id) };
		handle.inspect_err(|error| log(format_args!("桌面助手：打不开主程序，试用结束以后不能自动回到正式版：{error}"))).ok().map(|h| Self(unsafe { Owned::new(h) }))
	}

	/// 主程序断开了，系统图标也恢复了。等它退出，再把正式版开回来。
	pub fn see_off(&self) {
		let Some(official) = official().filter(|_| !STAYING.load(Ordering::SeqCst)) else {
			return;
		};
		if unsafe { WaitForSingleObject(*self.0, LEAVING) } != WAIT_OBJECT_0 {
			log("桌面助手：主程序断开以后一直没有退出，不打开正式版");
			return;
		}
		let mut code = 1;
		let _ = unsafe { GetExitCodeProcess(*self.0, &mut code) };
		go_back(official, if code == 0 { ENDED } else { CRASHED });
	}
}

fn go_back(official: &Official, how: &str) {
	if unsafe { GetSystemMetrics(SM_SHUTTINGDOWN) } != 0 {
		log("试用结束：正在注销或者关机，不打开正式版");
	} else if single::is_running(&official.home) {
		log("试用结束：正式版已经在运行");
	} else {
		match start(official, how) {
			Ok(()) => log(format_args!("试用结束（{how}）：已打开正式版 {}", official.exe.display())),
			Err(error) => log(format_args!("试用结束（{how}）：打开正式版失败：{error}")),
		}
	}
}

/// 不让它继承这里的句柄和试用的环境变量。
fn start(official: &Official, how: &str) -> Result<()> {
	forget();
	let exe = official.exe.to_string_lossy();
	let mut command: Vec<u16> = format!("{} {RETURNED} {how} --data {}\0", crate::autostart::enclosed(&exe), quote(&official.home.to_string_lossy())).encode_utf16().collect();
	let folder = HSTRING::from(official.exe.parent().unwrap_or(Path::new("")));
	let startup = STARTUPINFOW { cb: size_of::<STARTUPINFOW>() as u32, ..Default::default() };
	let mut process = PROCESS_INFORMATION::default();
	unsafe {
		CreateProcessW(&HSTRING::from(&*exe), Some(PWSTR(command.as_mut_ptr())), None, None, false, PROCESS_CREATION_FLAGS(0), None, &folder, &startup, &mut process)?;
		let _ = CloseHandle(process.hThread);
		let _ = CloseHandle(process.hProcess);
	}
	Ok(())
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn the_agreement_must_match() {
		assert_eq!((check(None).unwrap(), check(Some("0")).unwrap()), (false, false));
		assert_eq!(AGREEMENT, "1");
	}

	/// 测试程序没有安装，用的都当作自己指定的数据文件夹。
	#[test]
	fn the_preview_stays_below_its_official_one() {
		assert_eq!(preview(Path::new(r"D:\数据")), Some(PathBuf::from(r"D:\数据\RustTrial\data")));
	}

	#[test]
	fn waits_until_the_official_one_has_left() {
		let home = std::env::temp_dir().join(format!("partita-trial-{}", std::process::id()));
		let official = Official { exe: "不会启动.exe".into(), home: home.clone() };
		let (ready, started) = std::sync::mpsc::channel();
		// 互斥体归线程所有，要在另一个线程里占着。
		let holder = std::thread::spawn(move || {
			let claim = single::claim(&home, 0.0).unwrap().unwrap();
			ready.send(()).unwrap();
			std::thread::sleep(std::time::Duration::from_millis(400));
			drop(claim);
		});
		started.recv().unwrap();
		assert!(!wait(&official, 0.05));
		assert!(wait(&official, 30.0));
		holder.join().unwrap();
	}
}
