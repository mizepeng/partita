//! 测试用的动态壁纸。用系统的合成对象画，和真实的壁纸窗口走同一套取景接口，不用显示在屏幕上。

use windows::Foundation::TimeSpan;
use windows::System::DispatcherQueueController;
use windows::UI::Color;
use windows::UI::Composition::{AnimationIterationBehavior, CompositionEasingFunction, Compositor, Visual};
use windows::Win32::Foundation::RECT;
use windows::Win32::Graphics::Direct3D11::{D3D11_BIND_SHADER_RESOURCE, D3D11_USAGE_DEFAULT, ID3D11DeviceContext1};
use windows::Win32::Graphics::Dxgi::Common::{DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_FORMAT_R16G16B16A16_FLOAT};
use windows::Win32::System::WinRT::{CreateDispatcherQueueController, DQTAT_COM_NONE, DQTYPE_THREAD_CURRENT, DispatcherQueueOptions};
use windows::core::{Interface, Result, h};
use windows_numerics::Vector2;

use crate::gpu::{Gpu, Layer, Wallpaper};
use crate::live::Source;
use crate::model::Rect;

const BACKGROUND: [u8; 3] = [30, 90, 160];
const BARS: i32 = 8;

/// 从左到右几根竖条的位置和颜色。
fn bars((width, height): (i32, i32)) -> impl Iterator<Item = (Rect, [u8; 3])> {
	(0..BARS).map(move |i| (Rect::new(i * width / BARS, 0, width / BARS * 2 / 5, height), [230, 60 + i as u8 * 20, 200 - i as u8 * 20]))
}

pub struct Film {
	pub visual: Visual,
	_compositor: Compositor,
	_queue: DispatcherQueueController,
}

impl Film {
	/// 在当前线程建画面，之后这个线程要一直处理消息。会动时每根竖条不停地滑到下一根的位置，每两秒一趟。
	pub fn new(screen: (i32, i32), source: Source) -> Result<Self> {
		let options = DispatcherQueueOptions { dwSize: size_of::<DispatcherQueueOptions>() as u32, threadType: DQTYPE_THREAD_CURRENT, apartmentType: DQTAT_COM_NONE };
		let queue = unsafe { CreateDispatcherQueueController(options)? };
		let compositor = Compositor::new()?;
		let block = |r: Rect, color: [u8; 3]| {
			let visual = compositor.CreateSpriteVisual()?;
			visual.SetSize(Vector2 { x: r.width() as f32, y: r.height() as f32 })?;
			visual.SetBrush(&compositor.CreateColorBrushWithColor(Color { A: 255, R: color[0], G: color[1], B: color[2] })?)?;
			Result::Ok(visual)
		};
		let root = block(Rect::new(0, 0, screen.0, screen.1), BACKGROUND)?;
		for (r, color) in bars(screen) {
			let bar = block(r, color)?;
			let from = r.left as f32;
			if source != Source::Still {
				let slide = compositor.CreateScalarKeyFrameAnimation()?;
				let even: CompositionEasingFunction = if source == Source::Sixty {
					compositor.CreateStepEasingFunctionWithStepCount(120)?.cast()?
				} else {
					compositor.CreateLinearEasingFunction()?.cast()?
				};
				slide.InsertKeyFrameWithEasingFunction(0.0, from, &even)?;
				slide.InsertKeyFrameWithEasingFunction(1.0, from + (screen.0 / BARS) as f32, &even)?;
				slide.SetDuration(TimeSpan { duration: 20_000_000 })?;
				slide.SetIterationBehavior(AnimationIterationBehavior::Forever)?;
				bar.StartAnimation(h!("Offset.X"), &slide)?;
			} else {
				bar.SetOffset(windows_numerics::Vector3 { x: from, y: 0.0, z: 0.0 })?;
			}
			root.Children()?.InsertAtTop(&bar)?;
		}
		Ok(Self { visual: root.cast()?, _compositor: compositor, _queue: queue })
	}
}

/// 直接画出不动时的画面，用来和取景得到的比较。
pub fn paint(gpu: &Gpu, screen: (i32, i32)) -> Result<Layer> {
	let layer = gpu.create_layer(screen.0, screen.1)?;
	let context: ID3D11DeviceContext1 = gpu.context.cast()?;
	for (r, color) in std::iter::once((Rect::new(0, 0, screen.0, screen.1), BACKGROUND)).chain(bars(screen)) {
		let [red, green, blue] = color.map(|c| f32::from(c) / 255.0);
		let area = RECT { left: r.left, top: r.top, right: r.right, bottom: r.bottom };
		unsafe { context.ClearView(&layer.target, &[red, green, blue, 1.0], Some(&[area])) };
	}
	Ok(layer)
}

/// 自动检查时代替屏幕画面的一张：斜的彩色条纹，折射和模糊都看得出来。`hdr` 是存成 HDR 显示器那样的浮点格式，换算以后和普通的一样。
pub fn stripes(gpu: &Gpu, place: Rect, hdr: bool) -> Result<Wallpaper> {
	let (width, height) = (place.width() / 2, place.height() / 2);
	let stripe = |x: i32, y: i32| if (x + y) / 24 % 2 == 0 { [(x * 200 / width) as u8 + 40, 90, (y * 200 / height) as u8 + 30, 255] } else { [230, 200, 120, 255] };
	let pixels = (0..height).flat_map(|y| (0..width).flat_map(move |x| stripe(x, y)));
	let (format, size, bytes) = if hdr {
		// 蓝绿红透明换成红绿蓝透明。
		let halves: Vec<u8> = pixels.collect::<Vec<u8>>().as_chunks::<4>().0.iter().flat_map(|&[b, g, r, _]| [half(bright(r)), half(bright(g)), half(bright(b)), half(1.0)]).flat_map(u16::to_le_bytes).collect();
		(DXGI_FORMAT_R16G16B16A16_FLOAT, 8, halves)
	} else {
		(DXGI_FORMAT_B8G8R8A8_UNORM, 4, pixels.collect())
	};
	let texture = gpu.create_formatted(format, width, height, D3D11_BIND_SHADER_RESOURCE.0 as u32, D3D11_USAGE_DEFAULT, 0, 0)?;
	unsafe { gpu.context.UpdateSubresource(&texture, 0, None, bytes.as_ptr().cast(), width as u32 * size, 0) };
	Ok(Wallpaper { hdr, ..Wallpaper::new(gpu.view(&texture)?, place) })
}

/// 着色器会把多亮的一点换算成 `value`。算法反过来就是 `LiquidGlass.hlsl` 里的 `hdr`。
fn bright(value: u8) -> f32 {
	let value = f32::from(value) / 255.0;
	let linear = if value <= 0.04045 { value / 12.92 } else { ((value + 0.055) / 1.055).powf(2.4) };
	linear / (1.0 - 0.33 * linear)
}

/// 半精度的浮点数，只用来存 0 到几之间的亮度，太小的当成 0。
const fn half(value: f32) -> u16 {
	let bits = value.to_bits() + 0x1000;
	if bits >> 23 < 113 { 0 } else { ((bits >> 13) - (112 << 10)) as u16 }
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn halves_keep_brightness() {
		assert_eq!([half(0.0), half(0.5), half(1.0), half(1.5), half(1e-9)], [0, 0x3800, 0x3C00, 0x3E00, 0]);
		assert_eq!(bright(0), 0.0);
		assert!((bright(255) - 1.0 / 0.67).abs() < 1e-5);
	}

	#[test]
	fn bright_undoes_what_the_shader_does() {
		for value in [1u8, 10, 40, 90, 200, 255] {
			let c = bright(value);
			let c = c / (1.0 + 0.33 * c);
			let shown = if c < 0.003_130_8 { 12.92 * c } else { 1.055 * c.powf(1.0 / 2.4) - 0.055 };
			assert!((shown * 255.0 - f32::from(value)).abs() < 0.01, "{value} 变成了 {}", shown * 255.0);
		}
	}
}
