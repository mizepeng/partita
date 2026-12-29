//! 速览：按快捷键把分区和桌面图标临时放到所有窗口上面，下面垫一层半透明的遮罩，同时弹出搜索框。
//! 规则与 WPF 版 `FenceManager.StartPeek`、`FenceManager.PeekRaise` 和 `PeekBackdrop` 一致。
//!
//! 只换窗口的层级，不改任何窗口的主人。

use std::hash::{DefaultHasher, Hash, Hasher};

use windows::Win32::Graphics::Gdi::{BLACK_BRUSH, GetMonitorInfoW as monitor_info, GetStockObject, HBRUSH, MONITOR_DEFAULTTONEAREST, MonitorFromPoint};
use windows::Win32::UI::Input::KeyboardAndMouse::VK_ESCAPE;
use windows::core::Interface;

use super::search_box::{Candidate, EDGE, SearchBox, Told, WIDTH, distinct};
use super::file_search::Quest;
use super::*;
use crate::hotkey::Hotkey;
use crate::launch::Opening;
use crate::privacy::Mask;
use crate::search::Subject;
use crate::text::same;
use crate::ui::window::{Options as WindowOptions, Popup, Shared, Window, open};

/// 速览和退出速览的快捷键。
pub(super) const PEEK_KEY: i32 = 2;
pub(super) const ESCAPE_KEY: i32 = 3;

/// 遮罩有多不透明，后面的程序看得出来，但明显暗下去。
const SHADE: u8 = 96;

/// 鼠标移开分区这么久，搜索框才回到上面。相邻的分区之间有缝，马上换会闪。
const LEAVE: f64 = 0.15;

/// 鼠标挪动这么多像素才算真的动了。搜索框弹出来时鼠标往往就在某个分区上，层级一变系统会补发一次移动。
const STILL: i32 = 4;

/// 遮罩窗口。扔掉就关上。
struct Backdrop(HWND);

impl Backdrop {
	fn new() -> Result<Self> {
		unsafe {
			let instance = GetModuleHandleW(None)?.into();
			let class = WNDCLASSW {
				lpfnWndProc: Some(procedure),
				hInstance: instance,
				hCursor: LoadCursorW(None, IDC_ARROW)?,
				hbrBackground: HBRUSH(GetStockObject(BLACK_BRUSH).0),
				lpszClassName: w!("PartitaRustShade"),
				..Default::default()
			};
			// 第二次速览时已经登记过了。
			RegisterClassW(&class);
			let style = WS_EX_LAYERED | WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW | WS_EX_TOPMOST;
			let [x, y, width, height] = [SM_XVIRTUALSCREEN, SM_YVIRTUALSCREEN, SM_CXVIRTUALSCREEN, SM_CYVIRTUALSCREEN].map(|m| GetSystemMetrics(m));
			let shade = Self(CreateWindowExW(style, class.lpszClassName, None, WS_POPUP, x, y, width, height, None, None, Some(instance), None)?);
			SetLayeredWindowAttributes(shade.0, COLORREF(0), SHADE, LWA_ALPHA)?;
			SetWindowPos(shade.0, Some(HWND_TOPMOST), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_SHOWWINDOW | SWP_NOACTIVATE)?;
			Ok(shade)
		}
	}
}

impl std::ops::Drop for Backdrop {
	fn drop(&mut self) {
		let _ = unsafe { DestroyWindow(self.0) };
	}
}

unsafe extern "system" fn procedure(window: HWND, message: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
	match message {
		// 点它的时候不抢焦点。
		WM_MOUSEACTIVATE => LRESULT(MA_NOACTIVATE as isize),
		// 它在前台时按 Alt+F4，也当作退出速览。
		WM_LBUTTONDOWN | WM_RBUTTONDOWN | WM_MBUTTONDOWN | WM_CLOSE => {
			EVENTS.with_borrow_mut(|events| events.push_back(Event::PeekOver));
			LRESULT(0)
		}
		_ => unsafe { DefWindowProcW(window, message, wparam, lparam) },
	}
}

/// 搜索框里看得出来的都算进去，一样就不用换。
fn digest(candidates: &[Candidate]) -> u64 {
	let mut hash = DefaultHasher::new();
	for c in candidates {
		(&c.subject.key, &c.subject.name, &c.place, c.locked, c.mask).hash(&mut hash);
		c.icon.as_ref().map(|(sheet, from)| (sheet.as_raw() as usize, [from.left, from.top, from.right].map(f32::to_bits))).hash(&mut hash);
	}
	hash.finish()
}

/// 正在速览。
pub(super) struct Peek {
	/// 进来以前的前台窗口，退出时还给它。
	before: HWND,
	shade: Option<Backdrop>,
	pub(super) finder: Option<Window<SearchBox>>,
	/// 开着文件搜索时才有。
	pub(super) quest: Option<Quest>,
	/// 盖在搜索框上面的分区，其中一个标签的编号。
	over: Option<usize>,
	/// 搜索框弹出来或者打字的时候，鼠标停在哪里。
	still: Point,
	/// 鼠标离开那个分区以后，什么时候把搜索框放回上面。
	leave: Option<f64>,
	/// 正从里面往外拖图标。
	pub(super) dragging: bool,
	/// 搜索框里的图标是收到多少条后台结果时的，内容的摘要是什么。
	seen: usize,
	digest: u64,
}

impl Peek {
	/// 自动检查：遮罩窗口。
	pub(super) fn shade(&self) -> Option<HWND> {
		self.shade.as_ref().map(|s| s.0)
	}
}

impl App {
	/// 按设置换速览的快捷键。`report` 是被占用时要不要弹通知。
	pub(super) fn apply_peek_hotkey(&mut self, report: bool) {
		let (Some(desk), Some(tray)) = (&self.desk, &self.tray) else {
			return;
		};
		let wanted = if self.recording { None } else { Hotkey::parse(&desk.settings.peek_hotkey) };
		let result = tray.set_hotkey(PEEK_KEY, wanted);
		self.peek_taken = result.is_err();
		if let (Err(error), Some(hotkey)) = (result, wanted) {
			log(format_args!("速览快捷键 {hotkey} 注册失败，可能已被其他程序占用：{error}"));
			if report {
				self.notify(&text::hotkey_taken(&hotkey.to_string()), text::peek_hotkey_not_active().to_owned(), None);
			}
		}
	}

	/// 按了速览的快捷键，再按一次是退出。
	pub(super) fn toggle_peek(&mut self) {
		if self.peeking.is_some() { self.end_peek(true) } else { self.start_peek() }
	}

	fn start_peek(&mut self) {
		if self.peeking.is_some() || !self.waiting.is_empty() || !self.desk.as_ref().is_some_and(Desk::settled) || self.drag.is_some() || self.dragging_out {
			return;
		}
		let started = now();
		self.leave_field();
		self.close_menus();
		self.release_raise();
		let before = unsafe { GetForegroundWindow() };
		let shade = Backdrop::new().inspect_err(|error| log(format_args!("显示速览的遮罩失败，只能用 Esc 或快捷键退出：{error}"))).ok();
		let search = self.desk.as_ref().is_some_and(|d| d.settings.peek_show_search);
		if !search && let Some(shade) = &shade {
			// 没有搜索框时由遮罩接过前台，键盘输入才不会落到被盖住的程序里。激活会把它提到最上面，要在分区之前。
			let _ = unsafe { SetForegroundWindow(shade.0) };
		}
		self.peeking = Some(Peek { before, shade, finder: None, quest: None, over: None, still: pointer::Hand::Real.at(0.0), leave: None, dragging: false, seen: self.received, digest: 0 });
		self.reveal_all(true);
		layers::lift_all(&self.screens);
		if let Some(Err(error)) = self.tray.as_ref().map(|t| t.set_hotkey(ESCAPE_KEY, Some(Hotkey { key: VK_ESCAPE.0, ..Default::default() }))) {
			log(format_args!("速览时注册 Esc 失败，只能点空白处或再按一次快捷键退出：{error}"));
		}
		if search && let Err(error) = self.open_finder() {
			log(format_args!("打不开搜索框：{error}"));
		}
		let count: usize = self.screens.iter().map(|s| s.fences.len()).sum();
		log(format_args!("进入速览：{count} 个分区{}，用了 {:.0} 毫秒", if search { "" } else { "，不弹搜索框" }, (now() - started) * 1000.0));
	}

	/// 隐藏的标题栏和藏着的分区在速览时都露出来。
	fn reveal_all(&mut self, on: bool) {
		if let Some(desk) = &mut self.desk {
			desk.theme.revealed = on;
		}
		self.restyle();
	}

	/// 退出速览。`back` 是把前台还给进来以前的窗口，打开了东西时不还，让打开的程序在前面。
	pub(super) fn end_peek(&mut self, back: bool) {
		let Some(mut peek) = self.peeking.take() else {
			return;
		};
		if let Some(tray) = &self.tray {
			let _ = tray.set_hotkey(ESCAPE_KEY, None);
		}
		// 还拿着前台的时候才有权换前台，所以先换，再关窗口。
		if back && !peek.before.is_invalid() && unsafe { IsWindow(Some(peek.before)) }.as_bool() {
			let _ = unsafe { SetForegroundWindow(peek.before) };
		}
		peek.finder = None;
		peek.shade = None;
		self.reveal_all(false);
		layers::unlift();
		self.keep_layers();
		for screen in 0..self.screens.len() {
			for fence in 0..self.screens[screen].fences.len() {
				if self.screens[screen].fences[fence].lifted {
					self.sync_lift(screen, fence);
				}
			}
		}
		self.update_hover();
		log(if back { "退出速览" } else { "打开了东西，退出速览" });
	}

	/// 可以搜的图标：各个桌面分区里的，和散放在桌面上的。映射分区显示的是文件夹的内容，不算。
	fn candidates(&self) -> Vec<Candidate> {
		let Some(desk) = &self.desk else {
			return Vec::new();
		};
		let candidate = |item: &Item, (place, mask): (&str, Mask), locked: bool, size: i32| {
			let key = item.path.as_ref()?.to_string_lossy().into_owned();
			let file = if item.file { item.path.as_ref()?.file_name()?.to_string_lossy().into_owned() } else { String::new() };
			let score = desk.usage.score(&key);
			let icon = item.icon.and_then(|i| self.painter.icon(size, i));
			let tint = item.icon.filter(|_| mask.icons).map(|i| self.painter.icon_tint(size, i)).unwrap_or_default();
			Some(Candidate { subject: Subject { name: item.name.clone(), file, key, folder: item.folder, score }, place: place.to_owned(), locked, icon, mask, tint })
		};
		let mut found = Vec::new();
		for own in desk.settings.fences.iter().filter(|f| !f.is_portal && (!f.password_locked || desk.settings.peek_search_locked_zones)) {
			let place = text::search_source_fence(&own.title);
			let place = (place.as_str(), Self::mask_of(&desk.settings, Some(own), desk.theme.active));
			for (screen, tab) in self.screens.iter().flat_map(|s| s.fences.iter().flat_map(move |f| f.tabs.iter().map(move |t| (s, t)))).filter(|(_, t)| t.group.id == own.id) {
				let size = Frame { size: (0, 0), style: tab.style, metrics: screen.metrics }.icon();
				found.extend(tab.all().filter_map(|item| candidate(item, place, own.password_locked, size)));
			}
		}
		let desktop = (text::search_source_desktop(), Self::mask_of(&desk.settings, None, desk.theme.active));
		for screen in &self.screens {
			let size = screen.loose.icon_size();
			found.extend(screen.loose.icons().iter().filter_map(|l| candidate(&l.item, desktop, false, size)));
		}
		distinct(found)
	}

	/// 弹出搜索框，在鼠标所在显示器的上方。
	fn open_finder(&mut self) -> Result<()> {
		// 上一个搜索框关掉时说的「离开了」可能还排在后面，不能算到新的这个头上。
		EVENTS.with_borrow_mut(|events| events.retain(|e| !matches!(e, Event::Searched(_))));
		let point = pointer::Hand::Real.at(0.0);
		let (work, scale) = unsafe {
			let monitor = MonitorFromPoint(POINT { x: point.x, y: point.y }, MONITOR_DEFAULTTONEAREST);
			let mut info = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
			monitor_info(monitor, &mut info).ok()?;
			let (mut dpi, mut other) = (96, 96);
			let _ = GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut dpi, &mut other);
			(rect(info.rcWork), dpi as f32 / 96.0)
		};
		let width = ((WIDTH * scale).round() as i32).min(work.width());
		let area = Rect::new(work.left + (work.width() - width) / 2, work.top, width, work.height());
		let popup = Popup { area, scale, top: (work.height() / 5) as f32 / scale, edge: EDGE };
		let room = (work.height() as f32 / scale - 150.0).max(90.0);
		let shared = Shared { device: self.gpu.device.clone(), composition: self.gpu.composition.clone(), drawing: self.painter.device()? };
		let candidates = self.candidates();
		let digest = digest(&candidates);
		let finder = open(SearchBox::new(candidates, room), WindowOptions { popup: Some(popup), ..Default::default() }, Some(shared))?;
		finder.show();
		finder.change(|_| crate::ui::window::focus_on(search_box::QUERY));
		if let Some(peek) = &mut self.peeking {
			(peek.finder, peek.still, peek.digest) = (Some(finder), point, digest);
		}
		self.renew_quest();
		Ok(())
	}

	/// 收起搜索框，仍在速览。
	fn close_finder(&mut self) {
		self.raise_finder();
		if let Some(peek) = &mut self.peeking {
			(peek.finder, peek.quest) = (None, None);
		}
	}

	/// 哪些图标可以搜变了，搜索框里的内容跟着变。
	pub(super) fn refresh_finder(&mut self) {
		if !self.peeking.as_ref().is_some_and(|p| p.finder.is_some()) {
			return;
		}
		let fresh = self.candidates();
		let Some(peek) = &mut self.peeking else {
			return;
		};
		let now = digest(&fresh);
		peek.seen = self.received;
		if std::mem::replace(&mut peek.digest, now) != now
			&& let Some(finder) = &peek.finder
		{
			finder.change(|b| b.replace(fresh));
			self.seek();
		}
	}

	/// 搜索框说了一件事。
	pub(super) fn searched(&mut self, told: Told) {
		let Some(finder) = self.peeking.as_ref().and_then(|p| p.finder.as_ref()) else {
			return;
		};
		match told {
			Told::Open(key) => {
				// 搜索框里是弹出来时的样子，打开以前再看一次还在不在、能不能搜。
				match self.candidates().into_iter().find(|c| same(&c.subject.key, &key)) {
					Some(found) => {
						let s = found.subject;
						if let Some(desk) = &mut self.desk {
							desk.usage.add(&s.key);
						}
						let disk = self.disk(Path::new(&s.key)).cloned();
						self.hand_over_to_explorer(vec![Opening { disk, ..Opening::new(s.name, s.key.into(), s.folder && !s.file.is_empty()) }]);
					}
					None => self.end_peek(true),
				}
			}
			Told::File { path, locate } => self.open_found(path, locate),
			Told::Typed => self.seek(),
			Told::Used => self.raise_finder(),
			Told::Closed => {
				log("速览：在搜索框里按了 Esc");
				self.close_finder();
			}
			// 点分区时系统还在切换前台，等切完再看是不是真的离开了。
			Told::Left => {
				if unsafe { GetForegroundWindow() } != finder.handle() {
					log("速览：离开了搜索框");
					self.close_finder();
				}
			}
		}
	}

	/// 鼠标进出了分区。进了分区就让它盖住搜索框，看得到被挡住的图标。
	pub(super) fn peek_moved(&mut self, found: Option<(usize, usize)>) {
		let point = pointer::Hand::Real.at(0.0);
		let number = found.map(|(screen, fence)| self.screens[screen].fences[fence].tab().number);
		let Some(peek) = self.peeking.as_mut().filter(|p| p.finder.is_some()) else {
			return;
		};
		let Some(number) = number else {
			if peek.over.is_some() {
				peek.leave.get_or_insert(now() + LEAVE);
			}
			return;
		};
		peek.leave = None;
		if peek.over == Some(number) || (point.x - peek.still.x).abs() < STILL && (point.y - peek.still.y).abs() < STILL {
			return;
		}
		let before = peek.over.replace(number);
		if let Some((screen, fence, _)) = before.and_then(|n| self.find_tab(n)) {
			self.sync_lift(screen, fence);
		}
		if let Some((screen, fence)) = found {
			self.sync_lift(screen, fence);
			layers::raise_front(&self.screens[screen]);
		}
	}

	/// 搜索框回到分区上面。
	fn raise_finder(&mut self) {
		let point = pointer::Hand::Real.at(0.0);
		let Some(peek) = &mut self.peeking else {
			return;
		};
		(peek.still, peek.leave) = (point, None);
		let Some(number) = peek.over.take() else {
			return;
		};
		if let Some((screen, fence, _)) = self.find_tab(number) {
			self.sync_lift(screen, fence);
		}
		if let Some(finder) = self.peeking.as_ref().and_then(|p| p.finder.as_ref()) {
			layers::top(finder.handle());
		}
	}

	/// 速览时这个分区要不要留在上面一层：鼠标在它上面，或者正在往外拖图标。
	pub(super) fn peek_lifts(&self, screen: usize, fence: usize) -> bool {
		self.peeking.as_ref().is_some_and(|p| p.dragging || p.over.is_some_and(|n| self.screens[screen].fences[fence].tabs.iter().any(|t| t.number == n)))
	}

	/// 返回下次要看的时刻。
	pub(super) fn tend_peek(&mut self) -> Option<f64> {
		// 图标、改名、设置都从后台结果里来，来过就看一眼。
		if self.peeking.as_ref().is_some_and(|p| p.seen != self.received) {
			self.refresh_finder();
			self.renew_quest();
		}
		// 鼠标没有进出分区，但是挪开了弹出时的位置，这时才算到了分区上。
		if self.over.is_some() && self.peeking.as_ref().is_some_and(|p| p.over.is_none()) {
			self.peek_moved(self.over);
		}
		let due = self.peeking.as_ref()?.leave?;
		if now() < due {
			return Some(due);
		}
		self.raise_finder();
		None
	}

	/// 速览时开始往外拖图标：撤掉遮罩和搜索框，桌面上散放的图标回到桌面上面，分区仍然在最上面。
	/// 这样拖到别的窗口上由它们接住，和平时一样。
	pub(super) fn peek_dragged(&mut self) {
		let Some(peek) = &mut self.peeking else {
			return;
		};
		(peek.dragging, peek.shade, peek.finder, peek.quest, peek.over, peek.leave) = (true, None, None, None, None, None);
		// 拖的时候按 Esc 是取消拖动。
		if let Some(tray) = &self.tray {
			let _ = tray.set_hotkey(ESCAPE_KEY, None);
		}
		for screen in 0..self.screens.len() {
			for fence in 0..self.screens[screen].fences.len() {
				self.sync_lift(screen, fence);
			}
		}
		layers::unlift();
		self.keep_layers();
		log("速览里开始拖动，遮罩和散放的图标让开");
	}
}
