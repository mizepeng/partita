//! 液态玻璃编辑器在主程序这边的一半：打开它，在分区上预览，用上改好的材质。窗口在 [`crate::panel`] 里。

use std::borrow::Cow;

use super::panels::Aim;
use super::*;
use crate::panel::{Recipe, Sent, Which};
use crate::settings::glass::{GlassQuality, GlassStyle};
use crate::settings::icons::IconTrial;
use crate::settings::{AppSettings, BackgroundEffect};

/// 编辑器正在分区上预览的材质和画质。不改配置，免得草稿被别的操作一起存下来。
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Trial {
	/// 只改这个标签，空的是跟随全局材质的全部分区。
	id: Option<String>,
	style: GlassStyle,
	pub(super) quality: GlassQuality,
}

impl Trial {
	/// 正调着全局的材质。
	pub(super) const fn global(&self) -> Option<(GlassStyle, GlassQuality)> {
		if self.id.is_none() { Some((self.style, self.quality)) } else { None }
	}
}

/// 套上正在预览的材质、图标大小和间距以后的配置，分区的样子照它算。
pub(super) fn tried<'a>(trial: Option<&Trial>, icons: Option<&IconTrial>, settings: &'a AppSettings) -> Cow<'a, AppSettings> {
	if trial.is_none() && icons.is_none() {
		return Cow::Borrowed(settings);
	}
	let mut settings = settings.clone();
	settings.icon_trial = icons.cloned();
	let Some(trial) = trial else {
		return Cow::Owned(settings);
	};
	settings.glass_quality = trial.quality;
	match &trial.id {
		None => settings.glass_material = trial.style,
		Some(id) => {
			if let Some(own) = settings.fences.iter_mut().find(|f| f.id == *id) {
				own.glass_material = Some(trial.style);
			}
		}
	}
	Cow::Owned(settings)
}

impl App {
	/// 编辑一个标签的材质，空的是全局的。`quiet` 是从设置窗口打开的，不进任务栏。
	///
	/// 只开一个。正在改别的而且还没用上，就叫它到前面来，提醒先应用或者取消。
	pub(super) fn open_glass(&mut self, number: Option<usize>, quiet: bool) {
		if let Some(panel) = self.panels.iter().find(|p| matches!(p.aim, Aim::Glass(_))) {
			let same = panel.aim == Aim::Glass(number);
			if same || panel.drafting {
				return panel.say(if same { Sent::Open(None) } else { Sent::Unfinished });
			}
			self.close_glass(|_| true);
		}
		let Some(desk) = &self.desk else {
			return;
		};
		let own = number.and_then(|n| self.settings_of(n));
		if number.is_some() && own.is_none() {
			return;
		}
		let style = own.and_then(|own| own.glass_material).unwrap_or(desk.settings.glass_material);
		self.open_panel(Aim::Glass(number), Which::Glass { style, local: number.is_some(), quiet });
	}

	/// 关掉编辑器，按取消处理。`wanted` 看它在改哪个标签的，空的是全局的。
	pub(super) fn close_glass(&mut self, wanted: impl Fn(Option<usize>) -> bool) {
		self.close_panels(|aim| matches!(aim, Aim::Glass(number) if wanted(number)));
	}

	/// 在分区上看看这种材质，空的是不看了。
	pub(super) fn try_glass(&mut self, number: Option<usize>, wanted: Option<(GlassStyle, GlassQuality)>) {
		let id = number.and_then(|n| self.settings_of(n)).map(|own| own.id.clone());
		let trial = wanted.filter(|_| number.is_none() || id.is_some()).map(|(style, quality)| Trial { id, style, quality });
		if self.trial != trial {
			self.trial = trial;
			self.restyle();
		}
	}

	/// 用上编辑器里改好的材质。
	pub(super) fn apply_glass(&mut self, number: Option<usize>, recipe: Recipe) {
		self.trial = None;
		let Some(desk) = &mut self.desk else {
			return;
		};
		if let Some(quality) = recipe.quality {
			desk.settings.glass_quality = quality;
		}
		desk.settings.glass_library = recipe.library;
		if number.is_none() {
			desk.settings.glass_material = recipe.style;
		}
		desk.save_soon();
		if let Some(number) = number {
			self.change_settings(number, false, |own| {
				own.set_effect(Some(BackgroundEffect::LiquidGlass));
				own.glass_material = Some(recipe.style);
			});
		}
		log(format_args!("用上了编辑器里的{}玻璃材质", if number.is_some() { "分区" } else { "全局" }));
		self.restyle();
	}
}

#[cfg(test)]
mod tests {
	use super::*;
	use crate::settings::FenceSettings;

	#[test]
	fn a_trial_changes_only_its_own_zones() {
		let fence = |id: &str, material| FenceSettings { id: id.to_owned(), glass_material: material, ..Default::default() };
		let clear = GlassStyle { refraction: 10, ..GlassStyle::STANDARD };
		let odd = GlassStyle { refraction: -40, ..GlassStyle::STANDARD };
		let mut settings = AppSettings::default();
		settings.fences = vec![fence("a", None), fence("b", Some(odd))];
		assert!(matches!(tried(None, None, &settings), Cow::Borrowed(_)));
		let quality = GlassQuality { percent: 50, ..GlassQuality::STANDARD };
		let trial = Trial { id: None, style: clear, quality };
		let seen = tried(Some(&trial), None, &settings);
		assert_eq!((seen.glass_material, seen.glass_quality.percent), (clear, 50));
		assert_eq!([seen.fences[0].glass_material, seen.fences[1].glass_material], [None, Some(odd)]);
		let seen = tried(Some(&Trial { id: Some("b".to_owned()), ..trial }), None, &settings).into_owned();
		assert_eq!(seen.glass_material, settings.glass_material);
		assert_eq!([seen.fences[0].glass_material, seen.fences[1].glass_material], [None, Some(clear)]);
	}
}
