//! 分区的外观：由分区自己的设置和总设置算出背景、边框、文字的颜色和玻璃的材质。
//!
//! 换算与 WPF 版 `Models/Appearance.cs`、`FenceWindow.ApplyAppearance` 和 `FenceWindow.Glass.cs` 一致。都是纯函数。

use crate::motion::glow_color;
use crate::settings::glass::GlassStyle;
use crate::settings::{AppSettings, BackgroundEffect, FenceSettings, parse_color};
use crate::text;

/// 读不懂的颜色当作石墨黑。
const FALLBACK: [f32; 3] = [30.0 / 255.0; 3];
/// 浅色背景上的文字。
const DARK_INK: [f32; 3] = [31.0 / 255.0; 3];
const WHITE: [f32; 3] = [1.0; 3];
const BLACK: [f32; 3] = [0.0; 3];

type Named = fn() -> &'static str;

/// 预设的背景颜色和它们的名称。
pub const COLORS: [(Named, [u8; 3]); 10] = [
	(text::color_graphite, [0x1E, 0x1E, 0x1E]),
	(text::color_space_gray, [0x3A, 0x3F, 0x4B]),
	(text::color_navy, [0x1E, 0x3A, 0x8A]),
	(text::color_sky, [0x25, 0x63, 0xEB]),
	(text::color_teal, [0x0F, 0x76, 0x6E]),
	(text::color_forest, [0x16, 0x65, 0x34]),
	(text::color_twilight, [0x6D, 0x28, 0xD9]),
	(text::color_rose, [0xBE, 0x12, 0x3C]),
	(text::color_amber, [0xC2, 0x41, 0x0C]),
	(text::color_cloud, [0xF5, 0xF5, 0xF5]),
];

/// 背景颜色下面垫什么。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Backdrop {
	/// 什么也不垫，直接透出壁纸。
	#[default]
	Clear,
	/// 模糊的壁纸。
	Blur,
	/// 系统的亚克力，由分区下面的一个窗口来画。
	Acrylic,
	Glass,
}

/// 系统和显卡方面影响外观的情况。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Surroundings {
	/// 开着高对比度。
	pub contrast: bool,
	/// 系统开着透明效果。
	pub transparency: bool,
	/// 系统的窗口底色和文字颜色，不能用玻璃时用它们。
	pub window: [f32; 3],
	pub window_text: [f32; 3],
	/// 正播放动态壁纸，没有可以模糊的静态底图。
	pub live: bool,
	/// 显卡能画玻璃。
	pub glass: bool,
	/// 系统能显示亚克力。
	pub acrylic: bool,
}

impl Default for Surroundings {
	fn default() -> Self {
		Self { contrast: false, transparency: true, window: WHITE, window_text: BLACK, live: false, glass: true, acrylic: true }
	}
}

/// 分区的样子要看的系统情况。
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Theme {
	pub around: Surroundings,
	/// 详细信息视图里没调过的几列有多宽，DIP，随字体变。空的用标准宽度。
	pub columns: Option<[f32; 3]>,
	/// 分区里名称的字号，DIP，已经算上系统的文本大小。空的是 12。
	pub font: Option<f32>,
	/// 正在速览，隐藏的标题栏和藏着的分区都露出来。
	pub revealed: bool,
	/// 桌面或者本程序在前台，隐私模式可以设成这时露出来。
	pub active: bool,
}

/// 悬停、选中这些底色有多明显，颜色是白的或者黑的。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Wash {
	pub hover: f32,
	/// 停在标签上。
	pub tab: f32,
	pub selected: f32,
	/// 选中的边、滚动条的滑块。
	pub edge: f32,
	/// 玻璃样式，斜着有一道反光，数值是反光的强度，0 到 1。
	pub sheen: Option<f32>,
}

/// 名称用什么字体。
#[derive(Clone, Debug, PartialEq)]
pub struct Face {
	pub family: String,
	/// 字号，DIP，已经乘过系统的文本大小。
	pub size: f32,
}

/// 分区里和桌面上的字体，分开设置。
#[derive(Clone, Debug, PartialEq)]
pub struct Faces {
	pub fence: Face,
	pub desktop: Face,
}

impl Faces {
	/// 没有选字体的用系统界面字体 `system`，`scale` 是系统的文本大小。
	pub fn new(all: &AppSettings, system: &str, scale: f32) -> Self {
		let scale = if all.follow_text_scale { scale } else { 1.0 };
		let face = |family: &Option<String>, size: f64| Face {
			family: family.as_deref().filter(|f| !f.trim().is_empty()).unwrap_or(system).to_owned(),
			size: size.clamp(9.0, 16.0) as f32 * scale,
		};
		Self { fence: face(&all.fence_font_family, all.fence_font_size), desktop: face(&all.desktop_font_family, all.desktop_font_size) }
	}

	/// 演示内容和测试文件夹用的。
	pub fn plain(system: &str) -> Self {
		let face = Face { family: system.to_owned(), size: 12.0 };
		Self { fence: face.clone(), desktop: face }
	}
}

/// 五线谱装饰画在哪些地方。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Staff {
	/// 标题后面的谱线。
	pub title: bool,
	/// 标签之间的小节线。
	pub tabs: bool,
	/// 每一行图标后面的谱线。
	pub icons: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Skin {
	pub backdrop: Backdrop,
	/// 背景颜色，最后一项是不透明度。
	pub surface: [f32; 4],
	/// 边框。不显示边框时和背景一样，粗细不变。
	pub edge: [f32; 4],
	/// 标题栏再压暗多少。
	pub shade: f32,
	/// 圆角，DIP。
	pub radius: f32,
	/// 背景是浅色的，用深色的文字和底色。
	pub light: bool,
	pub ink: [f32; 3],
	/// 文字有没有阴影。
	pub shadow: bool,
	/// 图标和文字的不透明度。
	pub fade: f32,
	pub wash: Wash,
	/// 当前标签由玻璃里的胶囊标出来，不另画底色。
	pub capsule: bool,
	pub staff: Staff,
	pub material: GlassStyle,
}

impl Default for Skin {
	fn default() -> Self {
		Self::DEMO
	}
}

impl Skin {
	/// 演示内容和测试文件夹用的：标准材质的玻璃，不加颜色和边框。
	pub const DEMO: Self = Self {
		backdrop: Backdrop::Glass,
		surface: [0.0; 4],
		edge: [0.0; 4],
		shade: 0.0,
		radius: 8.0,
		light: false,
		ink: WHITE,
		shadow: true,
		fade: 1.0,
		wash: glass_wash(75),
		capsule: true,
		staff: Staff { title: false, tabs: false, icons: false },
		material: GlassStyle::STANDARD,
	};

	pub fn new(all: &AppSettings, own: &FenceSettings, around: &Surroundings) -> Self {
		let effect = own.effect().unwrap_or(all.effect());
		let backdrop = backdrop(effect, all, around);
		// 选了玻璃却不许用时，用系统的窗口颜色，不透明。
		let plain = effect == BackgroundEffect::LiquidGlass && suppressed(all, around);
		let color = own.color.as_deref().unwrap_or(&all.default_color);
		let color = if plain { around.window } else { parse_color(color).map_or(FALLBACK, |[r, g, b, _]| [r, g, b]) };
		let opacity = if plain { 1.0 } else { own.opacity.unwrap_or(all.default_opacity).clamp(0.0, 1.0) as f32 };
		let light = luminance(color) > 0.6 && opacity >= 0.35;
		let surface = surface(color, opacity);
		let material = own.glass_material.unwrap_or(all.glass_material);
		let glass = backdrop == Backdrop::Glass;
		let sheen = glass && material.accent != 0;
		Self {
			backdrop,
			surface,
			edge: if own.border.unwrap_or(all.default_border) { rim(light) } else { surface },
			shade: title_shade(light, opacity, glass),
			radius: radius(all.corner_radius as f32, backdrop == Backdrop::Acrylic, if glass { material.radius } else { -1 }),
			light,
			ink: if plain { around.window_text } else if light { DARK_INK } else { WHITE },
			shadow: all.text_shadow && !light,
			fade: if all.content_follows_opacity { opacity.max(0.1) } else { 1.0 },
			wash: if sheen { glass_wash(material.accent) } else { plain_wash(light) },
			capsule: glass && material.tab > 0 && material.shine > 0 && own.opacity.unwrap_or(all.default_opacity) <= 0.7,
			staff: Staff { title: all.staff_in_title_bar, tabs: all.bar_lines_between_tabs, icons: all.staff_behind_icons },
			material,
		}
	}

	pub const fn glass(&self) -> bool {
		matches!(self.backdrop, Backdrop::Glass)
	}

	/// 玻璃画面比分区四周多出的一圈，留给外投影，物理像素。别的背景没有。
	pub fn margin(&self, scale: f32) -> i32 {
		if !self.glass() {
			return 0;
		}
		let wanted = i32::from(self.material.shadow_softness) * 2 + i32::from(self.material.elevation) + 4;
		(scale * wanted.clamp(8, 84) as f32).ceil() as i32
	}

	/// 悬停和选中的底色是白的还是黑的。
	pub const fn tone(&self) -> [f32; 3] {
		if self.light { BLACK } else { WHITE }
	}
}

/// 选中的图标背后的光晕：强弱，和图标主色透过玻璃以后的颜色。不是玻璃的没有。
pub fn halo(skin: &Skin, tint: [f32; 3]) -> Option<([f32; 3], f32)> {
	let (m, strength) = (&skin.material, f32::from(skin.material.glow) * 0.01);
	(skin.glass() && strength > 0.0).then(|| (stain(glow_color(tint), m.tint, m.tint_hue), strength.min(1.0) * skin.fade))
}

/// 光两次穿过带颜色的玻璃，留一部分没有染色的表面反光。在线性空间里算。
fn stain(color: [f32; 3], tint: i16, hue: i16) -> [f32; 3] {
	if tint == 0 {
		return color;
	}
	let linear = |c: f32| if c <= 0.04045 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) };
	let back = |c: f32| if c <= 0.003_130_8 { c * 12.92 } else { 1.055 * c.powf(1.0 / 2.4) - 0.055 };
	let channel = |light: f32, offset: f32| {
		let hue = (f32::from(hue) / 360.0 + offset).fract();
		let filter = 1.0 - (1.0 - ((hue * 6.0 - 3.0).abs() - 1.0).clamp(0.0, 1.0)) * f32::from(tint) * 0.01;
		back(linear(light) * (0.12 + 0.88 * filter * filter))
	};
	[channel(color[0], 0.0), channel(color[1], 2.0 / 3.0), channel(color[2], 1.0 / 3.0)]
}

/// 系统的设置不许用玻璃。
pub fn suppressed(all: &AppSettings, around: &Surroundings) -> bool {
	around.contrast || all.glass_quality.follow_transparency && !around.transparency
}

fn backdrop(effect: BackgroundEffect, all: &AppSettings, around: &Surroundings) -> Backdrop {
	let blur = if around.live { Backdrop::Clear } else { Backdrop::Blur };
	match effect {
		BackgroundEffect::Translucent => Backdrop::Clear,
		BackgroundEffect::Blur => blur,
		BackgroundEffect::Acrylic if around.acrylic => Backdrop::Acrylic,
		BackgroundEffect::Acrylic => blur,
		BackgroundEffect::LiquidGlass if suppressed(all, around) => Backdrop::Clear,
		BackgroundEffect::LiquidGlass if around.glass => Backdrop::Glass,
		BackgroundEffect::LiquidGlass => blur,
	}
}

/// 深浅，0 到 1。
pub fn luminance([r, g, b]: [f32; 3]) -> f32 {
	0.2126 * r + 0.7152 * g + 0.0722 * b
}

/// 全透明时也留一点点，和 WPF 版取整的办法一样。
pub fn surface([r, g, b]: [f32; 3], opacity: f32) -> [f32; 4] {
	[r, g, b, (opacity * 255.0).round_ties_even().clamp(1.0, 255.0) / 255.0]
}

pub fn rim(light: bool) -> [f32; 4] {
	if light { [0.0, 0.0, 0.0, 48.0 / 255.0] } else { [1.0, 1.0, 1.0, 56.0 / 255.0] }
}

/// 背景越透明，标题栏压得越浅。玻璃本身已经有明暗，只要四分之一。
pub fn title_shade(light: bool, opacity: f32, glass: bool) -> f32 {
	let full = if light { 18.0 } else { 48.0 };
	let alpha = (full * (opacity / 0.45).min(1.0)).round_ties_even().max(1.0) as i32;
	(if glass { (alpha / 4).max(1) } else { alpha }) as f32 / 255.0
}

/// 材质自己定了圆角就用它。系统亚克力只有直角、4 和 8 三档。
pub fn radius(wanted: f32, acrylic: bool, material: i16) -> f32 {
	match material {
		0.. => f32::from(material),
		_ if !acrylic => wanted,
		_ if wanted <= 0.0 => 0.0,
		_ if wanted <= 4.0 => 4.0,
		_ => 8.0,
	}
}

const fn plain_wash(light: bool) -> Wash {
	let [hover, selected, edge] = if light { [20.0, 30.0, 64.0] } else { [34.0, 51.0, 89.0] };
	Wash { hover: hover / 255.0, tab: hover / 255.0, selected: selected / 255.0, edge: edge / 255.0, sheen: None }
}

const fn glass_wash(accent: i16) -> Wash {
	Wash { hover: 37.0 / 255.0, tab: 16.0 / 255.0, selected: 60.0 / 255.0, edge: 118.0 / 255.0, sheen: Some(accent as f32 / 100.0) }
}

/// 反光从左上到右下几处的位置和强弱，乘在底色的不透明度上。
pub fn sheen(accent: f32) -> [(f32, f32); 4] {
	[(0.0, 1.6), (0.24, 0.82), (0.74, 0.46), (1.0, 1.15)].map(|(at, factor)| (at, 0.35 + accent * factor))
}

#[cfg(test)]
mod tests {
	use super::*;

	fn with(edit: impl Fn(&mut AppSettings, &mut FenceSettings)) -> (AppSettings, FenceSettings) {
		let (mut all, mut own) = (AppSettings::default(), FenceSettings::default());
		edit(&mut all, &mut own);
		(all, own)
	}

	fn skin(around: Surroundings, edit: impl Fn(&mut AppSettings, &mut FenceSettings)) -> Skin {
		let (all, own) = with(edit);
		Skin::new(&all, &own, &around)
	}

	#[test]
	fn halo_takes_the_colour_of_the_glass() {
		let red = [0.5, 0.0, 0.0];
		assert_eq!(halo(&Skin::DEMO, red), Some(([1.0, 0.0, 0.0], 0.55)));
		// 太暗的图标用浅灰蓝。
		assert!(halo(&Skin::DEMO, [0.02; 3]).is_some_and(|(c, _)| c[2] > c[0] && c[0] > 0.7));
		let stained = |hue| halo(&Skin { material: GlassStyle { tint: 90, tint_hue: hue, ..GlassStyle::STANDARD }, ..Skin::DEMO }, [1.0; 3]).unwrap().0;
		let [r, g, b] = stained(0);
		assert!(r > 0.99 && g < 0.45 && (g - b).abs() < 1e-4, "{r} {g} {b}");
		assert!(stained(240)[2] > 0.99 && stained(240)[0] < 0.45);
		assert_eq!(halo(&Skin { backdrop: Backdrop::Blur, ..Skin::DEMO }, red), None);
		assert_eq!(halo(&Skin { material: GlassStyle { glow: 0, ..GlassStyle::STANDARD }, ..Skin::DEMO }, red), None);
	}

	#[test]
	fn fences_follow_the_global_look_until_changed() {
		let plain = skin(Surroundings::default(), |_, _| ());
		assert_eq!((plain.backdrop, plain.light, plain.ink), (Backdrop::Acrylic, false, WHITE));
		assert_eq!(plain.surface, [30.0 / 255.0, 30.0 / 255.0, 30.0 / 255.0, 64.0 / 255.0]);
		let own = skin(Surroundings::default(), |_, own| {
			(own.color, own.opacity, own.border) = (Some("#F5F5F5".into()), Some(0.6), Some(false));
			own.set_effect(Some(BackgroundEffect::Translucent));
		});
		assert_eq!((own.backdrop, own.light, own.ink, own.shadow), (Backdrop::Clear, true, DARK_INK, false));
		assert_eq!(own.edge, own.surface);
	}

	#[test]
	fn fonts_follow_the_system_text_size_only_when_asked() {
		let of = |follow: bool| {
			let (all, _) = with(move |all, _| (all.follow_text_scale, all.fence_font_size, all.desktop_font_family) = (follow, 20.0, Some("虚构字体".into())));
			Faces::new(&all, "系统字体", 1.5)
		};
		assert_eq!(of(true), Faces { fence: Face { family: "系统字体".into(), size: 24.0 }, desktop: Face { family: "虚构字体".into(), size: 18.0 } });
		assert_eq!((of(false).fence.size, of(false).desktop.size), (16.0, 12.0));
	}

	#[test]
	fn pale_colors_need_enough_opacity_for_dark_text() {
		let at = |opacity: f64| skin(Surroundings::default(), move |_, own| (own.color, own.opacity) = (Some("#F5F5F5".into()), Some(opacity))).light;
		assert_eq!((at(0.34), at(0.35)), (false, true));
	}

	#[test]
	fn unreadable_colors_and_wild_opacities_are_tamed() {
		let s = skin(Surroundings::default(), |_, own| (own.color, own.opacity) = (Some("红".into()), Some(7.0)));
		assert_eq!(s.surface, [FALLBACK[0], FALLBACK[1], FALLBACK[2], 1.0]);
		assert_eq!(skin(Surroundings::default(), |_, own| own.opacity = Some(0.0)).surface[3], 1.0 / 255.0);
	}

	#[test]
	fn effects_fall_back_when_they_cannot_show() {
		let of = |effect: BackgroundEffect, around: Surroundings| skin(around, move |all, _| all.set_effect(effect)).backdrop;
		let usual = Surroundings::default();
		assert_eq!(of(BackgroundEffect::LiquidGlass, usual), Backdrop::Glass);
		assert_eq!(of(BackgroundEffect::LiquidGlass, Surroundings { glass: false, ..usual }), Backdrop::Blur);
		assert_eq!(of(BackgroundEffect::Acrylic, Surroundings { acrylic: false, ..usual }), Backdrop::Blur);
		assert_eq!(of(BackgroundEffect::Blur, Surroundings { live: true, ..usual }), Backdrop::Clear);
	}

	#[test]
	fn accessibility_turns_glass_into_a_plain_window() {
		let contrast = Surroundings { contrast: true, window: BLACK, window_text: [1.0, 1.0, 0.0], ..Default::default() };
		let s = skin(contrast, |all, _| all.set_effect(BackgroundEffect::LiquidGlass));
		assert_eq!((s.backdrop, s.surface, s.ink), (Backdrop::Clear, [0.0, 0.0, 0.0, 1.0], [1.0, 1.0, 0.0]));
		// 别的背景不受影响。
		assert_eq!(skin(contrast, |all, _| all.set_effect(BackgroundEffect::Translucent)).ink, WHITE);
		let off = Surroundings { transparency: false, ..Default::default() };
		let follow = |on: bool| {
			skin(off, move |all, _| {
				all.set_effect(BackgroundEffect::LiquidGlass);
				all.glass_quality.follow_transparency = on;
			})
		};
		assert_eq!((follow(true).backdrop, follow(false).backdrop), (Backdrop::Clear, Backdrop::Glass));
	}

	#[test]
	fn corners_follow_the_material_or_the_three_system_steps() {
		assert_eq!([radius(12.0, false, -1), radius(12.0, true, -1), radius(3.0, true, -1), radius(0.0, true, -1)], [12.0, 8.0, 4.0, 0.0]);
		assert_eq!([radius(12.0, false, 0), radius(12.0, false, 32)], [0.0, 32.0]);
	}

	#[test]
	fn title_shade_fades_with_the_background() {
		let alpha = |light, opacity, glass| (title_shade(light, opacity, glass) * 255.0).round() as i32;
		assert_eq!([alpha(false, 1.0, false), alpha(false, 0.45, false), alpha(false, 0.225, false)], [48, 48, 24]);
		assert_eq!([alpha(true, 1.0, false), alpha(false, 1.0, true), alpha(false, 0.0, true)], [18, 12, 1]);
	}

	#[test]
	fn only_glass_needs_room_for_its_shadow() {
		assert_eq!(Skin::DEMO.margin(1.0), 34);
		assert_eq!(Skin { backdrop: Backdrop::Blur, ..Skin::DEMO }.margin(1.5), 0);
		let thin = GlassStyle { shadow_softness: 1, elevation: 0, ..GlassStyle::STANDARD };
		assert_eq!(Skin { material: thin, ..Skin::DEMO }.margin(1.0), 8);
	}

	#[test]
	fn the_capsule_only_replaces_the_tab_shade_on_thin_colors() {
		let of = |opacity: f64| {
			skin(Surroundings::default(), move |all, own| {
				all.set_effect(BackgroundEffect::LiquidGlass);
				own.opacity = Some(opacity);
			})
			.capsule
		};
		assert_eq!((of(0.7), of(0.75)), (true, false));
	}
}
