//! 解码图片和 PDF 的一页，得到透明度已经乘进颜色的像素。

use std::fs::File;

use windows::Data::Pdf::{PdfDocument, PdfPageRenderOptions};
use windows::Graphics::Imaging::{BitmapAlphaMode, BitmapDecoder, BitmapPixelFormat, BitmapTransform, ColorManagementMode, ExifOrientationMode};
use windows::Storage::Streams::{IRandomAccessStream, InMemoryRandomAccessStream};
use windows::Win32::Foundation::{E_NOTIMPL, HANDLE, STG_E_ACCESSDENIED, STG_E_INVALIDFUNCTION};
use windows::Win32::Graphics::Imaging::{
	CLSID_WICImagingFactory, GUID_WICPixelFormat32bppPBGRA, IWICBitmapFrameDecode, IWICBitmapSource, IWICImagingFactory, WICBitmapDitherTypeNone, WICBitmapInterpolationModeFant, WICBitmapPaletteTypeCustom,
	WICDecodeMetadataCacheOnDemand,
};
use windows::Win32::Storage::FileSystem::ReadFile;
use windows::Win32::System::Com::{
	CLSCTX_INPROC_SERVER, CoCreateInstance, ISequentialStream_Impl, IStream, IStream_Impl, LOCKTYPE, STATFLAG, STATSTG, STGC, STGTY_STREAM, STREAM_SEEK, STREAM_SEEK_CUR, STREAM_SEEK_END, STREAM_SEEK_SET,
};
use windows::Win32::System::IO::{OVERLAPPED, OVERLAPPED_0, OVERLAPPED_0_0};
use windows::Win32::System::WinRT::{BSOS_DEFAULT, CreateRandomAccessStreamOverStream};
use windows::Win32::UI::Shell::SHCreateMemStream;
use windows::core::{Interface, Ref, Result, implement};

use super::{Ask, Kind, LONGEST_EDGE, Reply, SPAN, Status, decode};

/// 图片每条边最长多少，一共最多多少像素。
const LONGEST_SIDE: u32 = 32_768;
const MOST_PIXELS: u64 = 40_000_000;

pub struct Bitmap {
	pub width: u32,
	pub height: u32,
	pub pixels: Vec<u8>,
}

fn fits(width: u32, height: u32) -> bool {
	(1..=LONGEST_SIDE).contains(&width) && (1..=LONGEST_SIDE).contains(&height) && u64::from(width) * u64::from(height) <= MOST_PIXELS
}

/// 缩到最长的边不超过 `edge`，不放大。
fn scaled(width: u32, height: u32, edge: u32) -> (u32, u32) {
	let scale = (f64::from(edge) / f64::from(width.max(height))).min(1.0);
	let size = |side: u32| ((f64::from(side) * scale).round() as u32).max(1);
	(size(width), size(height))
}

pub fn factory() -> Result<IWICImagingFactory> {
	unsafe { CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER) }
}

fn pixels(factory: &IWICImagingFactory, frame: &IWICBitmapFrameDecode, edge: u32) -> Result<Bitmap> {
	let (mut width, mut height) = (0, 0);
	unsafe {
		frame.GetSize(&mut width, &mut height)?;
		if !fits(width, height) {
			return Err(windows::Win32::Foundation::E_INVALIDARG.into());
		}
		let (width, height) = scaled(width, height, edge);
		let scaler = factory.CreateBitmapScaler()?;
		scaler.Initialize(frame, width, height, WICBitmapInterpolationModeFant)?;
		let converter = factory.CreateFormatConverter()?;
		converter.Initialize(&scaler, &GUID_WICPixelFormat32bppPBGRA, WICBitmapDitherTypeNone, None, 0.0, WICBitmapPaletteTypeCustom)?;
		let mut pixels = vec![0; (width * height * 4) as usize];
		converter.cast::<IWICBitmapSource>()?.CopyPixels(std::ptr::null(), width * 4, &mut pixels)?;
		Ok(Bitmap { width, height, pixels })
	}
}

/// 解开一张图片，最长的边不超过 `edge`。
pub fn shrunk(data: &[u8], edge: u32) -> Result<Bitmap> {
	unsafe {
		let factory = factory()?;
		let stream = SHCreateMemStream(Some(data)).ok_or_else(windows::core::Error::from_thread)?;
		let decoder = factory.CreateDecoderFromStream(&stream, std::ptr::null(), WICDecodeMetadataCacheOnDemand)?;
		pixels(&factory, &decoder.GetFrame(0)?, edge)
	}
}

/// 图标文件里最大的一张，不要超过 256 像素的。
pub fn icon(file: &File, length: u64) -> std::io::Result<Reply> {
	if length > 4 << 20 {
		return Ok(Reply::info(Status::TooLarge));
	}
	let bitmap = unsafe {
		let factory = factory()?;
		let decoder = factory.CreateDecoderFromStream(&stream(file, length), std::ptr::null(), WICDecodeMetadataCacheOnDemand)?;
		let mut best: Option<(u32, IWICBitmapFrameDecode)> = None;
		for index in 0..decoder.GetFrameCount()? {
			let Ok(frame) = decoder.GetFrame(index) else {
				continue;
			};
			let (mut width, mut height) = (0, 0);
			frame.GetSize(&mut width, &mut height)?;
			if (1..=256).contains(&width) && (1..=256).contains(&height) && best.as_ref().is_none_or(|(area, _)| width * height > *area) {
				best = Some((width * height, frame));
			}
		}
		match best {
			Some((_, frame)) => pixels(&factory, &frame, 256)?,
			None => return Ok(Reply::info(Status::Invalid)),
		}
	};
	Ok(Reply { kind: Kind::Image, width: bitmap.width, height: bitmap.height, source: (bitmap.width, bitmap.height), data: bitmap.pixels, ..Default::default() })
}

/// 用系统的解码器，能读哪些格式看装了什么。按拍摄方向转正，颜色转成屏幕用的。
pub fn image(file: &File, length: u64, edge: u32) -> std::io::Result<Reply> {
	let decoder = BitmapDecoder::CreateAsync(&random(file, length)?)?.join()?;
	let (width, height) = (decoder.OrientedPixelWidth()?, decoder.OrientedPixelHeight()?);
	if !fits(width, height) {
		return Ok(Reply::info(Status::TooLarge));
	}
	let raw = (decoder.PixelWidth()?, decoder.PixelHeight()?);
	let turned = raw.0 != width;
	let scale = (f64::from(edge) / f64::from(width.max(height))).min(1.0);
	let size = |side: u32| ((f64::from(side) * scale).round() as u32).max(1);
	let (across, down) = (size(raw.0), size(raw.1));
	let data = pull(&decoder, (across, down), ExifOrientationMode::RespectExifOrientation, ColorManagementMode::ColorManageToSRgb)?;
	let (across, down) = if turned { (down, across) } else { (across, down) };
	let reply = Reply { kind: Kind::Image, width: across, height: down, source: (width, height), data, ..Default::default() };
	// 会动的只给第一帧。
	Ok(reply.partly(decoder.FrameCount()? > 1))
}

fn pull(decoder: &BitmapDecoder, (width, height): (u32, u32), turn: ExifOrientationMode, color: ColorManagementMode) -> Result<Vec<u8>> {
	let transform = BitmapTransform::new()?;
	transform.SetScaledWidth(width)?;
	transform.SetScaledHeight(height)?;
	let provider = decoder.GetPixelDataTransformedAsync(BitmapPixelFormat::Bgra8, BitmapAlphaMode::Premultiplied, &transform, turn, color)?.join()?;
	Ok(provider.DetachPixelData()?.to_vec())
}

thread_local! {
	/// 系统的 PDF 渲染器画出来是要求的几倍大，画过一次才知道。
	static FACTOR: std::cell::Cell<Option<f32>> = const { std::cell::Cell::new(None) };
}

/// 画 PDF 的一页。系统的渲染器会按主屏的缩放比例放大，先除掉，画出来还大就再缩小。
pub fn page(file: &File, length: u64, ask: &Ask) -> std::io::Result<Reply> {
	if ask.words > 0 {
		return Ok(Reply::info(Status::Unsupported));
	}
	let document = PdfDocument::LoadFromStreamAsync(&random(file, length)?)?.join()?;
	let pages = document.PageCount()?;
	if ask.page >= pages {
		return Ok(Reply::info(Status::Invalid));
	}
	let page = document.GetPage(ask.page)?;
	let size = page.Size()?;
	let render = |factor: f32| -> Result<Option<(BitmapDecoder, u32)>> {
		let ratio = ask.edge as f32 / factor / size.Width.max(size.Height);
		let side = |length: f32| (length * ratio).round().max(1.0) as u32;
		let (width, height) = (side(size.Width), side(size.Height));
		if width > LONGEST_EDGE || height > LONGEST_EDGE {
			return Ok(None);
		}
		let options = PdfPageRenderOptions::new()?;
		options.SetDestinationWidth(width)?;
		options.SetDestinationHeight(height)?;
		let output = InMemoryRandomAccessStream::new()?;
		page.RenderWithOptionsToStreamAsync(&output, &options)?.join()?;
		output.Seek(0)?;
		Ok(Some((BitmapDecoder::CreateAsync(&output)?.join()?, width)))
	};
	let factor = FACTOR.get().unwrap_or_else(primary_scale);
	let mut image = render(factor)?;
	// 放大多少和显示器的缩放比例不完全一样，照第一次画出来的算准，画小了就再画一次。
	if let Some((first, width)) = &image
		&& FACTOR.get().is_none()
	{
		let real = first.PixelWidth()? as f32 / *width as f32;
		FACTOR.set(Some(real.max(0.5)));
		if real < factor * 0.98 && first.PixelWidth()? >= 64 {
			image = render(real)?;
		}
	}
	let Some((image, _)) = image else {
		return Ok(Reply::info(Status::TooLarge));
	};
	let (width, height) = scaled(image.PixelWidth()?, image.PixelHeight()?, ask.edge);
	let data = pull(&image, (width, height), ExifOrientationMode::IgnoreExifOrientation, ColorManagementMode::DoNotColorManage)?;
	let mut sizes = Vec::new();
	if ask.layout {
		let start = ask.page / SPAN * SPAN;
		for index in start..pages.min(start + SPAN) {
			let size = document.GetPage(index)?.Size()?;
			sizes.push((size.Width, size.Height));
		}
	}
	Ok(Reply { kind: Kind::Pdf, pages, width, height, data, sizes, ..Default::default() })
}

fn primary_scale() -> f32 {
	use windows::Win32::Foundation::POINT;
	use windows::Win32::Graphics::Gdi::{MONITOR_DEFAULTTOPRIMARY, MonitorFromPoint};
	use windows::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};
	let (mut x, mut y) = (96, 96);
	let _ = unsafe { GetDpiForMonitor(MonitorFromPoint(POINT::default(), MONITOR_DEFAULTTOPRIMARY), MDT_EFFECTIVE_DPI, &mut x, &mut y) };
	(x as f32 / 96.0).max(1.0)
}

fn random(file: &File, length: u64) -> Result<IRandomAccessStream> {
	unsafe { CreateRandomAccessStreamOverStream(&stream(file, length), BSOS_DEFAULT) }
}

fn stream(file: &File, length: u64) -> IStream {
	Reader { file: decode::handle(file).0 as isize, length, at: Default::default() }.into()
}

/// 已经打开的文件上的只读流，按位置读，不动文件自己的位置。文件由外面关。
#[implement(IStream)]
struct Reader {
	file: isize,
	length: u64,
	at: std::sync::Mutex<u64>,
}

impl ISequentialStream_Impl for Reader_Impl {
	fn Read(&self, buffer: *mut core::ffi::c_void, count: u32, read: *mut u32) -> windows::core::HRESULT {
		let mut at = self.at.lock().unwrap_or_else(|e| e.into_inner());
		let mut total = 0;
		while total < count && *at < self.length {
			let want = u64::from(count - total).min(self.length - *at) as usize;
			let mut place = OVERLAPPED { Anonymous: OVERLAPPED_0 { Anonymous: OVERLAPPED_0_0 { Offset: *at as u32, OffsetHigh: (*at >> 32) as u32 } }, ..Default::default() };
			let mut got = 0;
			let target = unsafe { std::slice::from_raw_parts_mut(buffer.cast::<u8>().add(total as usize), want) };
			if let Err(error) = unsafe { ReadFile(HANDLE(self.file as *mut _), Some(target), Some(&mut got), Some(&mut place)) } {
				return error.code();
			}
			if got == 0 {
				break;
			}
			total += got;
			*at += u64::from(got);
		}
		if !read.is_null() {
			unsafe { *read = total };
		}
		windows::Win32::Foundation::S_OK
	}

	fn Write(&self, _: *const core::ffi::c_void, _: u32, _: *mut u32) -> windows::core::HRESULT {
		STG_E_ACCESSDENIED
	}
}

impl IStream_Impl for Reader_Impl {
	fn Seek(&self, by: i64, origin: STREAM_SEEK, now: *mut u64) -> Result<()> {
		let mut at = self.at.lock().unwrap_or_else(|e| e.into_inner());
		let from = match origin {
			STREAM_SEEK_SET => 0,
			STREAM_SEEK_CUR => *at,
			STREAM_SEEK_END => self.length,
			_ => return Err(STG_E_INVALIDFUNCTION.into()),
		};
		*at = from.checked_add_signed(by).ok_or(STG_E_INVALIDFUNCTION)?;
		if !now.is_null() {
			unsafe { *now = *at };
		}
		Ok(())
	}

	fn SetSize(&self, _: u64) -> Result<()> {
		Err(STG_E_ACCESSDENIED.into())
	}

	fn CopyTo(&self, _: Ref<IStream>, _: u64, _: *mut u64, _: *mut u64) -> Result<()> {
		Err(E_NOTIMPL.into())
	}

	fn Commit(&self, _: &STGC) -> Result<()> {
		Ok(())
	}

	fn Revert(&self) -> Result<()> {
		Ok(())
	}

	fn LockRegion(&self, _: u64, _: u64, _: &LOCKTYPE) -> Result<()> {
		Err(STG_E_INVALIDFUNCTION.into())
	}

	fn UnlockRegion(&self, _: u64, _: u64, _: u32) -> Result<()> {
		Err(STG_E_INVALIDFUNCTION.into())
	}

	fn Stat(&self, stat: *mut STATSTG, _: &STATFLAG) -> Result<()> {
		// 访问方式留 0，就是只读。
		unsafe { *stat = STATSTG { r#type: STGTY_STREAM.0 as u32, cbSize: self.length, ..Default::default() } };
		Ok(())
	}

	fn Clone(&self) -> Result<IStream> {
		let at = *self.at.lock().unwrap_or_else(|e| e.into_inner());
		Ok(Reader { file: self.file, length: self.length, at: at.into() }.into())
	}
}
