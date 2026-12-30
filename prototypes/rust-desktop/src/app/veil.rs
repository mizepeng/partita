//! 双击桌面藏起或者露出图标和分区，以及启动时先藏着。规则与 WPF 版 `FenceManager.SetHidden` 一致。

use super::*;
use crate::settings::{AppSettings, HideTarget, StartupVisibility};

/// 现在藏着什么。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct Veil {
	/// 正藏着。换了要藏的对象时，两样可能都没藏，下一次双击仍然是露出来。
	on: bool,
	pub(super) icons: bool,
	pub(super) fences: bool,
}

impl Veil {
	/// 启动时藏着什么。关掉了双击隐藏就没有办法恢复，所以不藏。
	pub(super) fn at_start(settings: &AppSettings) -> Self {
		let target = match settings.startup_visibility {
			_ if !settings.double_click_to_hide => None,
			StartupVisibility::Show => None,
			StartupVisibility::Hide => Some(settings.startup_hide_target),
			StartupVisibility::Restore => settings.last_hidden,
		};
		target.map_or_else(Self::default, |t| {
			let (icons, fences) = t.parts();
			Self { on: true, icons, fences }
		})
	}

	pub(super) const fn any(self) -> bool {
		self.icons || self.fences
	}

	pub(super) const fn on(self) -> bool {
		self.on
	}

	/// 写进配置里的样子，下次启动可以恢复。
	const fn target(self) -> Option<HideTarget> {
		match (self.icons, self.fences) {
			(true, true) => Some(HideTarget::All),
			(true, false) => Some(HideTarget::Icons),
			(false, true) => Some(HideTarget::Fences),
			(false, false) => None,
		}
	}
}

impl App {
	/// 藏着的露出来，露着的藏起来。
	pub(super) fn toggle_veil(&mut self) {
		self.veil.on = !self.veil.on;
		self.apply_veil();
	}

	/// 双击时藏哪些换了。正藏着的马上按新的来，不会留下恢复不了的。
	pub(super) fn set_hide_target(&mut self, target: HideTarget) {
		let Some(desk) = &mut self.desk else {
			return;
		};
		desk.settings.double_click_target = target;
		desk.save_soon();
		self.apply_veil();
	}

	/// 露出分区。用户要看到某个分区时先做。
	pub(super) fn unveil_fences(&mut self) {
		if self.veil.fences {
			self.toggle_veil();
		}
	}

	fn apply_veil(&mut self) {
		let Some(desk) = &mut self.desk else {
			return;
		};
		let (icons, fences) = desk.settings.double_click_target.parts();
		let on = self.veil.on;
		self.veil = Veil { on, icons: on && icons, fences: on && fences };
		if desk.settings.last_hidden != self.veil.target() {
			desk.settings.last_hidden = self.veil.target();
			desk.save_soon();
		}
		self.show_veil(true);
		log(format_args!("双击隐藏：图标{}，分区{}", if self.veil.icons { "藏着" } else { "露着" }, if self.veil.fences { "藏着" } else { "露着" }));
	}

	/// 按 `veil` 藏起或者露出，图标和分区同时开始。`slowly` 为假时马上到位。
	pub(super) fn show_veil(&mut self, slowly: bool) {
		if self.veil.fences && !self.screens.iter().all(Screen::veiled) {
			self.release_raise();
			self.leave_field();
			self.clear_chosen();
			// 藏起来的不留选择。
			let selected: Vec<At> = self.places().into_iter().filter(|at| at.home != Home::Desktop && self.item(*at).selected).collect();
			for at in selected {
				self.set_selected(at, false);
			}
			self.focus = None;
		}
		if self.veil.icons {
			let selected: Vec<At> = self.places().into_iter().filter(|at| at.home == Home::Desktop && self.item(*at).selected).collect();
			for at in selected {
				self.set_selected(at, false);
			}
		}
		self.show_loose();
		for screen in &mut self.screens {
			match screen.veil(&self.gpu, self.veil.fences, slowly) {
				Ok(changed) => self.dirty |= changed,
				Err(error) => log(format_args!("分区淡入淡出失败：{error}")),
			}
		}
		self.settle_loose = Some(now() + crate::loose::FADE + 0.05);
		self.update_hover();
	}
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn starting_hidden_follows_the_settings() {
		let mut settings = AppSettings::default();
		(settings.startup_hide_target, settings.last_hidden) = (HideTarget::Icons, Some(HideTarget::Fences));
		assert_eq!(Veil::at_start(&settings), Veil::default());
		settings.startup_visibility = StartupVisibility::Hide;
		assert_eq!(Veil::at_start(&settings), Veil { on: true, icons: true, fences: false });
		settings.startup_visibility = StartupVisibility::Restore;
		assert_eq!(Veil::at_start(&settings), Veil { on: true, icons: false, fences: true });
		assert_eq!(Veil::at_start(&settings).target(), Some(HideTarget::Fences));
		settings.last_hidden = None;
		assert_eq!(Veil::at_start(&settings), Veil::default());
		(settings.last_hidden, settings.double_click_to_hide) = (Some(HideTarget::All), false);
		assert_eq!(Veil::at_start(&settings), Veil::default());
	}
}
