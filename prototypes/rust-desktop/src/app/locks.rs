//! 分区密码锁：点了先验证再露出内容，卷起或者鼠标离开以后重新锁上。规则与 WPF 版 `FenceWindow` 里密码锁那一段一致。
//! 验证和换密码的对话框在单独的进程里，见 [`crate::panel::Errand`]，密码的明文不到主程序来。

use super::panels::Aim;
use super::*;
use crate::panel::{Errand, Sent, Which};
use crate::scene::Pass;
use crate::settings::{AppSettings, FenceLockMethod};

/// 鼠标离开多久重新锁上，设成 0 秒也隔这么久才看一次。
const SHORTEST: f64 = 0.1;

/// 配置里用密码解锁却没有密码，锁上就打不开了，取消各分区的密码锁。返回改没改。
pub(super) fn drop_dead_locks(settings: &mut AppSettings) -> bool {
	if settings.fence_lock_method != FenceLockMethod::Password || settings.fence_lock_password.is_some() || !settings.fences.iter().any(|f| f.password_locked) {
		return false;
	}
	settings.fences.iter_mut().for_each(|f| f.password_locked = false);
	log("配置里没有分区密码锁的密码，取消了各分区的密码锁");
	true
}

impl App {
	/// 这个标签锁着，还没有验证。
	pub(super) fn sealed(&self, number: usize) -> bool {
		self.find_tab(number).is_some_and(|(screen, fence, tab)| self.screens[screen].fences[fence].tabs[tab].sealed)
	}

	/// 标题栏上的这个位置是第几个标签的密码锁按钮。
	pub(super) fn lock_under(&self, screen: usize, fence: usize, point: Point) -> Option<usize> {
		let s = &self.screens[screen];
		let f = &s.fences[fence];
		let local = f.shape(&s.metrics).local(point);
		f.locks.iter().position(|l| l.is_some_and(|area| area.contains(local)))
	}

	/// 这个位置在锁着的内容上，是哪个标签的。
	pub(super) fn cover_under(&self, window: HWND, point: Point) -> Option<usize> {
		let (screen, Hit::Body(fence)) = self.hit(window, point)? else {
			return None;
		};
		Some(self.screens[screen].fences[fence].tab()).filter(|t| t.sealed).map(|t| t.number)
	}

	/// 点了密码锁按钮：锁着就验证，开着就马上锁上。点的不是当前标签时先切过去。
	pub(super) fn press_lock(&mut self, screen: usize, fence: usize, tab: usize) {
		if self.screens[screen].fences[fence].active != tab {
			self.switch_tab(screen, fence, tab);
			self.keep_layout();
		}
		let number = self.screens[screen].fences[fence].tab().number;
		if self.sealed(number) { self.unlock(number) } else { self.relock(number) }
	}

	/// 验证以后露出内容。提示里不写分区的名称，验证的时候可以改点别的分区。
	pub(super) fn unlock(&mut self, number: usize) {
		if self.sealed(number) {
			self.verify(Errand::Unlock, Some(number));
		}
	}

	/// 菜单里开关密码锁。上锁前先看解得开解不开，锁着时要取消得先验证。
	pub(super) fn toggle_password(&mut self, number: usize) {
		let (Some(own), Some(desk)) = (self.settings_of(number), &self.desk) else {
			return;
		};
		if own.password_locked {
			if self.sealed(number) { self.verify(Errand::Remove, Some(number)) } else { self.guard(number, false) }
		} else if desk.settings.fence_lock_method == FenceLockMethod::Password && desk.settings.fence_lock_password.is_some() {
			self.guard(number, true);
		} else {
			self.verify(Errand::Prepare, Some(number));
		}
	}

	/// 打开验证或者换密码的对话框。同时只开一个，已经开着就叫到前面来；都是要解锁的话，通过以后只解开最后点的那个。
	pub(super) fn verify(&mut self, errand: Errand, number: Option<usize>) {
		if let Some(panel) = self.panels.iter_mut().find(|p| matches!(p.aim, Aim::Lock(..))) {
			if errand == Errand::Unlock && matches!(panel.aim, Aim::Lock(Errand::Unlock, _)) {
				panel.aim = Aim::Lock(errand, number);
			}
			panel.say(Sent::Open(None));
			return;
		}
		let zone = number.and_then(|n| self.settings_of(n)).map(|own| own.title.clone()).unwrap_or_default();
		self.open_panel(Aim::Lock(errand, number), Which::Lock { errand, zone });
	}

	/// 对话框那边通过了，`fresh` 是新设的密码的校验串。
	pub(super) fn passed(&mut self, errand: Errand, number: Option<usize>, fresh: Option<String>) {
		let Some(desk) = &mut self.desk else {
			return;
		};
		let settings = &mut desk.settings;
		if fresh.is_some() {
			log(if settings.fence_lock_password.is_some() { "修改了分区密码锁的密码" } else { "设置了分区密码锁的密码" });
			settings.fence_lock_password = fresh;
		}
		match errand {
			Errand::Unlock => {
				if let Some(number) = number {
					self.unseal(number);
				}
				return;
			}
			Errand::Remove | Errand::Prepare => {
				if let Some(number) = number {
					self.guard(number, errand == Errand::Prepare);
				}
			}
			Errand::Method(method) => {
				settings.fence_lock_method = method;
				log(format_args!("分区密码锁改用{}解锁", if method == FenceLockMethod::WindowsHello { " Windows Hello" } else { "密码" }));
			}
			Errand::Change => {}
			Errand::Clear => {
				settings.fence_lock_password = None;
				if settings.fence_lock_method == FenceLockMethod::WindowsHello {
					log("清除了分区密码锁的备用密码");
				} else {
					settings.fences.iter_mut().for_each(|f| f.password_locked = false);
					log("清除了分区密码锁的密码，取消了所有分区的密码锁");
					self.restyle();
					self.guarded();
				}
			}
			Errand::Search => {
				settings.peek_search_locked_zones = true;
				self.refresh_finder();
			}
		}
		if let Some(desk) = &mut self.desk {
			desk.save_soon();
		}
	}

	/// 给一个分区上锁或者取消。
	pub(super) fn guard(&mut self, number: usize, on: bool) {
		self.change_settings(number, false, |own| own.password_locked = on);
		if let Some(own) = self.settings_of(number) {
			log(format_args!("分区「{}」{}了密码锁", own.title, if on { "上" } else { "取消" }));
		}
		self.set_pass(number, None);
	}

	fn relock_after(&self) -> f64 {
		self.desk.as_ref().map_or(SHORTEST, |d| d.settings.fence_relock_seconds.max(SHORTEST))
	}

	/// 验证通过了，露出内容。等的时候可能已经取消了密码锁，或者删掉了分区。
	fn unseal(&mut self, number: usize) {
		if self.sealed(number) {
			self.set_pass(number, Some(Pass::new(now(), self.relock_after())));
		}
	}

	/// 马上重新锁上。没有解开的不变。
	pub(super) fn relock(&mut self, number: usize) {
		if self.find_tab(number).is_some_and(|(screen, fence, tab)| self.screens[screen].fences[fence].tabs[tab].pass.is_some()) {
			self.set_pass(number, None);
		}
	}

	/// 分区卷起了，里面解开的标签都重新锁上。
	pub(super) fn relock_fence(&mut self, screen: usize, fence: usize) {
		let numbers: Vec<usize> = self.screens[screen].fences[fence].tabs.iter().filter(|t| t.pass.is_some()).map(|t| t.number).collect();
		numbers.into_iter().for_each(|n| self.relock(n));
	}

	/// 鼠标离开了分区，从现在起算什么时候锁上。
	pub(super) fn leave_locks(&mut self, screen: usize, fence: usize) {
		let after = self.relock_after();
		self.screens[screen].fences[fence].tabs.iter_mut().filter_map(|t| t.pass.as_mut()).for_each(|p| p.leave(now(), after));
	}

	/// 换成解开或者锁着，里面的图标跟着露出来或者收起来。
	fn set_pass(&mut self, number: usize, pass: Option<Pass>) {
		let Some((screen, fence, tab)) = self.find_tab(number) else {
			return;
		};
		let f = &mut self.screens[screen].fences[fence];
		f.tabs[tab].pass = pass;
		// 图标是第几个全变了，记着的都不能再用。
		(f.hover, f.scrolling) = (None, None);
		(self.hover, self.press, self.name_click) = (None, None, None);
		if pass.is_none() {
			// 顺便收起筛选框。
			self.sift(number, None);
		} else {
			self.restyle_tab(number);
		}
		self.guarded();
		self.update_hover();
	}

	/// 哪些分区锁着变了，马上重新看要不要取动态壁纸的画面，搜索框里的内容也跟着变。
	fn guarded(&mut self) {
		self.look_at = 0.0;
		self.masked();
		self.refresh_finder();
	}

	/// 解开的分区到点看要不要重新锁上。返回下次要看的时刻。
	pub(super) fn tend_locks(&mut self) -> Option<f64> {
		if !self.screens.iter().flat_map(|s| &s.fences).any(|f| f.tabs.iter().any(|t| t.pass.is_some())) {
			return None;
		}
		let (at, after) = (now(), self.relock_after());
		let point = pointer::Hand::Real.at(0.0);
		let busy = self.popped.is_some() || self.field.is_some() || self.press.is_some() || self.band.is_some() || self.dragging_out;
		let entered = self.carried_over();
		let (mut expired, mut next) = (Vec::new(), None::<f64>);
		for (screen, s) in self.screens.iter_mut().enumerate() {
			for (fence, f) in s.fences.iter_mut().enumerate() {
				let (over, inside) = (self.over == Some((screen, fence)), f.visible().contains(point));
				let held = busy || self.drag.as_ref().is_some_and(|d| (d.screen, d.fence) == (screen, fence)) || entered == Some((screen, fence));
				for tab in &mut f.tabs {
					let Some(pass) = &mut tab.pass else {
						continue;
					};
					// 鼠标回来了，离开的时候再算，不用一直看着。
					if over {
						(pass.grace, pass.due) = (0.0, f64::INFINITY);
					} else if pass.over(at, inside, held, after) {
						expired.push(tab.number);
					} else {
						next = Some(next.map_or(pass.due, |n| n.min(pass.due)));
					}
				}
			}
		}
		expired.into_iter().for_each(|n| self.relock(n));
		next
	}
}
