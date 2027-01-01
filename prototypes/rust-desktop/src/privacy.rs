//! 隐私模式：哪些内容要打码，和打码以后的样子。规则和算法与 WPF 版 `Views/Privacy` 一致。

use crate::settings::{AppSettings, FenceSettings, PrivacyContent, PrivacyReveal};

/// 分开设置的区域。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Area {
	DesktopIcons,
	DesktopFences,
	PortalFences,
	SmartFences,
}

impl Area {
	pub const fn of(fence: &FenceSettings) -> Self {
		if fence.smart.is_some() {
			Self::SmartFences
		} else if fence.is_portal {
			Self::PortalFences
		} else {
			Self::DesktopFences
		}
	}
}

/// 一个地方此刻要怎么打码。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Mask {
	/// 隐私模式开着，不管这里打不打码。
	pub on: bool,
	pub icons: bool,
	pub names: bool,
	pub titles: bool,
	/// 鼠标指着的那一个露出来。
	pub reveal: bool,
	/// 文字模糊到什么程度，从 1 到 10。
	pub level: u8,
}

impl Mask {
	/// 一个图标此刻要不要打码。`shown` 是正指着它，正在改名的一直露着。
	pub const fn item(&self, shown: bool, editing: bool) -> Self {
		if editing || shown && self.reveal { Self { icons: false, names: false, ..*self } } else { *self }
	}

	/// 名称要模糊到什么程度，不打码时为空。
	pub fn blurred_name(&self) -> Option<u8> {
		self.names.then_some(self.level)
	}

	/// 标题要模糊到什么程度。`shown` 是鼠标正指着它。
	pub fn blurred_title(&self, shown: bool) -> Option<u8> {
		(self.titles && !(shown && self.reveal)).then_some(self.level)
	}

	/// 有没有什么要打码。
	pub const fn any(&self) -> bool {
		self.icons || self.names || self.titles
	}
}

/// 按设置算出一个区域要打码什么。`desktop` 是桌面或者本程序在前台。
pub fn mask(settings: &AppSettings, area: Area, desktop: bool) -> Mask {
	let areas = &settings.privacy_areas;
	let content = match area {
		Area::DesktopIcons => areas.desktop_icons,
		Area::DesktopFences => areas.desktop_fences,
		Area::PortalFences => areas.portal_fences,
		Area::SmartFences => areas.smart_fences,
	};
	let hides = settings.privacy_mode && !(settings.privacy_reveal == PrivacyReveal::DesktopActive && desktop);
	let PrivacyContent { icons, names, titles, .. } = content;
	Mask {
		on: settings.privacy_mode,
		icons: hides && icons,
		names: hides && names,
		titles: hides && titles && area != Area::DesktopIcons,
		reveal: settings.privacy_reveal == PrivacyReveal::Hover,
		level: settings.privacy_blur_level.clamp(1, 10) as u8,
	}
}

/// 模糊只管文字：每 DIP 画几像素，越少越模糊。0.35 时英文单词的轮廓还认得出来。
const DETAIL: [f32; 10] = [0.8, 0.65, 0.55, 0.45, 0.38, 0.33, 0.29, 0.25, 0.21, 0.17];
/// 模糊图四周留几像素，让模糊散开。
pub const PAD: usize = 1;
/// 方框模糊做几遍，约等于标准差 1.6 像素的高斯模糊。
const PASSES: usize = 4;
/// 文字模糊以后最浓的地方至少有多浓。细笔画模糊后很淡。
const PEAK: f64 = 0.6;
/// 往里这么多的范围内渐渐变浓，边上才不会像一条硬边的矩形。
const FEATHER: f64 = 0.5;
/// 图标换成多大的色团，画的时候再平滑放大。
pub const BLOB: usize = 32;
/// 色团最浓的地方有多浓，和往里多少的范围内渐渐变浓。
const THICK: f64 = 0.85;
const SOFT: f64 = 0.6;

/// 每 DIP 画几像素。
pub fn detail(level: u8) -> f32 {
	DETAIL[usize::from(level.clamp(1, 10)) - 1]
}

/// 0 时全透明，到 1 时不变。
fn fade(t: f64) -> f64 {
	let t = t.clamp(0.0, 1.0);
	t * t * 2.0f64.mul_add(-t, 3.0)
}

/// 图标换成的圆形色团：中心最浓，最外一圈全透明。形状和轮廓都看不出来，只剩图标的主色。
pub fn blob(color: [u8; 3]) -> Vec<u8> {
	let radius = (BLOB as f64 - 1.0) / 2.0;
	let away = |at: usize| (at as f64 - radius) / radius;
	(0..BLOB * BLOB)
		.flat_map(|i| {
			let (x, y) = (away(i % BLOB), away(i / BLOB));
			let alpha = THICK * fade((1.0 - x.hypot(y)) / SOFT);
			[color[2], color[1], color[0], 255].map(|c| (f64::from(c) * alpha).round_ties_even() as u8)
		})
		.collect()
}

/// 半径 1 的方框模糊，沿一个方向取自己和两边的平均，外面的当作透明。
fn smooth(source: &[i32], target: &mut [i32], (length, lines): (usize, usize), (step, next): (usize, usize)) {
	for line in 0..lines {
		for i in 0..length {
			let at = line * next + i * step;
			for channel in at..at + 4 {
				let before = if i > 0 { source[channel - step] } else { 0 };
				let after = if i + 1 < length { source[channel + step] } else { 0 };
				target[channel] = (before + source[channel] + after + 1) / 3;
			}
		}
	}
}

/// 把画得很小的字模糊开，放大以后像一条柔和的占位条，长短仍跟着文字。像素是预乘过透明度的 BGRA。
pub fn blur(pixels: &mut [u8], width: usize, height: usize) {
	let mut kept: Vec<i32> = pixels.iter().map(|&p| i32::from(p)).collect();
	let mut other = vec![0; kept.len()];
	for _ in 0..PASSES {
		smooth(&kept, &mut other, (width, height), (4, width * 4));
		smooth(&other, &mut kept, (height, width), (width * 4, 4));
	}
	// 按到中心的椭圆距离变淡，最外一圈全透明。只看离边多远的话，四条边正中还剩一点颜色，放大以后像被切断。
	let radius = |length: usize| ((length as f64 - 1.0) / 2.0).max(1.0);
	let away = |at: usize, length: usize| (at as f64 - (length as f64 - 1.0) / 2.0) / radius(length);
	let faded: Vec<f64> = kept
		.iter()
		.enumerate()
		.map(|(i, &value)| {
			let (x, y) = (away(i / 4 % width, width), away(i / 4 / width, height));
			f64::from(value) * fade((1.0 - (x * x + y * y).sqrt()) / FEATHER)
		})
		.collect();
	let peak = faded.iter().skip(3).step_by(4).copied().fold(0.0, f64::max);
	let gain = if peak > 0.0 { (PEAK * 255.0 / peak).max(1.0) } else { 1.0 };
	for (to, from) in pixels.iter_mut().zip(faded) {
		// 和 C# 一样，正好一半时取偶数。
		*to = (from * gain).round_ties_even().clamp(0.0, 255.0) as u8;
	}
}

#[cfg(test)]
mod tests {
	use super::*;

	fn sample(width: usize, height: usize, mut seed: u32) -> Vec<u8> {
		(0..width * height)
			.flat_map(|_| {
				seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12345);
				let alpha = if (seed >> 16) % 5 == 0 { (seed >> 20) as u8 } else { 0 };
				[alpha / 2, alpha / 3, alpha, alpha]
			})
			.collect()
	}

	/// 对照的数据用 WPF 版的 C# 源码算出来。
	#[test]
	fn matches_wpf() {
		let mut wide = sample(12, 5, 7);
		blur(&mut wide, 12, 5);
		#[rustfmt::skip]
		let expected = [
			0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
			0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1, 0, 1, 1, 12, 7, 27, 27, 27, 16, 55, 55, 36, 22, 72, 72, 46, 23, 92, 92,
			61, 38, 122, 122, 65, 43, 138, 138, 55, 38, 110, 110, 25, 17, 47, 47, 1, 1, 2, 2, 0, 0, 0, 0, 0, 0, 0, 0, 16, 9, 30, 30, 44, 25, 88, 88,
			46, 31, 92, 92, 38, 23, 76, 76, 46, 23, 84, 84, 54, 31, 107, 107, 69, 46, 130, 130, 76, 54, 153, 153, 63, 44, 125, 125, 18, 14, 39, 39, 0, 0, 0, 0,
			0, 0, 0, 0, 1, 1, 2, 2, 17, 10, 32, 32, 33, 16, 55, 55, 29, 14, 58, 58, 31, 15, 54, 54, 31, 15, 61, 61, 43, 29, 80, 80, 38, 27, 77, 77,
			20, 15, 40, 40, 1, 1, 2, 2, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
			0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
		];
		assert_eq!(wide, expected);
		let mut small = sample(3, 3, 99);
		blur(&mut small, 3, 3);
		assert_eq!(small[16..20], [76, 38, 153, 153]);
		assert_eq!(small.iter().filter(|&&p| p > 0).count(), 4);
		// 什么都没有时还是什么都没有。
		let mut empty = vec![0; 40];
		blur(&mut empty, 5, 2);
		assert!(empty.iter().all(|&p| p == 0));
	}

	#[test]
	fn masks_follow_settings() {
		let mut settings = AppSettings::default();
		assert_eq!(mask(&settings, Area::PortalFences, false), Mask { reveal: true, level: 8, ..Mask::default() });
		settings.privacy_mode = true;
		let fence = mask(&settings, Area::DesktopFences, false);
		assert!(fence.icons && fence.names && fence.titles);
		assert!(!mask(&settings, Area::DesktopIcons, false).icons);
		// 指着的露出来，标题各看各的。
		assert!(!fence.item(true, false).names && fence.item(false, false).icons && !fence.item(false, true).icons);
		assert_eq!((fence.blurred_title(false), fence.blurred_title(true)), (Some(8), None));
		settings.privacy_reveal = PrivacyReveal::DesktopActive;
		assert!(!mask(&settings, Area::SmartFences, true).names && mask(&settings, Area::SmartFences, false).names);
		assert!(mask(&settings, Area::SmartFences, false).item(true, false).names);
		settings.privacy_reveal = PrivacyReveal::Never;
		settings.privacy_blur_level = 99;
		let fence = mask(&settings, Area::SmartFences, true);
		assert!(fence.item(true, false).icons && fence.level == 10);
	}

	#[test]
	fn blob_fades_out() {
		let pixels = blob([200, 100, 50]);
		let at = |x: usize, y: usize| <[u8; 4]>::try_from(&pixels[(y * BLOB + x) * 4..][..4]).unwrap();
		assert_eq!((pixels.len(), at(16, 16)), (BLOB * BLOB * 4, [42, 85, 170, 217]));
		// 最外一圈和四个角都是透明的，越往外越淡。
		assert!((0..BLOB).all(|i| [at(i, 0), at(0, i), at(i, BLOB - 1), at(BLOB - 1, i)].iter().all(|p| *p == [0; 4])));
		assert!((16..BLOB - 1).all(|x| at(x, 16)[3] >= at(x + 1, 16)[3]));
	}
}
