//! 不属于哪一个分区的事：托盘菜单、快捷键、命令行和别的实例交来的事、通知、开机启动。规则与 WPF 版 `FenceManager`、`App.xaml.cs` 一致。

use super::command::{Manner, open, when};
use super::fences::Fresh;
use super::*;
use crate::entries::Entry;
use crate::explorer_menu::{self, Standing};
use crate::launch::Opening;
use crate::menu::Subject;
use crate::placement::{nearest_display, pull_inside};
use crate::settings::HideTarget;
use crate::single::Task;
use crate::sponsor::PAGE;

/// 退出用的快捷键，只有原型有。
pub(super) const QUIT_KEY: i32 = 1;

/// 新分区默认多大，DIP。
const FRESH: (f32, f32) = (340.0, 240.0);

/// 用户点了通知、菜单以外的地方以后接着做什么。
pub(super) type Clicked = Box<dyn FnOnce(&mut App) -> Result<()>>;

impl App {
	/// 把桌面和文件夹的右键菜单登记到系统里，设置里关掉了就撤掉。只有安装好的程序才做。
	pub(super) fn apply_explorer_menu(&mut self) {
		let Some(desk) = &self.desk else {
			return;
		};
		let (enabled, data) = (desk.settings.desktop_context_menu, desk.store_folder().to_owned());
		if self.isolated {
			self.invoked.push((format!("explorer-menu {enabled}"), Vec::new()));
		} else if single::installed() {
			explorer_menu::register::apply(enabled, Some(data).filter(|data| !single::is_home(data)));
		}
	}

	/// 右键菜单的服务进程随时会来问，先把回答备好。
	pub(super) fn stand(&self) {
		if let Some(desk) = &self.desk {
			let s = &desk.settings;
			let standing = Standing { target: s.double_click_target, double_click: s.double_click_to_hide, shown: s.desktop_context_menu, privacy: s.privacy_mode, language: text::language() };
			tray::stand(standing);
		}
	}

	/// 托盘的右键菜单。
	pub(super) fn tray_entries(&self) -> Option<(Vec<Entry>, Vec<Command>)> {
		let settings = &self.desk.as_ref()?.settings;
		let mut offer = command::Offer::default();
		let o = &mut offer;
		let smart = o.smart(0, None);
		let there = !settings.fences.is_empty();
		let locked = there && settings.fences.iter().all(|f| f.locked);
		let mut entries = vec![
			o.item(text::tray_new_fence(), Command::New(Fresh::Empty, 0, None)),
			o.item(text::tray_new_portal_fence(), Command::New(Fresh::Folder, 0, None)),
			open(text::tray_new_smart_fence(), smart),
			o.item(text::menu_tidy_up(), Command::Organize),
			Entry::default(),
		];
		// 正在取动态壁纸的画面时说一声，可以停掉。
		let capture = match self.live_state() {
			State::Playing => Some(text::glass_running()),
			State::Paused if settings.glass_auto_capture => Some(text::glass_paused()),
			State::Paused | State::Gone => None,
		};
		let targets = [(HideTarget::All, text::hide_all()), (HideTarget::Icons, text::hide_icons()), (HideTarget::Fences, text::hide_fences())];
		let targets = targets.into_iter().map(|(target, name)| o.radio(name, settings.double_click_target == target, Command::HideTarget(target))).collect();
		entries.push(when(settings.double_click_to_hide, open(text::menu_double_click(), targets)));
		entries.extend(capture.map(|status| o.item(format!("{status} · {}", text::glass_stop()), Command::AutoCapture(false))));
		entries.extend([
			Entry { checked: settings.privacy_mode, ..o.item(text::settings::menu_privacy_mode_label(), Command::Privacy(!settings.privacy_mode)) },
			Entry { checked: locked, ..when(there, o.item(text::menu_lock_all(), Command::LockAll(!locked))) },
			when(there, o.item(text::menu_reset_positions(), Command::ResetPositions)),
			Entry::default(),
			Entry { main: true, ..o.item(text::menu_settings(), Command::Settings) },
		]);
		// 开机启动和更新都是正式版的事，试用时不给。
		let trying = crate::trial::active();
		if !trying {
			entries.extend([
				Entry { startup: true, ..o.item(text::menu_autostart(), Command::Autostart) },
				o.item(text::check_for_updates(), Command::CheckUpdate),
				o.item(text::switch::button(), Command::FindClassic),
			]);
		}
		if self.desk.as_ref().is_some_and(|d| d.supporter.is_none()) {
			entries.push(o.item(text::settings::support_author_menu(), Command::Support));
		}
		entries.extend([Entry::default(), o.item(if trying { text::end_trial() } else { text::menu_exit() }, Command::Exit)]);
		Some(offer.finish(entries))
	}

	/// 打开赞助版的商品页。名称写成网址，打不开时才认得出来。
	pub(super) fn support(&mut self) {
		self.hand_over_to_explorer(vec![Opening::new(PAGE.to_owned(), PAGE.into(), false)]);
	}

	pub(super) fn tray_menu(&mut self, point: Point) {
		self.leave_field();
		self.close_menus();
		if let Some(offer) = self.tray_entries() {
			self.show_menu(Subject::Own, offer, point, Manner::default());
		}
	}

	/// 做命令行、托盘或者别的实例要求的一件事。
	pub(super) fn order(&mut self, order: Order) -> Result<()> {
		if self.desk.is_none() {
			return Ok(());
		}
		match order {
			Order::NewFence | Order::NewPortal | Order::NewSmart => {
				// 先按现在的鼠标位置定好放在哪里，选文件夹的时候鼠标会挪走。
				let (screen, at) = self.beside_pointer();
				let fresh = match order {
					Order::NewFence => Fresh::Empty,
					Order::NewPortal => Fresh::Folder,
					_ => Fresh::Custom,
				};
				self.new_fence(fresh, screen, Some(at))
			}
			Order::Organize => {
				self.organize();
				Ok(())
			}
			Order::Toggle => {
				self.toggle_veil();
				Ok(())
			}
			Order::HideAll => self.run(Command::HideTarget(HideTarget::All)),
			Order::HideIcons => self.run(Command::HideTarget(HideTarget::Icons)),
			Order::HideFences => self.run(Command::HideTarget(HideTarget::Fences)),
			Order::Exit => {
				self.quit = true;
				Ok(())
			}
			Order::Settings => {
				self.open_settings(None);
				Ok(())
			}
			Order::Privacy => {
				self.set_privacy(!self.private());
				Ok(())
			}
		}
	}

	/// 交来的一件事。接管桌面以前先记着。
	pub(super) fn task(&mut self, task: Task) -> Result<()> {
		if self.desk.as_ref().is_some_and(|d| !d.settled()) {
			self.tasks.push(task);
			return Ok(());
		}
		match task {
			Task::Order(order) => self.order(order),
			Task::Folders(false, folders) => self.map_folders(&folders),
			Task::Folders(true, folders) => self.smart_folders(folders),
		}
	}

	/// 接管以后把记着的事做掉。
	pub(super) fn tend_tasks(&mut self) -> Result<()> {
		if !self.tasks.is_empty() && self.desk.as_ref().is_some_and(Desk::settled) {
			std::mem::take(&mut self.tasks).into_iter().try_for_each(|t| self.task(t))?;
		}
		Ok(())
	}

	/// 以鼠标的位置作左上角、默认大小的范围，收在工作区里。
	fn beside_pointer(&self) -> (usize, Rect) {
		let point = Hand::Real.at(0.0);
		let screen = nearest_display(self.screens.iter().map(|s| s.area), point).unwrap_or(0);
		let s = &self.screens[screen];
		let size = |dip: f32| (dip * s.metrics.scale) as i32;
		(screen, pull_inside(Rect::new(0, 0, size(FRESH.0), size(FRESH.1)).offset(point.x, point.y), s.work))
	}

	/// 全部分区一起锁定或者解锁。
	pub(super) fn lock_all(&mut self, on: bool) {
		if let Some(desk) = &mut self.desk {
			desk.settings.fences.iter_mut().for_each(|f| f.locked = on);
			desk.save_soon();
		}
		self.restyle();
	}

	pub(super) fn hotkey(&mut self, id: i32) {
		match id {
			QUIT_KEY => self.quit = true,
			peek::PEEK_KEY => self.toggle_peek(),
			peek::ESCAPE_KEY => self.end_peek(true),
			masking::PRIVACY_KEY => self.set_privacy(!self.private()),
			_ => {}
		}
	}

	/// 在通知区说一件事，`clicked` 是用户点了以后做什么。
	pub(super) fn notify(&mut self, title: &str, text: String, clicked: Option<Clicked>) {
		if let Some(tray) = &mut self.tray {
			tray.notify(title, &text);
			tray.clicked = clicked;
			if self.isolated {
				self.notices.push((title.to_owned(), text));
			}
		}
	}

	pub(super) fn notice_clicked(&mut self) -> Result<()> {
		let clicked = self.tray.as_mut().and_then(|t| t.clicked.take());
		clicked.map_or(Ok(()), |act| act(self))
	}

	/// 安装程序勾选开机启动时只写了 Run 项，很早的版本建的计划任务直接启动主程序，都换成跳板。
	/// 后一种读计划任务才知道，所以只在版本变了以后看一次。`changed` 是版本变了。
	pub(super) fn settle_autostart(&self, changed: bool) {
		if !self.isolated && single::installed() && (changed || crate::autostart::runs_from_registry()) {
			jobs::settle_autostart();
		}
	}

	/// 打开或者关掉开机启动，由子进程去改，改不了再告诉用户。
	pub(super) fn set_autostart(&mut self) {
		let (true, Some(watcher)) = (self.desk.is_some(), &self.watcher) else {
			return;
		};
		let arguments = self.startup_arguments();
		if self.isolated {
			self.invoked.push((arguments, Vec::new()));
			return;
		}
		jobs::switch_autostart(arguments, watcher.reporter.clone());
	}
}
