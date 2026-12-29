//! 读取当前静态壁纸，上传成纹理：玻璃用的按显示器大小，毛玻璃用的缩小以后再模糊。

use std::sync::mpsc;
use std::time::Duration;

use windows::Win32::Foundation::{E_FAIL, GENERIC_READ};
use windows::Win32::Graphics::Direct3D11::{D3D11_BIND_SHADER_RESOURCE, D3D11_BOX, D3D11_USAGE_DEFAULT};
use windows::Win32::Graphics::Dxgi::Common::{DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_FORMAT_BC7_UNORM};
use windows::Win32::Graphics::Imaging::{
	GUID_WICPixelFormat32bppPBGRA, IWICBitmapSource, IWICImagingFactory, WICBitmapDitherTypeNone, WICBitmapInterpolationModeFant,
	WICBitmapPaletteTypeCustom, WICDecodeMetadataCacheOnDemand, WICRect,
};
use windows::Win32::System::Com::{CLSCTX_ALL, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, CoTaskMemFree, CoUninitialize};
use windows::Win32::System::Registry::{HKEY_CURRENT_USER, RRF_RT_REG_SZ, RegGetValueW};
use windows::Win32::UI::Shell::{
	DWPOS_CENTER, DWPOS_FIT, DWPOS_SPAN, DWPOS_STRETCH, DWPOS_TILE, DesktopWallpaper, IDesktopWallpaper,
};
use windows::core::{Error, HSTRING, Interface, PCWSTR, PWSTR, Result, w};

use crate::bc7;
use crate::gpu::{Gpu, Wallpaper};
use crate::metrics::{log, now};
use crate::model::{Fit, Rect, place_wallpaper};

/// 每次解码、压缩并上传的行数，必须是 4 的倍数。分条处理可以避免在内存里留一整份。
const STRIP: i32 = 64;

/// 缩小以后再模糊这么多像素，放大显示依然平滑。
const BLUR: f64 = 6.0;

/// 壁纸设置要向资源管理器要，它卡住时最多等这么久。
const PATIENCE: Duration = Duration::from_secs(3);

/// 一个显示器上的壁纸怎么摆。
#[derive(Clone, Debug)]
struct Setting {
	/// 空的是纯色。
	path: HSTRING,
	fit: Fit,
	/// 图片没盖到的地方的颜色，BGRA。
	color: [u8; 4],
	/// 图片按这个范围摆，相对显示器左上角。跨区时是全部显示器合起来的范围。
	frame: Rect,
}

/// 摆好了的一张图片，可以一条一条地取。
enum Picture {
	Plain,
	/// 已经缩放到位，相对显示器左上角。
	Placed(IWICBitmapSource, Rect),
	/// 平铺的整张图片：像素、宽、高。
	Tiled(Vec<u8>, i32, i32),
}

/// 现在的壁纸设置，没有变就不用重读图片。
pub fn signature() -> String {
	let read = |key: PCWSTR, name: PCWSTR| {
		let mut text = [0u16; 512];
		let mut size = size_of_val(&text) as u32;
		let found = unsafe { RegGetValueW(HKEY_CURRENT_USER, key, name, RRF_RT_REG_SZ, None, Some(text.as_mut_ptr().cast()), Some(&mut size)) }.is_ok();
		if found { String::from_utf16_lossy(&text[..(size as usize / 2).saturating_sub(1)]) } else { String::new() }
	};
	let desktop = w!(r"Control Panel\Desktop");
	// 系统缓存的当前壁纸，幻灯片换图时只有它会更新。
	let cached = std::env::var_os("APPDATA").map(|folder| std::path::Path::new(&folder).join(r"Microsoft\Windows\Themes\TranscodedWallpaper"));
	let written = cached.and_then(|path| std::fs::metadata(path).ok()?.modified().ok());
	let values = [read(desktop, w!("WallPaper")), read(desktop, w!("WallpaperStyle")), read(desktop, w!("TileWallpaper")), read(w!(r"Control Panel\Colors"), w!("Background"))];
	format!("{}|{written:?}", values.join("|"))
}

/// 和显示器一样大的壁纸，给玻璃折射用，能省内存时横竖对调着存。读不出来时换成渐变。
pub fn load(gpu: &Gpu, wic: &IWICImagingFactory, monitor: Rect) -> Result<Wallpaper> {
	// 压缩纹理的边长必须是 4 的倍数，多出来的几像素在屏幕外。
	let (width, height) = whole(monitor);
	let turned = gpu.turns && turns(width, height);
	picture(gpu, wic, monitor, turned).or_else(|error| {
		log(format_args!("壁纸读取失败，改用渐变底图：{error}"));
		upload(gpu, monitor, turned, |top, rows| {
			gradient(top, (width, height), rows);
			Ok(())
		})
	})
}

fn whole(monitor: Rect) -> (i32, i32) {
	let round = |v: i32| (v + 3) / 4 * 4;
	(round(monitor.width()), round(monitor.height()))
}

/// 横竖对调着存是不是更省。驱动按 512 行一档给纹理留空间，2160 行要按 2560 行算，竖过来的 3840 行只按 4096 行算。
const fn turns(width: i32, height: i32) -> bool {
	const STEP: i32 = 512;
	height * ((width + STEP - 1) / STEP) < width * ((height + STEP - 1) / STEP)
}

/// 和显示器一样大的壁纸，读不出来时返回错误。
pub fn sharp(gpu: &Gpu, wic: &IWICImagingFactory, monitor: Rect) -> Result<Wallpaper> {
	picture(gpu, wic, monitor, false)
}

fn picture(gpu: &Gpu, wic: &IWICImagingFactory, monitor: Rect, turned: bool) -> Result<Wallpaper> {
	let started = now();
	let setting = setting(monitor)?;
	let picture = open(wic, &setting, 1.0)?;
	let width = whole(monitor).0;
	let paper = upload(gpu, monitor, turned, |top, rows| read(&picture, setting.color, top, width, 1.0, rows))?;
	log(format_args!("壁纸解码、压缩和上传用了 {:.0} 毫秒{}", (now() - started) * 1000.0, if turned { "，横竖对调着存" } else { "" }));
	Ok(paper)
}

/// 模糊过的壁纸，纹理比屏幕小得多。图片读不出来时返回错误，分区就直接透出壁纸。
pub fn blurred(gpu: &Gpu, wic: &IWICImagingFactory, monitor: Rect, radius: f64) -> Result<Wallpaper> {
	let started = now();
	let scale = blur_scale(radius);
	let size = |v: i32| (f64::from(v) * scale).ceil().max(1.0) as i32;
	let (width, height) = (size(monitor.width()), size(monitor.height()));
	let setting = setting(monitor)?;
	let mut pixels = vec![0u8; (width * height * 4) as usize];
	read(&open(wic, &setting, scale)?, setting.color, 0, width, scale, &mut pixels)?;
	soften(&mut pixels, width as usize, BLUR as usize);
	let texture = gpu.create_formatted(DXGI_FORMAT_B8G8R8A8_UNORM, width, height, D3D11_BIND_SHADER_RESOURCE.0 as u32, D3D11_USAGE_DEFAULT, 0, 0)?;
	unsafe { gpu.context.UpdateSubresource(&texture, 0, None, pixels.as_ptr().cast(), width as u32 * 4, 0) };
	log(format_args!("模糊的壁纸 {width}×{height}，用了 {:.0} 毫秒", (now() - started) * 1000.0));
	let whole = |v: i32| (f64::from(v) / scale).round() as i32;
	Ok(Wallpaper { view: gpu.view(&texture)?, left: monitor.left, top: monitor.top, width: whole(width), height: whole(height), turned: false })
}

/// 模糊得越重缩得越小，最多缩成一半。默认的 6 是八分之一。
pub fn blur_scale(radius: f64) -> f64 {
	(BLUR / (radius * 8.0)).min(0.5)
}

/// 问资源管理器这个显示器的壁纸。
fn setting(monitor: Rect) -> Result<Setting> {
	let (sender, receiver) = mpsc::channel();
	std::thread::spawn(move || {
		let started = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.is_ok();
		let _ = sender.send(ask(monitor));
		if started {
			unsafe { CoUninitialize() };
		}
	});
	receiver.recv_timeout(PATIENCE).unwrap_or_else(|_| Err(Error::new(E_FAIL, "资源管理器没有回答")))
}

fn ask(monitor: Rect) -> Result<Setting> {
	let take = |text: PWSTR| {
		let copy = unsafe { text.to_hstring() };
		unsafe { CoTaskMemFree(Some(text.0.cast())) };
		copy
	};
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
		let color = desktop.GetBackgroundColor().map_or([0, 0, 0, 255], |c| [(c.0 >> 16) as u8, (c.0 >> 8) as u8, c.0 as u8, 255]);
		let mut span = monitor;
		// 占这个显示器最多的那一张。
		let mut best: Option<(i64, HSTRING)> = None;
		for index in 0..desktop.GetMonitorDevicePathCount()? {
			let id = take(desktop.GetMonitorDevicePathAt(index)?);
			// 列表里还有没接上的显示器，它们没有范围。
			let Ok(area) = desktop.GetMonitorRECT(&id).map(|r| Rect { left: r.left, top: r.top, right: r.right, bottom: r.bottom }) else {
				continue;
			};
			if area.is_empty() {
				continue;
			}
			span = span.union(area);
			let shared = area.intersect(monitor).map_or(0, |r| i64::from(r.width()) * i64::from(r.height()));
			if shared > best.as_ref().map_or(0, |b| b.0) {
				best = Some((shared, take(desktop.GetWallpaper(&id)?)));
			}
		}
		let path = match best {
			Some((_, path)) => path,
			None => take(desktop.GetWallpaper(None)?),
		};
		let frame = if fit == Fit::Span { span } else { monitor }.offset(-monitor.left, -monitor.top);
		Ok(Setting { path, fit, color, frame })
	}
}

/// 打开图片，缩放到显示器大小的 `scale` 倍。
fn open(wic: &IWICImagingFactory, setting: &Setting, scale: f64) -> Result<Picture> {
	if setting.path.is_empty() {
		return Ok(Picture::Plain);
	}
	unsafe {
		let frame = wic.CreateDecoderFromFilename(&setting.path, None, GENERIC_READ, WICDecodeMetadataCacheOnDemand)?.GetFrame(0)?;
		let (mut width, mut height) = (0, 0);
		frame.GetSize(&mut width, &mut height)?;
		let mut source: IWICBitmapSource = frame.cast()?;
		let place = if setting.fit == Fit::Tile {
			Rect::new(0, 0, width as i32, height as i32)
		} else {
			let place = place_wallpaper((width, height), (setting.frame.width(), setting.frame.height()), setting.fit).offset(setting.frame.left, setting.frame.top);
			let at = |v: i32| (f64::from(v) * scale).round() as i32;
			Rect::new(at(place.left), at(place.top), at(place.width()).max(1), at(place.height()).max(1))
		};
		if (place.width(), place.height()) != (width as i32, height as i32) {
			let scaler = wic.CreateBitmapScaler()?;
			scaler.Initialize(&source, place.width() as u32, place.height() as u32, WICBitmapInterpolationModeFant)?;
			source = scaler.cast()?;
		}
		let converter = wic.CreateFormatConverter()?;
		converter.Initialize(&source, &GUID_WICPixelFormat32bppPBGRA, WICBitmapDitherTypeNone, None, 0.0, WICBitmapPaletteTypeCustom)?;
		log(format_args!("壁纸 {width}×{height}，摆放 {:?}，缩放到 {}×{}", setting.fit, place.width(), place.height()));
		if setting.fit == Fit::Tile {
			let mut pixels = vec![0u8; (width * height * 4) as usize];
			converter.CopyPixels(std::ptr::null(), width * 4, &mut pixels)?;
			return Ok(Picture::Tiled(pixels, width as i32, height as i32));
		}
		Ok(Picture::Placed(converter.cast()?, place))
	}
}

/// 和显示器一样大的压缩纹理，逐条取像素、压缩、上传。`fill` 按给定的起始行写满一条 BGRA。
fn upload(gpu: &Gpu, monitor: Rect, turned: bool, mut fill: impl FnMut(i32, &mut [u8]) -> Result<()>) -> Result<Wallpaper> {
	let (width, height) = whole(monitor);
	let size = if turned { (height, width) } else { (width, height) };
	// 不压缩的 4K 纹理会让私有内存多 32 MB，因为系统给每张显存纹理都留了同样大的后备空间。
	let texture = gpu.create_formatted(DXGI_FORMAT_BC7_UNORM, size.0, size.1, D3D11_BIND_SHADER_RESOURCE.0 as u32, D3D11_USAGE_DEFAULT, 0, 0)?;
	let mut pixels = vec![0u8; (width * STRIP * 4) as usize];
	let mut swapped = vec![0u8; if turned { pixels.len() } else { 0 }];
	let mut packed = vec![0u8; pixels.len() / 64 * bc7::BLOCK];
	for top in (0..height).step_by(STRIP as usize) {
		let rows = STRIP.min(height - top);
		let strip = &mut pixels[..(width * rows * 4) as usize];
		fill(top, strip)?;
		// 对调以后，这一条是纹理里的一竖条。
		let (strip, across, to) = if turned {
			let swapped = &mut swapped[..strip.len()];
			turn(strip, width as usize, swapped);
			(swapped, rows, Rect::new(top, 0, rows, width))
		} else {
			(strip, width, Rect::new(0, top, width, rows))
		};
		let (pitch, packed_pitch) = (across as usize * 4, across as usize / 4 * bc7::BLOCK);
		for (rows, output) in strip.chunks_exact(pitch * 4).zip(packed.chunks_exact_mut(packed_pitch)) {
			bc7::encode_rows(rows, across as usize, output);
		}
		let to = D3D11_BOX { left: to.left as u32, top: to.top as u32, front: 0, right: to.right as u32, bottom: to.bottom as u32, back: 1 };
		unsafe { gpu.context.UpdateSubresource(&texture, 0, Some(&to), packed.as_ptr().cast(), packed_pitch as u32, 0) };
		// 等这一条传完再传下一条，驱动就能反复用同一小块中转内存，不会攒出一整张图。
		gpu.finish()?;
	}
	Ok(Wallpaper { view: gpu.view(&texture)?, left: monitor.left, top: monitor.top, width, height, turned })
}

/// 把 `width` 宽的一条 BGRA 横竖对调。
fn turn(strip: &[u8], width: usize, swapped: &mut [u8]) {
	let (from, to) = (strip.as_chunks::<4>().0, swapped.as_chunks_mut::<4>().0);
	let rows = from.len() / width;
	for (y, row) in from.chunks_exact(width).enumerate() {
		for (x, pixel) in row.iter().enumerate() {
			to[x * rows + y] = *pixel;
		}
	}
}

/// 取出屏幕上 `top` 开始的一条，图片没盖到的地方是背景颜色。单位是缩小了 `scale` 倍的像素。
fn read(picture: &Picture, color: [u8; 4], top: i32, width: i32, scale: f64, strip: &mut [u8]) -> Result<()> {
	let pitch = width * 4;
	let rows = strip.len() as i32 / pitch;
	strip.as_chunks_mut::<4>().0.fill(color);
	match picture {
		Picture::Plain => {}
		Picture::Placed(source, place) => {
			if let Some(part) = place.intersect(Rect::new(0, top, width, rows)) {
				let from = WICRect { X: part.left - place.left, Y: part.top - place.top, Width: part.width(), Height: part.height() };
				let start = ((part.top - top) * pitch + part.left * 4) as usize;
				unsafe { source.CopyPixels(&from, pitch as u32, &mut strip[start..])? };
				blend(strip, color);
			}
		}
		Picture::Tiled(pixels, wide, high) => {
			tile(pixels, (*wide as usize, *high as usize), top as usize, width as usize, scale, strip);
			blend(strip, color);
		}
	}
	Ok(())
}

/// 图片透明的地方透出背景颜色，图片是预乘过的。
fn blend(pixels: &mut [u8], color: [u8; 4]) {
	for pixel in pixels.as_chunks_mut::<4>().0.iter_mut().filter(|p| p[3] < 255) {
		let left = 255 - u32::from(pixel[3]);
		*pixel = std::array::from_fn(|i| (u32::from(pixel[i]) + (u32::from(color[i]) * left + 127) / 255).min(255) as u8);
	}
}

/// 从左上角起按原尺寸平铺。缩小时一格里的像素取平均。
fn tile(image: &[u8], (wide, high): (usize, usize), top: usize, width: usize, scale: f64, strip: &mut [u8]) {
	let edge = |v: usize| (v as f64 / scale).round() as usize;
	let pixels = image.as_chunks::<4>().0;
	for (i, pixel) in strip.as_chunks_mut::<4>().0.iter_mut().enumerate() {
		let (x, y) = (i % width, top + i / width);
		let (mut sum, mut count) = ([0u32; 4], 0);
		for row in edge(y)..edge(y + 1).max(edge(y) + 1) {
			for column in edge(x)..edge(x + 1).max(edge(x) + 1) {
				let from = pixels[row % high * wide + column % wide];
				(0..4).for_each(|i| sum[i] += u32::from(from[i]));
				count += 1;
			}
		}
		*pixel = sum.map(|v| ((v + count / 2) / count) as u8);
	}
}

/// 高斯模糊，横着竖着各来一遍。边缘外面当作镜像，不会发暗。`reach` 之外的影响小到可以不算。
fn soften(pixels: &mut [u8], width: usize, reach: usize) {
	let spread = reach as f32 / 3.0;
	let weights: Vec<f32> = (0..=reach).map(|d| (-((d * d) as f32) / (2.0 * spread * spread)).exp()).collect();
	let total = weights[0] + 2.0 * weights[1..].iter().sum::<f32>();
	let weights: Vec<f32> = weights.iter().map(|w| w / total).collect();
	let height = pixels.len() / 4 / width;
	let mirror = |at: isize, length: usize| {
		let round = 2 * length as isize;
		let at = at.rem_euclid(round);
		(if at < length as isize { at } else { round - 1 - at }) as usize
	};
	let pass = |from: &[[f32; 3]], length: usize, index: &dyn Fn(usize, usize) -> usize, lines: usize| -> Vec<[f32; 3]> {
		let mut to = vec![[0.0; 3]; from.len()];
		for line in 0..lines {
			for at in 0..length {
				let mut sum = [0.0; 3];
				for offset in -(reach as isize)..=reach as isize {
					let (color, weight) = (from[index(line, mirror(at as isize + offset, length))], weights[offset.unsigned_abs()]);
					(0..3).for_each(|i| sum[i] += color[i] * weight);
				}
				to[index(line, at)] = sum;
			}
		}
		to
	};
	let colors: Vec<[f32; 3]> = pixels.as_chunks::<4>().0.iter().map(|p| [0, 1, 2].map(|i| f32::from(p[i]))).collect();
	let across = pass(&colors, width, &|row, column| row * width + column, height);
	let down = pass(&across, height, &|column, row| row * width + column, width);
	for (pixel, color) in pixels.as_chunks_mut::<4>().0.iter_mut().zip(down) {
		*pixel = [color[0].round() as u8, color[1].round() as u8, color[2].round() as u8, 255];
	}
}

/// 没有壁纸图片时的底图。
fn gradient(top: i32, (width, height): (i32, i32), strip: &mut [u8]) {
	for (i, pixel) in strip.as_chunks_mut::<4>().0.iter_mut().enumerate() {
		let (x, y) = (i as i32 % width, top + i as i32 / width);
		*pixel = [150, (y * 120 / height + 40) as u8, (x * 160 / width) as u8, 255];
	}
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn stronger_blur_uses_a_smaller_picture() {
		assert_eq!([blur_scale(6.0), blur_scale(1.0), blur_scale(12.0)], [0.125, 0.5, 0.0625]);
	}

	#[test]
	fn blur_keeps_flat_colors_and_softens_edges() {
		let mut flat = [40u8, 80, 120, 255].repeat(32 * 20);
		soften(&mut flat, 32, 6);
		assert_eq!(flat, [40u8, 80, 120, 255].repeat(32 * 20));
		let mut split: Vec<u8> = (0..20).flat_map(|_| (0..32).flat_map(|x| if x < 16 { [0, 0, 0, 255] } else { [200, 200, 200, 255] })).collect();
		soften(&mut split, 32, 6);
		let row: Vec<u8> = split.as_chunks::<4>().0[32 * 10..32 * 11].iter().map(|p| p[0]).collect();
		assert!(row.is_sorted(), "从暗到亮逐渐过渡：{row:?}");
		assert_eq!((row[0], row[31], row[15] + row[16]), (0, 200, 200));
	}

	#[test]
	fn turned_only_when_it_takes_less_room() {
		// 4K、2K、全高清和带鱼屏横着放都多占，竖着放的显示器本来就省。
		assert_eq!([(3840, 2160), (2560, 1440), (1920, 1080), (3440, 1440)].map(|(w, h)| turns(w, h)), [true; 4]);
		assert_eq!([(2160, 3840), (1440, 2560), (2048, 2048)].map(|(w, h)| turns(w, h)), [false; 3]);
	}

	#[test]
	fn turning_swaps_rows_and_columns() {
		let strip: Vec<u8> = (0u8..6).flat_map(|v| [v, v, v, 255]).collect();
		let mut swapped = vec![0u8; strip.len()];
		turn(&strip, 3, &mut swapped);
		assert_eq!(swapped.as_chunks::<4>().0.iter().map(|p| p[0]).collect::<Vec<_>>(), [0, 3, 1, 4, 2, 5]);
	}

	#[test]
	fn small_pictures_repeat_across_the_screen() {
		let image: Vec<u8> = [10u8, 20, 30, 40].iter().flat_map(|&v| [v, v, v, 255]).collect();
		let mut strip = vec![0u8; 5 * 4];
		tile(&image, (2, 2), 3, 5, 1.0, &mut strip);
		assert_eq!(strip.as_chunks::<4>().0.iter().map(|p| p[0]).collect::<Vec<_>>(), [30, 40, 30, 40, 30]);
		let mut small = vec![0u8; 2 * 4];
		tile(&image, (2, 2), 0, 2, 0.5, &mut small);
		assert_eq!(small.as_chunks::<4>().0[0][0], 25);
	}

	#[test]
	fn see_through_pictures_show_the_background_color() {
		let mut pixels = [0u8, 0, 0, 0, 100, 50, 0, 128];
		blend(&mut pixels, [200, 100, 0, 255]);
		assert_eq!(pixels, [200, 100, 0, 255, 200, 100, 0, 255]);
	}
}
