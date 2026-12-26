//! 测试用的动态壁纸。用系统的合成对象画，和真实的壁纸窗口走同一套取景接口，不用显示在屏幕上。

use windows::Foundation::TimeSpan;
use windows::System::DispatcherQueueController;
use windows::UI::Color;
use windows::UI::Composition::{AnimationIterationBehavior, CompositionEasingFunction, Compositor, Visual};
use windows::Win32::Foundation::RECT;
use windows::Win32::Graphics::Direct3D11::ID3D11DeviceContext1;
use windows::Win32::System::WinRT::{CreateDispatcherQueueController, DQTAT_COM_NONE, DQTYPE_THREAD_CURRENT, DispatcherQueueOptions};
use windows::core::{Interface, Result, h};
use windows_numerics::Vector2;

use crate::gpu::{Gpu, Layer};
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
