//! 窗口层级：一直贴在桌面正上方，点击或临时展开的分区浮到应用之上，用完让位。规则与 WPF 版 `Core/DesktopHost.cs`、
//! `Services/FenceManager.ClickRaise.cs` 一致。
//!
//! 平时桌面在最底层，分区跟着在所有应用下面。按 Win+D 或者窗口全都最小化以后，桌面在最上面，分区改放进置顶那一层、任务栏的下面：
//! 桌面每次激活都会被提到普通窗口的最上层，留在普通那一层会被它盖住一下。别的窗口一出现就放回去。

use std::cell::Cell;

use windows::Win32::UI::Accessibility::{HWINEVENTHOOK, SetWinEventHook};
use windows::Win32::UI::WindowsAndMessaging::{
	BeginDeferWindowPos, DeferWindowPos, EVENT_OBJECT_REORDER, EVENT_SYSTEM_FOREGROUND, EndDeferWindowPos, GW_HWNDNEXT, GWLP_USERDATA, GetDesktopWindow, GetForegroundWindow, GetTopWindow,
	SetPropW, SetWindowLongPtrW, WINEVENT_OUTOFCONTEXT,
};

use super::*;
use crate::desktop::host::{self, is_desktop};
use crate::files::Reporter;
use crate::hook;

/// 资源管理器提起桌面可能晚于前台切换，过一会儿再看一次。
const AGAIN: f64 = 0.25;

/// 鼠标离开浮起的分区这么久就让位。
const LEAVE: f64 = 0.3;

/// 还在操作，过一会儿再看。
const BUSY: f64 = 0.1;

/// 贴着桌面的窗口一次最多接连摆这么多遍。
const TRIES: usize = 3;

/// 还是没有摆好，过这么久再试。一轮比一轮隔得久，最久隔 [`RETRY_LONGEST`]。
const RETRY: f64 = 0.25;
const RETRY_LONGEST: f64 = 30.0;

/// 排层级时怎么看待一个窗口。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Kind {
	/// 本程序平时贴着桌面的窗口，散放图标的也算，是不是在置顶那一层。
	Own { topmost: bool },
	/// 看不见也点不到，不挡着什么，越过它。
	Ignored,
	/// 最小化了，或者在别的虚拟桌面上。
	Dormant,
	Normal,
	Topmost,
}

/// 贴着桌面的窗口该放在哪里。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Place {
	/// 已经在了。
	Ready,
	/// 插在这个窗口下面，按离桌面的远近数。
	Below(usize),
	/// 上面什么也没有。
	Top,
}

/// 贴着桌面的窗口要插在第几个下面，不管现在在不在位，上面什么也没有时为空。后一项是桌面上有没有看得见的普通窗口。
fn anchor(above: &[Kind]) -> (Option<usize>, bool) {
	let near = above.iter().position(|k| !matches!(k, Kind::Own { .. } | Kind::Ignored));
	// 挡在前面的第一个看得见的窗口。
	let real = above.iter().position(|k| matches!(k, Kind::Normal | Kind::Topmost));
	let shown = real.is_some_and(|i| above[i] == Kind::Normal);
	(if shown { near } else { real }, shown)
}

/// `above` 是桌面上面的窗口，从下往上。`count` 是本程序有几个贴着桌面的窗口。
fn place(above: &[Kind], count: usize) -> Place {
	let (anchor, shown) = anchor(above);
	let settled = above[..anchor.unwrap_or(above.len())].iter().filter(|k| matches!(k, Kind::Own { topmost } if *topmost != shown)).count();
	if settled == count { Place::Ready } else { anchor.map_or(Place::Top, Place::Below) }
}

thread_local! {
	/// 正在按给定的位置摆，不改写。
	static EXACT: Cell<bool> = const { Cell::new(false) };
	/// 正在速览，本程序的窗口都在最上面，不改写。
	static LIFTED: Cell<bool> = const { Cell::new(false) };
	/// 正在把贴着桌面的窗口整组重新排，已经在位的也要跟着排。
	static TOGETHER: Cell<bool> = const { Cell::new(false) };
}

/// 平时贴着桌面的窗口，和临时盖住应用的那一对。
const LOW: isize = 1;
const FRONT: isize = 2;

/// 垫在它们下面的亚克力窗口。
const LOW_BACK: isize = 3;
const FRONT_BACK: isize = 4;

/// 散放图标的窗口，也贴着桌面，在 [`LOW`] 和 [`LOW_BACK`] 下面。
const GROUND: isize = 5;

/// 亚克力窗口垫在哪一对下面。
pub fn back(window: HWND, front: bool) {
	unsafe { SetWindowLongPtrW(window, GWLP_USERDATA, if front { FRONT_BACK } else { LOW_BACK }) };
}

pub(super) fn enroll(window: HWND, front: bool) {
	mark(window, if front { FRONT } else { LOW });
}

/// 散放图标的窗口。
pub(super) fn enroll_ground(window: HWND) {
	mark(window, GROUND);
}

/// 记下窗口属于哪一种，并告诉任务栏它们不是全屏的程序：窗口和显示器一样大，任务栏会以为有全屏程序而躲到下面。
fn mark(window: HWND, role: isize) {
	unsafe {
		SetWindowLongPtrW(window, GWLP_USERDATA, role);
		if let Err(error) = SetPropW(window, w!("NonRudeHWND"), Some(HANDLE(std::ptr::dangling_mut()))) {
			log(format_args!("标不了窗口不是全屏的：{error}"));
		}
	}
}

/// 本程序的哪一种窗口，别的都是 0。别的程序在这个位置上放的是自己的东西，不能当真。
pub(super) fn role(window: HWND) -> isize {
	if process_of(window) == std::process::id() { unsafe { GetWindowLongPtrW(window, GWLP_USERDATA) } } else { 0 }
}

fn extended(window: HWND) -> WINDOW_EX_STYLE {
	WINDOW_EX_STYLE(unsafe { GetWindowLongPtrW(window, GWL_EXSTYLE) } as u32)
}

pub(super) fn cloaked(window: HWND) -> bool {
	let mut cloaked = 0u32;
	unsafe { DwmGetWindowAttribute(window, DWMWA_CLOAKED, (&raw mut cloaked).cast(), size_of_val(&cloaked) as u32) }.is_ok() && cloaked != 0
}

pub fn process_of(window: HWND) -> u32 {
	let mut process = 0;
	unsafe { GetWindowThreadProcessId(window, Some(&mut process)) };
	process
}

fn kind_of(window: HWND) -> Kind {
	if !unsafe { IsWindowVisible(window) }.as_bool() {
		return Kind::Ignored;
	}
	let mut area = RECT::default();
	if unsafe { GetWindowRect(window, &mut area) }.is_ok() && rect(area).is_empty() {
		// 只用来收消息的窗口，右键菜单的进程就有一个。
		return Kind::Ignored;
	}
	let style = extended(window);
	if process_of(window) == std::process::id() {
		if matches!(role(window), LOW | GROUND) {
			return Kind::Own { topmost: style.contains(WS_EX_TOPMOST) };
		}
		// 输入框、盖住应用的那一对都不算数。普通的对话框照样挡住分区。
		if style.contains(WS_EX_TOOLWINDOW) {
			return Kind::Ignored;
		}
	} else if style.contains(WS_EX_LAYERED | WS_EX_TRANSPARENT) {
		// 截图软件铺在桌面上方的透明窗口之类，鼠标能穿过去。
		return Kind::Ignored;
	}
	if style.contains(WS_EX_TOPMOST) {
		Kind::Topmost
	} else if unsafe { IsIconic(window) }.as_bool() || cloaked(window) {
		Kind::Dormant
	} else {
		Kind::Normal
	}
}

/// 桌面窗口。隔离桌面上没有替身桌面时为空。
fn desktop() -> Option<HWND> {
	host::find().map(|d| d.host).or_else(|| Some(unsafe { GetShellWindow() }).filter(|w| !w.is_invalid()))
}

/// 桌面上面的窗口，从下往上，到第一个看得见的为止。再往上都不用看。
fn stack(desktop: HWND) -> Vec<(HWND, Kind)> {
	let mut found = Vec::new();
	let mut window = desktop;
	while let Ok(above) = unsafe { GetWindow(window, GW_HWNDPREV) } {
		window = above;
		// 换过动态壁纸以后，桌面分成好几个窗口。
		if is_desktop(window) {
			continue;
		}
		let kind = kind_of(window);
		found.push((window, kind));
		if matches!(kind, Kind::Normal | Kind::Topmost) {
			break;
		}
	}
	found
}

/// 贴着桌面的窗口该插在谁下面，已经在了就没有。`count` 是一共有几个，只挪其中一个时填 1。
fn below(windows: &[(HWND, Kind)], count: usize) -> Option<HWND> {
	let kinds: Vec<Kind> = windows.iter().map(|w| w.1).collect();
	match place(&kinds, count) {
		Place::Ready => None,
		Place::Below(index) => Some(windows[index].0),
		Place::Top => Some(HWND_TOPMOST),
	}
}

/// 贴着桌面的窗口都在位，散放图标的也在分区下面。`count` 是一共有几个。
fn in_order(windows: &[(HWND, Kind)], count: usize) -> bool {
	let roles: Vec<isize> = windows.iter().filter(|w| unsafe { IsWindowVisible(w.0) }.as_bool()).map(|w| role(w.0)).collect();
	below(windows, count).is_none() && sunk(&roles)
}

/// 置顶那一层的窗口，从上往下。
///
/// 用过输入法以后，中间会夹着没有置顶标记的窗口，都看不见，不能碰到它们就当作到头了。
fn topmost_layer() -> impl Iterator<Item = (HWND, Kind)> {
	std::iter::successors(unsafe { GetTopWindow(None) }.ok(), |w| unsafe { GetWindow(*w, GW_HWNDNEXT) }.ok())
		.map(|w| (w, kind_of(w), extended(w).contains(WS_EX_TOPMOST)))
		.take_while(|(_, kind, topmost)| *topmost || *kind == Kind::Ignored)
		.filter_map(|(window, kind, topmost)| topmost.then_some((window, kind)))
}

/// 置顶那一层最下面的窗口。盖住应用的分区插在它下面，任务栏和别的置顶窗口仍在上面。
fn lowest_topmost() -> HWND {
	topmost_layer().filter(|(_, kind)| *kind == Kind::Topmost).last().map_or(HWND_TOPMOST, |(window, _)| window)
}

/// 置顶那一层里，本程序这一种窗口最下面的一个。
fn lowest(wanted: isize) -> Option<HWND> {
	topmost_layer().map(|(window, _)| window).filter(|w| role(*w) == wanted).last()
}

/// 贴着桌面的分区窗口里最下面的一个。
fn lowest_low() -> Option<HWND> {
	stack(desktop()?).into_iter().find(|w| matches!(w.1, Kind::Own { .. }) && role(w.0) == LOW).map(|w| w.0)
}

/// `roles` 是桌面上面看得见的窗口，从下往上。散放图标的是不是都在亚克力和分区下面。
fn sunk(roles: &[isize]) -> bool {
	roles.iter().skip_while(|r| !matches!(**r, LOW | LOW_BACK)).all(|r| *r != GROUND)
}

/// 窗口的层级要变了，改写成该在的位置。
///
/// 不能直接把别的窗口交给 `SetWindowPos`：普通窗口插在置顶窗口下面会原地不动，插在以管理员身份运行的程序下面会被拒绝。
/// 先说放到最上面，在这个消息里改写就都对。
pub fn keep_in_place(window: HWND, position: &mut WINDOWPOS) {
	if EXACT.get() || position.flags.contains(SWP_NOZORDER) {
		return;
	}
	match role(window) {
		LOW | GROUND if LIFTED.get() => position.flags |= SWP_NOZORDER,
		FRONT => position.hwndInsertAfter = if LIFTED.get() { HWND_TOPMOST } else { lowest_topmost() },
		role @ (LOW_BACK | FRONT_BACK) => match if role == FRONT_BACK { lowest(FRONT) } else if LIFTED.get() { lowest(LOW) } else { lowest_low() } {
			Some(canvas) => position.hwndInsertAfter = canvas,
			None => position.flags |= SWP_NOZORDER,
		},
		LOW | GROUND => {
			let Some(desktop) = desktop() else {
				return;
			};
			let mut all = stack(desktop);
			// 只看要挪的这一个，别的窗口在不在位置上不管。
			all.iter_mut().filter(|(w, k)| *w != window && matches!(k, Kind::Own { .. })).for_each(|(_, k)| *k = Kind::Ignored);
			let wanted = if TOGETHER.get() {
				let kinds: Vec<Kind> = all.iter().map(|w| w.1).collect();
				Some(anchor(&kinds).0.map_or(HWND_TOPMOST, |i| all[i].0))
			} else {
				below(&all, 1)
			};
			match wanted {
				Some(anchor) => position.hwndInsertAfter = anchor,
				None => position.flags |= SWP_NOZORDER,
			}
		}
		_ => {}
	}
}

/// 照给定的位置摆，不改写。
pub fn exactly<T>(act: impl FnOnce() -> T) -> T {
	EXACT.set(true);
	let done = act();
	EXACT.set(false);
	done
}

/// 提到所有窗口上面。
pub(super) fn top(window: HWND) {
	let _ = exactly(|| unsafe { SetWindowPos(window, Some(HWND_TOPMOST), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE) });
}

/// 速览开始，分区和图标都提到最上面，直到 [`unlift`]。
pub(super) fn lift_all(screens: &[Screen]) {
	LIFTED.set(true);
	screens.iter().for_each(|s| top(s.ground));
	for screen in screens {
		screen.backs().into_iter().chain([screen.canvas, screen.input]).for_each(top);
		raise_front(screen);
	}
}

/// 不再提着，接下来由 `keep_layers` 放回去。
pub(super) fn unlift() {
	LIFTED.set(false);
}

/// 盖住应用的那一对提到最上面，垫着的亚克力跟过去。
pub(super) fn raise_front(screen: &Screen) {
	screen.front_windows().into_iter().for_each(top);
	restack(&screen.backs());
}

/// 平时贴着桌面的窗口，先挪的在下面：各个显示器的散放图标，再是分区。
pub(super) fn low_windows(screens: &[Screen]) -> Vec<HWND> {
	screens.iter().map(|s| s.ground).chain(screens.iter().flat_map(|s| [s.canvas, s.input])).collect()
}

/// 亚克力都垫到各自的那一对下面。画布摆好了，才知道垫在谁下面。
pub(super) fn settle_backs(screens: &[Screen]) {
	restack(&screens.iter().flat_map(Screen::backs).collect::<Vec<_>>());
}

/// 一起挪这些窗口，中间的样子不会显示出来。先挪的在下面。
fn restack(windows: &[HWND]) {
	if windows.is_empty() {
		return;
	}
	let flags = SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE;
	let moved = || unsafe {
		let mut batch = BeginDeferWindowPos(windows.len() as i32)?;
		for &window in windows {
			batch = DeferWindowPos(batch, window, Some(HWND_TOP), 0, 0, 0, 0, flags)?;
		}
		EndDeferWindowPos(batch)
	};
	if let Err(error) = moved() {
		log(format_args!("调整窗口层级失败：{error}"));
	}
}

/// 把贴着桌面的窗口整组重新排，先挪的在下面。
///
/// 已经在位的也要挪：有的在位、有的被挪开时，光挪后一种会插到前一种的上面，次序就乱了，而每一个单看都在位，再也排不对。
fn restack_low(windows: &[HWND]) {
	TOGETHER.set(true);
	restack(windows);
	TOGETHER.set(false);
}

/// 试过 `rounds` 轮还是没有摆好，过多久再试。
fn retry_after(rounds: i32) -> f64 {
	(RETRY * 2f64.powi(rounds - 1)).min(RETRY_LONGEST)
}

/// 桌面上方第一个窗口是谁，只查不显示任何窗口。用来在真实桌面上预先核对层级。
pub fn describe_place() -> String {
	let Some(desktop) = desktop() else {
		return "没有找到桌面窗口".to_owned();
	};
	let windows = stack(desktop);
	match below(&windows, 1) {
		Some(HWND_TOPMOST) | None => "桌面上方没有别的窗口，会放在最上面".to_owned(),
		Some(window) => {
			let mut name = [0u16; 128];
			let length = unsafe { GetClassNameW(window, &mut name) } as usize;
			let topmost = if extended(window).contains(WS_EX_TOPMOST) { "，桌面在最上面，跟着进到置顶那一层" } else { "" };
			format!("会插在 {window:?}（类名 {}）下面{topmost}", String::from_utf16_lossy(&name[..length]))
		}
	}
}

/// 是不是本程序的窗口，包括子进程弹出的菜单和对话框。
pub(super) fn is_ours(window: HWND) -> bool {
	let process = process_of(window);
	process == std::process::id() || launch::image_of(process).is_some_and(|image| std::env::current_exe().is_ok_and(|own| crate::text::same(&own.to_string_lossy(), &image.to_string_lossy())))
}

/// 前台换成了谁，还是只变了层级。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shift {
	Foreground(isize),
	Order,
}

/// 层级变化还没处理。别的程序一次可能连着变好几回，只报一回。
static PENDING: AtomicBool = AtomicBool::new(false);

thread_local! {
	static REPORTER: RefCell<Option<Reporter>> = const { RefCell::new(None) };
}

unsafe extern "system" fn on_event(_: HWINEVENTHOOK, event: u32, window: HWND, object: i32, _: i32, _: u32, _: u32) {
	let shift = match event {
		EVENT_SYSTEM_FOREGROUND => Shift::Foreground(window.0 as isize),
		// 这个窗口是所有顶层窗口的上级，它的下级换了次序才是层级变化。
		EVENT_OBJECT_REORDER if window != unsafe { GetDesktopWindow() } => return,
		// 新开的窗口一出来就在最上面，不算换次序。没有切到前台的话，只有这里知道。
		EVENT_OBJECT_SHOW if object != OBJID_WINDOW.0 || unsafe { GetAncestor(window, GA_ROOT) } != window || kind_of(window) != Kind::Normal => return,
		_ if PENDING.swap(true, Ordering::Relaxed) => return,
		_ => Shift::Order,
	};
	REPORTER.with_borrow(|r| r.as_ref().map(|r| r.send(Update::Shifted(shift))));
}

/// 盯着前台和层级的变化，直到进程结束。放在另外的线程里：别的程序里的每次变化都会来问，不能都叫醒界面线程。
pub(super) fn watch(reporter: Reporter) {
	std::thread::spawn(move || unsafe {
		REPORTER.set(Some(reporter));
		for event in [EVENT_SYSTEM_FOREGROUND, EVENT_OBJECT_REORDER, EVENT_OBJECT_SHOW] {
			if SetWinEventHook(event, event, None, Some(on_event), 0, 0, WINEVENT_OUTOFCONTEXT).is_invalid() {
				log(format_args!("盯不了窗口层级的变化：{}", Error::from_thread()));
			}
		}
		let mut message = MSG::default();
		while GetMessageW(&mut message, None, 0, 0).0 > 0 {
			DispatchMessageW(&message);
		}
	});
}

/// 贴着桌面的窗口摆过了还是不对。
pub(super) struct Stuck {
	/// 摆完时桌面上面的窗口，从下往上。
	above: Vec<(HWND, Kind)>,
	/// 试过几轮。
	pub(super) rounds: i32,
	/// 上一轮是什么时候。
	tried: f64,
	/// 下一轮是什么时候。
	due: f64,
}

/// 点击以后浮到应用之上的分区。
pub(super) struct Raised {
	/// 其中一个标签的编号。
	number: usize,
	/// 鼠标什么时候离开的。
	left: Option<f64>,
	/// 点了别处或者切到了别的程序，手上的事做完就让位。
	release: bool,
	/// 下次什么时候看。
	due: f64,
}

impl App {
	/// 贴着桌面的窗口被挤开了就摆回去，盖住应用的分区仍在它们上面。
	pub(super) fn keep_layers(&mut self) {
		PENDING.store(false, Ordering::Relaxed);
		let shown = !LIFTED.get() && self.desk.as_ref().is_none_or(|d| d.shown);
		let Some(desktop) = desktop().filter(|_| shown) else {
			self.stuck = None;
			return;
		};
		let (low, mut above) = (low_windows(&self.screens), stack(desktop));
		if in_order(&above, low.len()) {
			if let Some(stuck) = self.stuck.take() {
				log(format_args!("贴着桌面的窗口已经在位了，之前试过 {} 轮", stuck.rounds));
			}
			return;
		}
		let at = now();
		if let Some(stuck) = &mut self.stuck {
			// 每摆一次系统都会再报一次次序变了，没摆好又接着摆就停不下来，所以到时候才再试。别的窗口变了就早一点，但也要隔开。
			if above != stuck.above {
				stuck.due = stuck.due.min(stuck.tried + RETRY);
			}
			if at < stuck.due {
				return;
			}
		}
		for turn in 1..=TRIES {
			self.restacked += 1;
			restack_low(&low);
			for screen in &self.screens {
				restack(&screen.front_windows());
			}
			settle_backs(&self.screens);
			above = stack(desktop);
			if in_order(&above, low.len()) {
				let rounds = self.stuck.take().map_or(0, |s| s.rounds);
				if (rounds, turn) != (0, 1) {
					log(format_args!("贴着桌面的窗口第 {} 轮第 {turn} 遍才摆好", rounds + 1));
				}
				return;
			}
			// 说好插在哪个窗口下面以后，那个窗口被提到上面或者关掉了，先摆的就会跟着上去或者不动。速览刚退出时输入法和拿回前台的程序都在动。马上再摆一遍就对。
		}
		let rounds = self.stuck.as_ref().map_or(0, |s| s.rounds) + 1;
		if rounds == 1 {
			let roles: Vec<isize> = above.iter().map(|w| role(w.0)).filter(|r| *r != 0).collect();
			log(format_args!("贴着桌面的窗口没有摆好，过一会儿再摆：{} 个窗口里有 {roles:?}", above.len()));
		}
		self.stuck = Some(Stuck { above, rounds, tried: at, due: at + retry_after(rounds) });
	}

	/// 前台或者层级变了。
	pub(super) fn shifted(&mut self, shift: Shift) {
		self.keep_layers();
		let Shift::Foreground(window) = shift else {
			return;
		};
		self.look_again = Some(now() + AGAIN);
		let window = HWND(window as *mut _);
		self.front_moved(window);
		// 排队的时候可能又换了。点击、框选时前台可能短暂地没有，不算离开桌面。
		if window.is_invalid() || window != unsafe { GetForegroundWindow() } || is_ours(window) {
			return;
		}
		self.interrupt_raise();
		if is_desktop(window) {
			self.check_tool();
		} else if self.yields() && !self.is_tool_window(window) {
			self.yielding = Some(now());
		}
	}

	fn yields(&self) -> bool {
		self.desk.as_ref().is_some_and(|d| d.settings.yield_after_open)
	}

	/// 正在拖动、改名、开着菜单，这时把分区放下去会打断操作。
	fn operating(&self) -> bool {
		self.protected() || self.popped.is_some() || self.field.is_some() || self.name_click.is_some()
	}

	/// 按着鼠标，或者正拖着东西。
	fn protected(&self) -> bool {
		self.press.is_some() || self.drag.is_some() || self.tab_drag.is_some() || self.grip.is_some() || self.band.is_some() || self.dragging_out || self.entered.is_some()
	}

	/// 有别的窗口盖住这个范围。
	fn is_covered(&self, area: Rect) -> bool {
		let Some(desktop) = desktop() else {
			return false;
		};
		let mut window = desktop;
		while let Ok(above) = unsafe { GetWindow(window, GW_HWNDPREV) } {
			window = above;
			let mut bounds = RECT::default();
			if matches!(kind_of(window), Kind::Normal | Kind::Topmost) && !is_desktop(window) && unsafe { GetWindowRect(window, &mut bounds) }.is_ok() && rect(bounds).intersect(area).is_some_and(|r| !r.is_empty()) {
				return true;
			}
		}
		false
	}

	/// 点了露出来的一部分，把整个分区浮到应用之上，看得到被挡住的图标。没有被挡住就不用。
	pub(super) fn raise_on_click(&mut self, screen: usize, fence: usize) {
		let f = &self.screens[screen].fences[fence];
		let number = f.tab().number;
		if let Some(raised) = self.raised.as_mut().filter(|r| f.tabs.iter().any(|t| t.number == r.number)) {
			(raised.left, raised.release, raised.due) = (None, false, now() + LEAVE);
			return;
		}
		self.release_raise();
		let f = &self.screens[screen].fences[fence];
		if self.peeking.is_some() || f.away() || !self.desk.as_ref().is_some_and(|d| d.settings.raise_fence_on_click) || !(f.lifted || self.is_covered(f.visible())) {
			return;
		}
		self.raised = Some(Raised { number, left: None, release: false, due: now() + LEAVE });
		hook::OUTSIDE.store(true, Ordering::Relaxed);
		self.sync_lift(screen, fence);
	}

	/// 点击浮起的分区回到原来的层级。
	pub(super) fn release_raise(&mut self) {
		if let Some(raised) = self.raised.take() {
			hook::OUTSIDE.store(false, Ordering::Relaxed);
			if let Some((screen, fence, _)) = self.find_tab(raised.number) {
				self.sync_lift(screen, fence);
			}
		}
	}

	/// 点了别处，或者切到了别的程序。
	fn interrupt_raise(&mut self) {
		if self.operating()
			&& let Some(raised) = &mut self.raised
		{
			(raised.release, raised.due) = (true, now() + BUSY);
			return;
		}
		self.release_raise();
	}

	/// 在 `point` 按下了鼠标，浮起的分区不是按在它上面就让位。
	pub(super) fn pressed_outside(&mut self, point: Point) {
		let inside = self.raised_fence().is_some_and(|(screen, fence)| self.screens[screen].fences[fence].visible().contains(point));
		if !inside {
			// 编辑框失焦、菜单关闭都不用等，明确点到了外面。
			if self.protected() { self.interrupt_raise() } else { self.release_raise() }
		}
	}

	pub(super) fn is_raised(&self, screen: usize, fence: usize) -> bool {
		self.raised_fence() == Some((screen, fence))
	}

	fn raised_fence(&self) -> Option<(usize, usize)> {
		self.find_tab(self.raised.as_ref()?.number).map(|(screen, fence, _)| (screen, fence))
	}

	/// 按 Esc 时浮起的分区先让位。返回有没有处理。
	pub(super) fn escape_raise(&mut self) -> bool {
		let free = self.raised.is_some() && !self.operating();
		if free {
			self.release_raise();
		}
		free
	}

	/// 打开了应用，浮起和临时展开的分区都让位，免得盖在刚打开的窗口上面。
	pub(super) fn yield_to_app(&mut self) {
		self.release_raise();
		if self.yields() {
			self.yield_peeks();
		}
		self.end_peek(false);
	}

	/// 临时展开的分区不再盖在应用上面，被盖住就收起。
	fn yield_peeks(&mut self) {
		let due = now() + self.habits().collapse_after;
		for screen in 0..self.screens.len() {
			for fence in 0..self.screens[screen].fences.len() {
				let f = &mut self.screens[screen].fences[fence];
				if f.rolled_up && !f.collapsed && !f.yielded {
					(f.yielded, f.collapse_at) = (true, Some(due));
					self.sync_lift(screen, fence);
				}
			}
		}
	}

	/// 点击和临时展开共用一层，两个原因都没有了才放回桌面。收起的动画播完之前不放，由它自己来放。
	pub(super) fn sync_lift(&mut self, screen: usize, fence: usize) {
		let (clicked, peeked) = (self.is_raised(screen, fence), self.peek_lifts(screen, fence));
		let s = &mut self.screens[screen];
		let f = &s.fences[fence];
		let changed = if clicked || peeked || (f.rolled_up && !f.collapsed && !f.yielded) {
			s.lift(&self.gpu, fence)
		} else if f.collapsed && f.roll.is_some() {
			return;
		} else {
			s.lower(fence).and_then(|()| s.bring_to_front(fence))
		};
		if let Err(error) = changed {
			log(format_args!("换分区的层级失败：{error}"));
		}
		self.dirty = true;
	}

	/// 鼠标还在临时展开的分区上。让位以后可能已经被别的窗口盖住。
	pub(super) fn still_over(&self, screen: usize, fence: usize) -> bool {
		let (f, point) = (&self.screens[screen].fences[fence], pointer::Hand::Real.at(0.0));
		// 拖放的时候收不到鼠标的移动，刚放下又没动过的话，只能看它实际在哪里。
		if self.over != Some((screen, fence)) && !(self.pointer.is_none() && f.visible().contains(point)) {
			return false;
		}
		!f.yielded || {
			let hit = unsafe { GetAncestor(WindowFromPoint(POINT { x: point.x, y: point.y }), GA_ROOT) };
			// 分区的窗口、桌面、本程序弹出的菜单都不算盖住，本程序的普通窗口算。
			hit.is_invalid() || is_desktop(hit) || role(hit) != 0 || process_of(hit) != std::process::id() && is_ours(hit)
		}
	}

	/// 看浮起的分区要不要让位。返回下次要看的时刻。
	pub(super) fn tend_layers(&mut self) -> Option<f64> {
		let at = now();
		if self.look_again.is_some_and(|due| at >= due) {
			self.look_again = None;
			self.keep_layers();
		}
		if self.stuck.as_ref().is_some_and(|s| at >= s.due) {
			self.keep_layers();
		}
		if self.yielding.is_some_and(|due| at >= due) {
			let front = unsafe { GetForegroundWindow() };
			// 等的时候又回到了桌面，或者已经收起了，就不用让。
			let wanted = !front.is_invalid() && !is_desktop(front) && !is_ours(front);
			self.yielding = (wanted && self.operating()).then_some(at + BUSY);
			if wanted && self.yielding.is_none() {
				self.yield_peeks();
			}
		}
		if let Some((screen, fence)) = self.raised_fence() {
			let inside = self.screens[screen].fences[fence].visible().contains(pointer::Hand::Real.at(0.0));
			let operating = self.operating() || self.previewing(screen, fence);
			let raised = self.raised.as_mut().expect("刚找到");
			if at >= raised.due {
				let left = if inside && !raised.release { None } else { Some(raised.left.unwrap_or(at)) };
				raised.left = left;
				match left {
					None => raised.due = at + LEAVE,
					Some(since) if !raised.release && at < since + LEAVE => raised.due = since + LEAVE,
					Some(_) if operating => raised.due = at + BUSY,
					Some(_) => self.release_raise(),
				}
			}
		} else if self.raised.is_some() {
			self.release_raise();
		}
		[self.look_again, self.yielding, self.raised.as_ref().map(|r| r.due), self.stuck.as_ref().map(|s| s.due)].into_iter().flatten().reduce(f64::min)
	}

	/// 鼠标进出了分区。正浮着的那个马上重新算离开的时间。
	pub(super) fn raise_moved(&mut self, found: Option<(usize, usize)>) {
		let on = self.raised_fence();
		if let (Some(raised), Some(on)) = (&mut self.raised, on)
			&& !raised.release
		{
			raised.left = (found != Some(on)).then(now);
			raised.due = now() + LEAVE;
		}
		self.peek_moved(found);
	}
}

#[cfg(test)]
mod tests {
	use super::*;

	const LOW_OWN: Kind = Kind::Own { topmost: false };
	const TOP_OWN: Kind = Kind::Own { topmost: true };

	#[test]
	fn stays_right_above_the_desktop() {
		// 平时：桌面、本程序、应用、任务栏。
		assert_eq!(place(&[LOW_OWN, LOW_OWN, Kind::Normal], 2), Place::Ready);
		// 夹着看不见的窗口也算在位置上。
		assert_eq!(place(&[LOW_OWN, Kind::Ignored, LOW_OWN, Kind::Normal], 2), Place::Ready);
		// 有一个跑到了应用上面。
		assert_eq!(place(&[LOW_OWN, Kind::Normal], 2), Place::Below(1));
		// 应用紧挨着桌面。
		assert_eq!(place(&[Kind::Ignored, Kind::Normal], 2), Place::Below(1));
	}

	#[test]
	fn loose_icons_stay_under_the_fences() {
		// 两个显示器：散放图标、亚克力、分区，中间夹着别的程序的窗口。
		assert!(sunk(&[GROUND, 0, GROUND, LOW_BACK, LOW, LOW, 0, LOW, LOW, 0]));
		assert!(sunk(&[GROUND, 0]));
		// 垫到了图标下面的亚克力，模糊不到图标。
		assert!(!sunk(&[LOW_BACK, GROUND, LOW, LOW]));
		assert!(!sunk(&[GROUND, LOW, LOW, GROUND, LOW, LOW]));
	}

	#[test]
	fn retries_get_further_apart() {
		assert_eq!([1, 2, 3, 7, 8, 1000].map(retry_after), [0.25, 0.5, 1.0, 16.0, 30.0, 30.0]);
	}

	#[test]
	fn minimized_windows_stay_above_when_something_is_open() {
		assert_eq!(place(&[LOW_OWN, LOW_OWN, Kind::Dormant, Kind::Normal], 2), Place::Ready);
		assert_eq!(place(&[Kind::Dormant, Kind::Normal], 2), Place::Below(0));
	}

	#[test]
	fn joins_the_topmost_band_when_the_desktop_is_on_top() {
		// 窗口全都最小化了，还留在普通那一层的话，激活桌面会盖住。
		assert_eq!(place(&[LOW_OWN, LOW_OWN, Kind::Dormant, Kind::Topmost], 2), Place::Below(3));
		assert_eq!(place(&[Kind::Dormant, TOP_OWN, TOP_OWN, Kind::Topmost], 2), Place::Ready);
		// 任务栏上面没有别的了。
		assert_eq!(place(&[LOW_OWN, LOW_OWN], 2), Place::Top);
		assert_eq!(place(&[TOP_OWN, TOP_OWN], 2), Place::Ready);
	}

	#[test]
	fn leaves_the_topmost_band_when_a_window_opens() {
		assert_eq!(place(&[Kind::Normal], 2), Place::Below(0));
		assert_eq!(place(&[TOP_OWN, TOP_OWN, Kind::Normal], 2), Place::Below(2));
	}
}
