//! 预览窗口的样子：跟着来源分区，或者用中性的颜色。换算与 WPF 版 `Views/FilePreviewWindow.Appearance.cs` 一致。

use serde::{Deserialize, Serialize};

use crate::settings::{AppSettings, BackgroundEffect, FenceSettings, parse_color};
use crate::skin::{Faces, Surroundings, luminance, radius, rim, suppressed, surface, title_shade};
use crate::ui::theme::{Color, Palette};

/// 主程序算好交过来的。
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Look {
	pub tint: [f32; 3],
	pub opacity: f32,
	/// 背景是浅色的，用深色的文字。
	pub light: bool,
	/// 能透出后面，空的是不透明。后一层是垫不垫系统的亚克力。
	pub through: Option<bool>,
	pub border: bool,
	/// 圆角，直角、4 和 8 三档。
	pub corner: f32,
	/// 标题后面画五线谱。
	pub staff: bool,
	/// 空的是系统界面字体。
	pub family: Option<String>,
	/// 名称的字号，已经乘过系统的文本大小。
	pub size: f32,
}

impl Look {
	/// `own` 是来源分区，从桌面打开的没有。`dark` 是应用用深色。
	pub fn new(all: &AppSettings, own: Option<&FenceSettings>, around: &Surroundings, dark: bool, faces: &Faces, text_scale: f32) -> Self {
		let follow = all.preview_follows_appearance;
		let effect = if follow { Some(own.and_then(FenceSettings::effect).unwrap_or(all.effect())) } else { all.preview_background };
		let neutral = if dark { [30.0, 32.0, 38.0] } else { [245.0, 246.0, 249.0] }.map(|c: f32| c / 255.0);
		let color = own.and_then(|o| o.color.as_deref()).unwrap_or(&all.default_color);
		let mut tint = if follow { parse_color(color).map_or([30.0 / 255.0; 3], |[r, g, b, _]| [r, g, b]) } else { neutral };
		let mut opacity = match effect {
			_ if follow => own.and_then(|o| o.opacity).unwrap_or(all.default_opacity).clamp(0.0, 1.0) as f32,
			None => 1.0,
			Some(BackgroundEffect::Translucent) => 0.72,
			Some(BackgroundEffect::Blur | BackgroundEffect::Acrylic) => 0.42,
			Some(BackgroundEffect::LiquidGlass) => 0.25,
		};
		let plain = effect == Some(BackgroundEffect::LiquidGlass) && suppressed(all, around);
		if plain {
			(tint, opacity) = (around.window, 1.0);
		}
		let face = if own.is_some() { &faces.fence } else { &faces.desktop };
		let family = if own.is_some() { &all.fence_font_family } else { &all.desktop_font_family };
		Self {
			tint,
			opacity,
			light: luminance(tint) > 0.6 && (!follow || opacity >= 0.35),
			// 毛玻璃和液态玻璃要取后面的画面，这里还没有做，用系统的亚克力代替。
			through: effect.filter(|_| !around.contrast).map(|e| e != BackgroundEffect::Translucent && !plain && around.acrylic),
			border: !follow || own.and_then(|o| o.border).unwrap_or(all.default_border),
			corner: radius(if follow { all.corner_radius as f32 } else { 8.0 }, true, -1),
			staff: follow && all.staff_in_title_bar && !around.contrast,
			family: family.clone().filter(|f| follow && !f.trim().is_empty()),
			size: if follow { face.size } else { 13.0 * if all.follow_text_scale { text_scale } else { 1.0 } },
		}
	}

	/// 界面的字号。
	pub fn font(&self) -> f32 {
		(self.size + 1.0).clamp(13.0, 21.0)
	}

	/// 正文的字号。
	pub fn body(&self) -> f32 {
		(self.size + 2.0).clamp(14.0, 38.0)
	}

	/// 标题区多高。
	pub fn header(&self) -> f32 {
		(self.font() * 3.8).max(72.0).ceil()
	}

	/// 工具栏和纸面的圆角。
	pub fn paper(&self) -> f32 {
		self.corner.min(16.0)
	}

	pub fn button(&self) -> f32 {
		self.paper().min(7.0)
	}
}

/// 各处的颜色，名字和 WPF 版的资源一样。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Ink {
	pub surface: Color,
	/// 标题区再压暗的一层。
	pub shade: Color,
	pub rim: Color,
	/// 内容的底。
	pub stage: Color,
	/// PDF 各页后面的底。
	pub desk: Color,
	pub side: Color,
	/// 工具栏和目录的底。
	pub tool: Color,
	pub stroke: Color,
	pub group: Color,
	pub badge: Color,
	pub hover: Color,
	pub selection: Color,
	pub accent: Color,
	pub on_accent: Color,
	pub ink: Color,
	pub body: Color,
	pub quiet: Color,
	pub comment: Color,
	pub keyword: Color,
	pub string: Color,
	pub number: Color,
}

fn mix(a: Color, b: Color, part: f32) -> Color {
	[a[0] + (b[0] - a[0]) * part, a[1] + (b[1] - a[1]) * part, a[2] + (b[2] - a[2]) * part, 1.0]
}

const fn rgb(r: u8, g: u8, b: u8) -> Color {
	[r as f32 / 255.0, g as f32 / 255.0, b as f32 / 255.0, 1.0]
}

fn faded([r, g, b, _]: Color, alpha: u8) -> Color {
	[r, g, b, f32::from(alpha) / 255.0]
}

impl Ink {
	pub fn new(look: &Look, system: &Palette) -> Self {
		if system.contrast {
			return Self::contrast(system);
		}
		let light = look.light;
		let pick = |on_light: Color, on_dark: Color| if light { on_light } else { on_dark };
		let part = |on_light: f32, on_dark: f32| if light { on_light } else { on_dark };
		let [r, g, b] = look.tint;
		let tint = [r, g, b, 1.0];
		let surface = surface(look.tint, look.opacity);
		let body = pick(rgb(29, 35, 44), rgb(241, 244, 248));
		let mut stage = mix(pick(rgb(255, 255, 255), rgb(20, 22, 27)), tint, part(0.045, 0.07));
		let ink = pick(rgb(31, 31, 31), rgb(255, 255, 255));
		let neutral = (r.max(g).max(b) - r.min(g).min(b)) * 255.0 < 28.0;
		let accent = if neutral { rgb(62, 142, 193) } else { tint };
		let accent = if light { mix(accent, rgb(0, 43, 81), 0.65) } else { mix(accent, rgb(200, 237, 255), 0.7) };
		let mut tool = mix(stage, tint, 0.22);
		let solid = stage;
		if look.through.is_some() {
			tool = faded(tool, if light { 154 } else { 125 });
		}
		if look.through == Some(true) {
			stage = faded(stage, if light { 177 } else { 145 });
		}
		// 浅色而且很透的分区用白字，按钮的底要跟着用深色，不然看不清。
		let base = if light == (luminance(look.tint) > 0.6) { surface } else { solid };
		let shade = look.through.map_or(0.0, |_| title_shade(light, look.opacity, false));
		Self {
			surface,
			shade: [0.0, 0.0, 0.0, shade],
			rim: if look.border { rim(light) } else { surface },
			stage,
			desk: mix(solid, body, part(0.095, 0.02)),
			side: mix(solid, body, 0.045),
			tool,
			stroke: mix(solid, body, part(0.16, 0.19)),
			group: mix(base, ink, part(0.06, 0.09)),
			badge: mix(base, accent, part(0.1, 0.18)),
			hover: mix(base, ink, part(0.13, 0.16)),
			selection: mix(solid, accent, part(0.2, 0.25)),
			accent,
			on_accent: pick(rgb(255, 255, 255), rgb(13, 33, 48)),
			ink,
			body,
			quiet: mix(ink, base, 0.19),
			comment: mix(body, solid, 0.32),
			keyword: pick(rgb(117, 49, 166), rgb(206, 165, 249)),
			string: pick(rgb(14, 107, 83), rgb(142, 218, 182)),
			number: pick(rgb(162, 69, 24), rgb(248, 186, 114)),
		}
	}

	/// 高对比度只用系统的几种颜色。
	fn contrast(system: &Palette) -> Self {
		let (window, text) = (system.base, system.text);
		let chosen = system.control[1];
		Self {
			surface: window,
			shade: [0.0; 4],
			rim: text,
			stage: window,
			desk: window,
			side: window,
			tool: window,
			stroke: text,
			group: window,
			badge: window,
			hover: chosen,
			selection: chosen,
			accent: system.accent,
			on_accent: system.on_accent,
			ink: text,
			body: text,
			quiet: text,
			comment: text,
			keyword: text,
			string: text,
			number: text,
		}
	}

	/// 控件用的颜色，按钮、滑块和提示都跟着预览窗口走。
	pub fn palette(&self, look: &Look, system: &Palette) -> Palette {
		let solid = [self.stage[0], self.stage[1], self.stage[2], 1.0];
		Palette {
			dark: !look.light,
			font: look.family.clone().unwrap_or_else(|| system.font.clone()),
			base: solid,
			text: self.ink,
			faint: self.quiet,
			disabled: self.quiet,
			accent: self.accent,
			on_accent: self.on_accent,
			accent_disabled: self.stroke,
			strong: self.stroke,
			strong_disabled: self.stroke,
			solid,
			edge: [self.stroke; 2],
			popup: solid,
			popup_edge: self.stroke,
			..system.clone()
		}
	}
}

#[cfg(test)]
mod tests {
	use super::*;
	use crate::settings::AppSettings;

	fn look(edit: impl Fn(&mut AppSettings, &mut FenceSettings)) -> Look {
		let (mut all, mut own) = (AppSettings::default(), FenceSettings::default());
		edit(&mut all, &mut own);
		let faces = Faces::new(&all, "Segoe UI", 1.0);
		Look::new(&all, Some(&own), &Surroundings::default(), true, &faces, 1.0)
	}

	#[test]
	fn follows_the_zone_it_came_from() {
		let from = look(|all, own| {
			all.corner_radius = 12.0;
			own.set_effect(Some(BackgroundEffect::Acrylic));
			own.color = Some("#F5F5F5".to_owned());
			own.opacity = Some(0.6);
			own.border = Some(false);
		});
		assert_eq!((from.opacity, from.light, from.through, from.border, from.corner), (0.6, true, Some(true), false, 8.0));
		// 太透明时不算浅色。
		assert!(!look(|_, own| (own.color, own.opacity) = (Some("#F5F5F5".to_owned()), Some(0.2))).light);
	}

	#[test]
	fn neutral_colors_do_not_follow() {
		let plain = |background| {
			look(move |all, own| {
				(all.preview_follows_appearance, all.preview_background, all.staff_in_title_bar) = (false, background, true);
				own.color = Some("#FF0000".to_owned());
			})
		};
		let solid = plain(None);
		assert_eq!((solid.opacity, solid.through, solid.staff, solid.size), (1.0, None, false, 13.0));
		assert_eq!(solid.tint, [30.0 / 255.0, 32.0 / 255.0, 38.0 / 255.0]);
		assert_eq!((plain(Some(BackgroundEffect::Translucent)).through, plain(Some(BackgroundEffect::Acrylic)).opacity), (Some(false), 0.42));
	}

	#[test]
	fn high_contrast_is_solid() {
		let (all, own) = (AppSettings::default(), FenceSettings::default());
		let around = Surroundings { contrast: true, ..Default::default() };
		let made = Look::new(&all, Some(&own), &around, true, &Faces::new(&all, "Segoe UI", 1.0), 1.0);
		assert_eq!((made.through, made.staff), (None, false));
	}

	#[test]
	fn content_stays_readable_over_acrylic() {
		let system = Palette::plain(true, [[0; 3]; 7]);
		let ink = Ink::new(&look(|_, own| own.set_effect(Some(BackgroundEffect::Acrylic))), &system);
		assert_eq!((ink.stage[3], ink.tool[3]), (145.0 / 255.0, 125.0 / 255.0));
		assert_eq!((ink.desk[3], ink.selection[3], ink.group[3]), (1.0, 1.0, 1.0));
		let solid = Ink::new(&look(|all, _| all.preview_follows_appearance = false), &system);
		assert_eq!((solid.stage[3], solid.tool[3], solid.shade[3]), (1.0, 1.0, 0.0));
	}
}
