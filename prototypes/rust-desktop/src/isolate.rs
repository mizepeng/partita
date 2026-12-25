//! 在一个不切换过去的独立桌面上运行原型，不影响正在使用的桌面。思路来自旧原型的 `ProbeRunner`。

use std::path::Path;

use windows::Win32::Foundation::{CloseHandle, HWND, LPARAM, LRESULT, WAIT_OBJECT_0, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::StationsAndDesktops::{CloseDesktop, CreateDesktopW, DESKTOP_CONTROL_FLAGS};
use windows::Win32::System::Threading::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{Error, HSTRING, PCWSTR, PWSTR, Result, w};

/// 建独立桌面，先放一个别的进程的全屏底窗，再启动原型并等它退出。
pub fn run(arguments: &str, timeout_ms: u32) -> Result<u32> {
	let title = format!("PartitaRust-{}", std::process::id());
	let name = HSTRING::from(&title);
	let exe = std::env::current_exe().map_err(|_| Error::from_thread())?;
	unsafe {
		// 0x1FF 是桌面对象的全部专有权限。
		let desktop = CreateDesktopW(&name, PCWSTR::null(), None, DESKTOP_CONTROL_FLAGS(0), 0x1FF, None)?;
		let ready = CreateEventW(None, true, false, &name)?;
		let floor = launch(&exe, &format!("--floor {title}"), &title);
		let result = floor.and_then(|floor| {
			let app = if WaitForSingleObject(ready, 10_000) == WAIT_OBJECT_0 {
				launch(&exe, &format!("--on-isolated-desktop {arguments}"), &title)
			} else {
				Err(Error::from_thread())
			};
			let code = app.map(|app| finish(app, timeout_ms));
			finish(floor, 0);
			code
		});
		let _ = CloseHandle(ready);
		let _ = CloseDesktop(desktop);
		result
	}
}

fn launch(exe: &Path, arguments: &str, desktop: &str) -> Result<PROCESS_INFORMATION> {
	let mut command: Vec<u16> = format!("\"{}\" {arguments}\0", exe.display()).encode_utf16().collect();
	let mut desktop: Vec<u16> = desktop.encode_utf16().chain([0]).collect();
	let startup = STARTUPINFOW { cb: size_of::<STARTUPINFOW>() as u32, lpDesktop: PWSTR(desktop.as_mut_ptr()), ..Default::default() };
	let mut process = PROCESS_INFORMATION::default();
	unsafe { CreateProcessW(None, Some(PWSTR(command.as_mut_ptr())), None, None, false, PROCESS_CREATION_FLAGS(0), None, None, &startup, &mut process)? };
	Ok(process)
}

/// 等进程退出，超时就结束它。只会结束这里自己启动的进程。
fn finish(process: PROCESS_INFORMATION, timeout_ms: u32) -> u32 {
	let mut code = u32::MAX;
	unsafe {
		if WaitForSingleObject(process.hProcess, timeout_ms) != WAIT_OBJECT_0 {
			let _ = TerminateProcess(process.hProcess, 1);
			WaitForSingleObject(process.hProcess, 5000);
		}
		let _ = GetExitCodeProcess(process.hProcess, &mut code);
		let _ = CloseHandle(process.hThread);
		let _ = CloseHandle(process.hProcess);
	}
	code
}

/// 底窗进程：铺满屏幕，用来检查空白处的点击是否落到别的进程。
pub fn floor(event: &str) -> Result<()> {
	unsafe extern "system" fn procedure(window: HWND, message: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
		unsafe { DefWindowProcW(window, message, wparam, lparam) }
	}
	unsafe {
		let instance = GetModuleHandleW(None)?.into();
		let class = WNDCLASSW { lpfnWndProc: Some(procedure), hInstance: instance, lpszClassName: w!("PartitaFloor"), ..Default::default() };
		RegisterClassW(&class);
		let (width, height) = (GetSystemMetrics(SM_CXSCREEN), GetSystemMetrics(SM_CYSCREEN));
		let window = CreateWindowExW(WS_EX_NOACTIVATE, w!("PartitaFloor"), w!("底窗"), WS_POPUP, 0, 0, width, height, None, None, Some(instance), None)?;
		let _ = ShowWindow(window, SW_SHOWNA);
		SetEvent(OpenEventW(EVENT_MODIFY_STATE, false, &HSTRING::from(event))?)?;
		let mut message = MSG::default();
		while GetMessageW(&mut message, None, 0, 0).as_bool() {
			DispatchMessageW(&message);
		}
	}
	Ok(())
}
