//! 程序的主体：启动、消息循环、每一帧的推进、后台结果的处理。鼠标、窗口、自动测试各在自己的文件里。

mod check;
mod desk;
mod drop;
mod pointer;
mod script;
mod window;

use std::cell::RefCell;
use std::collections::{HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use windows::Win32::Foundation::{COLORREF, HANDLE, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::DirectComposition::{DCompositionBoostCompositorClock, DCompositionWaitForCompositorClock};
use windows::Win32::Graphics::Dwm::{DWMWA_CLOAKED, DWMWA_EXTENDED_FRAME_BOUNDS, DWMWINDOWATTRIBUTE, DwmFlush, DwmGetWindowAttribute};
use windows::Win32::Graphics::Gdi::{EnumDisplayMonitors, GetMonitorInfoW, GetWindowRgnBox, HDC, HMONITOR, MONITORINFO, RGN_ERROR};
use windows::Win32::Graphics::Imaging::{CLSID_WICImagingFactory, IWICImagingFactory};
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};
use windows::Win32::System::Ole::{IDropTarget, OleInitialize};
use windows::Win32::System::SystemServices::{MK_CONTROL, MK_SHIFT, MODIFIERKEYS_FLAGS};
use windows::Win32::System::Threading::{GetCurrentThread, SetThreadPriority, THREAD_PRIORITY_HIGHEST, THREAD_PRIORITY_NORMAL};
use windows::Win32::UI::Input::KeyboardAndMouse::{
	MOD_ALT, MOD_CONTROL, MOD_NOREPEAT, RegisterHotKey, ReleaseCapture, SetCapture, TME_LEAVE, TRACKMOUSEEVENT, TrackMouseEvent, VK_Q,
};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{BOOL, Error, HRESULT, Result, w};

use crate::content::Painter;
use crate::files::{self, Owner, Update, Watcher};
use crate::gpu::{DeviceOptions, Gpu, Wallpaper, create_device};
use crate::jobs::{self, Kind, Menu};
use crate::live::{self, Change, Live, Source, State};
use crate::metrics::{Frame, FrameLog, Memory, compositor_frame, cpu_seconds, exact_cpu_seconds, largest_allocations, log, now, own_breakdown, process_age};
use crate::content::Highlight;
use crate::model::{Hit, Metrics, Point, Rect, Roll, Spot, arrange, circle, covered, detached, drag, hit_test, merge_target};
use crate::motion::{self, Look, approach};
use crate::scene::{self, Group, Item, Tab};
use crate::screen::{Plan, Screen, Setup};
use crate::transfer;
use crate::sorting;
use crate::menu::Request;
use crate::{demo, film, helper, snapshot, wallpaper};

pub use check::{prepare, restored, settled, takeover};
pub use desk::Takeover;
pub use drop::{Drop, Offer};
pub use script::{Act, Expect, Place, Step};
pub use window::describe_place;
use desk::Desk;
use drop::Target;
use pointer::*;
use script::*;
use window::*;

const HOTKEY: i32 = 1;

/// 动画期间每次刷新最多处理几条后台结果，剩下的留给后面的帧。
const UPDATES_PER_FRAME: usize = 2;

/// 鼠标停下、动效做完以后再多醒这么久。鼠标消息隔几毫秒才来一条，不能刚睡下又被叫醒。
const LINGER: f64 = 0.05;

/// 有动态壁纸时，隔这么久看一次分区是不是都被别的窗口盖住了。
const LOOK: f64 = 0.25;

/// 全部盖住这么久才停止取景，来回切换窗口时不反复开关。
const HIDDEN: f64 = 1.0;

/// 启动选项。
#[derive(Default)]
pub struct Options {
	pub fences: usize,
	pub device: DeviceOptions,
	/// 在隔离桌面上运行，不注册全局快捷键。
	pub isolated: bool,
	/// 把每个显示器拆成左右两半，当成两个显示器来测多窗口。
	pub split: bool,
	/// 每一步初始化之后记一次内存。
	pub stages: bool,
	/// 显示这个目录下的子文件夹，不给时用演示内容。
	pub folder: Option<PathBuf>,
	/// 动画期间不提高画面线程的优先级，用来对照。
	pub plain_priority: bool,
	/// 动态壁纸从哪里来。不给时按有没有在隔离桌面上决定，自动测试默认不取真实桌面的画面。
	pub live: Option<Source>,
	/// 动态壁纸两帧最少隔多久，比较不同限制时用。
	pub live_interval: Option<Duration>,
	/// 逐帧数据写到这个文件。
	pub frame_file: Option<PathBuf>,
	pub steps: VecDeque<Step>,
	/// 接管桌面。不给时显示演示内容或者测试文件夹。
	pub takeover: Option<Takeover>,
}

/// 图标在哪里：第几个分区，或者散放在桌面上。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Home {
	Fence(usize),
	Desktop,
}

/// 一个图标的位置：第几个显示器、在哪里、第几个。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct At {
	pub screen: usize,
	pub home: Home,
	pub index: usize,
}

/// 鼠标停在什么上面。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Under {
	/// 显示器、分区、第几个标签。
	Tab(usize, usize, usize),
	Item(At),
}

/// 处理完消息之后，消息循环接着做什么。拖放期间系统会反过来调用本程序，所以要先放开 `App` 再做。
enum Next {
	Again,
	Quit,
	/// 等到有消息、有后台结果，或者过了这么多毫秒。
	Wait(u32, Vec<HANDLE>),
	/// 从这个窗口拖出这些文件。
	DragOut(HWND, Vec<PathBuf>),
	/// 自动测试：把文件拖到第一个窗口的这个位置。
	Simulate { paths: Vec<PathBuf>, at: Point, copy: bool, release: bool },
}

pub struct App {
	gpu: Gpu,
	painter: Painter,
	screens: Vec<Screen>,
	drag: Option<Dragging>,
	tab_drag: Option<TabDrag>,
	/// 自动测试时下一次按下标题栏以后怎么移动。
	script: Option<Hand>,
	watcher: Option<Watcher>,
	/// 盯着动态壁纸的线程。
	live: Option<Live>,
	source: Source,
	/// 下次看分区有没有被盖住的时刻，和从什么时候起全都盖住了。
	look_at: f64,
	hidden_since: Option<f64>,
	/// 自动测试时盖在上面的窗口。
	cover: Option<HWND>,
	/// 后台线程做完了几个要求。
	answered: usize,
	/// 映射文件夹刚列出来，图标还没取完。
	listing: bool,
	desk: Option<Desk>,
	/// 图标层淡入完的时刻，到时去掉淡入的效果。
	settle_loose: Option<f64>,
	/// 正从本程序往外拖东西。
	dragging_out: bool,
	/// 鼠标最后的位置，滚动时底下的图标换了，要重新判断停在谁上面。
	pointer: Option<(HWND, Point)>,
	/// 鼠标的屏幕位置，玻璃的光跟着它走。离分区远的时候为空。
	cursor: Option<Point>,
	/// 到这个时刻之前一直按每次刷新醒来，玻璃的动效没做完就往后延。
	lively: f64,
	/// 下次看鼠标有没有靠近分区的时刻。
	glance_at: f64,
	hover: Option<Under>,
	/// 隔离桌面上没有真实鼠标，也不真的打开文件。
	isolated: bool,
	opened: usize,
	press: Option<Press>,
	target: Option<Target>,
	next: Option<Next>,
	/// 提前准备好的菜单，松开右键就弹出。
	ready_menu: Option<Menu>,
	/// 该准备下一个菜单的时刻。
	prepare_at: Option<f64>,
	/// 鼠标最后一次在分区里移动的时刻。
	moved: f64,
	/// 鼠标停的图标最近一次变化的时刻，和这之后有没有加载过它的菜单。
	hover_since: f64,
	prepared: bool,
	/// 收到过几次鼠标移动和离开，量静止时用来判断有没有人碰过鼠标。
	moves: u64,
	/// 还开着几个菜单，和用来关掉它们的把手。
	menus: usize,
	open_menus: Vec<Menu>,
	/// 结束了几个菜单进程、几个移动复制进程，其中几个没有正常结束。
	finished: (usize, usize, usize),
	/// 自动测试时下一次菜单要做的事。
	probe: &'static str,
	/// 画过还没提交。
	dirty: bool,
	plain_priority: bool,
	/// 这一段连续画面里处理了几条后台结果。
	received: usize,
	frames: FrameLog,
	frame_file: Option<PathBuf>,
	running: bool,
	commits: u64,
	/// 开始数的时候每个分区的玻璃画过几次，按分区的编号排。
	painted: Vec<u64>,
	task: Task,
	steps: VecDeque<Step>,
	quit: bool,
}

pub fn run(options: Options) -> Result<()> {
	unsafe { OleInitialize(None)? };
	let app = Rc::new(RefCell::new(App::new(options)?));
	let windows: Vec<HWND> = app.borrow().screens.iter().map(|s| s.input).collect();
	let targets = transfer::attach(&app, &windows)?;
	let result = run_loop(&app, &targets);
	transfer::detach(&windows);
	result
}

/// 消息循环。分派消息和等待的时候都不占着 `App`，放置目标可能在这些地方被系统调用。
fn run_loop(app: &RefCell<App>, targets: &[IDropTarget]) -> Result<()> {
	loop {
		let mut message = MSG::default();
		while unsafe { PeekMessageW(&mut message, None, 0, 0, PM_REMOVE) }.as_bool() {
			if message.message == WM_HOTKEY {
				app.borrow_mut().quit = true;
			}
			unsafe {
				let _ = TranslateMessage(&message);
				DispatchMessageW(&message);
			}
			app.borrow_mut().handle_events()?;
		}
		let next = app.borrow_mut().step()?;
		match next {
			Next::Again => {}
			Next::Quit => return Ok(()),
			Next::Wait(timeout, ready) => {
				unsafe { MsgWaitForMultipleObjectsEx(Some(&ready), timeout, QS_ALLINPUT, MWMO_INPUTAVAILABLE) };
			}
			Next::DragOut(window, paths) => {
				if let Err(error) = transfer::drag_out(window, &paths) {
					log(format_args!("拖出文件失败：{error}"));
				}
				app.borrow_mut().end_drag_out();
			}
			Next::Simulate { paths, at, copy, release } => {
				transfer::simulate(&targets[0], &paths, at, copy, release)?;
				app.borrow_mut().end_drag_out();
			}
		}
	}
}

impl App {
	fn new(options: Options) -> Result<Self> {
		let stage = |name: &str| {
			if options.stages {
				log(format_args!("〔{name}〕{}", own_breakdown()));
				log(format_args!("　最大的普通分配：{}", largest_allocations()));
			}
		};
		stage("进程启动");
		let (device, context) = create_device(&options.device)?;
		stage("Direct3D 设备");
		let gpu = Gpu::new(device, context, &options.device)?;
		stage("着色器和 DirectComposition");
		let wic: IWICImagingFactory = unsafe { CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)? };
		let mut monitors = monitors()?;
		if options.split {
			monitors = monitors.into_iter().flat_map(|m| halves(&m)).collect();
		}
		register_classes()?;
		let mut painter = Painter::new(&gpu, monitors[0].scale)?;
		let desk = options.takeover.as_ref().map(Desk::new).transpose()?;
		let mut plans = match &desk {
			Some(desk) => desk::plans(&desk.settings, &monitors),
			None => demo_plans(&options, &monitors, &mut painter, &wic)?,
		};
		stage("Direct2D、DirectWrite 和图标");
		let mut screens: Vec<Screen> = Vec::new();
		for (i, monitor) in monitors.iter().enumerate() {
			let metrics = Metrics::new(monitor.scale);
			let paper = wallpaper::load(&gpu, &wic, monitor.area)?;
			stage("壁纸");
			let (canvas, input) = create_windows(monitor.area)?;
			let setup = Setup { canvas, input, area: monitor.area, work: monitor.work, metrics };
			screens.push(Screen::new(&gpu, &painter, setup, paper, std::mem::take(&mut plans[i]))?);
			stage("分区");
		}
		unsafe { gpu.composition.Commit()? };
		if !options.isolated {
			let modifiers = MOD_CONTROL | MOD_ALT | MOD_NOREPEAT;
			if let Err(error) = unsafe { RegisterHotKey(None, HOTKEY, modifiers, u32::from(VK_Q.0)) } {
				// 没有退出办法就不能留在桌面上。
				log(format_args!("退出快捷键 Ctrl+Alt+Q 注册失败，程序退出：{error}"));
				return Err(error);
			}
		}
		let source = options.live.unwrap_or(if options.isolated { Source::Off } else { Source::Desktop });
		let live = live::watch(source, options.live_interval.unwrap_or(live::INTERVAL), &gpu.device, monitors.iter().map(|m| m.area).reduce(Rect::union).unwrap_or_default())?;
		// 演示内容不读文件，用不着后台线程。
		let portals = screens.iter().flat_map(|s| &s.fences).flat_map(|f| &f.tabs).any(|t| t.group.folder.is_some());
		let watcher = if portals || desk.is_some() { Some(files::start()?) } else { None };
		log(format_args!(
			"启动完成：{} 个显示器，{} 个分区，{}，设备选项 {:?}",
			screens.len(),
			screens.iter().map(|s| s.fences.len()).sum::<usize>(),
			if watcher.is_some() { "内容在后台读取".to_owned() } else { format!("{} 个图标", painter.icon_count()) },
			options.device,
		));
		let mut app = Self {
			gpu,
			painter,
			screens,
			drag: None,
			tab_drag: None,
			script: None,
			live,
			source,
			look_at: 0.0,
			hidden_since: None,
			cover: None,
			answered: 0,
			listing: false,
			watcher: None,
			desk,
			settle_loose: None,
			dragging_out: false,
			pointer: None,
			cursor: None,
			lively: 0.0,
			glance_at: 0.0,
			hover: None,
			isolated: options.isolated,
			opened: 0,
			press: None,
			target: None,
			next: None,
			ready_menu: None,
			prepare_at: None,
			moved: 0.0,
			hover_since: 0.0,
			prepared: false,
			moves: 0,
			menus: 0,
			open_menus: Vec::new(),
			finished: (0, 0, 0),
			probe: "",
			dirty: false,
			plain_priority: options.plain_priority,
			received: 0,
			frames: FrameLog::default(),
			frame_file: options.frame_file,
			running: false,
			commits: 1,
			painted: Vec::new(),
			task: Task::None,
			steps: options.steps,
			quit: false,
		};
		if let Some(mut watcher) = watcher {
			app.watch_portals(&mut watcher);
			app.watcher = Some(watcher);
		}
		// 接管时要等图标取好才显示，由 `tend_desk` 来做。
		if app.desk.is_none() {
			app.show_windows()?;
			stage("显示窗口");
		}
		Ok(app)
	}

	fn show_windows(&self) -> Result<()> {
		for screen in &self.screens {
			for window in [screen.canvas, screen.input] {
				unsafe { SetWindowPos(window, Some(HWND_TOP), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_SHOWWINDOW)? };
			}
		}
		Ok(())
	}

	/// 后台还有没做完的要求，或者图标没取完。
	fn loading(&self) -> bool {
		self.listing || self.watcher.as_ref().is_some_and(|w| w.waiting(self.answered)) || self.desk.as_ref().is_some_and(|d| d.snapshot.is_none())
	}

	/// 走一步：处理后台结果、测量步骤和一帧动画，返回接着做什么。
	fn step(&mut self) -> Result<Next> {
		// 没有动画时先收后台结果，测量步骤才看得到最新的状态。动画期间由每一帧来收。
		if !self.animating() {
			self.receive(usize::MAX)?;
			self.play()?;
		}
		let tended = self.tend_desk()?;
		if !self.animating() {
			self.commit()?;
		}
		let deadline = self.advance()?;
		if self.quit {
			self.leave_desk();
			log("退出");
			return Ok(Next::Quit);
		}
		if let Some(next) = self.next.take() {
			return Ok(next);
		}
		self.glance();
		let look = self.look();
		if self.animating() {
			self.set_running(true);
			let waited = now();
			wait_for_compositor();
			self.frame(waited)?;
			return Ok(Next::Again);
		}
		self.set_running(false);
		if self.live_state() != State::Playing {
			for screen in &mut self.screens {
				screen.release_below(&self.gpu)?;
			}
		}
		// 没有动画时阻塞到有消息、有后台结果，或者测量步骤、准备菜单到点，不定时唤醒。
		let glance = (!self.isolated && self.pointer.is_none()).then_some(self.glance_at);
		let deadline = [deadline, tended, self.tend_menu(), glance, look].into_iter().flatten().reduce(f64::min);
		let timeout = deadline.map_or(u32::MAX, |at| ((at - now()).max(0.0) * 1000.0).ceil() as u32);
		Ok(Next::Wait(timeout, self.watcher.iter().map(|w| w.ready).chain(self.live.iter().map(|l| l.ready)).collect()))
	}

	fn live_state(&self) -> State {
		self.live.as_ref().map_or(State::Gone, |l| l.state)
	}

	/// 动态壁纸有新画面就换上，停了就收拾。真正重画在提交的时候。
	fn play(&mut self) -> Result<()> {
		let Some(live) = &mut self.live else {
			return Ok(());
		};
		match live.next(&self.gpu)? {
			None => {}
			Some(Change::Frame(paper)) => self.screens.iter_mut().for_each(|s| s.show_live(Some(paper.clone()))),
			Some(Change::Stopped(state)) => {
				for screen in &mut self.screens {
					if state == State::Paused {
						screen.shrink_live(&self.gpu)?;
					} else {
						screen.show_live(None);
						screen.flush(&self.gpu, &self.painter)?;
						self.dirty = true;
					}
				}
				live.release();
				self.screens[0].reclaim(&self.gpu)?;
			}
		}
		Ok(())
	}

	/// 有动态壁纸时，隔一会儿看分区是不是全都看不见，决定要不要取景。返回下次再看的时刻。
	fn look(&mut self) -> Option<f64> {
		let live = self.live.as_ref().filter(|l| l.state != State::Gone)?;
		let at = now();
		if at >= self.look_at {
			self.look_at = at + LOOK;
			let own: Vec<HWND> = self.screens.iter().flat_map(|s| [s.canvas, s.input]).collect();
			let covers = windows_above(&own);
			let hidden = live::locked() || self.screens.iter().all(|s| s.visible().iter().all(|&r| covered(r, &covers)));
			self.hidden_since = hidden.then(|| self.hidden_since.unwrap_or(at));
			live.want(self.hidden_since.is_none_or(|since| at - since < HIDDEN));
		}
		Some(self.look_at)
	}

	fn animating(&self) -> bool {
		now() < self.lively || self.drag.is_some() || self.tab_drag.is_some() || self.screens.iter().flat_map(|s| &s.fences).any(|f| f.roll.is_some() || f.scrolling.is_some())
	}

	fn set_running(&mut self, running: bool) {
		if self.running == running {
			return;
		}
		self.running = running;
		// 可变刷新率的屏幕平时会降频，动起来时请合成器跑满。
		let _ = unsafe { DCompositionBoostCompositorClock(running) };
		if !self.plain_priority {
			// 每次刷新只忙不到一毫秒，但要准时醒来。电脑忙的时候按普通优先级会排在别的程序后面。
			let _ = unsafe { SetThreadPriority(GetCurrentThread(), if running { THREAD_PRIORITY_HIGHEST } else { THREAD_PRIORITY_NORMAL }) };
		}
		if running {
			self.frames.start();
			self.received = 0;
		} else {
			log(format_args!("连续画面结束：处理后台结果 {} 条，{}", self.received, self.frames.summary()));
			if let Some(path) = &self.frame_file {
				let _ = self.frames.dump(path);
			}
		}
	}

	/// 等到一次合成之后，读最新的鼠标位置，画完一次提交。`waited` 是开始等的时刻。
	fn frame(&mut self, waited: f64) -> Result<()> {
		let woke = now();
		let (id, target) = compositor_frame();
		let input = now();
		self.follow(input);
		self.drag_tab(input)?;
		if let Some(d) = &self.drag {
			let screen = &mut self.screens[d.screen];
			let cursor = d.hand.at(input);
			let bounds = drag_bounds(screen, d, cursor);
			self.cursor = Some(cursor);
			if screen.fences[d.fence].bounds != bounds {
				screen.fences[d.fence].bounds = bounds;
				screen.mark(d.fence);
			}
			self.aim(cursor);
		}
		for screen in &mut self.screens {
			for i in 0..screen.fences.len() {
				let fence = &mut screen.fences[i];
				let Some(roll) = fence.roll else {
					continue;
				};
				let (height, finished) = roll.height(input);
				if finished {
					fence.roll = None;
				}
				if height != fence.height {
					fence.height = height;
					screen.mark(i);
				}
			}
		}
		self.scroll_step(input);
		self.receive(UPDATES_PER_FRAME)?;
		self.play()?;
		let committed = self.commit()?;
		self.frames.push(Frame { waited, woke, input, done: now(), id, target, committed });
		Ok(())
	}

	/// 推进滚动动画。
	fn scroll_step(&mut self, at: f64) {
		let mut moved = false;
		for screen in 0..self.screens.len() {
			for fence in 0..self.screens[screen].fences.len() {
				let f = &mut self.screens[screen].fences[fence];
				let Some(motion) = f.scrolling else {
					continue;
				};
				let (scroll, finished) = motion.height(at);
				if finished {
					f.scrolling = None;
				}
				if scroll != f.tab().scroll {
					f.tab_mut().scroll = scroll;
					let size = f.size();
					let body = self.screens[screen].metrics.body(size);
					self.refresh(screen, fence, Some(&[body]));
					moved = true;
				}
			}
		}
		// 鼠标没动，底下的图标换了。
		if moved {
			self.update_hover();
		}
	}

	/// 处理后台线程的结果，最多 `limit` 条。
	fn receive(&mut self, limit: usize) -> Result<()> {
		for _ in 0..limit {
			let Some(update) = self.watcher.as_ref().and_then(|w| w.updates.try_recv().ok()) else {
				return Ok(());
			};
			self.received += 1;
			match update {
				Update::Listing { group, entries } => {
					self.listing = true;
					let Some((screen, fence, tab)) = self.find_tab(group) else {
						continue;
					};
					let entry = |e: files::Entry| Item { name: e.name, path: Some(e.path), folder: e.folder, file: true, size: e.size, modified: Some(e.modified), ..Default::default() };
					let mut items: Vec<Item> = entries.into_iter().map(entry).collect();
					let settings = self.order_of(&self.screens[screen].fences[fence].tabs[tab].group);
					sorting::sort(&mut items, &settings.as_ref().map_or_else(Default::default, Into::into));
					// 原来就在的文件留着图标和选中状态，图标真变了会另外送来。
					self.replace_items(screen, fence, tab, items);
					self.update_hover();
				}
				Update::Icon { owner, path, size, key, pixels, tint } => {
					let place = self.painter.add_icon(size, key, &pixels, tint)?;
					let Owner::Group(group) = owner else {
						self.desk_icon(&path, size, place);
						continue;
					};
					let Some((screen, fence, tab)) = self.find_tab(group) else {
						continue;
					};
					let f = &mut self.screens[screen].fences[fence];
					let shown = tab == f.active;
					let items = &mut f.tabs[tab].group.items;
					// 取图标的时候文件可能已经没了。
					if let Some(index) = items.iter().position(|i| i.path.as_deref() == Some(&path))
						&& items[index].icon.replace(place) != Some(place)
						&& shown
					{
						let cell = self.cell(screen, fence, index);
						self.refresh(screen, fence, Some(&[cell]));
					}
				}
				Update::Desktop(turn, event) => self.told(turn, event),
				Update::Finished { kind, ok, seconds } => {
					match kind {
						Kind::Menu => {
							self.menus -= 1;
							if self.menus == 0 {
								self.open_menus.clear();
							}
							self.finished.0 += 1;
						}
						Kind::Transfer => self.finished.1 += 1,
					}
					self.finished.2 += usize::from(!ok);
					let name = if kind == Kind::Menu { "菜单" } else { "移动复制" };
					log(format_args!("{name}进程{}，从启动到退出 {seconds:.2} 秒", if ok { "正常结束" } else { "异常结束" }));
				}
				Update::Done { answered, loaded, failed, seconds } => {
					(self.answered, self.listing) = (answered, false);
					let waiting = self.loading();
					let mut used: HashSet<(i32, usize)> = self.desk_icons(waiting).into_iter().collect();
					let portals = self.screens.iter().flat_map(|s| s.fences.iter().flat_map(|f| &f.tabs).map(|t| (s.metrics.icon, t)));
					used.extend(portals.flat_map(|(size, t)| t.group.items.iter().filter_map(move |i| Some((size, i.icon?)))));
					self.painter.retain_icons(&used);
					// 测刷新时一秒好几次，只记第一次和出错的。
					if self.commits < 200 || failed > 0 {
						let files = self.tabs().map(|t| t.group.items.len()).sum::<usize>();
						log(format_args!("内容已更新：分区里共 {files} 个，{} 种图标，这次取了 {loaded} 个，失败 {failed} 个，用了 {seconds:.2} 秒", used.len()));
					}
				}
			}
		}
		Ok(())
	}

	/// 全部标签，包括不显示的。
	fn tabs(&self) -> impl Iterator<Item = &Tab> {
		self.screens.iter().flat_map(|s| &s.fences).flat_map(|f| &f.tabs)
	}

	/// 编号是 `number` 的标签在哪个显示器、第几个分区、第几个标签。删掉以后为空。
	fn find_tab(&self, number: usize) -> Option<(usize, usize, usize)> {
		let find = |s: &Screen| s.fences.iter().enumerate().find_map(|(i, f)| f.tabs.iter().position(|t| t.number == number).map(|t| (i, t)));
		self.screens.iter().enumerate().find_map(|(i, s)| find(s).map(|(f, t)| (i, f, t)))
	}

	/// 自动测试用的分区一定都在。
	fn locate(&self, number: usize) -> (usize, usize, usize) {
		self.find_tab(number).expect("合并和拆开都不会丢掉标签")
	}

	/// 一个图标当前的格子，坐标相对分区左上角，只算内容区以内。
	fn cell(&self, screen: usize, fence: usize, index: usize) -> Rect {
		let s = &self.screens[screen];
		let f = &s.fences[fence];
		s.metrics.cell(f.size().0, index).offset(0, -f.tab().scroll).intersect(s.metrics.body(f.size())).unwrap_or_default()
	}

	/// 一个分区的内容要重画，`None` 是整个。提交之前一起画。
	fn refresh(&mut self, screen: usize, fence: usize, dirty: Option<&[Rect]>) {
		self.dirty = true;
		self.screens[screen].mark_content(fence, dirty);
	}

	/// 算出玻璃这一刻的样子，连同之前画过的东西统一提交一次。没有变化就不提交。
	fn commit(&mut self) -> Result<bool> {
		let at = now();
		for i in 0..self.screens.len() {
			let over = self.fence_under_cursor(i);
			let screen = &mut self.screens[i];
			if screen.update_looks(&self.painter, at, self.cursor, over) {
				self.lively = at + LINGER;
			}
			self.dirty |= screen.flush(&self.gpu, &self.painter)?;
			// 分区一停下就要能点，不等玻璃的动效做完。拖动中途不用更新：鼠标已被捕获。
			if self.drag.is_none() && self.tab_drag.is_none() && screen.fences.iter().all(|f| f.roll.is_none()) {
				screen.update_region();
			}
		}
		if !self.dirty {
			return Ok(false);
		}
		unsafe { self.gpu.composition.Commit()? };
		if let Some(live) = &mut self.live {
			live.committed(now());
		}
		self.dirty = false;
		self.commits += 1;
		Ok(true)
	}

	/// 鼠标在这个显示器的哪个分区上。拖着分区时就是它。
	fn fence_under_cursor(&self, screen: usize) -> Option<usize> {
		let held = self.drag.as_ref().map(|d| (d.screen, d.fence)).or_else(|| self.tab_drag.as_ref().map(|t| (t.screen, t.fence)));
		if let Some((on, fence)) = held {
			return (on == screen).then_some(fence);
		}
		let window = self.pointer.map(|p| p.0).filter(|&w| w == self.screens[screen].input)?;
		match self.hit(window, self.cursor?)?.1 {
			Hit::Title(fence) | Hit::Chevron(fence) | Hit::Body(fence) => Some(fence),
			Hit::Desktop => None,
		}
	}

}

/// 演示内容或者测试文件夹的分区，按显示器轮流分，单屏时全在一屏。
fn demo_plans(options: &Options, monitors: &[Monitor], painter: &mut Painter, wic: &IWICImagingFactory) -> Result<Vec<Vec<Plan>>> {
	let mut groups = match &options.folder {
		Some(folder) => files::groups(folder, options.fences).map_err(|error| Error::new(HRESULT(0x8007_0003_u32 as i32), format!("读不了目录：{error}")))?,
		None => scene::demo(options.fences),
	};
	if groups.is_empty() {
		return Err(Error::new(HRESULT(0x8007_0003_u32 as i32), "目录下没有子文件夹"));
	}
	for (i, item) in groups.iter_mut().flat_map(|g| &mut g.items).enumerate() {
		item.icon = Some(painter.add_stock_icon(wic, i)?);
	}
	let own = |(i, monitor): (usize, &Monitor)| {
		let numbers = (i..groups.len()).step_by(monitors.len());
		let places = arrange(monitor.work, &Metrics::new(monitor.scale), numbers.len(), 4, 3);
		numbers.zip(places).map(|(number, bounds)| Plan { tabs: vec![Tab { number, group: std::mem::take(&mut groups[number]), scroll: 0 }], active: 0, bounds, collapsed: false }).collect()
	};
	Ok(monitors.iter().enumerate().map(own).collect())
}

fn wait_for_compositor() {
	// 返回值大于等于句柄数且不是超时，就是等到了合成器时钟；这里没有传句柄，成功时为 0。
	if unsafe { DCompositionWaitForCompositorClock(None, 100) } != 0 {
		let _ = unsafe { DwmFlush() };
	}
}
