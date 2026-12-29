//! 动态壁纸：取资源管理器的桌面窗口，当玻璃的底图。
//!
//! 壁纸程序把自己的窗口挂在桌面窗口下面。分区窗口不在那里，别的程序也不在，所以不会拍到自己，也不会带进别的窗口。
//! 画面只留在显存里，不读回，也不保存。

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::Duration;

use windows::Foundation::{TimeSpan, TypedEventHandler};
use windows::Graphics::Capture::{Direct3D11CaptureFrame, Direct3D11CaptureFramePool, GraphicsCaptureItem, GraphicsCaptureSession};
use windows::Graphics::DirectX::Direct3D11::IDirect3DDevice;
use windows::Win32::Foundation::{E_ACCESSDENIED, E_NOINTERFACE, HANDLE, HWND, RECT, REGDB_E_CLASSNOTREG};
use windows::Win32::Graphics::Direct3D11::{ID3D11Device, ID3D11ShaderResourceView, ID3D11Texture2D};
use windows::Win32::Graphics::Dxgi::IDXGIDevice;
use windows::Win32::System::StationsAndDesktops::{CloseDesktop, DESKTOP_CONTROL_FLAGS, DESKTOP_READOBJECTS, OpenDesktopW, OpenInputDesktop, SetThreadDesktop};
use windows::Win32::System::Threading::{CreateEventW, SetEvent};
use windows::Win32::System::WinRT::Direct3D11::{CreateDirect3D11DeviceFromDXGIDevice, IDirect3DDxgiInterfaceAccess};
use windows::Win32::System::WinRT::Graphics::Capture::IGraphicsCaptureItemInterop;
use windows::Win32::System::WinRT::{RO_INIT_MULTITHREADED, RoInitialize};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{Error, Interface, PCWSTR, Result, factory, w};

use crate::clock::pretend_old;
use crate::desktop::host;
use crate::film::Film;
use crate::gpu::{Gpu, Wallpaper};
use crate::metrics::{log, now};
use crate::mirror::pixels;
use crate::model::Rect;

/// 两帧最少隔多久，每秒约 60 帧。系统只在刷新时送帧，比 1/60 秒略短才不会错过。
const INTERVAL: Duration = Duration::from_millis(16);
/// 不限制帧率时的间隔。
const SHORTEST: u64 = 4;

/// 隔多久看一次动态壁纸还在不在，单位毫秒。
const POLL: u32 = 3000;

/// 取景失败以后过多少秒再试。
const RETRY: f64 = 30.0;

/// 能枚举窗口，也能建窗口。取景组件要在这个桌面上建一个看不见的消息窗口，没有权限会直接结束进程。
const DESKTOP_RIGHTS: u32 = 0x43;

/// 底图从哪里来。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Source {
	/// 不管动态壁纸。
	Off,
	/// 真实桌面上的动态壁纸。
	Desktop,
	/// 照常查找，但总是找不到，量内存用。
	Missing,
	/// 测试画面，屏幕每次刷新都在变。
	Moving,
	/// 测试画面，每秒恰好变 60 次。
	Sixty,
	/// 测试画面，不动。
	Still,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum State {
	/// 没有动态壁纸。
	#[default]
	Gone,
	/// 有动态壁纸，但分区都看不见，没有取景。
	Paused,
	Playing,
}

/// 界面线程要做的事。
pub enum Change {
	/// 换成这一帧。
	Frame(Wallpaper),
	/// 停止取景了，画面马上就放掉。
	Stopped(State),
}

enum News {
	Started(Stream),
	Stopped(State),
}

struct Stream {
	pool: Direct3D11CaptureFramePool,
	/// 画面对应的屏幕范围。
	place: Rect,
	/// 浮点格式的画面。
	hdr: bool,
}

/// 两个线程共用的开关。
struct Shared {
	wanted: AtomicBool,
	/// 测试画面在不在，模拟壁纸程序启动和退出。
	present: AtomicBool,
	/// 系统最近一次送来新画面的时刻，存的是浮点数的二进制。
	arrived: AtomicU64,
	/// 系统一共送来几次。
	sent: AtomicU64,
	/// 两帧最少隔多久，微秒。
	interval: AtomicU64,
	/// 按浮点格式取。
	hdr: AtomicBool,
	/// 开关变了，叫醒取景线程。句柄只是一个编号，进程结束前一直有效。
	wake: isize,
}

pub struct Live {
	shared: Arc<Shared>,
	news: Receiver<News>,
	/// 有新的一帧或者状态变了时置位，给界面线程的等待用。
	pub ready: HANDLE,
	pub state: State,
	stream: Option<Stream>,
	/// 间隔由命令行定死了。
	fixed: bool,
	/// 停在现在这一帧，新的先不取。
	held: bool,
	/// 正在用的一帧。着色器直接读它，换下来以后才能还给系统。
	frame: Option<Direct3D11CaptureFrame>,
	/// 换下来的一帧，等新画面提交以后再还。
	spent: Option<Direct3D11CaptureFrame>,
	/// 帧池里的几张纹理轮流用，各建一次视图。
	views: Vec<(ID3D11Texture2D, ID3D11ShaderResourceView)>,
	/// 还没提交的这一帧是什么时候送来的。
	pending: Option<f64>,
	/// 换上的每一帧是什么时候送来的，到提交用了多久，单位秒。只在测量时记，平时是空的。
	pub shown: Option<Vec<(f64, f32)>>,
}

/// 开始盯着动态壁纸。
pub fn watch(source: Source, interval: Option<Duration>, device: &ID3D11Device, screens: Rect) -> Result<Option<Live>> {
	if source == Source::Off {
		return Ok(None);
	}
	let (sender, news) = channel();
	let event = || unsafe { CreateEventW(None, false, false, None) };
	let (ready, wake) = (event()?, event()?);
	let shared = Arc::new(Shared { wanted: true.into(), present: true.into(), arrived: 0.into(), sent: 0.into(), interval: (interval.unwrap_or(INTERVAL).as_micros() as u64).into(), hdr: false.into(), wake: wake.0 as isize });
	let worker = Worker { source, screens, device: device.clone(), shared: shared.clone(), sender, ready: ready.0 as isize };
	std::thread::Builder::new()
		.name("live".to_owned())
		.spawn(move || {
			if let Err(error) = worker.run() {
				log(format_args!("动态壁纸不可用：{error}"));
			}
		})
		.expect("系统无法创建线程");
	Ok(Some(Live { shared, news, ready, state: State::Gone, stream: None, fixed: interval.is_some(), held: false, frame: None, spent: None, views: Vec::new(), pending: None, shown: None }))
}

impl Live {
	/// 要不要取景。分区都看不见时不用。
	pub fn want(&self, wanted: bool) {
		self.set(&self.shared.wanted, wanted);
	}

	/// 多久换一帧，单位秒，0 是不限制，空的是停在现在这一帧。
	pub fn pace(&mut self, interval: Option<f64>) {
		if std::mem::replace(&mut self.held, interval.is_none()) && !self.held {
			// 停着的时候系统已经写好了下一帧，不会再通知。
			let _ = unsafe { SetEvent(self.ready) };
		}
		if let Some(interval) = interval.filter(|_| !self.fixed) {
			let micros = ((interval * 1000.0) as u64).max(SHORTEST) * 1000;
			if self.shared.interval.swap(micros, Ordering::Relaxed) != micros {
				let _ = unsafe { SetEvent(HANDLE(self.shared.wake as *mut _)) };
			}
		}
	}

	/// 要不要按浮点格式取，HDR 显示器用。
	pub fn bright(&self, hdr: bool) {
		self.set(&self.shared.hdr, hdr);
	}

	/// 系统一共送来几帧，包括没来得及换上的。
	pub fn sent(&self) -> u64 {
		self.shared.sent.load(Ordering::Relaxed)
	}

	/// 测试画面在不在。
	pub fn present(&self, present: bool) {
		self.set(&self.shared.present, present);
	}

	fn set(&self, flag: &AtomicBool, value: bool) {
		if flag.swap(value, Ordering::Relaxed) != value {
			let _ = unsafe { SetEvent(HANDLE(self.shared.wake as *mut _)) };
		}
	}

	/// 取最新的变化。没有时返回空，不等待。
	pub fn next(&mut self, gpu: &Gpu) -> Result<Option<Change>> {
		while let Ok(news) = self.news.try_recv() {
			match news {
				News::Started(stream) => {
					self.views.clear();
					self.stream = Some(stream);
				}
				News::Stopped(state) => {
					self.state = state;
					return Ok(Some(Change::Stopped(state)));
				}
			}
		}
		let Some(stream) = self.stream.as_ref().filter(|_| !self.held) else {
			return Ok(None);
		};
		let Ok(frame) = stream.pool.TryGetNextFrame() else {
			return Ok(None);
		};
		let texture: ID3D11Texture2D = unsafe { frame.Surface()?.cast::<IDirect3DDxgiInterfaceAccess>()?.GetInterface()? };
		let view = match self.views.iter().find(|v| v.0 == texture) {
			Some((_, view)) => view.clone(),
			None => {
				let view = gpu.view(&texture)?;
				self.views.push((texture, view.clone()));
				view
			}
		};
		self.pending = Some(f64::from_bits(self.shared.arrived.load(Ordering::Relaxed)));
		self.spent = self.frame.replace(frame);
		self.state = State::Playing;
		let place = stream.place;
		Ok(Some(Change::Frame(Wallpaper { hdr: stream.hdr, ..Wallpaper::new(view, place) })))
	}

	/// 新画面已经提交，可以归还换下来的一帧。
	pub fn committed(&mut self, at: f64) {
		if let Some(frame) = self.spent.take() {
			let _ = frame.Close();
		}
		if let (Some(arrived), Some(shown)) = (self.pending.take(), &mut self.shown) {
			shown.push((arrived, (at - arrived) as f32));
		}
	}

	/// 停止取景以后放掉全部画面。
	pub fn release(&mut self) {
		for frame in self.spent.take().into_iter().chain(self.frame.take()) {
			let _ = frame.Close();
		}
		self.pending = None;
		self.stream = None;
		self.views.clear();
	}
}

/// 屏幕锁着，或者停在需要管理员确认的界面。这时本程序打不开正在显示的桌面。
pub fn locked() -> bool {
	unsafe { OpenInputDesktop(DESKTOP_CONTROL_FLAGS(0), false, DESKTOP_READOBJECTS).map(|d| CloseDesktop(d)).is_err() }
}

/// 取哪里的画面。
#[derive(Clone, Copy, PartialEq)]
enum Target {
	Window(HWND),
	Film,
}

struct Worker {
	source: Source,
	/// 全部显示器合起来的范围，测试画面铺满它。
	screens: Rect,
	device: ID3D11Device,
	shared: Arc<Shared>,
	sender: Sender<News>,
	ready: isize,
}

impl Worker {
	fn run(self) -> Result<()> {
		unsafe {
			if matches!(self.source, Source::Desktop | Source::Missing) {
				// 自动测试时进程在隔离桌面上，要换到真实桌面才找得到壁纸的窗口。平时本来就在，不起作用。
				SetThreadDesktop(OpenDesktopW(w!("Default"), DESKTOP_CONTROL_FLAGS(0), false, DESKTOP_RIGHTS)?)?;
			}
		}
		let mut film = None;
		let mut open: Option<(Target, (i32, i32), bool, Session)> = None;
		let mut told = State::Gone;
		let mut hold = 0.0;
		let mut interval = 0;
		let mut unsupported = false;
		loop {
			let wanted_interval = self.shared.interval.load(Ordering::Relaxed);
			if let Some((.., session)) = open.as_ref().filter(|_| wanted_interval != interval) {
				session.limit(wanted_interval);
			}
			interval = wanted_interval;
			let target = self.find().filter(|_| !unsupported && now() >= hold);
			let wanted = self.shared.wanted.load(Ordering::Relaxed);
			let hdr = self.shared.hdr.load(Ordering::Relaxed);
			// 换了分辨率以后壁纸的窗口也变大变小，要重新取景。
			if open.as_ref().is_some_and(|o| !wanted || target != Some(o.0) || hdr != o.2 || extent(o.0).is_some_and(|size| size != o.1)) {
				open = None;
			}
			if let Some(target) = target.filter(|_| wanted && open.is_none()) {
				match self.start(target, &mut film, hdr) {
					Ok((session, stream)) => {
						log(format_args!("开始取景，画面 {}×{}", stream.place.width(), stream.place.height()));
						open = Some((target, extent(target).unwrap_or_default(), hdr, session));
						told = State::Playing;
						self.tell(News::Started(stream));
					}
					// 再试也一样，当作没有动态壁纸，用静态的那张。
					Err(error) if [E_NOINTERFACE, REGDB_E_CLASSNOTREG].contains(&error.code()) => {
						log(format_args!("系统不支持无边框取景，玻璃用静态的壁纸：{error}"));
						unsupported = true;
						continue;
					}
					Err(error) => {
						log(format_args!("取景失败，{RETRY} 秒后再试：{error}"));
						hold = now() + RETRY;
						continue;
					}
				}
			}
			let state = match (&open, target) {
				(Some(_), _) => State::Playing,
				(None, Some(_)) => State::Paused,
				(None, None) => State::Gone,
			};
			if state != told {
				log(if state == State::Paused { "分区都看不见，停止取景" } else { "动态壁纸没有了" });
				told = state;
				self.tell(News::Stopped(state));
			}
			unsafe {
				// 取景组件和测试画面要靠这个线程的消息循环干活。
				let mut message = MSG::default();
				while PeekMessageW(&mut message, None, 0, 0, PM_REMOVE).as_bool() {
					DispatchMessageW(&message);
				}
				MsgWaitForMultipleObjectsEx(Some(&[HANDLE(self.shared.wake as *mut _)]), POLL, QS_ALLINPUT, MWMO_INPUTAVAILABLE);
			}
		}
	}

	fn tell(&self, news: News) {
		if self.sender.send(news).is_ok() {
			let _ = unsafe { SetEvent(HANDLE(self.ready as *mut _)) };
		}
	}

	fn find(&self) -> Option<Target> {
		match self.source {
			Source::Off => None,
			Source::Missing => {
				find_wallpaper();
				None
			}
			Source::Desktop => find_wallpaper(),
			Source::Moving | Source::Sixty | Source::Still => self.shared.present.load(Ordering::Relaxed).then_some(Target::Film),
		}
	}

	fn start(&self, target: Target, film: &mut Option<Film>, hdr: bool) -> Result<(Session, Stream)> {
		// 找到动态壁纸才需要，没有的人不用为它多占内存。重复调用没有影响。
		unsafe { RoInitialize(RO_INIT_MULTITHREADED)? };
		let (item, origin) = match target {
			Target::Window(window) => unsafe {
				let mut bounds = RECT::default();
				GetWindowRect(window, &mut bounds)?;
				let interop = factory::<GraphicsCaptureItem, IGraphicsCaptureItemInterop>()?;
				(interop.CreateForWindow::<GraphicsCaptureItem>(window)?, (bounds.left, bounds.top))
			},
			Target::Film => {
				if film.is_none() {
					*film = Some(Film::new((self.screens.width(), self.screens.height()), self.source)?);
				}
				(GraphicsCaptureItem::CreateFromVisual(&film.as_ref().expect("刚放进去").visual)?, (self.screens.left, self.screens.top))
			}
		};
		let size = item.Size()?;
		let device: IDirect3DDevice = unsafe { CreateDirect3D11DeviceFromDXGIDevice(&self.device.cast::<IDXGIDevice>()?)? }.cast()?;
		// 一张正在用，一张给系统写下一帧。
		let pool = Direct3D11CaptureFramePool::CreateFreeThreaded(&device, pixels(hdr), 2, size)?;
		let (ready, shared) = (self.ready, self.shared.clone());
		pool.FrameArrived(&TypedEventHandler::new(move |_, _| {
			shared.arrived.store(now().to_bits(), Ordering::Relaxed);
			shared.sent.fetch_add(1, Ordering::Relaxed);
			let _ = unsafe { SetEvent(HANDLE(ready as *mut _)) };
			Ok(())
		}))?;
		let session = Session { session: pool.CreateCaptureSession(&item)?, pool };
		session.session.SetIsCursorCaptureEnabled(false)?;
		// Windows 10 去不掉黄框，那里没有下面这个接口。
		if pretend_old() {
			return Err(E_NOINTERFACE.into());
		}
		session.session.SetIsBorderRequired(false)?;
		// 系统可能忽略请求。去不掉黄框就不取景。
		if session.session.IsBorderRequired()? {
			return Err(Error::new(E_ACCESSDENIED, "系统不允许无边框取景"));
		}
		session.limit(self.shared.interval.load(Ordering::Relaxed));
		session.session.StartCapture()?;
		let stream = Stream { pool: session.pool.clone(), place: Rect::new(origin.0, origin.1, size.Width, size.Height), hdr };
		Ok((session, stream))
	}
}

/// 动态壁纸的窗口有多大，测试画面不会变。
fn extent(target: Target) -> Option<(i32, i32)> {
	let Target::Window(window) = target else {
		return None;
	};
	let mut bounds = RECT::default();
	unsafe { GetWindowRect(window, &mut bounds).ok()? };
	Some((bounds.right - bounds.left, bounds.bottom - bounds.top))
}

/// 正在进行的取景，丢掉就停止。
struct Session {
	session: GraphicsCaptureSession,
	pool: Direct3D11CaptureFramePool,
}

impl Session {
	/// 两帧最少隔 `micros` 微秒。旧系统不能限制帧率，照样能用。
	fn limit(&self, micros: u64) {
		let _ = self.session.SetMinUpdateInterval(TimeSpan { duration: micros as i64 * 10 });
	}
}

impl Drop for Session {
	fn drop(&mut self) {
		let _ = self.session.Close();
		let _ = self.pool.Close();
	}
}

/// 桌面上铺着动态壁纸。
pub fn is_animated() -> bool {
	find_wallpaper().is_some()
}

/// 找动态壁纸所在的顶层窗口，判断方法和 WPF 版的 `WallpaperBlur.WallpaperWindows` 一样：
/// 桌面窗口和它的工作窗口下面平时只有资源管理器自己的窗口，出现别的程序的可见窗口就是动态壁纸。
fn find_wallpaper() -> Option<Target> {
	let next = |parent: Option<HWND>, after: Option<HWND>, class: PCWSTR| unsafe { FindWindowExW(parent, after, class, None).ok() };
	let children = |parent: Option<HWND>, class: PCWSTR| std::iter::successors(next(parent, None, class), move |&w| next(parent, Some(w), class));
	let visible = |window: HWND| unsafe { IsWindowVisible(window) }.as_bool();
	let (desktop, explorer) = host::progman()?;
	let foreign = |host: HWND| children(Some(host), PCWSTR::null()).any(|w| visible(w) && host::process_of(w) != explorer);
	if foreign(desktop) || children(Some(desktop), w!("WorkerW")).any(foreign) {
		return Some(Target::Window(desktop));
	}
	children(None, w!("WorkerW")).find(|&w| visible(w) && host::process_of(w) == explorer && foreign(w)).map(Target::Window)
}
