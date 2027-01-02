//! 播放进程：用电脑上已经装着的 DirectShow 解码器放声音和视频。用哪一个由系统按登记的优先次序挑，和资源管理器里双击用旧播放器打开时一样。
//!
//! 声音直接从默认的设备放出来。画面要解码器给出 32 位的 RGB，由系统自带的取样过滤器截下来，放进和预览窗口共用的内存。
//! 每一步都可能进到第三方的代码里，卡住或者崩溃都只影响这个进程，窗口那边会发现，见 [`super`]。

use std::ffi::c_void;
use std::io::BufRead;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{RecvTimeoutError, channel};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use windows::Win32::Media::DirectShow::{
	AM_SEEKING_AbsolutePositioning, AM_SEEKING_NoPositioning, EC_COMPLETE, EC_ERRORABORT, EC_ERRORABORTEX, IBaseFilter, IBasicAudio, IGraphBuilder, IMediaControl, IMediaEvent, IMediaSample,
	IMediaSeeking, IPin, FILTER_INFO, FORMAT_MPEG2Video, PIN_DIRECTION, PIN_INFO, PINDIR_INPUT, PINDIR_OUTPUT,
};
use windows::Win32::Media::MediaFoundation::{
	AM_MEDIA_TYPE, CLSID_DSoundRender, CLSID_FilterGraph, FORMAT_VideoInfo, FORMAT_VideoInfo2, MEDIASUBTYPE_RGB32, MEDIATYPE_Audio, MEDIATYPE_Stream, MEDIATYPE_Video,
	VIDEOINFOHEADER, VIDEOINFOHEADER2,
};
use windows::Win32::Foundation::{E_FAIL, E_NOTIMPL, S_OK};
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance, CoTaskMemFree};
use windows::Win32::System::Diagnostics::Debug::{SEM_FAILCRITICALERRORS, SEM_NOGPFAULTERRORBOX, SEM_NOOPENFILEERRORBOX, SetErrorMode};
use windows::Win32::System::Threading::{GetCurrentProcess, TerminateProcess};
use windows::core::{BOOL, Error, GUID, HRESULT, HSTRING, IUnknown, Interface, Result, implement, w};

use super::pool::Pool;
use super::{Order, Picture, Word};
use crate::metrics::log;

/// 系统自带的取样过滤器，和什么都不画、只按时间往前走的渲染器。微软后来从头文件里去掉了，系统里一直有。
const SAMPLE_GRABBER: GUID = GUID::from_u128(0xc1f400a0_3f08_11d3_9f0b_006008039e37);
const NULL_RENDERER: GUID = GUID::from_u128(0xc1f400a4_3f08_11d3_9f0b_006008039e37);

/// 画面最多多少个像素，和图片一样。
const MOST_PIXELS: u64 = 40_000_000;
/// 播着和停着时，多久看一次有没有播完、报一次播到哪里。报得太久没有来，窗口就当成卡住了。
const LIVELY: Duration = Duration::from_millis(50);
const QUIET: Duration = Duration::from_millis(500);
/// 打开和拖动以后，最多等第一帧这么久。
const CUE: Duration = Duration::from_secs(if cfg!(test) { 3 } else { 8 });
const SETTLE: Duration = Duration::from_secs(1);
/// 等到时间了，还没有准备好。算在成功里。
const VFW_S_STATE_INTERMEDIATE: HRESULT = HRESULT(0x0004_0237);
/// DirectShow 用 100 纳秒作单位。
const SECOND: f64 = 1e7;

#[windows::core::interface("0579154a-2b53-4994-b0d0-e773148eff85")]
unsafe trait ISampleGrabberCB: IUnknown {
	fn sample(&self, time: f64, sample: *mut c_void) -> HRESULT;
	fn buffer(&self, time: f64, buffer: *mut u8, length: i32) -> HRESULT;
}

#[windows::core::interface("6b652fff-11fe-4fce-92ad-0266b5d7c78f")]
unsafe trait ISampleGrabber: IUnknown {
	fn set_one_shot(&self, on: BOOL) -> HRESULT;
	fn set_media_type(&self, kind: *const AM_MEDIA_TYPE) -> HRESULT;
	fn connected_media_type(&self, kind: *mut AM_MEDIA_TYPE) -> HRESULT;
	fn set_buffer_samples(&self, on: BOOL) -> HRESULT;
	fn current_buffer(&self, size: *mut i32, buffer: *mut i32) -> HRESULT;
	fn current_sample(&self, sample: *mut *mut c_void) -> HRESULT;
	fn set_callback(&self, callback: *mut c_void, kind: i32) -> HRESULT;
}

/// 接口给出来的格式说明，用完要还。
struct Format(AM_MEDIA_TYPE);

impl Format {
	/// 一项格式说明，`ask` 来填。
	fn of(ask: impl FnOnce(*mut AM_MEDIA_TYPE) -> Result<()>) -> Result<Self> {
		let mut kind = Self(AM_MEDIA_TYPE::default());
		ask(&mut kind.0)?;
		Ok(kind)
	}

	/// 单独分配的一项，连它自己一起还。
	unsafe fn take(from: *mut AM_MEDIA_TYPE) -> Option<Self> {
		(!from.is_null()).then(|| unsafe {
			let kind = Self(std::ptr::read(from));
			CoTaskMemFree(Some(from.cast()));
			kind
		})
	}

	fn read<T>(&self) -> Option<T> {
		(!self.0.pbFormat.is_null() && self.0.cbFormat as usize >= size_of::<T>()).then(|| unsafe { self.0.pbFormat.cast::<T>().read_unaligned() })
	}

	/// 宽和高的比例，像素不是方的才写着。
	fn shape(&self) -> Option<(u32, u32)> {
		if ![FORMAT_VideoInfo2, FORMAT_MPEG2Video].contains(&self.0.formattype) {
			return None;
		}
		let head = self.read::<VIDEOINFOHEADER2>()?;
		(head.dwPictAspectRatioX > 0 && head.dwPictAspectRatioY > 0).then_some((head.dwPictAspectRatioX, head.dwPictAspectRatioY))
	}
}

impl Drop for Format {
	fn drop(&mut self) {
		unsafe {
			if !self.0.pbFormat.is_null() {
				CoTaskMemFree(Some(self.0.pbFormat.cast()));
			}
			std::mem::ManuallyDrop::drop(&mut self.0.pUnk);
		}
	}
}

/// 截下来的画面在内存里怎么放。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Layout {
	width: u32,
	height: u32,
	/// 一行多少字节，可能比画面宽。
	stride: usize,
	/// 内存里一共多少行，也可能比画面高。
	rows: usize,
	/// 从下往上放的。
	upward: bool,
}

impl Layout {
	fn of(format: &Format) -> Option<Self> {
		if format.0.subtype != MEDIASUBTYPE_RGB32 || format.0.formattype != FORMAT_VideoInfo {
			return None;
		}
		let head = format.read::<VIDEOINFOHEADER>()?;
		let (wide, tall) = (u32::try_from(head.bmiHeader.biWidth).ok()?, head.bmiHeader.biHeight.unsigned_abs());
		// 补齐过的只取真的那一块。
		let part = |length: i32, whole: u32| u32::try_from(length).ok().filter(|&l| l > 0 && l <= whole).unwrap_or(whole);
		let (width, height) = (part(head.rcSource.right - head.rcSource.left, wide), part(head.rcSource.bottom - head.rcSource.top, tall));
		let fits = head.bmiHeader.biBitCount == 32 && width > 0 && height > 0 && u64::from(wide) * u64::from(tall) <= MOST_PIXELS;
		fits.then_some(Self { width, height, stride: wide as usize * 4, rows: tall as usize, upward: head.bmiHeader.biHeight > 0 })
	}

	fn bytes(&self) -> usize {
		self.width as usize * self.height as usize * 4
	}

	/// 按从上往下、没有空隙的样子抄到 `to`。
	///
	/// LAV 把画面换成 RGB 时，宽度不是 4 的倍数的，最后一列会偏绿，例如 854×480。这样的用旁边一列代替。
	fn copy(&self, from: &[u8], to: &mut [u8]) {
		let line = self.width as usize * 4;
		for (row, to) in to.chunks_exact_mut(line).enumerate() {
			let at = if self.upward { self.rows - 1 - row } else { row } * self.stride;
			to.copy_from_slice(&from[at..at + line]);
			if self.width % 4 != 0 && line > 4 {
				to.copy_within(line - 8..line - 4, line - 4);
			}
		}
	}
}

/// 截下来的画面放在哪里。
#[derive(Default)]
struct Screen {
	taken: Mutex<Taken>,
	come: Condvar,
}

#[derive(Default)]
struct Taken {
	/// 连好以后才有。
	to: Option<(Layout, Pool)>,
	/// 来过多少帧。
	count: u64,
}

impl Screen {
	fn lock(&self) -> MutexGuard<'_, Taken> {
		self.taken.lock().unwrap_or_else(|e| e.into_inner())
	}

	/// 等到来过的比 `count` 多，返回等到了没有。
	fn wait(&self, count: u64, most: Duration) -> bool {
		let waited = self.come.wait_timeout_while(self.lock(), most, |taken| taken.count <= count);
		waited.unwrap_or_else(|e| e.into_inner()).0.count > count
	}
}

/// 解码器每给出一帧就来叫一次，在它自己的线程里。
#[implement(ISampleGrabberCB)]
struct Eye {
	screen: Arc<Screen>,
	/// 停着的时候来了新的画面要说一声，播着的时候窗口自己会来看。
	playing: Arc<AtomicBool>,
	fresh: Box<dyn Fn() + Send + Sync>,
}

impl ISampleGrabberCB_Impl for Eye_Impl {
	unsafe fn sample(&self, _: f64, sample: *mut c_void) -> HRESULT {
		let Some(sample) = (unsafe { IMediaSample::from_raw_borrowed(&sample) }) else {
			return S_OK;
		};
		if self.look(sample) && !self.playing.load(Ordering::SeqCst) {
			(self.fresh)();
		}
		S_OK
	}

	unsafe fn buffer(&self, _: f64, _: *mut u8, _: i32) -> HRESULT {
		E_NOTIMPL
	}
}

impl Eye {
	/// 抄一帧，返回要不要给人看。
	fn look(&self, sample: &IMediaSample) -> bool {
		let (mut from, mut to) = (0, 0);
		// 拖动以后从前面的关键帧解码过来，还没到那一刻的不看。
		let early = unsafe { sample.IsPreroll() } == S_OK || unsafe { sample.GetTime(&mut from, &mut to) }.is_ok() && from < 0 && to <= 0;
		let mut taken = self.screen.lock();
		let Some((layout, pool)) = &mut taken.to else {
			return false;
		};
		// 中途换了大小会附在那一帧上。
		if let Some(changed) = unsafe { sample.GetMediaType() }.ok().and_then(|kind| unsafe { Format::take(kind) }) {
			let Some(new) = Layout::of(&changed) else {
				return false;
			};
			*layout = new;
		}
		let length = unsafe { sample.GetActualDataLength() }.max(0) as usize;
		let Ok(data) = (unsafe { sample.GetPointer() }) else {
			return false;
		};
		if early || data.is_null() || length < layout.stride * layout.rows {
			return false;
		}
		// 这一帧在返回以前一直有效。
		let data = unsafe { std::slice::from_raw_parts(data, length) };
		let done = pool.write(layout.width, layout.height, |to| layout.copy(data, to));
		if done {
			taken.count += 1;
			self.screen.come.notify_all();
		}
		done
	}
}

/// 哪一步没成，和系统的错误码。
#[derive(Debug)]
struct Fault(&'static str, Error);

fn at<T>(step: &'static str, done: Result<T>) -> std::result::Result<T, Fault> {
	done.map_err(|error| Fault(step, error))
}

fn filters(graph: &IGraphBuilder) -> Vec<IBaseFilter> {
	let mut found = Vec::new();
	if let Ok(all) = unsafe { graph.EnumFilters() } {
		let mut one = [None];
		while unsafe { all.Next(&mut one, None) } == S_OK {
			found.extend(one[0].take());
		}
	}
	found
}

/// 过滤器这一侧的接口，`joined` 是要已经连着的还是没有连的。
fn pins(filter: &IBaseFilter, side: PIN_DIRECTION, joined: bool) -> Vec<IPin> {
	let mut found = Vec::new();
	if let Ok(pins) = unsafe { filter.EnumPins() } {
		let mut one = [None];
		while unsafe { pins.Next(&mut one, None) } == S_OK {
			found.extend(one[0].take().filter(|pin| unsafe { pin.QueryDirection() } == Ok(side) && unsafe { pin.ConnectedTo() }.is_ok() == joined));
		}
	}
	found
}

/// 是不是同一个过滤器。
fn same(one: &IBaseFilter, other: &IBaseFilter) -> bool {
	one.cast::<IUnknown>().is_ok_and(|one| other.cast::<IUnknown>() == Ok(one))
}

/// 画面本来的宽高比。截下来的格式里没有，顺着往前找，解码以前的那一段才写着。
fn shape(grabber: &IBaseFilter) -> Option<(u32, u32)> {
	let mut filter = grabber.clone();
	for _ in 0..8 {
		let pin = pins(&filter, PINDIR_INPUT, true).into_iter().next()?;
		if let Some(shape) = Format::of(|kind| unsafe { pin.ConnectionMediaType(kind) }).ok().and_then(|f| f.shape()) {
			return Some(shape);
		}
		let mut info = PIN_INFO::default();
		unsafe { pin.ConnectedTo().ok()?.QueryPinInfo(&mut info) }.ok()?;
		filter = std::mem::ManuallyDrop::into_inner(info.pFilter)?;
	}
	None
}

/// 接口给的是声音、画面还是别的，说不清楚的是空的。
fn major(pin: &IPin) -> Option<GUID> {
	let kinds = unsafe { pin.EnumMediaTypes() }.ok()?;
	let mut one = [std::ptr::null_mut()];
	if unsafe { kinds.Next(&mut one, None) } != S_OK {
		return None;
	}
	unsafe { Format::take(one[0]) }.map(|kind| kind.0.majortype)
}

/// 连好了的一组过滤器。
struct Graph {
	graph: IGraphBuilder,
	control: IMediaControl,
	seeking: IMediaSeeking,
	events: IMediaEvent,
	volume: Option<IBasicAudio>,
	playing: Arc<AtomicBool>,
	screen: Arc<Screen>,
	/// 一共几秒，不知道的是零。
	length: f64,
	picture: Option<Picture>,
}

impl Graph {
	/// 打开以后停在开头。`fresh` 在停着又来了新画面时调用，在别的线程里。
	fn open(path: &str, volume: f64, fresh: impl Fn() + Send + Sync + 'static) -> std::result::Result<Self, Fault> {
		unsafe {
			let graph: IGraphBuilder = at("建不了 DirectShow", CoCreateInstance(&CLSID_FilterGraph, None, CLSCTX_INPROC_SERVER))?;
			let (screen, playing) = (Arc::<Screen>::default(), Arc::new(AtomicBool::new(false)));
			let (grabber, sink) = at("没有系统自带的取样过滤器", (|| {
				let grabber: IBaseFilter = CoCreateInstance(&SAMPLE_GRABBER, None, CLSCTX_INPROC_SERVER)?;
				let sink: IBaseFilter = CoCreateInstance(&NULL_RENDERER, None, CLSCTX_INPROC_SERVER)?;
				let sampling: ISampleGrabber = grabber.cast()?;
				sampling.set_media_type(&AM_MEDIA_TYPE { majortype: MEDIATYPE_Video, subtype: MEDIASUBTYPE_RGB32, formattype: FORMAT_VideoInfo, ..Default::default() }).ok()?;
				sampling.set_buffer_samples(false.into()).ok()?;
				let eye: ISampleGrabberCB = Eye { screen: screen.clone(), playing: playing.clone(), fresh: Box::new(fresh) }.into();
				sampling.set_callback(eye.as_raw(), 0).ok()?;
				graph.AddFilter(&grabber, w!("Picture"))?;
				graph.AddFilter(&sink, w!("Clock"))?;
				Ok((grabber, sink))
			})())?;
			// 没有声音设备的电脑上也能看画面。
			let speaker = CoCreateInstance::<_, IBaseFilter>(&CLSID_DSoundRender, None, CLSCTX_INPROC_SERVER).and_then(|speaker| graph.AddFilter(&speaker, w!("Sound")).map(|()| speaker)).ok();
			let source = at("没有能读这种文件的", graph.AddSourceFilter(&HSTRING::from(path), w!("Source")))?;

			let ears = [Some(&grabber), speaker.as_ref()].map(|filter| filter.and_then(|f| pins(f, PINDIR_INPUT, false).into_iter().next()));
			let [seen, heard] = join(&graph, &source, &ears, &[Some(&grabber), Some(&sink), speaker.as_ref()])?;
			let picture = if seen {
				let format = at("问不到画面的格式", Format::of(|kind| grabber.cast::<ISampleGrabber>()?.connected_media_type(kind).ok()))?;
				let layout = Layout::of(&format).ok_or(Fault("画面的格式不对", E_FAIL.into()))?;
				let pool = at("画面放不进内存", Pool::new(layout.bytes()))?;
				let (section, room) = pool.address();
				let out = pins(&grabber, PINDIR_OUTPUT, false).into_iter().next().zip(pins(&sink, PINDIR_INPUT, false).into_iter().next()).ok_or(Fault("取样过滤器不对", E_FAIL.into()))?;
				at("取样过滤器连不上", graph.ConnectDirect(&out.0, &out.1, None))?;
				let shape = shape(&grabber).unwrap_or((layout.width, layout.height));
				screen.lock().to = Some((layout, pool));
				Some(Picture { section, room, shape })
			} else {
				let _ = graph.RemoveFilter(&grabber);
				let _ = graph.RemoveFilter(&sink);
				None
			};
			if let Some(speaker) = speaker.filter(|_| !heard) {
				let _ = graph.RemoveFilter(&speaker);
			}

			let control: IMediaControl = at("建不了 DirectShow", graph.cast())?;
			let seeking: IMediaSeeking = at("建不了 DirectShow", graph.cast())?;
			let events = at("建不了 DirectShow", graph.cast())?;
			let mut made = Self { volume: if heard { graph.cast().ok() } else { None }, graph, control, seeking, events, playing, screen, length: 0.0, picture };
			made.set_volume(volume);
			at("开始不了", made.control.Pause())?;
			made.cue()?;
			made.length = made.seeking.GetDuration().map_or(0.0, |length| (length as f64 / SECOND).max(0.0));
			Ok(made)
		}
	}

	/// 等第一帧出来。有的解码器接得上，也不报错，就是什么都不给，要当成放不了。
	fn cue(&self) -> std::result::Result<(), Fault> {
		let start = Instant::now();
		if self.picture.is_none() {
			return if at("解不出来", self.settle(CUE))? { Ok(()) } else { Err(Fault("等不到声音", E_FAIL.into())) };
		}
		while !self.screen.wait(0, LIVELY) {
			if let Some(Word::Failed { code, .. }) = self.news() {
				return Err(Fault("解不出来", HRESULT(code).into()));
			}
			if start.elapsed() > CUE {
				return Err(Fault("等不到画面", E_FAIL.into()));
			}
		}
		Ok(())
	}

	/// 等它停稳，返回等到了没有。
	fn settle(&self, most: Duration) -> Result<bool> {
		let mut state = 0;
		// 没有等到也算成功，包装过的接口分不出来。
		let done = unsafe { (Interface::vtable(&self.control).GetState)(Interface::as_raw(&self.control), most.as_millis() as i32, &mut state) };
		done.ok().map(|()| done != VFW_S_STATE_INTERMEDIATE)
	}

	fn play(&self, on: bool) {
		self.playing.store(on, Ordering::SeqCst);
		if let Err(error) = unsafe { if on { self.control.Run() } else { self.control.Pause() } } {
			log(format_args!("借用的解码器：{}不了：{error}", if on { "播放" } else { "暂停" }));
		}
	}

	fn seek(&self, to: f64) {
		let mut to = (to.max(0.0) * SECOND) as i64;
		let before = self.screen.lock().count;
		let done = unsafe { self.seeking.SetPositions(Some(&mut to), AM_SEEKING_AbsolutePositioning.0 as u32, None, AM_SEEKING_NoPositioning.0 as u32) };
		if let Err(error) = done {
			log(format_args!("借用的解码器：拖不了进度：{error}"));
			return;
		}
		// 停着的时候等新的画面出来，接连拖动就不会越积越多。拖到最后面的没有画面。
		if self.playing.load(Ordering::SeqCst) {
			return;
		}
		if self.picture.is_some() {
			self.screen.wait(before, SETTLE);
		} else {
			let _ = self.settle(SETTLE);
		}
	}

	/// 只改自己放出来的声音，从零到一。DirectShow 用百分之一分贝作单位。
	fn set_volume(&self, volume: f64) {
		if let Some(sound) = &self.volume {
			let _ = unsafe { sound.SetVolume((volume.clamp(0.0, 1.0).log10() * 2000.0).max(-10_000.0) as i32) };
		}
	}

	fn position(&self) -> f64 {
		unsafe { self.seeking.GetCurrentPosition() }.map_or(0.0, |at| at as f64 / SECOND)
	}

	/// 用到了哪些过滤器，写进日志，放不好时看得出是哪一个。
	fn names(&self) -> String {
		let all = filters(&self.graph).into_iter().filter_map(|filter| {
			let mut info = FILTER_INFO::default();
			unsafe { filter.QueryFilterInfo(&mut info) }.ok()?;
			drop(std::mem::ManuallyDrop::into_inner(info.pGraph));
			let end = info.achName.iter().position(|&c| c == 0).unwrap_or(info.achName.len());
			Some(String::from_utf16_lossy(&info.achName[..end]))
		});
		all.collect::<Vec<_>>().join("、")
	}

	/// 播完了，或者中途出了错。
	fn news(&self) -> Option<Word> {
		let (mut code, mut first, mut second) = (0, 0, 0);
		let mut news = None;
		while unsafe { self.events.GetEvent(&mut code, &mut first, &mut second, 0) }.is_ok() {
			match code as u32 {
				EC_COMPLETE => news = Some(Word::Ended),
				EC_ERRORABORT | EC_ERRORABORTEX => news = Some(Word::Failed { step: "中途出错".to_owned(), code: first as i32 }),
				_ => {}
			}
			let _ = unsafe { self.events.FreeEventParams(code, first, second) };
		}
		news
	}

	/// 马上没有声音，把文件放开。
	fn close(&self) {
		self.set_volume(0.0);
		let _ = unsafe { self.control.Stop() };
	}
}

/// 把读出来的画面和声音接到 `ears` 的两个入口上，中间要哪些解码器由系统挑。返回各自接上了没有。
///
/// 读文件的可能直接给出画面和声音，也可能只给出原始的内容，要先经过一个拆分的。所以接上一样以后，再看看多出来的过滤器还能给什么。
fn join(graph: &IGraphBuilder, source: &IBaseFilter, ears: &[Option<IPin>; 2], ours: &[Option<&IBaseFilter>]) -> std::result::Result<[bool; 2], Fault> {
	let (mut done, mut tried, mut fault) = ([false, false], Vec::<IPin>::new(), None);
	loop {
		// 读文件的先看，别的按加进来的次序。
		let others = filters(graph).into_iter().filter(|f| !ours.iter().flatten().any(|o| same(o, f)));
		let all: Vec<_> = std::iter::once(source.clone()).chain(others).collect();
		let wanted = ears.iter().zip(done).any(|(ear, done)| ear.is_some() && !done);
		let Some(pin) = all.iter().flat_map(|f| pins(f, PINDIR_OUTPUT, false)).find(|pin| wanted && !tried.contains(pin)) else {
			break;
		};
		let kind = major(&pin);
		for (index, (ear, mine)) in ears.iter().zip([MEDIATYPE_Video, MEDIATYPE_Audio]).enumerate() {
			// 明说是另一样的不用试，字幕之类的试了也接不上。
			let may = kind.is_none_or(|k| k == mine || k == MEDIATYPE_Stream);
			if let Some(ear) = ear.as_ref().filter(|_| may && !done[index]) {
				match unsafe { graph.Connect(&pin, ear) } {
					Ok(()) => {
						done[index] = true;
						break;
					}
					Err(error) => fault = Some(error),
				}
			}
		}
		tried.push(pin);
	}
	if done == [false, false] { Err(Fault("没有合适的解码器", fault.unwrap_or_else(|| E_FAIL.into()))) } else { Ok(done) }
}

/// 播放进程：第一行是要放哪个文件，以后是播放、拖动和音量。输入断开就是不要了。
pub fn serve() -> Result<()> {
	// 崩溃时不弹窗口。
	unsafe { SetErrorMode(SEM_FAILCRITICALERRORS | SEM_NOGPFAULTERRORBOX | SEM_NOOPENFILEERRORBOX) };
	let (sender, orders) = channel();
	std::thread::spawn(move || {
		for line in std::io::stdin().lock().lines().map_while(std::result::Result::ok) {
			if serde_json::from_str::<Order>(&line).is_ok_and(|order| sender.send(order).is_err()) {
				return;
			}
		}
	});
	let Ok(Order::Open { path, volume, act }) = orders.recv() else {
		return Ok(());
	};
	act.opening();
	let graph = match Graph::open(&path, volume, || super::say(&Word::Frame)) {
		Ok(graph) => graph,
		Err(Fault(step, error)) => {
			super::say(&Word::Failed { step: step.to_owned(), code: error.code().0 });
			return Ok(());
		}
	};
	log(format_args!("借用的解码器：经过 {}", graph.names()));
	super::say(&Word::Ready { length: graph.length, sound: graph.volume.is_some(), picture: graph.picture });
	let mut turn = 0;
	loop {
		let playing = graph.playing.load(Ordering::SeqCst);
		match orders.recv_timeout(if playing { LIVELY } else { QUIET }) {
			Ok(first) => {
				// 接连拖动时只做最后一次。
				let (mut play, mut seek, mut volume) = (None, None, None);
				for order in std::iter::once(first).chain(orders.try_iter()) {
					match order {
						Order::Play(on) => play = Some(on),
						Order::Seek(to, number) => seek = Some((to, number)),
						Order::Volume(to) => volume = Some(to),
						Order::Open { .. } => {}
					}
				}
				if let Some(volume) = volume {
					graph.set_volume(volume);
				}
				// 先停再拖，先拖再播。
				if play == Some(false) {
					graph.play(false);
				}
				if let Some((to, number)) = seek {
					act.seeking();
					graph.seek(to);
					turn = number;
				}
				if play == Some(true) {
					graph.play(true);
				}
			}
			Err(RecvTimeoutError::Timeout) => {}
			Err(RecvTimeoutError::Disconnected) => break,
		}
		if let Some(news) = graph.news() {
			super::say(&news);
		}
		let at = graph.position();
		super::say(&Word::At(at, turn));
		act.playing(at);
	}
	graph.close();
	log("借用的解码器：不要了，退出");
	// 第三方的代码还留着线程，挨个卸载反而容易出错。
	unsafe { TerminateProcess(GetCurrentProcess(), 0) }
}

#[cfg(test)]
mod tests {
	use super::*;
	use windows::Win32::Graphics::Imaging::{CLSID_WICImagingFactory, GUID_ContainerFormatJpeg, GUID_WICPixelFormat24bppBGR, IWICImagingFactory, WICBitmapEncoderNoCache};
	use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx, STREAM_SEEK_SET};
	use windows::Win32::UI::Shell::SHCreateMemStream;

	/// 每帧是一张 JPEG 的 AVI：64×48，每秒 25 帧，一共 50 帧。上面三分之一是红的，下面左边四分之一是绿的，其余的蓝色每帧深一点。
	/// 系统自带的过滤器就能放，不用装解码器。
	fn film(draw: impl Fn(u32) -> Vec<u8>) -> Vec<u8> {
		const COUNT: u32 = 50;
		let chunk = |name: &[u8; 4], data: &[u8]| [&name[..], &(data.len() as u32).to_le_bytes(), data, &[0][..data.len() % 2]].concat();
		let list = |kind: &[u8; 4], parts: &[Vec<u8>]| chunk(b"LIST", &[&kind[..], &parts.concat()].concat());
		let words = |words: &[u32]| words.iter().flat_map(|w| w.to_le_bytes()).collect::<Vec<u8>>();
		let frames: Vec<_> = (0..COUNT).map(|n| chunk(b"00dc", &draw(n))).collect();
		let most = WIDTH * HEIGHT * 3;
		let main = words(&[40_000, most * 25, 0, 0x10, COUNT, 0, 1, most, WIDTH, HEIGHT, 0, 0, 0, 0]);
		let mut stream = [&b"vidsMJPG"[..], &words(&[0, 0, 0, 1, 25, 0, COUNT, most, 0, 0])].concat();
		stream.extend([0, 0, 0, 0].into_iter().chain((WIDTH as u16).to_le_bytes()).chain((HEIGHT as u16).to_le_bytes()));
		let format = words(&[40, WIDTH, HEIGHT, 24 << 16 | 1, u32::from_le_bytes(*b"MJPG"), most, 0, 0, 0, 0]);
		let starts = frames.iter().scan(4, |next, frame| Some(std::mem::replace(next, *next + frame.len() as u32)));
		let index: Vec<u8> = starts.zip(&frames).flat_map(|(start, frame)| [&b"00dc"[..], &words(&[0x10, start, frame.len() as u32 - 8])].concat()).collect();
		let head = list(b"hdrl", &[chunk(b"avih", &main), list(b"strl", &[chunk(b"strh", &stream), chunk(b"strf", &format)])]);
		chunk(b"RIFF", &[&b"AVI "[..], &head, &list(b"movi", &frames), &chunk(b"idx1", &index)].concat())
	}

	const WIDTH: u32 = 64;
	const HEIGHT: u32 = 48;

	/// 颜色的分界都在 16 的倍数上，压缩以后不会串到旁边。
	fn drawn(number: u32) -> Vec<u8> {
		let color = |x: u32, y: u32| if y < 16 { [0, 0, 255] } else if x < 16 { [0, 255, 0] } else { [shade(number), 0, 0] };
		let pixels: Vec<u8> = (0..HEIGHT).flat_map(|y| (0..WIDTH).flat_map(move |x| color(x, y))).collect();
		unsafe {
			let wic: IWICImagingFactory = CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER).unwrap();
			let memory = SHCreateMemStream(None).unwrap();
			let encoder = wic.CreateEncoder(&GUID_ContainerFormatJpeg, std::ptr::null()).unwrap();
			encoder.Initialize(&memory, WICBitmapEncoderNoCache).unwrap();
			let (mut frame, mut kind) = (None, GUID_WICPixelFormat24bppBGR);
			encoder.CreateNewFrame(&mut frame, std::ptr::null_mut()).unwrap();
			let frame = frame.unwrap();
			frame.Initialize(None).unwrap();
			frame.SetSize(WIDTH, HEIGHT).unwrap();
			frame.SetPixelFormat(&mut kind).unwrap();
			frame.WritePixels(HEIGHT, WIDTH * 3, &pixels).unwrap();
			frame.Commit().unwrap();
			encoder.Commit().unwrap();
			let mut data = vec![0; 1 << 16];
			let mut read = 0;
			memory.Seek(0, STREAM_SEEK_SET, None).unwrap();
			memory.Read(data.as_mut_ptr().cast(), data.len() as u32, Some(&mut read)).ok().unwrap();
			data.truncate(read as usize);
			data
		}
	}

	fn shade(number: u32) -> u8 {
		(number * 4 + 20) as u8
	}

	struct Shown {
		graph: Graph,
		pool: Pool,
	}

	impl Shown {
		fn open(path: &str) -> Self {
			let graph = Graph::open(path, 0.0, || {}).unwrap_or_else(|Fault(step, error)| panic!("{path}：{step} {error}"));
			let picture = graph.picture.expect("有画面");
			let pool = Pool::open(unsafe { GetCurrentProcess() }, picture.section, picture.room).unwrap();
			println!("{path}：{}，{:.2} 秒，比例 {:?}", graph.names(), graph.length, picture.shape);
			Self { graph, pool }
		}

		/// 等一帧合意的画面，给出它的大小和取颜色的办法。
		fn wait(&mut self, fits: impl Fn(&dyn Fn(u32, u32) -> [u8; 3]) -> bool) -> (u32, u32) {
			let start = Instant::now();
			let mut last = Vec::new();
			while start.elapsed() < Duration::from_secs(30) {
				if let Some((width, height, data)) = self.pool.read() {
					let at = |x: u32, y: u32| unsafe { data.add(((y * width + x) * 4) as usize).cast::<[u8; 3]>().read() };
					if fits(&at) {
						return (width, height);
					}
					last = vec![at(0, 0), at(width / 2, height / 2), at(width - 1, height - 1)];
				}
				std::thread::sleep(Duration::from_millis(2));
			}
			panic!("等不到合意的画面，最后的是 {last:?}");
		}
	}

	#[test]
	fn rows_are_turned_over_and_the_last_column_is_mended() {
		// 每个像素写着自己在第几行第几列，内存里一行比画面宽一个像素。
		let from: Vec<u8> = (0..3u8).flat_map(|y| (0..7u8).flat_map(move |x| [y, x, 0, 0])).collect();
		let seen = |width: u32, upward: bool| {
			let layout = Layout { width, height: 2, stride: 28, rows: 3, upward };
			let mut to = vec![9; layout.bytes()];
			layout.copy(&from, &mut to);
			to.chunks(4).map(|p| (p[0], p[1])).collect::<Vec<_>>()
		};
		assert_eq!(seen(4, false), [(0, 0), (0, 1), (0, 2), (0, 3), (1, 0), (1, 1), (1, 2), (1, 3)]);
		assert_eq!(seen(4, true), [(2, 0), (2, 1), (2, 2), (2, 3), (1, 0), (1, 1), (1, 2), (1, 3)]);
		assert_eq!(seen(6, false)[4..6], [(0, 4), (0, 4)]);
		assert_eq!(seen(1, false), [(0, 0), (1, 0)]);
	}

	#[test]
	fn plays_with_what_the_system_has() {
		unsafe { CoInitializeEx(None, COINIT_MULTITHREADED).ok().unwrap() };
		let path = std::env::temp_dir().join(format!("partita-film-{}.avi", std::process::id()));
		std::fs::write(&path, film(drawn)).unwrap();
		let mut shown = Shown::open(path.to_str().unwrap());
		assert!((shown.graph.length - 2.0).abs() < 0.05, "{}", shown.graph.length);
		// 停在第一帧，上下左右没有颠倒。
		let near = |color: [u8; 3], number: u32| color[0].abs_diff(shade(number)) <= 6 && color[1] < 12 && color[2] < 12;
		let size = shown.wait(|at| at(40, 4)[2] > 240 && at(40, 44)[2] < 12 && at(4, 30)[1] > 240 && at(60, 30)[1] < 12 && near(at(40, 30), 0));
		assert_eq!(size, (64, 48));
		// 停着拖动，也换成那时的画面。
		shown.graph.seek(1.0);
		shown.wait(|at| near(at(40, 30), 25));
		assert!((shown.graph.position() - 1.0).abs() < 0.05);
		shown.graph.seek(0.2);
		shown.wait(|at| near(at(40, 30), 5));
		// 从拖到的地方播到最后。
		shown.graph.seek(1.5);
		shown.graph.play(true);
		let start = Instant::now();
		let ended = loop {
			match shown.graph.news() {
				Some(news) => break news,
				None => std::thread::sleep(Duration::from_millis(10)),
			}
			assert!(start.elapsed() < Duration::from_secs(5), "没有播完");
		};
		assert!(matches!(ended, Word::Ended) && (0.3..1.5).contains(&start.elapsed().as_secs_f64()), "{ended:?} {:?}", start.elapsed());
		shown.wait(|at| near(at(40, 30), 49));
		// 回到开头再播。
		shown.graph.play(false);
		shown.graph.seek(0.0);
		shown.wait(|at| near(at(40, 30), 0));
		// 关掉以后文件就放开了。
		shown.graph.close();
		drop(shown);
		std::fs::remove_file(&path).unwrap();
	}

	#[test]
	fn what_cannot_be_read_is_said_so() {
		unsafe { CoInitializeEx(None, COINIT_MULTITHREADED).ok().unwrap() };
		let path = std::env::temp_dir().join(format!("partita-noise-{}.avi", std::process::id()));
		std::fs::write(&path, [7; 4096]).unwrap();
		assert!(Graph::open(path.to_str().unwrap(), 0.0, || {}).is_err());
		std::fs::remove_file(&path).unwrap();
	}

	/// 接得上，可是一帧都解不出来的，不能一直空着。
	#[test]
	fn a_decoder_that_gives_nothing_has_failed() {
		unsafe { CoInitializeEx(None, COINIT_MULTITHREADED).ok().unwrap() };
		let path = std::env::temp_dir().join(format!("partita-empty-{}.avi", std::process::id()));
		std::fs::write(&path, film(|_| Vec::new())).unwrap();
		let fault = Graph::open(path.to_str().unwrap(), 0.0, || {}).err().expect("没有画面");
		println!("{fault:?}");
		std::fs::remove_file(&path).unwrap();
	}

	/// 用电脑上装着的解码器放 `PARTITA_TEST_MOVIES` 里的每一个文件，要先装有 LAV 之类的。
	#[test]
	#[ignore = "要先装第三方解码器，准备好文件"]
	fn plays_what_the_system_cannot() {
		unsafe { CoInitializeEx(None, COINIT_MULTITHREADED).ok().unwrap() };
		for entry in std::fs::read_dir(std::env::var_os("PARTITA_TEST_MOVIES").expect("没有指明文件夹")).unwrap() {
			let mut shown = Shown::open(entry.unwrap().path().to_str().unwrap());
			assert!(shown.graph.volume.is_some(), "没有声音");
			// 测试视频是蓝底白框，左上角有一块红的，中间的竖条每秒往右走 60 像素。
			let at_second = |second: f64| move |at: &dyn Fn(u32, u32) -> [u8; 3]| {
				let bar = (20.0 + second * 60.0) as u32;
				let light = |c: [u8; 3]| c.iter().all(|&v| v > 190);
				let red = |c: [u8; 3]| c[2] > 180 && c[0] < 90;
				let blue = |c: [u8; 3]| c[0] > 180 && c[2] < 90;
				light(at(157, 1)) && light(at(157, 176)) && light(at(1, 89)) && light(at(313, 89)) && red(at(20, 20)) && blue(at(20, 160)) && light(at(bar + 4, 120)) && blue(at(bar + 20, 120))
			};
			assert_eq!(shown.wait(at_second(0.0)), (314, 178));
			shown.graph.seek(1.48);
			shown.wait(at_second(1.48));
			shown.graph.play(true);
			shown.wait(at_second(2.4));
			shown.graph.play(false);
			shown.graph.close();
		}
	}
}
