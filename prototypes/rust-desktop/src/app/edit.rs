//! 改名用的输入框：要用的时候才建的小窗口，里面是系统的编辑框，输入法和读屏软件都照常能用。

use windows::Win32::Graphics::Gdi::{
	CLEARTYPE_QUALITY, CLIP_DEFAULT_PRECIS, CreateFontW, CreateSolidBrush, DEFAULT_CHARSET, DeleteObject, FF_DONTCARE, FW_NORMAL, FillRect, GetStockObject, HBRUSH, HFONT, OUT_DEFAULT_PRECIS,
	SetBkColor, SetTextColor, WHITE_BRUSH,
};
use windows::Win32::UI::Controls::{EM_SETCUEBANNER, EM_SETSEL};
use windows::Win32::UI::Input::KeyboardAndMouse::{SetActiveWindow, SetFocus, VK_DOWN, VK_ESCAPE, VK_RETURN};

use windows::core::HSTRING;

use super::*;
use crate::text;

const CLASS: PCWSTR = w!("PartitaRustField");
/// 边框和文字的颜色，都是蓝绿红的次序。
const BORDER: COLORREF = COLORREF(0x00F6_823B);
const INK: COLORREF = COLORREF(0x001F_1F1F);

/// 用户在输入框里做了什么。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Typed {
	Changed,
	Enter,
	Escape,
	Down,
	/// 点了别处。
	Lost,
}

/// 输入框是给谁用的，分区按标签的编号来指。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Purpose {
	Title(usize),
	Filter(usize),
}

pub(super) struct Field {
	window: HWND,
	edit: HWND,
	font: HFONT,
	pub(super) purpose: Purpose,
}

thread_local! {
	/// 编辑框原来的窗口过程。
	static ORIGINAL: std::cell::Cell<WNDPROC> = const { std::cell::Cell::new(None) };
}

impl Field {
	/// `foreground` 为假时不去抢前台，只在本线程里拿焦点。
	fn new(area: Rect, scale: f32, content: &str, purpose: Purpose, foreground: bool) -> Result<Self> {
		let px = |dip: f32| (dip * scale).round() as i32;
		unsafe {
			let instance = GetModuleHandleW(None)?.into();
			let class = WNDCLASSW { lpfnWndProc: Some(field_procedure), hInstance: instance, hCursor: LoadCursorW(None, IDC_IBEAM)?, lpszClassName: CLASS, ..Default::default() };
			// 第二次会因为已经注册过而失败，不用管。
			RegisterClassW(&class);
			let window = CreateWindowExW(WS_EX_TOOLWINDOW | WS_EX_TOPMOST, CLASS, None, WS_POPUP, area.left, area.top, area.width(), area.height(), None, None, Some(instance), None)?;
			let height = px(13.0);
			let line = height + px(4.0);
			let style = WS_CHILD | WS_VISIBLE | WINDOW_STYLE(ES_AUTOHSCROLL as u32);
			let left = px(1.0) + px(3.0);
			let edit = CreateWindowExW(
				WINDOW_EX_STYLE(0), w!("EDIT"), &HSTRING::from(content), style, left, (area.height() - line) / 2, area.width() - 2 * left, line, Some(window), None, Some(instance), None,
			);
			let edit = edit.inspect_err(|_| _ = DestroyWindow(window))?;
			let family = w!("Microsoft YaHei UI");
			let font = CreateFontW(-height, 0, 0, 0, FW_NORMAL.0 as i32, 0, 0, 0, DEFAULT_CHARSET, OUT_DEFAULT_PRECIS, CLIP_DEFAULT_PRECIS, CLEARTYPE_QUALITY, u32::from(FF_DONTCARE.0), family);
			SendMessageW(edit, WM_SETFONT, Some(WPARAM(font.0 as usize)), Some(LPARAM(0)));
			let original = SetWindowLongPtrW(edit, GWLP_WNDPROC, edit_procedure as *const () as isize);
			ORIGINAL.set(std::mem::transmute::<isize, WNDPROC>(original));
			if matches!(purpose, Purpose::Filter(_)) {
				// 有焦点时也显示，直到打了字。
				SendMessageW(edit, EM_SETCUEBANNER, Some(WPARAM(1)), Some(LPARAM(HSTRING::from(text::filter_placeholder()).as_ptr() as isize)));
			}
			SendMessageW(edit, EM_SETSEL, Some(WPARAM(0)), Some(LPARAM(-1)));
			let _ = ShowWindow(window, SW_SHOWNA);
			if foreground {
				let _ = SetForegroundWindow(window);
			}
			let _ = SetActiveWindow(window);
			let _ = SetFocus(Some(edit));
			Ok(Self { window, edit, font, purpose })
		}
	}

	pub(super) fn text(&self) -> String {
		let mut text = vec![0u16; unsafe { GetWindowTextLengthW(self.edit) } as usize + 1];
		let length = unsafe { GetWindowTextW(self.edit, &mut text) };
		String::from_utf16_lossy(&text[..length as usize])
	}

	/// 编辑框的窗口，自动测试往里打字用。
	pub(super) const fn edit(&self) -> HWND {
		self.edit
	}
}

impl std::ops::Drop for Field {
	fn drop(&mut self) {
		unsafe {
			let _ = DestroyWindow(self.window);
			let _ = DeleteObject(self.font.into());
		}
	}
}

unsafe extern "system" fn field_procedure(window: HWND, message: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
	let dc = || HDC(wparam.0 as *mut _);
	match message {
		// 一圈一像素的蓝边，里面是白的。
		WM_ERASEBKGND => unsafe {
			let mut area = RECT::default();
			let _ = GetClientRect(window, &mut area);
			let border = CreateSolidBrush(BORDER);
			FillRect(dc(), &area, border);
			let _ = DeleteObject(border.into());
			let inner = RECT { left: area.left + 1, top: area.top + 1, right: area.right - 1, bottom: area.bottom - 1 };
			FillRect(dc(), &inner, HBRUSH(GetStockObject(WHITE_BRUSH).0));
			LRESULT(1)
		},
		WM_CTLCOLOREDIT => unsafe {
			SetTextColor(dc(), INK);
			SetBkColor(dc(), COLORREF(0x00FF_FFFF));
			LRESULT(GetStockObject(WHITE_BRUSH).0 as isize)
		},
		WM_COMMAND if (wparam.0 >> 16) as u32 & 0xFFFF == EN_CHANGE => {
			push(HWND(lparam.0 as *mut _), Typed::Changed);
			LRESULT(0)
		}
		_ => unsafe { DefWindowProcW(window, message, wparam, lparam) },
	}
}

unsafe extern "system" fn edit_procedure(edit: HWND, message: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
	const KEYS: [(u16, Typed); 3] = [(VK_RETURN.0, Typed::Enter), (VK_ESCAPE.0, Typed::Escape), (VK_DOWN.0, Typed::Down)];
	match message {
		WM_KEYDOWN => {
			if let Some(&(_, typed)) = KEYS.iter().find(|k| usize::from(k.0) == wparam.0) {
				push(edit, typed);
				return LRESULT(0);
			}
		}
		// 单行的编辑框收到回车和 Esc 会响一声。
		WM_CHAR if matches!(wparam.0, 0x0D | 0x1B) => return LRESULT(0),
		WM_KILLFOCUS => push(edit, Typed::Lost),
		_ => {}
	}
	unsafe { CallWindowProcW(ORIGINAL.get(), edit, message, wparam, lparam) }
}

fn push(edit: HWND, typed: Typed) {
	EVENTS.with_borrow_mut(|events| events.push_back(Event::Field(edit, typed)));
}

impl App {
	/// 输入框放在标题的位置。竖放的标题栏太窄，横着放在它旁边。
	fn field_area(&self, screen: usize, fence: usize) -> Rect {
		let s = &self.screens[screen];
		let (f, frame, px) = (&s.fences[fence], s.frame(fence), |dip: f32| (dip * s.metrics.scale).round() as i32);
		let whole = f.whole();
		let bar = frame.bar_inner().offset(whole.left, whole.top);
		if !frame.vertical() {
			return frame.field(self.painter.lead(&frame, f.tab(), f.locked, f.tabs.len())).offset(whole.left, whole.top);
		}
		let (width, height) = (px(200.0), px(22.0));
		let left = if frame.style.edge == crate::settings::RollEdge::Left { bar.right } else { bar.left - width };
		crate::placement::pull_inside(Rect::new(left, bar.top, width, height), s.work)
	}

	pub(super) fn edit_title(&mut self, number: usize) -> Result<()> {
		let title = self.settings_of(number).map(|s| s.title.clone());
		title.map_or(Ok(()), |title| self.edit(number, Purpose::Title(number), &title))
	}

	/// 在一个标签的标题上打开输入框，里面先写好 `text`。
	pub(super) fn edit(&mut self, number: usize, purpose: Purpose, text: &str) -> Result<()> {
		self.leave_field();
		if let Some((screen, fence, tab)) = self.find_tab(number) {
			self.switch_tab(screen, fence, tab);
			let area = self.field_area(screen, fence);
			self.field = Some(Field::new(area, self.screens[screen].metrics.scale, text, purpose, !self.isolated)?);
		}
		Ok(())
	}

	pub(super) fn typed(&mut self, edit: HWND, typed: Typed) -> Result<()> {
		// 关掉以后还可能有迟到的消息。
		let Some(field) = self.field.as_ref().filter(|f| f.edit == edit) else {
			return Ok(());
		};
		match (typed, field.purpose) {
			(Typed::Changed, Purpose::Filter(number)) => {
				let text = field.text();
				self.sift(number, Some(text));
			}
			(Typed::Enter, Purpose::Filter(number)) => return self.open_match(number),
			(Typed::Down, Purpose::Filter(number)) => self.focus_items(number),
			(Typed::Escape, Purpose::Filter(number)) => self.sift(number, None),
			(Typed::Escape, Purpose::Title(_)) => self.field = None,
			(Typed::Enter | Typed::Lost, _) => self.leave_field(),
			(Typed::Changed | Typed::Down, Purpose::Title(_)) => {}
		}
		Ok(())
	}

	/// 点了别处，输入框里写的算数。
	pub(super) fn leave_field(&mut self) {
		let Some(field) = self.field.take() else {
			return;
		};
		let (text, purpose) = (field.text(), field.purpose);
		drop(field);
		match purpose {
			// 没写东西就收起，写了的由画面接着显示，继续按它筛选。
			Purpose::Filter(number) if text.is_empty() => self.sift(number, None),
			Purpose::Filter(_) => {}
			Purpose::Title(number) => {
				let title = text.trim();
				if !title.is_empty() && self.settings_of(number).is_some_and(|s| s.title != title) {
					self.change_settings(number, false, |own| title.clone_into(&mut own.title));
					self.restyle();
				}
			}
		}
	}
}
