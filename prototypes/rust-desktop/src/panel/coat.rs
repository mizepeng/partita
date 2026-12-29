//! 设置窗口这一组窗口的外衣怎么算：跟随全局外观，或者单独选一种背景。换算和 WPF 版 `Views/SettingsAppearance.cs` 一致。

use std::sync::Mutex;

use super::State;
use crate::ambience::Ambience;
use crate::settings::glass::{GlassQuality, GlassStyle};
use crate::settings::{AppSettings, BackgroundEffect, parse_color};
use crate::skin::{luminance, radius, rim, surface};
use crate::text::settings as t;
use crate::ui::backdrop::{Fill, Glass, Shown};
use crate::ui::coat::Coat;
use crate::ui::theme::{Color, is_dark};
use crate::ui::window;

/// 照着算的配置和情况。
struct Measure {
	settings: AppSettings,
	state: State,
	/// 是设置窗口本身。它的配置自己改，不等主程序说。
	main: bool,
}

/// 最近一次的。系统的主题变了要重新算，那时手边没有别的。
static LATEST: Mutex<Option<Measure>> = Mutex::new(None);

/// 设置窗口里改了什么，记下来，返回外衣可能变了没有。
pub fn measure(settings: &AppSettings, state: &State) -> bool {
	let mut latest = LATEST.lock().expect("没有别人会中途出错");
	let Some(latest) = latest.as_mut().filter(|l| l.settings != *settings || l.state != *state) else {
		return false;
	};
	(latest.settings, latest.state) = (settings.clone(), state.clone());
	true
}

/// 主程序说配置变了，返回别的窗口的外衣可能变了没有。
pub fn follow(settings: &AppSettings, state: &State) -> bool {
	let main = LATEST.lock().expect("没有别人会中途出错").as_ref().is_none_or(|l| l.main);
	!main && measure(settings, state)
}

/// 这个进程里的窗口都穿上。`main` 是设置窗口本身，它的卡片要更实一些。
pub fn put_on(settings: &AppSettings, state: &State, main: bool) {
	*LATEST.lock().expect("没有别人会中途出错") = Some(Measure { settings: settings.clone(), state: state.clone(), main });
	let cut = move || {
		let latest = LATEST.lock().expect("没有别人会中途出错");
		let latest = latest.as_ref().expect("上面记过");
		cut(&latest.settings, &latest.state, &Ambience::read(), is_dark(), main)
	};
	window::wear(cut, super::brand::icon().ok());
}

/// 用户选的效果，空的是系统默认。
fn selected(all: &AppSettings) -> Option<BackgroundEffect> {
	if all.settings_follows_appearance { Some(all.effect()) } else { all.settings_background }
}

/// 现在真的用哪种效果，空的是实色。
fn effective(all: &AppSettings, around: &Ambience) -> Option<BackgroundEffect> {
	if around.contrast || !around.transparency || all.privacy_mode {
		return None;
	}
	selected(all).map(|e| if e == BackgroundEffect::LiquidGlass && !all.hardware_acceleration { BackgroundEffect::Translucent } else { e })
}

/// 外观页里材质下面的一句说明。
pub fn hint(all: &AppSettings) -> Option<&'static str> {
	let wanted = selected(all)?;
	let shown = window::shown();
	match effective(all, &Ambience::read()) {
		None => Some(t::settings_solid_hint()),
		Some(effect) if effect != wanted || shown == Shown::Failed => Some(t::settings_fallback_hint()),
		Some(BackgroundEffect::Blur) => Some(t::settings_blur_hint()),
		Some(BackgroundEffect::LiquidGlass) if shown == Shown::Live => Some(t::settings_glass_live()),
		Some(BackgroundEffect::LiquidGlass) => Some(t::settings_glass_hint()),
		Some(BackgroundEffect::Translucent | BackgroundEffect::Acrylic) => None,
	}
}

const fn rgb([r, g, b]: [u8; 3]) -> [f32; 3] {
	[r as f32 / 255.0, g as f32 / 255.0, b as f32 / 255.0]
}

const fn clear([r, g, b]: [f32; 3], alpha: f32) -> Color {
	[r, g, b, alpha]
}

fn cut(all: &AppSettings, state: &State, around: &Ambience, dark: bool, main: bool) -> Coat {
	let follow = all.settings_follows_appearance;
	let tint = match parse_color(&all.default_color) {
		Some([r, g, b, _]) if follow => [r, g, b],
		None if follow => rgb([30; 3]),
		_ if dark => rgb([30, 32, 38]),
		_ => rgb([245, 246, 249]),
	};
	let light = luminance(tint) > 0.6;
	let effect = effective(all, around);
	let opacity = match effect {
		None => 1.0,
		_ if follow => all.default_opacity.clamp(0.0, 1.0) as f32,
		Some(BackgroundEffect::Translucent) if selected(all) == Some(BackgroundEffect::LiquidGlass) => 0.25,
		Some(BackgroundEffect::Translucent) => 0.72,
		Some(BackgroundEffect::Blur | BackgroundEffect::Acrylic) => 0.42,
		Some(BackgroundEffect::LiquidGlass) => 0.25,
	};
	let (style, quality) = if follow { state.draft.unwrap_or((all.glass_material, all.glass_quality)) } else { (GlassStyle::STANDARD, GlassQuality::STANDARD) };
	let glass = effect == Some(BackgroundEffect::LiquidGlass);
	let fill = match effect {
		None | Some(BackgroundEffect::Translucent) => Fill::Bare,
		Some(BackgroundEffect::Acrylic) => Fill::Acrylic,
		Some(BackgroundEffect::Blur) => Fill::Paper(all.blur_radius.max(1.0)),
		Some(BackgroundEffect::LiquidGlass) => Fill::Glass(Glass { style, quality, light, live: state.mirror, hdr: state.hdr, backup: true, animated: around.animations }),
	};
	let wanted = if follow { all.corner_radius.clamp(0.0, 16.0) as f32 } else { 8.0 };
	// 分区的材质可以圆到 64，这里要给关闭按钮留出地方。
	let corner = radius(wanted, effect == Some(BackgroundEffect::Acrylic), if glass { style.radius } else { -1 }).min(32.0);
	if around.contrast {
		let (window, text) = (clear(around.window, 1.0), clear(around.window_text, 1.0));
		return Coat { light, contrast: true, fill, corner: 0.0, tint: window, paper: window, fading: false, rim: Some(text), ink: text, card: None, list: (0.0, window) };
	}
	let mut paper = rgb(if light { [247, 248, 251] } else { [24, 26, 31] });
	// 底色越接近文字需要的深浅，就越少盖住它。
	let near = if light { 1.0 - luminance(tint) } else { luminance(tint) };
	let mut density = (if light { 0.67 } else { 0.73 } - (0.62 - near) * opacity).clamp(0.16, 0.78);
	if effect.is_none() {
		paper = std::array::from_fn(|i| ((paper[i] * 255.0 * 3.0 + tint[i] * 255.0) / 4.0 + 0.001).floor() / 255.0);
		density = 1.0;
	}
	let sheet = rgb(if light { [249, 250, 253] } else { [32, 34, 39] });
	let shade = |color: [f32; 3], part: f32| if glass { clear(color, part) } else { surface(color, part) };
	Coat {
		light,
		contrast: false,
		fill,
		corner,
		tint: surface(tint, opacity),
		paper: shade(paper, density),
		fading: glass,
		rim: (!follow || all.default_border).then(|| rim(light)),
		ink: if light { [0.0, 0.0, 0.0, 1.0] } else { [1.0; 4] },
		// 深色主题的卡片只有很淡的白，后面花的时候会透进说明里。
		card: (main && glass && !light).then(|| clear(rgb([43, 45, 50]), 150.0 / 255.0)),
		list: (corner.min(12.0), shade(sheet, if glass { 0.78 } else if effect.is_none() { 0.83 } else { 0.73 })),
	}
}

#[cfg(test)]
mod tests {
	use super::*;

	fn plain() -> Ambience {
		Ambience { contrast: false, transparency: true, animations: true, text_scale: 1.0, font: String::new(), window: [1.0; 3], window_text: [0.0; 3] }
	}

	fn made(dark: bool, edit: impl Fn(&mut AppSettings, &mut State, &mut Ambience)) -> Coat {
		let (mut all, mut state, mut around) = (AppSettings::default(), State::default(), plain());
		edit(&mut all, &mut state, &mut around);
		cut(&all, &state, &around, dark, true)
	}

	#[test]
	fn default_is_solid_and_follows_the_system() {
		let coat = made(true, |_, _, _| {});
		assert_eq!((coat.light, coat.fill, coat.corner, coat.fading, coat.card), (false, Fill::Bare, 8.0, false, None));
		// （24×3＋30）÷4＝25，（26×3＋32）÷4＝27，（31×3＋38）÷4＝32。
		assert_eq!(coat.paper, clear(rgb([25, 27, 32]), 1.0));
		assert_eq!(coat.tint[3], 1.0);
		let light = made(false, |_, _, _| {});
		assert_eq!((light.light, light.paper), (true, clear(rgb([246, 247, 250]), 1.0)));
	}

	#[test]
	fn a_chosen_effect_uses_fixed_opacity() {
		let with = |effect| made(true, move |all, _, _| all.settings_background = Some(effect));
		let alpha = |coat: &Coat| (coat.tint[3] * 255.0).round();
		assert_eq!(alpha(&with(BackgroundEffect::Translucent)), 184.0);
		assert_eq!((alpha(&with(BackgroundEffect::Blur)), with(BackgroundEffect::Blur).fill), (107.0, Fill::Paper(6.0)));
		assert_eq!((alpha(&with(BackgroundEffect::Acrylic)), with(BackgroundEffect::Acrylic).fill), (107.0, Fill::Acrylic));
		let glass = with(BackgroundEffect::LiquidGlass);
		assert_eq!((alpha(&glass), glass.fading, glass.card.is_some()), (64.0, true, true));
		let Fill::Glass(under) = glass.fill else { panic!("要是玻璃") };
		assert_eq!((under.style, under.quality, under.live, under.backup), (GlassStyle::STANDARD, GlassQuality::STANDARD, false, true));
		// 密度是 0.73 −（0.62 − 亮度）× 0.25。
		let near = luminance(rgb([30, 32, 38]));
		assert!((glass.paper[3] - (0.73 - (0.62 - near) * 0.25)).abs() < 1e-5);
	}

	#[test]
	fn following_takes_everything_from_the_global_look() {
		let draft = GlassStyle { refraction: 77, radius: 40, ..GlassStyle::STANDARD };
		let coat = made(true, |all, state, _| {
			all.settings_follows_appearance = true;
			all.set_effect(BackgroundEffect::LiquidGlass);
			(all.default_color, all.default_opacity, all.default_border) = ("#F0F0F0".to_owned(), 0.5, false);
			state.draft = Some((draft, GlassQuality::STANDARD));
			state.mirror = true;
		});
		// 编辑器里正调着的材质先用上，圆角最多 32。
		assert_eq!((coat.light, coat.rim, coat.corner, coat.list.0), (true, None, 32.0, 12.0));
		let Fill::Glass(under) = coat.fill else { panic!("要是玻璃") };
		assert_eq!((under.style, under.light, under.live), (draft, true, true));
	}

	#[test]
	fn some_situations_are_always_solid() {
		type Edit = fn(&mut AppSettings, &mut Ambience);
		let edits: [Edit; 3] = [|all, _| all.privacy_mode = true, |_, around| around.transparency = false, |_, around| around.contrast = true];
		for edit in edits {
			let coat = made(true, |all, _, around| {
				all.settings_background = Some(BackgroundEffect::LiquidGlass);
				edit(all, around);
			});
			assert_eq!((coat.fill, coat.tint[3], coat.paper[3], coat.fading), (Fill::Bare, 1.0, 1.0, false));
		}
		let soft = made(true, |all, _, _| (all.settings_background, all.hardware_acceleration) = (Some(BackgroundEffect::LiquidGlass), false));
		assert_eq!((soft.fill, (soft.tint[3] * 255.0).round()), (Fill::Bare, 64.0));
	}
}
