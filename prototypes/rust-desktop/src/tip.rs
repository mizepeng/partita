//! 悬停提示：鼠标旁边的一小块文字，不接收鼠标，也不抢前台。样子与 WPF 版的 `GdiToolTip` 一致。

use std::cell::RefCell;

use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Dwm::{DWMWA_BORDER_COLOR, DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUNDSMALL, DwmSetWindowAttribute};
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Registry::HKEY_CURRENT_USER;
use windows::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI, SystemParametersInfoForDpi};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{Result, w};

use crate::model::{Point, Rect};
use crate::registry;

const BACK: COLORREF = COLORREF(0xF9_F9F9);
const BORDER: COLORREF = COLORREF(0xCC_CCCC);
const INK: COLORREF = COLORREF(0x1F_1F1F);
/// 文字四周留多少，DIP，连边框一起。
const PAD: [f32; 4] = [8.0, 5.0, 8.0, 6.0];
/// 文字最宽多少，再长就折行，DIP。
const WIDEST: f32 = 420.0;
/// 离鼠标的尖端多远，DIP，正好在箭头下面。
const BELOW: f32 = 20.0;

thread_local! {
	/// 正显示的文字和它的字体。
	static SHOWN: RefCell<(Vec<u16>, HFONT)> = const { RefCell::new((Vec::new(), HFONT(std::ptr::null_mut()))) };
}

pub struct Tip(HWND);

/// 提示放在鼠标下面，右边和下面放不下时往里挪、翻到鼠标上面。
fn place(cursor: Point, size: (i32, i32), below: i32, room: Rect) -> Rect {
	let left = cursor.x.min(room.right - size.0).max(room.left);
	let top = if cursor.y + below + size.1 <= room.bottom { cursor.y + below } else { (cursor.y - size.1).max(room.top) };
	Rect::new(left, top, size.0, size.1)
}

impl Tip {
	pub fn new() -> Result<Self> {
		unsafe {
			let instance = GetModuleHandleW(None)?.into();
			let class = WNDCLASSW { lpfnWndProc: Some(procedure), hInstance: instance, lpszClassName: w!("PartitaRustTip"), ..Default::default() };
			// 这个线程关掉过一次以后，类还留着。
			RegisterClassW(&class);
			let style = WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_LAYERED | WS_EX_TRANSPARENT;
			let window = CreateWindowExW(style, class.lpszClassName, w!(""), WS_POPUP, 0, 0, 0, 0, None, None, Some(instance), None)?;
			let tip = Self(window);
			SetLayeredWindowAttributes(window, COLORREF(0), 255, LWA_ALPHA)?;
			// Windows 10 上没有圆角，也换不了边框的颜色，边框自己画。
			let (corner, border) = (DWMWCP_ROUNDSMALL, BORDER);
			let _ = DwmSetWindowAttribute(window, DWMWA_WINDOW_CORNER_PREFERENCE, (&raw const corner).cast(), size_of_val(&corner) as u32);
			let _ = DwmSetWindowAttribute(window, DWMWA_BORDER_COLOR, (&raw const border).cast(), size_of_val(&border) as u32);
			Ok(tip)
		}
	}

	/// 在鼠标旁边显示这段文字，已经显示着就换掉文字，返回放在哪里。
	pub fn show(&self, text: &str, cursor: Point) -> Result<Rect> {
		unsafe {
			let monitor = MonitorFromPoint(POINT { x: cursor.x, y: cursor.y }, MONITOR_DEFAULTTONEAREST);
			let mut info = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
			GetMonitorInfoW(monitor, &mut info).ok()?;
			let (mut dpi, mut other) = (96, 96);
			let _ = GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut dpi, &mut other);
			let px = |dip: f32| (dip * dpi as f32 / 96.0).round() as i32;
			let mut metrics = NONCLIENTMETRICSW { cbSize: size_of::<NONCLIENTMETRICSW>() as u32, ..Default::default() };
			SystemParametersInfoForDpi(SPI_GETNONCLIENTMETRICS.0, metrics.cbSize, Some((&raw mut metrics).cast()), 0, dpi)?;
			let font = CreateFontIndirectW(&metrics.lfStatusFont);
			let mut letters: Vec<u16> = text.encode_utf16().collect();
			let mut area = RECT { right: px(WIDEST), ..Default::default() };
			let screen = GetDC(Some(self.0));
			let before = SelectObject(screen, font.into());
			DrawTextW(screen, &mut letters, &mut area, DT_CALCRECT | DT_WORDBREAK | DT_NOPREFIX | DT_EDITCONTROL);
			SelectObject(screen, before);
			ReleaseDC(Some(self.0), screen);
			SHOWN.with_borrow_mut(|shown| {
				let old = std::mem::replace(shown, (letters, font)).1;
				let _ = DeleteObject(old.into());
			});
			// 用户放大过鼠标指针时跟着往下让。
			let grown = registry::number(HKEY_CURRENT_USER, w!("Control Panel\\Cursors"), w!("CursorBaseSize")).map_or(1.0, |size| (size as f32 / 32.0).clamp(1.0, 8.0));
			let [left, top, right, bottom] = PAD.map(px);
			let RECT { left: l, top: t, right: r, bottom: b } = info.rcMonitor;
			let area = place(cursor, (area.right + left + right, area.bottom + top + bottom), px(BELOW * grown), Rect { left: l, top: t, right: r, bottom: b });
			SetWindowPos(self.0, Some(HWND_TOPMOST), area.left, area.top, area.width(), area.height(), SWP_NOACTIVATE | SWP_SHOWWINDOW | SWP_NOOWNERZORDER)?;
			let _ = InvalidateRect(Some(self.0), None, false);
			let _ = UpdateWindow(self.0);
			Ok(area)
		}
	}

	pub fn hide(&self) {
		let _ = unsafe { ShowWindow(self.0, SW_HIDE) };
	}

	/// 检查时存成图片。
	pub fn save(&self, path: &std::path::Path) -> Result<()> {
		let mut area = RECT::default();
		unsafe { GetClientRect(self.0, &mut area)? };
		crate::snapshot::capture(self.0, area.right, area.bottom, path)
	}

	pub fn visible(&self) -> bool {
		unsafe { IsWindowVisible(self.0) }.as_bool()
	}
}

impl Drop for Tip {
	fn drop(&mut self) {
		let _ = unsafe { DestroyWindow(self.0) };
		SHOWN.with_borrow_mut(|shown| {
			let _ = unsafe { DeleteObject(std::mem::take(&mut shown.1).into()) };
		});
	}
}

fn paint(window: HWND) {
	unsafe {
		let mut paint = PAINTSTRUCT::default();
		let canvas = BeginPaint(window, &mut paint);
		let mut area = RECT::default();
		let _ = GetClientRect(window, &mut area);
		let scale = |dip: f32| (dip * windows::Win32::UI::HiDpi::GetDpiForWindow(window) as f32 / 96.0).round() as i32;
		let (back, border) = (CreateSolidBrush(BACK), CreateSolidBrush(BORDER));
		FillRect(canvas, &area, back);
		FrameRect(canvas, &area, border);
		let _ = (DeleteObject(back.into()), DeleteObject(border.into()));
		SHOWN.with_borrow_mut(|(letters, font)| {
			let before = SelectObject(canvas, (*font).into());
			SetBkMode(canvas, TRANSPARENT);
			SetTextColor(canvas, INK);
			let [left, top, right, _] = PAD.map(scale);
			let mut inner = RECT { left: area.left + left, top: area.top + top, right: area.right - right + 1, bottom: area.bottom };
			DrawTextW(canvas, letters, &mut inner, DT_WORDBREAK | DT_NOPREFIX | DT_EDITCONTROL);
			SelectObject(canvas, before);
		});
		let _ = EndPaint(window, &paint);
	}
}

unsafe extern "system" fn procedure(window: HWND, message: u32, w: WPARAM, l: LPARAM) -> LRESULT {
	match message {
		WM_PAINT => {
			paint(window);
			LRESULT(0)
		}
		WM_MOUSEACTIVATE => LRESULT(MA_NOACTIVATE as isize),
		_ => unsafe { DefWindowProcW(window, message, w, l) },
	}
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn a_tip_stays_on_the_screen() {
		let room = Rect::new(0, 0, 1000, 800);
		let at = |x, y| place(Point { x, y }, (200, 50), 20, room);
		assert_eq!(at(100, 100), Rect::new(100, 120, 200, 50));
		assert_eq!(at(900, 100), Rect::new(800, 120, 200, 50));
		// 下面放不下就翻到鼠标上面。
		assert_eq!(at(100, 740), Rect::new(100, 690, 200, 50));
		assert_eq!(place(Point { x: -1500, y: 300 }, (200, 50), 20, Rect::new(-1920, 0, 1920, 1080)), Rect::new(-1500, 320, 200, 50));
	}
}
