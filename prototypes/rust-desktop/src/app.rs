//! 窗口、消息循环、拖动和卷起，以及自动测量的步骤。

use std::cell::RefCell;
use std::collections::VecDeque;
use std::path::PathBuf;

use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::DirectComposition::{DCompositionBoostCompositorClock, DCompositionWaitForCompositorClock};
use windows::Win32::Graphics::Dwm::DwmFlush;
use windows::Win32::Graphics::Gdi::{EnumDisplayMonitors, GetMonitorInfoW, HDC, HMONITOR, MONITORINFO};
use windows::Win32::Graphics::Imaging::{CLSID_WICImagingFactory, IWICImagingFactory};
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};
use windows::Win32::UI::Input::KeyboardAndMouse::{MOD_ALT, MOD_CONTROL, MOD_NOREPEAT, RegisterHotKey, ReleaseCapture, SetCapture, VK_Q};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{BOOL, Error, Result, w};

use crate::content::Painter;
use crate::gpu::{DeviceOptions, Gpu, create_device};
use crate::metrics::{Frame, FrameLog, Memory, compositor_frame, cpu_seconds, largest_allocations, log, now, own_breakdown, process_age};
use crate::model::{Hit, Metrics, Point, Rect, Roll, arrange, circle, drag, hit_test};
use crate::scene::{FENCES, Sample};
use crate::screen::{Screen, Setup};
use crate::{snapshot, wallpaper};

const HOTKEY: i32 = 1;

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
	Idle(f64),
	/// 连续重画最上层分区并等显卡做完，量一帧的实际耗时。
	Bench(usize),
	CheckHit,
	Snapshot(PathBuf),
	Quit,
}

enum Task {
	None,
	Until(f64),
	Sampling { label: &'static str, left: u32, next: f64, max: Memory },
	Dragging { until: f64 },
	Rolling { left: usize, next: f64 },
	Idling { until: f64, commits: u64, cpu: f64, from: f64 },
}

#[derive(Clone, Copy)]
enum Event {
	Down(HWND, Point),
	Up(Point),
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

/// 自动拖动的速度，单位像素每秒。240 Hz 下每次刷新走 5 像素。
const SCRIPT_SPEED: f64 = 1200.0;

pub struct App {
	gpu: Gpu,
	painter: Painter,
	screens: Vec<Screen>,
	drag: Option<Dragging>,
	script_radius: Option<f64>,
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
	let mut app = App::new(options)?;
	app.run_loop()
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
		let icons = FENCES[..options.fences].iter().map(|f| f.items.len()).sum();
		let painter = Painter::new(&gpu, &wic, monitors[0].scale, icons)?;
		stage("Direct2D、DirectWrite 和图标");
		let mut screens: Vec<Screen> = Vec::new();
		for (i, monitor) in monitors.iter().enumerate() {
			let metrics = Metrics::new(monitor.scale);
			// 分区按显示器轮流分，单屏时全在这一屏。
			let samples: Vec<&'static Sample> = FENCES[..options.fences].iter().skip(i).step_by(monitors.len()).collect();
			let places = arrange(monitor.work, &metrics, samples.len(), 4, 3);
			let samples: Vec<(&'static Sample, Rect)> = samples.into_iter().zip(places).collect();
			let paper = wallpaper::load(&gpu, &wic, monitor.area)?;
			stage("壁纸");
			let (canvas, input) = create_windows(monitor.area)?;
			let setup = Setup { canvas, input, area: monitor.area, work: monitor.work, metrics };
			let first = screens.iter().flat_map(|s| &s.fences).map(|f| f.sample.items.len()).sum();
			screens.push(Screen::new(&gpu, &painter, setup, paper, &samples, first)?);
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
		log(format_args!(
			"启动完成：{} 个显示器，{} 个分区，{} 个图标，设备选项 {:?}",
			screens.len(),
			screens.iter().map(|s| s.fences.len()).sum::<usize>(),
			screens.iter().flat_map(|s| &s.fences).map(|f| f.sample.items.len()).sum::<usize>(),
			options.device,
		));
		Ok(Self {
			gpu,
			painter,
			screens,
			drag: None,
			script_radius: None,
			frames: FrameLog::default(),
			frame_file: options.frame_file,
			running: false,
			commits: 1,
			task: Task::None,
			steps: options.steps,
			quit: false,
		})
	}

	fn run_loop(&mut self) -> Result<()> {
		loop {
			let mut message = MSG::default();
			while unsafe { PeekMessageW(&mut message, None, 0, 0, PM_REMOVE) }.as_bool() {
				if message.message == WM_HOTKEY {
					self.quit = true;
				}
				unsafe {
					let _ = TranslateMessage(&message);
					DispatchMessageW(&message);
				}
				self.handle_events()?;
			}
			let deadline = self.advance()?;
			if self.quit {
				log("退出");
				return Ok(());
			}
			if self.animating() {
				self.set_running(true);
				wait_for_compositor();
				self.frame()?;
				continue;
			}
			self.set_running(false);
			for screen in &mut self.screens {
				screen.release_below(&self.gpu)?;
			}
			// 没有动画时阻塞到有消息或测量步骤到点，不定时唤醒。
			let timeout = deadline.map_or(u32::MAX, |at| ((at - now()).max(0.0) * 1000.0).ceil() as u32);
			unsafe { MsgWaitForMultipleObjectsEx(None, timeout, QS_ALLINPUT, MWMO_INPUTAVAILABLE) };
		}
	}

	fn animating(&self) -> bool {
		self.drag.is_some() || self.screens.iter().flat_map(|s| &s.fences).any(|f| f.roll.is_some())
	}

	fn set_running(&mut self, running: bool) {
		if self.running == running {
			return;
		}
		self.running = running;
		// 可变刷新率的屏幕平时会降频，动起来时请合成器跑满。
		let _ = unsafe { DCompositionBoostCompositorClock(running) };
		if running {
			self.frames.start();
		} else {
			log(format_args!("连续画面结束：{}", self.frames.summary()));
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
		let committed = self.present(&changed)?;
		self.frames.push(Frame { woke, input, done: now(), id, target, committed });
		Ok(())
	}

	/// 重画列出的分区并统一提交一次。没有变化就不提交。
	fn present(&mut self, changed: &[Vec<usize>]) -> Result<bool> {
		let mut any = false;
		for (i, changed) in changed.iter().enumerate() {
			if !changed.is_empty() {
				let dragging = self.drag.as_ref().filter(|d| d.screen == i).map(|d| d.fence);
				self.screens[i].repaint(&self.gpu, &self.painter, changed, dragging)?;
				any = true;
			}
		}
		if any {
			unsafe { self.gpu.composition.Commit()? };
			self.commits += 1;
		}
		Ok(any)
	}

	fn present_one(&mut self, screen: usize, changed: Vec<usize>) -> Result<bool> {
		let mut all = vec![Vec::new(); self.screens.len()];
		all[screen] = changed;
		self.present(&all)
	}

	fn handle_events(&mut self) -> Result<()> {
		while let Some(event) = EVENTS.with_borrow_mut(VecDeque::pop_front) {
			match event {
				Event::Down(window, point) => self.press(window, point)?,
				Event::Up(point) => self.release(Some(point))?,
				Event::DoubleClick(window, point) => {
					if let Some((screen, Hit::Title(fence))) = self.hit(window, point) {
						self.toggle(screen, fence)?;
					}
				}
				Event::Lost => self.release(None)?,
				Event::Quit => self.quit = true,
			}
		}
		Ok(())
	}

	fn hit(&self, window: HWND, point: Point) -> Option<(usize, Hit)> {
		let index = self.screens.iter().position(|s| s.input == window)?;
		let screen = &self.screens[index];
		Some((index, hit_test(&screen.order, &screen.visible(), &screen.metrics, point)))
	}

	fn press(&mut self, window: HWND, point: Point) -> Result<()> {
		let Some((screen, hit)) = self.hit(window, point) else {
			return Ok(());
		};
		let (Hit::Title(fence) | Hit::Chevron(fence) | Hit::Body(fence)) = hit else {
			return Ok(());
		};
		let affected = self.screens[screen].bring_to_front(fence)?;
		self.present_one(screen, affected)?;
		match hit {
			Hit::Title(_) => {
				let scripted = self.script_radius.take().map(|radius| (now(), radius));
				if scripted.is_none() {
					unsafe { SetCapture(window) };
				}
				let origin = self.screens[screen].fences[fence].bounds;
				self.drag = Some(Dragging { screen, fence, origin, from: point, scripted });
			}
			Hit::Chevron(_) => self.toggle(screen, fence)?,
			Hit::Body(_) | Hit::Desktop => {}
		}
		Ok(())
	}

	/// 结束拖动。松开时按松开的位置落定，而不是当时的鼠标位置。
	fn release(&mut self, point: Option<Point>) -> Result<()> {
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
		self.present_one(d.screen, vec![d.fence])?;
		Ok(())
	}

	fn toggle(&mut self, screen: usize, fence: usize) -> Result<()> {
		let s = &mut self.screens[screen];
		let title = s.metrics.title;
		let f = &mut s.fences[fence];
		f.collapsed = !f.collapsed;
		let to = if f.collapsed { title } else { f.bounds.height() };
		f.roll = Some(Roll { from: f.height, to, start: now() });
		// 箭头换个方向，和动画的第一帧一起提交。
		s.paint_content(&self.painter, fence)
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
				Task::Idling { until, commits, cpu, from } => {
					if at < *until {
						return Ok(Some(*until));
					}
					let used = cpu_seconds() - *cpu;
					log(format_args!(
						"静止 {:.1} 秒：提交 {} 次，CPU {:.1} 毫秒，相当于单核的 {:.4}%",
						at - *from,
						self.commits - *commits,
						used * 1000.0,
						used / (at - *from) * 100.0,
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
				let screen = &self.screens[0];
				let target = target % screen.fences.len();
				let bounds = screen.fences[target].bounds;
				log(format_args!("自动拖动「{}」{seconds} 秒，半径 {radius} 像素", screen.fences[target].sample.title));
				self.script_radius = Some(radius);
				post(screen, WM_LBUTTONDOWN, Point { x: bounds.left + bounds.width() / 3, y: bounds.top + screen.metrics.title / 2 })?;
				Task::Dragging { until: at + seconds }
			}
			Step::Roll(times) => {
				log(format_args!("自动卷起和展开，共 {times} 次"));
				Task::Rolling { left: times, next: at }
			}
			Step::Idle(seconds) => Task::Idling { until: at + seconds, commits: self.commits, cpu: cpu_seconds(), from: at },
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
	let (x, y) = (point.x - screen.area.left, point.y - screen.area.top);
	let position = (x as u16 as u32 | (y as u16 as u32) << 16) as isize;
	unsafe { PostMessageW(Some(screen.input), message, WPARAM(0), LPARAM(position)) }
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
	let point = || {
		let mut p = POINT { x: i32::from(lparam.0 as i16), y: i32::from((lparam.0 >> 16) as i16) };
		let _ = unsafe { windows::Win32::Graphics::Gdi::ClientToScreen(window, &mut p) };
		Point { x: p.x, y: p.y }
	};
	match message {
		WM_LBUTTONDOWN => push(Event::Down(window, point())),
		WM_LBUTTONDBLCLK => push(Event::DoubleClick(window, point())),
		WM_LBUTTONUP => push(Event::Up(point())),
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
