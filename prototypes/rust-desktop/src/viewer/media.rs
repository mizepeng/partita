//! 播放声音和视频，用系统的 Media Foundation。画面直接解码到窗口的显卡设备上，不经过内存。
//!
//! 几个入口都是用到时才找：没有媒体功能的 Windows（欧洲的 N 版）上，预览别的文件不受影响。

use windows::Win32::Foundation::RECT;
use windows::Win32::Graphics::Direct2D::Common::{D2D1_ALPHA_MODE_IGNORE, D2D1_PIXEL_FORMAT};
use windows::Win32::Graphics::Direct2D::{D2D1_BITMAP_OPTIONS_NONE, D2D1_BITMAP_PROPERTIES1, ID2D1Bitmap1};
use windows::Win32::Graphics::Direct3D11::{
	D3D11_BIND_RENDER_TARGET, D3D11_BIND_SHADER_RESOURCE, D3D11_TEXTURE2D_DESC, D3D11_USAGE_DEFAULT, ID3D11Device, ID3D11Multithread, ID3D11Texture2D,
};
use windows::Win32::Graphics::Dxgi::Common::{DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_SAMPLE_DESC};
use windows::Win32::Graphics::Dxgi::IDXGISurface;
use windows::Win32::Media::MediaFoundation::{
	CLSID_MFMediaEngineClassFactory, IMFAttributes, IMFDXGIDeviceManager, IMFMediaEngine, IMFMediaEngineClassFactory, IMFMediaEngineNotify, IMFMediaEngineNotify_Impl, MF_MEDIA_ENGINE_CALLBACK,
	MF_MEDIA_ENGINE_DXGI_MANAGER, MF_MEDIA_ENGINE_EVENT, MF_MEDIA_ENGINE_EVENT_CANPLAY, MF_MEDIA_ENGINE_EVENT_ENDED, MF_MEDIA_ENGINE_EVENT_ERROR, MF_MEDIA_ENGINE_EVENT_FIRSTFRAMEREADY,
	MF_MEDIA_ENGINE_EVENT_LOADEDMETADATA, MF_MEDIA_ENGINE_VIDEO_OUTPUT_FORMAT, MF_VERSION, MFSTARTUP_FULL,
};
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance};
use windows::Win32::System::LibraryLoader::{GetProcAddress, LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW};
use windows::core::{BSTR, Error, HRESULT, Interface, PCSTR, Result, implement, s, w};

use crate::metrics::now;
use crate::ui::window::Poster;
use crate::ui::{Area, Canvas};

/// 播放器说的一件事，后一项是第几个播放器，换过文件以后旧的不算。
pub struct Heard(pub Signal, pub u32);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Signal {
	/// 知道多长、有没有画面了，能播了。
	Ready,
	/// 有新的画面。
	Frame,
	Ended,
	Failed,
}

#[implement(IMFMediaEngineNotify)]
struct Ear {
	poster: Poster,
	number: u32,
}

impl IMFMediaEngineNotify_Impl for Ear_Impl {
	fn EventNotify(&self, event: u32, _: usize, _: u32) -> Result<()> {
		let signal = match MF_MEDIA_ENGINE_EVENT(event as i32) {
			MF_MEDIA_ENGINE_EVENT_LOADEDMETADATA | MF_MEDIA_ENGINE_EVENT_CANPLAY => Signal::Ready,
			MF_MEDIA_ENGINE_EVENT_FIRSTFRAMEREADY => Signal::Frame,
			MF_MEDIA_ENGINE_EVENT_ENDED => Signal::Ended,
			MF_MEDIA_ENGINE_EVENT_ERROR => Signal::Failed,
			_ => return Ok(()),
		};
		self.poster.send(Heard(signal, self.number));
		Ok(())
	}
}

/// 找到 Media Foundation 的三个入口，装好环境和显卡设备。
fn prepare(device: &ID3D11Device) -> Result<(IMFAttributes, IMFDXGIDeviceManager)> {
	type Any = unsafe extern "system" fn() -> isize;
	unsafe {
		let library = LoadLibraryExW(w!("mfplat.dll"), None, LOAD_LIBRARY_SEARCH_SYSTEM32)?;
		let get = |name: PCSTR| GetProcAddress(library, name).ok_or_else(Error::from_thread);
		let start = std::mem::transmute::<Any, unsafe extern "system" fn(u32, u32) -> HRESULT>(get(s!("MFStartup"))?);
		let attributes = std::mem::transmute::<Any, unsafe extern "system" fn(*mut Option<IMFAttributes>, u32) -> HRESULT>(get(s!("MFCreateAttributes"))?);
		let manager = std::mem::transmute::<Any, unsafe extern "system" fn(*mut u32, *mut Option<IMFDXGIDeviceManager>) -> HRESULT>(get(s!("MFCreateDXGIDeviceManager"))?);
		start(MF_VERSION, MFSTARTUP_FULL).ok()?;
		// 解码在别的线程里，和界面共用一个设备要打开保护。
		let _ = device.cast::<ID3D11Multithread>()?.SetMultithreadProtected(true);
		let (mut made, mut held, mut token) = (None, None, 0);
		attributes(&mut made, 3).ok()?;
		manager(&mut token, &mut held).ok()?;
		let (made, held) = (made.ok_or_else(Error::empty)?, held.ok_or_else(Error::empty)?);
		held.ResetDevice(device, token)?;
		Ok((made, held))
	}
}

/// 解码出来的一帧放在这里。
struct Screen {
	texture: ID3D11Texture2D,
	size: (u32, u32),
	/// 给界面画的，换了画布就重新建。
	bitmap: Option<ID2D1Bitmap1>,
}

pub struct Movie {
	engine: IMFMediaEngine,
	device: ID3D11Device,
	_manager: IMFDXGIDeviceManager,
	number: u32,
	pub ready: bool,
	pub playing: bool,
	screen: Option<Screen>,
	/// 等着一帧新的画面，到这时还没有就不等了。暂停着拖动进度也要更新画面。
	awaited: Option<f64>,
}

impl Movie {
	/// 打开以后先停着。`silent` 是自动检查时不出声。
	pub fn open(path: &str, number: u32, device: &ID3D11Device, poster: Poster, volume: f64, silent: bool) -> Result<Self> {
		let (attributes, manager) = prepare(device)?;
		unsafe {
			let ear: IMFMediaEngineNotify = Ear { poster, number }.into();
			attributes.SetUnknown(&MF_MEDIA_ENGINE_CALLBACK, &ear)?;
			attributes.SetUnknown(&MF_MEDIA_ENGINE_DXGI_MANAGER, &manager)?;
			attributes.SetUINT32(&MF_MEDIA_ENGINE_VIDEO_OUTPUT_FORMAT, DXGI_FORMAT_B8G8R8A8_UNORM.0 as u32)?;
			let factory: IMFMediaEngineClassFactory = CoCreateInstance(&CLSID_MFMediaEngineClassFactory, None, CLSCTX_INPROC_SERVER)?;
			let engine = factory.CreateInstance(0, &attributes)?;
			engine.SetAutoPlay(false)?;
			engine.SetMuted(silent)?;
			engine.SetVolume(volume)?;
			// 只给本机的完整路径，解码进程已经核对过文件头，不会是播放列表或者网址。
			engine.SetSource(&BSTR::from(path))?;
			engine.Load()?;
			Ok(Self { engine, device: device.clone(), _manager: manager, number, ready: false, playing: false, screen: None, awaited: None })
		}
	}

	pub fn is(&self, number: u32) -> bool {
		self.number == number
	}

	pub fn play(&mut self, on: bool) {
		self.playing = on && unsafe { self.engine.Play() }.is_ok();
		if !self.playing {
			let _ = unsafe { self.engine.Pause() };
		}
	}

	/// 播到第几秒和一共几秒，还不知道多长时是空的。
	pub fn time(&self) -> Option<(f64, f64)> {
		let length = unsafe { self.engine.GetDuration() };
		(length.is_finite() && length > 0.0).then(|| (unsafe { self.engine.GetCurrentTime() }.clamp(0.0, length), length))
	}

	pub fn seek(&mut self, to: f64) {
		let _ = unsafe { self.engine.SetCurrentTime(to) };
		self.look();
	}

	/// 有新的画面要取，等它一会儿。
	pub fn look(&mut self) {
		if self.has_video() {
			self.awaited = Some(now() + 1.0);
		}
	}

	pub fn volume(&self, volume: f64) {
		let _ = unsafe { self.engine.SetVolume(volume) };
	}

	pub fn has_video(&self) -> bool {
		unsafe { self.engine.HasVideo().as_bool() }
	}

	/// 有新的一帧就取过来，返回有没有。
	pub fn step(&mut self) -> bool {
		if !self.ready || !self.has_video() {
			return false;
		}
		let mut time = 0;
		// 没有新画面时返回的是 S_FALSE，包装过的接口分不出来。
		let fresh = unsafe { (Interface::vtable(&self.engine).OnVideoStreamTick)(Interface::as_raw(&self.engine), &mut time) } == HRESULT(0);
		if !fresh || self.take().is_err() {
			return false;
		}
		self.awaited = None;
		true
	}

	/// 停着，可是还在等一帧新的画面。
	pub fn waiting(&self) -> bool {
		self.awaited.is_some_and(|until| now() < until)
	}

	fn take(&mut self) -> Result<()> {
		unsafe {
			let (mut width, mut height) = (0, 0);
			self.engine.GetNativeVideoSize(Some(&mut width), Some(&mut height))?;
			let size = (width.max(1), height.max(1));
			if self.screen.as_ref().is_none_or(|s| s.size != size) {
				let desc = D3D11_TEXTURE2D_DESC {
					Width: size.0,
					Height: size.1,
					MipLevels: 1,
					ArraySize: 1,
					Format: DXGI_FORMAT_B8G8R8A8_UNORM,
					SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
					Usage: D3D11_USAGE_DEFAULT,
					BindFlags: (D3D11_BIND_RENDER_TARGET.0 | D3D11_BIND_SHADER_RESOURCE.0) as u32,
					..Default::default()
				};
				let mut texture = None;
				self.device.CreateTexture2D(&desc, None, Some(&mut texture))?;
				self.screen = Some(Screen { texture: texture.ok_or_else(Error::empty)?, size, bitmap: None });
			}
			let screen = self.screen.as_ref().expect("刚建好");
			self.engine.TransferVideoFrame(&screen.texture, None, &RECT { left: 0, top: 0, right: size.0 as i32, bottom: size.1 as i32 }, None)
		}
	}

	/// 画在 `area` 里，按比例居中。返回有没有画面。
	pub fn draw(&mut self, canvas: &Canvas, area: Area) -> Result<bool> {
		let shape = self.shape();
		let Some(screen) = &mut self.screen else {
			return Ok(false);
		};
		if screen.bitmap.is_none() {
			let properties = D2D1_BITMAP_PROPERTIES1 {
				pixelFormat: D2D1_PIXEL_FORMAT { format: DXGI_FORMAT_B8G8R8A8_UNORM, alphaMode: D2D1_ALPHA_MODE_IGNORE },
				dpiX: 96.0,
				dpiY: 96.0,
				bitmapOptions: D2D1_BITMAP_OPTIONS_NONE,
				..Default::default()
			};
			screen.bitmap = Some(unsafe { canvas.context.CreateBitmapFromDxgiSurface(&screen.texture.cast::<IDXGISurface>()?, Some(&properties))? });
		}
		let shape = shape.unwrap_or(screen.size.0 as f32 / screen.size.1 as f32);
		let (width, height) = if area.width / area.height > shape { (area.height * shape, area.height) } else { (area.width, area.width / shape) };
		let to = Area::new(area.x + (area.width - width) / 2.0, area.y + (area.height - height) / 2.0, width, height);
		canvas.bitmap(screen.bitmap.as_ref().expect("刚建好"), to);
		Ok(true)
	}

	/// 画面的宽高比，有的视频像素不是方的。
	fn shape(&self) -> Option<f32> {
		let (mut x, mut y) = (0, 0);
		unsafe { self.engine.GetVideoAspectRatio(Some(&mut x), Some(&mut y)) }.ok()?;
		(x > 0 && y > 0).then_some(x as f32 / y as f32)
	}
}

impl Drop for Movie {
	fn drop(&mut self) {
		// 先静音再关，关的时候不能漏出声音。
		let _ = unsafe { self.engine.SetMuted(true) };
		let _ = unsafe { self.engine.Shutdown() };
	}
}

/// 几分几秒，一小时以上的带小时。
pub fn clock(at: f64, whole: f64) -> String {
	let part = |t: f64| {
		let t = t.max(0.0) as u64;
		if whole >= 3600.0 { format!("{:02}:{:02}:{:02}", t / 3600, t / 60 % 60, t % 60) } else { format!("{:02}:{:02}", t / 60, t % 60) }
	};
	format!("{} / {}", part(at), part(whole))
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn hours_show_only_when_needed() {
		assert_eq!([clock(5.9, 61.0), clock(3661.0, 7322.5)], ["00:05 / 01:01", "01:01:01 / 02:02:02"]);
	}
}
