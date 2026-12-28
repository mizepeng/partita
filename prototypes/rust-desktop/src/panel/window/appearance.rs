//! 「外观」页。

use super::super::parts::*;
use super::general::{mark, switch};
use super::*;
use crate::settings::glass::GlassStyle;
use crate::settings::icons::IconLayout;
use crate::settings::{BackgroundEffect, FenceSettings, IconSizeMode};
use crate::skin::COLORS;

/// 系统亚克力只有这三档圆角，依次是直角、小圆角和圆角。
const RADII: [f64; 3] = [0.0, 4.0, 8.0];

impl Window {
	/// 没指定字体，或者指定的已经卸载了，都算系统默认。
	fn font_box(&self, name: &str, now: Option<&str>, act: fn(&mut AppSettings, Option<String>)) -> N {
		let fonts = self.fonts.get_or_init(|| {
			let installed = installed_fonts().inspect_err(|error| log(format_args!("读不出本机的字体：{error}"))).unwrap_or_default();
			let default = (None, t::system_default_font().to_owned());
			std::iter::once(default).chain(installed.into_iter().map(|(source, shown)| (Some(source), shown))).collect()
		});
		let chosen = fonts.iter().position(|(source, _)| matches!((source, now), (Some(a), Some(b)) if text::same(a, b))).unwrap_or(0);
		combo(fonts.iter().map(|(_, shown)| shown.as_str()), Some(chosen), move |w: &mut Self, i| {
			if let Some((source, _)) = w.fonts.get().and_then(|f| f.get(i)) {
				let source = source.clone();
				w.change(|s| act(s, source));
			}
		})
		.named(name)
	}

	fn font_card(&self, [label, sized, about]: [&str; 3], font: Option<&str>, size: f64, pick: fn(&mut AppSettings, Option<String>), resize: fn(&mut AppSettings, f64)) -> N {
		let slider = slider(9.0, 16.0, 1.0, size, move |w: &mut Self, (v, _)| w.change(|s| resize(s, v))).named(sized);
		card(column(vec![
			beside(words(label, about), self.font_box(label, font, pick).fixed(220.0)),
			measured(slider, format!("{size:.0}"), 52.0).margin(0.0, 8.0, 0.0, 0.0),
		]))
	}

	fn colors(&self) -> N {
		let now = &self.settings.default_color;
		let ready = COLORS.iter().map(|&(name, [r, g, b])| {
			let color = [r, g, b, 255].map(|v| f32::from(v) / 255.0);
			swatch(Some(color), 26.0, 4.0, name(), move |w: &mut Self| w.change(|s| s.default_color = hex(color)))
		});
		let custom = row(vec![
			text(t::custom_color_label()).at(Align::Center),
			self.color_box("color", text::menu_background_color(), now, |s, c| s.default_color = c).margin(12.0, 0.0, 0.0, 0.0),
		]);
		card(column(vec![wrap(ready.collect(), 8.0, 8.0), custom.margin(0.0, 14.0, 0.0, 0.0)]))
	}

	/// 用着液态玻璃的地方，全局的或者某个分区单独设的。
	pub(super) fn uses_glass(&self) -> bool {
		let glass = Some(BackgroundEffect::LiquidGlass);
		Some(self.settings.effect()) == glass || self.settings.fences.iter().map(FenceSettings::effect).any(|e| e == glass)
	}

	fn effects(&self) -> N {
		let (now, live) = (self.settings.effect(), self.state.live);
		let items = BackgroundEffect::ALL.map(|e| Item { text: text::effect_name(e, live).to_owned(), disabled: live && e == BackgroundEffect::Blur, family: None });
		let picked = combo_of(items.into(), BackgroundEffect::ALL.iter().position(|&e| e == now), |w: &mut Self, i| w.change(|s| s.set_effect(BackgroundEffect::ALL[i])));
		let about = match (live, now) {
			(true, BackgroundEffect::Blur) => t::blur_unavailable().to_owned(),
			(true, _) => format!("{}\n{}", t::effect_hint(now), t::blur_unavailable()),
			(false, _) => t::effect_hint(now).to_owned(),
		};
		let on = self.settings.glass_auto_capture;
		let capture = row(vec![
			text(&self.state.capture).fill().at(Align::Center),
			button(if on { text::glass_stop() } else { text::glass_connect() }, move |w: &mut Self| w.deed(Deed::Capture(!on))).enabled(on || self.state.hardware).margin(10.0, 0.0, 0.0, 0.0),
		]);
		card(column(vec![
			beside(text(text::menu_background_effect()), picked.named(text::menu_background_effect()).fixed(220.0)),
			hint(about).margin(0.0, 6.0, 0.0, 0.0),
			capture.margin(0.0, 8.0, 0.0, 0.0).when(self.uses_glass()),
		]))
	}

	/// 液态玻璃常用的几项，全部参数在编辑器里调。
	fn glass(&self) -> N {
		type Pick = fn(&mut GlassStyle) -> &mut i16;
		let style = self.settings.glass_material;
		let part = |name: &'static str, (from, to, step): (i16, i16, i16), pick: Pick| {
			let now = *pick(&mut style.clone());
			let slider = slider(f64::from(from), f64::from(to), f64::from(step), f64::from(now), move |w: &mut Self, (v, _)| w.change(|s| *pick(&mut s.glass_material) = v as i16));
			gauge(name, 104.0, slider, now.to_string()).margin(0.0, 8.0, 0.0, 0.0)
		};
		let follows = style.pointer > 0;
		let pointer = check(follows, text(t::glass_pointer()), move |w: &mut Self| w.change(|s| s.glass_material.pointer = if follows { 0 } else { 80 }));
		// 编辑器开着时先不能改这几项，免得两边改同一份材质。
		let dials = column(vec![
			part(t::glass_refraction(), (-150, 150, 5), |g| &mut g.refraction),
			part(t::glass_softness(), (0, 16, 1), |g| &mut g.softness),
			part(t::glass_dispersion(), (0, 35, 1), |g| &mut g.dispersion),
			part(t::glass_shine(), (0, 200, 5), |g| &mut g.shine),
			pointer.named(t::glass_pointer()).margin(0.0, 8.0, 0.0, 0.0),
		]);
		let free = !self.state.editing;
		card(column(vec![
			beside(text(t::glass_settings()), button(t::glass_edit(), |w: &mut Self| w.deed(Deed::EditGlass))),
			hint(t::glass_hint()),
			dials.enabled(free).faint(if free { 1.0 } else { 0.5 }),
		]))
	}

	fn corners(&self) -> N {
		let radius = self.settings.corner_radius;
		if self.settings.effect() == BackgroundEffect::Acrylic {
			let chosen = RADII.iter().position(|&r| radius <= r).unwrap_or(2);
			let names = [t::radius_square(), t::radius_small(), t::radius_round()];
			let choice = combo(names, Some(chosen), |w: &mut Self, i| w.change(|s| s.corner_radius = RADII[i]));
			return card(beside(hint(t::acrylic_radius_hint()).margin(0.0, 0.0, 0.0, 0.0), choice.named(t::section_corner_radius()).fixed(170.0)));
		}
		let slider = slider(0.0, 16.0, 1.0, radius, |w: &mut Self, (v, _)| w.change(|s| s.corner_radius = v)).named(t::section_corner_radius());
		card(measured(slider, format!("{radius:.0}"), 52.0))
	}

	fn icon_sizes(&self) -> N {
		let layout = self.settings.icon_layout();
		let preset = IconSizeMode::ALL.into_iter().position(|m| m.dip() == layout.size);
		let mut names: Vec<String> = IconSizeMode::ALL.into_iter().map(|m| text::icon_size_name(m).to_owned()).collect();
		if preset.is_none() {
			names.push(text::icons::custom_size(layout.size));
		}
		let chosen = Some(preset.unwrap_or(IconSizeMode::ALL.len()));
		let sizes = combo(names, chosen, move |w: &mut Self, i| {
			if let Some(mode) = IconSizeMode::ALL.get(i) {
				w.change(|s| s.set_icon_layout(IconLayout { size: mode.dip(), ..layout }));
			}
		});
		let adjust = button(text::icons::adjust(), |w: &mut Self| w.deed(Deed::EditIcons)).at_least(170.0, 0.0);
		// 对话框开着时先不能改，免得两边改同一项。
		card(column(vec![
			beside(text(t::default_icon_size_label()), sizes.named(t::default_icon_size_label()).fixed(170.0).enabled(!self.state.sizing)),
			beside(hint(text::icons::summary(layout)).margin(0.0, 0.0, 0.0, 0.0), adjust).margin(0.0, 8.0, 0.0, 0.0),
		]))
	}

	fn thumbnails(&self) -> N {
		let label = t::thumbnail_extensions_label();
		let list = self.late("thumbnails", label, &self.settings.thumbnail_extensions, |w, text| w.change(|s| s.thumbnail_extensions = text.to_owned()));
		let reset = button(t::reset_page_button(), |w: &mut Self| {
			w.drafts.remove("thumbnails");
			w.change(|s| s.thumbnail_extensions = AppSettings::default().thumbnail_extensions);
		});
		let edit = row(vec![list.fill(), reset.named(format!("{label} · {}", t::reset_page_button())).margin(8.0, 0.0, 0.0, 0.0).at(Align::Center)]);
		card(column(vec![words(label, t::thumbnail_extensions_hint()), edit.margin(0.0, 8.0, 0.0, 0.0)]))
	}

	/// 设置窗口自己的外观。
	fn own_look(&self) -> N {
		let s = &self.settings;
		let follow = s.settings_follows_appearance;
		let choose = self.backgrounds(t::settings_system_default(), s.settings_background, |s, effect| s.settings_background = effect);
		card(column(vec![
			mark(t::settings_follow(), t::settings_follow_hint(), follow, |s, on| s.settings_follows_appearance = on),
			beside(text(t::settings_background()), choose.named(t::settings_background()).fixed(204.0)).margin(0.0, 10.0, 0.0, 0.0).when(!follow),
			coat::hint(s).map_or_else(nothing, |words| hint(words).margin(0.0, 8.0, 0.0, 0.0)),
		]))
	}

	pub(super) fn appearance(&self) -> Vec<N> {
		let s = &self.settings;
		let percent = (s.default_opacity * 100.0).round();
		let opacity = slider(0.0, 100.0, 5.0, percent, |w: &mut Self, (v, _)| w.change(|s| s.default_opacity = v / 100.0)).named(t::section_opacity());
		let blur = slider(1.0, 12.0, 1.0, s.blur_radius, |w: &mut Self, (v, _)| w.change(|s| s.blur_radius = v));
		let effect = s.effect();
		vec![
			page_title(Page::Appearance.name()),
			hint(t::appearance_page_hint()),
			section(text::menu_background_color()),
			self.colors(),
			section(t::section_opacity()),
			card(measured(opacity, format!("{percent:.0}%"), 52.0)),
			switch(t::fade_content_label(), t::fade_content_hint(), s.content_follows_opacity, |s, on| s.content_follows_opacity = on),
			self.effects(),
			usable(self.glass(), self.state.hardware).when(self.uses_glass()),
			usable(
				card(column(vec![gauge(t::blur_label(), 80.0, blur, format!("{:.0}", s.blur_radius)), hint(t::blur_radius_hint()).when(effect == BackgroundEffect::Acrylic)])),
				effect == BackgroundEffect::Blur && !self.state.live,
			),
			card(mark(t::show_border_label(), "", s.default_border, |s, on| s.default_border = on)),
			section(t::section_corner_radius()),
			self.corners(),
			section(t::settings_appearance_title()),
			self.own_look(),
			section(t::section_icons_and_text()),
			self.icon_sizes(),
			self.font_card([t::fence_font_label(), find::fence_font_size(), t::fence_font_hint()], s.fence_font_family.as_deref(), s.fence_font_size, |s, f| s.fence_font_family = f, |s, v| s.fence_font_size = v),
			self.font_card([t::desktop_font_label(), find::desktop_font_size(), t::desktop_font_hint()], s.desktop_font_family.as_deref(), s.desktop_font_size, |s, f| s.desktop_font_family = f, |s, v| s.desktop_font_size = v),
			switch(t::follow_text_scale_label(), t::follow_text_scale_hint(), s.follow_text_scale, |s, on| s.follow_text_scale = on),
			switch(t::show_icon_names_label(), t::show_icon_names_hint(), s.show_icon_names, |s, on| s.show_icon_names = on),
			self.thumbnails(),
			switch(t::text_shadow_label(), t::text_shadow_hint(), s.text_shadow, |s, on| s.text_shadow = on),
			section(t::section_staff()),
			switch(t::staff_in_title_bar_label(), t::staff_in_title_bar_hint(), s.staff_in_title_bar, |s, on| s.staff_in_title_bar = on),
			switch(t::bar_lines_between_tabs_label(), t::bar_lines_between_tabs_hint(), s.bar_lines_between_tabs, |s, on| s.bar_lines_between_tabs = on),
			switch(t::staff_behind_icons_label(), t::staff_behind_icons_hint(), s.staff_behind_icons, |s, on| s.staff_behind_icons = on),
			section(t::section_animation()),
			switch(t::flight_animation_label(), t::flight_animation_hint(), s.flight_animation, |s, on| s.flight_animation = on),
			card(beside(
				words(t::reset_appearance_label(), t::reset_appearance_hint()),
				button(t::reset_all_appearance(), |w: &mut Self| {
					w.confirm(t::reset_appearance_title(), t::reset_appearance_confirm(), t::reset_page_button(), |w| w.deed(Deed::ResetAppearance));
				}),
			)),
			self.restore_row(),
		]
	}
}

#[cfg(test)]
mod tests {
	use super::*;
	use crate::settings::parse_color;

	#[test]
	fn hex_round_trips() {
		for (_, [r, g, b]) in COLORS {
			let text = hex([r, g, b, 255].map(|v| f32::from(v) / 255.0));
			assert_eq!(text, format!("#{r:02X}{g:02X}{b:02X}"));
			assert_eq!(hex(parse_color(&text).unwrap()), text);
		}
	}
}
