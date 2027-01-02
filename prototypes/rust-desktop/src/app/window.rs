//! 显示器和窗口：创建、保持在桌面正上方、把窗口消息排进队列。

use std::os::windows::ffi::OsStrExt;

use windows::Win32::Foundation::GlobalFree;
use windows::Win32::System::DataExchange::{CloseClipboard, EmptyClipboard, OpenClipboard, SetClipboardData};
use windows::Win32::System::Memory::{GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalUnlock};
use windows::core::HSTRING;

use super::edit::Typed;
use super::*;
use crate::desktop::host::is_desktop;
use crate::reader;

/// 鼠标离开窗口。常量在 `Win32_UI_Controls` 里，为它一个不值得多开一项。
pub(super) const WM_MOUSELEAVE: u32 = 0x02A3;

#[derive(Clone)]
pub(super) enum Event {
	Move(HWND, Point),
	Leave(HWND),
	/// 系统里影响外观的设置变了。
	Ambience,
	Down(HWND, Point, MODIFIERKEYS_FLAGS),
	Wheel(HWND, Point, i32),
	Up(Point),
	ContextDown(HWND, Point),
	/// 右键松开，最后一项是有没有按住 Shift。
	Context(HWND, Point, bool),
	DoubleClick(HWND, Point),
	/// 松开了鼠标侧面的后退键。
	Back(HWND, Point),
	Lost,
	/// 本程序的窗口有焦点时按下的键。
	Key(u16),
	/// 输入框里的操作，前一项是哪个编辑框。
	Field(HWND, Typed),
	/// 显示器增减、改了分辨率或缩放比例，或者工作区变了。
	Displays,
	/// 换了桌面壁纸。
	Wallpaper,
	/// 剪贴板的内容变了。
	Clipboard,
	/// 命令行、托盘或者别的实例要求的事。
	Order(Order),
	Task(crate::single::Task),
	/// 在托盘图标上点了右键。
	TrayMenu(Point),
	NoticeClicked,
	/// 按下了编号是这个的全局快捷键。
	Hotkey(i32),
	/// 屏幕阅读器要窗口做一件事。
	Asked(HWND, reader::Ask),
	/// 点了速览的遮罩，或者在不弹搜索框的速览里按了 Alt+F4。
	PeekOver,
	/// 搜索框里的事。
	Searched(super::search_box::Told),
	/// 锁屏、注销或者断开了远程桌面。
	Interrupted,
	/// 资源管理器重新建了任务栏。
	Taskbar,
	Quit,
}

thread_local! {
	/// 窗口过程可能在本程序调用系统接口的半途被重入，所以只排队，回到消息循环再处理。
	pub(super) static EVENTS: RefCell<VecDeque<Event>> = const { RefCell::new(VecDeque::new()) };
}

thread_local! {
	/// 鼠标在分区的边上时换成调整大小的光标。
	pub(super) static CURSOR: std::cell::Cell<PCWSTR> = const { std::cell::Cell::new(IDC_ARROW) };
}

/// 把路径当成文字放进剪贴板。
pub(super) fn copy_text(text: &Path) -> Result<()> {
	const UNICODE_TEXT: u32 = 13;
	let wide: Vec<u16> = text.as_os_str().encode_wide().chain([0]).collect();
	unsafe {
		OpenClipboard(None)?;
		let put = || -> Result<()> {
			EmptyClipboard()?;
			let memory = GlobalAlloc(GMEM_MOVEABLE, wide.len() * 2)?;
			std::ptr::copy_nonoverlapping(wide.as_ptr(), GlobalLock(memory).cast(), wide.len());
			let _ = GlobalUnlock(memory);
			// 放进去以后归系统所有。
			SetClipboardData(UNICODE_TEXT, Some(HANDLE(memory.0))).inspect_err(|_| _ = GlobalFree(Some(memory))).map(|_| ())
		};
		let done = put();
		let _ = CloseClipboard();
		done
	}
}

/// 自动测试发出的鼠标移动还没处理。
pub(super) static MOVE_PENDING: AtomicBool = AtomicBool::new(false);

pub(super) fn monitors() -> Result<Vec<Monitor>> {
	unsafe extern "system" fn collect(monitor: HMONITOR, _: HDC, _: *mut RECT, state: LPARAM) -> BOOL {
		let list = unsafe { &mut *(state.0 as *mut Vec<Monitor>) };
		let mut info = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
		let (mut dpi, mut dpi_y) = (96, 96);
		unsafe {
			if GetMonitorInfoW(monitor, &mut info).as_bool() {
				let _ = GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut dpi, &mut dpi_y);
				let entry = Monitor { area: rect(info.rcMonitor), work: rect(info.rcWork), scale: dpi as f32 / 96.0 };
				// 主显示器排在最前面。
				if info.dwFlags & MONITORINFOF_PRIMARY != 0 {
					list.insert(0, entry);
				} else {
					list.push(entry);
				}
			}
		}
		true.into()
	}
	let mut list: Vec<Monitor> = Vec::new();
	unsafe { EnumDisplayMonitors(None, None, Some(collect), LPARAM(&raw mut list as isize)).ok()? };
	if list.is_empty() {
		return Err(Error::from_thread());
	}
	for m in &list {
		log(format_args!("显示器 {}×{}，工作区高 {}，缩放 {:.0}%", m.area.width(), m.area.height(), m.work.height(), m.scale * 100.0));
	}
	Ok(list)
}

pub(super) const fn rect(r: RECT) -> Rect {
	Rect { left: r.left, top: r.top, right: r.right, bottom: r.bottom }
}

pub(super) fn halves(monitor: &Monitor) -> [Monitor; 2] {
	let middle = monitor.area.left + monitor.area.width() / 2;
	[(monitor.area.left, middle), (middle, monitor.area.right)].map(|(left, right)| Monitor {
		area: Rect { left, right, ..monitor.area },
		work: Rect { left, right, ..monitor.work },
		scale: monitor.scale,
	})
}

pub(super) fn register_classes() -> Result<()> {
	unsafe {
		let instance = GetModuleHandleW(None)?.into();
		let cursor = LoadCursorW(None, IDC_ARROW)?;
		for (name, procedure, style) in [
			(w!("PartitaRustCanvas"), canvas_procedure as WindowProcedure, WNDCLASS_STYLES(0)),
			(w!("PartitaRustInput"), input_procedure as WindowProcedure, CS_DBLCLKS),
		] {
			let class = WNDCLASSW { style, lpfnWndProc: Some(procedure), hInstance: instance, hCursor: cursor, lpszClassName: name, ..Default::default() };
			if RegisterClassW(&class) == 0 {
				return Err(Error::from_thread());
			}
		}
	}
	Ok(())
}

pub(super) type WindowProcedure = unsafe extern "system" fn(HWND, u32, WPARAM, LPARAM) -> LRESULT;

/// 画面和鼠标分在两个窗口里：窗口区域会连同画面一起裁掉，合在一起时外投影要么显示不出来，要么挡住桌面的点击。
///
/// 两个都不能激活，键盘归 [`focus`]：建的时候和显示器一样大，当了前台会被当成全屏的程序。
pub(super) fn create_windows(area: Rect, topmost: bool) -> Result<(HWND, HWND)> {
	let base = WS_EX_NOREDIRECTIONBITMAP | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | if topmost { WS_EX_TOPMOST } else { WINDOW_EX_STYLE(0) };
	unsafe {
		let instance = GetModuleHandleW(None)?.into();
		let create = |style, class| CreateWindowExW(style, class, &HSTRING::from(text::product()), WS_POPUP, area.left, area.top, area.width(), area.height(), None, None, Some(instance), None);
		let canvas = create(base | WS_EX_LAYERED | WS_EX_TRANSPARENT, w!("PartitaRustCanvas"))?;
		SetLayeredWindowAttributes(canvas, COLORREF(0), 255, LWA_ALPHA)?;
		let input = create(base, w!("PartitaRustInput"))?;
		for window in [canvas, input] {
			layers::enroll(window, topmost);
		}
		Ok((canvas, input))
	}
}

/// 散放图标的窗口，只有画面，垫在这个显示器的其他窗口下面。
pub(super) fn create_ground(area: Rect) -> Result<HWND> {
	let style = WS_EX_NOREDIRECTIONBITMAP | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_LAYERED | WS_EX_TRANSPARENT;
	unsafe {
		let instance = GetModuleHandleW(None)?.into();
		let window = CreateWindowExW(style, w!("PartitaRustCanvas"), &HSTRING::from(text::product()), WS_POPUP, area.left, area.top, area.width(), area.height(), None, None, Some(instance), None)?;
		SetLayeredWindowAttributes(window, COLORREF(0), 255, LWA_ALPHA)?;
		layers::enroll_ground(window);
		Ok(window)
	}
}

unsafe extern "system" fn canvas_procedure(window: HWND, message: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
	unsafe { common(window, message, wparam, lparam) }
}

unsafe extern "system" fn input_procedure(window: HWND, message: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
	let push = |event| EVENTS.with_borrow_mut(|events| events.push_back(event));
	let raw = POINT { x: i32::from(lparam.0 as i16), y: i32::from((lparam.0 >> 16) as i16) };
	let point = || {
		let mut p = raw;
		let _ = unsafe { windows::Win32::Graphics::Gdi::ClientToScreen(window, &mut p) };
		Point { x: p.x, y: p.y }
	};
	if let Some(answer) = focus::answer_reader(window, message, wparam, lparam) {
		return answer;
	}
	match message {
		WM_MOUSEMOVE => EVENTS.with_borrow_mut(|events| {
			// 只留最新的位置，免得积压。
			events.pop_back_if(|last| matches!(last, Event::Move(..)));
			events.push_back(Event::Move(window, point()));
		}),
		WM_MOUSELEAVE => push(Event::Leave(window)),
		// 滚轮带的是屏幕坐标，不用换算。
		WM_MOUSEWHEEL => push(Event::Wheel(window, Point { x: raw.x, y: raw.y }, i32::from((wparam.0 >> 16) as i16))),
		WM_LBUTTONDOWN => push(Event::Down(window, point(), MODIFIERKEYS_FLAGS(wparam.0 as u32))),
		WM_LBUTTONDBLCLK => push(Event::DoubleClick(window, point())),
		WM_LBUTTONUP => push(Event::Up(point())),
		WM_RBUTTONDOWN => push(Event::ContextDown(window, point())),
		WM_RBUTTONUP => push(Event::Context(window, point(), wparam.0 & MK_SHIFT.0 as usize != 0)),
		WM_XBUTTONUP if (wparam.0 >> 16) as u16 == XBUTTON1 => push(Event::Back(window, point())),
		WM_CAPTURECHANGED => push(Event::Lost),
		WM_CLIPBOARDUPDATE => push(Event::Clipboard),
		transfer::TICKED => transfer::tick(),
		WM_TIMER if wparam.0 == transfer::TICK => transfer::timed(),
		WM_SETCURSOR if CURSOR.get() != IDC_ARROW => {
			if let Ok(cursor) = unsafe { LoadCursorW(None, CURSOR.get()) } {
				unsafe { SetCursor(Some(cursor)) };
			}
			return LRESULT(1);
		}
		// 点了就让小窗口拿到焦点，才收得到按键。
		WM_MOUSEACTIVATE => return focus::activate(window),
		_ => return unsafe { common(window, message, wparam, lparam) },
	}
	LRESULT(0)
}

unsafe fn common(window: HWND, message: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
	match message {
		WM_WINDOWPOSCHANGING => {
			layers::keep_in_place(window, unsafe { &mut *(lparam.0 as *mut WINDOWPOS) });
			LRESULT(0)
		}
		WM_DISPLAYCHANGE | WM_DPICHANGED | WM_SETTINGCHANGE | WM_SYSCOLORCHANGE | WM_THEMECHANGED => {
			let event = match SYSTEM_PARAMETERS_INFO_ACTION(wparam.0 as u32) {
				_ if message == WM_SYSCOLORCHANGE || message == WM_THEMECHANGED => Some(Event::Ambience),
				_ if message != WM_SETTINGCHANGE => Some(Event::Displays),
				SPI_SETWORKAREA => Some(Event::Displays),
				SPI_SETDESKWALLPAPER => Some(Event::Wallpaper),
				SPI_SETHIGHCONTRAST | SPI_SETCLIENTAREAANIMATION | SPI_SETNONCLIENTMETRICS => Some(Event::Ambience),
				_ => None,
			};
			if let Some(event) = event {
				EVENTS.with_borrow_mut(|events| events.push_back(event));
				// 这种消息是直接送来的，可能赶在主循环去等待之前到，不叫醒就要等到下一次有别的事。
				let _ = unsafe { PostMessageW(Some(window), WM_NULL, WPARAM(0), LPARAM(0)) };
			}
			// 缩放变化时系统会给出新的窗口范围，不用它的，自己重新摆。
			LRESULT(0)
		}
		WM_CLOSE => {
			EVENTS.with_borrow_mut(|events| events.push_back(Event::Quit));
			LRESULT(0)
		}
		_ => unsafe { DefWindowProcW(window, message, wparam, lparam) },
	}
}

/// 这个位置露着的是不是桌面。只查窗口，不发消息。
pub(super) fn over_desktop(point: Point) -> bool {
	is_desktop(unsafe { WindowFromPoint(POINT { x: point.x, y: point.y }) })
}

/// 盖在本程序上面的不透明窗口的范围。拿不准能不能透出下面的都不算，宁可多画。
pub(super) fn windows_above(own: &[HWND]) -> Vec<Rect> {
	struct Search<'a> {
		own: &'a [HWND],
		found: Vec<Rect>,
	}
	unsafe extern "system" fn visit(window: HWND, state: LPARAM) -> BOOL {
		let search = unsafe { &mut *(state.0 as *mut Search) };
		// 从上往下找，到本程序为止。
		if search.own.contains(&window) {
			return false.into();
		}
		unsafe {
			let read = |what: DWMWINDOWATTRIBUTE, value: *mut core::ffi::c_void, size: usize| DwmGetWindowAttribute(window, what, value, size as u32).is_ok();
			let see_through = WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_NOREDIRECTIONBITMAP;
			if !IsWindowVisible(window).as_bool() || IsIconic(window).as_bool() || GetWindowLongPtrW(window, GWL_EXSTYLE) as u32 & see_through.0 != 0 {
				return true.into();
			}
			let (mut cloaked, mut bounds) = (0u32, RECT::default());
			read(DWMWA_CLOAKED, (&raw mut cloaked).cast(), size_of_val(&cloaked));
			if cloaked != 0 || GetWindowRgnBox(window, &mut bounds) != RGN_ERROR {
				return true.into();
			}
			if read(DWMWA_EXTENDED_FRAME_BOUNDS, (&raw mut bounds).cast(), size_of_val(&bounds)) || GetWindowRect(window, &mut bounds).is_ok() {
				search.found.push(rect(bounds));
			}
		}
		true.into()
	}
	let mut search = Search { own, found: Vec::new() };
	// 找到本程序时提前结束，系统会当成失败返回，不用管。
	let _ = unsafe { EnumWindows(Some(visit), LPARAM(&raw mut search as isize)) };
	search.found
}
