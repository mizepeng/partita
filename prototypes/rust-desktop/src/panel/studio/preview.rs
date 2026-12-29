//! 编辑器里的预览：在生成的样图上画一块玻璃，用不到桌面和真实的图标。
//!
//! 样图、玻璃的大小和两个飞入的图标都和 WPF 版 `Native/GlassPreview.cs`、`Views/GlassStudio.xaml.cs` 一样，相当于 200% 缩放。

use windows::Win32::Graphics::Direct3D11::{D3D11_BIND_SHADER_RESOURCE, D3D11_USAGE_DEFAULT};
use windows::core::Result;

use crate::flight::{DURATION, Flight};
use crate::gpu::{DeviceOptions, Gpu, Layer, Panel, Wallpaper, create_device};
use crate::model::{Metrics, Rect};
use crate::motion::{Look, Manner, Motion, Pace, Scene};
use crate::settings::glass::{GlassQuality, GlassStyle, PRESETS};
use crate::skin::Skin;
use crate::snapshot;
use crate::ui::Picture;

pub const WIDTH: i32 = 640;
pub const HEIGHT: i32 = 480;
/// 玻璃四周留给投影的地方。
const MARGIN: i32 = 74;
const SCALE: f32 = 2.0;
/// 会动的是第几张样图，它比画面宽，左右来回移。
const MOVING: usize = 3;
const WIDE: i32 = 960;
/// 动效多久画一次，只有样图在动时多久画一次，秒。
const LIVELY: f64 = 0.016;
const CALM: f64 = 0.033;
/// 缩略图把几个像素并成一个。
const SHRINK: usize = 5;

/// 演示时飞进来的一个图标，位置都是左上角。
struct Arrival {
	from: (i32, i32),
	to: (i32, i32),
	color: [f32; 3],
	/// 晚多久起飞，秒。
	late: f64,
}

const ARRIVALS: [Arrival; 2] = [
	Arrival { from: (-360, 232), to: (214, 214), color: [1.0, 0.45, 0.12], late: 0.0 },
	Arrival { from: (484, 140), to: (336, 214), color: [0.2, 0.74, 1.0], late: 0.1 },
];
const ICON: i32 = 88;

/// 样图里一点的颜色，0～255。
fn color(scene: usize, x: i32, y: i32) -> [f32; 3] {
	match scene {
		1 if x % 32 < 2 || y % 32 < 2 => [229.0, 239.0, 255.0],
		1 => [23.0, 55.0, 117.0],
		2 if x as f32 + y as f32 * 0.45 < 428.0 => [245.0; 3],
		2 => [16.0, 17.0, 26.0],
		_ => sunset(x as f32, y as f32),
	}
}

fn sunset(x: f32, y: f32) -> [f32; 3] {
	const INK: [f32; 3] = [16.0, 23.0, 68.0];
	let mix = |a: [f32; 3], b: [f32; 3], t: f32| std::array::from_fn(|i| a[i] + (b[i] - a[i]) * t);
	let wave = y + 0.36 * x + 64.0 * (x / 117.0 + y / 190.0).sin();
	let sky = mix([62.0, 64.0, 170.0], INK, (wave / 430.0).clamp(0.0, 1.0));
	let sky = mix(sky, [255.0, 107.0, 112.0], (-((wave - 265.0) / 84.0).powi(2)).exp());
	// 海天交界和日轮按像素覆盖率混合，折射放大以后看不到阶梯。
	let sun = (89.0 - (x - 418.0).hypot(y - 154.0)).clamp(0.0, 1.0);
	let sky = mix(sky, [255.0, 196.0, 117.0], sun);
	let sea = ((wave - 316.0) / 1.5 + 0.5).clamp(0.0, 1.0);
	let water = mix([50.0, 218.0, 220.0], INK, 1.0 - (-(wave - 316.0).max(0.0) / 88.0).exp());
	let line = ((wave + 2.0) % 22.0 - 11.0).abs();
	let shine = (1.3 - line).clamp(0.0, 1.0) * (0.26 * (1.0 - sun) * (1.0 - sea) + 0.66 * sea);
	mix(mix(sky, water, sea), [255.0; 3], shine)
}

/// 整张样图，返回宽和从上往下的像素。
fn sample(scene: usize) -> (i32, Vec<u8>) {
	let width = if scene == MOVING { WIDE } else { WIDTH };
	let points = (0..HEIGHT).flat_map(|y| (0..width).map(move |x| (x, y)));
	(width, points.flat_map(|(x, y)| { let [r, g, b] = color(scene, x, y); [b as u8, g as u8, r as u8, 255] }).collect())
}

/// 还没有画出玻璃时先放着的样图。
pub fn blank() -> Picture {
	Picture::new(WIDTH as u32, HEIGHT as u32, sample(0).1)
}

/// 每 `SHRINK`×`SHRINK` 个像素取平均。
fn shrunk(pixels: &[u8], width: usize, height: usize) -> Picture {
	let (w, h) = (width / SHRINK, height / SHRINK);
	let mean = |x: usize, y: usize, c: usize| {
		let sum: usize = (0..SHRINK * SHRINK).map(|i| usize::from(pixels[((y * SHRINK + i / SHRINK) * width + x * SHRINK + i % SHRINK) * 4 + c])).sum();
		((sum + SHRINK * SHRINK / 2) / (SHRINK * SHRINK)) as u8
	};
	Picture::new(w as u32, h as u32, (0..w * h * 4).map(|i| mean(i / 4 % w, i / 4 / w, i % 4)).collect())
}

/// 画一张要的全部情况。
#[derive(Clone, Copy, Debug)]
pub struct Shot {
	pub style: GlassStyle,
	pub quality: GlassQuality,
	pub scene: usize,
	/// 材质自己没有圆角时用这个，DIP。
	pub radius: f32,
}

struct Stage {
	gpu: Gpu,
	papers: [Option<Wallpaper>; 4],
	glass: Layer,
	whole: Layer,
}

impl Stage {
	fn new() -> Result<Self> {
		let options = DeviceOptions::default();
		let (device, context) = create_device(&options)?;
		let gpu = Gpu::new(device, context, &options)?;
		Ok(Self { glass: gpu.create_layer(WIDTH, HEIGHT)?, whole: gpu.create_layer(WIDTH, HEIGHT)?, papers: Default::default(), gpu })
	}

	fn paper(&mut self, scene: usize) -> Result<Wallpaper> {
		if let Some(paper) = &self.papers[scene] {
			return Ok(paper.clone());
		}
		let (width, pixels) = sample(scene);
		let texture = self.gpu.create_texture(width, HEIGHT, D3D11_BIND_SHADER_RESOURCE.0 as u32, D3D11_USAGE_DEFAULT, 0)?;
		unsafe { self.gpu.context.UpdateSubresource(&texture, 0, None, pixels.as_ptr().cast(), width as u32 * 4, 0) };
		let paper = Wallpaper { view: self.gpu.view(&texture)?, left: 0, top: 0, width, height: HEIGHT, turned: false };
		self.papers[scene] = Some(paper.clone());
		Ok(paper)
	}

	/// 从样图的 `left` 处画起。
	fn draw(&mut self, shot: &Shot, left: i32, look: &Look) -> Result<Vec<u8>> {
		let paper = self.paper(shot.scene)?;
		self.gpu.quality = shot.quality;
		let radius = if shot.style.radius < 0 { shot.radius } else { f32::from(shot.style.radius) };
		let metrics = Metrics { margin: MARGIN, radius: radius * SCALE, ..Metrics::new(SCALE) };
		let skin = Skin { material: shot.style, ..Skin::DEMO };
		let bounds = Rect::new(left + MARGIN, MARGIN, WIDTH - 2 * MARGIN, HEIGHT - 2 * MARGIN);
		self.gpu.draw_glass(&self.glass, &Panel { bounds, metrics, skin: &skin }, &paper, None, look)?;
		let all = Rect::new(0, 0, WIDTH, HEIGHT);
		self.gpu.draw_layer(&self.whole, &paper.view, (paper.width, HEIGHT), (-left, 0), all);
		self.gpu.draw_layer(&self.whole, &self.glass.view, (WIDTH, HEIGHT), (0, 0), all);
		snapshot::read(&self.gpu, &self.whole)
	}
}

#[derive(Default)]
pub struct Preview {
	stage: Option<Stage>,
	motion: Motion,
	/// 鼠标在画面里的位置，不在上面时为空。
	pointer: Option<[f32; 2]>,
	/// 点了还没有散开的一下。
	pressed: Option<[f32; 2]>,
	/// 下一张画面里要重新演示图标飞入。
	replay: bool,
	/// 还没落地的图标，和什么时候落。
	coming: Vec<(f64, Flight, [f32; 3])>,
}

impl Preview {
	pub const fn point(&mut self, at: Option<[f32; 2]>) {
		self.pointer = at;
	}

	pub const fn press(&mut self, at: [f32; 2]) {
		self.pressed = Some(at);
	}

	/// 演示两个图标先后飞进来落下。
	pub const fn replay(&mut self) {
		self.replay = true;
	}

	fn stage(&mut self) -> Result<&mut Stage> {
		if self.stage.is_none() {
			self.stage = Some(Stage::new()?);
		}
		Ok(self.stage.as_mut().expect("刚建好"))
	}

	/// 画现在这一刻，返回画面和隔多久要再画，静止了就没有后一项。`active` 是窗口在前台，`animated` 是系统开着动画效果。
	pub fn frame(&mut self, shot: &Shot, active: bool, animated: bool, at: f64) -> Result<(Picture, Option<f64>)> {
		let manner = Manner { style: shot.style, detail: Pace::new(&shot.quality, animated, false, false).detail };
		let still = manner.detail == crate::motion::Detail::Still;
		let moving = shot.scene == MOVING && active && !still;
		let left = if moving { (160.0 + 159.0 * (at * 0.85).sin()) as i32 } else { 0 };
		let scene = Scene { manner, scale: SCALE, outer: Rect::new(0, 0, WIDTH, HEIGHT), over: self.pointer.is_some(), pointer: self.pointer, ..Default::default() };
		if still {
			self.coming.clear();
			(self.replay, self.pressed) = (false, None);
		} else {
			// 先让动效知道现在的材质，下面几样要看它有没有开。
			self.motion.look(&scene, at);
		}
		if let Some(point) = self.pressed.take() {
			self.motion.press(point, at, SCALE);
		}
		if std::mem::take(&mut self.replay) {
			self.motion.settle();
			self.coming.clear();
			for Arrival { from, to, color, late } in ARRIVALS {
				let flight = Flight::new(Rect::new(from.0, from.1, ICON, ICON), Rect::new(to.0, to.1, ICON, ICON), 0.0);
				self.motion.fly(flight, at + late, color);
				self.coming.push((at + late + DURATION, flight, color));
			}
		}
		for (lands, flight, color) in self.coming.extract_if(.., |c| c.0 <= at) {
			let impact = flight.energy(1.0, SCALE, shot.style.velocity_response);
			self.motion.touch_down(flight.center_at(1.0).0, ICON as f32, impact, color, lands, SCALE);
		}
		let (look, running) = self.motion.look(&scene, at);
		let running = running || !self.coming.is_empty();
		let drawn = self.stage().and_then(|s| s.draw(shot, left, &look));
		if drawn.is_err() {
			// 下次重新建，显卡可能换过驱动。
			self.stage = None;
		}
		let next = if running { Some(LIVELY) } else { moving.then_some(CALM) };
		drawn.map(|pixels| (Picture::new(WIDTH as u32, HEIGHT as u32, pixels), next))
	}

	/// 一个预设的缩略图，固定用标准画质。
	pub fn thumbnail(&mut self, preset: usize, radius: f32) -> Result<Picture> {
		let shot = Shot { style: PRESETS[preset], quality: GlassQuality::STANDARD, scene: 0, radius };
		let pixels = self.stage()?.draw(&shot, 0, &Look::default())?;
		Ok(shrunk(&pixels, WIDTH as usize, HEIGHT as usize))
	}
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn grid_and_contrast_have_hard_edges() {
		assert_eq!([color(1, 33, 100), color(1, 34, 65)], [[229.0, 239.0, 255.0]; 2]);
		assert_eq!(color(1, 34, 66), [23.0, 55.0, 117.0]);
		assert_eq!((color(2, 427, 0), color(2, 428, 0)), ([245.0; 3], [16.0, 17.0, 26.0]));
	}

	#[test]
	fn sun_is_golden_and_sea_is_below() {
		let [r, g, b] = color(0, 430, 100);
		assert!(r > 250.0 && (190.0..225.0).contains(&g) && b < 175.0, "{r} {g} {b}");
		let [r, g, b] = color(0, 100, 300);
		assert!(g > r && b > r, "{r} {g} {b}");
	}

	#[test]
	fn samples_are_opaque_and_the_moving_one_is_wider() {
		for (scene, width) in [(0, WIDTH), (1, WIDTH), (2, WIDTH), (MOVING, WIDE)] {
			let (w, pixels) = sample(scene);
			assert_eq!((w, pixels.len()), (width, (width * HEIGHT * 4) as usize));
			assert!(pixels.iter().skip(3).step_by(4).all(|&a| a == 255));
		}
	}

	#[test]
	fn thumbnails_average_blocks() {
		let pixels: Vec<u8> = (0..10 * 5).flat_map(|i| if i % 10 < 5 { [10, 20, 30, 255] } else { [if i / 10 == 0 { 100 } else { 0 }, 0, 0, 255] }).collect();
		let small = shrunk(&pixels, 10, 5);
		assert_eq!((small.width, small.height, small.pixels), (2, 1, vec![10, 20, 30, 255, 20, 0, 0, 255]));
	}
}
