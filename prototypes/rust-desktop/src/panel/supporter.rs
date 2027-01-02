//! 赞助版「关于」页顶上的卡片：深色的卡面、五线谱纹样、感谢语和赞助编号。画法和数值照 WPF 版的 `Views/SponsorCard*.cs`。
//!
//! 每次显示出来播一遍，不到 3 秒：谱线从左往右画出，音符依次落下，最后落下一颗心，再斜着扫过一道光。
//! 播完就停着不动。点图标再扫一次光。系统关了动画就直接是播完的样子。

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use windows::Win32::Graphics::Direct2D::Common::{D2D1_BEZIER_SEGMENT, D2D1_FIGURE_BEGIN_FILLED, D2D1_FIGURE_BEGIN_HOLLOW, D2D1_FIGURE_END_CLOSED, D2D1_FIGURE_END_OPEN};
use windows::Win32::Graphics::Direct2D::{D2D1_ROUNDED_RECT, ID2D1PathGeometry};
use windows::Win32::UI::WindowsAndMessaging::IDC_HAND;
use windows::core::Result;
use windows_numerics::{Matrix3x2, Vector2};

use crate::metrics::now;
use crate::sponsor::Supporter;
use crate::text::settings as t;
use crate::ui::layout::Measure as _;
use crate::ui::paint::float;
use crate::ui::theme::Color;
use crate::ui::*;

const CORNER: f32 = 12.0;
/// 投影伸出卡片四周多宽，算的时候每个点代表多大。
const SHADOW: f32 = 44.0;
const SHADOW_STEP: f32 = 2.0;

/// 谱线从开始画到心落稳要几秒。
const PLAYED: f64 = 1.9;
const LINE_START: f64 = 0.1;
const LINE_SECONDS: f64 = 1.0;
const LAND_SECONDS: f64 = 0.5;
const HEART_START: f64 = 1.4;
/// 谱线画出来时前端淡入的一段，占全长多少。
const LINE_FADE: f64 = 0.16;
/// 谱线画起来以后多久扫光，扫多久。
const SHEEN_START: f64 = 1.7;
const SHEEN_SECONDS: f64 = 1.2;
/// 刚激活时从原来那张卡片的高度长到自己的高度要几秒，长得差不多了才播。
const GROW_SECONDS: f64 = 0.4;
const GROW_WAIT: f64 = 0.25;

/// 设计稿的卡片宽 612，纹样在 230 到 612 之间，下面的横坐标都照它写。
const LEFT: f64 = 230.0;
const RIGHT: f64 = 612.0;
const AMPLITUDE: f64 = 25.0;
const HEART_X: f64 = 546.0;

/// 横坐标、在第几条线上（0 是中间，负的在上）、边长、不透明度、斜几度、开始落下的时刻。
const NOTES: [(f64, f64, f32, f64, f32, f64); 4] = [(338.0, 1.0, 11.0, 0.62, -8.0, 0.5), (388.0, 0.0, 12.0, 0.72, -5.0, 0.7), (438.0, -1.0, 13.0, 0.82, 3.0, 0.9), (488.0, 0.5, 14.0, 0.92, 8.0, 1.1)];

/// 卡片宽的时候往左接着排的音符，排完从头再来。第一项是离右边一个多远。
const MORE_NOTES: [(f64, f64, f32, f64, f32); 9] = [
	(104.0, -0.5, 13.0, 0.78, 6.0),
	(62.0, 0.5, 12.0, 0.66, -4.0),
	(62.0, 1.0, 11.0, 0.56, -8.0),
	(118.0, -1.0, 13.0, 0.8, 5.0),
	(58.0, 0.0, 12.0, 0.7, -3.0),
	(132.0, 1.0, 12.0, 0.62, -7.0),
	(66.0, -0.5, 13.0, 0.76, 4.0),
	(60.0, -1.0, 12.0, 0.68, 8.0),
	(60.0, 0.5, 11.0, 0.56, -5.0),
];

const fn rgb(r: u8, g: u8, b: u8, a: f32) -> Color {
	[r as f32 / 255.0, g as f32 / 255.0, b as f32 / 255.0, a]
}

const GOLD: Color = rgb(0xF0, 0xD9, 0xAC, 1.0);
const NOTE: Color = rgb(0xFF, 0xE9, 0xC2, 1.0);
const LINE_FROM: Color = rgb(0xF3, 0xD9, 0xA6, 1.0);
const LINE_TO: Color = rgb(0xFF, 0xF0, 0xCF, 1.0);
const SHEEN: Color = rgb(0xFF, 0xF4, 0xDC, 1.0);

/// 换成这么不透明。
const fn at([r, g, b, _]: Color, alpha: f32) -> Color {
	[r, g, b, alpha]
}

const fn white(alpha: f32) -> Tone {
	Tone::Own([1.0, 1.0, 1.0, alpha], false)
}

fn lerp(from: f64, to: f64, at: f64) -> f64 {
	from + (to - from) * at
}

fn smooth(at: f64) -> f64 {
	let at = at.clamp(0.0, 1.0);
	at * at * (3.0 - 2.0 * at)
}

/// 谱线之间隔多远，越往右越宽。
fn gap(x: f64) -> f64 {
	6.5 + (x - 250.0) * 0.009
}

/// 纹样在卡片上怎么摆。贴着右边，卡片窄或者左上角的文字长时横向压缩、放平起伏，不压到文字。
/// 卡片比设计稿宽时谱线往左接着延伸，直到铺满。延伸的样子只由到右边的距离决定，拉窗口时不会跳。
#[derive(Clone, Copy, Debug, PartialEq)]
struct Placement {
	width: f64,
	/// 设计稿左端在卡片上的位置。
	origin: f64,
	scale: f64,
	middle: f64,
	amplitude: f64,
	/// 谱线实际从哪里开始。
	left: f64,
	/// 延伸了多少，1 是铺满了。
	grown: f64,
	/// 左上角那块文字的右下角，和感谢语的右上角。
	header: (f64, f64),
	title: (f64, f64),
}

impl Placement {
	fn new(width: f64, header: (f64, f64), title: (f64, f64)) -> Self {
		let art = (width - header.0 + 90.0).clamp(230.0, RIGHT - LEFT);
		let (origin, scale) = (width - art, art / (RIGHT - LEFT));
		let middle = header.1 + 30.0;
		let mut amplitude = AMPLITUDE;
		let mut x = LEFT;
		while x <= RIGHT && origin + (x - LEFT) * scale < header.0 + 8.0 {
			let wave = ((x - 262.0) / 104.0).sin();
			if wave > 0.0 {
				amplitude = amplitude.min((middle - 2.0 * gap(x) - header.1 - 4.0) / wave);
			}
			x += 6.0;
		}
		// 设计稿的纹样整个摆得下以后，左端从链接下方慢慢移到卡片左边。
		let grown = ((width - header.0 - 292.0) / 420.0).clamp(0.0, 1.0);
		let left = if grown > 0.0 { lerp(header.0 - 90.0, 0.0, smooth(grown)) } else { origin };
		Self { width, origin, scale, middle, amplitude: amplitude.max(0.0), left, grown, header, title }
	}

	/// 谱线开始的横坐标，按设计稿算。
	fn start(&self) -> f64 {
		LEFT + (self.left - self.origin) / self.scale
	}

	/// 左端淡入多长，占全长多少。
	fn fade(&self) -> f64 {
		let long = if self.origin == self.left { (self.width - self.left) * 0.4 } else { lerp(153.0, self.header.0 + 40.0, self.grown) };
		long / (self.width - self.left)
	}

	fn x(&self, x: f64) -> f64 {
		self.origin + (x - LEFT) * self.scale
	}

	fn y(&self, x: f64, line: f64) -> f64 {
		let more = LEFT - x;
		if more <= 0.0 {
			return self.middle - self.amplitude * ((x - 262.0) / 104.0).sin() + line * gap(x);
		}
		// 往左波长逐渐放长、起伏略大，线的间隔慢慢收放，像一条飘带。
		let phase = (LEFT - 262.0) / 104.0 - more / 172.0 - (1.0 / 104.0 - 1.0 / 172.0) * 160.0 * (1.0 - (-more / 160.0).exp());
		let free = smooth((self.x(x) - self.header.0.max(self.title.0) - 8.0) / 280.0);
		let gap = gap(LEFT) + 1.1 * (1.0 - (more / 270.0).cos()) * free;
		// 在左上角的文字和感谢语中间经过时只轻轻起伏，走出去再放开。
		let calm = ((self.middle - self.header.1).min(self.title.1 - self.middle) - 2.0 * gap - 3.0).clamp(0.0, 8.0);
		let amplitude = lerp(calm, 32.0 + 5.0 * (phase * 0.41).sin(), free);
		// 感谢语伸到接头下面时过渡得快一些，免得谱线垂下去碰到它。
		let blend = lerp(40.0, 110.0, smooth((self.origin - self.title.0) / 120.0));
		self.middle - lerp(self.amplitude, amplitude, smooth(more / blend)) * phase.sin() + line * gap
	}
}

/// 谱线从左到右的颜色：左端看不见，走完淡入的一段时 34%，右端 50%。
fn line_color(at: f64, shown: f64) -> Color {
	let past = ((at - shown) / (1.0 - shown)).max(0.0);
	let alpha = if at < shown { at / shown * 0.34 } else { 0.34 + past * 0.16 };
	let mix = |i: usize| lerp(f64::from(LINE_FROM[i]), f64::from(LINE_TO[i]), past) as f32;
	[mix(0), mix(1), mix(2), alpha as f32]
}

/// 谱线画到 `progress` 时的渐变。前端多走一段淡入的长度，走完时整条都是最后的样子。
fn line_stops(progress: f64, shown: f64) -> Vec<(f32, Color)> {
	let front = (1.0 - (1.0 - progress).powi(2)) * (1.0 + LINE_FADE);
	let whole = progress >= 1.0;
	let mut stops: Vec<(f32, Color)> = [0.0, shown, 1.0].into_iter().filter(|&p| whole || p < front - LINE_FADE).map(|p| (p as f32, line_color(p, shown))).collect();
	if !whole {
		let solid = (front - LINE_FADE).clamp(0.0, 1.0);
		let end = front.min(1.0);
		let last = line_color(end, shown);
		stops.push((solid as f32, line_color(solid, shown)));
		stops.push((end as f32, at(last, last[3] * ((front - 1.0) / LINE_FADE).clamp(0.0, 1.0) as f32)));
	}
	stops
}

/// 一个音符落到哪一步了：离最后的位置多高、多大、多不透明。边落边显出来，略微过头再回到位。
fn landed(progress: f64) -> (f64, f64, f64) {
	let back = progress - 1.0;
	let landed = 1.0 + 2.4 * back.powi(3) + 1.4 * back * back;
	(22.0 * (1.0 - landed), 0.6 + 0.4 * landed, (progress / 0.4).min(1.0))
}

/// 设计稿里扫光的 cubic-bezier(.3, .1, .2, 1)。
fn sheen(progress: f64) -> f64 {
	let curve = |a: f64, b: f64, t: f64| 3.0 * a * t * (1.0 - t).powi(2) + 3.0 * b * t * t * (1.0 - t) + t.powi(3);
	let (mut low, mut high) = (0.0, 1.0);
	for _ in 0..30 {
		let middle = (low + high) / 2.0;
		if curve(0.3, 0.2, middle) < progress { low = middle } else { high = middle }
	}
	curve(0.1, 1.0, (low + high) / 2.0)
}

/// 标准正态分布的累积值，用逻辑函数近似，投影上看不出差别。
fn coverage(x: f32) -> f32 {
	1.0 / (1.0 + (-0.070_56 * x * x * x - 1.5976 * x).exp())
}

/// 两层投影叠成一张图。大的一层比卡片四周各缩一点、往下、很散；小的一层紧贴卡片，看得出圆角。
fn shadow(width: f32, height: f32, dark: bool) -> Picture {
	// 颜色、不透明度、往下多少、模糊的标准差。
	let (far, far_alpha, far_y, far_sigma) = if dark { ([48.0, 34.0, 130.0], 0.55, 10.0, 14.0) } else { ([58.0, 40.0, 150.0], 0.45, 12.0, 13.0) };
	let (near, near_alpha, near_y, near_sigma) = if dark { ([10.0, 8.0, 40.0], 0.28, 2.0, 3.0) } else { ([20.0, 16.0, 60.0], 0.18, 2.0, 2.5) };
	const SHRINK: f32 = 10.0;
	let (across, down) = (width + SHADOW * 2.0, height + SHADOW * 2.0);
	let (columns, rows) = ((across / SHADOW_STEP).ceil(), (down / SHADOW_STEP).ceil());
	let place = |i: usize, all: f32, count: f32| (i as f32 + 0.5) * all / count - SHADOW;
	let spread = |p: f32, long: f32| coverage((p - SHRINK) / far_sigma) - coverage((p - long + SHRINK) / far_sigma);
	let byte = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
	let sides: Vec<(f32, f32)> = (0..columns as usize).map(|x| place(x, across, columns)).map(|x| (x, spread(x, width))).collect();
	let mut pixels = Vec::with_capacity(columns as usize * rows as usize * 4);
	for y in 0..rows as usize {
		let y = place(y, down, rows);
		let tall = spread(y - far_y, height);
		for &(x, wide) in &sides {
			let (qx, qy) = ((x - width / 2.0).abs() - width / 2.0 + CORNER, (y - near_y - height / 2.0).abs() - height / 2.0 + CORNER);
			let distance = qx.max(0.0).hypot(qy.max(0.0)) + qx.max(qy).min(0.0) - CORNER;
			let a = near_alpha * coverage(-distance / near_sigma);
			let b = far_alpha * wide * tall;
			// 散的一层在上面。
			let under = a * (1.0 - b);
			let mix = |i: usize| byte((far[i] * b + near[i] * under) / 255.0);
			pixels.extend([mix(2), mix(1), mix(0), byte(b + under)]);
		}
	}
	Picture::new(columns as u32, rows as u32, pixels)
}

/// 24×24 的爱心，徽章上的也是它。
fn heart(c: &Canvas) -> Result<ID2D1PathGeometry> {
	let point = |x: f32, y: f32| Vector2 { x, y };
	let curves = [
		[(5.4, 16.0), (2.5, 12.6), (2.5, 8.7)],
		[(2.5, 5.8), (4.7, 3.6), (7.5, 3.6)],
		[(9.3, 3.6), (11.0, 4.5), (12.0, 6.0)],
		[(13.0, 4.5), (14.7, 3.6), (16.5, 3.6)],
		[(19.3, 3.6), (21.5, 5.8), (21.5, 8.7)],
		[(21.5, 12.6), (18.6, 16.0), (12.0, 20.6)],
	];
	unsafe {
		let path = c.context.GetFactory()?.CreatePathGeometry()?;
		let sink = path.Open()?;
		sink.BeginFigure(point(12.0, 20.6), D2D1_FIGURE_BEGIN_FILLED);
		for [a, b, to] in curves {
			sink.AddBezier(&D2D1_BEZIER_SEGMENT { point1: point(a.0, a.1), point2: point(b.0, b.1), point3: point(to.0, to.1) });
		}
		sink.EndFigure(D2D1_FIGURE_END_CLOSED);
		sink.Close()?;
		Ok(path)
	}
}

/// 按 CSS 的 `linear-gradient(角度)` 摆：0 度朝上，顺时针转，两头正好对着最远的两个角。
fn slanted(area: Area, degrees: f32) -> ((f32, f32), (f32, f32)) {
	let (sin, cos) = degrees.to_radians().sin_cos();
	let half = ((area.width * sin).abs() + (area.height * cos).abs()) / 2.0;
	let (x, y) = area.middle();
	((x - sin * half, y + cos * half), (x + sin * half, y - cos * half))
}

/// 画卡面：底色、两处光、香槟金的细边和卡片外的投影。高对比度主题下只有底色和边。
fn draw_face(c: &Canvas, area: Area, shadow: &Picture) -> Result<()> {
	let line = c.hair();
	let edge = area.shrink([line / 2.0; 4]);
	let round = |area: Area, corner: f32| D2D1_ROUNDED_RECT { rect: float(area), radiusX: corner, radiusY: corner };
	if c.palette.contrast {
		c.fill(area, CORNER, c.palette.base);
		c.outline(area, CORNER, c.palette.text, line);
		return Ok(());
	}
	c.stretch(shadow, None, area.inflate(SHADOW))?;
	let (from, to) = slanted(area, 118.0);
	let ground = c.linear(from, to, &[(0.0, rgb(0x12, 0x14, 0x2B, 1.0)), (0.52, rgb(0x1A, 0x18, 0x40, 1.0)), (1.0, rgb(0x25, 0x1C, 0x55, 1.0))])?;
	// 卡片比设计稿宽时两处光跟着铺开，中间不会空出一大片平的底色。
	let spread = (area.width / 612.0).max(1.0).sqrt();
	let glow = |x: f32, y: f32, wide: f32, tall: f32, tone: Color| c.radial((area.x + area.width * x, area.y + area.height * y), (wide * spread, tall), &[(0.0, tone), (1.0, at(tone, 0.0))]);
	let low = glow(0.08, 1.18, 266.0, 168.0, rgb(56, 92, 220, 97.0 / 255.0))?;
	let high = glow(0.88, -0.12, 294.0, 182.0, rgb(126, 104, 255, 140.0 / 255.0))?;
	let gold = rgb(255, 232, 190, 1.0);
	let (from, to) = slanted(area, 120.0);
	let rim = c.linear(from, to, &[(0.0, at(gold, 0.75)), (0.32, at(gold, 0.12)), (0.62, at(gold, 0.08)), (1.0, at(gold, 0.62))])?;
	unsafe {
		c.context.FillRoundedRectangle(&round(area, CORNER), &ground);
		c.context.FillRoundedRectangle(&round(area, CORNER), &low);
		c.context.FillRoundedRectangle(&round(area, CORNER), &high);
		c.context.DrawRoundedRectangle(&round(edge, CORNER - line / 2.0), &rim, line, None);
	}
	Ok(())
}

/// 画纹样播到第 `played` 秒的样子，左上角在原点。
fn draw_score(c: &Canvas, place: &Placement, played: f64) -> Result<()> {
	let progress = ((played - LINE_START) / LINE_SECONDS).clamp(0.0, 1.0);
	if progress > 0.0 {
		let brush = c.linear((place.left as f32, 0.0), (place.width as f32, 0.0), &line_stops(progress, place.fade()))?;
		unsafe {
			let path = c.context.GetFactory()?.CreatePathGeometry()?;
			let sink = path.Open()?;
			for line in -2..=2 {
				let point = |x: f64| Vector2 { x: place.x(x) as f32, y: place.y(x, f64::from(line)) as f32 };
				let start = place.start();
				sink.BeginFigure(point(start), D2D1_FIGURE_BEGIN_HOLLOW);
				let mut x = start + 4.0;
				while x < RIGHT {
					sink.AddLine(point(x));
					x += 4.0;
				}
				sink.AddLine(point(RIGHT));
				sink.EndFigure(D2D1_FIGURE_END_OPEN);
			}
			sink.Close()?;
			c.context.DrawGeometry(&path, &brush, 1.0, None);
		}
	}
	let mut base = Matrix3x2::identity();
	unsafe { c.context.GetTransform(&mut base) };
	// 一个音符落到线上。`draw` 画在原点。
	let land = |start: f64, (x, y): (f64, f64), angle: f32, opacity: f64, draw: &dyn Fn(Color) -> Result<()>| {
		let progress = ((played - start) / LAND_SECONDS).clamp(0.0, 1.0);
		if progress <= 0.0 {
			return Ok(());
		}
		let (above, size, shown) = landed(progress);
		let moved = Matrix3x2::scale(size as f32, size as f32) * Matrix3x2::rotation(angle) * Matrix3x2::translation(x as f32, (y - above) as f32) * base;
		unsafe { c.context.SetTransform(&moved) };
		let drawn = draw(at(NOTE, (opacity * shown) as f32));
		unsafe { c.context.SetTransform(&base) };
		drawn
	};
	let note = |x: f64, line: f64, size: f32, opacity: f64, angle: f32, start: f64| {
		// 铺得越宽，谱线画到右边越晚，落下的先后改按在整条谱线上的位置排。
		let along = (place.x(x) - place.left) / (place.width - place.left);
		let start = lerp(start, 0.3 + 0.85 * along, (place.grown * 2.0).min(1.0));
		land(start, (place.x(x), place.y(x, line)), angle, opacity, &|tone| {
			let rect = float(Area::new(-size / 2.0, -size / 2.0, size, size));
			unsafe { c.context.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect, radiusX: 3.0, radiusY: 3.0 }, c.ink(tone)) };
			Ok(())
		})
	};
	let mut x = NOTES[0].0;
	for &(step, line, size, opacity, angle) in MORE_NOTES.iter().cycle() {
		x -= step;
		// 左上角的文字下面不放音符，走出去以后逐渐显出来。
		let shown = smooth((place.x(x) - place.header.0 - 24.0) / 160.0);
		if shown <= 0.0 {
			break;
		}
		note(x, line, size, opacity * shown, angle, 0.5)?;
	}
	for (x, line, size, opacity, angle, start) in NOTES {
		note(x, line, size, opacity, angle, start)?;
	}
	let shape = heart(c)?;
	land(HEART_START, (place.x(HEART_X), place.y(HEART_X, -1.0)), 0.0, 1.0, &|tone| {
		unsafe {
			let mut now = Matrix3x2::identity();
			c.context.GetTransform(&mut now);
			c.context.SetTransform(&(Matrix3x2::scale(0.84, 0.84) * Matrix3x2::translation(-10.0, -10.0) * now));
			c.context.FillGeometry(&shape, c.ink(tone), None);
		}
		Ok(())
	})
}

/// 斜 18 度、宽 210 的一条淡光，走到 `at`。
fn draw_sheen(c: &Canvas, area: Area, progress: f64) -> Result<()> {
	if progress <= 0.0 || progress >= 1.0 {
		return Ok(());
	}
	let (x, y) = (area.x - 155.0 + (area.width + 408.0) * progress as f32, area.middle().1);
	let (sin, cos) = 18f32.to_radians().sin_cos();
	let stops = [(0.0, 0.0), (0.2, 0.03), (0.5, 0.1), (0.8, 0.03), (1.0, 0.0)].map(|(place, alpha)| (place, at(SHEEN, alpha)));
	let brush = c.linear((x - cos * 105.0, y - sin * 105.0), (x + cos * 105.0, y + sin * 105.0), &stops)?;
	unsafe { c.context.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: float(area), radiusX: CORNER, radiusY: CORNER }, &brush) };
	Ok(())
}

/// 投影是按多宽多高、深色还是浅色算的，和算好的图。
type Shadow = ((u32, u32, bool), Rc<Picture>);

#[derive(Default)]
struct Inner {
	shadow: RefCell<Option<Shadow>>,
	/// 谱线、扫光、长高各从什么时候开始，空的是不在播。
	played: Cell<Option<f64>>,
	shone: Cell<Option<f64>>,
	grown: Cell<Option<f64>>,
}

/// 卡片播到哪里了。
#[derive(Default)]
pub struct Card(Rc<Inner>);

/// 卡片上的文字，边距和行高照设计稿。
const EDGE: f32 = 24.0;
const TOP: f32 = 22.0;
const ICON: f32 = 56.0;
const LEAST: f32 = 212.0;

fn title_words() -> Words {
	Words { size: 23.0, weight: 600, line: Some(32.0), tone: white(1.0), gilded: Some((416.0, 36.0)), ..Words::new(t::sponsor_thanks_title(), 23.0) }
}

/// 卡片上的一行链接点了做什么：官网，和感谢多少位用户。
pub struct Links<T> {
	pub website: Act<T>,
	pub thanks: (String, Act<T>),
}

impl Card {
	/// 从头播一遍，`wait` 秒以后开始。
	fn play_after(&self, wait: f64, animations: bool) {
		let start = animations.then(|| now() + wait);
		self.0.played.set(start);
		self.0.shone.set(start.map(|s| s + SHEEN_START));
	}

	pub fn play(&self, animations: bool) {
		self.0.grown.set(None);
		self.play_after(0.0, animations);
	}

	/// 刚激活：从原来那张卡片长出来再播。
	pub fn grow(&self, animations: bool) {
		self.play_after(GROW_WAIT, animations);
		self.0.grown.set(animations.then(now));
	}

	/// 再扫一次光。
	pub fn shine(&self, animations: bool) {
		if animations {
			self.0.shone.set(Some(now()));
		}
	}

	pub fn stop(&self) {
		self.play_after(0.0, false);
		self.0.grown.set(None);
	}

	/// 还在长高，页面要跟着重排。
	pub fn growing(&self) -> bool {
		self.0.grown.get().is_some_and(|g| now() < g + GROW_SECONDS + 0.05)
	}

	pub fn moving(&self) -> bool {
		let at = now();
		self.growing() || self.0.played.get().is_some_and(|p| at < p + PLAYED + 0.05) || self.0.shone.get().is_some_and(|s| at < s + SHEEN_SECONDS + 0.05)
	}

	/// 长到哪了：0 是原来的高度，1 是长好了。后面是卡面、里面的内容和原来那张卡片各多不透明。
	pub fn grown(&self) -> (f32, f32, f32, f32) {
		let Some(start) = self.0.grown.get() else {
			return (1.0, 1.0, 1.0, 0.0);
		};
		let past = now() - start;
		let part = |from: f64, to: f64| ((past - from) / (to - from)).clamp(0.0, 1.0);
		(1.0 - (1.0 - part(0.0, GROW_SECONDS) as f32).powi(3), part(0.0, 0.2) as f32, part(0.12, 0.36) as f32, 1.0 - part(0.0, 0.15) as f32)
	}

	/// 整张卡片。`from` 是原来那张卡片的高度，刚激活时从它长起来。
	pub fn view<T: 'static>(&self, icon: Option<Rc<Picture>>, version: &str, links: Links<T>, supporter: Supporter, from: f32, shine: impl Fn(&mut T) + 'static) -> Node<T> {
		let (grown, face, body, _) = self.grown();
		let number = supporter.number();
		let small = |words: &str| text(words).line_height(18.0).tone(white(0.62));
		let links = linked(vec![(t::website_link().to_owned(), Some(links.website)), ("  ·  ".to_owned(), None), (links.thanks.0, Some(links.thanks.1))]).quiet_links(Tone::Own(GOLD, true)).tone(white(0.62)).line_height(18.0);
		let corner_words = links_words(&links);
		let badge = {
			let mark = sketch(8.7, 7.8, Rc::new(|c: &Canvas, area: Area| badge_heart(c, area))).margin(1.2, 1.0, 7.1, 0.0).at(Align::Center);
			let label = text(t::sponsor_badge()).bold().unwrapped().tone(Tone::Own(GOLD, true)).at(Align::Center);
			let plate = sketch(0.0, 0.0, Rc::new(|c: &Canvas, area: Area| {
				let gold = c.palette.tone(Tone::Own(GOLD, true));
				if !c.palette.contrast {
					c.fill(area, 12.0, at(gold, 0.08));
				}
				c.outline(area, 12.0, if c.palette.contrast { gold } else { at(gold, 0.55) }, c.hair());
				Ok(())
			}));
			stack(vec![plate.at(Align::Stretch), row(vec![mark, label]).margin(12.0, 0.0, 12.0, 0.0)]).tall(24.0).margin(16.0, 2.0, 0.0, -2.0).at(Align::Start)
		};
		let name = text(t::product_full_name()).size(18.0).bold().trimmed().line_height(24.0).tone(white(1.0)).fill().at(Align::Start);
		let head = row(vec![
			icon.map_or_else(nothing, |icon| press(picture(icon, ICON, ICON), shine).aside().pointer(IDC_HAND)).margin(0.0, 0.0, 16.0, 0.0).at(Align::Center),
			column(vec![row(vec![name, badge]), small(&t::version_label(version)), links]).fill().at(Align::Center),
		]);
		let title = Node { kind: Kind::Text(title_words(), Vec::new()), ..text("") };
		let count = column(vec![
			text(t::sponsor_number_label()).size(10.0).line_height(14.0).spaced(1.9).unwrapped().tone(Tone::Own(at(GOLD, 0.66), false)).at(Align::End),
			family(text(&number).size(27.0).line_height(32.0).spaced(2.4).unwrapped().tone(white(1.0)).gilded((90.0, 8.0))).at(Align::End),
		]);
		// 编号比感谢语的小字高，往上伸到大字那一行的右端。
		let note = row(vec![text(t::sponsor_thanks_note()).size(13.0).line_height(21.0).tone(white(0.76)).fill().at(Align::Start), count.margin(14.0, -46.0, 0.0, -1.0).at(Align::End)]);
		let content = column(vec![head, space(0.0, 49.0).growing(), title, note.margin(0.0, 4.0, 0.0, 0.0)]).padding(EDGE, TOP, EDGE, TOP).at_least(0.0, LEAST);
		let inner = self.0.clone();
		let back = sketch(0.0, 0.0, Rc::new(move |c: &Canvas, area: Area| inner.draw(c, area, &corner_words))).faint(face);
		let whole = stack(vec![back.at(Align::Stretch), content.faint(body)]);
		if grown < 1.0 { whole.tall(from + (LEAST - from) * grown) } else { whole }
	}
}

/// 链接那一行的文字，画纹样时要知道它占到哪里。
fn links_words<T>(links: &Node<T>) -> Words {
	if let Kind::Text(words, _) = &links.kind { words.clone() } else { Words::new("", 12.0) }
}

/// 编号用细一些的大字体。
fn family<T>(mut node: Node<T>) -> Node<T> {
	if let Kind::Text(words, _) = &mut node.kind {
		(words.family, words.weight) = (Some("Segoe UI Variable Display".into()), 300);
	}
	node
}

fn badge_heart(c: &Canvas, area: Area) -> Result<()> {
	let shape = heart(c)?;
	unsafe {
		let mut now = Matrix3x2::identity();
		c.context.GetTransform(&mut now);
		let ratio = (area.width / 19.0).min(area.height / 17.0);
		c.context.SetTransform(&(Matrix3x2::translation(-2.5, -3.6) * Matrix3x2::scale(ratio, ratio) * Matrix3x2::translation(area.x, area.y) * now));
		c.context.FillGeometry(&shape, c.ink(c.palette.tone(Tone::Own(GOLD, true))), None);
		c.context.SetTransform(&now);
	}
	Ok(())
}

impl Inner {
	fn draw(&self, c: &Canvas, area: Area, links: &Words) -> Result<()> {
		let area = c.snapped(area);
		let wanted = (area.width.to_bits(), area.height.to_bits(), c.palette.dark);
		if self.shadow.borrow().as_ref().is_none_or(|s| s.0 != wanted) {
			*self.shadow.borrow_mut() = Some((wanted, Rc::new(shadow(area.width, area.height, c.palette.dark))));
		}
		let shadow = self.shadow.borrow().as_ref().expect("刚算好").1.clone();
		draw_face(c, area, &shadow)?;
		if c.palette.contrast {
			return Ok(());
		}
		let at = now();
		let place = self.placement(c, area, links);
		let mut base = Matrix3x2::identity();
		unsafe {
			c.context.GetTransform(&mut base);
			c.context.SetTransform(&(Matrix3x2::translation(area.x, area.y) * base));
		}
		let drawn = c.clipped(Area { x: 0.0, y: 0.0, ..area }, || draw_score(c, &place, self.played.get().map_or(PLAYED, |p| (at - p).clamp(0.0, PLAYED))));
		unsafe { c.context.SetTransform(&base) };
		drawn?;
		draw_sheen(c, area, self.shone.get().map_or(1.0, |s| sheen(((at - s) / SHEEN_SECONDS).clamp(0.0, 1.0))))
	}

	/// 量出左上角的文字和感谢语占到哪里，谱线绕开它们。
	fn placement(&self, c: &Canvas, area: Area, links: &Words) -> Placement {
		let room = area.width - EDGE * 2.0;
		let beside = EDGE + ICON + 16.0;
		let (wide, tall) = c.text(links, room - ICON - 16.0);
		let header = (beside + wide, TOP + 24.0 + 18.0 + tall);
		let (title, high) = c.text(&title_words(), room);
		// 卡片长高的时候按长好以后的样子摆，谱线不会跟着动。
		let bottom = area.height.max(LEAST);
		let note = c.text(&Words { size: 13.0, line: Some(21.0), ..Words::new(t::sponsor_thanks_note(), 13.0) }, room - 104.0).1;
		let title = (EDGE + title, bottom - TOP - note - 4.0 - high);
		Placement::new(f64::from(area.width), (f64::from(header.0), f64::from(header.1)), (f64::from(title.0), f64::from(title.1)))
	}
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn the_score_follows_the_design_at_its_own_width() {
		let place = Placement::new(612.0, (264.0, 82.0), (174.0, 133.0));
		assert_eq!((place.origin, place.scale, place.middle), (230.0, 1.0, 112.0));
		assert_eq!(place.x(HEART_X), 546.0);
	}

	#[test]
	fn the_score_never_touches_the_words() {
		for width in (440..2200).step_by(20) {
			for (header, title) in [((264.0, 82.0), (174.0, 133.0)), ((330.0, 82.0), (320.0, 133.0))] {
				let place = Placement::new(f64::from(width), header, title);
				let mut x = place.start();
				while x < RIGHT {
					let at = place.x(x);
					if at < header.0 {
						assert!(place.y(x, -2.0) > header.1 - 0.5, "宽 {width}，{at} 处碰到了左上角的文字");
					}
					if at < title.0 && place.grown > 0.0 {
						assert!(place.y(x, 2.0) < title.1 + 0.5, "宽 {width}，{at} 处碰到了感谢语：{}", place.y(x, 2.0));
					}
					x += 4.0;
				}
			}
		}
	}

	#[test]
	fn motions_end_where_they_should() {
		assert_eq!(landed(1.0), (0.0, 1.0, 1.0));
		assert_eq!(landed(0.0).2, 0.0);
		assert!(landed(0.7).0 < 0.0);
		assert!(sheen(0.0) < 1e-6 && sheen(1.0) > 1.0 - 1e-6);
		assert!((sheen(0.5) - 0.811).abs() < 0.01, "{}", sheen(0.5));
		let shown = 0.4;
		assert_eq!(line_stops(1.0, shown).len(), 3);
		for step in 1..100 {
			let stops = line_stops(f64::from(step) / 100.0, shown);
			assert!(stops.is_sorted_by(|a, b| a.0 <= b.0), "{stops:?}");
		}
	}

	#[test]
	fn the_shadow_is_darkest_under_the_card() {
		let picture = shadow(600.0, 212.0, true);
		let alpha = |x: u32, y: u32| picture.pixels[((y * picture.width + x) * 4 + 3) as usize];
		assert_eq!((picture.width, picture.height), (344, 150));
		assert!(alpha(172, 75) > 150);
		assert_eq!(alpha(0, 0), 0);
	}
}
