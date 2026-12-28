//! 改名用的输入框：要用的时候才建的小窗口，里面是系统的编辑框，输入法和读屏软件都照常能用。

use windows::Win32::Graphics::Gdi::{
	CLEARTYPE_QUALITY, CLIP_DEFAULT_PRECIS, CreateFontW, CreateSolidBrush, DEFAULT_CHARSET, DeleteObject, FF_DONTCARE, FW_NORMAL, FillRect, GetDC, GetStockObject, GetTextMetricsW, HBRUSH, HFONT,
	OUT_DEFAULT_PRECIS, ReleaseDC, SelectObject, SetBkColor, SetTextColor, TEXTMETRICW, WHITE_BRUSH,
};
use windows::Win32::UI::Controls::{EM_GETLINECOUNT, EM_LINESCROLL, EM_SETCUEBANNER, EM_SETSEL};
use windows::Win32::UI::Input::KeyboardAndMouse::{SetActiveWindow, SetFocus, VK_A, VK_CONTROL, VK_DOWN, VK_ESCAPE, VK_RETURN, VK_TAB};

use windows::core::HSTRING;

use super::*;
use crate::skin::Face;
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
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Purpose {
	Title(usize),
	Filter(usize),
	/// 给这个图标改名。
	Name(PathBuf),
}

/// 输入框里的字怎么排。
#[derive(Clone)]
pub(super) struct Look {
	/// 字体和字号。
	pub(super) face: Face,
	/// 居中，写不下时换行，输入框跟着变高。
	pub(super) wraps: bool,
	/// 一开始选中前面几个 UTF-16 单元，空的是全部。
	pub(super) chosen: Option<usize>,
}

pub(super) struct Field {
	window: HWND,
	edit: HWND,
	font: HFONT,
	pub(super) purpose: Purpose,
	wraps: bool,
	/// 只有一行时的屏幕范围。
	area: Rect,
	/// 一行字有多高，和现在有几行。
	line: i32,
	lines: i32,
}

/// 字体的一行有多高。
fn line_height(window: HWND, font: HFONT) -> i32 {
	unsafe {
		let dc = GetDC(Some(window));
		let before = SelectObject(dc, font.into());
		let mut metrics = TEXTMETRICW::default();
		let _ = GetTextMetricsW(dc, &mut metrics);
		SelectObject(dc, before);
		ReleaseDC(Some(window), dc);
		metrics.tmHeight.max(1)
	}
}

thread_local! {
	/// 编辑框原来的窗口过程。
	static ORIGINAL: std::cell::Cell<WNDPROC> = const { std::cell::Cell::new(None) };
}

impl Field {
	/// `foreground` 为假时不去抢前台，只在本线程里拿焦点。
	fn new(area: Rect, scale: f32, content: &str, purpose: Purpose, look: Look, foreground: bool) -> Result<Self> {
		let px = |dip: f32| (dip * scale).round() as i32;
		unsafe {
			let instance = GetModuleHandleW(None)?.into();
			let class = WNDCLASSW { lpfnWndProc: Some(field_procedure), hInstance: instance, hCursor: LoadCursorW(None, IDC_IBEAM)?, lpszClassName: CLASS, ..Default::default() };
			// 第二次会因为已经注册过而失败，不用管。
			RegisterClassW(&class);
			let window = CreateWindowExW(WS_EX_TOOLWINDOW | WS_EX_TOPMOST, CLASS, None, WS_POPUP, area.left, area.top, area.width(), area.height(), None, None, Some(instance), None)?;
			let height = px(look.face.size);
			let style = WS_CHILD | WS_VISIBLE | WINDOW_STYLE(if look.wraps { ES_MULTILINE | ES_CENTER | ES_AUTOVSCROLL } else { ES_AUTOHSCROLL } as u32);
			// 换行的上下留白由外框的高度给出，左右只留一点，好多放几个字。
			let (left, inner) = if look.wraps { (px(1.0) + px(1.0), area.height() - 2) } else { (px(1.0) + px(3.0), height + px(4.0)) };
			let edit = CreateWindowExW(
				WINDOW_EX_STYLE(0), w!("EDIT"), &HSTRING::from(content), style, left, (area.height() - inner) / 2, area.width() - 2 * left, inner, Some(window), None, Some(instance), None,
			);
			let edit = edit.inspect_err(|_| _ = DestroyWindow(window))?;
			let family = HSTRING::from(&look.face.family);
			let font = CreateFontW(-height, 0, 0, 0, FW_NORMAL.0 as i32, 0, 0, 0, DEFAULT_CHARSET, OUT_DEFAULT_PRECIS, CLIP_DEFAULT_PRECIS, CLEARTYPE_QUALITY, u32::from(FF_DONTCARE.0), &family);
			SendMessageW(edit, WM_SETFONT, Some(WPARAM(font.0 as usize)), Some(LPARAM(0)));
			let original = SetWindowLongPtrW(edit, GWLP_WNDPROC, edit_procedure as *const () as isize);
			ORIGINAL.set(std::mem::transmute::<isize, WNDPROC>(original));
			if matches!(purpose, Purpose::Filter(_)) {
				// 有焦点时也显示，直到打了字。
				SendMessageW(edit, EM_SETCUEBANNER, Some(WPARAM(1)), Some(LPARAM(HSTRING::from(text::filter_placeholder()).as_ptr() as isize)));
			}
			SendMessageW(edit, EM_SETSEL, Some(WPARAM(0)), Some(LPARAM(look.chosen.map_or(-1, |n| n as isize))));
			let mut field = Self { window, edit, font, purpose, wraps: look.wraps, area, line: line_height(edit, font), lines: 1 };
			field.grow();
			let _ = ShowWindow(window, SW_SHOWNA);
			if foreground {
				let _ = SetForegroundWindow(window);
			}
			let _ = SetActiveWindow(window);
			let _ = SetFocus(Some(edit));
			Ok(field)
		}
	}

	/// 字换了行，输入框跟着变高或者变矮。
	fn grow(&mut self) {
		let lines = if self.wraps { unsafe { SendMessageW(self.edit, EM_GETLINECOUNT, None, None) }.0.max(1) as i32 } else { 1 };
		if std::mem::replace(&mut self.lines, lines) != lines {
			self.settle();
		}
	}

	/// 图标挪了地方，输入框跟着过去。
	pub(super) fn follow(&mut self, area: Rect) {
		if std::mem::replace(&mut self.area, area) != area {
			self.settle();
		}
	}

	fn settle(&self) {
		let (area, more) = (self.area, (self.lines - 1) * self.line);
		unsafe {
			let mut inner = RECT::default();
			let _ = GetWindowRect(self.edit, &mut inner);
			let (mut outer, keep) = (RECT::default(), SWP_NOZORDER | SWP_NOACTIVATE);
			let _ = GetWindowRect(self.window, &mut outer);
			let _ = SetWindowPos(self.window, None, area.left, area.top, area.width(), area.height() + more, keep);
			if self.wraps {
				let side = inner.left - outer.left;
				let _ = SetWindowPos(self.edit, None, side, 1, area.width() - 2 * side, area.height() + more - 2, keep);
				// 变高以前多出来的一行可能已经把前面的顶上去了。
				SendMessageW(self.edit, EM_LINESCROLL, None, Some(LPARAM(-self.lines as isize)));
			}
		}
	}

	/// 输入框的屏幕范围，自动测试用。
	pub(super) fn bounds(&self) -> Rect {
		Rect { bottom: self.area.bottom + (self.lines - 1) * self.line, ..self.area }
	}

	/// 选中的一段，自动测试用。
	pub(super) fn chosen(&self) -> (usize, usize) {
		let range = unsafe { SendMessageW(self.edit, windows::Win32::UI::Controls::EM_GETSEL, None, None) }.0 as usize;
		(range & 0xFFFF, range >> 16)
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
	const KEYS: [(u16, Typed); 4] = [(VK_RETURN.0, Typed::Enter), (VK_ESCAPE.0, Typed::Escape), (VK_TAB.0, Typed::Enter), (VK_DOWN.0, Typed::Down)];
	match message {
		WM_KEYDOWN => {
			let wraps = unsafe { GetWindowLongPtrW(edit, GWL_STYLE) } as i32 & ES_MULTILINE != 0;
			// 有好几行时上下键在里面走。
			if let Some(&(_, typed)) = KEYS.iter().find(|k| usize::from(k.0) == wparam.0 && !(wraps && k.0 == VK_DOWN.0)) {
				push(edit, typed);
				return LRESULT(0);
			}
			// 换行的编辑框自己不认 Ctrl+A。
			if wparam.0 == usize::from(VK_A.0) && unsafe { GetKeyState(i32::from(VK_CONTROL.0)) } < 0 {
				unsafe { SendMessageW(edit, EM_SETSEL, Some(WPARAM(0)), Some(LPARAM(-1))) };
				return LRESULT(0);
			}
		}
		// 单行的编辑框收到回车和 Esc 会响一声，换行的会真的换行。Tab、Ctrl+回车和 Ctrl+A 也不写进去。
		WM_CHAR if matches!(wparam.0, 0x01 | 0x09 | 0x0A | 0x0D | 0x1B) => return LRESULT(0),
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
			let fence = &self.painter.faces().fence;
			// 和标题一样大一号。
			let face = Face { size: (fence.size + 1.0).min(16.0), ..fence.clone() };
			self.open_field(area, self.screens[screen].metrics.scale, text, purpose, Look { face, wraps: false, chosen: None })?;
		}
		Ok(())
	}

	pub(super) fn open_field(&mut self, area: Rect, scale: f32, text: &str, purpose: Purpose, look: Look) -> Result<()> {
		self.field = Some(Field::new(area, scale, text, purpose, look, !self.isolated)?);
		Ok(())
	}

	pub(super) fn typed(&mut self, edit: HWND, typed: Typed) -> Result<()> {
		// 关掉以后还可能有迟到的消息。
		let Some(field) = self.field.as_mut().filter(|f| f.edit == edit) else {
			return Ok(());
		};
		match (typed, field.purpose.clone()) {
			(Typed::Changed, Purpose::Filter(number)) => {
				let text = field.text();
				self.sift(number, Some(text));
			}
			(Typed::Enter, Purpose::Filter(number)) => return self.open_match(number),
			(Typed::Down, Purpose::Filter(number)) => {
				self.leave_field();
				self.focus_items(number);
				self.take_focus(number);
			}
			(Typed::Escape, Purpose::Filter(number)) => {
				self.sift(number, None);
				self.take_focus(number);
			}
			(Typed::Escape, Purpose::Title(number)) => {
				self.field = None;
				self.take_focus(number);
			}
			(Typed::Enter, Purpose::Title(number)) => {
				self.leave_field();
				self.take_focus(number);
			}
			(Typed::Changed, Purpose::Name(_)) => field.grow(),
			(Typed::Enter, Purpose::Name(path)) => {
				self.focus_item(&path);
				self.leave_field();
			}
			(Typed::Escape, Purpose::Name(path)) => {
				self.field = None;
				self.focus_item(&path);
				self.finish_rename(&path, None)?;
			}
			(Typed::Lost, _) => self.leave_field(),
			(Typed::Changed | Typed::Down, Purpose::Title(_)) | (Typed::Down, Purpose::Name(_)) => {}
		}
		Ok(())
	}

	/// 输入框关了，接下来的按键归它所在的标签。
	fn take_focus(&mut self, number: usize) {
		let Some((screen, _, _)) = self.find_tab(number) else {
			return;
		};
		self.focus = Some(number);
		if !self.isolated {
			let _ = unsafe { SetForegroundWindow(self.screens[screen].input) };
		}
	}

	/// 改完名，接下来的按键还归这个图标。要在关掉输入框之前做，不然系统会把焦点交给别的程序。
	fn focus_item(&self, path: &Path) {
		if let Some(at) = self.find_item(path).filter(|_| !self.isolated) {
			let _ = unsafe { SetForegroundWindow(self.screens[at.screen].input) };
		}
	}

	/// 点了别处，输入框里写的算数。
	pub(super) fn leave_field(&mut self) {
		let Some(field) = self.field.take() else {
			return;
		};
		let (text, purpose) = (field.text(), field.purpose.clone());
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
			Purpose::Name(path) => {
				if let Err(error) = self.finish_rename(&path, Some(&text)) {
					log(format_args!("改名失败：{error}"));
				}
			}
		}
	}
}
