//! 程序的主体：启动、消息循环、每一帧的推进、后台结果的处理。鼠标、窗口、自动测试各在自己的文件里。

mod aloud;
mod align;
mod band;
mod browse;
mod check;
mod aloft;
mod check_about;
mod check_aloft;
mod check_align;
mod check_appearance;
mod check_effects;
mod check_browse;
mod check_busy;
mod check_cells;
mod check_coat;
mod check_commands;
mod check_details;
mod check_dialogs;
mod check_displays;
mod check_disks;
mod check_carry;
mod check_drops;
mod check_explorer;
mod check_fences;
mod check_global;
mod check_keyboard;
mod check_layers;
mod check_badges;
mod check_marks;
mod check_settings;
mod check_operations;
mod check_organize;
mod check_find;
mod check_finder;
mod check_icons;
mod check_idle;
mod check_locks;
mod check_lost;
mod check_preview;
mod check_reader;
mod check_tools;
mod check_peek;
mod check_privacy;
mod check_rescue;
mod check_sort;
mod check_stack;
mod check_studio;
mod check_switch;
mod check_together;
mod check_trial;
mod check_update;
mod check_welcome;
mod command;
mod desk;
mod displays;
mod details;
mod draw;
mod drop;
mod edit;
mod fences;
mod file_search;
mod flights;
mod focus;
mod global;
mod icons;
mod keyboard;
pub mod layers;
mod looks;
mod manage;
mod locks;
mod masking;
mod marks;
mod operations;
mod organize;
mod panels;
mod preview;
mod peek;
mod pointer;
mod recover;
mod rest;
mod restraint;
mod script;
mod search_box;
mod studio;
mod tips;
mod together;
mod tools;
mod tray;
mod update;
mod veil;
mod welcome;
mod window;

use std::cell::RefCell;
use std::collections::{HashMap, HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::time::Duration;

use windows::Win32::Foundation::{COLORREF, HANDLE, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Direct3D11::ID3D11Device;
use windows::Win32::Graphics::Dwm::{DWMWA_CLOAKED, DWMWA_EXTENDED_FRAME_BOUNDS, DWMWINDOWATTRIBUTE, DwmFlush, DwmGetWindowAttribute};
use windows::Win32::Graphics::Dxgi::DXGI_ERROR_DEVICE_REMOVED;
use windows::Win32::Graphics::Gdi::{EnumDisplayMonitors, GetMonitorInfoW, GetWindowRgnBox, HDC, HMONITOR, MONITORINFO, RGN_ERROR};
use windows::Win32::Graphics::Imaging::{CLSID_WICImagingFactory, IWICImagingFactory};
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};
use windows::Win32::System::Ole::OleInitialize;
use windows::Win32::System::SystemServices::{MK_CONTROL, MK_SHIFT, MODIFIERKEYS_FLAGS};
use windows::Win32::System::Threading::{GetCurrentThread, SetThreadPriority, THREAD_PRIORITY_HIGHEST, THREAD_PRIORITY_NORMAL};
use windows::Win32::UI::Input::KeyboardAndMouse::{
	GetKeyState, MOD_ALT, MOD_CONTROL, MOD_NOREPEAT, RegisterHotKey, ReleaseCapture, SetCapture, TME_LEAVE, TRACKMOUSEEVENT, TrackMouseEvent, VK_MENU, VK_Q,
};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{BOOL, Error, HRESULT, PCWSTR, Result, w};

use crate::ambience::{Ambience, Watch};
use crate::ask::{Answer, Question};
use crate::clock;
use crate::content::Painter;
use crate::desktop::layout::Monitor;
use crate::files::{self, Owner, Update, Watcher};
use crate::gpu::{DeviceOptions, Gpu, Wallpaper, create_device};
use crate::hook::Hook;
use crate::jobs::{self, Kind, Menu};
use crate::keys::{Mods, Typing};
use crate::launch;
use crate::live::{self, Change, Live, Source, State};
use crate::metrics::{self, FrameLog, Memory, compositor_frame, cpu_seconds, exact_cpu_seconds, largest_allocations, log, now, own_breakdown, process_age};
use crate::content::Highlight;
use crate::frame::{Frame, Hit, Sides, Style, arrange, hit_test, merge_target};
use crate::model::{Button, Metrics, Point, Rect, Roll, Spot, circle, covered};
use crate::motion::{self, Look, approach};
use crate::scene::{self, Group, Item, Tab};
use crate::screen::{Papers, Plan, Screen, Setup, needs};
use crate::skin::Faces;
use crate::tools::Tools;
use crate::transfer;
use crate::sorting;
use crate::menu::Request;
use crate::operate::Outcome;
use crate::single::{self, Order};
use crate::{demo, film, privacy, snapshot, text, wallpaper};

pub use check::{prepare, prepare_glassy, restored, settled, takeover};
pub use check_browse::{browse, prepare_browse};
pub use check_details::{details, prepare_details};
pub use check_cells::free_cells;
pub use check_badges::badges;
pub use check_about::{about_page, prepare_about};
pub use check_trial::trying;
pub use check_align::{aligning, prepare_align};
pub use check_coat::{prepare_coat, window_looks};
pub use check_find::{prepare_find, setting_search};
pub use check_idle::{idling, prepare_idle};
pub use check_icons::{icon_layout, prepare_icons};
pub use check_appearance::{appearance, prepare_appearance};
pub use check_effects::{effects, film_pace, prepare_effects};
pub use check_settings::{prepare_settings, settings_window};
pub use check_dialogs::{dialogs, prepare_dialogs};
pub use check_sort::{prepare_sort, sorting_by_kind};
pub use check_stack::{prepare_stack, stacking};
pub use check_studio::{prepare_studio, studio};
pub use check_marks::{marks, prepare_marks};
pub use check_disks::disks;
pub use check_carry::{carries, prepare_carries};
pub use check_drops::drops;
pub use check_layers::layers;
pub use check_together::together;
pub use check_finder::{finder_search, prepare_finder};
pub use check_aloft::{aloft, prepare_aloft};
pub use check_busy::{busy, prepare_busy};
pub use check_lost::{lost, prepare_lost};
pub use check_reader::{prepare_reader, read_aloud};
pub use check_locks::{locks, prepare_locks};
pub use check_preview::{file_preview, prepare_preview};
pub use check_tools::{prepare_tools, third_party};
pub use check_peek::{peek_and_search, prepare_peek};
pub use check_privacy::{prepare_privacy, privacy};
pub use check_rescue::run as check_rescue;
pub use check_switch::{prepare_switch, switching};
pub use check_update::{CURRENT, prepare_update, updating};
pub use check_welcome::{prepare_welcome, welcome};
pub use script::passed;
pub use welcome::elevated;
pub use check_displays::displays;
pub use check_commands::commands;
pub use check_global::{global, prepare_global};
pub use check_explorer::{explorer, prepare_explorer};
pub use check_fences::{fences, prepare_fences};
pub use check_keyboard::{keyboard, prepare_keyboard};
pub use check_operations::operations;
pub use check_organize::{organize, prepare_organize};
pub use desk::Takeover;
pub use drop::{Drop, Offer};
pub use script::{Act, Expect, Place, Step};
pub use layers::{Shift, describe_place, exactly};
use band::Band;
use browse::Arrival;
use command::Command;
use desk::Desk;
use details::Grip;
use draw::Drawing;
use drop::Target;
use edit::Field;
use flights::{Boarding, Flying};
use operations::{After, NameClick, RenameSoon};
use organize::Organizer;
use pointer::*;
use recover::Loss;
use aloft::Aloft;
use restraint::Restraint;
use script::*;
use tray::Tray;
use veil::Veil;
use window::*;

/// 动画期间每次刷新最多处理几条后台结果，剩下的留给后面的帧。
const UPDATES_PER_FRAME: usize = 2;

/// 鼠标停下、动效做完以后再多醒这么久。鼠标消息隔几毫秒才来一条，不能刚睡下又被叫醒。
const LINGER: f64 = 0.05;

/// 主循环接连这么多次都不用等，就不是赶着做事，是有一个时刻停在了过去。
const HURRIED: u32 = 200;

/// 那以后每次至少歇这么多毫秒，有消息照样马上醒。
const BREATH: u32 = 50;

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
	/// 检查时把分区的内容画成图片存在这个文件夹里，不带壁纸。
	pub sketches: Option<PathBuf>,
	pub steps: VecDeque<Step>,
	/// 接管桌面以后马上做的事，从命令行来。
	pub tasks: Vec<single::Task>,
	/// 接管桌面。不给时显示演示内容或者测试文件夹。
	pub takeover: Option<Takeover>,
	/// 试用版意外退出以后由它打开的，要告诉用户。
	pub crashed: bool,
	/// 安装程序没有装成，由它重新打开的，要告诉用户。
	pub install_failed: bool,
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
	/// 显示器、分区、除了图标以外的哪一处。
	Part(usize, usize, Spot),
	Item(At),
}

/// 处理完消息之后，消息循环接着做什么。拖放期间系统会反过来调用本程序，所以要先放开 `App` 再做。
enum Next {
	Again,
	Quit,
	/// 等到有消息、有后台结果，或者过了这么多毫秒。
	Wait(u32, Vec<HANDLE>),
	/// 从这个窗口拖出这些文件。
	DragOut(HWND, Vec<PathBuf>, Option<transfer::Preview>),
	/// 自动测试：把文件拖到第一个窗口上。
	Simulate(transfer::Rehearsal),
}

/// 用户回答以后接着做的事。
type Then = Box<dyn FnOnce(&mut App, Answer) -> Result<()>>;

pub struct App {
	gpu: Gpu,
	painter: Painter,
	loss: Loss,
	screens: Vec<Screen>,
	drag: Option<Dragging>,
	tab_drag: Option<TabDrag>,
	/// 正按着表头或滚动条。
	grip: Option<Grip>,
	/// 正请合成器跑满。
	boosted: bool,
	/// 系统占着消息循环，由它转交的消息来更新。
	ticking: bool,
	/// 已经起飞、还没落地的图标。
	flying: Vec<Flying>,
	/// 等着起飞的图标，按起飞的先后。
	boarding: VecDeque<Boarding>,
	organizer: Organizer,
	/// 自动测试时下一次按下标题栏以后怎么移动。
	script: Option<Hand>,
	watcher: Option<Watcher>,
	/// 盯着动态壁纸的线程。
	live: Option<Live>,
	source: Source,
	/// 下次看分区有没有被盖住的时刻，和从什么时候起全都盖住了。
	look_at: f64,
	hidden_since: Option<f64>,
	/// 双击桌面以后藏着什么。
	veil: Veil,
	/// 托盘图标，和它那个收消息的窗口。接管桌面时才有。
	tray: Option<Tray>,
	/// 等接管以后再做的事。
	tasks: Vec<single::Task>,
	/// 框好了要新建分区，正弹着菜单。
	drawing: Option<Drawing>,
	/// 检查新版本、下载和安装。
	updates: update::Updates,
	/// 自动测试时弹出过的通知。
	notices: Vec<(String, String)>,
	/// 自动测试时盖在上面的窗口。
	cover: Option<HWND>,
	/// 后台线程做完了几个要求。
	answered: usize,
	/// 映射文件夹刚列出来，图标还没取完。
	listing: bool,
	desk: Option<Desk>,
	kinds: files::Kinds,
	/// 有分区要按类型排，在等类型的名称。
	unsorted: bool,
	/// 图标层淡入完的时刻，到时去掉淡入的效果。
	settle_loose: Option<f64>,
	/// 正从本程序往外拖东西。
	dragging_out: bool,
	/// 正在速览。
	peeking: Option<peek::Peek>,
	/// 上次启动内置 Everything 的时刻，过一会儿才会再启动。
	engine_started: Option<std::time::Instant>,
	/// 这次启动以后重建过它的索引没有，只重建一次。
	index_rebuild: crate::bundled::Rebuild,
	/// 自动检查：由本程序冒充 Everything。
	fake_engine: bool,
	/// 速览的快捷键被别的程序占用了。
	peek_taken: bool,
	/// 隐私模式的快捷键被别的程序占用了。
	privacy_taken: bool,
	/// 正在设置里录入新的快捷键，速览的先停用。
	recording: bool,
	/// 鼠标最后的位置，滚动时底下的图标换了，要重新判断停在谁上面。
	pointer: Option<(HWND, Point)>,
	/// 鼠标的屏幕位置，玻璃的光跟着它走。离分区远的时候为空。
	cursor: Option<Point>,
	/// 到这个时刻之前一直按每次刷新醒来，玻璃的动效没做完就往后延。
	lively: f64,
	/// 下次看鼠标有没有靠近分区的时刻。
	glance_at: f64,
	/// 主循环走了多少步，静止的时候应该几乎不走。
	rounds: u64,
	/// 接连几步没有等待，见 [`App::pace`]。
	hurried: u32,
	hover: Option<Under>,
	/// 鼠标在第几个显示器的第几个分区上，拖着分区时就是它。
	over: Option<(usize, usize)>,
	/// 隔离桌面上没有真实鼠标，也不真的打开文件。
	isolated: bool,
	/// 自动测试时当作按着这些修饰键。
	held: Mods,
	/// 按键归哪个标签管，空的是桌面。
	focus: Option<usize>,
	/// 接键盘的窗口。
	_keyboard: focus::Focus,
	/// 上次给屏幕阅读器整理是什么时候。
	read_at: f64,
	/// 屏幕阅读器什么时候把焦点放到了哪个图标上，在那以前选着哪些。
	focused_by_reader: Option<(f64, u64, Vec<At>)>,
	/// 键盘走到了哪个图标，和按住 Shift 扩大选择时从哪个算起。
	lead: Option<PathBuf>,
	anchor: Option<PathBuf>,
	/// 在空白处按着鼠标，可能要框选。
	band: Option<Band>,
	/// 正用置顶的窗口等着接住右键松开，到什么时候为止。
	catching: Option<f64>,
	typing: Typing,
	/// 看着桌面空白处的鼠标和键盘，接管以后才有。
	hook: Option<Hook>,
	opened: usize,
	press: Option<Press>,
	target: Option<Target>,
	/// 点击以后浮到应用之上的分区。
	raised: Option<layers::Raised>,
	/// 切到了别的程序，临时展开的分区到这个时刻让位。
	yielding: Option<f64>,
	/// 到这个时刻再核对一次窗口层级。
	look_again: Option<f64>,
	/// 贴着桌面的窗口被挤开后摆回去过几次。
	restacked: u64,
	/// 贴着桌面的窗口摆过以后还是不对，等着再试。
	stuck: Option<layers::Stuck>,
	/// 选过几次图标，用来记先后。
	turns: u64,
	/// 有飞过的图标，它们的高亮还没有显示。
	veiled: bool,
	/// 高亮从什么时候起淡入。
	unveil: Option<f64>,
	/// 自动测试正在模拟拖放。
	rehearsing: bool,
	/// 拖着的东西会交给哪个图标。
	aimed: Option<PathBuf>,
	/// 拖着东西停在哪个分区上，不管能不能放，按标签的编号。
	entered: Option<usize>,
	/// 拖着东西停在哪个标签上，到什么时候切过去。
	lingering: Option<(usize, f64)>,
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
	/// 正弹着的菜单是第几个。
	popped: Option<u64>,
	/// 最近几个菜单里各条是什么命令，从哪个图标弹出的，里面有哪些磁盘图标。
	offered: VecDeque<command::Offered>,
	/// 问过用户几次，和还没回答的接下来做什么。
	asked: u64,
	waiting: HashMap<u64, Then>,
	/// 自动测试时不真的弹对话框：记下问了什么，回答从这里取，没有就当取消。
	questions: Vec<Question>,
	answers: VecDeque<Answer>,
	/// 交给子进程做过几件文件操作，和还没做完的接下来做什么。前一项是出错时的标题。
	operations: u64,
	operating: HashMap<u64, (&'static str, After)>,
	/// 自动测试时不真的做的文件操作和系统命令，和假装做完的结果。
	performed: Vec<crate::operate::Task>,
	outcomes: VecDeque<Outcome>,
	invoked: Vec<(String, Vec<PathBuf>)>,
	/// 正在打字的输入框，改名或者筛选用。
	field: Option<Field>,
	/// 在锁着的内容上按下了左键，松开时验证。
	knock: Option<(HWND, usize)>,
	/// 悬停提示。
	tips: tips::Tips,
	/// 单击了名称，可能要改名。
	name_click: Option<NameClick>,
	/// 等着出现以后开始改名的项目。
	rename_soon: Option<RenameSoon>,
	/// 剪切了还没粘贴的文件，键都 [`text::fold`] 过。
	cut: HashSet<String>,
	/// 刚进出子文件夹，等它的内容。
	arriving: Option<Arrival>,
	/// 按时间筛选的智能分区下次重新筛的时刻。
	smart_at: Option<f64>,
	/// 显示器或者壁纸变了，到这个时刻再处理。
	displays_at: Option<f64>,
	wallpaper_at: Option<f64>,
	/// 盯着系统里影响外观的设置，接管时才有。
	watch: Option<Watch>,
	ambience: Ambience,
	/// 玻璃动效现在该做到什么程度。
	restraint: Restraint,
	/// 浮在应用上面的玻璃底下的屏幕画面。
	aloft: Aloft,
	/// 系统设置变了，到这个时刻重新看一遍。
	ambience_at: Option<f64>,
	/// 上次读壁纸时的壁纸设置。
	paper_signature: String,
	/// 显卡画得动玻璃。
	drawable: bool,
	/// 启动时开着硬件加速，改了要重启才生效。
	hardware: bool,
	/// 自动测试时假装有这些显示器。
	pretend: Option<Vec<Monitor>>,
	/// 开着的设置窗口和对话框，一共开过几个。
	panels: Vec<panels::Panel>,
	/// 还要逐个问条件的文件夹，和不是文件夹、最后一起说的。
	smart_ahead: (std::collections::VecDeque<PathBuf>, Vec<PathBuf>),
	opened_panels: u64,
	/// 开着的文件预览，一共开过几次。
	preview: Option<preview::Preview>,
	previews: u64,
	/// 自动检查：预览里的媒体要不要借用电脑上装的解码器。
	pub lend: crate::viewer::Lend,
	/// 第三方的预览工具：和它们打交道的一头、现在能不能用、正在等哪一次的回话，和一共问过几次。
	tools: Option<Tools>,
	readiness: tools::Readiness,
	seeking: Option<tools::Seeking>,
	sought: u64,
	/// 液态玻璃编辑器正在分区上预览的。
	trial: Option<studio::Trial>,
	/// 正在预览的图标大小和间距。
	icons: icons::Preview,
	/// 自动测试时窗口报告的结果。
	replies: Vec<String>,
	/// 遇到过的、认不出来的系统角标，和第一次遇到它的文件。
	strange: Vec<(i32, String)>,
	/// 下一个标签的编号。
	numbers: usize,
	/// 要过标题前面的文件夹图标。
	titled: bool,
	/// 结束了几个菜单进程、几个文件操作的进程，其中几个没有正常结束。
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
	sketches: Option<PathBuf>,
	running: bool,
	commits: u64,
	rest: rest::Rest,
	/// 开始数的时候每个分区的玻璃画过几次，按分区的编号排。
	painted: Vec<u64>,
	task: Task,
	steps: VecDeque<Step>,
	quit: bool,
}

pub fn run(options: Options) -> Result<()> {
	unsafe { OleInitialize(None)? };
	let app = Rc::new(RefCell::new(App::new(options)?));
	let windows: Vec<HWND> = app.borrow().screens.iter().flat_map(|s| s.windows()).skip(1).step_by(2).collect();
	transfer::attach(&app);
	windows.iter().try_for_each(|&w| transfer::accept(w))?;
	let result = run_loop(&app);
	// 途中换过显示器的话，窗口也换过了。
	app.borrow().screens.iter().flat_map(|s| s.windows()).for_each(transfer::refuse);
	transfer::detach();
	result
}

/// 消息循环。分派消息和等待的时候都不占着 `App`，放置目标可能在这些地方被系统调用。
fn run_loop(app: &RefCell<App>) -> Result<()> {
	loop {
		let mut message = MSG::default();
		while unsafe { PeekMessageW(&mut message, None, 0, 0, PM_REMOVE) }.as_bool() {
			// 演示内容没有收消息的窗口，快捷键直接到这里来。
			if message.message == WM_HOTKEY && message.hwnd.is_invalid() {
				app.borrow_mut().hotkey(message.wParam.0 as i32);
			}
			unsafe {
				let _ = TranslateMessage(&message);
				DispatchMessageW(&message);
			}
			let handled = app.borrow_mut().handle_events();
			handled.or_else(|error| app.borrow_mut().survive(error))?;
		}
		let stepped = app.borrow_mut().step();
		let next = match stepped {
			Ok(next) => next,
			Err(error) => {
				app.borrow_mut().survive(error)?;
				Next::Again
			}
		};
		match next {
			Next::Again => {}
			Next::Quit => return Ok(()),
			Next::Wait(timeout, ready) => {
				unsafe { MsgWaitForMultipleObjectsEx(Some(&ready), timeout, QS_ALLINPUT, MWMO_INPUTAVAILABLE) };
			}
			Next::DragOut(window, paths, preview) => {
				if let Err(error) = transfer::drag_out(window, &paths, preview.as_ref()) {
					log(format_args!("拖出文件失败：{error}"));
				}
				app.borrow_mut().end_drag_out();
			}
			Next::Simulate(rehearsal) => {
				let window = app.borrow().screens[0].input;
				app.borrow_mut().rehearsing = true;
				transfer::simulate(window, &rehearsal)?;
				app.borrow_mut().rehearsing = false;
				app.borrow_mut().end_drag_out();
			}
		}
	}
}

impl App {
	fn new(mut options: Options) -> Result<Self> {
		let stage = |name: &str| {
			if options.stages {
				log(format_args!("〔{name}〕{}", own_breakdown()));
				log(format_args!("　最大的普通分配：{}", largest_allocations()));
			}
		};
		stage("进程启动");
		let mut desk = options.takeover.as_ref().map(Desk::new).transpose()?;
		let app_hardware = desk.as_ref().is_none_or(|d| d.settings.hardware_acceleration);
		// 用户关了硬件加速的，用系统自带的软件渲染。
		options.device.warp |= !app_hardware;
		let (device, context) = create_device(&options.device)?;
		stage("Direct3D 设备");
		let gpu = Gpu::new(device, context, &options.device)?;
		stage("着色器和 DirectComposition");
		let wic: IWICImagingFactory = unsafe { CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)? };
		let mut monitors = monitors()?;
		if options.split {
			monitors = monitors.into_iter().flat_map(|m| halves(&m)).collect();
		}
		let pretend = options.split.then(|| monitors.clone());
		register_classes()?;
		let keyboard = focus::Focus::new()?;
		let ambience = Ambience::read();
		let mut painter = Painter::new(&gpu, &monitors.iter().map(|m| m.scale).collect::<Vec<_>>(), Faces::plain(&ambience.font))?;
		if let Some(desk) = &mut desk {
			looks::dress(desk, &mut painter, &ambience, false, !options.device.warp)?;
		}
		// 没运行时换过显示器或者缩放比例的，先按现在的换算好。
		let remapped = desk.as_mut().map_or_else(HashSet::new, |d| d.adapt(&monitors));
		let mut plans = match &desk {
			Some(desk) => desk::plans(&desk.theme, &desk.settings, &monitors),
			None => demo_plans(&options, &monitors, &mut painter, &wic)?,
		};
		stage("Direct2D、DirectWrite 和图标");
		let mut screens: Vec<Screen> = Vec::new();
		for (i, monitor) in monitors.iter().enumerate() {
			screens.push(displays::create_screen(&gpu, &painter, &wic, monitor, desk.as_ref().map(|d| &d.settings), std::mem::take(&mut plans[i]))?);
			stage("壁纸和分区");
		}
		unsafe { gpu.composition.Commit()? };
		let tray = desk.as_ref().map(|d| Tray::new(d.store_folder(), options.isolated)).transpose()?;
		// 安装好的和从正式版里试用的有托盘可以退出，不占用户的快捷键。
		if !options.isolated && !single::installed() && !crate::trial::active() {
			let modifiers = MOD_CONTROL | MOD_ALT | MOD_NOREPEAT;
			// 系统占着消息循环的时候，只有交给窗口的才收得到。
			if let Err(error) = unsafe { RegisterHotKey(tray.as_ref().map(|t| t.window), global::QUIT_KEY, modifiers, u32::from(VK_Q.0)) } {
				// 没有退出办法就不能留在桌面上。
				log(format_args!("退出快捷键 Ctrl+Alt+Q 注册失败，程序退出：{error}"));
				return Err(error);
			}
		}
		let source = options.live.unwrap_or(if options.isolated { Source::Off } else { Source::Desktop });
		let live = live::watch(source, options.live_interval, &gpu.device, monitors.iter().map(|m| m.area).reduce(Rect::union).unwrap_or_default())?;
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
		let numbers = screens.iter().flat_map(|s| &s.fences).map(|f| f.tabs.len()).sum();
		let mut app = Self {
			loss: Loss::new(options.device.clone(), options.live_interval, &gpu.device),
			gpu,
			painter,
			screens,
			drag: None,
			tab_drag: None,
			grip: None,
			boosted: false,
			ticking: false,
			flying: Vec::new(),
			boarding: VecDeque::new(),
			organizer: Organizer::default(),
			script: None,
			live,
			source,
			look_at: 0.0,
			hidden_since: None,
			cover: None,
			answered: 0,
			listing: false,
			watcher: None,
			watch: desk.is_some().then(Watch::new),
			desk,
			kinds: HashMap::new(),
			unsorted: false,
			settle_loose: None,
			dragging_out: false,
			peeking: None,
			engine_started: None,
			index_rebuild: Default::default(),
			fake_engine: false,
			peek_taken: false,
			privacy_taken: false,
			recording: false,
			pointer: None,
			cursor: None,
			lively: 0.0,
			glance_at: 0.0,
			rounds: 0,
			hurried: 0,
			hover: None,
			over: None,
			isolated: options.isolated,
			held: Mods::default(),
			focus: None,
			_keyboard: keyboard,
			read_at: 0.0,
			focused_by_reader: None,
			lead: None,
			anchor: None,
			band: None,
			catching: None,
			typing: Typing::default(),
			hook: None,
			opened: 0,
			press: None,
			target: None,
			raised: None,
			yielding: None,
			look_again: None,
			restacked: 0,
			stuck: None,
			turns: 0,
			veiled: false,
			unveil: None,
			rehearsing: false,
			aimed: None,
			entered: None,
			lingering: None,
			next: None,
			ready_menu: None,
			prepare_at: None,
			moved: 0.0,
			hover_since: 0.0,
			prepared: false,
			moves: 0,
			menus: 0,
			open_menus: Vec::new(),
			popped: None,
			offered: VecDeque::new(),
			asked: 0,
			waiting: HashMap::new(),
			questions: Vec::new(),
			answers: VecDeque::new(),
			operations: 0,
			operating: HashMap::new(),
			performed: Vec::new(),
			outcomes: VecDeque::new(),
			invoked: Vec::new(),
			updates: update::Updates::default(),
			veil: Veil::default(),
			tray,
			tasks: options.tasks,
			drawing: None,
			notices: Vec::new(),
			field: None,
			knock: None,
			tips: tips::Tips::default(),
			name_click: None,
			rename_soon: None,
			cut: HashSet::new(),
			arriving: None,
			smart_at: None,
			displays_at: None,
			wallpaper_at: None,
			ambience,
			restraint: Restraint::default(),
			aloft: Aloft::default(),
			ambience_at: None,
			paper_signature: wallpaper::signature(),
			drawable: !options.device.warp,
			hardware: app_hardware,
			pretend,
			panels: Vec::new(),
			smart_ahead: Default::default(),
			trial: None,
			icons: icons::Preview::default(),
			opened_panels: 0,
			preview: None,
			previews: 0,
			lend: crate::viewer::Lend::Never,
			tools: None,
			readiness: tools::Readiness::default(),
			seeking: None,
			sought: 0,
			replies: Vec::new(),
			strange: Vec::new(),
			numbers,
			titled: false,
			finished: (0, 0, 0),
			probe: "",
			dirty: false,
			plain_priority: options.plain_priority,
			received: 0,
			frames: FrameLog::default(),
			frame_file: options.frame_file,
			sketches: options.sketches,
			running: false,
			commits: 1,
			rest: rest::Rest::default(),
			painted: Vec::new(),
			task: Task::None,
			steps: options.steps,
			quit: false,
		};
		if watcher.is_some() {
			app.watcher = watcher;
			app.renew_looks();
			app.watch_portals();
			app.watch_clipboard();
			// 要在显示窗口之前装好：启动的那一阵子桌面可能正好被提到最前，没人纠正就一直盖着。
			layers::watch(app.watcher.as_ref().expect("刚放进去").reporter.clone());
		}
		app.give_notices();
		if options.crashed {
			app.notify(text::trial_label(), text::trial_crashed().to_owned(), None);
		}
		if options.install_failed {
			app.report_failed_install();
		}
		app.apply_explorer_menu();
		app.start_updates();
		app.apply_peek_hotkey(true);
		app.apply_privacy_hotkey(true);
		app.front_moved(unsafe { GetForegroundWindow() });
		if let Some(desk) = &app.desk {
			app.veil = Veil::at_start(&desk.settings);
			if app.veil.any() {
				app.show_veil(false);
			}
		}
		if !remapped.is_empty() {
			app.part(&remapped);
			app.keep_layout();
		}
		// 接管时要等图标取好才显示，由 `tend_desk` 来做。
		if app.desk.is_none() {
			app.show_windows()?;
			stage("显示窗口");
		}
		Ok(app)
	}

	fn show_windows(&mut self) -> Result<()> {
		for window in layers::low_windows(&self.screens) {
			unsafe { SetWindowPos(window, Some(HWND_TOP), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_SHOWWINDOW)? };
		}
		self.screens.iter_mut().for_each(Screen::open);
		// 换显示器时，亚克力先垫在了还没撤的旧窗口下面。
		layers::settle_backs(&self.screens);
		Ok(())
	}

	/// 后台还有没做完的要求，或者图标没取完。
	fn loading(&self) -> bool {
		self.listing || self.watcher.as_ref().is_some_and(|w| w.waiting(self.answered)) || self.desk.as_ref().is_some_and(|d| d.snapshot.is_none())
	}

	/// 系统要结束本程序，马上收拾好。
	pub fn leave(&mut self) {
		self.leave_desk();
		self.quit = true;
	}

	/// 系统占着消息循环的时候照常更新界面。
	pub fn tick(&mut self) -> Result<()> {
		self.tick_once().or_else(|error| self.survive(error))
	}

	fn tick_once(&mut self) -> Result<()> {
		self.handle_events()?;
		// 退出要等回到自己的消息循环。
		if self.quit {
			return Ok(());
		}
		self.ticking = true;
		let stepped = self.step();
		self.ticking = false;
		match stepped? {
			Next::Again | Next::Wait(..) | Next::Quit => {}
			next @ (Next::DragOut(..) | Next::Simulate(_)) => self.next = Some(next),
		}
		Ok(())
	}

	/// 走一步：处理后台结果、测量步骤和一帧动画，返回接着做什么。
	fn step(&mut self) -> Result<Next> {
		self.rounds += 1;
		// 没有设备可用的时候什么都画不了，等着重建。
		if let Some(until) = self.tend_loss() {
			if self.quit {
				self.leave_desk();
				log("退出");
				return Ok(Next::Quit);
			}
			return Ok(Next::Wait(((until - now()).max(0.0) * 1000.0).ceil() as u32, Vec::new()));
		}
		self.tend_tasks()?;
		// 没有动画时先收后台结果，测量步骤才看得到最新的状态。动画期间由每一帧来收。
		if !self.animating() {
			self.receive(usize::MAX)?;
			self.play()?;
		}
		self.tend_panels();
		self.tend_welcome()?;
		let tended = [self.tend_fallback(), self.tend_displays()?, self.tend_ambience()?, self.screens.iter_mut().filter_map(Screen::tend_acrylic).reduce(f64::min), self.tend_desk()?, self.tend_flights()?, self.tend_fences(), self.tend_locks(), self.tend_tips(), self.tend_smart(), self.tend_catching(), self.tend_rename()?, self.tend_layers(), self.tend_peek(), self.tend_aloft(), self.tend_preview(), self.tend_tools(), self.tend_marks(), self.tend_updates(), crate::rescue::tend(), self.tend_drawing()?, self.tend_rest()?, self.tend_memory(), self.tray.as_mut().and_then(Tray::tend), transfer::tend()];
		if !self.animating() {
			self.commit()?;
		}
		self.stand();
		let deadline = self.advance()?;
		if self.quit {
			self.leave_desk();
			log("退出");
			return Ok(Next::Quit);
		}
		if let Some(next) = self.next.take() {
			return Ok(next);
		}
		launch::BUSY.store(self.field.is_some() || self.menus > 0 && self.popped.is_some() || self.drag.is_some() || self.dragging_out || self.banding(), Ordering::Relaxed);
		self.glance();
		let look = self.look();
		// 飞行由合成器自己播，这里不用每次刷新都醒来。
		self.boost(self.animating() || self.flying());
		if self.animating() {
			self.set_running(true);
			let waited = now();
			// 系统占着消息循环时，叫醒这里的已经等过了。
			if !self.ticking {
				clock::wait();
			}
			self.frame(waited)?;
			self.hurried = 0;
			return Ok(Next::Again);
		}
		self.set_running(false);
		self.screens.iter_mut().for_each(Screen::rest_front);
		if self.live_state() != State::Playing && !self.mirroring() {
			for screen in &mut self.screens {
				screen.release_below(&self.gpu)?;
			}
		}
		self.settle_aloft()?;
		// 没有动画时阻塞到有消息、有后台结果，或者测量步骤、准备菜单到点，不定时唤醒。
		let read = self.tend_reader();
		let glance = (self.watches_hand() && self.pointer.is_none()).then_some(self.glance_at);
		let rest = [deadline, self.tend_menu(), glance, look, read];
		let timeout = self.pace(tended.into_iter().chain(rest));
		Ok(Next::Wait(timeout, self.watcher.iter().map(|w| w.ready).chain(self.live.iter().map(|l| l.ready)).chain(self.watch.iter().flat_map(Watch::ready)).chain(self.loss.watch.iter().map(|w| w.event)).collect()))
	}

	/// 等到最早的那个时刻还有多少毫秒，一个也没有就一直等。
	///
	/// 到点的事做完就该给出新的时刻。有一个总是停在过去，每次都不用等，就会占满一个核，所以接连太多次就歇一下。
	fn pace(&mut self, moments: impl Iterator<Item = Option<f64>>) -> u32 {
		let Some((place, at)) = moments.enumerate().filter_map(|(i, at)| Some((i, at?))).min_by(|a, b| a.1.total_cmp(&b.1)) else {
			self.hurried = 0;
			return u32::MAX;
		};
		let timeout = ((at - now()).max(0.0) * 1000.0).ceil() as u32;
		if timeout > 0 {
			self.hurried = 0;
			return timeout;
		}
		self.hurried = self.hurried.saturating_add(1);
		if self.hurried < HURRIED {
			return 0;
		}
		if self.hurried == HURRIED {
			// 自动检查时算不符，哪一套碰到了都看得出来。
			let result = if self.isolated { format!("操作检查{}：", script::verdict(false)) } else { String::new() };
			log(format_args!("{result}主循环接连 {HURRIED} 次没有等待，第 {place} 个时刻停在了 {:.1} 毫秒以前", (now() - at) * 1000.0));
		}
		BREATH
	}

	fn live_state(&self) -> State {
		self.live.as_ref().map_or(State::Gone, |l| l.state)
	}

	/// 动态壁纸有新画面就换上，停了就收拾。真正重画在提交的时候。
	fn play(&mut self) -> Result<()> {
		let capturing = self.may_capture();
		let Some(live) = &mut self.live else {
			return Ok(());
		};
		match live.next(&self.gpu)? {
			None => {}
			Some(Change::Frame(paper)) => self.screens.iter_mut().for_each(|s| s.show_live(Some(paper.clone()))),
			Some(Change::Stopped(state)) => {
				for screen in &mut self.screens {
					if state == State::Paused && capturing {
						screen.shrink_live(&self.gpu)?;
					} else {
						screen.show_live(None);
						screen.flush(&self.gpu, &self.painter)?;
						self.dirty = true;
					}
				}
				live.release();
				self.gpu.reclaim()?;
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
			// 置顶的那一对平时藏着，也排在别的窗口上面，不能拿来当终点。
			let own: Vec<HWND> = self.screens.iter().flat_map(|s| [s.canvas, s.input]).collect();
			let covers = windows_above(&own);
			let unused = !self.screens.iter().any(Screen::glazed);
			// 浮在应用上面的分区透出的是屏幕画面，用不着壁纸。
			let unseen = |s: &Screen| s.fences.iter().all(|f| if f.lifted { s.aloft(true).is_some() } else { covered(f.visible(), &covers) });
			let hidden = live::locked() || self.veil.fences || self.screens.iter().all(unseen);
			self.hidden_since = hidden.then(|| self.hidden_since.unwrap_or(at));
			let capturing = self.may_capture();
			let wanted = !unused && capturing && self.hidden_since.is_none_or(|since| at - since < HIDDEN);
			live.want(wanted);
			if !capturing && live.state == State::Paused && self.screens.iter().any(Screen::has_live) {
				// 分区都看不见的时候留着的那一张也不能再用。
				self.screens.iter_mut().for_each(|s| s.show_live(None));
				self.dirty = true;
			}
			self.restrain(at);
		}
		Some(self.look_at)
	}

	pub(crate) fn animating(&self) -> bool {
		now() < self.lively || self.banding() || self.drag.is_some() || self.tab_drag.is_some() || self.screens.iter().flat_map(|s| &s.fences).any(|f| f.roll.is_some() || f.scrolling.is_some() || f.slide.is_some()) || self.screens.iter().any(|s| s.misting() || s.wisping())
	}

	/// 可变刷新率的屏幕平时会降频，动起来时请合成器跑满。
	fn boost(&mut self, on: bool) {
		if std::mem::replace(&mut self.boosted, on) != on {
			clock::boost(on);
		}
	}

	fn set_running(&mut self, running: bool) {
		if self.running == running {
			return;
		}
		self.running = running;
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
			let cursor = d.hand.at(input);
			self.cursor = Some(cursor);
			self.cross(cursor)?;
			self.pull(cursor);
			self.pull_along()?;
			self.aim(cursor);
			self.connect(input)?;
		}
		if let Some(cursor) = self.cursor {
			self.hold(cursor);
		}
		if self.banding() {
			self.stretch(pointer::Hand::Real.at(input))?;
		}
		self.step_fences(input);
		self.scroll_step(input);
		self.receive(UPDATES_PER_FRAME)?;
		self.play()?;
		let committed = self.commit()?;
		self.frames.push(metrics::Frame { waited, woke, input, done: now(), id, target, committed });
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
				let (scroll, finished) = motion.length(at);
				if finished {
					f.scrolling = None;
				}
				if scroll != f.tab().scroll {
					f.tab_mut().scroll = scroll;
					let list = self.screens[screen].frame(fence).list();
					self.refresh(screen, fence, Some(&[list]));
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
				Update::Kind { key, name } => self.name_kind(key, name),
				Update::Overlay(index, path) => {
					if !self.strange.iter().any(|(i, _)| *i == index) {
						self.strange.push((index, path.to_string_lossy().into_owned()));
					}
				}
				Update::Updating(number, said) => self.update_said(number, said),
				Update::Panel(number, said) => self.panel_said(number, said)?,
				Update::Preview(number, said) => self.preview_said(number, said)?,
				Update::Tools(heard) => self.tools_heard(heard),
				Update::Listing { group, folder, entries, missing } => self.listed(group, &folder, entries, missing),
				Update::Lost { group, folder, names } => self.release_cells(group, &folder, &names),
				Update::Icon { owner, path, size, key, pixels, tint } => {
					let place = self.painter.add_icon(size, key, &pixels, tint)?;
					let group = match owner {
						Owner::Group(group) => group,
						Owner::Desktop => {
							self.desk_icon(&path, size, place);
							continue;
						}
						Owner::Title => {
							self.painter.set_folder(size, place);
							self.screens.iter_mut().for_each(|screen| (0..screen.fences.len()).for_each(|fence| screen.mark_bar(fence)));
							self.dirty = true;
							continue;
						}
					};
					let Some((screen, fence, tab)) = self.find_tab(group) else {
						continue;
					};
					let f = &mut self.screens[screen].fences[fence];
					let is_it = |i: &Item| i.path.as_deref() == Some(&path);
					let index = f.tabs[tab].group.items.iter().position(is_it).filter(|_| tab == f.active);
					// 取图标的时候文件可能已经没了，也可能被筛掉了。
					let changed = f.tabs[tab].all_mut().find(|i| is_it(i)).is_some_and(|item| item.icon.replace(place) != Some(place));
					if let Some(index) = index.filter(|_| changed) {
						let cell = self.cell(screen, fence, index);
						self.refresh(screen, fence, Some(&[cell]));
					}
				}
				Update::Autostart(error) => self.tell(text::menu_autostart(), text::autostart_failed(&error))?,
				Update::Survey { facts, purpose } => self.surveyed(&facts, purpose)?,
				Update::Moved(renamed) => renamed.iter().for_each(|(from, to)| self.rename_highlight(&from.to_string_lossy(), &to.to_string_lossy())),
				Update::Desktop(turn, event) => self.told(turn, event),
				Update::Seen(seen) => self.seen(seen)?,
				Update::Shifted(shift) => self.shifted(shift),
				Update::Searched(turn, said) => self.found(turn, said),
				Update::Unopened { error, searched: true, .. } => {
					// 不把搜到的是哪个文件写进日志。
					log(format_args!("打开搜到的文件失败：{error}"));
					self.notify(text::settings::file_search_title(), text::settings::search_file_failed().to_owned(), None);
				}
				Update::Unopened { name, error, searched: false } => {
					log(format_args!("打开失败：{error}"));
					if name == crate::sponsor::PAGE {
						self.tell(text::settings::support_author(), text::settings::sponsor_page_open_failed(&name))?;
					} else {
						self.tell(text::open_failed_title(), text::open_failed(&name, error.trim()))?;
					}
				}
				Update::DiskChanged => self.tell(text::open_failed_title(), text::settings::disk_changed().to_owned())?,
				Update::Chosen { menu, choice } => self.chosen(menu, choice)?,
				Update::Answered { number, answer } => self.answered(number, answer)?,
				Update::Operated { number, outcome } => self.operated(number, outcome)?,
				Update::Cut(cut) => self.show_cut(cut),
				Update::Finished { kind, ok, seconds } => {
					match kind {
						Kind::Menu => {
							self.menus -= 1;
							if self.menus == 0 {
								self.open_menus.clear();
							}
							self.finished.0 += 1;
						}
						Kind::Operation => self.finished.1 += 1,
					}
					self.finished.2 += usize::from(!ok);
					let name = if kind == Kind::Menu { "菜单" } else { "文件操作" };
					log(format_args!("{name}进程{}，从启动到退出 {seconds:.2} 秒", if ok { "正常结束" } else { "异常结束" }));
				}
				Update::Done { answered, loaded, failed, seconds } => {
					(self.answered, self.listing) = (answered, false);
					let waiting = self.loading();
					let mut used: HashSet<(i32, usize)> = self.desk_icons(waiting).into_iter().collect();
					let portals = self.screens.iter().flat_map(|s| s.fences.iter().flat_map(|f| &f.tabs).map(|t| (icon_size(s, t), t)));
					used.extend(portals.flat_map(|(size, t)| t.all().filter_map(move |i| Some((size, i.icon?)))));
					let kinds = used.len();
					self.painter.retain_icons(used);
					// 测刷新时一秒好几次，只记第一次和出错的。
					if self.commits < 200 || failed > 0 {
						let files = self.tabs().map(|t| t.group.items.len()).sum::<usize>();
						log(format_args!("内容已更新：分区里共 {files} 个，{} 种图标，这次取了 {loaded} 个，失败 {failed} 个，用了 {seconds:.2} 秒", kinds));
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
		let (frame, f) = (self.screens[screen].frame(fence), &self.screens[screen].fences[fence]);
		frame.cell(&f.flow, f.tab().scroll, index).intersect(frame.view()).unwrap_or_default()
	}

	/// 一个分区的内容要重画，`None` 是整个。提交之前一起画。
	fn refresh(&mut self, screen: usize, fence: usize, dirty: Option<&[Rect]>) {
		self.dirty = true;
		self.screens[screen].mark_content(fence, dirty);
	}

	/// 算出玻璃这一刻的样子，连同之前画过的东西统一提交一次。没有变化就不提交。
	fn commit(&mut self) -> Result<bool> {
		let at = now();
		self.fit_papers(false)?;
		self.restrain(at);
		for i in 0..self.screens.len() {
			let over = self.fence_under_cursor(i);
			let screen = &mut self.screens[i];
			self.dirty |= screen.unfold(&self.painter);
			let pace = self.restraint.pace(i);
			if screen.update_looks(&self.painter, at, self.cursor, over, &pace) {
				self.lively = at + LINGER;
			}
			self.dirty |= screen.tend_wisps(&self.gpu, at, &pace)?;
			self.dirty |= screen.flush(&self.gpu, &self.painter)?;
			// 分区一停下就要能点，不等玻璃的动效做完。拖动中途不用更新：鼠标已被捕获。
			if self.drag.is_none() && self.tab_drag.is_none() && screen.fences.iter().all(|f| f.slide.is_none()) {
				screen.update_region();
			}
		}
		if !self.dirty {
			return Ok(false);
		}
		if std::mem::take(&mut self.loss.fail) {
			return Err(Error::from_hresult(DXGI_ERROR_DEVICE_REMOVED));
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
		let window = self.pointer.map(|p| p.0).filter(|&w| self.screens[screen].owns(w))?;
		self.hit(window, self.cursor?)?.1.fence()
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
	let plan = |number: usize, group: Group, bounds: Rect| {
		let style = Style { filter: group.folder.is_some(), ..Style::default() };
		Plan { tabs: vec![Tab::new(number, group, style)], active: 0, bounds, rolled_up: false, locked: false }
	};
	let own = |(i, monitor): (usize, &Monitor)| {
		let numbers = (i..groups.len()).step_by(monitors.len());
		let places = arrange(monitor.work, &Metrics::new(monitor.scale), numbers.len(), 4, 3);
		numbers.zip(places).map(|(number, bounds)| plan(number, std::mem::take(&mut groups[number]), bounds)).collect()
	};
	Ok(monitors.iter().enumerate().map(own).collect())
}

/// 这个标签在这个显示器上用多大的图标。
fn icon_size(screen: &Screen, tab: &Tab) -> i32 {
	Frame { size: (0, 0), style: tab.style, metrics: screen.metrics }.icon()
}
