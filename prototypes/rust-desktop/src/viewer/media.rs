//! 播放声音和视频，用系统的 Media Foundation。画面直接解码到窗口的显卡设备上，不经过内存。
//! 它放不了的，借用电脑上已经装着的 DirectShow 解码器，见 [`super::borrow`]。
//!
//! 几个入口都是用到时才找：没有媒体功能的 Windows（欧洲的 N 版）上，预览别的文件不受影响。

use std::ffi::c_void;

use windows::Win32::Foundation::RECT;
use windows::Win32::Graphics::Direct2D::Common::{D2D1_ALPHA_MODE_IGNORE, D2D1_PIXEL_FORMAT};
use windows::Win32::Graphics::Direct2D::{D2D1_BITMAP_OPTIONS_NONE, D2D1_BITMAP_PROPERTIES1, ID2D1Bitmap1};
use windows::Win32::Graphics::Direct3D11::{
	D3D11_BIND_RENDER_TARGET, D3D11_BIND_SHADER_RESOURCE, D3D11_TEXTURE2D_DESC, D3D11_USAGE_DEFAULT, ID3D11Device, ID3D11Multithread, ID3D11Texture2D,
};
use windows::Win32::Graphics::Dxgi::Common::{DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_SAMPLE_DESC};
use windows::Win32::Graphics::Dxgi::IDXGISurface;
use windows::Win32::Media::MediaFoundation::{
	CLSID_MFMediaEngineClassFactory, IMFAsyncResult, IMFAttributes, IMFDXGIDeviceManager, IMFMediaEngine, IMFMediaEngineClassFactory, IMFMediaEngineEx, IMFMediaEngineNotify, IMFMediaEngineNotify_Impl,
	MF_MEDIA_ENGINE_CALLBACK,
	MF_MEDIA_ENGINE_DXGI_MANAGER, MF_MEDIA_ENGINE_EVENT, MF_MEDIA_ENGINE_EVENT_CANPLAY, MF_MEDIA_ENGINE_EVENT_ENDED, MF_MEDIA_ENGINE_EVENT_ERROR, MF_MEDIA_ENGINE_EVENT_FIRSTFRAMEREADY,
	MF_MEDIA_ENGINE_EVENT_LOADEDMETADATA, MF_MEDIA_ENGINE_VIDEO_OUTPUT_FORMAT, MF_VERSION, MFSTARTUP_FULL,
};
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance};
use windows::Win32::System::LibraryLoader::{GetProcAddress, LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW};
use windows::core::{BSTR, Error, HRESULT, Interface, PCSTR, Result, implement, s, w};

use super::borrow::{Act, Player};
use super::stream;
use crate::metrics::now;
use crate::preview::mp4::Mend;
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
	/// 放不了：播放器的错误编号，和系统的错误码。
	Failed { error: usize, code: i32 },
}

#[implement(IMFMediaEngineNotify)]
struct Ear {
	poster: Poster,
	number: u32,
}

impl IMFMediaEngineNotify_Impl for Ear_Impl {
	fn EventNotify(&self, event: u32, error: usize, code: u32) -> Result<()> {
		let signal = match MF_MEDIA_ENGINE_EVENT(event as i32) {
			MF_MEDIA_ENGINE_EVENT_LOADEDMETADATA | MF_MEDIA_ENGINE_EVENT_CANPLAY => Signal::Ready,
			MF_MEDIA_ENGINE_EVENT_FIRSTFRAMEREADY => Signal::Frame,
			MF_MEDIA_ENGINE_EVENT_ENDED => Signal::Ended,
			MF_MEDIA_ENGINE_EVENT_ERROR => Signal::Failed { error, code: code as i32 },
			_ => return Ok(()),
		};
		self.poster.send(Heard(signal, self.number));
		Ok(())
	}
}

/// 找到 Media Foundation 的几个入口，装好环境和显卡设备。
fn prepare(device: &ID3D11Device) -> Result<(IMFAttributes, IMFDXGIDeviceManager, stream::Entries)> {
	type Any = unsafe extern "system" fn() -> isize;
	unsafe {
		let library = LoadLibraryExW(w!("mfplat.dll"), None, LOAD_LIBRARY_SEARCH_SYSTEM32)?;
		let get = |name: PCSTR| GetProcAddress(library, name).ok_or_else(Error::from_thread);
		let start = std::mem::transmute::<Any, unsafe extern "system" fn(u32, u32) -> HRESULT>(get(s!("MFStartup"))?);
		let attributes = std::mem::transmute::<Any, unsafe extern "system" fn(*mut Option<IMFAttributes>, u32) -> HRESULT>(get(s!("MFCreateAttributes"))?);
		let manager = std::mem::transmute::<Any, unsafe extern "system" fn(*mut u32, *mut Option<IMFDXGIDeviceManager>) -> HRESULT>(get(s!("MFCreateDXGIDeviceManager"))?);
		let entries = stream::Entries {
			create: std::mem::transmute::<Any, unsafe extern "system" fn(*mut c_void, *mut c_void, *mut c_void, *mut Option<IMFAsyncResult>) -> HRESULT>(get(s!("MFCreateAsyncResult"))?),
			invoke: std::mem::transmute::<Any, unsafe extern "system" fn(*mut c_void) -> HRESULT>(get(s!("MFInvokeCallback"))?),
		};
		start(MF_VERSION, MFSTARTUP_FULL).ok()?;
		// 解码在别的线程里，和界面共用一个设备要打开保护。
		let _ = device.cast::<ID3D11Multithread>()?.SetMultithreadProtected(true);
		let (mut made, mut held, mut token) = (None, None, 0);
		attributes(&mut made, 3).ok()?;
		manager(&mut token, &mut held).ok()?;
		let (made, held) = (made.ok_or_else(Error::empty)?, held.ok_or_else(Error::empty)?);
		held.ResetDevice(device, token)?;
		Ok((made, held, entries))
	}
}

/// 解码出来的一帧放在这里。
struct Screen {
	texture: ID3D11Texture2D,
	size: (u32, u32),
	/// 给界面画的，换了画布就重新建。
	bitmap: Option<ID2D1Bitmap1>,
}

/// 谁在解码。
enum Source {
	System { engine: IMFMediaEngine, _manager: IMFDXGIDeviceManager },
	Borrowed(Player),
}

impl Screen {
	/// 大小正好的，换了大小就重新建。
	fn fit<'a>(screen: &'a mut Option<Self>, device: &ID3D11Device, size: (u32, u32)) -> Result<&'a Self> {
		if screen.as_ref().is_none_or(|s| s.size != size) {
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
			unsafe { device.CreateTexture2D(&desc, None, Some(&mut texture))? };
			*screen = Some(Self { texture: texture.ok_or_else(Error::empty)?, size, bitmap: None });
		}
		Ok(screen.as_ref().expect("刚建好"))
	}
}

pub struct Movie {
	source: Source,
	device: ID3D11Device,
	number: u32,
	pub ready: bool,
	pub playing: bool,
	screen: Option<Screen>,
	/// 等着一帧新的画面，到这时还没有就不等了。暂停着拖动进度也要更新画面。
	awaited: Option<f64>,
}

impl Movie {
	/// 打开以后先停着。`silent` 是自动检查时不出声。
	pub fn open(path: &str, mend: &Mend, (number, poster): (u32, Poster), device: &ID3D11Device, volume: f64, silent: bool) -> Result<Self> {
		let (attributes, manager, entries) = prepare(device)?;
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
			if mend.patches.is_empty() {
				engine.SetSource(&BSTR::from(path))?;
				engine.Load()?;
			} else {
				// 这样给的会自己开始打开，再叫它打开的话，它会按路径去读原来的文件。
				engine.cast::<IMFMediaEngineEx>()?.SetSourceFromByteStream(&stream::open(path, mend.patches.clone(), entries)?, &BSTR::from(path))?;
			}
			Ok(Self::with(Source::System { engine, _manager: manager }, number, device))
		}
	}

	/// 借用电脑上装着的解码器，打开以后也先停着。放不放得了要等它说。
	pub fn borrow(path: &str, (number, poster): (u32, Poster), device: &ID3D11Device, volume: f64, silent: bool, act: Act) -> Self {
		Self::with(Source::Borrowed(Player::open(path, (number, poster), volume, silent, act)), number, device)
	}

	fn with(source: Source, number: u32, device: &ID3D11Device) -> Self {
		Self { source, device: device.clone(), number, ready: false, playing: false, screen: None, awaited: None }
	}

	/// 在借用别的解码器。
	pub fn borrowed(&self) -> bool {
		matches!(self.source, Source::Borrowed(_))
	}

	/// 换了显卡设备。借来的解码器不用显卡，接着放，只把手里的画面重新放上去。返回行不行，不行要重新打开。
	pub fn renew(&mut self, device: &ID3D11Device) -> bool {
		if !self.borrowed() {
			return false;
		}
		(self.device, self.screen) = (device.clone(), None);
		self.refresh(true);
		true
	}

	pub fn is(&self, number: u32) -> bool {
		self.number == number
	}

	pub fn play(&mut self, on: bool) {
		match &mut self.source {
			Source::System { engine, .. } => {
				self.playing = on && unsafe { engine.Play() }.is_ok();
				if !self.playing {
					let _ = unsafe { engine.Pause() };
				}
			}
			Source::Borrowed(player) => {
				self.playing = on;
				player.play(on);
			}
		}
	}

	/// 播到第几秒和一共几秒，还不知道多长时是空的。
	pub fn time(&self) -> Option<(f64, f64)> {
		match &self.source {
			Source::System { engine, .. } => {
				let length = unsafe { engine.GetDuration() };
				(length.is_finite() && length > 0.0).then(|| (unsafe { engine.GetCurrentTime() }.clamp(0.0, length), length))
			}
			Source::Borrowed(player) => player.time(),
		}
	}

	pub fn seek(&mut self, to: f64) {
		match &mut self.source {
			Source::System { engine, .. } => _ = unsafe { engine.SetCurrentTime(to) },
			Source::Borrowed(player) => player.seek(to),
		}
		self.look();
	}

	/// 有新的画面要取，等它一会儿。
	pub fn look(&mut self) {
		if self.has_video() {
			self.awaited = Some(now() + 1.0);
		}
	}

	pub fn volume(&self, volume: f64) {
		match &self.source {
			Source::System { engine, .. } => _ = unsafe { engine.SetVolume(volume) },
			Source::Borrowed(player) => player.volume(volume),
		}
	}

	pub fn has_video(&self) -> bool {
		match &self.source {
			Source::System { engine, .. } => unsafe { engine.HasVideo().as_bool() },
			Source::Borrowed(player) => player.has_video(),
		}
	}

	/// 声音放不放得出来。系统的播放器说不准，当作放得出来。
	pub fn has_sound(&self) -> bool {
		match &self.source {
			Source::System { .. } => true,
			Source::Borrowed(player) => player.has_sound(),
		}
	}

	/// 有新的一帧就取过来，返回有没有。
	pub fn step(&mut self) -> bool {
		if !self.ready || !self.has_video() || !self.refresh(false) {
			return false;
		}
		self.awaited = None;
		true
	}

	/// 把新的画面放进给界面用的纹理，`again` 是没有新的也放一次。返回放了没有。
	fn refresh(&mut self, again: bool) -> bool {
		match &self.source {
			Source::System { engine, .. } => {
				let mut time = 0;
				// 没有新画面时返回的是 S_FALSE，包装过的接口分不出来。
				let fresh = unsafe { (Interface::vtable(engine).OnVideoStreamTick)(Interface::as_raw(engine), &mut time) } == HRESULT(0);
				fresh && self.take(&engine.clone()).is_ok()
			}
			Source::Borrowed(player) => {
				let (device, screen) = (&self.device, &mut self.screen);
				player.show(again, |(width, height, data)| {
					let Ok(screen) = Screen::fit(screen, device, (width, height)) else {
						return false;
					};
					let Ok(context) = (unsafe { device.GetImmediateContext() }) else {
						return false;
					};
					unsafe { context.UpdateSubresource(&screen.texture, 0, None, data.cast(), width * 4, 0) };
					true
				})
			}
		}
	}

	/// 手里有没有画面。
	pub fn seen(&self) -> bool {
		self.screen.is_some()
	}

	/// 停着，可是还在等一帧新的画面。
	pub fn waiting(&self) -> bool {
		self.awaited.is_some_and(|until| now() < until)
	}

	fn take(&mut self, engine: &IMFMediaEngine) -> Result<()> {
		unsafe {
			let (mut width, mut height) = (0, 0);
			engine.GetNativeVideoSize(Some(&mut width), Some(&mut height))?;
			// 每一帧都重新问：刚打开时报的可能是补齐到整倍数的大小，第一帧解码出来以后才是真的。
			let size = (width.max(1), height.max(1));
			let screen = Screen::fit(&mut self.screen, &self.device, size)?;
			engine.TransferVideoFrame(&screen.texture, None, &RECT { left: 0, top: 0, right: size.0 as i32, bottom: size.1 as i32 }, None)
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
		match &self.source {
			Source::System { engine, .. } => {
				let (mut x, mut y) = (0, 0);
				unsafe { engine.GetVideoAspectRatio(Some(&mut x), Some(&mut y)) }.ok()?;
				(x > 0 && y > 0).then_some(x as f32 / y as f32)
			}
			Source::Borrowed(player) => Some(player.shape()),
		}
	}
}

impl Drop for Movie {
	fn drop(&mut self) {
		// 先静音再关，关的时候不能漏出声音。借来的由它自己的进程收拾。
		if let Source::System { engine, .. } = &self.source {
			let _ = unsafe { engine.SetMuted(true) };
			let _ = unsafe { engine.Shutdown() };
		}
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
	use crate::gpu::{DeviceOptions, Gpu, Layer, create_device};
	use crate::snapshot;
	use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx};

	/// 有没有声音、多大、像素。
	type Seen = (bool, (u32, u32), Vec<u8>);

	/// 打开一个文件，等到第一帧画面。静音，没有窗口。
	fn first(gpu: &Gpu, path: &str, mend: &Mend) -> std::result::Result<Seen, String> {
		let mut movie = Movie::open(path, mend, (1, Poster::nobody()), &gpu.device, 0.0, true).map_err(|e| e.to_string())?;
		let Source::System { engine, .. } = &movie.source else { unreachable!() };
		let engine = engine.clone();
		let start = now();
		while now() - start < 8.0 {
			std::thread::sleep(std::time::Duration::from_millis(5));
			if let Some(error) = unsafe { engine.GetError() }.ok().filter(|e| unsafe { e.GetErrorCode() } != 0) {
				return Err(format!("{:#010X}", unsafe { error.GetExtendedErrorCode() }.err().map_or(0, |e| e.code().0)));
			}
			movie.ready = unsafe { engine.GetReadyState() } >= 2;
			if movie.step() {
				let screen = movie.screen.take().expect("刚取到");
				let layer = Layer { width: screen.size.0 as i32, height: screen.size.1 as i32, ..gpu.create_layer(1, 1).unwrap() };
				let layer = Layer { texture: screen.texture, ..layer };
				return Ok((unsafe { engine.HasAudio() }.as_bool(), screen.size, snapshot::read(gpu, &layer).unwrap()));
			}
		}
		Err("等不到画面".to_owned())
	}

	/// 测试视频是蓝底，四边各有 6 像素的白框，见 `fixtures/media/README.md`。
	#[test]
	fn every_kind_of_mp4_plays_and_shows_its_very_edges() {
		unsafe { CoInitializeEx(None, COINIT_MULTITHREADED).ok().unwrap() };
		let options = DeviceOptions::default();
		let (device, context) = create_device(&options).unwrap();
		let gpu = Gpu::new(device, context, &options).unwrap();
		for (name, sound, plain) in [("h264-aac", true, true), ("h264-ipcm", true, false), ("h264-ipcm24", true, false), ("h264-fpcm", false, false), ("hevc-aac", true, true), ("hevc-ipcm", true, false)] {
			let path = format!(r"{}\fixtures\media\{name}.mp4", env!("CARGO_MANIFEST_DIR"));
			let mut file = std::fs::File::open(&path).unwrap();
			let length = file.metadata().unwrap().len();
			let mend = crate::preview::mp4::read(&mut file, length);
			assert_eq!((mend.patches.is_empty(), mend.mute), (plain, !sound), "{name}");
			// 不照顾就放不了，不然这些步骤都是多余的。
			if !plain {
				assert_eq!(first(&gpu, &path, &Mend::default()).unwrap_err(), "0xC00D5212", "{name}");
			}
			let (heard, size, pixels) = first(&gpu, &path, &mend).unwrap_or_else(|e| panic!("{name}：{e}"));
			assert_eq!((heard, size), (sound, (314, 178)), "{name}");
			let at = |x: u32, y: u32| &pixels[((y * size.0 + x) * 4) as usize..][..3];
			let white = |p: &[u8]| p.iter().all(|&c| c > 200);
			let edges = [(157, 1), (157, 176), (1, 89), (312, 89)].map(|(x, y)| white(at(x, y)));
			assert_eq!(edges, [true; 4], "{name} 的上下左右");
			assert!(at(157, 89)[0] > 200 && at(157, 89)[2] < 60, "{name} 的中间 {:?}", at(157, 89));
		}
	}

	#[test]
	fn hours_show_only_when_needed() {
		assert_eq!([clock(5.9, 61.0), clock(3661.0, 7322.5)], ["00:05 / 01:01", "01:01:01 / 02:02:02"]);
	}
}
