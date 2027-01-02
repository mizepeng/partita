//! 设置窗口这些另开进程的窗口：打开它们，把它们改的设置用上，再把主程序这边的变化告诉它们。

use std::sync::Arc;
use std::sync::mpsc::Sender;

use serde_json::{Map, Value};
use windows::Win32::UI::Shell::FOLDERID_Downloads;
use windows::Win32::UI::WindowsAndMessaging::AllowSetForegroundWindow;

use super::fences::{folder_title, known_folder, unique_title};
use super::studio::{Trial, tried};
use super::*;
use crate::badges::Looks;
use crate::panel::{self, Conditions, Deed, Errand, Said, Sent, State as Situation, Which};
use crate::settings::icons::IconOptions;
use crate::settings::rules::SmartFilter;
use crate::settings::{AppSettings, BackgroundEffect, FenceSettings};
use crate::settings::store::{BackupReason, read_exported};
use crate::settings::switch;
use crate::skin::suppressed;
use crate::text::Language;
use crate::text::settings::{self as words, Page};
use crate::text::switch as swap;
use crate::update::Bulletin;

/// 窗口是给谁开的。
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Aim {
	Settings,
	/// 调这个标签的不透明度，后一项是打开前的，取消时改回去。
	Opacity(usize, Option<f64>),
	/// 新建智能分区，放在哪里。
	Fresh(usize, Option<Rect>),
	/// 改这个标签的条件。
	Smart(usize),
	/// 调这个标签的玻璃材质，空的是全局的。
	Glass(Option<usize>),
	/// 调这个标签的图标大小和间距，空的是全局的。
	Icons(Option<usize>),
	/// 验证分区密码锁或者换密码，通过以后对哪个标签做。
	Lock(Errand, Option<usize>),
}

/// 开着的一个窗口。
pub(super) struct Panel {
	number: u64,
	pub(super) aim: Aim,
	to: Sender<Sent>,
	/// 它的进程号。
	/// 还没有启动好的时候是 0。
	pub(super) process: Arc<AtomicU32>,
	/// 它手里的配置和情况，和现在的不一样时再发一份。
	settings: AppSettings,
	state: Situation,
	/// 告诉过它的更新和换版本的状态。
	told: Bulletin,
	/// 收到了它的第几次改动。
	heard: u64,
	/// 收到了改动，还没有告诉它。
	owing: bool,
	/// 液态玻璃编辑器里有还没用上的改动。
	pub(super) drafting: bool,
}

impl Panel {
	pub(super) fn say(&self, sent: Sent) {
		if let Sent::Open(_) = sent {
			// 上次给的机会可能已经用掉了。
			let _ = unsafe { AllowSetForegroundWindow(self.process.load(Ordering::Relaxed)) };
		}
		// 送不到是窗口已经关了，马上会收到它结束的消息。
		let _ = self.to.send(sent);
	}
}

impl App {
	/// 开机启动时带上的参数。用默认位置的数据时没有，和 WPF 版一样。
	pub(super) fn startup_arguments(&self) -> String {
		let folder = self.desk.as_ref().map(Desk::store_folder).filter(|folder| !single::is_home(folder));
		folder.map_or_else(String::new, |folder| format!("--data {}", crate::autostart::quote(&folder.to_string_lossy())))
	}

	/// 窗口要知道的情况。`aim` 是给谁开的。
	fn situation(&self, aim: Aim) -> Situation {
		let off = self.desk.as_ref().is_some_and(|d| suppressed(&tried(self.trial.as_ref(), None, &d.settings), &d.theme.around));
		let capture = match self.live_state() {
			_ if off => words::glass_system_off(),
			State::Gone => words::glass_still(),
			_ if !self.auto_capture() => words::glass_stopped(),
			State::Playing => text::glass_running(),
			State::Paused => text::glass_paused(),
		};
		Situation {
			folder: self.desk.as_ref().map(|d| d.store_folder().to_owned()).unwrap_or_default(),
			english: text::language() == Language::English,
			live: self.desk.as_ref().is_some_and(|d| d.theme.around.live),
			capture: capture.to_owned(),
			seen: self.strange.clone(),
			arguments: self.startup_arguments(),
			hardware: self.hardware,
			peek_taken: self.peek_taken,
			privacy_taken: self.privacy_taken,
			editing: self.panels.iter().any(|p| p.aim == Aim::Glass(None)),
			sizing: self.panels.iter().any(|p| p.aim == Aim::Icons(None)),
			// 只借用动态壁纸已经开着的取景，打开设置窗口不会自己开始取。
			mirror: self.live_state() != State::Gone && self.may_mirror(),
			hdr: self.aloft.hdr,
			draft: self.trial.as_ref().and_then(Trial::global),
			covered: self.private() || matches!(aim, Aim::Glass(Some(number)) if self.sealed(number)),
			sandbox: self.isolated,
			rebuild: self.index_rebuild,
		}
	}

	/// 打开设置窗口，已经开着就叫到前面来。`page` 是要看哪一页。
	pub(super) fn open_settings(&mut self, page: Option<Page>) {
		if let Some(panel) = self.panels.iter().find(|p| p.aim == Aim::Settings) {
			panel.say(Sent::Open(page));
			return;
		}
		self.open_panel(Aim::Settings, Which::Settings(page.unwrap_or_default()));
	}

	pub(super) fn open_panel(&mut self, aim: Aim, which: Which) {
		let (Some(desk), Some(watcher)) = (&self.desk, &self.watcher) else {
			return;
		};
		self.opened_panels += 1;
		let number = self.opened_panels;
		let (settings, state) = (desk.settings.clone(), self.situation(aim));
		let (to, process) = jobs::converse("--panel", true, watcher.reporter.clone(), move |said| Update::Panel(number, said));
		let _ = to.send(Sent::Start { which, settings: Box::new(settings.clone()), state: state.clone() });
		self.panels.push(Panel { number, aim, to, process, settings, state, told: Bulletin::default(), heard: 0, owing: false, drafting: false });
	}

	/// 自动检查时对最后打开的窗口说一句话。
	pub(super) fn tell_panel(&self, sent: Sent) {
		if let Some(panel) = self.panels.last() {
			panel.say(sent);
		}
	}

	/// 配置或者情况变了，告诉开着的窗口。
	pub(super) fn tend_panels(&mut self) {
		if self.panels.is_empty() {
			return;
		}
		let states: Vec<Situation> = self.panels.iter().map(|p| self.situation(p.aim)).collect();
		let Some(desk) = &self.desk else {
			return;
		};
		let bulletin = self.updates.bulletin();
		for (panel, state) in self.panels.iter_mut().zip(states) {
			if panel.aim == Aim::Settings && panel.told != bulletin {
				panel.told = bulletin.clone();
				panel.say(Sent::Update(Box::new(panel.told.clone())));
			}
			if std::mem::take(&mut panel.owing) || panel.state != state || panel.settings != desk.settings {
				(panel.settings, panel.state) = (desk.settings.clone(), state.clone());
				panel.say(Sent::State { settings: Box::new(desk.settings.clone()), state: state.clone(), heard: panel.heard });
			}
		}
	}

	pub(super) fn panel_said(&mut self, number: u64, said: Option<Said>) -> Result<()> {
		let Some(at) = self.panels.iter().position(|p| p.number == number) else {
			return Ok(());
		};
		match said {
			None => {
				let panel = self.panels.remove(at);
				self.give_back(panel.aim);
				if matches!(panel.aim, Aim::Fresh(..)) {
					return self.next_smart();
				}
			}
			Some(Said::Set(turn, changes)) => {
				(self.panels[at].heard, self.panels[at].owing) = (turn, true);
				self.adopt(&changes);
			}
			Some(Said::Do(deed)) => return self.perform(at, deed),
			Some(Said::Rebuild(rebuild)) => self.index_rebuild = self.index_rebuild.max(rebuild),
			Some(Said::Probed(answer) | Said::Opened(answer)) => {
				if answer.starts_with("失败") {
					log(format_args!("设置窗口：{answer}"));
				}
				self.replies.push(answer);
			}
		}
		Ok(())
	}

	/// 用上窗口改的设置。
	fn adopt(&mut self, changes: &Map<String, Value>) {
		let Some(desk) = &mut self.desk else {
			return;
		};
		let Some(fresh) = panel::apply(&desk.settings, changes) else {
			log(format_args!("设置窗口送来的改动看不懂：{changes:?}"));
			return;
		};
		let old = std::mem::replace(&mut desk.settings, fresh);
		desk.save_soon();
		self.settings_changed(&old);
	}

	/// 配置整个换过以后，各处跟着变。
	pub(super) fn settings_changed(&mut self, old: &AppSettings) {
		let Some(new) = self.desk.as_ref().map(|d| d.settings.clone()) else {
			return;
		};
		if Looks::from(old) != Looks::from(&new) {
			self.renew_looks();
		}
		if old.glass_auto_capture != new.glass_auto_capture {
			self.set_auto_capture(new.glass_auto_capture);
		}
		if old.peek_hotkey != new.peek_hotkey {
			self.apply_peek_hotkey(false);
		}
		if old.privacy_hotkey != new.privacy_hotkey {
			self.apply_privacy_hotkey(false);
		}
		if old.privacy_mode != new.privacy_mode {
			self.privacy_switched(new.privacy_mode);
		}
		if self.veil.on() && !new.double_click_to_hide {
			// 关掉双击隐藏以后就没法用它恢复了，先露出来。
			self.toggle_veil();
		} else if old.double_click_target != new.double_click_target {
			self.set_hide_target(new.double_click_target);
		}
		// 编辑器打开以后，它在改的东西在设置窗口里变了：按取消处理，以后应用时不会把旧的写回来。
		let shared = old.glass_quality != new.glass_quality || old.glass_library != new.glass_library || old.hardware_acceleration && !new.hardware_acceleration;
		let left = old.effect() != new.effect() && new.effect() != BackgroundEffect::LiquidGlass;
		let followers: Vec<usize> = self.screens.iter().flat_map(|s| &s.fences).flat_map(|f| &f.tabs).map(|t| t.number).filter(|&n| left && self.settings_of(n).is_some_and(|own| own.effect().is_none())).collect();
		self.close_glass(|number| shared || number.map_or(old.glass_material != new.glass_material, |n| followers.contains(&n)));
		// 调图标的对话框是从原来的大小开始的，不能再写回来。
		if old.icon_layout() != new.icon_layout() {
			self.close_icons(|number| number.is_none());
		}
		self.restyle();
		if old.desktop_context_menu != new.desktop_context_menu {
			self.apply_explorer_menu();
		}
		if old.show_hidden_files != new.show_hidden_files {
			self.watch_portals();
		}
	}

	/// 做窗口里点的一件事。
	fn perform(&mut self, panel: usize, deed: Deed) -> Result<()> {
		let aim = self.panels[panel].aim;
		match deed {
			Deed::Opacity(value, done) => {
				let Aim::Opacity(number, _) = aim else {
					return Ok(());
				};
				if done {
					// 用户要了，关窗口时不改回去。
					self.panels[panel].aim = Aim::Opacity(number, Some(value));
					self.change_settings(number, false, |own| own.opacity = Some(value));
				} else {
					self.preview_opacity(number, Some(value));
				}
				self.restyle();
				Ok(())
			}
			Deed::Smart(form) => match aim {
				Aim::Fresh(near, at) => self.create_smart(*form, near, at),
				Aim::Smart(number) => {
					self.change_smart(number, *form);
					Ok(())
				}
				_ => Ok(()),
			},
			Deed::NewZone => self.order(Order::NewFence),
			Deed::NewFolderZone => self.order(Order::NewPortal),
			Deed::TidyUp => self.order(Order::Organize),
			Deed::Capture(on) => {
				self.set_auto_capture(on);
				Ok(())
			}
			Deed::Bright(on) => {
				self.set_hdr(on);
				Ok(())
			}
			Deed::EditGlass => {
				self.open_glass(None, true);
				Ok(())
			}
			Deed::EditIcons => {
				self.open_icons(None);
				Ok(())
			}
			Deed::Icons(options, done) => {
				if let Aim::Icons(number) = aim {
					if done { self.apply_icons(number, options) } else { self.try_icons(number, options) }
				}
				Ok(())
			}
			Deed::TryGlass(wanted) => {
				if let Aim::Glass(number) = aim {
					self.try_glass(number, wanted.map(|w| *w));
				}
				Ok(())
			}
			Deed::Recording(on) => {
				self.recording = on;
				self.apply_peek_hotkey(false);
				self.apply_privacy_hotkey(false);
				Ok(())
			}
			Deed::Drafting(on) => {
				self.panels[panel].drafting = on;
				Ok(())
			}
			Deed::Glass(recipe) => {
				if let Aim::Glass(number) = aim {
					self.apply_glass(number, *recipe);
				}
				Ok(())
			}
			Deed::ResetAppearance => {
				self.reset_appearance();
				Ok(())
			}
			Deed::Lock(errand) => {
				self.verify(errand, None);
				Ok(())
			}
			Deed::Passed(fresh) => {
				if let Aim::Lock(errand, number) = aim {
					self.passed(errand, number, fresh);
				}
				Ok(())
			}
			Deed::Activated => {
				if let Some(desk) = &mut self.desk {
					desk.read_supporter(self.isolated);
				}
				Ok(())
			}
			Deed::CheckUpdate => {
				self.check_updates(true);
				Ok(())
			}
			Deed::InstallUpdate => {
				self.install_update();
				Ok(())
			}
			Deed::SkipUpdate => {
				self.skip_update();
				Ok(())
			}
			Deed::CancelUpdate => {
				self.cancel_update();
				Ok(())
			}
			Deed::FindClassic => {
				self.find_classic();
				Ok(())
			}
			Deed::GoBack(agreed) => {
				self.go_back(agreed);
				Ok(())
			}
			Deed::Restore(file) => self.restore(&file),
			Deed::RestoreSwitch(folder) => self.restore_switch(&folder),
			Deed::Restart => {
				self.restart();
				Ok(())
			}
		}
	}

	/// 先改来看看，不存。返回变了没有。
	fn preview_opacity(&mut self, number: usize, value: Option<f64>) -> bool {
		let id = self.settings_of(number).map(|own| own.id.clone());
		if let (Some(id), Some(desk)) = (id, &mut self.desk)
			&& let Some(own) = desk.settings.fences.iter_mut().find(|f| f.id == id)
		{
			return std::mem::replace(&mut own.opacity, value) != value;
		}
		false
	}

	/// 窗口关了，没有用上的改动恢复原样。
	fn give_back(&mut self, aim: Aim) {
		match aim {
			Aim::Settings => {
				// 说明还开着就关了窗口，当作不换。
				self.go_back(false);
				// 录到一半关掉了窗口。
				if std::mem::take(&mut self.recording) {
					self.apply_peek_hotkey(false);
					self.apply_privacy_hotkey(false);
				}
			}
			Aim::Opacity(number, before) if self.preview_opacity(number, before) => {
				self.restyle();
				// 预览的时候别的改动可能已经带着它存过了。
				if let Some(desk) = &mut self.desk {
					desk.save_soon();
				}
			}
			Aim::Glass(number) => self.try_glass(number, None),
			Aim::Icons(_) => self.drop_icons(),
			_ => {}
		}
	}

	/// 用滑块调一个分区的不透明度，已经开着就叫到前面来。
	pub(super) fn pick_opacity(&mut self, number: usize) {
		if let Some(panel) = self.panels.iter().find(|p| matches!(p.aim, Aim::Opacity(n, _) if n == number)) {
			panel.say(Sent::Open(None));
			return;
		}
		if let (Some(own), Some(desk)) = (self.settings_of(number), &self.desk) {
			let (before, start) = (own.opacity, own.opacity.unwrap_or(desk.settings.default_opacity));
			self.open_panel(Aim::Opacity(number, before), Which::Opacity(start));
		}
	}

	/// 关掉开着的不透明度对话框，按取消处理。空的是全部。
	pub(super) fn close_opacity(&mut self, number: Option<usize>) {
		self.close_panels(|aim| matches!(aim, Aim::Opacity(n, _) if number.is_none_or(|number| number == n)));
	}

	/// 这个标签要没了，关掉给它开的对话框。
	pub(super) fn drop_panels(&mut self, number: usize) {
		self.close_panels(|aim| matches!(aim, Aim::Opacity(n, _) | Aim::Smart(n) | Aim::Glass(Some(n)) | Aim::Icons(Some(n)) | Aim::Lock(_, Some(n)) if n == number));
	}

	/// 不等窗口回话就当作它已经关了，以后再说什么都不听。
	pub(super) fn close_panels(&mut self, wanted: impl Fn(Aim) -> bool) {
		let (gone, kept): (Vec<Panel>, Vec<Panel>) = std::mem::take(&mut self.panels).into_iter().partition(|p| wanted(p.aim));
		self.panels = kept;
		for panel in gone {
			panel.say(Sent::Close);
			self.give_back(panel.aim);
		}
	}

	/// 问新的智能分区的条件。`folder` 是先填好的来源，没有就用「下载」。已经在问就叫到前面来。
	pub(super) fn ask_smart(&mut self, near: usize, at: Option<Rect>, folder: Option<&Path>) -> Result<()> {
		if let Some(panel) = self.panels.iter().find(|p| matches!(p.aim, Aim::Fresh(..))) {
			panel.say(Sent::Open(None));
			return Ok(());
		}
		let Some(desk) = &self.desk else {
			return Ok(());
		};
		let (title, folder) = match folder {
			Some(folder) => {
				let folder = folder.to_string_lossy().into_owned();
				(folder_title(&folder), folder)
			}
			None => match known_folder(&FOLDERID_Downloads) {
				Ok(folder) => (words::smart_fence_default_title().to_owned(), folder.to_string_lossy().into_owned()),
				Err(error) => return self.tell(text::new_smart_fence_title(), text::smart_source_unavailable(&error.message())),
			},
		};
		let form = Conditions { title: unique_title(&desk.settings, &title), folder, filter: SmartFilter { modified_within_days: Some(7), ..Default::default() } };
		let desktops = desk.folders.clone();
		self.open_panel(Aim::Fresh(near, at), Which::Smart { form, new: true, desktops });
		Ok(())
	}

	/// 给这些文件夹逐个建智能分区，不是文件夹的最后一起说。
	pub(super) fn smart_folders(&mut self, folders: Vec<PathBuf>) -> Result<()> {
		let (folders, others): (Vec<PathBuf>, Vec<PathBuf>) = folders.into_iter().partition(|f| f.is_dir());
		self.smart_ahead.0.extend(folders);
		self.smart_ahead.1.extend(others);
		if self.panels.iter().any(|p| matches!(p.aim, Aim::Fresh(..))) { Ok(()) } else { self.next_smart() }
	}

	fn next_smart(&mut self) -> Result<()> {
		if let Some(folder) = self.smart_ahead.0.pop_front() {
			return self.ask_smart(0, None, Some(&folder));
		}
		let others = std::mem::take(&mut self.smart_ahead.1);
		if others.is_empty() {
			return Ok(());
		}
		let list: Vec<String> = others.iter().map(|p| p.to_string_lossy().into_owned()).collect();
		self.tell(text::new_smart_fence_title(), words::smart_not_folders(&list.join("\n")))
	}

	fn create_smart(&mut self, form: Conditions, near: usize, at: Option<Rect>) -> Result<()> {
		log(format_args!("新建智能分区「{}」：{}", form.title, form.filter.describe()));
		let number = self.create_fence(FenceSettings { title: form.title, is_portal: true, folder_path: form.folder, smart: Some(form.filter), ..Default::default() }, near, at)?;
		self.locate_fence(number)
	}

	/// 改智能分区的名称、来源和条件，已经在改就叫到前面来。
	pub(super) fn edit_smart(&mut self, number: usize) {
		if let Some(panel) = self.panels.iter().find(|p| p.aim == Aim::Smart(number)) {
			panel.say(Sent::Open(None));
			return;
		}
		let (Some(own), Some(desk)) = (self.settings_of(number), &self.desk) else {
			return;
		};
		if let Some(filter) = own.smart.clone() {
			let form = Conditions { title: own.title.clone(), folder: own.folder_path.clone(), filter };
			let desktops = desk.folders.clone();
			self.open_panel(Aim::Smart(number), Which::Smart { form, new: false, desktops });
		}
	}

	fn change_smart(&mut self, number: usize, form: Conditions) {
		log(format_args!("修改智能分区「{}」：{}", form.title, form.filter.describe()));
		self.change_settings(number, false, |own| (own.title, own.folder_path, own.smart) = (form.title.clone(), form.folder.clone(), Some(form.filter.clone())));
		self.restyle();
		// 条件变了要重新列，有没有天数也可能变了。
		self.smart_at = None;
		if let Some((screen, fence, tab)) = self.find_tab(number) {
			self.watch_again(screen, fence, tab);
		}
	}

	/// 清掉各分区单独设的外观，都用默认的。
	fn reset_appearance(&mut self) {
		self.close_opacity(None);
		self.close_glass(|number| number.is_some());
		self.close_icons(|number| number.is_some());
		let Some(desk) = &mut self.desk else {
			return;
		};
		for own in &mut desk.settings.fences {
			own.set_effect(None);
			(own.color, own.opacity, own.border, own.show_icon_names) = (None, None, None, None);
			own.set_icon_options(IconOptions::default());
		}
		desk.save_soon();
		log("清除了各分区单独设置的外观");
		self.restyle();
	}

	/// 换成这份配置再重启。先备份现在的，备份不了就不换。
	pub(super) fn restore(&mut self, file: &Path) -> Result<()> {
		let settings = match read_exported(file) {
			Ok(settings) => settings,
			Err(error) => return self.tell(words::restore_settings_title(), words::restore_unreadable(&error)),
		};
		let Some(desk) = &mut self.desk else {
			return Ok(());
		};
		if let Err(error) = desk.back_up(BackupReason::Restore) {
			let folder = desk.store_folder().display().to_string();
			return self.tell(words::restore_settings_title(), text::backup_failed_stopped(&text::reason(&error), &folder));
		}
		if let Err(error) = desk.replace(&settings) {
			return self.tell(words::restore_settings_title(), text::reason(&error));
		}
		log(format_args!("恢复配置：{}", file.file_name().unwrap_or_default().display()));
		self.restart();
		Ok(())
	}

	/// 换成换版本前的设置再重启，版本不变。先核对，再备份现在的，有一样不成就不换。
	fn restore_switch(&mut self, folder: &Path) -> Result<()> {
		let content = match switch::Backup::open(folder).ok_or_else(|| swap::backup_damaged("switch.json")).and_then(|backup| backup.load()) {
			Ok(content) => content,
			Err(error) => return self.tell(swap::restore_title(), swap::backup_unreadable(&error)),
		};
		let Some(desk) = &mut self.desk else {
			return Ok(());
		};
		if let Err(error) = desk.back_up(BackupReason::Restore) {
			let folder = desk.store_folder().display().to_string();
			return self.tell(swap::restore_title(), text::backup_failed_stopped(&text::reason(&error), &folder));
		}
		if let Err(error) = desk.restore_switch(&content) {
			return self.tell(swap::restore_title(), swap::backup_unreadable(&text::reason(&error)));
		}
		log(format_args!("恢复换版本前的设置：{}", folder.file_name().unwrap_or_default().display()));
		self.restart();
		Ok(())
	}

	/// 退出，再开一个新的。
	pub(super) fn restart(&mut self) {
		let arguments = self.startup_arguments();
		if self.isolated {
			self.invoked.push((format!("--restart {arguments}"), Vec::new()));
			return;
		}
		let Some(desk) = &self.desk else {
			return;
		};
		let language: &[&str] = match desk.language {
			None => &[],
			Some(Language::Chinese) => &["--lang", "zh"],
			Some(Language::English) => &["--lang", "en"],
		};
		let started = std::env::current_exe().and_then(|exe| std::process::Command::new(exe).arg("--restart").arg("--data").arg(desk.store_folder()).arg("--log").arg(metrics::log_path()).args(language).spawn());
		match started {
			Ok(_) => {
				log("重启");
				crate::trial::stay();
				if let Some(desk) = &mut self.desk {
					desk.send(&crate::desktop::agent::Command::Stay);
				}
				self.quit = true;
			}
			Err(error) => log(format_args!("重启失败：{error}")),
		}
	}
}
