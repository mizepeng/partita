//! 窗口后面的画面：取整块显示器，把自己和盖在自己上面的窗口排除掉。设置窗口和文件预览的玻璃用它。
//!
//! 画面只留在显存里，不读回，也不保存。排除不掉自己就不取景，不然会把自己的画面又折射一遍。
//! 用到的接口和次序照 WPF 版 `Native/GlassCapture.cs`，其中排除窗口的接口系统没有公开说明。

use std::ffi::c_void;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use windows::Foundation::{TimeSpan, TypedEventHandler};
use windows::Graphics::Capture::{Direct3D11CaptureFrame, Direct3D11CaptureFramePool, GraphicsCaptureDirtyRegionMode, GraphicsCaptureItem, GraphicsCaptureSession};
use windows::Graphics::DirectX::Direct3D11::IDirect3DDevice;
use windows::Graphics::DirectX::DirectXPixelFormat;
use windows::UI::WindowId;
use windows::Win32::Foundation::{E_ACCESSDENIED, E_FAIL, E_NOINTERFACE, HWND, LPARAM, RECT, WPARAM};
use windows::Win32::Graphics::Direct3D11::{ID3D11Device, ID3D11ShaderResourceView, ID3D11Texture2D};
use windows::Win32::Graphics::Dwm::{DWMWA_CLOAKED, DwmGetWindowAttribute};
use windows::Win32::Graphics::Dxgi::IDXGIDevice;
use windows::Win32::Graphics::Gdi::HMONITOR;
use windows::Win32::System::LibraryLoader::{GetProcAddress, LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW};
use windows::Win32::System::WinRT::Direct3D11::{CreateDirect3D11DeviceFromDXGIDevice, IDirect3DDxgiInterfaceAccess};
use windows::Win32::System::WinRT::Graphics::Capture::IGraphicsCaptureItemInterop;
use windows::Win32::UI::WindowsAndMessaging::{GW_HWNDPREV, GetWindow, GetWindowRect, IsWindowVisible, PostMessageW};
use windows::core::{Error, GUID, HRESULT, Interface, Result, factory, s, w};
use windows_collections::{IIterable, IVectorView};

use crate::clock::pretend_old;
use crate::gpu::{Gpu, Layer, Wallpaper};
use crate::metrics::{log, now};
use crate::model::{Point, Rect};

/// 一帧里报上来的变化多过这么多块，就当成全变了。
const SCATTERED: u32 = 64;

/// 一次最多排除这么多窗口，再多就是哪里不对了。
const MOST: usize = 64;

/// 比前后两帧时最多等显卡这么久，秒。每一帧都要比，等不起，没有结果就当作变了。
const PATIENCE: f64 = 0.003;

/// 取景会话的排除名单。前三个是 WinRT 接口都有的，用不到。
#[windows::core::interface("bb91f61b-218a-587d-8580-2701a74c0525")]
unsafe trait IExclusions: windows::core::IUnknown {
	fn ids(&self, count: *mut u32, ids: *mut *mut GUID) -> HRESULT;
	fn class(&self, name: *mut *mut c_void) -> HRESULT;
	fn trust(&self, level: *mut i32) -> HRESULT;
	/// 换掉名单，返回名单的版本。
	fn put(&self, windows: *mut c_void, version: *mut u64) -> HRESULT;
	fn get(&self, windows: *mut *mut c_void) -> HRESULT;
}

/// 一帧用的是哪一版名单。
#[windows::core::interface("71616dc8-fea5-5741-a3d8-591acc39a9ee")]
unsafe trait IVersioned: windows::core::IUnknown {
	fn ids(&self, count: *mut u32, ids: *mut *mut GUID) -> HRESULT;
	fn class(&self, name: *mut *mut c_void) -> HRESULT;
	fn trust(&self, level: *mut i32) -> HRESULT;
	fn version(&self, version: *mut u64) -> HRESULT;
}

/// 从上次换画面到现在，屏幕上变了哪里。
#[derive(Clone, Debug, Default, PartialEq)]
enum Changes {
	/// 不知道，当成全变了。
	#[default]
	All,
	Parts(Vec<Rect>),
}

impl Changes {
	fn add(&mut self, parts: Option<Vec<Rect>>) {
		match (&mut *self, parts) {
			(Self::Parts(known), Some(parts)) => known.extend(parts),
			_ => *self = Self::All,
		}
	}

	fn touches(&self, areas: &[Rect]) -> bool {
		match self {
			Self::All => true,
			Self::Parts(parts) => parts.iter().any(|p| areas.iter().any(|a| a.intersect(*p).is_some())),
		}
	}
}

/// 什么时候要逐个像素比一比画面。
///
/// 玻璃重画以后系统会马上再送来一帧，把玻璃自己占的地方也算成变了。照着再画一次，就会一直画下去。
/// 比过发现没有变就不画，这个圈才断得开。真的一直在变时越比越少，最多隔 [`Doubt::MOST`] 帧比一次。
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Doubt {
	/// 再过几帧才比。
	wait: u32,
	/// 上次定的是隔几帧。
	gap: u32,
}

impl Doubt {
	const MOST: u32 = 7;

	/// 这一帧要不要比。
	fn compares(&mut self) -> bool {
		let compares = self.wait == 0;
		self.wait = self.wait.saturating_sub(1);
		compares
	}

	fn learn(&mut self, differs: bool) {
		self.gap = if differs { (self.gap * 2 + 1).min(Self::MOST) } else { 0 };
		self.wait = self.gap;
	}
}

/// 画面里会不会有窗口自己，核对到哪一步了。有的话玻璃会把自己的字又折射一遍，看着有重影。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Trust {
	/// 从什么时候开始核对。窗口刚打开时可能还在动，那时对不上不能说明没有。
	since: f64,
	/// 下次最早什么时候核对。
	next: f64,
	/// 发现自己以后重新排除过几次。
	again: u32,
	settled: bool,
}

impl Trust {
	/// 开始核对以后过这么久，对不上才算真的没有，秒。
	const CALM: f64 = 0.3;
	/// 隔这么久核对一次，每次要把界面另画一遍。
	const GAP: f64 = 0.06;
	/// 重新排除这么多次还不行，就不取了。
	const PATIENCE: u32 = 5;

	const fn new(at: f64) -> Self {
		Self { since: at, next: at, again: 0, settled: false }
	}

	/// 现在要不要核对。
	pub fn due(&self, at: f64) -> bool {
		!self.settled && at >= self.next
	}

	/// 核对了一次，`found` 是画面里有没有自己，看不出来就是空的。返回要做什么。
	fn learn(&mut self, found: Option<bool>, at: f64) -> Verdict {
		self.next = at + Self::GAP;
		match found {
			Some(true) if self.again >= Self::PATIENCE => Verdict::Hopeless,
			Some(true) => {
				(self.again, self.since, self.next) = (self.again + 1, at, at);
				Verdict::Again
			}
			Some(false) if at - self.since >= Self::CALM => {
				self.settled = true;
				Verdict::Clean
			}
			_ => Verdict::Unsure,
		}
	}
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Verdict {
	Clean,
	Unsure,
	Again,
	Hopeless,
}

pub struct Mirror {
	session: GraphicsCaptureSession,
	pool: Direct3D11CaptureFramePool,
	exclusions: IExclusions,
	/// 取的显示器在屏幕上哪里。
	place: Rect,
	hidden: Vec<isize>,
	/// 设名单的时候自己已经显示出来了。还没有显示的窗口，系统答应了也不一定真的排除。
	shown: bool,
	version: u64,
	/// 画面里有没有自己，还没有核对清楚。
	pub trust: Trust,
	/// 通知已经送出去，窗口还没有处理。
	told: Arc<AtomicBool>,
	/// 浮点格式的画面。
	hdr: bool,
	/// 正在用的一帧，着色器直接读它。
	frame: Option<Direct3D11CaptureFrame>,
	/// 送来了还没换上的一帧。
	waiting: Option<Direct3D11CaptureFrame>,
	changes: Changes,
	doubt: Doubt,
	/// 比过几次，其中几次没有变，用了多少秒。
	pub compared: (u32, u32, f64),
	/// 帧池里的几张纹理轮流用，各建一次视图。
	views: Vec<(ID3D11Texture2D, ID3D11ShaderResourceView)>,
}

// 取景的对象和显卡设备都能跨线程用，排除名单和会话是同一个对象，只是系统没有公开说明。
unsafe impl Send for Mirror {}

/// 系统认的窗口编号。
fn identify(window: isize) -> Result<WindowId> {
	type Identify = unsafe extern "system" fn(HWND, *mut WindowId) -> HRESULT;
	let mut id = WindowId::default();
	unsafe {
		// 旧系统没有这个函数，用到时再找。
		let library = LoadLibraryExW(w!("windows.ui.dll"), None, LOAD_LIBRARY_SEARCH_SYSTEM32)?;
		let found = GetProcAddress(library, s!("GetWindowIdFromWindow")).ok_or_else(|| Error::from(E_NOINTERFACE))?;
		std::mem::transmute::<unsafe extern "system" fn() -> isize, Identify>(found)(HWND(window as *mut c_void), &mut id).ok()?;
	}
	Ok(id)
}

/// `window` 自己和盖在它上面、碰得到 `reach` 的窗口。
pub fn covering(window: HWND, reach: Rect) -> Vec<isize> {
	let mut found = vec![window.0 as isize];
	let mut at = window;
	unsafe {
		while let Ok(above) = GetWindow(at, GW_HWNDPREV) {
			if found.len() >= MOST {
				break;
			}
			at = above;
			let (mut area, mut cloaked) = (RECT::default(), 0u32);
			if !IsWindowVisible(at).as_bool() || GetWindowRect(at, &mut area).is_err() {
				continue;
			}
			let _ = DwmGetWindowAttribute(at, DWMWA_CLOAKED, (&raw mut cloaked).cast(), 4);
			let area = Rect { left: area.left, top: area.top, right: area.right, bottom: area.bottom };
			if cloaked == 0 && area.intersect(reach).is_some() {
				found.push(at.0 as isize);
			}
		}
	}
	found
}

impl Mirror {
	/// 开始取 `place` 这块显示器的画面，`hdr` 是按浮点格式取。每来一帧就给 `window` 送一条 `message`。
	pub fn open(device: &ID3D11Device, (monitor, place, hdr): (HMONITOR, Rect, bool), hidden: Vec<isize>, window: HWND, message: u32) -> Result<Self> {
		if pretend_old() {
			return Err(E_NOINTERFACE.into());
		}
		let item: GraphicsCaptureItem = unsafe { factory::<GraphicsCaptureItem, IGraphicsCaptureItemInterop>()?.CreateForMonitor(monitor)? };
		let size = item.Size()?;
		if (size.Width, size.Height) != (place.width(), place.height()) {
			return Err(Error::new(E_FAIL, "取景的大小和显示器不一样"));
		}
		let device: IDirect3DDevice = unsafe { CreateDirect3D11DeviceFromDXGIDevice(&device.cast::<IDXGIDevice>()?)? }.cast()?;
		let pool = Direct3D11CaptureFramePool::CreateFreeThreaded(&device, pixels(hdr), 2, size)?;
		let told = Arc::new(AtomicBool::new(false));
		let (flag, target) = (told.clone(), window.0 as isize);
		pool.FrameArrived(&TypedEventHandler::new(move |_, _| {
			// 上一条还没处理时不再送，窗口忙的时候不会越积越多。
			if !flag.swap(true, Ordering::Relaxed) {
				let _ = unsafe { PostMessageW(Some(HWND(target as *mut c_void)), message, WPARAM(0), LPARAM(0)) };
			}
			Ok(())
		}))?;
		let session = pool.CreateCaptureSession(&item)?;
		let mut mirror = Self { exclusions: session.cast()?, session, pool, place, hidden: Vec::new(), shown: false, version: 0, trust: Trust::new(now()), told, hdr, frame: None, waiting: None, changes: Changes::All, doubt: Doubt::default(), compared: (0, 0, 0.0), views: Vec::new() };
		// 旧一些的系统不报告哪里变了，那就每一帧都当成全变了。
		let _ = mirror.session.SetDirtyRegionMode(GraphicsCaptureDirtyRegionMode::ReportOnly);
		mirror.session.SetIsCursorCaptureEnabled(false)?;
		mirror.session.SetIsBorderRequired(false)?;
		// 系统可能忽略请求。去不掉黄框就不取景。
		if mirror.session.IsBorderRequired()? {
			return Err(Error::new(E_ACCESSDENIED, "系统不允许无边框取景"));
		}
		mirror.exclude(hidden)?;
		mirror.session.StartCapture()?;
		Ok(mirror)
	}

	/// 两帧最少隔多久，旧一些的系统不能限制。
	pub fn pace(&self, interval: Duration) {
		let _ = self.session.SetMinUpdateInterval(TimeSpan { duration: interval.as_micros().max(4000) as i64 * 10 });
	}

	/// 换成排除这些窗口，头一个是自己。返回有没有重新设名单。自己显示出来以前设的，显示以后要再设一次。
	pub fn exclude(&mut self, windows: Vec<isize>) -> Result<bool> {
		let shown = windows.first().is_some_and(|&w| unsafe { IsWindowVisible(HWND(w as *mut c_void)) }.as_bool());
		if self.hidden == windows && (self.shown || !shown) {
			return Ok(false);
		}
		if shown && !self.shown {
			self.trust = Trust::new(now());
		}
		// 没有做成时不知道现在是哪一份，下次一定重新设。
		self.hidden.clear();
		let ids = windows.iter().map(|&w| identify(w)).collect::<Result<Vec<_>>>()?;
		let list: IIterable<WindowId> = ids.clone().into();
		let mut version = 0;
		unsafe { self.exclusions.put(list.as_raw(), &mut version).ok()? };
		// 读回来核对。漏掉一个，画面里就可能有自己。
		let kept: IVectorView<WindowId> = unsafe {
			let mut kept = std::ptr::null_mut();
			self.exclusions.get(&mut kept).ok()?;
			if kept.is_null() {
				return Err(Error::new(E_FAIL, "读不出排除名单"));
			}
			IVectorView::from_raw(kept)
		};
		let kept: Vec<u64> = kept.into_iter().map(|id| id.Value).collect();
		if ids.iter().any(|id| !kept.contains(&id.Value)) {
			return Err(Error::new(E_FAIL, "系统没有排除全部窗口"));
		}
		(self.hidden, self.shown, self.version, self.changes) = (windows, shown, version, Changes::All);
		Ok(true)
	}

	/// 核对 `paper` 里有没有窗口自己，`face` 是自己画的，左上角在屏幕上的 `at`。
	/// 有就再排除一次，这时返回 `Some(false)`，`paper` 不能用。核对清楚没有是 `Some(true)`，还说不准是空的。
	pub fn check(&mut self, gpu: &Gpu, paper: &Wallpaper, face: &Layer, at: Point) -> Result<Option<bool>> {
		match self.trust.learn(gpu.echoes(paper, face, at)?, now()) {
			Verdict::Unsure => Ok(None),
			Verdict::Clean => {
				log(format_args!("取来的屏幕画面核对过了，里面没有自己{}", if self.trust.again > 0 { format!("，重新排除了 {} 次", self.trust.again) } else { String::new() }));
				Ok(Some(true))
			}
			Verdict::Again => {
				log(format_args!("取来的屏幕画面里有自己，第 {} 次重新排除", self.trust.again));
				let windows = std::mem::take(&mut self.hidden);
				self.exclude(windows)?;
				Ok(Some(false))
			}
			Verdict::Hopeless => Err(Error::new(E_FAIL, "怎么也排除不掉自己")),
		}
	}

	/// 送来了新画面没有，`areas` 里变了没有。画面先不换上，好让调用方看看有没有窗口盖上来。
	pub fn look(&mut self, gpu: &Gpu, areas: &[Rect]) -> Result<Option<bool>> {
		self.collect()?;
		let Some(waiting) = &self.waiting else {
			return Ok(None);
		};
		if !self.changes.touches(areas) {
			return Ok(Some(false));
		}
		let Some(frame) = self.frame.as_ref().filter(|_| self.doubt.compares()) else {
			return Ok(Some(true));
		};
		let (before, after) = (texture(frame)?, texture(waiting)?);
		let (before, after) = (view(&mut self.views, gpu, before)?, view(&mut self.views, gpu, after)?);
		let place = self.place;
		let areas: Vec<Rect> = areas.iter().filter_map(|a| a.intersect(place)).map(|a| a.offset(-place.left, -place.top)).collect();
		let start = now();
		let differs = gpu.differs(&before, &after, &areas, PATIENCE)?;
		self.doubt.learn(differs);
		let (times, same, seconds) = &mut self.compared;
		(*times, *same, *seconds) = (*times + 1, *same + u32::from(!differs), *seconds + now() - start);
		Ok(Some(differs))
	}

	/// 收下送来的画面，只留最新的一帧。
	fn collect(&mut self) -> Result<()> {
		self.told.store(false, Ordering::Relaxed);
		while let Ok(frame) = self.pool.TryGetNextFrame() {
			let size = frame.ContentSize()?;
			if (size.Width, size.Height) != (self.place.width(), self.place.height()) {
				return Err(Error::new(E_FAIL, "显示器的分辨率变了"));
			}
			self.changes.add(changed(&frame, self.place));
			if let Some(old) = self.waiting.replace(frame) {
				let _ = old.Close();
			}
		}
		Ok(())
	}

	/// 换上最新的一帧，没有新的就是空的。名单换过以后，按旧名单拍的不要。
	pub fn next(&mut self, gpu: &Gpu) -> Result<Option<Wallpaper>> {
		self.collect()?;
		let Some(frame) = self.waiting.take() else {
			return Ok(None);
		};
		let mut version = 0;
		unsafe { frame.cast::<IVersioned>()?.version(&mut version).ok()? };
		if version != self.version {
			let _ = frame.Close();
			return Ok(None);
		}
		self.changes = Changes::Parts(Vec::new());
		let view = view(&mut self.views, gpu, texture(&frame)?)?;
		if let Some(old) = self.frame.replace(frame) {
			let _ = old.Close();
		}
		Ok(Some(Wallpaper { screen: true, hdr: self.hdr, ..Wallpaper::new(view, self.place) }))
	}
}

fn texture(frame: &Direct3D11CaptureFrame) -> Result<ID3D11Texture2D> {
	unsafe { frame.Surface()?.cast::<IDirect3DDxgiInterfaceAccess>()?.GetInterface() }
}

/// `views` 里有这张纹理的视图就用它，没有就建一个。
fn view(views: &mut Vec<(ID3D11Texture2D, ID3D11ShaderResourceView)>, gpu: &Gpu, texture: ID3D11Texture2D) -> Result<ID3D11ShaderResourceView> {
	if let Some((_, view)) = views.iter().find(|v| v.0 == texture) {
		return Ok(view.clone());
	}
	let view = gpu.view(&texture)?;
	views.push((texture, view.clone()));
	Ok(view)
}

/// 取景用什么格式。HDR 显示器上比白色更亮的部分，普通格式会直接截掉。
pub const fn pixels(hdr: bool) -> DirectXPixelFormat {
	if hdr { DirectXPixelFormat::R16G16B16A16Float } else { DirectXPixelFormat::B8G8R8A8UIntNormalized }
}

/// 这一帧和上一帧比，`place` 这块显示器上哪里变了。系统没有说就是空的。
fn changed(frame: &Direct3D11CaptureFrame, place: Rect) -> Option<Vec<Rect>> {
	let parts = frame.DirtyRegions().ok()?;
	if !(1..=SCATTERED).contains(&parts.Size().ok()?) {
		return None;
	}
	Some(parts.into_iter().map(|r| Rect::new(place.left + r.X, place.top + r.Y, r.Width, r.Height)).collect())
}

impl Drop for Mirror {
	fn drop(&mut self) {
		for frame in self.frame.take().into_iter().chain(self.waiting.take()) {
			let _ = frame.Close();
		}
		let _ = self.session.Close();
		let _ = self.pool.Close();
	}
}

#[cfg(test)]
mod tests {
	use super::*;
	use crate::gpu::{DeviceOptions, create_device};
	use windows::Win32::Foundation::{LRESULT, POINT, RPC_E_CANTCALLOUT_ININPUTSYNCCALL};
	use windows::Win32::Graphics::Direct3D11::{D3D11_BIND_SHADER_RESOURCE, D3D11_BOX, D3D11_USAGE_DEFAULT};
	use crate::model::Point;
	use windows::Win32::Graphics::Gdi::{GetMonitorInfoW, MONITOR_DEFAULTTOPRIMARY, MONITORINFO, MonitorFromPoint};
	use std::cell::RefCell;
	use windows::Win32::System::WinRT::{RO_INIT_MULTITHREADED, RO_INIT_SINGLETHREADED, RoInitialize};
	use windows::Win32::UI::HiDpi::{DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetThreadDpiAwarenessContext};
	use windows::Win32::UI::WindowsAndMessaging::*;

	#[test]
	fn only_changes_within_the_given_areas_count() {
		let (left, right) = (Rect::new(0, 0, 100, 100), Rect::new(500, 0, 100, 100));
		let mut changes = Changes::default();
		assert!(changes.touches(&[left]) && changes.touches(&[]));
		changes = Changes::Parts(Vec::new());
		assert!(!changes.touches(&[left]));
		changes.add(Some(vec![Rect::new(50, 50, 10, 10)]));
		assert!(changes.touches(&[right, left]) && !changes.touches(&[right]));
		// 中间有一帧没说哪里变了，就都算变了，后面说了也不行。
		changes.add(None);
		changes.add(Some(vec![Rect::new(50, 50, 10, 10)]));
		assert!(changes.touches(&[right]));
	}

	#[test]
	fn an_echo_stops_the_redrawing_and_real_changes_are_compared_less_and_less() {
		// 第一帧就比。没有变的话，之后每一帧都比，直到真的变了。
		let mut doubt = Doubt::default();
		for _ in 0..3 {
			assert!(doubt.compares());
			doubt.learn(false);
		}
		// 一直在变时，隔 1、3、7、7 帧比一次。
		let mut gaps = Vec::new();
		for _ in 0..5 {
			gaps.push(std::iter::from_fn(|| (!doubt.compares()).then_some(())).count());
			doubt.learn(true);
		}
		assert_eq!(gaps, [0, 1, 3, 7, 7]);
		// 不再变了，最多再白画几帧。
		assert_eq!(std::iter::from_fn(|| (!doubt.compares()).then_some(())).count(), Doubt::MOST as usize);
		doubt.learn(false);
		assert!(doubt.compares());
	}

	#[test]
	fn a_window_is_excluded_again_until_it_is_gone() {
		let mut trust = Trust::new(10.0);
		// 刚打开时对不上不作数，看不出来也不作数。
		assert_eq!([trust.learn(Some(false), 10.1), trust.learn(None, 11.0)], [Verdict::Unsure; 2]);
		assert_eq!(trust.learn(Some(true), 11.0), Verdict::Again);
		// 重新排除以后从头等起。
		assert_eq!(trust.learn(Some(false), 11.2), Verdict::Unsure);
		assert!(!trust.due(11.25) && trust.due(11.4));
		assert_eq!(trust.learn(Some(false), 11.4), Verdict::Clean);
		assert!(!trust.due(99.0));
		let mut trust = Trust::new(0.0);
		assert_eq!([(); 6].map(|()| trust.learn(Some(true), 1.0)), [Verdict::Again, Verdict::Again, Verdict::Again, Verdict::Again, Verdict::Again, Verdict::Hopeless]);
	}

	#[test]
	fn only_pixels_within_the_areas_are_compared() {
		let options = DeviceOptions::default();
		let (device, context) = create_device(&options).unwrap();
		let gpu = Gpu::new(device, context, &options).unwrap();
		let make = |changed: Option<(usize, usize)>| {
			let mut pixels = vec![[90u8, 60, 30, 255]; 64 * 64];
			if let Some((x, y)) = changed {
				pixels[y * 64 + x][1] += 1;
			}
			let texture = gpu.create_texture(64, 64, D3D11_BIND_SHADER_RESOURCE.0 as u32, D3D11_USAGE_DEFAULT, 0).unwrap();
			unsafe { gpu.context.UpdateSubresource(&texture, 0, None, pixels.as_ptr().cast(), 64 * 4, 0) };
			gpu.view(&texture).unwrap()
		};
		let (left, right) = (Rect::new(0, 0, 20, 64), Rect::new(40, 10, 24, 40));
		let (plain, same, other) = (make(None), make(None), make(Some((45, 12))));
		// 显卡正忙着别的时，平时那几毫秒不一定有结果，这里只看比得对不对。
		let differs = |before, after, areas: &[Rect]| gpu.differs(before, after, areas, 10.0).unwrap();
		assert!(!differs(&plain, &same, &[left, right]));
		assert!(differs(&plain, &other, &[left, right]));
		assert!(!differs(&plain, &other, &[left]));
		assert!(!differs(&plain, &other, &[]));
	}

	/// 真的取一次景，看排除以后画面里还有没有那个窗口。拿显示着的任务栏试，只在显卡里比，不读回也不保存。
	#[test]
	#[ignore = "要取真实的屏幕"]
	fn an_excluded_window_is_not_in_the_picture() {
		unsafe {
			SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
			RoInitialize(RO_INIT_MULTITHREADED).unwrap();
			let own = CreateWindowExW(WINDOW_EX_STYLE(0), w!("STATIC"), None, WS_POPUP, 0, 0, 10, 10, None, None, None, None).unwrap();
			let bar = FindWindowW(w!("Shell_TrayWnd"), None).unwrap();
			let monitor = MonitorFromPoint(POINT::default(), MONITOR_DEFAULTTOPRIMARY);
			let mut info = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
			GetMonitorInfoW(monitor, &mut info).unwrap();
			let whole = |r: RECT| Rect { left: r.left, top: r.top, right: r.right, bottom: r.bottom };
			let place = whole(info.rcMonitor);
			let mut area = RECT::default();
			GetWindowRect(bar, &mut area).unwrap();
			let area = whole(area).intersect(place).expect("任务栏在主显示器上");
			let options = DeviceOptions::default();
			let (device, context) = create_device(&options).unwrap();
			let gpu = Gpu::new(device, context, &options).unwrap();
			let take = |hidden: Vec<isize>| {
				let mut mirror = Mirror::open(&gpu.device, (monitor, place, false), hidden, own, WM_APP).unwrap();
				let paper = (0..200).find_map(|_| {
					std::thread::sleep(Duration::from_millis(5));
					mirror.next(&gpu).unwrap()
				});
				(mirror, paper.expect("一秒里没有送来画面"))
			};
			let own = own.0 as isize;
			let (with, without) = (take(vec![own]), take(vec![own, bar.0 as isize]));
			let again = take(vec![own]);
			// 没有排除时拍到的那一条当作它自己画的，再到各张画面里去找。
			let face = gpu.create_layer(area.width(), area.height()).unwrap();
			let part = D3D11_BOX { left: (area.left - place.left) as u32, top: (area.top - place.top) as u32, front: 0, right: (area.right - place.left) as u32, bottom: (area.bottom - place.top) as u32, back: 1 };
			gpu.context.CopySubresourceRegion(&face.texture, 0, 0, 0, 0, &with.1.view.GetResource().unwrap(), 0, Some(&part));
			let found = |paper: &Wallpaper| gpu.echoes(paper, &face, Point { x: area.left, y: area.top }).unwrap();
			println!("画面里有没有任务栏：没有排除 {:?}，再拍一次 {:?}，排除以后 {:?}", found(&with.1), found(&again.1), found(&without.1));
			assert!(found(&again.1) != Some(false) && found(&without.1) == Some(false));
			let _ = DestroyWindow(HWND(own as *mut _));
		}
	}

	/// 别的线程发来消息、正等着处理完的时候，换不了排除名单，也打不开取景，所以要过一会儿再做。窗口不显示，画面不看。
	#[test]
	#[ignore = "要取真实的屏幕"]
	fn exclusions_cannot_change_while_another_thread_is_waiting() {
		thread_local! {
			static HELD: RefCell<Option<(Mirror, ID3D11Device, HMONITOR, Rect)>> = const { RefCell::new(None) };
			/// 别的线程在等着没有，换名单和打开各出了什么错。
			static SAID: RefCell<Vec<(bool, [Option<HRESULT>; 2])>> = const { RefCell::new(Vec::new()) };
		}
		unsafe extern "system" fn procedure(window: HWND, message: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
			if [WM_WINDOWPOSCHANGED, WM_APP + 1].contains(&message) {
				HELD.with_borrow_mut(|held| {
					let Some((mirror, device, monitor, place)) = held else { return };
					mirror.hidden.clear();
					let own = window.0 as isize;
					let changed = mirror.exclude(vec![own]).err().map(|e| e.code());
					let opened = Mirror::open(device, (*monitor, *place, false), vec![own], window, WM_APP).err().map(|e| e.code());
					SAID.with_borrow_mut(|said| said.push((unsafe { InSendMessage() }.as_bool(), [changed, opened])));
				});
			}
			unsafe { DefWindowProcW(window, message, wparam, lparam) }
		}
		unsafe {
			SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
			RoInitialize(RO_INIT_SINGLETHREADED).unwrap();
			let class = WNDCLASSW { lpfnWndProc: Some(procedure), lpszClassName: w!("PartitaRustWaitingTest"), ..Default::default() };
			RegisterClassW(&class);
			let own = CreateWindowExW(WINDOW_EX_STYLE(0), class.lpszClassName, None, WS_POPUP, 0, 0, 10, 10, None, None, None, None).unwrap();
			let monitor = MonitorFromPoint(POINT::default(), MONITOR_DEFAULTTOPRIMARY);
			let mut info = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
			GetMonitorInfoW(monitor, &mut info).unwrap();
			let place = Rect { left: info.rcMonitor.left, top: info.rcMonitor.top, right: info.rcMonitor.right, bottom: info.rcMonitor.bottom };
			let (device, _) = create_device(&DeviceOptions::default()).unwrap();
			let mirror = Mirror::open(&device, (monitor, place, false), vec![own.0 as isize], own, WM_APP).unwrap();
			HELD.set(Some((mirror, device, monitor, place)));
			let target = own.0 as isize;
			// 自己发给自己，别的线程发来，别的线程来挪窗口。
			SendMessageW(own, WM_APP + 1, None, None);
			let other = std::thread::spawn(move || {
				let window = HWND(target as *mut c_void);
				SendMessageW(window, WM_APP + 1, None, None);
				SetWindowPos(window, None, 1, 1, 0, 0, SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE).unwrap();
				PostMessageW(Some(window), WM_APP + 2, WPARAM(0), LPARAM(0)).unwrap();
			});
			let mut message = MSG::default();
			while GetMessageW(&mut message, None, 0, 0).as_bool() && message.message != WM_APP + 2 {
				DispatchMessageW(&message);
			}
			other.join().unwrap();
			HELD.set(None);
			let refused = [Some(RPC_E_CANTCALLOUT_ININPUTSYNCCALL); 2];
			assert_eq!(SAID.take(), [(false, [None; 2]), (true, refused), (true, refused)]);
			let _ = DestroyWindow(own);
		}
	}

	/// 真的取一次景：不显示窗口，画面不读回也不保存，只看有没有送来。平时不跑，用 `cargo test -- --ignored mirror` 单独跑。
	#[test]
	#[ignore = "要取真实的屏幕"]
	fn frames_arrive_without_the_given_windows() {
		unsafe {
			SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
			RoInitialize(RO_INIT_MULTITHREADED).unwrap();
			let make = || CreateWindowExW(WINDOW_EX_STYLE(0), w!("STATIC"), None, WS_POPUP, 0, 0, 10, 10, None, None, None, None).unwrap();
			let (own, other) = (make(), make());
			let monitor = MonitorFromPoint(POINT::default(), MONITOR_DEFAULTTOPRIMARY);
			let mut info = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
			GetMonitorInfoW(monitor, &mut info).unwrap();
			let place = Rect { left: info.rcMonitor.left, top: info.rcMonitor.top, right: info.rcMonitor.right, bottom: info.rcMonitor.bottom };
			let options = DeviceOptions::default();
			let (device, context) = create_device(&options).unwrap();
			let gpu = Gpu::new(device, context, &options).unwrap();
			let wait = |mirror: &mut Mirror| {
				(0..100).any(|_| {
					std::thread::sleep(Duration::from_millis(10));
					mirror.next(&gpu).unwrap().is_some()
				})
			};
			for hdr in [true, false] {
				let memory = || crate::metrics::private_memory(windows::Win32::System::Threading::GetCurrentProcess());
				let before = memory();
				let started = std::time::Instant::now();
				let mut mirror = Mirror::open(&gpu.device, (monitor, place, hdr), vec![own.0 as isize], own, WM_APP).unwrap();
				let opened = started.elapsed();
				assert!(wait(&mut mirror), "一秒里没有送来画面");
				println!("浮点格式 {hdr}：打开用了 {opened:?}，{:?} 以后有画面", started.elapsed());
				// 屏幕上的东西一直在变时，看得出系统有没有说是哪里变了。
				let (mut told, mut parts) = ((0, 0), Vec::new());
				for _ in 0..500 {
					std::thread::sleep(Duration::from_millis(10));
					if mirror.look(&gpu, &[]).unwrap().is_some() {
						match &mirror.changes {
							Changes::All => told.0 += 1,
							Changes::Parts(list) => {
								told.1 += 1;
								parts.push((list.len(), list.iter().map(|r| (r.right - r.left) * (r.bottom - r.top)).sum::<i32>()));
							}
						}
						mirror.next(&gpu).unwrap();
					}
				}
				parts.truncate(8);
				println!("5 秒里来了几帧，没说哪里变了的和说了的：{told:?}，说了的有几块、多少像素：{parts:?}");
				let (started, held) = (std::time::Instant::now(), memory());
				drop(mirror);
				println!("关闭用了 {:?}", started.elapsed());
				gpu.reclaim().unwrap();
				println!("私有内存：取景前 {before:.1}，取景时 {held:.1}，关闭后 {:.1}", memory());
			}
			let started = std::time::Instant::now();
			let count = covering(GetWindow(own, GW_HWNDLAST).unwrap(), place).len();
			println!("从最底下往上找到 {count} 个窗口，用了 {:?}", started.elapsed());
			let mut mirror = Mirror::open(&gpu.device, (monitor, place, false), vec![own.0 as isize], own, WM_APP).unwrap();
			assert!(wait(&mut mirror), "一秒里没有送来画面");
			let started = std::time::Instant::now();
			assert!(mirror.exclude(vec![own.0 as isize, other.0 as isize]).unwrap());
			println!("换名单用了 {:?}", started.elapsed());
			assert!(wait(&mut mirror), "换了名单以后没有送来画面");
			// 别的程序的窗口也要能排除，盖在上面的不一定是自己的。
			let shell = FindWindowW(w!("Shell_TrayWnd"), None).unwrap();
			println!("排除别的程序的窗口：{:?}", mirror.exclude(vec![own.0 as isize, shell.0 as isize]));
			println!("换了名单以后送来了：{}", wait(&mut mirror));
			drop(mirror);
			let _ = DestroyWindow(own);
			let _ = DestroyWindow(other);
		}
	}
}
