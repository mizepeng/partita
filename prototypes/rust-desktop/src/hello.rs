//! 用 Windows Hello（PIN、指纹、人脸）验证用户。验证框由系统的进程显示。只在子进程里用，主程序不加载这些接口。

use serde::{Deserialize, Serialize};
use windows::Security::Credentials::UI::{UserConsentVerificationResult, UserConsentVerifier, UserConsentVerifierAvailability};
use windows::Win32::Foundation::{HWND, LPARAM, POINT};
use windows::Win32::Graphics::Gdi::{GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromPoint};
use windows::Win32::System::WinRT::IUserConsentVerifierInterop;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{BOOL, HSTRING, Result, w};
use windows_future::{AsyncStatus, IAsyncOperation};

use crate::metrics::log;

/// 能不能用，或者验证的结果。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Hello {
	/// 可以验证。
	Ready,
	/// 验证通过了。
	Verified,
	NoDevice,
	NotSetUp,
	Disabled,
	Busy,
	/// 试了太多次。
	Exhausted,
	Canceled,
}

/// 这台电脑上能不能用，不弹任何界面。要等一会儿，不在界面线程里调用。
pub fn check() -> Result<Hello> {
	Ok(match UserConsentVerifier::CheckAvailabilityAsync()?.join()? {
		UserConsentVerifierAvailability::Available => Hello::Ready,
		UserConsentVerifierAvailability::NotConfiguredForUser => Hello::NotSetUp,
		UserConsentVerifierAvailability::DisabledByPolicy => Hello::Disabled,
		UserConsentVerifierAvailability::DeviceBusy => Hello::Busy,
		_ => Hello::NoDevice,
	})
}

/// 验证框挂在它名下：鼠标所在的显示器正中间，1×1 的透明置顶窗口。
///
/// 不挂在分区上。分区在所有普通窗口下面，验证框会跟着落到下面去，而且不能让系统的窗口和分区有主从关系。
struct Owner(HWND);

impl Owner {
	fn new() -> Result<Self> {
		unsafe {
			let mut mouse = POINT::default();
			let _ = GetCursorPos(&mut mouse);
			let mut info = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
			GetMonitorInfoW(MonitorFromPoint(mouse, MONITOR_DEFAULTTONEAREST), &mut info).ok()?;
			let work = info.rcWork;
			let style = WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_LAYERED;
			let window = CreateWindowExW(style, w!("STATIC"), w!("Partita"), WS_POPUP, (work.left + work.right) / 2, (work.top + work.bottom) / 2, 1, 1, None, None, None, None)?;
			let owner = Self(window);
			SetLayeredWindowAttributes(window, Default::default(), 0, LWA_ALPHA)?;
			// 验证框跟着它到前台来。
			let _ = ShowWindow(window, SW_SHOW);
			let _ = SetForegroundWindow(window);
			Ok(owner)
		}
	}
}

impl Drop for Owner {
	fn drop(&mut self) {
		let _ = unsafe { DestroyWindow(self.0) };
	}
}

/// 挂在 `owner` 名下的验证框。它是系统进程的窗口。
fn prompt(owner: HWND) -> Option<HWND> {
	unsafe extern "system" fn look(window: HWND, found: LPARAM) -> BOOL {
		let found = unsafe { &mut *(found.0 as *mut (HWND, Option<HWND>)) };
		if unsafe { IsWindowVisible(window).as_bool() && GetWindow(window, GW_OWNER).is_ok_and(|o| o == found.0) } {
			found.1 = Some(window);
			return BOOL(0);
		}
		BOOL(1)
	}
	let mut found = (owner, None);
	// 找到以后提前停下，系统会当成失败。
	let _ = unsafe { EnumWindows(Some(look), LPARAM(&raw mut found as isize)) };
	found.1
}

/// 弹出系统的验证框，等用户验证完。`again` 是用户又要了一次，把验证框切回前台。
pub fn verify(message: &str, mut again: impl FnMut() -> bool) -> Result<Hello> {
	let owner = Owner::new()?;
	let interop = windows::core::factory::<UserConsentVerifier, IUserConsentVerifierInterop>()?;
	let operation: IAsyncOperation<UserConsentVerificationResult> = unsafe { interop.RequestVerificationForWindowAsync(owner.0, &HSTRING::from(message))? };
	while operation.Status()? == AsyncStatus::Started {
		let mut message = MSG::default();
		unsafe {
			MsgWaitForMultipleObjects(None, false, 50, QS_ALLINPUT);
			while PeekMessageW(&mut message, None, 0, 0, PM_REMOVE).as_bool() {
				let _ = TranslateMessage(&message);
				DispatchMessageW(&message);
			}
		}
		if again() {
			match prompt(owner.0) {
				Some(window) if unsafe { SetForegroundWindow(window) }.as_bool() => {}
				Some(_) => log("把 Windows Hello 的验证框切回前台失败"),
				None => log("没找到正开着的 Windows Hello 验证框"),
			}
		}
	}
	Ok(match operation.GetResults()? {
		UserConsentVerificationResult::Verified => Hello::Verified,
		UserConsentVerificationResult::NotConfiguredForUser => Hello::NotSetUp,
		UserConsentVerificationResult::DisabledByPolicy => Hello::Disabled,
		UserConsentVerificationResult::DeviceBusy => Hello::Busy,
		UserConsentVerificationResult::RetriesExhausted => Hello::Exhausted,
		UserConsentVerificationResult::Canceled => Hello::Canceled,
		_ => Hello::NoDevice,
	})
}
