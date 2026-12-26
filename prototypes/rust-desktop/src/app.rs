//! 窗口、消息循环、拖动和卷起，以及自动测量的步骤。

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
use crate::files::{self, Update, Watcher};
use crate::gpu::{DeviceOptions, Gpu, Wallpaper, create_device};
use crate::jobs::{self, Kind, Menu};
use crate::live::{self, Change, Live, Source, State};
use crate::metrics::{Frame, FrameLog, Memory, compositor_frame, cpu_seconds, exact_cpu_seconds, largest_allocations, log, now, own_breakdown, process_age};
use crate::content::Highlight;
use crate::model::{Hit, Metrics, Point, Rect, Roll, Spot, arrange, circle, covered, detached, drag, hit_test, merge_target};
use crate::motion::{self, Look, approach};
use crate::scene::{self, Group, Item, Tab};
use crate::screen::{Screen, Setup};
use crate::transfer::{self, Action};
use crate::menu::Request;
use crate::{demo, film, helper, snapshot, wallpaper};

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

/// 鼠标停下、动效做完以后再多醒这么久。鼠标消息隔几毫秒才来一条，不能刚睡下又被叫醒。
const LINGER: f64 = 0.05;

/// 鼠标不在分区里时收不到它的消息，隔这么久看一眼有没有靠近。
const GLANCE: f64 = 0.1;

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
	/// 按住第几个分区的标题或标签拖到一个地方再松手，持续几秒。最后一项是有没有按住 Shift。
	Carry(usize, Place, f64, bool),
	/// 同上，不按 Shift，拖到以后不松手，用来看拖动中的画面。
	Hold(usize, Place, f64),
	/// 来回切换第一组标签，量从换标签到画好的耗时，共几次。
	Switch(usize),
	/// 所有分区依次卷起、展开，共几次。
	Roll(usize),
	/// 上下来回滚动第一个分区，共几格。
	Scroll(usize),
	/// 鼠标每毫秒动一下，走几秒，可以同时每秒点几下。只在第几个分区里走，不给就划过整个屏幕。
	Wander(Option<usize>, f64, u32),
	/// 先等动效做完，再看接下来几秒里是不是一次也没有提交。
	Quiet(f64, f64),
	/// 每种动效摆一个固定的样子，各存一张画面。
	Poses(PathBuf),
	/// 等文件夹列完、图标取完，最多等几秒。
	Loaded(f64),
	/// 在后台不停改动文件夹，持续几秒，不等它做完。
	Churn(f64),
	Act(Act),
	/// 等到符合预期，最多等几秒。
	Expect(Expect, f64),
	Idle(f64),
	/// 播放动态壁纸，看这几秒里跟上了多少帧、花了多少 CPU。
	Play(f64),
	/// 同一张图，比较取景得到的和直接当壁纸用的画出来差多少。
	SameGlass,
	/// 连续重画最上层分区并等显卡做完，量一帧的实际耗时。
	Bench(usize),
	CheckHit,
	Snapshot(PathBuf),
	Quit,
}

/// 拖到哪里。
#[derive(Clone, Copy, Debug)]
pub enum Place {
	/// 第几个分区的标签上。没有合并时是标题栏正中。
	Tab(usize),
	/// 离按下的地方这么远。
	By(i32, i32),
}

/// 模拟的一次操作，和真实操作一样经过窗口消息。分区和图标都用序号，分区合并以后序号不变。
#[derive(Clone, Debug)]
pub enum Act {
	Hover(usize, usize),
	Leave,
	/// 鼠标停在分区左边外面，隔这么远。
	Near(usize, i32),
	/// 从现在起数每个分区的玻璃画了几次。
	Count,
	Click(usize, usize, bool),
	ClickBlank(usize),
	DoubleClick(usize, usize),
	Wheel(usize, i32),
	/// 按住标题栏，把分区拖开这么远再松手。
	DragBy(usize, i32, i32),
	/// 点第几个分区的标签。没有合并时是点标题栏正中。
	Tab(usize),
	/// 点第几个分区的卷起按钮。
	Toggle(usize),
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
	/// 动态壁纸开始或者退出，只对测试画面有效。
	Film(bool),
	/// 用一个窗口从右边起盖住屏幕的百分之几，零是拿走。只在隔离桌面上做。
	Cover(i32),
	/// 记一行说明。
	Note(&'static str),
	/// 在后台一个接一个地弹出几次菜单，不等它做完。
	Menus(usize),
	/// 在分区的文件夹里生成一个这么多 MB 的文件。
	Fill(usize, &'static str, u64),
	/// 把一个分区里的文件拖到另一个分区。目标是不显示的标签时，放到它的标签上。
	Drop { from: usize, name: &'static str, to: usize, copy: bool, release: bool },
}

#[derive(Clone, Debug)]
pub enum Expect {
	Hover(Option<(usize, usize)>),
	Selected(Vec<(usize, usize)>),
	/// 合并在一起的分区，按标签顺序，最后一项是当前标签。
	Group(&'static [usize], usize),
	/// 分区有没有卷起。
	Collapsed(usize, bool),
	/// 滚到了顶端，或者底端。
	Top(usize),
	Bottom(usize),
	Has(usize, &'static str),
	Lacks(usize, &'static str),
	Opened(usize),
	/// 动态壁纸的状态。
	Live(State),
	/// 分区玻璃的样子，中间一项是说明。
	Look(usize, &'static str, fn(&Look) -> bool),
	/// 从 `Act::Count` 起，重画过玻璃的正好是这些分区。
	Painted(&'static [usize]),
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
	/// 最后一项是开始时提交过几次、内容重画过几块。
	Quieting { from: f64, until: f64, start: Option<(u64, u64)> },
	Playing { until: f64, from: f64, commits: u64, contents: u64, cpu: (f64, f64), sent: u64, frame: u64 },
	Idling { until: f64, commits: u64, moves: u64, cpu: f64, from: f64 },
}

#[derive(Clone, Copy)]
enum Event {
	Move(HWND, Point),
	Leave,
	Down(HWND, Point, MODIFIERKEYS_FLAGS),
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
	/// 按下的是第几个标签，没有拖动时就切到它。
	tab: usize,
	/// 松手会合并到哪个分区。
	merge: Option<usize>,
	hand: Hand,
}

/// 按住 Shift 拖着一个标签，还没有离开标题栏。
struct TabDrag {
	screen: usize,
	fence: usize,
	tab: usize,
	hand: Hand,
}

/// 鼠标的位置从哪里来。自动测试时按轨迹移动，不读真实鼠标。
#[derive(Clone, Copy)]
enum Hand {
	Real,
	/// 从 `from` 开始绕圈。
	Circle { start: f64, from: Point, radius: f64 },
	/// 用 `seconds` 秒匀速走到 `to`，然后停住。
	Line { start: f64, from: Point, to: Point, seconds: f64 },
}

impl Hand {
	const fn real(&self) -> bool {
		matches!(self, Self::Real)
	}

	fn at(&self, time: f64) -> Point {
		match *self {
			Self::Real => {
				let mut point = POINT::default();
				let _ = unsafe { GetCursorPos(&mut point) };
				Point { x: point.x, y: point.y }
			}
			Self::Circle { start, from, radius } => {
				let moved = circle(time - start, radius, SCRIPT_SPEED);
				Point { x: from.x + moved.x, y: from.y + moved.y }
			}
			Self::Line { start, from, to, seconds } => {
				let part = ((time - start) / seconds).clamp(0.0, 1.0);
				let along = |a: i32, b: i32| a + (f64::from(b - a) * part).round() as i32;
				Point { x: along(from.x, to.x), y: along(from.y, to.y) }
			}
		}
	}
}

/// 拖着文件停在哪个显示器、哪个分区的哪里。
pub type Target = (usize, usize, Highlight);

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
	Wait(u32, Vec<HANDLE>),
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
	/// 后台还有没取完的图标。
	loading: bool,
	/// 鼠标最后的位置，滚动时底下的图标换了，要重新判断停在谁上面。
	pointer: Option<(HWND, Point)>,
	/// 鼠标的屏幕位置，玻璃的光跟着它走。离分区远的时候为空。
	cursor: Option<Point>,
	/// 到这个时刻之前一直按每次刷新醒来，玻璃的动效没做完就往后延。
	lively: f64,
	/// 下次看鼠标有没有靠近分区的时刻。
	glance_at: f64,
	/// 鼠标停在哪个显示器、哪个分区。
	hover: Option<(usize, usize)>,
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
				unsafe { MsgWaitForMultipleObjectsEx(Some(&ready), timeout, QS_ALLINPUT, MWMO_INPUTAVAILABLE) };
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
			let own = numbers.zip(places).map(|(n, place)| (Tab { number: n, group: std::mem::replace(&mut groups[n], empty()), scroll: 0 }, place)).collect();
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
		let source = options.live.unwrap_or(if options.isolated { Source::Off } else { Source::Desktop });
		let live = live::watch(source, options.live_interval.unwrap_or(live::INTERVAL), &gpu.device, monitors.iter().map(|m| m.area).reduce(Rect::union).unwrap_or_default())?;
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
			tab_drag: None,
			script: None,
			live,
			source,
			look_at: 0.0,
			hidden_since: None,
			cover: None,
			loading: watcher.is_some(),
			watcher,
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
		})
	}

	/// 走一步：处理后台结果、测量步骤和一帧动画，返回接着做什么。
	fn step(&mut self) -> Result<Next> {
		// 没有动画时先收后台结果，测量步骤才看得到最新的状态。动画期间由每一帧来收。
		if !self.animating() {
			self.receive(usize::MAX)?;
			self.play()?;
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
		let deadline = [deadline, self.tend_menu(), glance, look].into_iter().flatten().reduce(f64::min);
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

	/// 真实鼠标在分区上或附近时，每一帧都读最新的位置。
	fn follow(&mut self, at: f64) {
		if self.isolated || (self.pointer.is_none() && self.cursor.is_none()) {
			return;
		}
		let cursor = Some(Hand::Real.at(at)).filter(|&p| self.pointer.is_some() || self.nearby(p));
		if cursor != self.cursor {
			self.cursor = cursor;
			self.lively = at + LINGER;
		}
	}

	/// 鼠标不在分区里时，隔一会儿看它有没有靠近。
	fn glance(&mut self) {
		let at = now();
		if self.isolated || self.pointer.is_some() || self.cursor.is_some() || at < self.glance_at {
			return;
		}
		self.glance_at = at + GLANCE;
		let point = Hand::Real.at(at);
		if self.nearby(point) {
			self.cursor = Some(point);
			self.lively = at + LINGER;
		}
	}

	/// 这个位置近得能让哪个分区先亮起来，并且露着的是桌面，不是盖在上面的窗口。
	fn nearby(&self, point: Point) -> bool {
		self.screens.iter().any(|s| s.visible().iter().any(|&r| approach(r, point, s.metrics.scale) > 0.0)) && over_desktop(point)
	}

	/// 按住 Shift 拖着标签：在标题栏里就换顺序，离开得够远就拆出来，接着当普通分区拖。
	fn drag_tab(&mut self, at: f64) -> Result<()> {
		let Some(t) = &mut self.tab_drag else {
			return Ok(());
		};
		let cursor = t.hand.at(at);
		let s = &mut self.screens[t.screen];
		let f = &mut s.fences[t.fence];
		let title = s.metrics.title;
		if f.bounds.with_height(title).inflate(title).contains(cursor) {
			let to = s.metrics.tab_at(f.bounds.width(), f.tabs.len(), cursor.x - f.bounds.left);
			if to != t.tab {
				f.move_tab(t.tab, to);
				t.tab = to;
				let (screen, fence) = (t.screen, t.fence);
				let area = Rect::new(0, 0, f.bounds.width(), title);
				self.refresh(screen, fence, Some(&[area]));
			}
			return Ok(());
		}
		let origin = detached(s.work, f.size(), title, cursor);
		let fence = s.detach(&self.gpu, t.fence, t.tab, origin)?;
		self.drag = Some(Dragging { screen: t.screen, fence, origin, from: cursor, tab: 0, merge: None, hand: t.hand });
		self.tab_drag = None;
		self.dirty = true;
		Ok(())
	}

	/// 拖着分区时，看松手会不会合并，换掉标题栏上的提示。
	fn aim(&mut self, cursor: Point) {
		let Some(d) = &mut self.drag else {
			return;
		};
		// 绕圈的自动拖动只看画面，不合并。
		if matches!(d.hand, Hand::Circle { .. }) {
			return;
		}
		let s = &self.screens[d.screen];
		let found = merge_target(&s.order, &s.visible(), &s.metrics, cursor, d.fence);
		let before = std::mem::replace(&mut d.merge, found);
		if found == before {
			return;
		}
		let screen = d.screen;
		for (fence, highlight) in [(before, None), (found, Some(Highlight::Merge))] {
			if let Some(fence) = fence {
				self.hint_merge(screen, fence, highlight);
			}
		}
	}

	/// 换掉一个标题栏上的提示。
	fn hint_merge(&mut self, screen: usize, fence: usize, highlight: Option<Highlight>) {
		let s = &mut self.screens[screen];
		s.fences[fence].highlight = highlight;
		let area = Rect::new(0, 0, s.fences[fence].bounds.width(), s.metrics.title);
		self.refresh(screen, fence, Some(&[area]));
	}

	/// 换到第几个标签，新旧内容在同一次提交里换掉。
	fn switch_tab(&mut self, screen: usize, fence: usize, tab: usize) {
		let f = &mut self.screens[screen].fences[fence];
		if f.active == tab {
			return;
		}
		f.activate(tab);
		// 正滑到一半时从当时的位置接着滑。
		f.motion.slide(f.look.capsule, now());
		self.refresh(screen, fence, None);
		self.update_hover();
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
					self.loading = true;
					let (screen, fence, tab) = self.locate(group);
					let s = &mut self.screens[screen];
					let f = &mut s.fences[fence];
					let size = f.size();
					let t = &mut f.tabs[tab];
					let mut old: Vec<Item> = std::mem::take(&mut t.group.items);
					// 原来就在的文件留着图标和选中状态，图标真变了会另外送来。
					t.group.items = entries
						.into_iter()
						.map(|e| match old.iter().position(|o| o.path.as_deref() == Some(&e.path)) {
							Some(i) => Item { name: e.name, ..old.swap_remove(i) },
							None => Item { name: e.name, path: Some(e.path), icon: None, selected: false },
						})
						.collect();
					let most = s.metrics.max_scroll(size, t.group.items.len());
					t.scroll = t.scroll.min(most);
					// 不显示的标签没有画面，切过去时再画。
					if tab != f.active {
						continue;
					}
					f.scrolling.take_if(|m| m.to > most);
					f.hover = None;
					if self.hover == Some((screen, fence)) {
						self.hover = None;
					}
					self.refresh(screen, fence, None);
					self.update_hover();
				}
				Update::Icon { group, path, key, pixels, tint } => {
					let (screen, fence, tab) = self.locate(group);
					let place = self.painter.add_icon(key, &pixels, tint)?;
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
					let used: HashSet<usize> = self.tabs().flat_map(|t| &t.group.items).filter_map(|i| i.icon).collect();
					self.painter.icons.retain(&used);
					self.loading = false;
					// 测刷新时一秒好几次，只记第一次和出错的。
					if self.commits < 200 || failed > 0 {
						let files = self.tabs().map(|t| t.group.items.len()).sum::<usize>();
						log(format_args!("文件夹已更新：共 {files} 个文件，{} 种图标，这次取了 {loaded} 个，失败 {failed} 个，用了 {seconds:.2} 秒", used.len()));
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

	/// 第几个分区在哪个显示器、现在是那里第几个分区的第几个标签。
	fn locate(&self, number: usize) -> (usize, usize, usize) {
		let find = |s: &Screen| s.fences.iter().enumerate().find_map(|(i, f)| f.tabs.iter().position(|t| t.number == number).map(|t| (i, t)));
		self.screens.iter().enumerate().find_map(|(i, s)| find(s).map(|(f, t)| (i, f, t))).expect("合并和拆开都不会丢掉标签")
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

	/// 按鼠标当前的位置更新悬停的图标，只重画换掉的和新的两格。
	fn update_hover(&mut self) {
		let idle = self.drag.is_none() && self.tab_drag.is_none();
		let found = self.pointer.filter(|_| idle).and_then(|(window, point)| self.spot_under(window, point));
		let before = self.hover.and_then(|(s, f)| self.screens[s].fences[f].hover.map(|i| (s, f, i)));
		if found == before {
			return;
		}
		self.hover = found.map(|(s, f, _)| (s, f));
		(self.hover_since, self.prepared) = (now(), false);
		for (target, hover) in [(before, None), (found, found.map(|f| f.2))] {
			if let Some((screen, fence, spot)) = target {
				let s = &mut self.screens[screen];
				let f = &mut s.fences[fence];
				f.hover = hover;
				let area = match spot {
					Spot::Tab(index) => s.metrics.tab(f.bounds.width(), f.tabs.len(), index),
					Spot::Item(index) => self.cell(screen, fence, index),
				};
				self.refresh(screen, fence, Some(&[area]));
			}
		}
	}

	/// 这个位置上的标签或图标。没有合并的分区，标题不算标签。
	fn spot_under(&self, window: HWND, point: Point) -> Option<(usize, usize, Spot)> {
		if let (screen, Hit::Title(fence)) = self.hit(window, point)? {
			return self.tab_under(screen, fence, point).map(|tab| (screen, fence, Spot::Tab(tab)));
		}
		self.item_under(window, point).map(|(s, f, i)| (s, f, Spot::Item(i)))
	}

	/// 标题栏上这个位置是第几个标签，没有合并时为空。
	fn tab_under(&self, screen: usize, fence: usize, point: Point) -> Option<usize> {
		let s = &self.screens[screen];
		let f = &s.fences[fence];
		(f.tabs.len() > 1).then(|| s.metrics.tab_at(f.bounds.width(), f.tabs.len(), point.x - f.bounds.left))
	}

	/// 这个位置上的图标：显示器、分区、第几个。
	fn item_under(&self, window: HWND, point: Point) -> Option<(usize, usize, usize)> {
		let (screen, Hit::Body(fence)) = self.hit(window, point)? else {
			return None;
		};
		let s = &self.screens[screen];
		let f = &s.fences[fence];
		let local = Point { x: point.x - f.bounds.left, y: point.y - f.bounds.top };
		s.metrics.item_at(f.size(), f.items().len(), f.tab().scroll, local).map(|i| (screen, fence, i))
	}

	/// 选中一个图标，其余取消。`add` 为真时只切换这一个。`None` 是全部取消。
	fn select(&mut self, target: Option<(usize, usize, usize)>, add: bool) {
		for screen in 0..self.screens.len() {
			for fence in 0..self.screens[screen].fences.len() {
				let mut dirty = Vec::new();
				for index in 0..self.screens[screen].fences[fence].items().len() {
					let hit = target == Some((screen, fence, index));
					let item = &mut self.screens[screen].fences[fence].tab_mut().group.items[index];
					let selected = if add { item.selected != hit } else { hit };
					if item.selected != selected {
						item.selected = selected;
						dirty.push(self.cell(screen, fence, index));
					}
				}
				if !dirty.is_empty() {
					self.refresh(screen, fence, Some(&dirty));
				}
			}
		}
	}

	/// 滚动 `delta`，正数往上，一格滚轮是 120。
	fn wheel(&mut self, window: HWND, point: Point, delta: i32) {
		let Some((screen, Hit::Body(fence))) = self.hit(window, point) else {
			return;
		};
		let s = &mut self.screens[screen];
		let f = &mut s.fences[fence];
		let most = s.metrics.max_scroll(f.size(), f.items().len());
		let scroll = f.tab().scroll;
		// 连着滚时从上次的目标接着算，不丢格数。
		let target = f.scrolling.map_or(scroll, |m| m.to);
		let to = (target - delta * s.metrics.cell_height / WHEEL_DELTA as i32).clamp(0, most);
		if to != target {
			f.scrolling = Some(Roll { from: scroll, to, start: now() });
		}
	}

	/// 按着图标移动得够远，就开始拖出文件。
	fn start_drag_out(&mut self, point: Point) {
		let Some(press) = &self.press else {
			return;
		};
		let (dx, dy) = unsafe { (GetSystemMetrics(SM_CXDRAG), GetSystemMetrics(SM_CYDRAG)) };
		if (point.x - press.from.x).abs() <= dx && (point.y - press.from.y).abs() <= dy {
			return;
		}
		let (window, (screen, fence, _)) = (press.window, press.target);
		self.press = None;
		let paths = self.selected_paths(screen, fence);
		if !paths.is_empty() {
			// 接下来鼠标归系统的拖放管，收不到移动和离开。
			self.pointer = None;
			self.update_hover();
			self.next = Some(Next::DragOut(window, paths));
		}
	}

	fn selected_paths(&self, screen: usize, fence: usize) -> Vec<PathBuf> {
		self.screens[screen].fences[fence].items().iter().filter(|i| i.selected).filter_map(|i| i.path.clone()).collect()
	}

	/// 弹出右键菜单。点的图标没有选中时先只选它。
	fn context_menu(&mut self, window: HWND, point: Point, extended: bool) {
		let started = now();
		self.close_menus();
		let Some(target @ (screen, fence, index)) = self.item_under(window, point) else {
			return;
		};
		if !self.screens[screen].fences[fence].items()[index].selected {
			self.select(Some(target), false);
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
	}

	/// 没有准备好的菜单进程就启动一个，再让它先加载这个图标的菜单。
	fn prepare_menu(&mut self, target: Option<(usize, usize, usize)>, urgent: bool) {
		let Some(watcher) = &self.watcher else {
			return;
		};
		self.prepare_at = None;
		let paths = target.map_or(Vec::new(), |(screen, fence, index)| {
			let item = &self.screens[screen].fences[fence].items()[index];
			if item.selected { self.selected_paths(screen, fence) } else { item.path.iter().cloned().collect() }
		});
		let menu = self.ready_menu.get_or_insert_with(|| Menu::start(watcher.reporter.clone()));
		menu.load(paths, urgent);
		self.prepared = target.is_some();
	}

	/// 鼠标进了分区就启动菜单进程，停在哪个图标上就先加载哪个的，太久没用就不要了。返回下次要看的时刻。
	fn tend_menu(&mut self) -> Option<f64> {
		let at = now();
		let target = self.hovered_item();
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

	/// 鼠标停在哪个图标上，停在标签上不算。
	fn hovered_item(&self) -> Option<(usize, usize, usize)> {
		let (screen, fence) = self.hover?;
		match self.screens[screen].fences[fence].hover? {
			Spot::Item(index) => Some((screen, fence, index)),
			Spot::Tab(_) => None,
		}
	}

	fn close_menus(&self) {
		self.open_menus.iter().for_each(Menu::close);
	}

	/// 拖着文件停在这个位置时，松手会放进哪个分区的哪个文件夹。停在标签上就是那个标签的。
	pub fn folder_at(&self, window: HWND, point: Point) -> Option<(Target, PathBuf)> {
		let (screen, hit) = self.hit(window, point)?;
		let (Hit::Title(fence) | Hit::Chevron(fence) | Hit::Body(fence)) = hit else {
			return None;
		};
		let f = &self.screens[screen].fences[fence];
		let tab = if let Hit::Title(_) = hit { self.tab_under(screen, fence, point) } else { None };
		let folder = f.tabs[tab.unwrap_or(f.active)].group.folder.clone()?;
		Some(((screen, fence, tab.map_or(Highlight::Fence, Highlight::Tab)), folder))
	}

	/// 换一个分区高亮，马上提交：系统拖放期间没有别的机会。
	pub fn highlight(&mut self, target: Option<Target>) -> Result<()> {
		if self.target == target {
			return Ok(());
		}
		for (changed, on) in [(self.target, false), (target, true)] {
			if let Some((screen, fence, highlight)) = changed {
				self.screens[screen].fences[fence].highlight = on.then_some(highlight);
				self.refresh(screen, fence, None);
			}
		}
		self.target = target;
		self.commit().map(|_| ())
	}

	/// 文件放到了这里，玻璃上荡开一圈波纹。
	pub fn land(&mut self, window: HWND, point: Point) {
		if let Some((screen, Hit::Title(fence) | Hit::Chevron(fence) | Hit::Body(fence))) = self.hit(window, point) {
			let s = &mut self.screens[screen];
			let local = s.local(fence, point);
			s.fences[fence].motion.land(local, now());
			self.lively = now() + LINGER;
		}
	}

	pub fn transfer(&mut self, action: Action, folder: PathBuf, paths: Vec<PathBuf>) {
		if let Some(watcher) = &self.watcher {
			jobs::transfer(action, folder, paths, watcher.reporter.clone());
		}
	}

	fn double_click(&mut self, window: HWND, point: Point) {
		if let Some((screen, Hit::Title(fence))) = self.hit(window, point) {
			self.toggle(screen, fence);
			return;
		}
		if let Some((screen, fence, index)) = self.item_under(window, point)
			&& let Some(path) = self.screens[screen].fences[fence].items()[index].path.clone()
		{
			self.opened += 1;
			// 自动测试不启动任何文件。
			if !self.isolated
				&& let Err(error) = helper::open(&path)
			{
				log(format_args!("打开文件失败：{error}"));
			}
		}
	}

	fn handle_events(&mut self) -> Result<()> {
		while let Some(event) = EVENTS.with_borrow_mut(VecDeque::pop_front) {
			match event {
				Event::Move(window, point) => {
					MOVE_PENDING.store(false, Ordering::Release);
					// 隔离桌面上鼠标其实不在窗口里，登记以后会马上收到离开。
					if !self.isolated {
						let mut track = TRACKMOUSEEVENT { cbSize: size_of::<TRACKMOUSEEVENT>() as u32, dwFlags: TME_LEAVE, hwndTrack: window, dwHoverTime: 0 };
						let _ = unsafe { TrackMouseEvent(&mut track) };
					}
					self.pointer = Some((window, point));
					self.cursor = Some(point);
					self.moves += 1;
					self.moved = now();
					// 鼠标消息一秒可能有上千条，留给下一帧一起画。
					self.lively = self.moved + LINGER;
					if self.watcher.is_some() && self.ready_menu.is_none() {
						self.prepare_at.get_or_insert(self.moved + DWELL);
					}
					self.update_hover();
					self.start_drag_out(point);
				}
				Event::Leave => {
					self.pointer = None;
					self.lively = now() + LINGER;
					// 真实鼠标可能还在附近，由每一帧去看。
					if self.isolated {
						self.cursor = None;
					}
					self.moves += 1;
					if self.menus == 0 {
						self.prepare_at = None;
					}
					self.update_hover();
				}
				Event::Down(window, point, keys) => self.press(window, point, keys)?,
				Event::Wheel(window, point, delta) => self.wheel(window, point, delta),
				Event::Up(point) => self.release(Some(point))?,
				Event::ContextDown(window, point) => {
					if let Some(target) = self.item_under(window, point) {
						self.moved = now();
						self.prepare_menu(Some(target), true);
					}
				}
				Event::Context(window, point, extended) => self.context_menu(window, point, extended),
				Event::DoubleClick(window, point) => self.double_click(window, point),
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

	fn press(&mut self, window: HWND, point: Point, keys: MODIFIERKEYS_FLAGS) -> Result<()> {
		let add = keys.contains(MK_CONTROL);
		self.close_menus();
		let Some((screen, hit)) = self.hit(window, point) else {
			return Ok(());
		};
		let (Hit::Title(fence) | Hit::Chevron(fence) | Hit::Body(fence)) = hit else {
			return Ok(());
		};
		let s = &mut self.screens[screen];
		s.bring_to_front(fence)?;
		let local = s.local(fence, point);
		s.fences[fence].motion.press(local, now(), s.metrics.scale);
		match hit {
			Hit::Title(_) => {
				let hand = match self.script.take() {
					Some(Hand::Circle { radius, .. }) => Hand::Circle { start: now(), from: point, radius },
					Some(Hand::Line { to, seconds, .. }) => Hand::Line { start: now(), from: point, to, seconds },
					Some(Hand::Real) | None => Hand::Real,
				};
				if hand.real() {
					unsafe { SetCapture(window) };
				}
				let tab = self.tab_under(screen, fence, point);
				if let Some(tab) = tab.filter(|_| keys.contains(MK_SHIFT)) {
					self.tab_drag = Some(TabDrag { screen, fence, tab, hand });
				} else {
					let f = &self.screens[screen].fences[fence];
					self.drag = Some(Dragging { screen, fence, origin: f.bounds, from: point, tab: tab.unwrap_or(f.active), merge: None, hand });
				}
				self.update_hover();
			}
			Hit::Chevron(_) => self.toggle(screen, fence),
			Hit::Body(_) => {
				let item = self.item_under(window, point);
				let selected = item.is_some_and(|(s, f, i)| self.screens[s].fences[f].items()[i].selected);
				if let Some(target) = item {
					// 捕获鼠标，拖出分区以后也收得到移动。
					if !self.isolated {
						unsafe { SetCapture(window) };
					}
					self.press = Some(Press { window, from: point, target, deferred: selected && !add });
				}
				// 按住 Ctrl 点空白处不改变选中。
				if (item.is_some() || !add) && !(selected && !add) {
					self.select(item, add);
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
				self.select(Some(press.target), false);
			}
		}
		if self.tab_drag.take_if(|t| t.hand.real()).is_some() {
			let _ = unsafe { ReleaseCapture() };
		}
		// 松手的位置可能还没有哪一帧画过。
		if let Some(point) = point {
			self.aim(point);
		}
		self.tab_drag = None;
		let Some(d) = self.drag.take() else {
			return Ok(());
		};
		if d.hand.real() {
			let _ = unsafe { ReleaseCapture() };
		}
		let screen = &mut self.screens[d.screen];
		// 被别的窗口打断时留在当前的位置，也不合并。
		let bounds = point.map_or(screen.fences[d.fence].bounds, |point| drag_bounds(screen, &d, point));
		screen.fences[d.fence].bounds = bounds;
		screen.mark(d.fence);
		if let Some(to) = d.merge.filter(|_| point.is_some() && bounds != d.origin) {
			screen.fences[to].highlight = None;
			let to = screen.merge(&self.gpu, &self.painter, d.fence, to)?;
			self.dirty = true;
			let names: Vec<&str> = self.screens[d.screen].fences[to].tabs.iter().map(|t| t.group.title.as_str()).collect();
			log(format_args!("合并成标签页：{}", names.join("、")));
			self.update_hover();
			return Ok(());
		}
		if let Some(to) = d.merge {
			self.hint_merge(d.screen, to, None);
		}
		if bounds == d.origin && point.is_some() {
			self.switch_tab(d.screen, d.fence, d.tab);
		} else {
			self.update_hover();
		}
		Ok(())
	}

	fn toggle(&mut self, screen: usize, fence: usize) {
		let s = &mut self.screens[screen];
		let title = s.metrics.title;
		let f = &mut s.fences[fence];
		f.collapsed = !f.collapsed;
		let to = if f.collapsed { title } else { f.bounds.height() };
		f.roll = Some(Roll { from: f.height, to, start: now() });
		f.motion.roll(now());
		// 箭头换个方向，和动画的第一帧一起提交。
		self.refresh(screen, fence, None);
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
					let held = self.drag.as_ref().map(|d| (d.screen, d.hand)).or_else(|| self.tab_drag.as_ref().map(|t| (t.screen, t.hand)));
					if let Some((screen, hand)) = held {
						// 和真实操作一样经过窗口消息松开。
						post(&self.screens[screen], WM_LBUTTONUP, hand.at(at))?;
					} else {
						self.script = None;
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
						self.toggle(0, index);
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
					let result = if met { "通过" } else { "不符" };
					if let Expect::Look(number, name, _) = what {
						let look = if met { String::new() } else { format!("，{:?}", self.screens[0].fences[self.locate(number).1].look) };
						log(format_args!("操作检查{result}：分区 {number} 的玻璃「{name}」，{took:.0} 毫秒{look}"));
					} else {
						log(format_args!("操作检查{result}：{what:?}，{took:.0} 毫秒"));
					}
					self.task = Task::None;
				}
				Task::Quieting { from, until, start } => {
					if at < *from {
						return Ok(Some(*from));
					}
					let (from, until, start) = (*from, *until, *start);
					let now = (self.commits, self.count_contents());
					let Some(start) = start else {
						self.task = Task::Quieting { from, until, start: Some(now) };
						return Ok(Some(until));
					};
					if at < until {
						return Ok(Some(until));
					}
					// 内容有变化说明是文件或图标变了，不是动效没停。
					let (count, contents, seconds) = (now.0 - start.0, now.1 - start.1, until - from);
					log(format_args!("操作检查{}：动效停下以后 {seconds:.1} 秒里提交 {count} 次，内容重画 {contents} 块", if count == 0 { "通过" } else { "不符" }));
					self.task = Task::None;
				}
				Task::Playing { until, from, commits, contents, cpu, sent, frame } => {
					if at < *until {
						return Ok(Some(*until));
					}
					let (from, used, sampled) = (*from, exact_cpu_seconds() - cpu.0, cpu_seconds() - cpu.1);
					let seconds = at - from;
					let (sent, composed) = (self.live.as_ref().map_or(0, Live::sent) - *sent, compositor_frame().0 - *frame);
					let (commits, contents) = (*commits, *contents);
					let (commits, contents) = (self.commits - commits, self.count_contents() - contents);
					let shown = self.live.as_mut().and_then(|l| l.shown.take()).unwrap_or_default();
					let each: Vec<usize> = (0..seconds as usize).map(|s| shown.iter().filter(|f| (f.0 - from) as usize == s).count()).collect();
					let mut delays: Vec<f32> = shown.iter().map(|f| f.1).collect();
					delays.sort_by(f32::total_cmp);
					let pick = |part: usize| delays.get((delays.len() * part / 100).min(delays.len().saturating_sub(1))).map_or(0.0, |d| d * 1000.0);
					log(format_args!(
						"播放 {seconds:.1} 秒：系统合成 {composed} 次，送来 {sent} 帧，换上 {} 帧，每秒 {:.1} 帧；从送来到提交中位 {:.2} 毫秒，99 分位 {:.2}，最慢 {:.2}；提交 {commits} 次，内容重画 {contents} 块，CPU {:.1} 毫秒，相当于单核的 {:.2}%（系统抽样 {:.2}%）；每一秒的帧数 {each:?}",
						delays.len(), delays.len() as f64 / seconds, pick(50), pick(99), pick(100), used * 1000.0, used / seconds * 100.0, sampled / seconds * 100.0
					));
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
					self.screens[0].bring_to_front(target)?;
					self.commit()?;
				}
				log(format_args!("自动拖动「{}」{seconds} 秒，半径 {radius} 像素", self.screens[0].fences[target].tab().group.title));
				self.script = Some(Hand::Circle { start: at, from: point, radius });
				post(&self.screens[0], WM_LBUTTONDOWN, point)?;
				Task::Dragging { until: at + seconds }
			}
			Step::Carry(number, place, seconds, _) | Step::Hold(number, place, seconds) => {
				let shift = matches!(step, Step::Carry(.., true));
				let from = self.tab_center(number);
				let to = match place {
					Place::Tab(number) => self.tab_center(number),
					Place::By(x, y) => Point { x: from.x + x, y: from.y + y },
				};
				let (screen, fence, _) = self.locate(number);
				// 可能被别的分区压住，先提到最上层。
				self.screens[screen].bring_to_front(fence)?;
				self.script = Some(Hand::Line { start: at, from, to, seconds });
				post_with(&self.screens[screen], WM_LBUTTONDOWN, if shift { MK_SHIFT.0 as usize } else { 0 }, from)?;
				// 到了以后停一下再松手。
				let until = at + seconds + 0.05;
				if matches!(step, Step::Hold(..)) { Task::Until(until) } else { Task::Dragging { until } }
			}
			Step::Switch(times) => {
				self.time_switch(times)?;
				Task::None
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
			Step::Play(seconds) => {
				if let Some(live) = &mut self.live {
					live.shown = Some(Vec::new());
				}
				Task::Playing { until: at + seconds, from: at, commits: self.commits, contents: self.count_contents(), cpu: (exact_cpu_seconds(), cpu_seconds()), sent: self.live.as_ref().map_or(0, Live::sent), frame: compositor_frame().0 }
			}
			Step::SameGlass => {
				self.compare_glass()?;
				Task::None
			}
			Step::Wander(number, seconds, clicks) => {
				let s = &self.screens[0];
				// 分区里靠边的地方留出来，不会碰到别的分区。整个屏幕时四边也留一点。
				let area = number.map_or(s.work.inflate(-20), |n| {
					let f = &s.fences[self.locate(n).1];
					let body = s.metrics.body(f.size()).offset(f.bounds.left, f.bounds.top);
					body.inflate(-body.width().min(body.height()) / 8)
				});
				log(format_args!("鼠标{}移动 {seconds} 秒，每秒点 {clicks} 下", number.map_or("划过整个屏幕".to_owned(), |n| format!("在分区 {n} 里"))));
				wander(s, area, seconds, clicks);
				Task::Until(at + seconds + 0.1)
			}
			Step::Quiet(rest, seconds) => Task::Quieting { from: at + rest, until: at + rest + seconds, start: None },
			Step::Poses(path) => {
				self.poses(&path)?;
				Task::None
			}
			Step::Bench(times) => {
				self.bench(times)?;
				Task::None
			}
			Step::CheckHit => {
				self.check_hit();
				Task::None
			}
			Step::Snapshot(_) if self.source == Source::Desktop => {
				log("正在用真实桌面的动态壁纸，不保存画面");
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
		let mut tabs: Vec<&Tab> = self.tabs().collect();
		tabs.sort_by_key(|t| t.number);
		let folders: Vec<PathBuf> = tabs.iter().filter_map(|t| t.group.folder.clone()).collect();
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
				let (_, fence, tab) = self.locate(to);
				self.screens[0].bring_to_front(fence)?;
				let f = &self.screens[0].fences[fence];
				let bounds = f.visible();
				let middle = Point { x: (bounds.left + bounds.right) / 2, y: (bounds.top + bounds.bottom) / 2 };
				let at = if tab == f.active { middle } else { self.tab_center(to) };
				self.next = Some(Next::Simulate { paths: vec![folders[from].join(name)], at, copy, release });
			}
			_ => {}
		}
		Ok(true)
	}

	/// 第几个分区的标签正中，没有合并时是标题栏正中。屏幕坐标。
	fn tab_center(&self, number: usize) -> Point {
		let (screen, fence, tab) = self.locate(number);
		let s = &self.screens[screen];
		let f = &s.fences[fence];
		let r = s.metrics.tab(f.bounds.width(), f.tabs.len(), tab);
		Point { x: f.bounds.left + (r.left + r.right) / 2, y: f.bounds.top + r.bottom / 2 }
	}

	/// 执行一次模拟的操作。
	fn act(&mut self, act: &Act) -> Result<()> {
		if self.act_on_files(act)? {
			return Ok(());
		}
		if let Act::Tab(number) | Act::Toggle(number) = *act {
			// 可能被别的分区压住，先提到最上层。
			let fence = self.locate(number).1;
			self.screens[0].bring_to_front(fence)?;
		}
		let screen = &self.screens[0];
		let middle = |r: Rect| Point { x: (r.left + r.right) / 2, y: (r.top + r.bottom) / 2 };
		let place = |number: usize| self.locate(number).1;
		let on = |number: usize, item: usize| {
			let fence = place(number);
			let (cell, bounds) = (middle(self.cell(0, fence, item)), screen.fences[fence].bounds);
			Point { x: bounds.left + cell.x, y: bounds.top + cell.y }
		};
		match *act {
			Act::Tab(number) => {
				post(screen, WM_LBUTTONDOWN, self.tab_center(number))?;
				post(screen, WM_LBUTTONUP, self.tab_center(number))
			}
			Act::Toggle(number) => {
				let bounds = screen.fences[place(number)].bounds;
				let button = screen.metrics.chevron(bounds.width());
				post(screen, WM_LBUTTONDOWN, middle(button.offset(bounds.left, bounds.top)))
			}
			Act::DragBy(fence, x, y) => {
				let bounds = screen.fences[place(fence)].bounds;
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
			Act::Film(present) => {
				self.live.iter().for_each(|l| l.present(present));
				Ok(())
			}
			Act::Cover(percent) => self.cover(percent),
			Act::Note(text) => {
				log(text);
				Ok(())
			}
			Act::Hover(fence, item) => post(screen, WM_MOUSEMOVE, on(fence, item)),
			Act::Near(number, distance) => {
				let r = screen.fences[place(number)].visible();
				post(screen, WM_MOUSEMOVE, Point { x: r.left - distance, y: (r.top + r.bottom) / 2 })
			}
			Act::Count => {
				self.painted = self.count_painted();
				Ok(())
			}
			Act::Leave => unsafe { PostMessageW(Some(screen.input), WM_MOUSELEAVE, WPARAM(0), LPARAM(0)) },
			Act::Click(fence, item, add) => {
				post_with(screen, WM_LBUTTONDOWN, if add { MK_CONTROL.0 as usize } else { 0 }, on(fence, item))?;
				post(screen, WM_LBUTTONUP, on(fence, item))
			}
			Act::ClickBlank(fence) => {
				// 左下角的内边距里没有图标。
				let r = screen.fences[place(fence)].visible();
				post(screen, WM_LBUTTONDOWN, Point { x: r.left + 3, y: r.bottom - 20 })
			}
			Act::Menu(fence, item, _) => {
				post(screen, WM_RBUTTONDOWN, on(fence, item))?;
				post(screen, WM_RBUTTONUP, on(fence, item))
			}
			Act::Menus(_) | Act::Fill(..) | Act::Drop { .. } => Ok(()),
			Act::DoubleClick(fence, item) => post(screen, WM_LBUTTONDBLCLK, on(fence, item)),
			Act::Wheel(fence, notches) => {
				let point = middle(screen.fences[place(fence)].visible());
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
		let fence = |number: usize| &self.screens[0].fences[self.locate(number).1];
		let tab = |number: usize| self.tabs().find(|t| t.number == number).expect("合并和拆开都不会丢掉标签");
		// 比较文件名而不是显示名，显示名会按系统设置隐藏扩展名。
		let has = |number: usize, name: &str| tab(number).group.items.iter().any(|i| i.icon.is_some() && i.path.as_ref().is_some_and(|p| p.ends_with(name)));
		match what {
			Expect::Hover(at) => self.hovered_item().map(|(s, f, i)| (self.screens[s].fences[f].tab().number, i)) == *at,
			Expect::Selected(list) => {
				let mut selected: Vec<(usize, usize)> =
					self.tabs().flat_map(|t| t.group.items.iter().enumerate().filter(|(_, i)| i.selected).map(move |(i, _)| (t.number, i))).collect();
				selected.sort_unstable();
				selected == *list
			}
			Expect::Group(numbers, active) => {
				let f = fence(*active);
				f.tab().number == *active && f.tabs.iter().map(|t| t.number).eq(numbers.iter().copied())
			}
			Expect::Collapsed(number, collapsed) => {
				let f = fence(*number);
				let height = if *collapsed { self.screens[0].metrics.title } else { f.bounds.height() };
				f.collapsed == *collapsed && f.roll.is_none() && f.height == height
			}
			Expect::Top(number) => fence(*number).scrolling.is_none() && tab(*number).scroll == 0,
			Expect::Bottom(number) => {
				let (f, t) = (fence(*number), tab(*number));
				f.scrolling.is_none() && t.scroll > 0 && t.scroll == self.screens[0].metrics.max_scroll(f.size(), t.group.items.len())
			}
			Expect::Has(fence, name) => has(*fence, name),
			Expect::Lacks(fence, name) => !has(*fence, name),
			Expect::Opened(times) => self.opened == *times,
			Expect::Live(state) => self.live_state() == *state,
			Expect::Look(number, _, meets) => meets(&fence(*number).look),
			Expect::Painted(numbers) => self.count_painted().iter().zip(&self.painted).enumerate().all(|(i, (now, before))| (now != before) == numbers.contains(&i)),
			Expect::Finished { menus, transfers, failed } => self.finished == (*menus, *transfers, *failed),
		}
	}

	/// 每个编号所在的分区，玻璃画过几次。
	fn count_painted(&self) -> Vec<u64> {
		(0..self.tabs().count()).map(|number| self.screens[0].fences[self.locate(number).1].painted).collect()
	}

	fn count_contents(&self) -> u64 {
		self.screens.iter().map(|s| s.contents).sum()
	}

	/// 盖一个不透明的窗口，当作别的程序。
	fn cover(&mut self, percent: i32) -> Result<()> {
		if let Some(window) = self.cover.take() {
			unsafe { DestroyWindow(window)? };
		}
		if percent > 0 && self.isolated {
			let area = self.screens[0].area;
			let width = area.width() * percent / 100;
			let style = WS_POPUP | WS_VISIBLE;
			self.cover = Some(unsafe { CreateWindowExW(WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW, w!("Static"), w!("遮挡"), style, area.right - width, area.top, width, area.height(), None, None, None, None)? });
		}
		Ok(())
	}

	/// 测试画面不动时，取景得到的壁纸和直接画出来的壁纸，各叠一遍全部分区，逐像素比较。
	fn compare_glass(&mut self) -> Result<()> {
		let screen = &mut self.screens[0];
		let live = screen.paper().clone();
		let captured = snapshot::read(&self.gpu, &screen.compose(&self.gpu, &self.painter)?)?;
		let drawn = film::paint(&self.gpu, (live.width, live.height))?;
		screen.show_live(Some(Wallpaper { view: drawn.view, ..live.clone() }));
		let expected = snapshot::read(&self.gpu, &screen.compose(&self.gpu, &self.painter)?)?;
		screen.show_live(Some(live));
		let worst = captured.iter().zip(&expected).map(|(a, b)| a.abs_diff(*b)).max().unwrap_or(0);
		let (captured, expected) = (captured.as_chunks::<4>().0, expected.as_chunks::<4>().0);
		let different = captured.iter().zip(expected).filter(|(a, b)| a != b).count();
		let colors: HashSet<&[u8; 4]> = captured.iter().step_by(997).collect();
		let good = self.live_state() == State::Playing && worst <= 2;
		log(format_args!("操作检查{}：取景的玻璃和直接画的最大差 {worst}/255，{different} 个像素不同，画面里约有 {} 种颜色", if good { "通过" } else { "不符" }, colors.len()));
		Ok(())
	}

	/// 每种动效摆一个固定的样子，全部分区都一样，各存一张画面，用来和 WPF 版的着色器逐像素比较。
	fn poses(&mut self, path: &Path) -> Result<()> {
		let screen = &mut self.screens[0];
		let before: Vec<Look> = screen.fences.iter().map(|f| f.look).collect();
		for (name, look) in motion::poses(&screen.metrics) {
			for (f, before) in screen.fences.iter_mut().zip(&before) {
				f.look = look(*before);
			}
			snapshot::save(&self.gpu, &screen.compose(&self.gpu, &self.painter)?, &path.with_extension(format!("{name}.png")))?;
		}
		for (f, before) in screen.fences.iter_mut().zip(before) {
			f.look = before;
		}
		Ok(())
	}

	/// 量最上层分区一帧的耗时：重画玻璃、复制、提交，并等显卡做完。
	fn bench(&mut self, times: usize) -> Result<()> {
		let top = *self.screens[0].order.last().expect("至少有一个分区");
		self.gpu.finish()?;
		let mut worst: f64 = 0.0;
		let start = now();
		for _ in 0..times {
			let at = now();
			self.screens[0].mark(top);
			self.screens[0].flush(&self.gpu, &self.painter)?;
			self.gpu.finish()?;
			worst = worst.max(now() - at);
		}
		let mean = (now() - start) / times as f64;
		log(format_args!("单帧耗时（含等显卡做完，{times} 次）：平均 {:.3} 毫秒，最大 {:.3} 毫秒", mean * 1000.0, worst * 1000.0));
		Ok(())
	}

	/// 量切换标签的耗时：先按下标签，从松开鼠标开始算，到重画、提交并等显卡做完。
	fn time_switch(&mut self, times: usize) -> Result<()> {
		// 一共多久，其中等显卡多久。
		let mut spent = Vec::with_capacity(times);
		for _ in 0..times {
			let (window, f) = (self.screens[0].input, &self.screens[0].fences[0]);
			let next = f.tabs[(f.active + 1) % f.tabs.len()].number;
			let point = self.tab_center(next);
			self.press(window, point, MODIFIERKEYS_FLAGS(0))?;
			self.commit()?;
			self.gpu.finish()?;
			let at = now();
			self.release(Some(point))?;
			self.commit()?;
			let committed = now();
			self.gpu.finish()?;
			let done = now();
			spent.push((done - at, done - committed));
			if self.screens[0].fences[0].tab().number != next {
				log(format_args!("操作检查不符：点了标签 {next}，没有切换过去"));
			}
		}
		// 第一次要建文字的缓存，另外看。
		let first = spent.first().map_or(0.0, |s| s.0);
		let average = spent.iter().map(|s| s.0).sum::<f64>() / times as f64;
		let late = spent.iter().filter(|s| s.0 > 1.0 / 240.0).count();
		spent.sort_by(|a, b| a.0.total_cmp(&b.0));
		let ms = |v: f64| v * 1000.0;
		let (typical, worst) = (spent[times * 99 / 100], spent[times - 1]);
		log(format_args!(
			"切换标签 {times} 次（从松开鼠标到显卡做完）：第一次 {:.3} 毫秒，平均 {:.3}，99 分位 {:.3}，最慢 {:.3}（其中等显卡 {:.3}），超过 4.17 毫秒的 {late} 次",
			ms(first), ms(average), ms(typical.0), ms(worst.0), ms(worst.1)
		));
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

fn drag_bounds(screen: &Screen, d: &Dragging, to: Point) -> Rect {
	let others: Vec<Rect> = screen.fences.iter().enumerate().filter(|&(i, _)| i != d.fence).map(|(_, f)| f.visible()).collect();
	let m = &screen.metrics;
	// 自动测试时不吸附，保证每次刷新都有位移。
	let threshold = if d.hand.real() { m.snap } else { 0 };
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

/// 自动测试发出的鼠标移动还没处理。
static MOVE_PENDING: AtomicBool = AtomicBool::new(false);

/// 在后台发鼠标消息，模拟每毫秒报告一次位置的鼠标。
///
/// 真实的鼠标移动没有取走之前，系统会合并成一条，这里也是上一条处理完才发下一条。
fn wander(screen: &Screen, area: Rect, seconds: f64, clicks: u32) {
	let (window, origin) = (screen.input.0 as isize, (screen.area.left, screen.area.top));
	std::thread::spawn(move || {
		let send = |message: u32, point: Point| {
			let (x, y) = (point.x - origin.0, point.y - origin.1);
			let position = (x as u16 as u32 | (y as u16 as u32) << 16) as isize;
			let _ = unsafe { PostMessageW(Some(HWND(window as *mut _)), message, WPARAM(0), LPARAM(position)) };
		};
		let (start, mut clicked) = (now(), 0);
		loop {
			let t = now() - start;
			if t >= seconds {
				return;
			}
			// 横竖两个方向的快慢不同，路线不重复。
			let along = |low: i32, high: i32, speed: f64| low + (f64::from(high - low) * (0.5 + 0.5 * (t * speed).sin())) as i32;
			let point = Point { x: along(area.left, area.right, 2.3), y: along(area.top, area.bottom, 3.7) };
			if !MOVE_PENDING.swap(true, Ordering::AcqRel) {
				send(WM_MOUSEMOVE, point);
			}
			if t * f64::from(clicks) > f64::from(clicked) {
				clicked += 1;
				send(WM_LBUTTONDOWN, point);
				send(WM_LBUTTONUP, point);
			}
			std::thread::sleep(std::time::Duration::from_millis(1));
		}
	});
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
		WM_LBUTTONDOWN => push(Event::Down(window, point(), MODIFIERKEYS_FLAGS(wparam.0 as u32))),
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

/// 这个位置露着的是不是桌面。只查窗口，不发消息。
fn over_desktop(point: Point) -> bool {
	let mut name = [0u16; 32];
	let length = unsafe { GetClassNameW(GetAncestor(WindowFromPoint(POINT { x: point.x, y: point.y }), GA_ROOT), &mut name) } as usize;
	matches!(String::from_utf16_lossy(&name[..length]).as_str(), "Progman" | "WorkerW")
}

/// 盖在本程序上面的不透明窗口的范围。拿不准能不能透出下面的都不算，宁可多画。
fn windows_above(own: &[HWND]) -> Vec<Rect> {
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
