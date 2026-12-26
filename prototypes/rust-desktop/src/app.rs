//! 窗口、消息循环、拖动和卷起，以及自动测量的步骤。

use std::cell::RefCell;
use std::collections::{HashSet, VecDeque};
use std::path::PathBuf;
use std::rc::Rc;

use windows::Win32::Foundation::{COLORREF, HANDLE, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::DirectComposition::{DCompositionBoostCompositorClock, DCompositionWaitForCompositorClock};
use windows::Win32::Graphics::Dwm::DwmFlush;
use windows::Win32::Graphics::Gdi::{EnumDisplayMonitors, GetMonitorInfoW, HDC, HMONITOR, MONITORINFO};
use windows::Win32::Graphics::Imaging::{CLSID_WICImagingFactory, IWICImagingFactory};
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};
use windows::Win32::System::Ole::{IDropTarget, OleInitialize};
use windows::Win32::System::SystemServices::{MK_CONTROL, MK_SHIFT};
use windows::Win32::System::Threading::{GetCurrentThread, SetThreadPriority, THREAD_PRIORITY_HIGHEST, THREAD_PRIORITY_NORMAL};
use windows::Win32::UI::Input::KeyboardAndMouse::{
	MOD_ALT, MOD_CONTROL, MOD_NOREPEAT, RegisterHotKey, ReleaseCapture, SetCapture, TME_LEAVE, TRACKMOUSEEVENT, TrackMouseEvent, VK_Q,
};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{BOOL, Error, HRESULT, Result, w};

use crate::content::Painter;
use crate::files::{self, Update, Watcher};
use crate::gpu::{DeviceOptions, Gpu, create_device};
use crate::jobs::{self, Kind, Menu};
use crate::metrics::{Frame, FrameLog, Memory, compositor_frame, cpu_seconds, largest_allocations, log, now, own_breakdown, process_age};
use crate::model::{Hit, Metrics, Point, Rect, Roll, arrange, circle, drag, hit_test};
use crate::scene::{self, Group, Item};
use crate::screen::{Screen, Setup};
use crate::transfer::{self, Action};
use crate::menu::Request;
use crate::{demo, helper, snapshot, wallpaper};

const HOTKEY: i32 = 1;

/// 鼠标离开窗口。常量在 `Win32_UI_Controls` 里，为它一个不值得多开一项。
const WM_MOUSELEAVE: u32 = 0x02A3;

/// 动画期间每次刷新最多处理几条后台结果，剩下的留给后面的帧。
const UPDATES_PER_FRAME: usize = 2;

/// 鼠标进了分区、停在图标上这么久，就提前准备右键菜单。快速划过的不算。
const DWELL: f64 = 0.05;

/// 弹出一个菜单以后过这么久，再准备下一个，不和它抢着出现。
const AFTER_SHOW: f64 = 0.3;

/// 准备好的菜单这么久没有用到就不要了，从鼠标最后一次在分区里移动算起。
const UNUSED: f64 = 30.0;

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
	/// 逐帧数据写到这个文件。
	pub frame_file: Option<PathBuf>,
	pub steps: VecDeque<Step>,
}

/// 自动测量的步骤，依次执行。
#[derive(Clone, Debug)]
pub enum Step {
	Wait(f64),
	/// 等到进程启动后的第几秒。
	Until(f64),
	Memory(&'static str),
	/// 拖动第几个分区，持续几秒，绕圈半径。
	Drag(usize, f64, f64),
	/// 所有分区依次卷起、展开，共几次。
	Roll(usize),
	/// 上下来回滚动第一个分区，共几格。
	Scroll(usize),
	/// 等文件夹列完、图标取完，最多等几秒。
	Loaded(f64),
	/// 在后台不停改动文件夹，持续几秒，不等它做完。
	Churn(f64),
	Act(Act),
	/// 等到符合预期，最多等几秒。
	Expect(Expect, f64),
	Idle(f64),
	/// 连续重画最上层分区并等显卡做完，量一帧的实际耗时。
	Bench(usize),
	CheckHit,
	Snapshot(PathBuf),
	Quit,
}

/// 模拟的一次操作，和真实操作一样经过窗口消息。分区和图标都用序号。
#[derive(Clone, Debug)]
pub enum Act {
	Hover(usize, usize),
	Leave,
	Click(usize, usize, bool),
	ClickBlank(usize),
	DoubleClick(usize, usize),
	Wheel(usize, i32),
	/// 按住标题栏，把分区拖开这么远再松手。
	DragBy(usize, i32, i32),
	/// 在第几个分区的文件夹里新建、改名、删除一个文件。
	Create(usize, &'static str),
	Rename(usize, &'static str, &'static str),
	Delete(usize, &'static str),
	/// 在图标上按右键弹出菜单，最后一项是菜单进程要做的事，见 `menu` 里的说明。
	Menu(usize, usize, &'static str),
	/// 在图标上按下右键，先不松开。
	MenuDown(usize, usize),
	/// 不要准备好的菜单，下一次从头来。
	Forget,
	/// 结束准备好的菜单进程，界面不知道。
	Kill,
	/// 记一行说明。
	Note(&'static str),
	/// 在后台一个接一个地弹出几次菜单，不等它做完。
	Menus(usize),
	/// 在分区的文件夹里生成一个这么多 MB 的文件。
	Fill(usize, &'static str, u64),
	/// 把一个分区里的文件拖到另一个分区。
	Drop { from: usize, name: &'static str, to: usize, copy: bool, release: bool },
}

#[derive(Clone, Debug)]
pub enum Expect {
	Hover(Option<(usize, usize)>),
	Selected(Vec<(usize, usize)>),
	/// 滚到了顶端，或者底端。
	Top(usize),
	Bottom(usize),
	Has(usize, &'static str),
	Lacks(usize, &'static str),
	Opened(usize),
	/// 结束了几个菜单进程、几个移动复制进程，其中几个没有正常结束。
	Finished { menus: usize, transfers: usize, failed: usize },
}

enum Task {
	None,
	Until(f64),
	Sampling { label: &'static str, left: u32, next: f64, max: Memory },
	Dragging { until: f64 },
	Rolling { left: usize, next: f64 },
	Scrolling { left: usize, total: usize, next: f64 },
	Loading { until: f64 },
	Expecting { what: Expect, since: f64, until: f64 },
	Idling { until: f64, commits: u64, moves: u64, cpu: f64, from: f64 },
}

#[derive(Clone, Copy)]
enum Event {
	Move(HWND, Point),
	Leave,
	/// 最后一项是有没有按住 Ctrl。
	Down(HWND, Point, bool),
	Wheel(HWND, Point, i32),
	Up(Point),
	ContextDown(HWND, Point),
	/// 右键松开，最后一项是有没有按住 Shift。
	Context(HWND, Point, bool),
	DoubleClick(HWND, Point),
	Lost,
	Quit,
}

thread_local! {
	/// 窗口过程可能在本程序调用系统接口的半途被重入，所以只排队，回到消息循环再处理。
	static EVENTS: RefCell<VecDeque<Event>> = const { RefCell::new(VecDeque::new()) };
}

struct Dragging {
	screen: usize,
	fence: usize,
	origin: Rect,
	from: Point,
	/// 自动测试时按轨迹移动，不读真实鼠标：开始的时刻和半径。
	scripted: Option<(f64, f64)>,
}

/// 在图标上按下了左键，还没有松开。
struct Press {
	window: HWND,
	from: Point,
	target: (usize, usize, usize),
	/// 按下的是已经选中的图标。可能是要拖走全部选中的，松开时没有拖才只选它一个。
	deferred: bool,
}

/// 处理完消息之后，消息循环接着做什么。拖放期间系统会反过来调用本程序，所以要先放开 `App` 再做。
enum Next {
	Again,
	Quit,
	/// 等到有消息、有后台结果，或者过了这么多毫秒。
	Wait(u32, Option<HANDLE>),
	/// 从这个窗口拖出这些文件。
	DragOut(HWND, Vec<PathBuf>),
	/// 自动测试：把文件拖到第一个窗口的这个位置。
	Simulate { paths: Vec<PathBuf>, at: Point, copy: bool, release: bool },
}

/// 自动拖动的速度，单位像素每秒。240 Hz 下每次刷新走 5 像素。
const SCRIPT_SPEED: f64 = 1200.0;

pub struct App {
	gpu: Gpu,
	painter: Painter,
	screens: Vec<Screen>,
	drag: Option<Dragging>,
	script_radius: Option<f64>,
	watcher: Option<Watcher>,
	/// 后台还有没取完的图标。
	loading: bool,
	/// 鼠标最后的位置，滚动时底下的图标换了，要重新判断停在谁上面。
	pointer: Option<(HWND, Point)>,
	/// 鼠标停在哪个显示器、哪个分区。
	hover: Option<(usize, usize)>,
	/// 隔离桌面上没有真实鼠标，也不真的打开文件。
	isolated: bool,
	opened: usize,
	press: Option<Press>,
	/// 拖着文件停在哪个显示器、哪个分区上面。
	target: Option<(usize, usize)>,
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
	task: Task,
	steps: VecDeque<Step>,
	quit: bool,
}

/// 桌面上方第一个窗口是谁，只查不显示任何窗口。用来在真实桌面上预先核对层级。
pub fn describe_place() -> String {
	let Some(window) = window_above_desktop() else {
		return "没有找到桌面窗口".to_owned();
	};
	if window == HWND_TOP {
		return "桌面上方只有置顶窗口，会放在普通窗口的最上层".to_owned();
	}
	let mut name = [0u16; 128];
	let length = unsafe { GetClassNameW(window, &mut name) } as usize;
	format!("会插在 {window:?}（类名 {}）下面", String::from_utf16_lossy(&name[..length]))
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
				unsafe { MsgWaitForMultipleObjectsEx(ready.as_ref().map(std::slice::from_ref), timeout, QS_ALLINPUT, MWMO_INPUTAVAILABLE) };
			}
			Next::DragOut(window, paths) => {
				if let Err(error) = transfer::drag_out(window, &paths) {
					log(format_args!("拖出文件失败：{error}"));
				}
			}
			Next::Simulate { paths, at, copy, release } => transfer::simulate(&targets[0], &paths, at, copy, release)?,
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
		let (device, context) = create_device(options.device)?;
		stage("Direct3D 设备");
		let gpu = Gpu::new(device, context, options.device)?;
		stage("着色器和 DirectComposition");
		let wic: IWICImagingFactory = unsafe { CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)? };
		let mut monitors = monitors()?;
		if options.split {
			monitors = monitors.into_iter().flat_map(|m| halves(&m)).collect();
		}
		register_classes()?;
		let mut painter = Painter::new(&gpu, monitors[0].scale)?;
		let mut groups = match &options.folder {
			Some(folder) => files::groups(folder, options.fences).map_err(|error| Error::new(HRESULT(0x8007_0003_u32 as i32), format!("读不了目录：{error}")))?,
			None => scene::demo(options.fences),
		};
		if groups.is_empty() {
			return Err(Error::new(HRESULT(0x8007_0003_u32 as i32), "目录下没有子文件夹"));
		}
		for (i, item) in groups.iter_mut().flat_map(|g| &mut g.items).enumerate() {
			item.icon = Some(painter.add_stock_icon(&wic, i)?);
		}
		let folders: Vec<PathBuf> = groups.iter().filter_map(|g| g.folder.clone()).collect();
		stage("Direct2D、DirectWrite 和图标");
		let mut screens: Vec<Screen> = Vec::new();
		for (i, monitor) in monitors.iter().enumerate() {
			let metrics = Metrics::new(monitor.scale);
			// 分区按显示器轮流分，单屏时全在这一屏。
			let numbers = (i..groups.len()).step_by(monitors.len());
			let places = arrange(monitor.work, &metrics, numbers.len(), 4, 3);
			let empty = || Group { title: String::new(), folder: None, items: Vec::new() };
			let own = numbers.zip(places).map(|(n, place)| (n, std::mem::replace(&mut groups[n], empty()), place)).collect();
			let paper = wallpaper::load(&gpu, &wic, monitor.area)?;
			stage("壁纸");
			let (canvas, input) = create_windows(monitor.area)?;
			let setup = Setup { canvas, input, area: monitor.area, work: monitor.work, metrics };
			screens.push(Screen::new(&gpu, &painter, setup, paper, own)?);
			stage("分区");
		}
		unsafe { gpu.composition.Commit()? };
		for screen in &screens {
			for window in [screen.canvas, screen.input] {
				unsafe { SetWindowPos(window, Some(HWND_TOP), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_SHOWWINDOW)? };
			}
		}
		stage("显示窗口");
		if !options.isolated {
			let modifiers = MOD_CONTROL | MOD_ALT | MOD_NOREPEAT;
			if let Err(error) = unsafe { RegisterHotKey(None, HOTKEY, modifiers, u32::from(VK_Q.0)) } {
				// 没有退出办法就不能留在桌面上。
				log(format_args!("退出快捷键 Ctrl+Alt+Q 注册失败，程序退出：{error}"));
				return Err(error);
			}
		}
		let watcher = if folders.is_empty() { None } else { Some(files::watch(folders, screens[0].metrics.icon)?) };
		log(format_args!(
			"启动完成：{} 个显示器，{} 个分区，{}，设备选项 {:?}",
			screens.len(),
			screens.iter().map(|s| s.fences.len()).sum::<usize>(),
			if watcher.is_some() { "内容在后台读取".to_owned() } else { format!("{} 个图标", painter.icons.len()) },
			options.device,
		));
		Ok(Self {
			gpu,
			painter,
			screens,
			drag: None,
			script_radius: None,
			loading: watcher.is_some(),
			watcher,
			pointer: None,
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
			task: Task::None,
			steps: options.steps,
			quit: false,
		})
	}

	/// 走一步：处理后台结果、测量步骤和一帧动画，返回接着做什么。
	fn step(&mut self) -> Result<Next> {
		// 没有动画时先收后台结果，测量步骤才看得到最新的状态。动画期间由每一帧来收。
		if !self.animating() {
			self.receive(usize::MAX)?;
			self.commit()?;
		}
		let deadline = self.advance()?;
		if self.quit {
			log("退出");
			return Ok(Next::Quit);
		}
		if let Some(next) = self.next.take() {
			return Ok(next);
		}
		if self.animating() {
			self.set_running(true);
			wait_for_compositor();
			self.frame()?;
			return Ok(Next::Again);
		}
		self.set_running(false);
		for screen in &mut self.screens {
			screen.release_below(&self.gpu)?;
		}
		// 没有动画时阻塞到有消息、有后台结果，或者测量步骤、准备菜单到点，不定时唤醒。
		let deadline = [deadline, self.tend_menu()].into_iter().flatten().reduce(f64::min);
		let timeout = deadline.map_or(u32::MAX, |at| ((at - now()).max(0.0) * 1000.0).ceil() as u32);
		Ok(Next::Wait(timeout, self.watcher.as_ref().map(|w| w.ready)))
	}

	fn animating(&self) -> bool {
		self.drag.is_some() || self.screens.iter().flat_map(|s| &s.fences).any(|f| f.roll.is_some() || f.scrolling.is_some())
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
			// 拖动中途不更新可点范围：鼠标已被捕获，不需要。
			for screen in &self.screens {
				screen.update_region();
			}
		}
	}

	/// 等到一次合成之后，读最新的鼠标位置，画完一次提交。
	fn frame(&mut self) -> Result<()> {
		let woke = now();
		let (id, target) = compositor_frame();
		let mut changed: Vec<Vec<usize>> = vec![Vec::new(); self.screens.len()];
		let input = now();
		if let Some(d) = &self.drag {
			let screen = &mut self.screens[d.screen];
			let bounds = drag_bounds(screen, d, d.cursor(input));
			if screen.fences[d.fence].bounds != bounds {
				screen.fences[d.fence].bounds = bounds;
				changed[d.screen].push(d.fence);
			}
		}
		for (screen, changed) in self.screens.iter_mut().zip(&mut changed) {
			for (i, fence) in screen.fences.iter_mut().enumerate() {
				let Some(roll) = fence.roll else {
					continue;
				};
				let (height, finished) = roll.height(input);
				if finished {
					fence.roll = None;
				}
				if height != fence.height {
					fence.height = height;
					if !changed.contains(&i) {
						changed.push(i);
					}
				}
			}
		}
		self.scroll_step(input)?;
		self.receive(UPDATES_PER_FRAME)?;
		self.repaint(&changed)?;
		let committed = self.commit()?;
		self.frames.push(Frame { woke, input, done: now(), id, target, committed });
		Ok(())
	}

	/// 推进滚动动画。
	fn scroll_step(&mut self, at: f64) -> Result<()> {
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
				if scroll != f.scroll {
					f.scroll = scroll;
					let size = f.size();
					let body = self.screens[screen].metrics.body(size);
					self.refresh(screen, fence, Some(&[body]))?;
					moved = true;
				}
			}
		}
		// 鼠标没动，底下的图标换了。
		if moved { self.update_hover() } else { Ok(()) }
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
					self.loading = true;
					let (screen, fence) = self.locate(group);
					let s = &mut self.screens[screen];
					let f = &mut s.fences[fence];
					let mut old: Vec<Item> = std::mem::take(&mut f.group.items);
					// 原来就在的文件留着图标和选中状态，图标真变了会另外送来。
					f.group.items = entries
						.into_iter()
						.map(|e| match old.iter().position(|o| o.path.as_deref() == Some(&e.path)) {
							Some(i) => Item { name: e.name, ..old.swap_remove(i) },
							None => Item { name: e.name, path: Some(e.path), icon: None, selected: false },
						})
						.collect();
					let most = s.metrics.max_scroll(f.size(), f.group.items.len());
					if f.scroll > most || f.scrolling.is_some_and(|m| m.to > most) {
						f.scrolling = None;
						f.scroll = f.scroll.min(most);
					}
					f.hover = None;
					if self.hover == Some((screen, fence)) {
						self.hover = None;
					}
					self.refresh(screen, fence, None)?;
					self.update_hover()?;
				}
				Update::Icon { group, path, key, pixels } => {
					let (screen, fence) = self.locate(group);
					let place = self.painter.add_icon(key, &pixels)?;
					let f = &mut self.screens[screen].fences[fence];
					// 取图标的时候文件可能已经没了。
					if let Some(index) = f.group.items.iter().position(|i| i.path.as_deref() == Some(&path))
						&& f.group.items[index].icon.replace(place) != Some(place)
					{
						let cell = self.cell(screen, fence, index);
						self.refresh(screen, fence, Some(&[cell]))?;
					}
				}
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
				Update::Done { loaded, failed, seconds } => {
					let used: HashSet<usize> = self.screens.iter().flat_map(|s| &s.fences).flat_map(|f| &f.group.items).filter_map(|i| i.icon).collect();
					self.painter.icons.retain(&used);
					self.loading = false;
					// 测刷新时一秒好几次，只记第一次和出错的。
					if self.commits < 200 || failed > 0 {
						let files = self.screens.iter().flat_map(|s| &s.fences).map(|f| f.group.items.len()).sum::<usize>();
						log(format_args!("文件夹已更新：共 {files} 个文件，{} 种图标，这次取了 {loaded} 个，失败 {failed} 个，用了 {seconds:.2} 秒", used.len()));
					}
				}
			}
		}
		Ok(())
	}

	/// 第几个分区在哪个显示器、是那里的第几个。
	fn locate(&self, group: usize) -> (usize, usize) {
		let find = |s: &Screen| s.fences.iter().position(|f| f.number == group);
		self.screens.iter().enumerate().find_map(|(i, s)| find(s).map(|f| (i, f))).expect("后台线程只会给出已有的分区")
	}

	/// 一个图标当前的格子，坐标相对分区左上角，只算内容区以内。
	fn cell(&self, screen: usize, fence: usize, index: usize) -> Rect {
		let s = &self.screens[screen];
		let f = &s.fences[fence];
		s.metrics.cell(f.size().0, index).offset(0, -f.scroll).intersect(s.metrics.body(f.size())).unwrap_or_default()
	}

	/// 重画一个分区的内容，`None` 是整个。提交另外做。
	fn refresh(&mut self, screen: usize, fence: usize, dirty: Option<&[Rect]>) -> Result<()> {
		let dragging = self.drag.as_ref().filter(|d| d.screen == screen).map(|d| d.fence);
		self.dirty = true;
		self.screens[screen].refresh_content(&self.gpu, &self.painter, fence, dirty, dragging)
	}

	/// 重画列出的分区的玻璃和位置。提交另外做。
	fn repaint(&mut self, changed: &[Vec<usize>]) -> Result<()> {
		for (i, changed) in changed.iter().enumerate() {
			if !changed.is_empty() {
				let dragging = self.drag.as_ref().filter(|d| d.screen == i).map(|d| d.fence);
				self.screens[i].repaint(&self.gpu, &self.painter, changed, dragging)?;
				self.dirty = true;
			}
		}
		Ok(())
	}

	fn repaint_one(&mut self, screen: usize, changed: Vec<usize>) -> Result<()> {
		let mut all = vec![Vec::new(); self.screens.len()];
		all[screen] = changed;
		self.repaint(&all)
	}

	/// 画过的东西统一提交一次。没有画过就不提交。
	fn commit(&mut self) -> Result<bool> {
		if !self.dirty {
			return Ok(false);
		}
		unsafe { self.gpu.composition.Commit()? };
		self.dirty = false;
		self.commits += 1;
		Ok(true)
	}

	/// 按鼠标当前的位置更新悬停的图标，只重画换掉的和新的两格。
	fn update_hover(&mut self) -> Result<()> {
		let found = self.pointer.filter(|_| self.drag.is_none()).and_then(|(window, point)| self.item_under(window, point));
		let before = self.hover.and_then(|(s, f)| self.screens[s].fences[f].hover.map(|i| (s, f, i)));
		if found == before {
			return Ok(());
		}
		self.hover = found.map(|(s, f, _)| (s, f));
		(self.hover_since, self.prepared) = (now(), false);
		for (target, hover) in [(before, None), (found, found.map(|f| f.2))] {
			if let Some((screen, fence, index)) = target {
				self.screens[screen].fences[fence].hover = hover;
				let cell = self.cell(screen, fence, index);
				self.refresh(screen, fence, Some(&[cell]))?;
			}
		}
		Ok(())
	}

	/// 这个位置上的图标：显示器、分区、第几个。
	fn item_under(&self, window: HWND, point: Point) -> Option<(usize, usize, usize)> {
		let (screen, Hit::Body(fence)) = self.hit(window, point)? else {
			return None;
		};
		let s = &self.screens[screen];
		let f = &s.fences[fence];
		let local = Point { x: point.x - f.bounds.left, y: point.y - f.bounds.top };
		s.metrics.item_at(f.size(), f.group.items.len(), f.scroll, local).map(|i| (screen, fence, i))
	}

	/// 选中一个图标，其余取消。`add` 为真时只切换这一个。`None` 是全部取消。
	fn select(&mut self, target: Option<(usize, usize, usize)>, add: bool) -> Result<()> {
		for screen in 0..self.screens.len() {
			for fence in 0..self.screens[screen].fences.len() {
				let mut dirty = Vec::new();
				for index in 0..self.screens[screen].fences[fence].group.items.len() {
					let hit = target == Some((screen, fence, index));
					let item = &mut self.screens[screen].fences[fence].group.items[index];
					let selected = if add { item.selected != hit } else { hit };
					if item.selected != selected {
						item.selected = selected;
						dirty.push(self.cell(screen, fence, index));
					}
				}
				if !dirty.is_empty() {
					self.refresh(screen, fence, Some(&dirty))?;
				}
			}
		}
		Ok(())
	}

	/// 滚动 `delta`，正数往上，一格滚轮是 120。
	fn wheel(&mut self, window: HWND, point: Point, delta: i32) -> Result<()> {
		let Some((screen, Hit::Body(fence))) = self.hit(window, point) else {
			return Ok(());
		};
		let s = &mut self.screens[screen];
		let f = &mut s.fences[fence];
		let most = s.metrics.max_scroll(f.size(), f.group.items.len());
		// 连着滚时从上次的目标接着算，不丢格数。
		let target = f.scrolling.map_or(f.scroll, |m| m.to);
		let to = (target - delta * s.metrics.cell_height / WHEEL_DELTA as i32).clamp(0, most);
		if to != target {
			f.scrolling = Some(Roll { from: f.scroll, to, start: now() });
		}
		Ok(())
	}

	/// 按着图标移动得够远，就开始拖出文件。
	fn start_drag_out(&mut self, point: Point) -> Result<()> {
		let Some(press) = &self.press else {
			return Ok(());
		};
		let (dx, dy) = unsafe { (GetSystemMetrics(SM_CXDRAG), GetSystemMetrics(SM_CYDRAG)) };
		if (point.x - press.from.x).abs() <= dx && (point.y - press.from.y).abs() <= dy {
			return Ok(());
		}
		let (window, (screen, fence, _)) = (press.window, press.target);
		self.press = None;
		let paths = self.selected_paths(screen, fence);
		if !paths.is_empty() {
			// 接下来鼠标归系统的拖放管，收不到移动和离开。
			self.pointer = None;
			self.update_hover()?;
			self.next = Some(Next::DragOut(window, paths));
		}
		Ok(())
	}

	fn selected_paths(&self, screen: usize, fence: usize) -> Vec<PathBuf> {
		self.screens[screen].fences[fence].group.items.iter().filter(|i| i.selected).filter_map(|i| i.path.clone()).collect()
	}

	/// 弹出右键菜单。点的图标没有选中时先只选它。
	fn context_menu(&mut self, window: HWND, point: Point, extended: bool) -> Result<()> {
		let started = now();
		self.close_menus();
		let Some(target @ (screen, fence, index)) = self.item_under(window, point) else {
			return Ok(());
		};
		if !self.screens[screen].fences[fence].group.items[index].selected {
			self.select(Some(target), false)?;
		}
		let paths = self.selected_paths(screen, fence);
		if !paths.is_empty() {
			let probe = std::mem::take(&mut self.probe).to_owned();
			self.prepare_menu(Some(target), true);
			if let Some(menu) = self.ready_menu.take() {
				self.menus += 1;
				menu.show(Request { point, extended, started, probe, paths });
				self.open_menus.push(menu);
				// 接着准备下一个，连着点也不用等。
				(self.prepare_at, self.prepared, self.moved) = (Some(started + AFTER_SHOW), false, started);
			}
		}
		Ok(())
	}

	/// 没有准备好的菜单进程就启动一个，再让它先加载这个图标的菜单。
	fn prepare_menu(&mut self, target: Option<(usize, usize, usize)>, urgent: bool) {
		let Some(watcher) = &self.watcher else {
			return;
		};
		self.prepare_at = None;
		let paths = target.map_or(Vec::new(), |(screen, fence, index)| {
			let item = &self.screens[screen].fences[fence].group.items[index];
			if item.selected { self.selected_paths(screen, fence) } else { item.path.iter().cloned().collect() }
		});
		let menu = self.ready_menu.get_or_insert_with(|| Menu::start(watcher.reporter.clone()));
		menu.load(paths, urgent);
		self.prepared = target.is_some();
	}

	/// 鼠标进了分区就启动菜单进程，停在哪个图标上就先加载哪个的，太久没用就不要了。返回下次要看的时刻。
	fn tend_menu(&mut self) -> Option<f64> {
		let at = now();
		let target = self.hover.and_then(|(s, f)| self.screens[s].fences[f].hover.map(|i| (s, f, i)));
		if self.ready_menu.is_none() {
			let start = self.prepare_at?;
			if at < start {
				return Some(start);
			}
			// 正好停在图标上，就直接加载它的。
			self.prepare_menu(target.filter(|_| at >= self.hover_since + DWELL), false);
		}
		let unused = self.moved + UNUSED;
		if at >= unused {
			self.ready_menu = None;
			return None;
		}
		if target.is_none() || self.prepared {
			return Some(unused);
		}
		if at < self.hover_since + DWELL {
			return Some(self.hover_since + DWELL);
		}
		self.prepare_menu(target, false);
		Some(unused)
	}

	fn close_menus(&self) {
		self.open_menus.iter().for_each(Menu::close);
	}

	/// 拖着文件停在这个位置时，松手会放进哪个分区的哪个文件夹。
	pub fn folder_at(&self, window: HWND, point: Point) -> Option<((usize, usize), PathBuf)> {
		let (screen, Hit::Title(fence) | Hit::Chevron(fence) | Hit::Body(fence)) = self.hit(window, point)? else {
			return None;
		};
		self.screens[screen].fences[fence].group.folder.clone().map(|folder| ((screen, fence), folder))
	}

	/// 换一个分区高亮，马上提交：系统拖放期间没有别的机会。
	pub fn highlight(&mut self, target: Option<(usize, usize)>) -> Result<()> {
		if self.target == target {
			return Ok(());
		}
		for (changed, on) in [(self.target, false), (target, true)] {
			if let Some((screen, fence)) = changed {
				self.screens[screen].fences[fence].target = on;
				self.refresh(screen, fence, None)?;
			}
		}
		self.target = target;
		self.commit().map(|_| ())
	}

	pub fn transfer(&mut self, action: Action, folder: PathBuf, paths: Vec<PathBuf>) {
		if let Some(watcher) = &self.watcher {
			jobs::transfer(action, folder, paths, watcher.reporter.clone());
		}
	}

	fn double_click(&mut self, window: HWND, point: Point) -> Result<()> {
		if let Some((screen, Hit::Title(fence))) = self.hit(window, point) {
			return self.toggle(screen, fence);
		}
		if let Some((screen, fence, index)) = self.item_under(window, point)
			&& let Some(path) = self.screens[screen].fences[fence].group.items[index].path.clone()
		{
			self.opened += 1;
			// 自动测试不启动任何文件。
			if !self.isolated
				&& let Err(error) = helper::open(&path)
			{
				log(format_args!("打开文件失败：{error}"));
			}
		}
		Ok(())
	}

	fn handle_events(&mut self) -> Result<()> {
		while let Some(event) = EVENTS.with_borrow_mut(VecDeque::pop_front) {
			match event {
				Event::Move(window, point) => {
					// 隔离桌面上鼠标其实不在窗口里，登记以后会马上收到离开。
					if !self.isolated {
						let mut track = TRACKMOUSEEVENT { cbSize: size_of::<TRACKMOUSEEVENT>() as u32, dwFlags: TME_LEAVE, hwndTrack: window, dwHoverTime: 0 };
						let _ = unsafe { TrackMouseEvent(&mut track) };
					}
					self.pointer = Some((window, point));
					self.moves += 1;
					self.moved = now();
					if self.watcher.is_some() && self.ready_menu.is_none() {
						self.prepare_at.get_or_insert(self.moved + DWELL);
					}
					self.update_hover()?;
					self.start_drag_out(point)?;
				}
				Event::Leave => {
					self.pointer = None;
					self.moves += 1;
					if self.menus == 0 {
						self.prepare_at = None;
					}
					self.update_hover()?;
				}
				Event::Down(window, point, add) => self.press(window, point, add)?,
				Event::Wheel(window, point, delta) => self.wheel(window, point, delta)?,
				Event::Up(point) => self.release(Some(point))?,
				Event::ContextDown(window, point) => {
					if let Some(target) = self.item_under(window, point) {
						self.moved = now();
						self.prepare_menu(Some(target), true);
					}
				}
				Event::Context(window, point, extended) => self.context_menu(window, point, extended)?,
				Event::DoubleClick(window, point) => self.double_click(window, point)?,
				Event::Lost => self.release(None)?,
				Event::Quit => self.quit = true,
			}
		}
		// 动画期间留给下一帧一起提交，每次刷新只提交一次。
		if !self.animating() {
			self.commit()?;
		}
		Ok(())
	}

	fn hit(&self, window: HWND, point: Point) -> Option<(usize, Hit)> {
		let index = self.screens.iter().position(|s| s.input == window)?;
		let screen = &self.screens[index];
		Some((index, hit_test(&screen.order, &screen.visible(), &screen.metrics, point)))
	}

	fn press(&mut self, window: HWND, point: Point, add: bool) -> Result<()> {
		self.close_menus();
		let Some((screen, hit)) = self.hit(window, point) else {
			return Ok(());
		};
		let (Hit::Title(fence) | Hit::Chevron(fence) | Hit::Body(fence)) = hit else {
			return Ok(());
		};
		let affected = self.screens[screen].bring_to_front(fence)?;
		self.repaint_one(screen, affected)?;
		match hit {
			Hit::Title(_) => {
				let scripted = self.script_radius.take().map(|radius| (now(), radius));
				if scripted.is_none() {
					unsafe { SetCapture(window) };
				}
				let origin = self.screens[screen].fences[fence].bounds;
				self.drag = Some(Dragging { screen, fence, origin, from: point, scripted });
				self.update_hover()?;
			}
			Hit::Chevron(_) => self.toggle(screen, fence)?,
			Hit::Body(_) => {
				let item = self.item_under(window, point);
				let selected = item.is_some_and(|(s, f, i)| self.screens[s].fences[f].group.items[i].selected);
				if let Some(target) = item {
					// 捕获鼠标，拖出分区以后也收得到移动。
					if !self.isolated {
						unsafe { SetCapture(window) };
					}
					self.press = Some(Press { window, from: point, target, deferred: selected && !add });
				}
				// 按住 Ctrl 点空白处不改变选中。
				if (item.is_some() || !add) && !(selected && !add) {
					self.select(item, add)?;
				}
			}
			Hit::Desktop => {}
		}
		Ok(())
	}

	/// 结束拖动。松开时按松开的位置落定，而不是当时的鼠标位置。
	fn release(&mut self, point: Option<Point>) -> Result<()> {
		if let Some(press) = self.press.take()
			&& point.is_some()
		{
			let _ = unsafe { ReleaseCapture() };
			if press.deferred {
				self.select(Some(press.target), false)?;
			}
		}
		let Some(d) = self.drag.take() else {
			return Ok(());
		};
		if d.scripted.is_none() {
			let _ = unsafe { ReleaseCapture() };
		}
		let screen = &mut self.screens[d.screen];
		if let Some(point) = point {
			screen.fences[d.fence].bounds = drag_bounds(screen, &d, point);
		}
		// 拖动时的高光要去掉，位置没变也重画一次。
		self.repaint_one(d.screen, vec![d.fence])
	}

	fn toggle(&mut self, screen: usize, fence: usize) -> Result<()> {
		let s = &mut self.screens[screen];
		let title = s.metrics.title;
		let f = &mut s.fences[fence];
		f.collapsed = !f.collapsed;
		let to = if f.collapsed { title } else { f.bounds.height() };
		f.roll = Some(Roll { from: f.height, to, start: now() });
		// 箭头换个方向，和动画的第一帧一起提交。
		self.refresh(screen, fence, None)
	}

	/// 推进自动测量，返回下一次需要醒来的时刻。
	fn advance(&mut self) -> Result<Option<f64>> {
		loop {
			let at = now();
			match &mut self.task {
				Task::None => {
					let Some(step) = self.steps.pop_front() else {
						return Ok(None);
					};
					self.begin(step)?;
					if self.quit {
						return Ok(None);
					}
				}
				Task::Until(until) => {
					if at < *until {
						return Ok(Some(*until));
					}
					self.task = Task::None;
				}
				Task::Sampling { label, left, next, max } => {
					if at < *next {
						return Ok(Some(*next));
					}
					let mut sample = Memory::sample();
					(sample.video, sample.shared_video) = self.gpu.video_memory();
					*max = max.max(sample);
					*left -= 1;
					*next = at + 1.0;
					if *left == 0 {
						log(format_args!("内存（{label}，5 次最大值）：{max}"));
						log(format_args!("内存构成：{}", own_breakdown()));
						log(format_args!("最大的普通分配：{} MB", largest_allocations()));
						self.task = Task::None;
					}
				}
				Task::Dragging { until } => {
					if at < *until {
						return Ok(Some(*until));
					}
					if let Some(d) = &self.drag {
						// 和真实操作一样经过窗口消息松开。
						let point = d.cursor(at);
						post(&self.screens[d.screen], WM_LBUTTONUP, point)?;
					} else {
						self.script_radius = None;
						log("自动拖动没有开始，这一段的数据无效");
					}
					self.task = Task::Until(at + 0.3);
				}
				Task::Rolling { left, next } => {
					if at < *next {
						return Ok(Some(*next));
					}
					if *left == 0 {
						self.task = Task::None;
						continue;
					}
					*left -= 1;
					*next = at + 0.4;
					let turn = *left;
					let screen = &self.screens[0];
					let fence = &screen.fences[turn % screen.fences.len()];
					let button = screen.metrics.chevron(fence.bounds.width());
					let point = Point { x: fence.bounds.left + (button.left + button.right) / 2, y: fence.bounds.top + button.bottom / 2 };
					let index = turn % screen.fences.len();
					if hit_test(&screen.order, &screen.visible(), &screen.metrics, point) == Hit::Chevron(index) {
						post(screen, WM_LBUTTONDOWN, point)?;
					} else {
						// 箭头被别的分区压住时点不到，直接切换。
						self.toggle(0, index)?;
					}
				}
				Task::Scrolling { left, total, next } => {
					if at < *next {
						return Ok(Some(*next));
					}
					if *left == 0 {
						self.task = Task::None;
						continue;
					}
					// 两格往下、两格往上，一直连着滚，不会滚到头就停。
					let delta = if (*total - *left) / 2 % 2 == 0 { -1 } else { 1 };
					*left -= 1;
					*next = at + 0.15;
					self.act(&Act::Wheel(0, delta))?;
				}
				Task::Loading { until } => {
					if self.loading && at < *until {
						return Ok(Some(*until));
					}
					if self.loading {
						log("文件夹没有在限定时间内读完");
					}
					self.task = Task::None;
				}
				Task::Expecting { what, since, until } => {
					let (what, since, until) = (what.clone(), *since, *until);
					let met = self.meets(&what);
					if !met && at < until {
						return Ok(Some(until));
					}
					let took = (at - since) * 1000.0;
					log(format_args!("操作检查{}：{what:?}，{took:.0} 毫秒", if met { "通过" } else { "不符" }));
					self.task = Task::None;
				}
				Task::Idling { until, commits, moves, cpu, from } => {
					if at < *until {
						return Ok(Some(*until));
					}
					let used = cpu_seconds() - *cpu;
					log(format_args!(
						"静止 {:.1} 秒：提交 {} 次，CPU {:.1} 毫秒，相当于单核的 {:.4}%，期间收到鼠标消息 {} 次{}",
						at - *from,
						self.commits - *commits,
						used * 1000.0,
						used / (at - *from) * 100.0,
						self.moves - *moves,
						if self.moves == *moves { "" } else { "，有人碰过鼠标，这一段不算" },
					));
					self.task = Task::None;
				}
			}
		}
	}

	fn begin(&mut self, step: Step) -> Result<()> {
		let at = now();
		self.task = match step {
			Step::Wait(seconds) => Task::Until(at + seconds),
			Step::Until(age) => Task::Until(at + (age - process_age()).max(0.0)),
			Step::Memory(label) => Task::Sampling { label, left: 5, next: at, max: Memory::default() },
			Step::Drag(target, seconds, radius) => {
				let target = target % self.screens[0].fences.len();
				let bounds = self.screens[0].fences[target].bounds;
				let point = Point { x: bounds.left + bounds.width() / 3, y: bounds.top + self.screens[0].metrics.title / 2 };
				let screen = &self.screens[0];
				if hit_test(&screen.order, &screen.visible(), &screen.metrics, point) != Hit::Title(target) {
					// 标题栏被别的分区压住时点不到，先提到最上层。
					let affected = self.screens[0].bring_to_front(target)?;
					self.repaint_one(0, affected)?;
					self.commit()?;
				}
				log(format_args!("自动拖动「{}」{seconds} 秒，半径 {radius} 像素", self.screens[0].fences[target].group.title));
				self.script_radius = Some(radius);
				post(&self.screens[0], WM_LBUTTONDOWN, point)?;
				Task::Dragging { until: at + seconds }
			}
			Step::Roll(times) => {
				log(format_args!("自动卷起和展开，共 {times} 次"));
				Task::Rolling { left: times, next: at }
			}
			Step::Scroll(times) => {
				log(format_args!("自动滚动第一个分区，共 {times} 格"));
				Task::Scrolling { left: times, total: times, next: at }
			}
			Step::Loaded(seconds) => Task::Loading { until: at + seconds },
			Step::Churn(seconds) => {
				if let Some(folders) = self.own_folders() {
					log(format_args!("在后台不停改动文件夹，持续 {seconds} 秒"));
					demo::churn(folders, seconds);
				}
				Task::None
			}
			Step::Act(act) => {
				self.act(&act)?;
				Task::None
			}
			Step::Expect(what, seconds) => Task::Expecting { what, since: at, until: at + seconds },
			Step::Idle(seconds) => Task::Idling { until: at + seconds, commits: self.commits, moves: self.moves, cpu: cpu_seconds(), from: at },
			Step::Bench(times) => {
				self.bench(times)?;
				Task::None
			}
			Step::CheckHit => {
				self.check_hit();
				Task::None
			}
			Step::Snapshot(path) => {
				for (i, screen) in self.screens.iter().enumerate() {
					let path = path.with_extension(format!("{i}.png"));
					snapshot::save(&self.gpu, &screen.compose(&self.gpu, &self.painter)?, &path)?;
					snapshot::capture(screen.canvas, screen.area.width(), screen.area.height(), &path.with_extension("window.png"))?;
					log(format_args!("画面已存到 {}", path.display()));
				}
				Task::None
			}
			Step::Quit => {
				self.quit = true;
				Task::None
			}
		};
		Ok(())
	}

	/// 测试文件夹里各分区的目录。不是本程序生成的就不许改动，返回空。
	fn own_folders(&self) -> Option<Vec<PathBuf>> {
		let mut fences: Vec<&crate::screen::Fence> = self.screens.iter().flat_map(|s| &s.fences).collect();
		fences.sort_by_key(|f| f.number);
		let folders: Vec<PathBuf> = fences.iter().filter_map(|f| f.group.folder.clone()).collect();
		let own = folders.first().and_then(|f| f.parent()).is_some_and(demo::is_demo);
		if !own {
			log("不是 --make-folder 生成的测试文件夹，跳过改动文件的步骤");
		}
		own.then_some(folders)
	}

	/// 要用到菜单进程和拖放的操作。不是这类操作时返回假。
	fn act_on_files(&mut self, act: &Act) -> Result<bool> {
		let (Act::Menu(..) | Act::Menus(_) | Act::Fill(..) | Act::Drop { .. }) = act else {
			return Ok(false);
		};
		if let Act::Menu(_, _, probe) = act {
			// 消息在 `act` 里发。
			self.probe = probe;
			return Ok(false);
		}
		let Some(folders) = self.own_folders() else {
			return Ok(true);
		};
		match *act {
			Act::Menus(times) => {
				let first = std::fs::read_dir(&folders[0]).ok().and_then(|f| f.flatten().next()).map(|f| f.path());
				if let (Some(path), Some(watcher)) = (first, &self.watcher) {
					self.menus += times;
					let request = move || Request { point: Point { x: 40, y: 1400 }, extended: false, started: now(), probe: "close".to_owned(), paths: vec![path.clone()] };
					jobs::repeat_menu(times, request, watcher.reporter.clone());
				}
			}
			Act::Fill(fence, name, size) => {
				let made = std::fs::File::create(folders[fence].join(name)).and_then(|f| f.set_len(size << 20));
				if let Err(error) = made {
					log(format_args!("操作检查不符：生成大文件失败，{error}"));
				}
			}
			Act::Drop { from, name, to, copy, release } => {
				// 目标可能被前面拖动过的分区压住，先提到最上层。
				let affected = self.screens[0].bring_to_front(to)?;
				self.repaint_one(0, affected)?;
				let bounds = self.screens[0].fences[to].visible();
				let at = Point { x: (bounds.left + bounds.right) / 2, y: (bounds.top + bounds.bottom) / 2 };
				self.next = Some(Next::Simulate { paths: vec![folders[from].join(name)], at, copy, release });
			}
			_ => {}
		}
		Ok(true)
	}

	/// 执行一次模拟的操作。
	fn act(&mut self, act: &Act) -> Result<()> {
		if self.act_on_files(act)? {
			return Ok(());
		}
		let screen = &self.screens[0];
		let middle = |r: Rect| Point { x: (r.left + r.right) / 2, y: (r.top + r.bottom) / 2 };
		let on = |fence: usize, item: usize| {
			let (cell, bounds) = (middle(self.cell(0, fence, item)), screen.fences[fence].bounds);
			Point { x: bounds.left + cell.x, y: bounds.top + cell.y }
		};
		match *act {
			Act::DragBy(fence, x, y) => {
				let bounds = screen.fences[fence].bounds;
				let from = Point { x: bounds.left + bounds.width() / 3, y: bounds.top + screen.metrics.title / 2 };
				post(screen, WM_LBUTTONDOWN, from)?;
				post(screen, WM_LBUTTONUP, Point { x: from.x + x, y: from.y + y })
			}
			Act::MenuDown(fence, item) => post(screen, WM_RBUTTONDOWN, on(fence, item)),
			Act::Forget => {
				(self.ready_menu, self.prepare_at) = (None, None);
				Ok(())
			}
			Act::Kill => {
				self.ready_menu.iter().for_each(Menu::kill);
				Ok(())
			}
			Act::Note(text) => {
				log(text);
				Ok(())
			}
			Act::Hover(fence, item) => post(screen, WM_MOUSEMOVE, on(fence, item)),
			Act::Leave => unsafe { PostMessageW(Some(screen.input), WM_MOUSELEAVE, WPARAM(0), LPARAM(0)) },
			Act::Click(fence, item, add) => {
				post_with(screen, WM_LBUTTONDOWN, if add { MK_CONTROL.0 as usize } else { 0 }, on(fence, item))?;
				post(screen, WM_LBUTTONUP, on(fence, item))
			}
			Act::ClickBlank(fence) => {
				// 左下角的内边距里没有图标。
				let r = screen.fences[fence].visible();
				post(screen, WM_LBUTTONDOWN, Point { x: r.left + 3, y: r.bottom - 20 })
			}
			Act::Menu(fence, item, _) => {
				post(screen, WM_RBUTTONDOWN, on(fence, item))?;
				post(screen, WM_RBUTTONUP, on(fence, item))
			}
			Act::Menus(_) | Act::Fill(..) | Act::Drop { .. } => Ok(()),
			Act::DoubleClick(fence, item) => post(screen, WM_LBUTTONDBLCLK, on(fence, item)),
			Act::Wheel(fence, notches) => {
				let point = middle(screen.fences[fence].visible());
				let keys = ((notches * WHEEL_DELTA as i32) << 16) as u32 as usize;
				// 滚轮消息带的是屏幕坐标，和其他鼠标消息不同。
				let position = (point.x as u16 as u32 | (point.y as u16 as u32) << 16) as isize;
				unsafe { PostMessageW(Some(screen.input), WM_MOUSEWHEEL, WPARAM(keys), LPARAM(position)) }
			}
			Act::Create(..) | Act::Rename(..) | Act::Delete(..) => {
				let Some(folders) = self.own_folders() else {
					return Ok(());
				};
				let result = match *act {
					Act::Create(fence, name) => std::fs::write(folders[fence].join(name), ""),
					Act::Rename(fence, from, to) => std::fs::rename(folders[fence].join(from), folders[fence].join(to)),
					Act::Delete(fence, name) => std::fs::remove_file(folders[fence].join(name)),
					_ => Ok(()),
				};
				if let Err(error) = result {
					log(format_args!("操作检查不符：{act:?} 失败，{error}"));
				}
				Ok(())
			}
		}
	}

	fn meets(&self, what: &Expect) -> bool {
		let fences = &self.screens[0].fences;
		// 比较文件名而不是显示名，显示名会按系统设置隐藏扩展名。
		let has = |fence: usize, name: &str| fences[fence].group.items.iter().any(|i| i.icon.is_some() && i.path.as_ref().is_some_and(|p| p.ends_with(name)));
		match what {
			Expect::Hover(at) => self.hover.and_then(|(_, f)| fences[f].hover.map(|i| (f, i))) == *at,
			Expect::Selected(list) => {
				let selected = fences.iter().enumerate().flat_map(|(f, fence)| fence.group.items.iter().enumerate().filter(|(_, i)| i.selected).map(move |(i, _)| (f, i)));
				selected.eq(list.iter().copied())
			}
			Expect::Top(fence) => fences[*fence].scrolling.is_none() && fences[*fence].scroll == 0,
			Expect::Bottom(fence) => {
				let f = &fences[*fence];
				f.scrolling.is_none() && f.scroll > 0 && f.scroll == self.screens[0].metrics.max_scroll(f.size(), f.group.items.len())
			}
			Expect::Has(fence, name) => has(*fence, name),
			Expect::Lacks(fence, name) => !has(*fence, name),
			Expect::Opened(times) => self.opened == *times,
			Expect::Finished { menus, transfers, failed } => self.finished == (*menus, *transfers, *failed),
		}
	}

	/// 量最上层分区一帧的耗时：重画玻璃、复制、提交，并等显卡做完。
	fn bench(&mut self, times: usize) -> Result<()> {
		let top = *self.screens[0].order.last().expect("至少有一个分区");
		self.gpu.finish()?;
		let mut worst: f64 = 0.0;
		let start = now();
		for _ in 0..times {
			let at = now();
			self.screens[0].repaint(&self.gpu, &self.painter, &[top], Some(top))?;
			self.gpu.finish()?;
			worst = worst.max(now() - at);
		}
		let mean = (now() - start) / times as f64;
		log(format_args!("单帧耗时（含等显卡做完，{times} 次）：平均 {:.3} 毫秒，最大 {:.3} 毫秒", mean * 1000.0, worst * 1000.0));
		Ok(())
	}

	/// 检查鼠标命中：分区内归本程序，投影、圆角外和空白处归下面的窗口。
	fn check_hit(&self) {
		let mut failures = 0;
		let mut total = 0;
		let mut expect = |name: &str, x: i32, y: i32, screen: &Screen, own: Option<usize>| {
			// 本该落空的位置可能正好压着别的分区。落在别的分区边上时圆角说不准，跳过。
			let point = Point { x, y };
			let covered = screen.visible().iter().any(|r| r.contains(point));
			let inside = screen.visible().iter().any(|r| r.inflate(-12).contains(point));
			if own.is_none() && covered != inside && name != "圆角外" {
				return;
			}
			let ours = own.is_some() || inside;
			total += 1;
			let found = unsafe { WindowFromPoint(POINT { x, y }) };
			if (found == screen.input) != ours || found == screen.canvas {
				failures += 1;
				let got = if found == screen.input { "鼠标窗口" } else if found == screen.canvas { "画面窗口" } else { "别的窗口" };
				let near: Vec<Rect> = screen.visible().into_iter().filter(|r| r.inflate(2).contains(point)).collect();
				log(format_args!("命中检查不符：{name}（{x}, {y}）得到{got}，附近的分区 {near:?}"));
			}
		};
		for screen in &self.screens {
			for (i, fence) in screen.fences.iter().enumerate() {
				let r = fence.visible();
				expect("标题", r.left + r.width() / 2, r.top + 5, screen, Some(i));
				expect("右下内侧", r.right - 12, r.bottom - 12, screen, Some(i));
				expect("圆角外", r.left, r.top, screen, None);
				expect("投影", r.left + r.width() / 2, r.bottom + 6, screen, None);
				if fence.collapsed {
					expect("卷起后的原内容区", r.left + r.width() / 2, r.bottom + 100, screen, None);
				}
			}
			let r = screen.work;
			expect("空白", r.right - 20, r.bottom - 20, screen, None);
		}
		log(format_args!("命中检查：{total} 处，{failures} 处不符"));
	}
}

impl Dragging {
	fn cursor(&self, at: f64) -> Point {
		if let Some((start, radius)) = self.scripted {
			let moved = circle(at - start, radius, SCRIPT_SPEED);
			return Point { x: self.from.x + moved.x, y: self.from.y + moved.y };
		}
		let mut point = POINT::default();
		let _ = unsafe { GetCursorPos(&mut point) };
		Point { x: point.x, y: point.y }
	}
}

fn drag_bounds(screen: &Screen, d: &Dragging, to: Point) -> Rect {
	let others: Vec<Rect> = screen.fences.iter().enumerate().filter(|&(i, _)| i != d.fence).map(|(_, f)| f.visible()).collect();
	let m = &screen.metrics;
	// 自动测试时不吸附，保证每次刷新都有位移。
	let threshold = if d.scripted.is_some() { 0 } else { m.snap };
	drag(d.origin, d.from, to, screen.work, &others, m.gap, threshold)
}

fn wait_for_compositor() {
	// 返回值大于等于句柄数且不是超时，就是等到了合成器时钟；这里没有传句柄，成功时为 0。
	if unsafe { DCompositionWaitForCompositorClock(None, 100) } != 0 {
		let _ = unsafe { DwmFlush() };
	}
}

fn post(screen: &Screen, message: u32, point: Point) -> Result<()> {
	post_with(screen, message, 0, point)
}

fn post_with(screen: &Screen, message: u32, keys: usize, point: Point) -> Result<()> {
	let (x, y) = (point.x - screen.area.left, point.y - screen.area.top);
	let position = (x as u16 as u32 | (y as u16 as u32) << 16) as isize;
	unsafe { PostMessageW(Some(screen.input), message, WPARAM(keys), LPARAM(position)) }
}

struct Monitor {
	area: Rect,
	work: Rect,
	scale: f32,
}

fn monitors() -> Result<Vec<Monitor>> {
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

const fn rect(r: RECT) -> Rect {
	Rect { left: r.left, top: r.top, right: r.right, bottom: r.bottom }
}

fn halves(monitor: &Monitor) -> [Monitor; 2] {
	let middle = monitor.area.left + monitor.area.width() / 2;
	[(monitor.area.left, middle), (middle, monitor.area.right)].map(|(left, right)| Monitor {
		area: Rect { left, right, ..monitor.area },
		work: Rect { left, right, ..monitor.work },
		scale: monitor.scale,
	})
}

fn register_classes() -> Result<()> {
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

type WindowProcedure = unsafe extern "system" fn(HWND, u32, WPARAM, LPARAM) -> LRESULT;

/// 画面和鼠标分在两个窗口里：窗口区域会连同画面一起裁掉，合在一起时外投影要么显示不出来，要么挡住桌面的点击。
fn create_windows(area: Rect) -> Result<(HWND, HWND)> {
	let base = WS_EX_NOREDIRECTIONBITMAP | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE;
	unsafe {
		let instance = GetModuleHandleW(None)?.into();
		let create = |style, class| CreateWindowExW(style, class, w!("格律 Rust 原型"), WS_POPUP, area.left, area.top, area.width(), area.height(), None, None, Some(instance), None);
		let canvas = create(base | WS_EX_LAYERED | WS_EX_TRANSPARENT, w!("PartitaRustCanvas"))?;
		SetLayeredWindowAttributes(canvas, COLORREF(0), 255, LWA_ALPHA)?;
		Ok((canvas, create(base, w!("PartitaRustInput"))?))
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
	match message {
		WM_MOUSEMOVE => EVENTS.with_borrow_mut(|events| {
			// 只留最新的位置，免得积压。
			events.pop_back_if(|last| matches!(last, Event::Move(..)));
			events.push_back(Event::Move(window, point()));
		}),
		WM_MOUSELEAVE => push(Event::Leave),
		// 滚轮带的是屏幕坐标，不用换算。
		WM_MOUSEWHEEL => push(Event::Wheel(window, Point { x: raw.x, y: raw.y }, i32::from((wparam.0 >> 16) as i16))),
		WM_LBUTTONDOWN => push(Event::Down(window, point(), wparam.0 & MK_CONTROL.0 as usize != 0)),
		WM_LBUTTONDBLCLK => push(Event::DoubleClick(window, point())),
		WM_LBUTTONUP => push(Event::Up(point())),
		WM_RBUTTONDOWN => push(Event::ContextDown(window, point())),
		WM_RBUTTONUP => push(Event::Context(window, point(), wparam.0 & MK_SHIFT.0 as usize != 0)),
		WM_CAPTURECHANGED => push(Event::Lost),
		// 点击不抢前台，也不改变层级。
		WM_MOUSEACTIVATE => return LRESULT(MA_NOACTIVATE as isize),
		_ => return unsafe { common(window, message, wparam, lparam) },
	}
	LRESULT(0)
}

unsafe fn common(window: HWND, message: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
	match message {
		WM_WINDOWPOSCHANGING => {
			let position = unsafe { &mut *(lparam.0 as *mut WINDOWPOS) };
			if !position.flags.contains(SWP_NOZORDER)
				&& let Some(above) = window_above_desktop()
			{
				position.hwndInsertAfter = above;
			}
			LRESULT(0)
		}
		WM_CLOSE => {
			EVENTS.with_borrow_mut(|events| events.push_back(Event::Quit));
			LRESULT(0)
		}
		_ => unsafe { DefWindowProcW(window, message, wparam, lparam) },
	}
}

/// 紧挨在桌面上方的那个窗口。插在它后面，就正好压在桌面之上、所有应用之下。
///
/// 隔离桌面上没有资源管理器，返回 `None`，保持调用方给的位置。
fn window_above_desktop() -> Option<HWND> {
	unsafe {
		let mut window = GetShellWindow();
		if window.is_invalid() {
			return None;
		}
		loop {
			window = GetWindow(window, GW_HWNDPREV).ok()?;
			let mut name = [0u16; 32];
			let length = GetClassNameW(window, &mut name) as usize;
			let name = String::from_utf16_lossy(&name[..length]);
			// 桌面的工作窗口也算桌面。本程序自己的窗口和看不见的窗口不能当参照。
			if IsWindowVisible(window).as_bool() && name != "WorkerW" && !name.starts_with("PartitaRust") {
				let style = GetWindowLongPtrW(window, GWL_EXSTYLE) as u32;
				// 上面只剩置顶窗口时插在它后面会跟着变成置顶，改为普通窗口的最上层，同样紧挨桌面。
				return Some(if style & WS_EX_TOPMOST.0 != 0 { HWND_TOP } else { window });
			}
		}
	}
}
