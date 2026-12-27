//! 玻璃的动效：指针光、水波、拖动形变、标签胶囊怎么随时间变化。
//!
//! 公式和参数取自 WPF 版的「标准」材质（`GlassDevice.cs` 的 `GlassHover`、`GlassRipples`，`FenceWindow.Glass.cs`）。
//! 都是纯函数，时间由调用方给，单位秒。坐标相对玻璃画面的左上角，它比分区四周各多出一圈余量。

use crate::model::{Metrics, Point, Rect};

pub type Vec4 = [f32; 4];

/// 同时最多几道水波，着色器里一共留了两组。
pub const WAVES: usize = 12;

const ELASTICITY: f32 = 55.0;
const DAMPING: f32 = 60.0;
const DECAY: f32 = 60.0;

/// 水波从按下到消失。
const RIPPLE_SECONDS: f32 = 1.38 - DECAY * 0.005;
/// 放下文件的波纹。
const LANDING_SECONDS: f32 = 1.6;
const ROLL_SECONDS: f32 = 0.6;
const SLIDE_SECONDS: f32 = 0.25;

/// 鼠标离分区多近时先亮一点，96 DPI 下的像素。
const NEAR_POINTER: f32 = 84.0;
/// 两个分区离多近时互相挡光。
const NEAR_FENCE: f32 = 48.0;

/// 交给着色器的动态参数。和上次画的一样就不用重画。
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Look {
	pub pointer: [f32; 2],
	pub hover: f32,
	/// 形变的横竖两个方向，后两个是没有用到的扫光和出现动画。
	pub travel: Vec4,
	pub landing: Vec4,
	/// 正拖着文件或别的分区停在上面。
	pub target: bool,
	/// 标题栏的范围，隐藏时全是 0。
	pub title: Vec4,
	pub scroll: Vec4,
	/// 鼠标停着的图标：中心、大小、亮度。
	pub icon: Vec4,
	pub tint: [f32; 3],
	/// 鼠标靠近、抬起、卷起的回弹。
	pub elastic: Vec4,
	/// 当前标签的胶囊：左、上、右、下。
	pub capsule: Vec4,
	/// 最近的相邻分区：方向和靠近的程度。
	pub near: Vec4,
	pub waves: [Vec4; WAVES],
	pub wave_count: usize,
}

/// 这一刻分区周围的情况，由调用方按布局算好。
#[derive(Clone, Copy, Debug, Default)]
pub struct Scene {
	pub scale: f32,
	/// 分区左上角的屏幕位置，用来算拖动的速度。
	pub place: (i32, i32),
	/// 鼠标在不在分区上。
	pub over: bool,
	pub pointer: Option<[f32; 2]>,
	/// 鼠标在外面时有多近，0 到 1。
	pub approach: f32,
	pub target: bool,
	pub title: Vec4,
	pub scroll: Vec4,
	pub icon: Vec4,
	pub tint: [f32; 3],
	pub capsule: Vec4,
	pub near: Vec4,
}

/// 移入时轮廓弹起一次再归位，光一直亮到移出。中途反向时接着当时的位置、速度和亮度。
#[derive(Clone, Copy, Debug, Default)]
struct Hover {
	over: bool,
	start: Option<f64>,
	from: f32,
	velocity: f32,
	light: f32,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Lift {
	position: f32,
	velocity: f32,
	light: f32,
	running: bool,
}

fn smooth(x: f32) -> f32 {
	let t = x.clamp(0.0, 1.0);
	t * t * (3.0 - 2.0 * t)
}

fn age(start: f64, at: f64) -> f32 {
	(at - start).max(0.0) as f32
}

impl Hover {
	fn turn(&mut self, over: bool, at: f64) {
		if over != self.over {
			let now = self.sample(at);
			*self = Self { over, start: Some(at), from: now.position, velocity: now.velocity, light: now.light };
		}
	}

	fn sample(&self, at: f64) -> Lift {
		const PEAK: f32 = 0.2;
		const SETTLE: f32 = 0.34;
		let target = if self.over { 1.0 } else { 0.0 };
		let frequency = 14.0 + ELASTICITY * 0.08;
		let decay = if self.over { 7.0 + DAMPING * 0.05 } else { frequency };
		let rest = Lift { light: target, ..Default::default() };
		let Some(t) = self.start.map(|s| age(s, at)).filter(|&t| t < if self.over { PEAK + SETTLE } else { 7.0 / decay }) else {
			return rest;
		};
		let u = (t / 0.16).min(1.0);
		let light = self.light + (target - self.light) * smooth(u);
		if !self.over && self.from == 0.0 && self.velocity == 0.0 {
			return Lift { light, running: u < 1.0, ..rest };
		}
		let offset = self.from - target;
		let v = self.velocity + decay * offset;
		let envelope = (-decay * t).exp();
		let w = if self.over { (frequency * frequency - decay * decay).sqrt() } else { 0.0 };
		let (sin, cos) = (w * t).sin_cos();
		let travel = offset * cos + v * if w > 0.0 { sin / w } else { t };
		let mut position = (target + envelope * travel).clamp(0.0, 1.4);
		let mut velocity = envelope * (v * cos - offset * w * sin - decay * travel);
		if self.over && t > PEAK {
			// 留住第一下弹起的力度，再用两端斜率为零的曲线收回。
			let remaining = 1.0 - (t - PEAK) / SETTLE;
			let weight = smooth(remaining);
			velocity = velocity * weight - position * 6.0 * remaining * (1.0 - remaining) / SETTLE;
			position *= weight;
		}
		Lift { position, velocity, light, running: true }
	}
}

#[derive(Clone, Copy, Debug)]
struct Ripple {
	point: [f32; 2],
	start: f64,
}

/// 一个分区正在进行的动效。
#[derive(Debug, Default)]
pub struct Motion {
	hover: Hover,
	/// 从新到旧。
	ripples: Vec<Ripple>,
	landing: Option<Ripple>,
	pull: [f32; 2],
	velocity: [f32; 2],
	place: Option<(i32, i32)>,
	stepped: f64,
	rolled: Option<f64>,
	/// 标签胶囊从哪里滑过来。
	slide: Option<(Vec4, f64)>,
	pointer: [f32; 2],
}

impl Motion {
	/// 按下鼠标，从这里散开一道水波。
	pub fn press(&mut self, point: [f32; 2], at: f64, scale: f32) {
		self.ripples.retain(|r| age(r.start, at) < RIPPLE_SECONDS);
		let close = |r: &Ripple| {
			let (dx, dy) = (r.point[0] - point[0], r.point[1] - point[1]);
			age(r.start, at) < RIPPLE_SECONDS / WAVES as f32 && dx * dx + dy * dy < (9.0 * scale).powi(2)
		};
		// 同一处点得太密时并到正在起来的那一道。
		if self.ripples.iter().any(close) {
			return;
		}
		if self.ripples.len() == WAVES {
			// 满了就从时间最密的相邻几道里去掉一道，最外圈的留着。
			let gap = |i: usize| self.ripples[i - 1].start - self.ripples[i + 1].start;
			let crowded = (1..WAVES - 1).rev().min_by(|&a, &b| gap(a).total_cmp(&gap(b))).expect("中间总有几道");
			self.ripples.remove(crowded);
		}
		self.ripples.insert(0, Ripple { point, start: at });
	}

	/// 文件放进来，落点有一圈波纹。
	pub const fn land(&mut self, point: [f32; 2], at: f64) {
		self.landing = Some(Ripple { point, start: at });
	}

	/// 开始卷起或展开。
	pub const fn roll(&mut self, at: f64) {
		self.rolled = Some(at);
	}

	/// 换了标签，胶囊从 `from` 滑过去。
	pub fn slide(&mut self, from: Vec4, at: f64) {
		if from != Vec4::default() {
			self.slide = Some((from, at));
		}
	}

	/// 这一刻的样子，以及动效还有没有做完。
	pub fn look(&mut self, scene: &Scene, at: f64) -> (Look, bool) {
		let mut running = self.spring(scene, at);
		self.hover.turn(scene.over, at);
		let lift = self.hover.sample(at);
		running |= lift.running;
		if let Some(pointer) = scene.pointer.filter(|_| scene.over || scene.approach > 0.0) {
			self.pointer = pointer;
		}
		self.rolled.take_if(|s| age(*s, at) >= ROLL_SECONDS);
		let roll = self.rolled.map_or(0.0, |s| {
			let t = age(s, at);
			(t * 28.0).sin() * (-t * 6.0).exp() * ELASTICITY * 0.025
		});
		self.landing.take_if(|r| age(r.start, at) >= LANDING_SECONDS);
		let landing = self.landing.map_or(Vec4::default(), |r| {
			let t = age(r.start, at);
			[r.point[0], r.point[1], t, 75.0 * 0.012 * (-t * (1.0 + DECAY * 0.045)).exp()]
		});
		self.slide.take_if(|s| age(s.1, at) >= SLIDE_SECONDS || scene.capsule == Vec4::default());
		let capsule = self.slide.map_or(scene.capsule, |(from, start)| slid(from, scene.capsule, age(start, at) / SLIDE_SECONDS, scene.scale));
		self.ripples.retain(|r| age(r.start, at) < RIPPLE_SECONDS);
		let mut waves = [Vec4::default(); WAVES];
		for (wave, r) in waves.iter_mut().zip(&self.ripples) {
			*wave = ripple(r.point, age(r.start, at));
		}
		running |= self.rolled.is_some() || self.landing.is_some() || self.slide.is_some() || !self.ripples.is_empty();
		let look = Look {
			pointer: self.pointer,
			hover: lift.light,
			travel: [self.pull[0] * 0.35, self.pull[1] * 0.35, 0.0, 0.0],
			landing,
			target: scene.target,
			title: scene.title,
			scroll: scene.scroll,
			icon: scene.icon,
			tint: scene.tint,
			elastic: [scene.approach, lift.position, roll, 0.0],
			capsule,
			near: scene.near,
			waves,
			wave_count: self.ripples.len(),
		};
		(look, running)
	}

	/// 分区移动时玻璃落在后面一点，停下以后像弹簧一样归位。返回还在不在动。
	fn spring(&mut self, scene: &Scene, at: f64) -> bool {
		// 限制积分的步长，电脑忙的时候也稳定。
		let mut left = age(self.stepped, at).clamp(0.001, 0.05);
		self.stepped = at;
		let moved = self.place.replace(scene.place).map_or((0, 0), |p| (scene.place.0 - p.0, scene.place.1 - p.1));
		if self.pull == [0.0; 2] && self.velocity == [0.0; 2] && moved == (0, 0) {
			return false;
		}
		while left > 0.0 {
			let step = left.min(1.0 / 120.0);
			for i in 0..2 {
				self.velocity[i] += (-self.pull[i] * (190.0 + ELASTICITY * 3.0) - self.velocity[i] * (9.0 + DAMPING * 0.28)) * step;
				self.pull[i] += self.velocity[i] * step;
			}
			left -= step;
		}
		let motion = [moved.0 as f32 / scene.scale, moved.1 as f32 / scene.scale];
		// 一下子跳得很远不是拖动，不变形。
		if motion[0] * motion[0] + motion[1] * motion[1] < 90000.0 {
			for (pull, motion) in self.pull.iter_mut().zip(motion) {
				*pull = (*pull - motion * 0.45).clamp(-22.0, 22.0);
			}
		}
		let square = |v: [f32; 2]| v[0] * v[0] + v[1] * v[1];
		if square(self.pull) < 0.0001 && square(self.velocity) < 0.0004 {
			(self.pull, self.velocity) = ([0.0; 2], [0.0; 2]);
		}
		self.pull != [0.0; 2] || self.velocity != [0.0; 2]
	}
}

/// 一道水波：落点、过了多久、强度。
fn ripple(point: [f32; 2], t: f32) -> Vec4 {
	let envelope = smooth(t / 0.022) * smooth((RIPPLE_SECONDS - t) / (RIPPLE_SECONDS * 0.48));
	[point[0], point[1], t, 64.0 * 0.0135 * envelope * (-(1.1 + DECAY * 0.026) * t).exp()]
}

/// 胶囊滑到一半时的位置，中途左右拉长一点。
fn slid(from: Vec4, to: Vec4, t: f32, scale: f32) -> Vec4 {
	let ease = smooth(t);
	let stretch = (ease * std::f32::consts::PI).sin() * 6.0 * scale;
	let mut at: Vec4 = std::array::from_fn(|i| from[i] + (to[i] - from[i]) * ease);
	at[0] -= stretch;
	at[2] += stretch;
	at
}

/// 鼠标在分区外面多近，贴着边是 1，超出范围是 0，在里面也是 0。
pub fn approach(area: Rect, point: Point, scale: f32) -> f32 {
	let dx = (area.left - point.x).max(point.x - area.right).max(0) as f32;
	let dy = (area.top - point.y).max(point.y - area.bottom).max(0) as f32;
	if dx == 0.0 && dy == 0.0 { 0.0 } else { (1.0 - dx.hypot(dy) / (NEAR_POINTER * scale)).max(0.0) * 0.65 }
}

/// 离得最近的分区在哪个方向、有多近。
pub fn neighbor(index: usize, areas: &[Rect], scale: f32) -> Vec4 {
	let r = areas[index];
	let mut nearest = Vec4::default();
	for o in areas.iter().enumerate().filter(|&(i, _)| i != index).map(|(_, o)| o) {
		let mut dx = ((o.left - r.right).max(0) - (r.left - o.right).max(0)) as f32;
		let mut dy = ((o.top - r.bottom).max(0) - (r.top - o.bottom).max(0)) as f32;
		if dx == 0.0 && dy == 0.0 {
			// 叠在一起时看中心的方向。
			dx = (o.left + o.right - r.left - r.right) as f32;
			dy = (o.top + o.bottom - r.top - r.bottom) as f32;
			let length = dx.hypot(dy);
			if length == 0.0 {
				continue;
			}
			(dx, dy) = (dx / length, dy / length);
		}
		let length = dx.hypot(dy);
		let factor = 1.0 - length / (NEAR_FENCE * scale);
		if factor > nearest[2] {
			nearest = [dx / length, dy / length, factor, 0.0];
		}
	}
	nearest
}

/// 图标的主色。按色相分组，取分量最大的一组求平均，免得黄色加蓝色混成土绿。`pixels` 是预乘透明度的 BGRA。
pub fn main_color(pixels: &[u8]) -> [f32; 3] {
	const HUES: usize = 12;
	let mut bins = [[0.0_f64; 4]; HUES + 1];
	for pixel in pixels.as_chunks::<4>().0.iter().filter(|p| p[3] > 0) {
		let alpha = f64::from(pixel[3]);
		let [b, g, r] = [0, 1, 2].map(|i| f64::from(pixel[i]) * 255.0 / alpha);
		let (max, min) = (r.max(g).max(b), r.min(g).min(b));
		let saturation = if max > 0.0 { (max - min) / max } else { 0.0 };
		let bin = if saturation < 0.15 {
			HUES
		} else {
			let delta = max - min;
			let hue = if max == r {
				(g - b) / delta
			} else if max == g {
				2.0 + (b - r) / delta
			} else {
				4.0 + (r - g) / delta
			};
			((hue / 6.0).rem_euclid(1.0) * HUES as f64) as usize % HUES
		};
		// 鲜艳的部分说了算，白底、灰边、阴影只占一点分量。
		let weight = alpha / 255.0 * (0.1 + saturation);
		for (sum, value) in bins[bin].iter_mut().zip([r, g, b, 1.0]) {
			*sum += value * weight;
		}
	}
	let best = bins.iter().fold(bins[0], |best, bin| if bin[3] > best[3] { *bin } else { best });
	if best[3] == 0.0 {
		return [128.0 / 255.0; 3];
	}
	[0, 1, 2].map(|i| ((best[i] / best[3]).round() / 255.0) as f32)
}

/// 把分区平常的样子换成动效进行中的样子。
type Pose = Box<dyn Fn(Look) -> Look>;

/// 每种动效的一个瞬间，核对画面用。
pub fn poses(metrics: &Metrics) -> Vec<(&'static str, Pose)> {
	let (scale, margin, title) = (metrics.scale, metrics.margin as f32, metrics.title as f32);
	let near = [margin + 120.0 * scale, margin + 90.0 * scale];
	let capsule = |left: f32| [margin + left * scale, margin + 5.0 * scale, margin + (left + 80.0) * scale, margin + title - 5.0 * scale];
	// 从静止开始做一件事，看过了这么久是什么样。
	let after = move |begin: fn(&mut Motion, [f32; 2], f32), scene: Scene, seconds: f64| {
		let mut motion = Motion::default();
		motion.look(&Scene { over: false, ..scene }, 0.0);
		begin(&mut motion, near, scale);
		motion.look(&scene, 0.0);
		motion.look(&scene, seconds).0
	};
	let still = Scene { scale, pointer: Some(near), ..Default::default() };
	let over = Scene { over: true, ..still };
	let icon = Scene { icon: [near[0] + 10.0, near[1] + 5.0, 72.0, 0.55], tint: [0.2, 0.55, 0.95], ..over };
	let mut dragged = Motion::default();
	for i in 0..60 {
		dragged.look(&Scene { place: (i * 9, i * -5), ..over }, f64::from(i) / 240.0);
	}
	let dragged = dragged.look(&Scene { place: (59 * 9, 59 * -5), ..over }, 0.25).0;
	let three = |motion: &mut Motion, at: [f32; 2], scale: f32| {
		for i in 0..3_u8 {
			let step = f32::from(i) * 60.0 * scale;
			motion.press([at[0] + step, at[1] + step / 2.0], f64::from(i) * 0.12, scale);
		}
	};
	let mut poses: Vec<(&'static str, Pose)> = vec![("still", Box::new(|look| look))];
	for (name, scene, begin, seconds) in [
		("lifting", over, (|_, _, _| ()) as fn(&mut Motion, [f32; 2], f32), 0.12),
		("hover", over, |_, _, _| (), 1.0),
		("approach", Scene { approach: 0.4, pointer: Some([margin - 30.0, near[1]]), ..still }, |_, _, _| (), 1.0),
		("ripples", over, three, 0.45),
		("landing", still, |motion, at, _| motion.land(at, 0.0), 0.3),
		("icon", icon, |_, _, _| (), 1.0),
		("rolling", still, |motion, _, _| motion.roll(0.0), 0.05),
		("target", Scene { target: true, ..still }, |_, _, _| (), 1.0),
	] {
		let made = after(begin, scene, seconds);
		// 滚动边缘、相邻分区这些跟着布局走的保持原样。
		poses.push((name, Box::new(move |look| Look { title: look.title, scroll: look.scroll, capsule: look.capsule, near: look.near, ..made })));
	}
	poses.push(("dragging", Box::new(move |look| Look { title: look.title, scroll: look.scroll, capsule: look.capsule, near: look.near, ..dragged })));
	let sliding = slid(capsule(4.0), capsule(90.0), 0.4, scale);
	poses.push(("capsule", Box::new(move |look| Look { capsule: sliding, ..look })));
	poses.push(("edges", Box::new(move |look| Look { scroll: [margin + title, margin + 260.0 * scale, 0.5, 0.5], near: [0.6, 0.8, 0.9, 0.0], ..look })));
	poses
}

#[cfg(test)]
mod tests {
	use super::*;

	const STEP: f64 = 1.0 / 240.0;

	fn scene() -> Scene {
		Scene { scale: 1.5, pointer: Some([30.0, 40.0]), ..Default::default() }
	}

	/// 从 `at` 起每次刷新算一遍，直到动效做完，返回用了多久。
	fn finish(motion: &mut Motion, scene: &Scene, mut at: f64) -> f64 {
		let start = at;
		while motion.look(scene, at).1 {
			at += STEP;
			assert!(at < start + 5.0, "动效一直不停");
		}
		at - start
	}

	#[test]
	fn idle_fence_never_changes() {
		let mut motion = Motion::default();
		let first = motion.look(&scene(), 10.0);
		assert!(!first.1);
		assert_eq!(first, motion.look(&scene(), 20.0));
		// 鼠标不在附近时，动了也不影响。
		assert_eq!(first, motion.look(&Scene { pointer: Some([500.0, 1.0]), ..scene() }, 21.0));
	}

	#[test]
	fn hover_lights_up_and_settles() {
		let mut motion = Motion::default();
		let over = Scene { over: true, ..scene() };
		assert_eq!(motion.look(&over, 1.0).0.hover, 0.0);
		let middle = motion.look(&over, 1.1).0;
		assert!(middle.hover > 0.5 && middle.elastic[1] > 0.3, "{middle:?}");
		assert!(finish(&mut motion, &over, 1.1) < 0.54);
		let rest = motion.look(&over, 3.0).0;
		assert_eq!((rest.hover, rest.elastic[1], rest.pointer), (1.0, 0.0, [30.0, 40.0]));
		// 停在上面不动，画面就不变。
		assert_eq!(motion.look(&over, 4.0), (rest, false));
		assert!(finish(&mut motion, &scene(), 5.0) < 0.4);
		assert_eq!(motion.look(&scene(), 6.0).0.hover, 0.0);
	}

	#[test]
	fn leaving_halfway_does_not_jump() {
		let mut motion = Motion::default();
		motion.look(&Scene { over: true, ..scene() }, 1.0);
		let before = motion.look(&Scene { over: true, ..scene() }, 1.08).0;
		let after = motion.look(&scene(), 1.08).0;
		assert!((before.hover - after.hover).abs() < 1e-5 && (before.elastic[1] - after.elastic[1]).abs() < 1e-5);
	}

	#[test]
	fn ripples_overlap_and_end() {
		let mut motion = Motion::default();
		motion.press([10.0, 10.0], 1.0, 1.5);
		// 同一处马上又点一下，并进去。
		motion.press([12.0, 10.0], 1.01, 1.5);
		assert_eq!(motion.look(&scene(), 1.02).0.wave_count, 1);
		motion.press([100.0, 10.0], 1.02, 1.5);
		let look = motion.look(&scene(), 1.1).0;
		assert_eq!(look.wave_count, 2);
		assert_eq!((look.waves[0][0], look.waves[1][0]), (100.0, 10.0));
		assert!(look.waves[0][3] > 0.0);
		assert!((finish(&mut motion, &scene(), 1.02) - f64::from(RIPPLE_SECONDS)).abs() < 0.01);
	}

	#[test]
	fn too_many_ripples_keep_the_newest_and_the_oldest() {
		let mut motion = Motion::default();
		for i in 0..20 {
			motion.press([i as f32 * 50.0, 0.0], 1.0 + f64::from(i) * 0.03, 1.5);
		}
		assert_eq!(motion.ripples.len(), WAVES);
		assert_eq!((motion.ripples[0].point[0], motion.ripples[WAVES - 1].point[0]), (950.0, 0.0));
		assert!(motion.ripples.windows(2).all(|w| w[0].start > w[1].start));
	}

	#[test]
	fn glass_lags_behind_the_drag_and_returns() {
		let mut motion = Motion::default();
		motion.look(&scene(), 1.0);
		let mut at = 1.0;
		for i in 1..40 {
			at += STEP;
			motion.look(&Scene { place: (i * 12, 0), ..scene() }, at);
		}
		let moved = Scene { place: (39 * 12, 0), ..scene() };
		let look = motion.look(&moved, at).0;
		assert!(look.travel[0] < -1.0 && look.travel[0] >= -22.0 * 0.35 && look.travel[1] == 0.0, "{look:?}");
		assert!(finish(&mut motion, &moved, at) < 1.5);
		assert_eq!(motion.look(&moved, at + 3.0).0.travel, [0.0; 4]);
		// 合并、拆开时一下子换了位置，不算拖动。
		assert!(!motion.look(&Scene { place: (3000, 900), ..scene() }, at + 4.0).1);
	}

	/// `motion.csv` 是用 WPF 版的 C# 源码（指针光、水波、拖动弹簧）按同样的操作算出来的。
	/// 每行是第几次刷新、光、抬起、横竖形变、水波道数、各道年龄之和、强度按次序加权的和。
	#[test]
	fn matches_the_wpf_version() {
		let mut motion = Motion::default();
		let mut rows = include_str!("motion.csv").lines().map(|l| l.split(',').map(|v| v.parse::<f32>().unwrap()).collect::<Vec<_>>()).peekable();
		for i in 0..960_i32 {
			let at = 1.0 + f64::from(i) * STEP;
			// 三个地方轮流连点，点到超过上限。间隔一次比一次长，去掉哪一道才不会取决于舍入误差。
			if let Some(k) = (0..25).find(|k| 120 + 8 * k + k * (k - 1) / 2 == i) {
				motion.press([(40 + k % 3 * 60) as f32, 50.0], at, 1.5);
			}
			// 鼠标进出三次，第二次中途反向。分区绕着走 1.5 秒再停下。
			let over = (24..60).contains(&i) || (72..90).contains(&i) || (100..600).contains(&i);
			let step = f64::from((i - 200).clamp(0, 360));
			let place = (500 + (300.0 * (step * 0.05).sin()).round() as i32, 400 + (200.0 * (1.0 - (step * 0.03).cos())).round() as i32);
			let look = motion.look(&Scene { over, place, ..scene() }, at).0;
			let Some(row) = rows.next_if(|r| r[0] as i32 == i) else {
				continue;
			};
			let waves = &look.waves[..look.wave_count];
			let ages = waves.iter().map(|w| w[2]).sum();
			let strength = waves.iter().zip(1_u8..).map(|(w, n)| w[3] * f32::from(n)).sum();
			let ours = [look.hover, look.elastic[1], look.travel[0], look.travel[1], look.wave_count as f32, ages, strength];
			for (ours, theirs) in ours.iter().zip(&row[1..]) {
				assert!((ours - theirs).abs() < 0.001, "第 {i} 次刷新：{ours:?}，WPF 版是 {row:?}");
			}
		}
		assert!(rows.next().is_none());
	}

	#[test]
	fn capsule_slides_to_the_new_tab() {
		let (from, to) = ([0.0, 5.0, 100.0, 35.0], [100.0, 5.0, 200.0, 35.0]);
		let mut motion = Motion::default();
		let new = Scene { capsule: to, ..scene() };
		motion.slide(from, 1.0);
		assert_eq!(motion.look(&new, 1.0), (Look { capsule: from, ..motion.look(&new, 1.0).0 }, true));
		let middle = motion.look(&new, 1.125).0.capsule;
		assert!((middle[0] - 41.0).abs() < 0.1 && (middle[2] - 159.0).abs() < 0.1, "{middle:?}");
		assert_eq!((motion.look(&new, 1.26).0.capsule, motion.look(&new, 1.26).1), (to, false));
		// 从没有标签变成有标签，直接出现。
		motion.slide(Vec4::default(), 2.0);
		assert_eq!(motion.look(&new, 2.0).0.capsule, to);
	}

	#[test]
	fn roll_and_landing_end() {
		let mut motion = Motion::default();
		motion.roll(1.0);
		assert!(motion.look(&scene(), 1.05).0.elastic[2] > 0.1);
		assert!(finish(&mut motion, &scene(), 1.0) < 0.61);
		motion.land([5.0, 6.0], 3.0);
		assert!(motion.look(&scene(), 3.1).0.landing[3] > 0.5);
		assert!(finish(&mut motion, &scene(), 3.0) < 1.61);
		assert_eq!(motion.look(&scene(), 5.0).0.landing, [0.0; 4]);
	}

	#[test]
	fn approach_fades_with_distance() {
		let area = Rect::new(100, 100, 200, 100);
		assert_eq!(approach(area, Point { x: 150, y: 150 }, 1.0), 0.0);
		assert!((approach(area, Point { x: 342, y: 150 }, 1.0) - 0.325).abs() < 0.001);
		assert_eq!(approach(area, Point { x: 400, y: 150 }, 1.0), 0.0);
	}

	#[test]
	fn nearest_neighbor_wins() {
		let areas = [Rect::new(0, 0, 100, 100), Rect::new(124, 0, 100, 100), Rect::new(0, 112, 100, 100), Rect::new(900, 900, 10, 10)];
		assert_eq!(neighbor(0, &areas, 1.0), [0.0, 1.0, 0.75, 0.0]);
		assert_eq!(neighbor(1, &areas, 1.0), [-1.0, 0.0, 0.5, 0.0]);
		assert_eq!(neighbor(3, &areas, 1.0), [0.0; 4]);
	}

	#[test]
	fn icon_color_ignores_white_and_shadow() {
		// 大片白底、一小块鲜艳的蓝。
		let mut pixels = [255u8, 255, 255, 255].repeat(60);
		pixels.extend([240u8, 100, 20, 255].repeat(12));
		assert_eq!(main_color(&pixels), [20.0 / 255.0, 100.0 / 255.0, 240.0 / 255.0]);
		assert_eq!(main_color(&[0; 16]), [128.0 / 255.0; 3]);
	}
}
