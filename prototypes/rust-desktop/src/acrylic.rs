//! 系统亚克力：每个分区下面垫一个原生窗口，里面什么也不画，模糊由系统的合成器来做。规则与 WPF 版 `Views/AcrylicBackdrop.cs` 一致。
//!
//! 亚克力铺满整个窗口，窗口区域裁不掉它，圆角只能用系统的窗口圆角，所以不能直接加在画布上。背景颜色和边框由画布叠在上面。

use std::ffi::c_void;
use std::sync::OnceLock;

use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::Graphics::Dwm::{
	DWM_WINDOW_CORNER_PREFERENCE, DWMWA_BORDER_COLOR, DWMWA_COLOR_NONE, DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_DONOTROUND, DWMWCP_ROUND, DWMWCP_ROUNDSMALL, DwmSetWindowAttribute,
};
use windows::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress};
use windows::Win32::UI::WindowsAndMessaging::{
	CreateWindowExW, DefWindowProcW, DestroyWindow, HWND_TOP, LWA_ALPHA, RegisterClassW, SWP_HIDEWINDOW, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SWP_NOZORDER, SWP_SHOWWINDOW, SetLayeredWindowAttributes,
	SetWindowPos, WINDOWPOS, WM_WINDOWPOSCHANGING, WNDCLASSW, WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TRANSPARENT, WS_POPUP,
};
use windows::core::{BOOL, Error, Result, s, w};

use crate::app::layers;
use crate::clock::pretend_old;
use crate::metrics::log;
use crate::model::Rect;

/// 第一次用之前，几乎全透明地显示这么久，让合成器准备好，不然头一帧还没有模糊好，看上去会闪一下。
const WARM: f64 = 0.1;

const WCA_ACCENT_POLICY: i32 = 19;
const ACCENT_ENABLE_ACRYLICBLURBEHIND: i32 = 4;

#[repr(C)]
struct AccentPolicy {
	state: i32,
	flags: i32,
	color: u32,
	animation: i32,
}

#[repr(C)]
struct Attribute {
	attribute: i32,
	data: *mut c_void,
	size: usize,
}

type SetAttribute = unsafe extern "system" fn(HWND, *mut Attribute) -> BOOL;

/// 系统没有公开这个函数，只能按名称找。
fn set_attribute() -> Option<SetAttribute> {
	unsafe {
		let found = GetProcAddress(GetModuleHandleW(w!("user32.dll")).ok()?, s!("SetWindowCompositionAttribute"))?;
		Some(std::mem::transmute::<unsafe extern "system" fn() -> isize, SetAttribute>(found))
	}
}

pub struct Acrylic {
	window: HWND,
	corner: DWM_WINDOW_CORNER_PREFERENCE,
	alpha: u8,
	/// 显示在哪里，是不是垫在盖住应用的分区下面。藏着时是空的。
	placed: Option<(Rect, bool)>,
	/// 显示过了，再显示不会闪。
	ready: bool,
	/// 正在准备，到这个时刻藏起来。
	warm: Option<f64>,
}

impl Acrylic {
	/// 系统支不支持，试着建一个就知道。
	pub fn usable() -> bool {
		static USABLE: OnceLock<bool> = OnceLock::new();
		*USABLE.get_or_init(|| Self::new().inspect_err(|error| log(format_args!("用不了系统亚克力，改用毛玻璃：{error}"))).is_ok())
	}

	pub fn new() -> Result<Self> {
		static CLASS: OnceLock<()> = OnceLock::new();
		unsafe {
			let instance = GetModuleHandleW(None)?.into();
			// 不设背景画刷，窗口里一直是空的。
			CLASS.get_or_init(|| {
				RegisterClassW(&WNDCLASSW { lpfnWndProc: Some(procedure), hInstance: instance, lpszClassName: w!("PartitaRustAcrylic"), ..Default::default() });
			});
			let style = WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW;
			let window = CreateWindowExW(style, w!("PartitaRustAcrylic"), None, WS_POPUP, 0, 0, 1, 1, None, None, Some(instance), None)?;
			let made = Self { window, corner: DWMWCP_DONOTROUND, alpha: 255, placed: None, ready: false, warm: None };
			layers::back(window, false);
			SetLayeredWindowAttributes(window, COLORREF(0), 255, LWA_ALPHA)?;
			// 系统给圆角窗口画的那一圈去掉，边框由分区自己画。
			let none = DWMWA_COLOR_NONE;
			if !pretend_old() {
				let _ = DwmSetWindowAttribute(window, DWMWA_BORDER_COLOR, (&raw const none).cast(), size_of_val(&none) as u32);
			}
			// 不让系统叠颜色：不论给的透明度是多少，都几乎只剩那个颜色。
			let mut policy = AccentPolicy { state: ACCENT_ENABLE_ACRYLICBLURBEHIND, flags: 0, color: 0, animation: 0 };
			let mut attribute = Attribute { attribute: WCA_ACCENT_POLICY, data: (&raw mut policy).cast(), size: size_of::<AccentPolicy>() };
			let set = set_attribute().ok_or_else(Error::from_thread)?;
			set(window, &raw mut attribute).ok()?;
			Ok(made)
		}
	}

	/// 显示在 `area`，`front` 是垫在盖住应用的分区下面。没有变化就什么也不做。
	pub fn show(&mut self, area: Rect, front: bool, radius: f32, alpha: u8) {
		self.warm = None;
		self.ready = true;
		self.put(area, front, radius, alpha);
	}

	/// 现在用不上。没有显示过的先准备好，`now` 是现在的时刻。
	pub fn rest(&mut self, area: Rect, front: bool, radius: f32, now: f64) {
		if self.warm.is_some() {
			return;
		}
		if self.ready {
			self.hide();
		} else {
			(self.ready, self.warm) = (true, Some(now + WARM));
			self.put(area, front, radius, 1);
		}
	}

	/// 准备好了就藏起来。返回什么时候再来看。
	pub fn tend(&mut self, now: f64) -> Option<f64> {
		if self.warm.take_if(|due| now >= *due).is_some() {
			self.hide();
		}
		self.warm
	}

	fn put(&mut self, area: Rect, front: bool, radius: f32, alpha: u8) {
		let corner = corner(radius);
		unsafe {
			if self.corner != corner {
				self.corner = corner;
				// Windows 10 的窗口没有圆角，设不上就是直角，和 WPF 版一样。
				if !pretend_old() {
					let _ = DwmSetWindowAttribute(self.window, DWMWA_WINDOW_CORNER_PREFERENCE, (&raw const corner).cast(), size_of_val(&corner) as u32);
				}
			}
			self.fade(alpha);
			if self.placed == Some((area, front)) {
				return;
			}
			let stays = self.placed.is_some_and(|p| p.1 == front);
			layers::back(self.window, front);
			// 换层级时说放到最上面，由 `keep_in_place` 改写成画布的正下方。
			let flags = SWP_NOACTIVATE | if stays { SWP_NOZORDER } else { SWP_SHOWWINDOW };
			if let Err(error) = SetWindowPos(self.window, Some(HWND_TOP), area.left, area.top, area.width(), area.height(), flags) {
				log(format_args!("摆不了亚克力窗口：{error}"));
			}
		}
		self.placed = Some((area, front));
	}

	/// 只改整体的不透明度，和分区一起淡入淡出。
	pub fn fade(&mut self, alpha: u8) {
		if std::mem::replace(&mut self.alpha, alpha) != alpha {
			let _ = unsafe { SetLayeredWindowAttributes(self.window, COLORREF(0), alpha, LWA_ALPHA) };
		}
	}

	fn hide(&mut self) {
		if self.placed.take().is_some() {
			let _ = unsafe { SetWindowPos(self.window, None, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_HIDEWINDOW) };
		}
	}

	pub const fn window(&self) -> HWND {
		self.window
	}

	/// 显示着的话，是不是垫在盖住应用的分区下面。
	pub fn layer(&self) -> Option<bool> {
		self.placed.map(|p| p.1)
	}

	/// 显示在哪里、多不透明，检查用。正在准备的不算。
	pub fn shown(&self) -> Option<(Rect, u8)> {
		self.placed.filter(|_| self.warm.is_none()).map(|p| (p.0, self.alpha))
	}
}

impl Drop for Acrylic {
	fn drop(&mut self) {
		let _ = unsafe { DestroyWindow(self.window) };
	}
}

/// 系统的窗口圆角只有三档，分区自己的圆角已经跟着取这三档的值。
fn corner(radius: f32) -> DWM_WINDOW_CORNER_PREFERENCE {
	if radius <= 0.0 {
		DWMWCP_DONOTROUND
	} else if radius <= 4.0 {
		DWMWCP_ROUNDSMALL
	} else {
		DWMWCP_ROUND
	}
}

/// 分区一起淡入淡出到第 `elapsed` 秒时有多不透明，和合成器里的动画一样是匀速的。
pub fn alpha(hidden: bool, elapsed: f64, length: f64) -> u8 {
	let done = (elapsed / length).clamp(0.0, 1.0);
	(if hidden { 1.0 - done } else { done } * 255.0).round() as u8
}

unsafe extern "system" fn procedure(window: HWND, message: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
	if message == WM_WINDOWPOSCHANGING {
		layers::keep_in_place(window, unsafe { &mut *(lparam.0 as *mut WINDOWPOS) });
		return LRESULT(0);
	}
	unsafe { DefWindowProcW(window, message, wparam, lparam) }
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn corners_have_three_steps() {
		assert_eq!([0.0, 4.0, 8.0].map(corner), [DWMWCP_DONOTROUND, DWMWCP_ROUNDSMALL, DWMWCP_ROUND]);
	}

	#[test]
	fn fades_evenly() {
		assert_eq!((alpha(true, 0.0, 0.2), alpha(true, 0.1, 0.2), alpha(true, 0.5, 0.2)), (255, 128, 0));
		assert_eq!((alpha(false, 0.0, 0.2), alpha(false, 0.05, 0.2), alpha(false, 0.5, 0.2)), (0, 64, 255));
	}
}
