//! 浮在应用上面的液态玻璃：折射下面的应用，不是壁纸。规则与 WPF 版 `GlassLive` 一致。
//!
//! 分区贴着桌面时下面只有壁纸，不用取屏幕。点击浮起、临时展开和速览时才取，放回桌面马上停。
//! 取的是整块显示器，排除掉分区自己和盖在它上面的窗口。变化都在玻璃以外时不重画。

use std::sync::Once;
use std::sync::mpsc::{Receiver, TryRecvError, channel};
use std::time::Duration;

use windows::Win32::Foundation::{E_FAIL, E_NOINTERFACE};
use windows::Win32::Graphics::Direct3D11::ID3D11PixelShader;
use windows::Win32::Graphics::Gdi::{MONITOR_DEFAULTTONULL, MonitorFromRect};
use windows::Win32::System::Com::CoIncrementMTAUsage;
use windows::Win32::UI::WindowsAndMessaging::WM_APP;

use super::*;
use crate::film::stripes;
use crate::gpu::{Wallpaper, screen_glass};
use crate::mirror::{Mirror, covering};

/// 屏幕上有新画面，只为了叫醒主循环，收到不用做什么。
const MIRRORED: u32 = WM_APP + 10;

/// 取不到以后隔多久再试，单位秒。
const RETRY: f64 = 30.0;
/// 锁着屏、换了分辨率这类很快会好的，隔这么久再看。
const SOON: f64 = 1.0;
/// 核对过这么多次，画面里都没有分区自己，就不再核对。
const ENOUGH: u32 = 3;
/// 停在一帧上时，隔这么久看一次能不能接着动。
const HELD: f64 = 0.25;

#[derive(Default)]
pub(super) struct Aloft {
	/// 每个显示器两份，前一份给贴着桌面的那一层，后一份给盖住应用的那一层。
	held: Vec<[Held; 2]>,
	/// 按浮点格式取，HDR 显示器用。只管这次运行，不存进配置。
	pub(super) hdr: bool,
	/// 系统不支持，不用再试。
	unsupported: bool,
	/// 核对过几次，画面里没有分区自己。
	trusted: u32,
	/// 有刚放掉的画面，停下来时让驱动真的收回去。
	spent: bool,
}

/// 后台打开好的取景。
struct Opened {
	mirror: Mirror,
	/// 排除不掉的窗口。
	refused: Vec<isize>,
	/// 画它要用的着色器，还没有时一起建好。
	shader: Option<ID3D11PixelShader>,
}

#[derive(Default)]
struct Held {
	mirror: Option<Mirror>,
	/// 正在后台打开，要十几毫秒，不能让画面等着。
	opening: Option<Receiver<Result<Opened>>>,
	/// 从什么时候开始取的，换过几帧，其中几帧要重画，停的时候记进日志。
	tally: (f64, u32, u32),
	/// 正在取的是不是浮点格式。
	hdr: bool,
	/// 定好了多久换一帧。
	interval: Option<f64>,
	/// 取不到，到这个时刻再试。
	again: f64,
	/// 系统不肯排除的一批窗口。有的系统只能排除本程序自己的。
	refused: Vec<isize>,
}

impl Held {
	/// 排除自己和盖在上面的窗口。别的程序的窗口排除不掉就算了，自己的必须排除，不然会把自己又折射一遍。
	fn exclude(&mut self, window: HWND, reach: Rect) -> Result<()> {
		let Some(mirror) = &mut self.mirror else {
			return Ok(());
		};
		let covers = covering(window, reach);
		if covers != self.refused {
			match mirror.exclude(covers.clone()) {
				Ok(_) => return Ok(()),
				Err(error) => log(format_args!("有窗口排除不掉，玻璃的边上可能透出它：{error}")),
			}
			self.refused = covers;
		}
		mirror.exclude(own(&self.refused)).map(|_| ())
	}
}

/// 在后台开始取一个显示器的画面，好了就给 `window` 送消息。
fn open(gpu: &Gpu, area: Rect, hdr: bool, window: HWND, reach: Rect) -> Receiver<Result<Opened>> {
	static SHARED: Once = Once::new();
	// 打开用的线程马上就结束，要有别的什么留着系统给这些对象的环境。
	SHARED.call_once(|| _ = unsafe { CoIncrementMTAUsage() });
	let (sender, receiver) = channel();
	let (device, primed, window) = (gpu.device.clone(), gpu.is_primed(), window.0 as isize);
	std::thread::Builder::new()
		.name("aloft".to_owned())
		.spawn(move || {
			let window = HWND(window as *mut _);
			let start = || {
				let shader = if primed { None } else { Some(screen_glass(&device)?) };
				let bounds = RECT { left: area.left, top: area.top, right: area.right, bottom: area.bottom };
				let monitor = unsafe { MonitorFromRect(&bounds, MONITOR_DEFAULTTONULL) };
				let hidden = covering(window, reach);
				let open = |hidden: Vec<isize>| Mirror::open(&device, (monitor, area, hdr), hidden, window, MIRRORED);
				let (mirror, refused) = match open(hidden.clone()) {
					Ok(mirror) => (mirror, Vec::new()),
					Err(error) if error.code() == E_NOINTERFACE => return Err(error),
					Err(_) => (open(own(&hidden))?, hidden),
				};
				Ok(Opened { mirror, refused, shader })
			};
			// 主程序已经不要了就在这里关掉。
			let _ = sender.send(start());
			let _ = unsafe { PostMessageW(Some(window), MIRRORED, WPARAM(0), LPARAM(0)) };
		})
		.expect("系统无法创建线程");
	receiver
}

/// 本程序主进程的窗口。
fn own(windows: &[isize]) -> Vec<isize> {
	windows.iter().copied().filter(|&w| layers::process_of(HWND(w as *mut _)) == std::process::id()).collect()
}

impl App {
	/// 取景按不按浮点格式来。
	pub(super) fn set_hdr(&mut self, on: bool) {
		if std::mem::replace(&mut self.aloft.hdr, on) != on {
			log(if on { "取景改用浮点格式" } else { "取景改用普通格式" });
			// 开着的窗口也要跟着换。
			self.received += 1;
		}
	}

	/// 不再取屏幕，换了设备或者显示器以后用。
	pub(super) fn drop_aloft(&mut self) {
		self.aloft.held.clear();
	}

	/// 锁屏了，画面已经没有用，解锁以后重新取。
	pub(super) fn pause_aloft(&mut self) {
		for held in self.aloft.held.iter_mut().flatten().filter(|h| h.mirror.is_some() || h.opening.is_some()) {
			(held.mirror, held.opening, held.again) = (None, None, now() + SOON);
		}
	}

	/// 正在取屏幕。
	pub(super) fn mirroring(&self) -> bool {
		self.aloft.held.iter().flatten().any(|h| h.mirror.is_some())
	}

	/// 停下来以后，把放掉的画面真的还回去。
	pub(super) fn settle_aloft(&mut self) -> Result<()> {
		if std::mem::take(&mut self.aloft.spent) { self.gpu.reclaim() } else { Ok(()) }
	}

	/// 浮在应用上面的玻璃换上新的屏幕画面，不用了就停。返回下次再看的时刻。
	pub(super) fn tend_aloft(&mut self) -> Option<f64> {
		if let Some(live) = &self.live {
			live.bright(self.aloft.hdr);
		}
		let (allowed, peeking) = (!self.aloft.unsupported && !self.veil.fences && self.may_mirror(), self.peeking.is_some());
		self.aloft.held.resize_with(self.screens.len(), Default::default);
		let mut due: Option<f64> = None;
		for screen in 0..self.screens.len() {
			for front in [false, true] {
				let areas = if allowed && (front || peeking) { self.screens[screen].glasses(front) } else { Vec::new() };
				let next = self.tend_layer(screen, front, &areas).unwrap_or_else(|error| {
					log(format_args!("玻璃底下的屏幕画面取不到，先透出壁纸：{error}"));
					self.aloft.unsupported |= error.code() == E_NOINTERFACE;
					self.stop_layer(screen, front, now() + RETRY);
					None
				});
				due = [due, next].into_iter().flatten().reduce(f64::min);
			}
		}
		due
	}

	/// 不取了，换回壁纸，`again` 以前不再试。
	fn stop_layer(&mut self, screen: usize, front: bool, again: f64) {
		let held = std::mem::replace(&mut self.aloft.held[screen][usize::from(front)], Held { again, ..Default::default() });
		if let Some(mirror) = &held.mirror {
			let (since, frames, drawn) = held.tally;
			let (compared, same, seconds) = mirror.compared;
			log(format_args!(
				"不再取屏幕画面，取了 {:.1} 秒，{frames} 帧，其中 {drawn} 帧要重画；比过 {compared} 次，{same} 次其实没有变，平均 {:.2} 毫秒",
				now() - since,
				seconds * 1000.0 / f64::from(compared.max(1))
			));
		}
		if self.screens[screen].aloft(front).is_some() {
			self.screens[screen].show_aloft(front, None, true);
			self.aloft.spent = true;
			self.dirty = true;
		}
	}

	/// 照看一个显示器的一层，`areas` 是这一层看得见的玻璃。
	fn tend_layer(&mut self, screen: usize, front: bool, areas: &[Rect]) -> Result<Option<f64>> {
		let (hdr, moving) = (self.aloft.hdr, self.animating());
		let Some(reach) = areas.iter().copied().reduce(Rect::union) else {
			self.stop_layer(screen, front, 0.0);
			return Ok(None);
		};
		let s = &mut self.screens[screen];
		if self.isolated {
			// 自动检查时不取真实的屏幕。
			if s.aloft(front).is_none_or(|p| p.hdr != hdr) {
				s.show_aloft(front, Some(Wallpaper { screen: true, ..stripes(&self.gpu, s.area, hdr)? }), true);
				self.dirty = true;
			}
			return Ok(None);
		}
		let window = if front { s.windows()[2] } else { s.canvas };
		// 核对要把分区的内容另画一遍，不和动画抢时间。
		let doubtful = self.aloft.trusted < ENOUGH && !moving;
		let film = self.restraint.film(&self.gpu.quality, screen);
		let held = &mut self.aloft.held[screen][usize::from(front)];
		if held.hdr != hdr {
			(held.mirror, held.opening) = (None, None);
		}
		let at = now();
		if held.mirror.is_none() {
			let Some(opening) = &held.opening else {
				if at < held.again {
					return Ok(Some(held.again));
				}
				if live::locked() {
					held.again = at + SOON;
					return Ok(Some(held.again));
				}
				(held.hdr, held.opening, held.tally) = (hdr, Some(open(&self.gpu, s.area, hdr, window, reach)), (at, 0, 0));
				return Ok(None);
			};
			let Opened { mirror, refused, shader } = match opening.try_recv() {
				Ok(opened) => opened?,
				Err(TryRecvError::Empty) => return Ok(None),
				Err(TryRecvError::Disconnected) => return Err(Error::new(E_FAIL, "没有打开就结束了")),
			};
			if let Some(shader) = shader {
				self.gpu.prime(shader);
			}
			log(format_args!("开始取屏幕画面，玻璃透出下面的应用，{:.1} 毫秒以后打开", (at - held.tally.0) * 1000.0));
			(held.mirror, held.opening, held.refused, held.interval) = (Some(mirror), None, refused, None);
		}
		let shown = s.aloft(front).is_some();
		let mirror = held.mirror.as_mut().expect("刚打开");
		if film.is_none() && shown {
			// 停着的时候不收新的，系统写满以后自己会停。
			return Ok(Some(at + HELD));
		}
		if let Some(interval) = film.filter(|_| held.interval != film) {
			mirror.pace(Duration::from_secs_f64(interval));
			held.interval = film;
		}
		match mirror.look(&self.gpu, areas)? {
			None => return Ok(None),
			Some(false) if shown => {
				if let Some(paper) = mirror.next(&self.gpu)? {
					s.show_aloft(front, Some(paper), false);
					held.tally.1 += 1;
				}
			}
			Some(_) => {
				// 先看有没有窗口盖上来，不然这一帧里会有它。名单变了，这一帧就不要了，等下一帧。
				held.exclude(window, reach)?;
				let mirror = held.mirror.as_mut().expect("还在取");
				if let Some(paper) = mirror.next(&self.gpu)? {
					s.show_aloft(front, Some(paper), true);
					(held.tally.1, held.tally.2) = (held.tally.1 + 1, held.tally.2 + 1);
				}
				if doubtful && mirror.trust.due(at) && let (Some(paper), Some((face, corner))) = (s.aloft(front).cloned(), s.face(&self.gpu, &self.painter, front)?) {
					match mirror.check(&self.gpu, &paper, &face, corner)? {
						None => {}
						Some(true) => self.aloft.trusted += 1,
						// 有自己的这一帧不能用，先透出壁纸，等下一帧。
						Some(false) => s.show_aloft(front, None, true),
					}
				}
			}
		}
		Ok(None)
	}
}

#[cfg(test)]
mod tests {
	use super::*;
	use crate::gpu::{DeviceOptions, Panel, create_device};
	use crate::model::Metrics;
	use crate::motion::Look;
	use crate::skin::Skin;
	use windows::Win32::Graphics::Gdi::{GetMonitorInfoW, MONITOR_DEFAULTTOPRIMARY, MONITORINFO, MonitorFromPoint};
	use windows::Win32::System::WinRT::{RO_INIT_MULTITHREADED, RoInitialize};
	use windows::Win32::UI::HiDpi::{DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetThreadDpiAwarenessContext};
	use windows::Win32::UI::WindowsAndMessaging::*;
	use windows::core::w;

	/// 照主程序的走法真的取一次：后台打开，换到这个线程上接着用，再拿来画玻璃。
	/// 不显示窗口，画面不读回也不保存。平时不跑，用 `cargo test -- --ignored aloft` 单独跑。
	#[test]
	#[ignore = "要取真实的屏幕"]
	fn a_mirror_opened_in_the_background_can_be_drawn() {
		unsafe {
			SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
			RoInitialize(RO_INIT_MULTITHREADED).unwrap();
			let window = CreateWindowExW(WINDOW_EX_STYLE(0), w!("STATIC"), None, WS_POPUP, 0, 0, 10, 10, None, None, None, None).unwrap();
			let mut info = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
			GetMonitorInfoW(MonitorFromPoint(POINT::default(), MONITOR_DEFAULTTOPRIMARY), &mut info).unwrap();
			let bounds = info.rcMonitor;
			let area = Rect { left: bounds.left, top: bounds.top, right: bounds.right, bottom: bounds.bottom };
			let options = DeviceOptions::default();
			let (device, context) = create_device(&options).unwrap();
			let gpu = Gpu::new(device, context, &options).unwrap();
			let reach = Rect::new(area.left + 100, area.top + 100, 900, 700);
			for hdr in [false, true, false] {
				let at = now();
				let opening = open(&gpu, area, hdr, window, reach);
				let begun = now();
				let Opened { mut mirror, refused, shader } = opening.recv_timeout(Duration::from_secs(5)).expect("五秒里没有打开").unwrap();
				let opened = now();
				assert_eq!(shader.is_none(), gpu.is_primed(), "着色器只建一次");
				shader.into_iter().for_each(|s| gpu.prime(s));
				let paper = (0..200).find_map(|_| {
					std::thread::sleep(Duration::from_millis(5));
					mirror.look(&gpu, &[reach]).unwrap().and_then(|_| mirror.next(&gpu).unwrap())
				});
				let paper = paper.expect("一秒里没有送来画面");
				assert!(paper.screen && paper.hdr == hdr);
				let arrived = now();
				let layer = gpu.create_layer(1000, 800).unwrap();
				let skin = Skin::DEMO;
				let panel = Panel { bounds: reach, metrics: Metrics::new(1.5), skin: &skin };
				let start = now();
				gpu.draw_glass(&layer, &panel, &paper, None, &Look::default()).unwrap();
				gpu.finish().unwrap();
				let compare = [(); 3].map(|()| {
					let start = now();
					let differs = gpu.differs(&paper.view, &paper.view, &[reach.offset(-area.left, -area.top)], 1.0).unwrap();
					assert!(!differs, "和自己比不会不一样，除非显卡太忙");
					format!("{:.2}", (now() - start) * 1000.0)
				});
				println!("比一比用了 {} 毫秒", compare.join(" / "));
				let spans = [begun - at, opened - at, arrived - at, now() - start].map(|s| format!("{:.2}", s * 1000.0)).join(" / ");
				println!("浮点格式 {hdr}：占住主线程 / 打开 / 有画面 / 画一次玻璃，毫秒：{spans}，排除不掉的有 {} 个", refused.len());
			}
			// 还没打开完就不要了，也要能好好关掉。
			drop(open(&gpu, area, false, window, reach));
			std::thread::sleep(Duration::from_millis(300));
			let mut told = 0;
			let mut message = MSG::default();
			while PeekMessageW(&mut message, Some(window), MIRRORED, MIRRORED, PM_REMOVE).as_bool() {
				told += 1;
			}
			assert!(told >= 4, "每次打开都要叫醒主循环，只收到 {told} 次");
			let _ = DestroyWindow(window);
		}
	}
}
