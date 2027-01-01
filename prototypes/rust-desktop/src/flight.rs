//! 图标沿弧线飞到新的位置：先慢后快再慢，路径向上拱起，中途略微放大。轨迹与 WPF 版 `Native/GlassFlights.cs` 一致。
//!
//! 整段动画一次交给系统的合成器播放，本程序只在起飞和落地时各做一次事，图标再多也不用一帧一帧地推。

use windows::Win32::Graphics::DirectComposition::{IDCompositionAnimation, IDCompositionEffectGroup, IDCompositionSurface, IDCompositionVisual2};
use windows::core::Result;

use crate::gpu::Gpu;
use crate::model::Rect;

/// 飞多久，秒。
pub const DURATION: f64 = 0.52;
/// 同一批图标错开起飞的间隔。
pub const STAGGER: f64 = 0.04;
/// 几个分区依次开始的间隔。
pub const GROUP_STAGGER: f64 = 0.26;
/// 图标四周留给阴影的边距，DIP。
pub const SHADOW: f32 = 10.0;
/// 一段动画拆成几段三次曲线。
const PIECES: usize = 8;

/// 从哪里飞到哪里，都是图标图像在屏幕上的范围。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Flight {
	pub from: Rect,
	pub to: Rect,
	/// 起点看不到这个图标，开头淡入。
	pub fade_in: bool,
	/// 终点看不到，末尾淡出。
	pub fade_out: bool,
	/// 先在原处停多久再起飞，秒。
	pub delay: f64,
}

/// 某一刻图像的中心和大小。
#[derive(Clone, Copy, Debug, PartialEq)]
struct Pose {
	x: f64,
	y: f64,
	width: f64,
	height: f64,
}

fn center(r: Rect) -> (f64, f64) {
	(f64::from(r.left + r.right) / 2.0, f64::from(r.top + r.bottom) / 2.0)
}

/// `area` 正中间一块这么大的范围。
pub const fn centered(area: Rect, width: i32, height: i32) -> Rect {
	Rect::new((area.left + area.right - width) / 2, (area.top + area.bottom - height) / 2, width, height)
}

impl Flight {
	pub const fn new(from: Rect, to: Rect, delay: f64) -> Self {
		Self { from, to, fade_in: false, fade_out: false, delay }
	}

	/// 飞到 `u` 时图像的中心和宽度，屏幕坐标。
	pub fn center_at(&self, u: f32) -> ([f32; 2], f32) {
		let pose = self.along(f64::from(u));
		([pose.x as f32, pose.y as f32], pose.width as f32)
	}

	/// 飞到 `progress` 时的力度，平常是 1。`response` 是快慢对它的影响，百分比。
	///
	/// 看前面一段弧线的平均速度：终点的瞬时速度是零，不能代表落地有多重。
	pub fn energy(&self, progress: f32, scale: f32, response: i16) -> f32 {
		if response == 0 {
			return 1.0;
		}
		let before = (progress - 0.22).max(0.0);
		let ([x, y], [px, py]) = (self.center_at(progress).0, self.center_at(before).0);
		let speed = (x - px).hypot(y - py) / (scale * (progress - before) * DURATION as f32 * 1000.0).max(1.0);
		1.0 + (speed.sqrt().clamp(0.45, 1.65) - 1.0) * f32::from(response) * 0.01
	}

	/// 飞到 `u` 时的样子，`u` 从 0 到 1。
	fn along(&self, u: f64) -> Pose {
		let eased = if u < 0.5 { 4.0 * u.powi(3) } else { 1.0 - (2.0 - 2.0 * u).powi(3) / 2.0 };
		let arc = (std::f64::consts::PI * u).sin();
		let ((x0, y0), (x1, y1)) = (center(self.from), center(self.to));
		let lift = ((x1 - x0).hypot(y1 - y0) * 0.25).min(f64::from(self.from.height()) * 2.5) * arc;
		let size = |from: i32, to: i32| f64::from(to - from).mul_add(eased, f64::from(from)) * 0.15f64.mul_add(arc, 1.0);
		Pose { x: (x1 - x0).mul_add(eased, x0), y: (y1 - y0).mul_add(eased, y0) - lift, width: size(self.from.width(), self.to.width()), height: size(self.from.height(), self.to.height()) }
	}

	fn opacity(&self, u: f64) -> f64 {
		(if self.fade_in { (u / 0.3).min(1.0) } else { 1.0 }) * if self.fade_out { 1.0 - ((u - 0.6) / 0.4).max(0.0) } else { 1.0 }
	}

	/// 会经过的屏幕范围，用来看哪些显示器上有它。
	pub fn reach(&self) -> Rect {
		let both = self.from.union(self.to);
		let most = self.from.width().max(self.to.width()).max(self.from.height()) / 2 + 40;
		Rect { top: both.top - self.from.height() * 5 / 2, ..both }.inflate(most)
	}

	/// 给 `visual` 配上动画。画面里的图标边长是 `size`，四周各留了 `pad`。
	pub fn play(&self, gpu: &Gpu, visual: &IDCompositionVisual2, size: i32, pad: i32) -> Result<()> {
		let (size, pad) = (f64::from(size), f64::from(pad));
		let animate = |value: &dyn Fn(f64) -> f64| -> Result<IDCompositionAnimation> {
			unsafe {
				let animation = gpu.composition.CreateAnimation()?;
				if self.delay > 0.0 {
					animation.AddCubic(0.0, value(0.0) as f32, 0.0, 0.0, 0.0)?;
				}
				for (at, [a, b, c, d]) in pieces(value) {
					animation.AddCubic(self.delay + at, a, b, c, d)?;
				}
				animation.End(self.delay + DURATION, value(1.0) as f32)?;
				Ok(animation)
			}
		};
		let grow = |u: f64| self.along(u).width / size;
		unsafe {
			let scale = gpu.composition.CreateScaleTransform()?;
			let same = self.from.width() == self.to.width() && self.from.height() == self.to.height();
			debug_assert!(same || self.from.width() == self.from.height());
			let across = animate(&grow)?;
			scale.SetScaleX(&across)?;
			scale.SetScaleY(&across)?;
			visual.SetTransform(&scale)?;
			visual.SetOffsetX(&animate(&|u| self.along(u).x - (size / 2.0 + pad) * grow(u))?)?;
			visual.SetOffsetY(&animate(&|u| self.along(u).y - (size / 2.0 + pad) * grow(u))?)?;
			if self.fade_in || self.fade_out {
				let group: IDCompositionEffectGroup = gpu.composition.CreateEffectGroup()?;
				group.SetOpacity(&animate(&|u| self.opacity(u))?)?;
				visual.SetEffect(&group)?;
			}
		}
		Ok(())
	}
}

/// 把 0 到 1 的一段曲线拆成几段三次曲线，每段给出从什么时候开始和按秒算的四个系数。两头的值和斜率都对得上。
fn pieces(value: &dyn Fn(f64) -> f64) -> impl Iterator<Item = (f64, [f32; 4])> {
	const STEP: f64 = 1.0 / PIECES as f64;
	// 只从这一段里面取斜率，折线的拐点正好在分段处时才不会带歪。
	const NEAR: f64 = 1e-4;
	(0..PIECES).map(move |i| {
		let (from, to) = (i as f64 * STEP, (i + 1) as f64 * STEP);
		let (a, b) = (value(from), value(to));
		let (slope_a, slope_b) = ((value(from + NEAR) - a) / NEAR * STEP, (b - value(to - NEAR)) / NEAR * STEP);
		let second = 3.0 * (b - a) - 2.0 * slope_a - slope_b;
		let third = 2.0 * (a - b) + slope_a + slope_b;
		let seconds = STEP * DURATION;
		(from * DURATION, [a, slope_a / seconds, second / seconds.powi(2), third / seconds.powi(3)].map(|v| v as f32))
	})
}

/// 停在屏幕上、等着起飞或者正在飞的一个图标，丢弃时从画面上拿走。
pub struct Sprite {
	parent: IDCompositionVisual2,
	visual: IDCompositionVisual2,
}

impl Sprite {
	pub fn new(gpu: &Gpu, parent: &IDCompositionVisual2, surface: &IDCompositionSurface, flight: &Flight, size: i32, pad: i32) -> Result<Self> {
		unsafe {
			let visual = gpu.composition.CreateVisual()?;
			visual.SetContent(surface)?;
			flight.play(gpu, &visual, size, pad)?;
			// 没有参照时，真是放到最下面：和正式版一样，后起飞的从先起飞的下面过去。
			parent.AddVisual(&visual, true, None)?;
			Ok(Self { parent: parent.clone(), visual })
		}
	}
}

impl Drop for Sprite {
	fn drop(&mut self) {
		let _ = unsafe { self.parent.RemoveVisual(&self.visual) };
	}
}

#[cfg(test)]
mod tests {
	use super::*;

	const FLIGHT: Flight = Flight::new(Rect::new(100, 900, 72, 72), Rect::new(1500, 300, 48, 48), 0.0);

	/// 合成器在 `u` 这一刻会算出的值。
	fn played(value: &dyn Fn(f64) -> f64, u: f64) -> f64 {
		let t = u * DURATION;
		let (at, [a, b, c, d]) = pieces(value).filter(|p| p.0 <= t).last().unwrap();
		let t = t - at;
		f64::from(d).mul_add(t, f64::from(c)).mul_add(t, f64::from(b)).mul_add(t, f64::from(a))
	}

	#[test]
	fn starts_and_lands_exactly() {
		for (u, rect) in [(0.0, FLIGHT.from), (1.0, FLIGHT.to)] {
			let pose = FLIGHT.along(u);
			assert!((pose.x - center(rect).0).abs() < 1e-6 && (pose.y - center(rect).1).abs() < 1e-6 && (pose.width - f64::from(rect.width())).abs() < 1e-6);
		}
		// 中途在直线上方，而且比两头都大。
		let middle = FLIGHT.along(0.5);
		assert!((middle.y - (630.0 - 72.0 * 2.5)).abs() < 1e-6 && (middle.width - 60.0 * 1.15).abs() < 1e-6);
	}

	#[test]
	fn cubic_pieces_follow_the_arc() {
		let checks: [(&dyn Fn(f64) -> f64, f64); 3] = [(&|u| FLIGHT.along(u).x, 0.5), (&|u| FLIGHT.along(u).y, 0.5), (&|u| FLIGHT.along(u).width, 0.1)];
		for (value, most) in checks {
			let worst = (0..=200).map(|i| f64::from(i) / 200.0).map(|u| (played(value, u) - value(u)).abs()).fold(0.0, f64::max);
			assert!(worst < most, "最大差 {worst}");
		}
	}

	#[test]
	fn the_whole_path_is_in_reach() {
		let reach = FLIGHT.reach();
		for i in 0..=100 {
			let pose = FLIGHT.along(f64::from(i) / 100.0);
			let half = pose.width as i32 / 2 + 1;
			assert!(reach.encloses(Rect { left: pose.x as i32 - half, top: pose.y as i32 - half, right: pose.x as i32 + half, bottom: pose.y as i32 + half }));
		}
	}

	#[test]
	fn hidden_ends_fade() {
		let shy = Flight { fade_in: true, fade_out: true, ..FLIGHT };
		assert_eq!([0.0, 0.15, 0.5, 1.0].map(|u| (shy.opacity(u) * 100.0).round() as i32), [0, 50, 100, 0]);
	}
}
