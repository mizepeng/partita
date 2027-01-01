//! 合成器的时钟。这几个函数 Windows 11 才有，写进导入表的话，Windows 10 上整个程序都启动不了，所以用到时再找。
//!
//! 在 Windows 10 上等帧退回 `DwmFlush`，提速跳过，合成器的统计没有。

use std::sync::OnceLock;

use windows::Win32::Foundation::HANDLE;
use windows::Win32::Graphics::DirectComposition::{COMPOSITION_FRAME_ID_CREATED, COMPOSITION_FRAME_ID_TYPE, COMPOSITION_FRAME_STATS, COMPOSITION_TARGET_ID};
use windows::Win32::Graphics::Dwm::DwmFlush;
use windows::Win32::System::LibraryLoader::{GetProcAddress, LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW};
use windows::Win32::System::Registry::HKEY_LOCAL_MACHINE;
use windows::Win32::System::Threading::Sleep;
use windows::core::{BOOL, HRESULT, PCSTR, PCWSTR, s, w};

use crate::metrics::log;
use crate::registry;

struct Clock {
	wait: unsafe extern "system" fn(u32, *const HANDLE, u32) -> u32,
	boost: unsafe extern "system" fn(BOOL) -> HRESULT,
	frame: unsafe extern "system" fn(COMPOSITION_FRAME_ID_TYPE, *mut u64) -> HRESULT,
	statistics: unsafe extern "system" fn(u64, *mut COMPOSITION_FRAME_STATS, u32, *mut COMPOSITION_TARGET_ID, *mut u32) -> HRESULT,
}

/// 只供测试：设了这个环境变量，就当作没有 Windows 11 的接口。用环境变量，子进程不用另外告诉。
pub fn pretend_old() -> bool {
	static OLD: OnceLock<bool> = OnceLock::new();
	*OLD.get_or_init(|| std::env::var_os("PARTITA_PRETEND_WIN10").is_some())
}

/// 系统是 Windows 10。
///
/// 那上面图标视图会在 `Progman` 和资源管理器的顶层 `WorkerW` 之间搬家，有几处要另外处理。
pub fn is_windows_10() -> bool {
	static OLD: OnceLock<bool> = OnceLock::new();
	*OLD.get_or_init(|| {
		let build = registry::text(HKEY_LOCAL_MACHINE, r"SOFTWARE\Microsoft\Windows NT\CurrentVersion", "CurrentBuildNumber").and_then(|b| b.parse::<u32>().ok());
		pretend_old() || build.is_some_and(|b| b < 22000)
	})
}

/// 写进日志的 Windows 版本，带最后一段修订号，如 10.0.19045.6093。读不到的那一段照实写明。
pub fn windows_version() -> String {
	let number = |name: PCWSTR| registry::number(HKEY_LOCAL_MACHINE, w!(r"SOFTWARE\Microsoft\Windows NT\CurrentVersion"), name);
	let part = |value: Option<u32>| value.map_or_else(|| "？".to_owned(), |v| v.to_string());
	let build = registry::text(HKEY_LOCAL_MACHINE, r"SOFTWARE\Microsoft\Windows NT\CurrentVersion", "CurrentBuildNumber").unwrap_or_else(|| "？".into());
	format!("{}.{}.{build}.{}", part(number(w!("CurrentMajorVersionNumber"))), part(number(w!("CurrentMinorVersionNumber"))), part(number(w!("UBR"))))
}

fn clock() -> Option<&'static Clock> {
	static CLOCK: OnceLock<Option<Clock>> = OnceLock::new();
	CLOCK
		.get_or_init(|| {
			let found = if pretend_old() { None } else { find() };
			if found.is_none() {
				log("系统没有合成器时钟，等帧改用 DwmFlush");
			}
			found
		})
		.as_ref()
}

fn find() -> Option<Clock> {
	unsafe {
		// 本来就加载着，也不会再卸载。
		let library = LoadLibraryExW(w!("dcomp.dll"), None, LOAD_LIBRARY_SEARCH_SYSTEM32).ok()?;
		let get = |name: PCSTR| GetProcAddress(library, name);
		type Any = unsafe extern "system" fn() -> isize;
		Some(Clock {
			wait: std::mem::transmute::<Any, unsafe extern "system" fn(u32, *const HANDLE, u32) -> u32>(get(s!("DCompositionWaitForCompositorClock"))?),
			boost: std::mem::transmute::<Any, unsafe extern "system" fn(BOOL) -> HRESULT>(get(s!("DCompositionBoostCompositorClock"))?),
			frame: std::mem::transmute::<Any, unsafe extern "system" fn(COMPOSITION_FRAME_ID_TYPE, *mut u64) -> HRESULT>(get(s!("DCompositionGetFrameId"))?),
			statistics: std::mem::transmute::<Any, unsafe extern "system" fn(u64, *mut COMPOSITION_FRAME_STATS, u32, *mut COMPOSITION_TARGET_ID, *mut u32) -> HRESULT>(get(s!("DCompositionGetStatistics"))?),
		})
	}
}

/// 等合成器的下一帧。
pub fn wait() {
	// 返回值大于等于句柄数且不是超时，就是等到了合成器时钟；这里没有传句柄，成功时为 0。
	if clock().is_some_and(|c| unsafe { (c.wait)(0, std::ptr::null(), 100) } == 0) {
		return;
	}
	// 合成器不在的时候会马上返回，不能让界面线程空转。
	if unsafe { DwmFlush() }.is_err() {
		unsafe { Sleep(8) };
	}
}

/// 请合成器跑满，或者不再要求。
pub fn boost(on: bool) {
	if let Some(clock) = clock() {
		let _ = unsafe { (clock.boost)(on.into()) };
	}
}

/// 合成器最新的帧号，和它预计上屏的时刻，后者是 `QueryPerformanceCounter` 的读数，取不到时为 0。
pub fn frame() -> Option<(u64, u64)> {
	let clock = clock()?;
	let mut id = 0;
	unsafe { (clock.frame)(COMPOSITION_FRAME_ID_CREATED, &mut id) }.ok().ok()?;
	let mut stats = COMPOSITION_FRAME_STATS::default();
	let known = unsafe { (clock.statistics)(id, &mut stats, 0, std::ptr::null_mut(), std::ptr::null_mut()) }.is_ok();
	Some((id, if known { stats.targetTime } else { 0 }))
}
