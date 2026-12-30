//! 隐私模式：打开和关掉，前台换了以后重新算哪些要打码，飞着的图标、玻璃和动态壁纸跟着收住。规则与 WPF 版 `FenceManager.ApplyPrivacy` 一致。

use super::panels::Aim;
use super::*;
use crate::desktop::host::is_desktop;
use crate::hotkey::Hotkey;
use crate::privacy::{Area, Mask, mask};
use crate::settings::{AppSettings, FenceSettings};

/// 开关隐私模式的快捷键。
pub(super) const PRIVACY_KEY: i32 = 4;

impl App {
	/// 隐私模式开着，不管现在有没有露出来。
	pub(super) fn private(&self) -> bool {
		self.desk.as_ref().is_some_and(|d| d.settings.privacy_mode)
	}

	/// 能不能取动态壁纸的画面：用户允许，没有开隐私模式，也没有看得见的玻璃分区锁着。
	pub(super) fn may_capture(&self) -> bool {
		self.auto_capture() && !self.private() && !self.screens.iter().flat_map(|s| &s.fences).any(|f| f.skin().glass() && f.tab().sealed && !f.away())
	}

	/// 设置窗口和预览窗口能不能取屏幕上的画面。分区锁着时，它们底下可能有分区的内容，一律不取。
	pub(super) fn may_mirror(&self) -> bool {
		self.hardware && self.auto_capture() && !self.private() && !self.screens.iter().flat_map(|s| &s.fences).any(|f| f.tab().sealed && !f.away())
	}

	/// 按设置换开关隐私模式的快捷键。`report` 是被占用时要不要弹通知。
	pub(super) fn apply_privacy_hotkey(&mut self, report: bool) {
		let (Some(desk), Some(tray)) = (&self.desk, &self.tray) else {
			return;
		};
		let wanted = if self.recording { None } else { Hotkey::parse(&desk.settings.privacy_hotkey) };
		let result = tray.set_hotkey(PRIVACY_KEY, wanted);
		self.privacy_taken = result.is_err();
		if let (Err(error), Some(hotkey)) = (result, wanted) {
			log(format_args!("隐私模式快捷键 {hotkey} 注册失败，可能已被其他程序占用：{error}"));
			if report {
				self.notify(&text::hotkey_taken(&hotkey.to_string()), text::lock::privacy_hotkey_not_active().to_owned(), None);
			}
		}
	}

	pub(super) fn set_privacy(&mut self, on: bool) {
		let Some(desk) = self.desk.as_mut().filter(|d| d.settings.privacy_mode != on) else {
			return;
		};
		desk.settings.privacy_mode = on;
		desk.save_soon();
		self.privacy_switched(on);
		self.restyle();
	}

	/// 隐私模式刚打开或者关掉，设置已经改好。
	pub(super) fn privacy_switched(&mut self, on: bool) {
		log(if on { "打开隐私模式" } else { "关掉隐私模式" });
		// 马上重新看要不要取动态壁纸的画面。
		self.look_at = 0.0;
	}

	/// 「桌面在前台」：资源管理器的桌面，或者本程序除设置窗口和它弹出的对话框以外的窗口。
	fn is_home(&self, window: HWND) -> bool {
		is_desktop(window) || layers::is_ours(window) && !self.panels.iter().any(|p| p.aim == Aim::Settings && p.process.load(Ordering::Relaxed) == layers::process_of(window))
	}

	/// 前台换成了 `window`。空的不算，点击、框选时前台会短暂地没有。
	pub(super) fn front_moved(&mut self, window: HWND) {
		if !window.is_invalid() {
			self.fronted(self.is_home(window));
		}
	}

	/// 桌面到了前台，或者离开了前台。
	pub(super) fn fronted(&mut self, desktop: bool) {
		if let Some(desk) = self.desk.as_mut().filter(|d| d.theme.active != desktop) {
			desk.theme.active = desktop;
			self.remask();
		}
	}

	/// 只换打码的样子，别的都没有变。
	fn remask(&mut self) {
		let Some(desk) = &self.desk else {
			return;
		};
		let (settings, active) = (&desk.settings, desk.theme.active);
		for s in &mut self.screens {
			self.dirty |= s.loose.set_mask(mask(settings, Area::DesktopIcons, active));
			for fence in 0..s.fences.len() {
				let mut changed = false;
				for tab in &mut s.fences[fence].tabs {
					if let Some(own) = settings.fence(&tab.group.id) {
						let fresh = mask(settings, Area::of(own), active);
						changed |= std::mem::replace(&mut tab.mask, fresh) != fresh;
					}
				}
				if changed {
					s.mark_content(fence, None);
					self.dirty = true;
				}
			}
		}
		self.masked();
	}

	/// 打码的样子换过以后：明文还在飞的直接落地，哪里都不打码了就把模糊图还回去。
	pub(super) fn masked(&mut self) {
		if self.flying.iter().any(|f| !f.hidden && self.hides_flight(f.number())) {
			self.ground();
		}
		if !self.screens.iter().any(|s| s.loose.mask().any() || s.fences.iter().any(|f| f.tabs.iter().any(|t| t.mask.any()))) {
			self.painter.forget_smears();
		}
	}

	/// 飞向这个标签（空的是飞向桌面）的图标要不要打码，两头有一头打码就打码。
	pub(super) fn hides_flight(&self, number: Option<usize>) -> bool {
		let desktop = self.desk.as_ref().is_some_and(|d| mask(&d.settings, Area::DesktopIcons, d.theme.active).icons);
		desktop || number.and_then(|n| self.find_tab(n)).is_some_and(|(screen, fence, tab)| self.screens[screen].fences[fence].tabs[tab].mask.icons)
	}

	/// 鼠标在哪个分区的标题栏上，隐私模式里露出那里的标题。
	pub(super) fn bare_title(&mut self, bar: Option<(usize, usize)>) {
		for (i, s) in self.screens.iter_mut().enumerate() {
			for fence in 0..s.fences.len() {
				let f = &mut s.fences[fence];
				let bared = bar == Some((i, fence));
				if std::mem::replace(&mut f.bared, bared) != bared && f.tab().mask.titles {
					s.mark_bar(fence);
					self.dirty = true;
				}
			}
		}
	}

	/// 一个图标所在的地方要打什么码。
	pub(super) fn mask_at(&self, at: At) -> Mask {
		let s = &self.screens[at.screen];
		if let Home::Fence(fence) = at.home { s.fences[fence].tab().mask } else { *s.loose.mask() }
	}

	/// 搜索框里来自这个分区的几行怎么打码，空的是来自桌面。
	pub(super) fn mask_of(settings: &AppSettings, fence: Option<&FenceSettings>, active: bool) -> Mask {
		mask(settings, fence.map_or(Area::DesktopIcons, Area::of), active)
	}
}
