//! 玻璃的动效：指针光、水波、拖动形变、标签胶囊、图标带来的光怎么随时间变化。
//!
//! 公式取自 WPF 版（`GlassDevice.cs` 的 `GlassHover`、`GlassRipples`，`GlassFlights.cs`，`FenceWindow.Glass.cs`），快慢、力度跟着材质走。
//! 都是纯函数，时间由调用方给，单位秒。坐标相对玻璃画面的左上角，它比分区四周各多出一圈余量。

use crate::flight::{self, Flight};
use crate::model::{Metrics, Point, Rect};
use crate::settings::glass::{GlassQuality, GlassStyle};

pub type Vec4 = [f32; 4];

/// 点击和图标落地各最多几道水波。
pub const WAVES: usize = 12;
/// 简单的动效只留这么多道。
const FEW_WAVES: usize = 4;
/// 同时最多几处图标带来的光，简单的动效更少。
pub const LAMPS: usize = 8;
const FEW_LAMPS: usize = 3;
/// 图标飞到以后，换成真正的图标之前，光先停在终点这么久。
const HOLD: f64 = 0.05;

/// 液桥最长多少，再远就断开。96 DPI 下的像素，下同。
const BRIDGE_REACH: f32 = 180.0;
/// 液桥的画面最多多宽多高。
pub const BRIDGE_ROOM: f32 = BRIDGE_REACH + 2.0 * (8.0 + 36.0);

/// 放下文件的波纹。
const LANDING_SECONDS: f32 = 1.6;
const ROLL_SECONDS: f32 = 0.6;
const SLIDE_SECONDS: f32 = 0.25;
const BIRTH_SECONDS: f32 = 0.36;
/// 扫光横穿一次。
const SWEEP_SECONDS: f32 = 1.0 / 1.7;
/// 刚换过标签时不扫光。
const SWEEP_AFTER: f64 = 0.35;

/// 鼠标离分区多近时先亮一点，96 DPI 下的像素。
const NEAR_POINTER: f32 = 84.0;
/// 两个分区离多近时互相挡光。
const NEAR_FENCE: f32 = 48.0;

/// 动效做到什么程度。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Detail {
	/// 不动，只有静止的样子。
	Still,
	/// 没有拖动形变，水波少而浅。
	Basic,
	#[default]
	Full,
}

/// 这一刻动效能做到什么程度，最多多久换一次样子。
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Pace {
	pub detail: Detail,
	/// 秒，0 是跟着屏幕刷新。
	pub interval: f64,
}

/// 省电或者有全屏的程序时每秒画几次。
const SLOW: i32 = 15;

impl Pace {
	/// `animated` 是系统开着动画效果，`full` 是有程序占满了屏幕，`saving` 是电脑在省电。
	pub fn new(quality: &GlassQuality, animated: bool, full: bool, saving: bool) -> Self {
		let either = |mode: i32| full && quality.fullscreen == mode || saving && quality.saver == mode;
		let detail = match quality.motion {
			_ if !animated || either(2) => Detail::Still,
			0 => Detail::Still,
			1 => Detail::Basic,
			_ => Detail::Full,
		};
		let rate = if either(1) { SLOW } else { quality.fps };
		Self { detail, interval: if rate == 0 { 0.0 } else { 1.0 / f64::from(rate) } }
	}

	/// 动态壁纸多久换一帧，空的是停在现在这一帧。
	pub fn film(quality: &GlassQuality, full: bool, saving: bool) -> Option<f64> {
		let pace = Self::new(&GlassQuality { motion: 2, ..*quality }, true, full, saving);
		(pace.detail != Detail::Still).then_some(pace.interval)
	}

	/// 上次在 `before` 换过，现在该不该换了。屏幕刷新的时刻有早有晚，差一点也算到了。
	pub fn due(&self, before: f64, at: f64) -> bool {
		at - before > self.interval - 0.002
	}
}

/// 动效的快慢、力度和做到什么程度。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Manner {
	pub style: GlassStyle,
	pub detail: Detail,
}

impl Default for Manner {
	fn default() -> Self {
		Self { style: GlassStyle::STANDARD, detail: Detail::Full }
	}
}

fn part(value: i16) -> f32 {
	f32::from(value) * 0.01
}

impl Manner {
	/// 从 `start` 到 `at` 过了多久，按材质的快慢算。
	fn age(&self, start: f64, at: f64) -> f32 {
		(at - start).max(0.0) as f32 * part(self.style.speed)
	}

	/// 水波从按下到消失。
	fn ripple_seconds(&self) -> f32 {
		1.38 - f32::from(self.style.decay) * 0.005
	}

	const fn waves(&self) -> usize {
		match self.detail {
			Detail::Still => 0,
			Detail::Basic => FEW_WAVES,
			Detail::Full => WAVES,
		}
	}
}

/// 交给着色器的动态参数。和上次画的一样就不用重画。
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Look {
	pub pointer: [f32; 2],
	pub hover: f32,
	/// 形变的横竖两个方向、扫光走到哪里、缩小了多少。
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
	/// 鼠标靠近、抬起、卷起的回弹、扫光的强度。
	pub elastic: Vec4,
	/// 当前标签的胶囊：左、上、右、下。
	pub capsule: Vec4,
	/// 最近的相邻分区：方向和靠近的程度。
	pub near: Vec4,
	/// 液桥：方向、半长、中间的粗细。半长是 0 时画的是分区。
	pub link: Vec4,
	/// 点击的水波和图标落地的水波。
	pub waves: [Vec4; 2 * WAVES],
	pub wave_count: usize,
	/// 图标带来的光，每处两行：中心、半径、亮度，颜色、压出的凹陷。
	pub lamps: [Vec4; 2 * LAMPS],
	pub lamp_count: usize,
	/// 换到材质不同的标签时，从哪种材质过渡来、到了几成。
	pub mix: Option<(GlassStyle, f32)>,
}

/// 这一刻分区周围的情况，由调用方按布局算好。
#[derive(Clone, Copy, Debug, Default)]
pub struct Scene {
	pub manner: Manner,
	pub scale: f32,
	/// 分区左上角的屏幕位置，用来算拖动的速度。
	pub place: (i32, i32),
	/// 玻璃画面在屏幕上的范围，包括余量。
	pub outer: Rect,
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
	/// 标签竖着排，胶囊上下拉长。
	pub vertical: bool,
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

impl Hover {
	fn turn(&mut self, over: bool, at: f64, manner: &Manner) {
		if over != self.over {
			let now = self.sample(at, manner);
			*self = Self { over, start: Some(at), from: now.position, velocity: now.velocity, light: now.light };
		}
	}

	fn sample(&self, at: f64, manner: &Manner) -> Lift {
		const PEAK: f32 = 0.2;
		const SETTLE: f32 = 0.34;
		let target = if self.over { 1.0 } else { 0.0 };
		let frequency = 14.0 + f32::from(manner.style.elasticity) * 0.08;
		let decay = if self.over { 7.0 + f32::from(manner.style.damping) * 0.05 } else { frequency };
		let rest = Lift { light: target, ..Default::default() };
		let Some(t) = self.start.map(|s| manner.age(s, at)).filter(|&t| t < if self.over { PEAK + SETTLE } else { 7.0 / decay }) else {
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
	/// 落地的力度，点击是 1。
	impact: f32,
}

/// 一个图标带来的光。
#[derive(Clone, Copy, Debug)]
enum Lamp {
	/// 还在飞，沿着屏幕上的弧线。
	Flying { flight: Flight, start: f64, color: [f32; 3] },
	/// 已经落地，和水波一起固定在分区里。
	Landed { point: [f32; 2], width: f32, start: f64, color: [f32; 3], impact: f32 },
}

impl Lamp {
	const fn start(&self) -> f64 {
		match self {
			Self::Flying { start, .. } | Self::Landed { start, .. } => *start,
		}
	}

	fn end(&self) -> f64 {
		match self {
			Self::Flying { start, .. } => start + flight::DURATION + HOLD,
			Self::Landed { start, .. } => start + flight::DURATION,
		}
	}

	/// 现在的光：中心、半径、亮度，颜色、凹陷。太远或者还没亮时没有。
	fn sample(&self, scene: &Scene, at: f64) -> Option<[Vec4; 2]> {
		let (style, basic) = (&scene.manner.style, scene.manner.detail == Detail::Basic);
		let t = ((at - self.start()).max(0.0) / flight::DURATION) as f32;
		let (point, width, color, gain, dent) = match *self {
			Self::Landed { .. } if t >= 1.0 => return None,
			Self::Landed { point, width, color, impact, .. } => {
				let gain = impact * (1.0 - t) * (1.0 - t) * (-3.0 * t).exp();
				(point, width, color, gain, gain * (t * 15.0).sin() * part(style.impact_shape))
			}
			Self::Flying { flight, color, start } => {
				let t = if at < start + flight::DURATION + HOLD { t.min(1.0) } else { return None };
				if style.flight_light == 0 || t <= 0.18 {
					return None;
				}
				let ([x, y], width) = flight.center_at(t);
				let point = [x - scene.outer.left as f32, y - scene.outer.top as f32];
				(point, width, color, smooth((t - 0.18) / 0.82) * flight.energy(t, scene.scale, style.velocity_response), 0.0)
			}
		};
		let radius = (24.0 * scene.scale).max(width) * 1.14;
		let near = |v: f32, length: i32| v >= -2.0 * radius && v <= length as f32 + 2.0 * radius;
		(near(point[0], scene.outer.width()) && near(point[1], scene.outer.height())).then(|| {
			let glow = gain * f32::from(style.flight_light) * if basic { 0.004 } else { 0.007 };
			[[point[0], point[1], radius, glow], [color[0], color[1], color[2], if basic { dent * 0.5 } else { dent }]]
		})
	}
}

/// 图标的光是什么颜色。`color` 是图标的主色，太暗的用一种浅灰蓝。
pub fn glow_color(color: [f32; 3]) -> [f32; 3] {
	let peak = color.iter().copied().fold(0.0, f32::max);
	if peak < 24.0 / 255.0 { [0.76, 0.8, 0.88] } else { color.map(|c| c / peak) }
}

/// 一个分区正在进行的动效。
#[derive(Debug, Default)]
pub struct Motion {
	/// 上次算的时候的快慢和力度。
	manner: Manner,
	hover: Hover,
	/// 从新到旧。
	ripples: Vec<Ripple>,
	/// 图标落地的水波，也是从新到旧。
	splashes: Vec<Ripple>,
	lamps: Vec<Lamp>,
	landing: Option<Ripple>,
	pull: [f32; 2],
	velocity: [f32; 2],
	place: Option<(i32, i32)>,
	stepped: f64,
	rolled: Option<f64>,
	born: Option<f64>,
	swept: Option<f64>,
	/// 换标签的时刻。
	turned: Option<f64>,
	/// 标签胶囊从哪里滑过来，从哪种材质过渡来。
	from: Vec4,
	previous: Option<GlassStyle>,
	pointer: [f32; 2],
}

/// 在 `ripples` 里加一道水波。
fn spread(ripples: &mut Vec<Ripple>, new: Ripple, scale: f32, manner: &Manner) {
	let (length, most) = (manner.ripple_seconds(), manner.waves());
	if most == 0 {
		return;
	}
	ripples.retain(|r| manner.age(r.start, new.start) < length);
	ripples.truncate(most);
	let close = |r: &Ripple| {
		let (dx, dy) = (r.point[0] - new.point[0], r.point[1] - new.point[1]);
		manner.age(r.start, new.start) < length / most as f32 && dx * dx + dy * dy < (9.0 * scale).powi(2)
	};
	// 同一处点得太密时并到正在起来的那一道。
	if ripples.iter().any(close) {
		return;
	}
	if ripples.len() == most {
		// 满了就从时间最密的相邻几道里去掉一道，最外圈的留着。
		// 按微秒取整，一样密的时候不看舍入误差，去掉更早的。
		let gap = |i: usize| ((ripples[i - 1].start - ripples[i + 1].start) * 1e6).round() as i64;
		let crowded = (1..most - 1).rev().min_by_key(|&i| gap(i)).expect("中间总有几道");
		ripples.remove(crowded);
	}
	ripples.insert(0, new);
}

impl Motion {
	/// 按下鼠标，从这里散开一道水波。
	pub fn press(&mut self, point: [f32; 2], at: f64, scale: f32) {
		if self.manner.style.ripple > 0 {
			spread(&mut self.ripples, Ripple { point, start: at, impact: 1.0 }, scale, &self.manner);
		}
	}

	/// 文件放进来，落点有一圈波纹。
	pub const fn land(&mut self, point: [f32; 2], at: f64) {
		self.landing = Some(Ripple { point, start: at, impact: 1.0 });
	}

	/// 图标 `start` 时起飞，一路照在玻璃上。
	pub fn fly(&mut self, flight: Flight, start: f64, color: [f32; 3]) {
		if self.manner.style.flight_light > 0 {
			self.lamps.push(Lamp::Flying { flight, start, color });
		}
	}

	/// 图标落在 `point`，图像有 `width` 宽，力度是 `impact`。
	pub fn touch_down(&mut self, point: [f32; 2], width: f32, impact: f32, color: [f32; 3], at: f64, scale: f32) {
		let style = &self.manner.style;
		let color = if style.flight_light > 0 { color } else { [0.0; 3] };
		let lit = style.flight_light > 0 || style.impact_shape > 0;
		if style.landing > 0 {
			spread(&mut self.splashes, Ripple { point, start: at, impact }, scale, &self.manner);
		}
		// 停在终点的光换成落地的。
		self.lamps.retain(|l| !matches!(l, Lamp::Flying { start, .. } if at >= start + flight::DURATION));
		if lit {
			self.lamps.push(Lamp::Landed { point, width, start: at, color, impact });
		}
	}

	/// 去掉还在飞的和落地的光，要从头再来一遍。
	pub fn settle(&mut self) {
		self.lamps.clear();
		self.splashes.clear();
	}

	/// 开始卷起或展开。
	pub const fn roll(&mut self, at: f64) {
		self.rolled = Some(at);
	}

	/// 刚建好的分区，从小变大。
	pub const fn birth(&mut self, at: f64) {
		self.born = Some(at);
	}

	/// 换了标签，胶囊从 `from` 滑过去，材质不同时从 `previous` 慢慢变过去。
	pub fn slide(&mut self, from: Vec4, previous: Option<GlassStyle>, at: f64) {
		(self.from, self.previous) = (from, previous);
		self.turned = (from != Vec4::default() || previous.is_some()).then_some(at);
		self.swept = None;
	}

	/// 这一刻的样子，以及动效还有没有做完。
	pub fn look(&mut self, scene: &Scene, at: f64) -> (Look, bool) {
		let m = scene.manner;
		let plain = Look {
			pointer: self.pointer,
			target: scene.target,
			title: scene.title,
			scroll: scene.scroll,
			icon: scene.icon,
			tint: scene.tint,
			capsule: scene.capsule,
			near: scene.near,
			..Default::default()
		};
		if m.detail == Detail::Still {
			*self = Self { manner: m, pointer: self.pointer, ..Default::default() };
			return (plain, false);
		}
		self.manner = m;
		let style = &m.style;
		let mut running = self.spring(scene, at);
		if scene.over && !self.hover.over && style.hover_sweep > 0 && self.turned.is_none_or(|t| at - t > SWEEP_AFTER) {
			self.swept = Some(at);
		}
		self.hover.turn(scene.over, at, &m);
		let lift = self.hover.sample(at, &m);
		running |= lift.running;
		if let Some(pointer) = scene.pointer.filter(|_| scene.over || scene.approach > 0.0) {
			self.pointer = pointer;
		}
		self.rolled.take_if(|s| m.age(*s, at) >= ROLL_SECONDS);
		let roll = self.rolled.map_or(0.0, |s| {
			let t = m.age(s, at);
			(t * 28.0).sin() * (-t * 6.0).exp() * f32::from(style.elasticity) * 0.025
		});
		self.landing.take_if(|r| style.landing == 0 || m.age(r.start, at) >= LANDING_SECONDS);
		let landing = self.landing.map_or(Vec4::default(), |r| {
			let t = m.age(r.start, at);
			[r.point[0], r.point[1], t, f32::from(style.landing) * 0.012 * (-t * (1.0 + f32::from(style.decay) * 0.045)).exp()]
		});
		self.born.take_if(|s| m.age(*s, at) >= BIRTH_SECONDS);
		let small = self.born.map_or(0.0, |s| 0.94 * (1.0 - m.age(s, at) / BIRTH_SECONDS).powi(3));
		self.swept.take_if(|s| m.age(*s, at) >= SWEEP_SECONDS);
		let sweep = self.swept.map_or(0.0, |s| m.age(s, at) / SWEEP_SECONDS);
		self.turned.take_if(|s| m.age(*s, at) >= SLIDE_SECONDS);
		let turn = self.turned.map(|s| m.age(s, at) / SLIDE_SECONDS);
		let sliding = turn.filter(|_| style.tab > 0 && self.from != Vec4::default() && scene.capsule != Vec4::default());
		let capsule = sliding.map_or(scene.capsule, |t| slid(self.from, scene.capsule, t, scene.scale, scene.vertical));
		let mix = turn.and_then(|t| Some((self.previous?, t)));
		let (waves, wave_count) = self.waves(at);
		self.lamps.retain(|l| at < l.end());
		let (lamps, lamp_count) = self.lamps(scene, at);
		running |= [self.rolled, self.born, self.swept].iter().any(Option::is_some) || sliding.is_some() || mix.is_some() || self.landing.is_some() || wave_count > 0 || !self.lamps.is_empty();
		let look = Look {
			pointer: self.pointer,
			hover: lift.light,
			travel: [self.pull[0] * part(style.deform), self.pull[1] * part(style.deform), sweep, small],
			landing,
			elastic: [
				scene.approach * part(style.proximity),
				if m.detail == Detail::Basic { lift.position.min(1.0) * 0.4 } else { lift.position },
				roll,
				if self.swept.is_some() { part(style.hover_sweep) } else { 0.0 },
			],
			capsule,
			waves,
			wave_count,
			lamps,
			lamp_count,
			mix,
			..plain
		};
		(look, running)
	}

	/// 现在的水波，点击的在前。
	fn waves(&mut self, at: f64) -> ([Vec4; 2 * WAVES], usize) {
		let m = self.manner;
		let mut waves = [Vec4::default(); 2 * WAVES];
		let mut count = 0;
		for (ripples, strength) in [(&mut self.ripples, m.style.ripple), (&mut self.splashes, m.style.landing)] {
			ripples.retain(|r| strength > 0 && m.age(r.start, at) < m.ripple_seconds());
			for r in ripples.iter().take(m.waves()) {
				waves[count] = ripple(r, m.age(r.start, at), strength, &m);
				count += 1;
			}
		}
		(waves, count)
	}

	/// 现在的光。放不下时留最亮的，刚起飞的不会挤掉正在落地的。
	fn lamps(&self, scene: &Scene, at: f64) -> ([Vec4; 2 * LAMPS], usize) {
		let most = if scene.manner.detail == Detail::Basic { FEW_LAMPS } else { LAMPS };
		let strength = |l: &[Vec4; 2]| l[0][3] + l[1][3].abs();
		let mut found: Vec<[Vec4; 2]> = Vec::new();
		for lamp in self.lamps.iter().filter_map(|l| l.sample(scene, at)) {
			if found.len() < most {
				found.push(lamp);
			} else if let Some(faint) = found.iter_mut().min_by(|a, b| strength(a).total_cmp(&strength(b))).filter(|f| strength(f) < strength(&lamp)) {
				*faint = lamp;
			}
		}
		let mut lamps = [Vec4::default(); 2 * LAMPS];
		lamps[..2 * found.len()].copy_from_slice(found.as_flattened());
		(lamps, found.len())
	}

	/// 分区移动时玻璃落在后面一点，停下以后像弹簧一样归位。返回还在不在动。
	fn spring(&mut self, scene: &Scene, at: f64) -> bool {
		let style = &scene.manner.style;
		// 限制积分的步长，电脑忙的时候也稳定。
		let mut left = ((at - self.stepped).max(0.0) as f32).clamp(0.001, 0.05) * part(style.speed);
		self.stepped = at;
		let moved = self.place.replace(scene.place).map_or((0, 0), |p| (scene.place.0 - p.0, scene.place.1 - p.1));
		if scene.manner.detail != Detail::Full {
			(self.pull, self.velocity) = ([0.0; 2], [0.0; 2]);
			return false;
		}
		if self.pull == [0.0; 2] && self.velocity == [0.0; 2] && moved == (0, 0) {
			return false;
		}
		while left > 0.0 {
			let step = left.min(1.0 / 120.0);
			for i in 0..2 {
				self.velocity[i] += (-self.pull[i] * (190.0 + f32::from(style.elasticity) * 3.0) - self.velocity[i] * (9.0 + f32::from(style.damping) * 0.28)) * step;
				self.pull[i] += self.velocity[i] * step;
			}
			left -= step;
		}
		let motion = [moved.0 as f32 / scene.scale, moved.1 as f32 / scene.scale];
		// 一下子跳得很远不是拖动，不变形。
		if motion[0] * motion[0] + motion[1] * motion[1] < 90000.0 {
			for (pull, motion) in self.pull.iter_mut().zip(motion) {
				*pull = (*pull - motion * part(style.inertia)).clamp(-22.0, 22.0);
			}
		}
		let square = |v: [f32; 2]| v[0] * v[0] + v[1] * v[1];
		if square(self.pull) < 0.0001 && square(self.velocity) < 0.0004 {
			(self.pull, self.velocity) = ([0.0; 2], [0.0; 2]);
		}
		self.pull != [0.0; 2] || self.velocity != [0.0; 2]
	}
}

/// 在 `from` 和 `to` 两块玻璃之间拉一道液桥，返回画在哪里和它的形状：方向、半长、中间的粗细。离得太远就没有。
pub fn bridge(from: Rect, to: Rect, scale: f32, fusion: i16) -> Option<(Rect, Vec4)> {
	let center = |r: Rect| [f32::midpoint(r.left as f32, r.right as f32), f32::midpoint(r.top as f32, r.bottom as f32)];
	let nearest = |p: [f32; 2], r: Rect| [p[0].clamp(r.left as f32, r.right as f32), p[1].clamp(r.top as f32, r.bottom as f32)];
	let (mut start, mut end) = (nearest(center(to), from), nearest(center(from), to));
	let middle = |a: [f32; 2], b: [f32; 2]| [f32::midpoint(a[0], b[0]), f32::midpoint(a[1], b[1])];
	if from.intersect(to).is_some() {
		let [x, y] = middle(start, end);
		(start, end) = ([x - 22.0 * scale, y], [x + 22.0 * scale, y]);
	}
	let (dx, dy) = (end[0] - start[0], end[1] - start[1]);
	let length = dx.hypot(dy);
	if fusion == 0 || length > BRIDGE_REACH * scale {
		return None;
	}
	let axis = if length > 0.01 { [dx / length, dy / length] } else { [1.0, 0.0] };
	let ([x, y], half) = (middle(start, end), length * 0.5 + 8.0 * scale);
	let [w, h] = axis.map(|a| a.abs() * half + 36.0 * scale);
	let area = Rect { left: (x - w) as i32, top: (y - h) as i32, right: (x + w) as i32, bottom: (y + h) as i32 };
	let thickness = scale * (6.0 + 12.0 * part(fusion)) * (1.0 - 0.65 * length / (BRIDGE_REACH * scale));
	Some((area, [axis[0], axis[1], half, thickness]))
}

/// 一道水波：落点、过了多久、强度。
fn ripple(r: &Ripple, t: f32, strength: i16, manner: &Manner) -> Vec4 {
	let length = manner.ripple_seconds();
	let envelope = smooth(t / 0.022) * smooth((length - t) / (length * 0.48));
	let gain = f32::from(strength) * if manner.detail == Detail::Basic { 0.007 } else { 0.0135 };
	[r.point[0], r.point[1], t, gain * envelope * (-(1.1 + f32::from(manner.style.decay) * 0.026) * t).exp() * r.impact]
}

/// 胶囊滑到一半时的位置，中途沿着标签排列的方向拉长一点。
fn slid(from: Vec4, to: Vec4, t: f32, scale: f32, vertical: bool) -> Vec4 {
	let ease = smooth(t);
	let stretch = (ease * std::f32::consts::PI).sin() * 6.0 * scale;
	let mut at: Vec4 = std::array::from_fn(|i| from[i] + (to[i] - from[i]) * ease);
	let along = usize::from(vertical);
	at[along] -= stretch;
	at[along + 2] += stretch;
	at
}

/// 鼠标在分区外面多近，贴着边是 1，超出范围是 0，在里面也是 0。
pub fn approach(area: Rect, point: Point, scale: f32) -> f32 {
	let dx = (area.left - point.x).max(point.x - area.right).max(0) as f32;
	let dy = (area.top - point.y).max(point.y - area.bottom).max(0) as f32;
	if dx == 0.0 && dy == 0.0 { 0.0 } else { (1.0 - dx.hypot(dy) / (NEAR_POINTER * scale)).max(0.0) }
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
		("approach", Scene { approach: 0.4 / 0.65, pointer: Some([margin - 30.0, near[1]]), ..still }, |_, _, _| (), 1.0),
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
	let sliding = slid(capsule(4.0), capsule(90.0), 0.4, scale, false);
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
		assert!((finish(&mut motion, &scene(), 1.02) - f64::from(Manner::default().ripple_seconds())).abs() < 0.01);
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

	/// 检查用的操作在第 `i` 次刷新时：鼠标在不在分区上、分区在哪里、按下了哪里。
	///
	/// 鼠标进出三次，第二次中途反向。分区绕着走 1.5 秒再停下。三个地方轮流连点，点到超过上限，
	/// 间隔一次比一次长，去掉哪一道才不会取决于舍入误差。
	fn operate(i: i32) -> (bool, (i32, i32), Option<[f32; 2]>) {
		let over = (24..60).contains(&i) || (72..90).contains(&i) || (100..600).contains(&i);
		let step = f64::from((i - 200).clamp(0, 360));
		let place = (500 + (300.0 * (step * 0.05).sin()).round() as i32, 400 + (200.0 * (1.0 - (step * 0.03).cos())).round() as i32);
		let press = (0..25).find(|k| 120 + 8 * k + k * (k - 1) / 2 == i).map(|k| [(40 + k % 3 * 60) as f32, 50.0]);
		(over, place, press)
	}

	/// 几道水波的数量、各道年龄之和、强度按次序加权的和。
	fn sum_up(waves: &[Vec4]) -> [f32; 3] {
		[waves.len() as f32, waves.iter().map(|w| w[2]).sum(), waves.iter().zip(1_u8..).map(|(w, n)| w[3] * f32::from(n)).sum()]
	}

	/// 每次刷新把 `ours` 算出来的几项和 `table` 对一遍，差不能超过 `allowed`。表里每行开头是第几次刷新。
	fn compare(table: &str, allowed: &[f32], mut ours: impl FnMut(i32) -> Vec<f32>) {
		let mut rows = table.lines().map(|l| l.split(',').map(|v| v.parse::<f32>().unwrap()).collect::<Vec<_>>()).peekable();
		for i in 0..960_i32 {
			let ours = ours(i);
			let Some(row) = rows.next_if(|r| r[0] as i32 == i) else {
				continue;
			};
			assert_eq!((ours.len(), ours.len()), (row.len() - 1, allowed.len()));
			let same = ours.iter().zip(&row[1..]).zip(allowed).all(|((a, b), most)| (a - b).abs() < *most);
			assert!(same, "第 {i} 次刷新：{ours:?}，WPF 版是 {row:?}");
		}
		assert!(rows.next().is_none());
	}

	/// 三张表都是用 WPF 版的 C# 源码（指针光、水波、拖动弹簧、图标的光）按同样的操作算出来的。
	/// 每行是第几次刷新、光、抬起、横竖形变，再加上水波。
	#[test]
	fn matches_the_wpf_version() {
		let mut motion = Motion::default();
		compare(include_str!("motion.csv"), &[0.001; 7], |i| {
			let (at, (over, place, press)) = (1.0 + f64::from(i) * STEP, operate(i));
			if let Some(point) = press {
				motion.press(point, at, 1.5);
			}
			let look = motion.look(&Scene { over, place, ..scene() }, at).0;
			[look.hover, look.elastic[1], look.travel[0], look.travel[1]].into_iter().chain(sum_up(&look.waves[..look.wave_count])).collect()
		});
	}

	/// 换了材质、换成简单动效以后也一样，还有十个图标先后飞来落下。
	#[test]
	fn other_materials_match_the_wpf_version() {
		let gel = GlassStyle { elasticity: 96, deform: 85, damping: 30, inertia: 88, ripple: 90, ..GlassStyle::STANDARD };
		let quick = GlassStyle {
			speed: 170, elasticity: 20, damping: 90, decay: 25, ripple: 40, landing: 30, flight_light: 100, impact_shape: 90, velocity_response: 30, ..GlassStyle::STANDARD
		};
		// 位置在 WPF 版里取了整，最多八处光各差一点。
		let allowed = [0.001, 0.001, 0.001, 0.001, 0.1, 0.001, 0.005, 0.1, 0.001, 0.01, 0.1, 5.0, 5.0, 5.0, 0.03, 0.01];
		for (table, style, detail) in [(include_str!("motion-gel.csv"), gel, Detail::Full), (include_str!("motion-basic.csv"), quick, Detail::Basic)] {
			let manner = Manner { style, detail };
			let mut motion = Motion { manner, ..Default::default() };
			let time = |i: i32| 1.0 + f64::from(i) * STEP;
			compare(table, &allowed, |i| {
				let (at, (over, place, press)) = (time(i), operate(i));
				if let Some(point) = press {
					motion.press(point, at, 1.5);
				}
				let color = [1.0, 0.5, 0.25];
				for k in 0..10 {
					let flight = Flight::new(Rect::new(100 + k * 150, 1200, 72, 72), Rect::new(600 + k * 20, 500 + k * 11, 72, 72), 0.0);
					if i == 300 + k * 9 {
						motion.fly(flight, time(i), color);
					} else if i == 300 + k * 9 + 126 {
						motion.touch_down([(156 + k * 20) as f32, (96 + k * 11) as f32], 72.0, flight.energy(1.0, 1.5, style.velocity_response), color, at, 1.5);
					}
				}
				let look = motion.look(&Scene { manner, over, place, outer: Rect::new(place.0 - 20, place.1 - 20, 640, 440), ..scene() }, at).0;
				let clicks = motion.ripples.len();
				let lamps = look.lamps[..2 * look.lamp_count].as_chunks::<2>().0;
				let total = |value: fn(&[Vec4; 2]) -> f32| lamps.iter().map(value).sum::<f32>();
				[look.hover, look.elastic[1], look.travel[0], look.travel[1]]
					.into_iter()
					.chain(sum_up(&look.waves[..clicks]))
					.chain(sum_up(&look.waves[clicks..look.wave_count]))
					.chain([lamps.len() as f32, total(|l| l[0][0]), total(|l| l[0][1]), total(|l| l[0][2]), total(|l| l[0][3]), total(|l| l[1][3])])
					.collect()
			});
		}
	}

	#[test]
	fn still_glass_never_moves() {
		let still = Scene { manner: Manner { detail: Detail::Still, ..Default::default() }, over: true, approach: 0.5, target: true, ..scene() };
		let mut motion = Motion::default();
		motion.press([1.0, 1.0], 1.0, 1.0);
		motion.birth(1.0);
		motion.roll(1.0);
		motion.fly(Flight::new(Rect::new(0, 0, 9, 9), Rect::new(90, 90, 9, 9), 0.0), 1.0, [1.0; 3]);
		let look = motion.look(&still, 1.1);
		assert_eq!(look, (Look { target: true, pointer: look.0.pointer, ..Default::default() }, false));
	}

	#[test]
	fn new_fence_grows_and_sweep_crosses_once() {
		let mut motion = Motion::default();
		motion.birth(1.0);
		assert!((motion.look(&scene(), 1.0).0.travel[3] - 0.94).abs() < 1e-5);
		assert!((finish(&mut motion, &scene(), 1.0) - 0.36).abs() < 0.01);
		assert_eq!(motion.look(&scene(), 2.0).0.travel[3], 0.0);
		// 标准材质没有扫光，开了的在鼠标移入时扫一次，刚换过标签时不扫。
		let style = GlassStyle { hover_sweep: 50, ..GlassStyle::STANDARD };
		let over = Scene { manner: Manner { style, ..Default::default() }, over: true, ..scene() };
		let away = Scene { over: false, ..over };
		motion.look(&over, 3.0);
		let look = motion.look(&over, 3.2).0;
		assert!((look.travel[2] - 0.34).abs() < 0.001 && look.elastic[3] == 0.5, "{look:?}");
		assert_eq!(motion.look(&over, 3.6).0.travel[2], 0.0);
		motion.look(&away, 4.0);
		motion.slide([0.0, 0.0, 9.0, 9.0], None, 4.0);
		motion.look(&Scene { capsule: [9.0, 0.0, 18.0, 9.0], ..away }, 4.1);
		motion.look(&over, 4.3);
		assert_eq!(motion.look(&over, 4.4).0.travel[2], 0.0);
	}

	#[test]
	fn material_changes_with_the_tab() {
		let gel = GlassStyle { softness: 14, ..GlassStyle::STANDARD };
		let mut motion = Motion::default();
		motion.slide(Vec4::default(), Some(gel), 1.0);
		let look = motion.look(&scene(), 1.125);
		assert_eq!(look.0.mix, Some((gel, 0.5)));
		assert!(look.1);
		assert_eq!((motion.look(&scene(), 1.26).0.mix, motion.look(&scene(), 1.26).1), (None, false));
	}

	#[test]
	fn pace_follows_the_quality_settings() {
		let standard = GlassQuality::STANDARD;
		let plain = Pace::new(&standard, true, false, false);
		assert_eq!((plain.detail, (plain.interval * 60.0).round()), (Detail::Full, 1.0));
		// 60 帧在 240 赫兹的屏上每四次刷新画一次，刷新早到一点也算。
		assert!(plain.due(1.0, 1.0166) && !plain.due(1.0, 1.0125));
		assert_eq!(Pace::new(&standard, false, false, false).detail, Detail::Still);
		assert_eq!(Pace::new(&GlassQuality { motion: 1, ..standard }, true, false, false).detail, Detail::Basic);
		for (full, saving) in [(true, false), (false, true)] {
			assert_eq!((Pace::new(&standard, true, full, saving).interval * 15.0).round(), 1.0);
			let stop = GlassQuality { fullscreen: 2, saver: 2, ..standard };
			assert_eq!((Pace::new(&stop, true, full, saving).detail, Pace::film(&stop, full, saving)), (Detail::Still, None));
			let ignore = GlassQuality { fullscreen: 0, saver: 0, fps: 0, ..standard };
			assert_eq!(Pace::new(&ignore, true, full, saving), Pace { detail: Detail::Full, interval: 0.0 });
		}
		// 用户关了动效，动态壁纸照样播放。
		assert_eq!(Pace::film(&GlassQuality { motion: 0, ..standard }, false, false), Some(plain.interval));
	}

	#[test]
	fn bridge_spans_the_gap() {
		let from = Rect::new(0, 0, 100, 100);
		let (area, [x, y, half, thickness]) = bridge(from, Rect::new(160, 0, 100, 100), 1.0, 80).unwrap();
		assert_eq!((area, [x, y], half), (Rect { left: 56, top: 14, right: 204, bottom: 86 }, [1.0, 0.0], 38.0));
		assert!((thickness - 15.6 * (1.0 - 0.65 * 60.0 / 180.0)).abs() < 0.001);
		assert_eq!(bridge(from, Rect::new(281, 0, 100, 100), 1.0, 80), None);
		assert_eq!(bridge(from, Rect::new(160, 0, 100, 100), 1.0, 0), None);
		// 叠在一起时横在中间。
		assert_eq!(bridge(from, Rect::new(20, 20, 100, 100), 1.0, 80).unwrap().1[..3], [1.0, 0.0, 30.0]);
		// 最远的斜着也放得下。
		let (area, _) = bridge(from, Rect::new(227, 227, 100, 100), 1.0, 80).unwrap();
		assert!(area.width() as f32 <= BRIDGE_ROOM && area.height() as f32 <= BRIDGE_ROOM);
	}

	#[test]
	fn capsule_slides_to_the_new_tab() {
		let (from, to) = ([0.0, 5.0, 100.0, 35.0], [100.0, 5.0, 200.0, 35.0]);
		let mut motion = Motion::default();
		let new = Scene { capsule: to, ..scene() };
		motion.slide(from, None, 1.0);
		assert_eq!(motion.look(&new, 1.0), (Look { capsule: from, ..motion.look(&new, 1.0).0 }, true));
		let middle = motion.look(&new, 1.125).0.capsule;
		assert!((middle[0] - 41.0).abs() < 0.1 && (middle[2] - 159.0).abs() < 0.1, "{middle:?}");
		assert_eq!((motion.look(&new, 1.26).0.capsule, motion.look(&new, 1.26).1), (to, false));
		// 从没有标签变成有标签，直接出现。
		motion.slide(Vec4::default(), None, 2.0);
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
		assert!((approach(area, Point { x: 342, y: 150 }, 1.0) - 0.5).abs() < 0.001);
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
