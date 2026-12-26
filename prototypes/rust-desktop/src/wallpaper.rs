//! 读取当前静态壁纸，缩放到显示器大小后上传成纹理。

use windows::Win32::Foundation::GENERIC_READ;
use windows::Win32::Graphics::Direct3D11::{D3D11_BIND_SHADER_RESOURCE, D3D11_BOX, D3D11_USAGE_DEFAULT, ID3D11Texture2D};
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_BC7_UNORM;
use windows::Win32::Graphics::Imaging::{
	GUID_WICPixelFormat32bppPBGRA, IWICBitmapSource, IWICImagingFactory, WICBitmapDitherTypeNone, WICBitmapInterpolationModeFant,
	WICBitmapPaletteTypeCustom, WICDecodeMetadataCacheOnDemand, WICRect,
};
use windows::Win32::System::Com::{CLSCTX_ALL, CoCreateInstance, CoTaskMemFree};
use windows::Win32::UI::Shell::{
	DWPOS_CENTER, DWPOS_FIT, DWPOS_SPAN, DWPOS_STRETCH, DWPOS_TILE, DesktopWallpaper, IDesktopWallpaper,
};
use windows::core::{Interface, PCWSTR, Result};

use crate::bc7;
use crate::gpu::{Gpu, Part, Wallpaper};
use crate::metrics::{log, now};
use crate::model::{Fit, Rect, place_wallpaper, wallpaper_split};

/// 每次解码、压缩并上传的行数，必须是 4 的倍数。分条处理可以避免在内存里留一整份。
const STRIP: i32 = 64;

/// 壁纸分成两张时重叠的行数，必须是 4 的倍数。
const OVERLAP: i32 = 4;

pub fn load(gpu: &Gpu, wic: &IWICImagingFactory, monitor: Rect) -> Result<Wallpaper> {
	// 压缩纹理的边长必须是 4 的倍数，多出来的几像素在屏幕外。
	let round = |v: i32| (v + 3) / 4 * 4;
	let (width, height) = (round(monitor.width()), round(monitor.height()));
	// 不压缩的 4K 纹理会让私有内存多 32 MB，因为系统给每张显存纹理都留了同样大的后备空间。
	let create = |first: i32, last: i32| -> Result<(ID3D11Texture2D, i32, i32)> {
		let texture = gpu.create_formatted(DXGI_FORMAT_BC7_UNORM, width, last - first, D3D11_BIND_SHADER_RESOURCE.0 as u32, D3D11_USAGE_DEFAULT, 0, 0)?;
		Ok((texture, first, last))
	};
	let textures = match wallpaper_split(height).filter(|_| gpu.split_wallpaper) {
		Some(rows) => vec![create(0, rows)?, create(rows - OVERLAP, height)?],
		None => vec![create(0, height)?],
	};
	let started = now();
	if let Err(error) = decode(wic, monitor).and_then(|(source, place)| upload(gpu, &textures, (width, height), |top, rows| read(&source, place, top, width, rows))) {
		log(format_args!("壁纸读取失败，改用渐变底图：{error}"));
		upload(gpu, &textures, (width, height), |top, rows| {
			gradient(top, (width, height), rows);
			Ok(())
		})?;
	}
	log(format_args!("壁纸解码、压缩和上传用了 {:.0} 毫秒", (now() - started) * 1000.0));
	let parts = textures.iter().map(|(texture, first, last)| Ok(Part { view: gpu.view(texture)?, first: *first, last: *last })).collect::<Result<_>>()?;
	Ok(Wallpaper { parts, left: monitor.left, top: monitor.top, width, height })
}

fn decode(wic: &IWICImagingFactory, monitor: Rect) -> Result<(IWICBitmapSource, Rect)> {
	unsafe {
		let desktop: IDesktopWallpaper = CoCreateInstance(&DesktopWallpaper, None, CLSCTX_ALL)?;
		let fit = match desktop.GetPosition()? {
			DWPOS_CENTER => Fit::Center,
			DWPOS_TILE => Fit::Tile,
			DWPOS_STRETCH => Fit::Stretch,
			DWPOS_FIT => Fit::Whole,
			DWPOS_SPAN => Fit::Span,
			_ => Fit::Fill,
		};
		let path = desktop.GetWallpaper(None)?;
		let decoder = wic.CreateDecoderFromFilename(PCWSTR(path.0), None, GENERIC_READ, WICDecodeMetadataCacheOnDemand);
		CoTaskMemFree(Some(path.0.cast()));
		let frame = decoder?.GetFrame(0)?;
		let (mut width, mut height) = (0, 0);
		frame.GetSize(&mut width, &mut height)?;
		let place = place_wallpaper((width, height), (monitor.width(), monitor.height()), fit);
		let mut source: IWICBitmapSource = frame.cast()?;
		if (place.width(), place.height()) != (width as i32, height as i32) {
			let scaler = wic.CreateBitmapScaler()?;
			scaler.Initialize(&source, place.width() as u32, place.height() as u32, WICBitmapInterpolationModeFant)?;
			source = scaler.cast()?;
		}
		let converter = wic.CreateFormatConverter()?;
		converter.Initialize(&source, &GUID_WICPixelFormat32bppPBGRA, WICBitmapDitherTypeNone, None, 0.0, WICBitmapPaletteTypeCustom)?;
		log(format_args!("壁纸 {width}×{height}，摆放 {fit:?}，缩放到 {}×{}", place.width(), place.height()));
		Ok((converter.cast()?, place))
	}
}

/// 逐条取像素、压缩、上传。`fill` 按给定的起始行写满一条 BGRA。
fn upload(gpu: &Gpu, textures: &[(ID3D11Texture2D, i32, i32)], (width, height): (i32, i32), mut fill: impl FnMut(i32, &mut [u8]) -> Result<()>) -> Result<()> {
	let pitch = width as usize * 4;
	let packed_pitch = width as usize / 4 * bc7::BLOCK;
	let mut pixels = vec![0u8; pitch * STRIP as usize];
	let mut packed = vec![0u8; packed_pitch * STRIP as usize / 4];
	for top in (0..height).step_by(STRIP as usize) {
		let rows = STRIP.min(height - top);
		let strip = &mut pixels[..pitch * rows as usize];
		strip.fill(0);
		fill(top, strip)?;
		for (rows, output) in strip.chunks_exact(pitch * 4).zip(packed.chunks_exact_mut(packed_pitch)) {
			bc7::encode_rows(rows, width as usize, output);
		}
		for (texture, first, last) in textures {
			let (from, until) = (top.max(*first), (top + rows).min(*last));
			if from < until {
				let to = D3D11_BOX { left: 0, top: (from - first) as u32, front: 0, right: width as u32, bottom: (until - first) as u32, back: 1 };
				let data = &packed[(from - top) as usize / 4 * packed_pitch..];
				unsafe { gpu.context.UpdateSubresource(texture, 0, Some(&to), data.as_ptr().cast(), packed_pitch as u32, 0) };
			}
		}
		// 等这一条传完再传下一条，驱动就能反复用同一小块中转内存，不会攒出一整张图。
		gpu.finish()?;
	}
	Ok(())
}

/// 从壁纸里取出屏幕上 `top` 开始的一条，壁纸没盖到的地方留黑。
fn read(source: &IWICBitmapSource, place: Rect, top: i32, width: i32, strip: &mut [u8]) -> Result<()> {
	let pitch = width * 4;
	let rows = strip.len() as i32 / pitch;
	let Some(part) = place.intersect(Rect::new(0, top, width, rows)) else {
		return Ok(());
	};
	let from = WICRect { X: part.left - place.left, Y: part.top - place.top, Width: part.width(), Height: part.height() };
	let start = ((part.top - top) * pitch + part.left * 4) as usize;
	unsafe { source.CopyPixels(&from, pitch as u32, &mut strip[start..]) }
}

/// 没有壁纸图片时的底图。
fn gradient(top: i32, (width, height): (i32, i32), strip: &mut [u8]) {
	for (i, pixel) in strip.as_chunks_mut::<4>().0.iter_mut().enumerate() {
		let (x, y) = (i as i32 % width, top + i as i32 / width);
		*pixel = [150, (y * 120 / height + 40) as u8, (x * 160 / width) as u8, 255];
	}
}
