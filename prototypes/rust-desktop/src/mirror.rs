//! 窗口后面的画面：取整块显示器，把自己和盖在自己上面的窗口排除掉。设置窗口和文件预览的玻璃用它。
//!
//! 画面只留在显存里，不读回，也不保存。排除不掉自己就不取景，不然会把自己的画面又折射一遍。
//! 用到的接口和次序照 WPF 版 `Native/GlassCapture.cs`，其中排除窗口的接口系统没有公开说明。

use std::ffi::c_void;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use windows::Foundation::{TimeSpan, TypedEventHandler};
use windows::Graphics::Capture::{Direct3D11CaptureFrame, Direct3D11CaptureFramePool, GraphicsCaptureItem, GraphicsCaptureSession};
use windows::Graphics::DirectX::Direct3D11::IDirect3DDevice;
use windows::Graphics::DirectX::DirectXPixelFormat;
use windows::UI::WindowId;
use windows::Win32::Foundation::{E_ACCESSDENIED, E_FAIL, E_NOINTERFACE, HWND, LPARAM, RECT, WPARAM};
use windows::Win32::Graphics::Direct3D11::{ID3D11ShaderResourceView, ID3D11Texture2D};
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
use crate::gpu::{Gpu, Wallpaper};
use crate::model::Rect;

/// 一次最多排除这么多窗口，再多就是哪里不对了。
const MOST: usize = 64;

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

pub struct Mirror {
	session: GraphicsCaptureSession,
	pool: Direct3D11CaptureFramePool,
	exclusions: IExclusions,
	/// 取的显示器在屏幕上哪里。
	place: Rect,
	hidden: Vec<isize>,
	version: u64,
	/// 通知已经送出去，窗口还没有处理。
	told: Arc<AtomicBool>,
	/// 正在用的一帧，着色器直接读它。
	frame: Option<Direct3D11CaptureFrame>,
	/// 帧池里的几张纹理轮流用，各建一次视图。
	views: Vec<(ID3D11Texture2D, ID3D11ShaderResourceView)>,
}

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
	/// 开始取 `monitor` 的画面。每来一帧就给 `window` 送一条 `message`。
	pub fn open(gpu: &Gpu, monitor: HMONITOR, place: Rect, hidden: Vec<isize>, window: HWND, message: u32) -> Result<Self> {
		if pretend_old() {
			return Err(E_NOINTERFACE.into());
		}
		let item: GraphicsCaptureItem = unsafe { factory::<GraphicsCaptureItem, IGraphicsCaptureItemInterop>()?.CreateForMonitor(monitor)? };
		let size = item.Size()?;
		if (size.Width, size.Height) != (place.width(), place.height()) {
			return Err(Error::new(E_FAIL, "取景的大小和显示器不一样"));
		}
		let device: IDirect3DDevice = unsafe { CreateDirect3D11DeviceFromDXGIDevice(&gpu.device.cast::<IDXGIDevice>()?)? }.cast()?;
		let pool = Direct3D11CaptureFramePool::CreateFreeThreaded(&device, DirectXPixelFormat::B8G8R8A8UIntNormalized, 2, size)?;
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
		let mut mirror = Self { exclusions: session.cast()?, session, pool, place, hidden: Vec::new(), version: 0, told, frame: None, views: Vec::new() };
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

	/// 换成排除这些窗口，返回名单变了没有。
	pub fn exclude(&mut self, windows: Vec<isize>) -> Result<bool> {
		if self.hidden == windows {
			return Ok(false);
		}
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
		(self.hidden, self.version) = (windows, version);
		Ok(true)
	}

	/// 取最新的一帧，没有新的就是空的。名单换过以后，按旧名单拍的不要。
	pub fn next(&mut self, gpu: &Gpu) -> Result<Option<Wallpaper>> {
		self.told.store(false, Ordering::Relaxed);
		let mut latest = None;
		while let Ok(frame) = self.pool.TryGetNextFrame() {
			let mut version = 0;
			unsafe { frame.cast::<IVersioned>()?.version(&mut version).ok()? };
			let size = frame.ContentSize()?;
			if (size.Width, size.Height) != (self.place.width(), self.place.height()) {
				return Err(Error::new(E_FAIL, "显示器的分辨率变了"));
			}
			let old = if version == self.version { latest.replace(frame) } else { Some(frame) };
			if let Some(old) = old {
				let _ = old.Close();
			}
		}
		let Some(frame) = latest else {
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
		if let Some(old) = self.frame.replace(frame) {
			let _ = old.Close();
		}
		Ok(Some(Wallpaper { view, left: self.place.left, top: self.place.top, width: self.place.width(), height: self.place.height(), turned: false }))
	}
}

impl Drop for Mirror {
	fn drop(&mut self) {
		if let Some(frame) = self.frame.take() {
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
	use windows::Win32::Foundation::POINT;
	use windows::Win32::Graphics::Gdi::{GetMonitorInfoW, MONITOR_DEFAULTTOPRIMARY, MONITORINFO, MonitorFromPoint};
	use windows::Win32::System::WinRT::{RO_INIT_MULTITHREADED, RoInitialize};
	use windows::Win32::UI::HiDpi::{DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetThreadDpiAwarenessContext};
	use windows::Win32::UI::WindowsAndMessaging::*;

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
			let mut mirror = Mirror::open(&gpu, monitor, place, vec![own.0 as isize], own, WM_APP).unwrap();
			assert!(wait(&mut mirror), "一秒里没有送来画面");
			assert!(mirror.exclude(vec![own.0 as isize, other.0 as isize]).unwrap());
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
