//! 玻璃动效该收着的时候：系统关了动画、全屏的程序盖住了屏幕、电脑在省电。画质设置决定收到什么程度。

use windows::Win32::System::Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS};

use super::*;
use crate::desktop::host::is_desktop;
use crate::motion::Pace;
use crate::settings::glass::GlassQuality;

/// 隔多久看一次有没有全屏的程序，和是不是在省电。
const LOOK_FRONT: f64 = 0.25;
const LOOK_POWER: f64 = 2.0;

#[derive(Default)]
pub(super) struct Restraint {
	front_at: f64,
	power_at: f64,
	saving: bool,
	/// 每个显示器是不是被全屏的程序占满了。
	full: Vec<bool>,
	/// 每个显示器现在怎么做动效。
	paces: Vec<Pace>,
	/// 自动检查用：假装有没有全屏的程序、是不是在省电。
	pub(super) pretend: Option<(bool, bool)>,
}

impl Restraint {
	pub(super) fn pace(&self, screen: usize) -> Pace {
		self.paces.get(screen).copied().unwrap_or_default()
	}

	/// 这个显示器上玻璃底下的屏幕画面多久换一帧，空的是停在现在这一帧。
	pub(super) fn film(&self, quality: &GlassQuality, screen: usize) -> Option<f64> {
		Pace::film(quality, self.full.get(screen).copied().unwrap_or_default(), self.saving)
	}
}

/// 前台的程序占满了 `area`。桌面和本程序的窗口不算。
fn filled(area: Rect) -> bool {
	let front = unsafe { GetForegroundWindow() };
	let mut bounds = RECT::default();
	!front.is_invalid() && !is_desktop(front) && layers::role(front) == 0 && unsafe { GetWindowRect(front, &mut bounds) }.is_ok() && window::rect(bounds).encloses(area)
}

fn saving() -> bool {
	let mut status = SYSTEM_POWER_STATUS::default();
	unsafe { GetSystemPowerStatus(&mut status) }.is_ok() && status.SystemStatusFlag != 0
}

impl App {
	/// 看看动效现在该做到什么程度，动态壁纸也跟着快慢或者停住。隔一会儿才真的去查，可以每帧调用。
	pub(super) fn restrain(&mut self, at: f64) {
		let r = &mut self.restraint;
		if let Some((full, saving)) = r.pretend {
			(r.full, r.saving) = (vec![full; self.screens.len()], saving);
		} else {
			if at >= r.front_at || r.full.len() != self.screens.len() {
				r.front_at = at + LOOK_FRONT;
				r.full = self.screens.iter().map(|s| filled(s.area)).collect();
			}
			if at >= r.power_at {
				r.power_at = at + LOOK_POWER;
				r.saving = saving();
			}
		}
		// 隐私模式里光照和水波会带出图标的颜色和位置，全部停下。
		let (quality, animated) = (&self.gpu.quality, self.ambience.animations && !self.desk.as_ref().is_some_and(|d| d.settings.privacy_mode));
		r.paces = r.full.iter().map(|&full| Pace::new(quality, animated, full, r.saving)).collect();
		if let Some(live) = &mut self.live {
			live.pace(Pace::film(quality, r.full.iter().all(|&f| f), r.saving));
		}
	}

	/// 要不要取动态壁纸的画面，记进设置。关掉以后玻璃下面是静态的壁纸。
	pub(super) fn set_auto_capture(&mut self, on: bool) {
		if let Some(desk) = &mut self.desk {
			desk.settings.glass_auto_capture = on;
			desk.save_soon();
			self.look_at = 0.0;
		}
	}

	/// 用户允许取动态壁纸的画面。
	pub(super) fn auto_capture(&self) -> bool {
		self.desk.as_ref().is_none_or(|d| d.settings.glass_auto_capture)
	}
}
