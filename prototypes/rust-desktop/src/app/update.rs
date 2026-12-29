//! 自动更新的状态：什么时候检查、点了按钮做什么、要不要弹通知。联网和验签在 [`crate::update`] 的子进程里。
//!
//! 状态随主程序一直留着，关掉设置窗口下载照常进行。规则与 WPF 版 `Services/Updater.cs` 一致。

use std::sync::mpsc::Sender;

use super::*;
use crate::moment::Moment;
use crate::text::Language;
use crate::text::settings::{self as words, Page};
use crate::update::{Errand, Order, Rehearsal, Release, Said, Sent, Status, Version, View};

/// 启动以后过多久第一次检查，之后隔多久看一次，秒。
const FIRST: f64 = 60.0;
const EVERY: f64 = 3600.0;

/// 自动检查隔多久一次，秒。
const DAILY: i64 = 24 * 3600;

#[derive(Clone, Copy, Debug, PartialEq)]
enum Kind {
	Auto,
	Manual,
	Install,
}

/// 正在跑的子进程。
struct Job {
	number: u64,
	kind: Kind,
	to: Sender<Sent>,
}

#[derive(Default)]
pub(super) struct Updates {
	pub(super) view: View,
	/// 显示着的新版本是用户自己检查到的。后台检查到的，点「立即更新」时先重新查一次。
	manual: bool,
	job: Option<Job>,
	/// 一共开过几个子进程。
	pub(super) jobs: u64,
	/// 后台检查还没完时用户点了检查，等它结束再查一次。
	queued: bool,
	/// 用户点了「立即更新」，正在重新核对的那一版。
	confirming: Option<Version>,
	/// 下次看要不要检查的时刻，空的是不自动检查。
	pub(super) due: Option<f64>,
	/// 已经过了第一次检查。
	started: bool,
	/// 自动检查用：从替身服务器取。
	pub(super) rehearsal: Option<Rehearsal>,
}

/// 离上次检查满了一天。看不懂上次的时间也算。
fn overdue(last: Option<&str>, now: Moment) -> bool {
	last.and_then(Moment::parse).is_none_or(|last| now.since(last) >= DAILY)
}

impl App {
	/// 安装好的程序用默认位置的数据时，过一会儿自动检查。
	pub(super) fn start_updates(&mut self) {
		let home = single::home();
		if self.desk.as_ref().is_some_and(|d| home.as_deref() == Some(d.store_folder())) && !self.isolated {
			self.updates.due = Some(now() + FIRST);
		}
	}

	/// 安装包下载到哪里。原型不用正式版的文件夹，免得动到它正在下载的。
	pub(super) fn update_folder(&self) -> PathBuf {
		match (&self.updates.rehearsal, &self.desk) {
			(Some(_), Some(desk)) => desk.store_folder().join("更新"),
			_ => std::env::temp_dir().join(if single::installed() { "MyDesktop-Update" } else { "PartitaRust-Update" }),
		}
	}

	fn installing(&self) -> bool {
		matches!(self.updates.view.status, Status::Downloading | Status::Verifying | Status::Installing)
	}

	/// 到点就检查。返回下次看的时刻。
	pub(super) fn tend_updates(&mut self) -> Option<f64> {
		let due = self.updates.due?;
		if now() < due {
			return Some(due);
		}
		let first = !std::mem::replace(&mut self.updates.started, true);
		self.updates.due = Some(now() + EVERY);
		if first && self.updates.job.is_none() {
			// 装完更新以后，下载的安装包就没用了。安装程序还没退出时删不掉，下次启动再删。
			let folder = self.update_folder();
			std::thread::spawn(move || {
				if folder.is_dir()
					&& let Err(error) = std::fs::remove_dir_all(&folder)
				{
					log(format_args!("清理下载的安装包失败，下次启动再试：{error}"));
				}
			});
		}
		let settings = self.desk.as_ref().map(|d| &d.settings)?;
		if settings.auto_check_updates && (first || overdue(settings.last_update_check.as_deref(), Moment::now())) {
			self.check_updates(false);
		}
		self.updates.due
	}

	/// 检查新版本。用户点的会显示过程，连着点合并成一次；后台的只在有新版本时弹通知。正在下载和安装时都不检查。
	pub(super) fn check_updates(&mut self, manual: bool) {
		if self.installing() {
			return;
		}
		let running = self.updates.job.as_ref().map(|job| job.kind);
		if !manual {
			if running.is_none() {
				self.start_update(Kind::Auto, Errand::Check { manual });
			}
			return;
		}
		if running == Some(Kind::Manual) || self.updates.queued {
			return;
		}
		if self.updates.rehearsal.is_none() && !single::installed() {
			// 查到了也装不上，说有新版本反而让人以为能更新。
			self.updates.view = View { message: Some(words::update_not_installed().to_owned()), ..Default::default() };
			return;
		}
		self.updates.view = View { status: Status::Checking, ..Default::default() };
		if running.is_some() {
			self.updates.queued = true;
		} else {
			self.start_update(Kind::Manual, Errand::Check { manual });
		}
	}

	fn start_update(&mut self, kind: Kind, errand: Errand) {
		if self.isolated && self.updates.rehearsal.is_none() {
			// 自动检查绝不联网。
			self.invoked.push((format!("update {kind:?}"), Vec::new()));
			return;
		}
		let Some(watcher) = &self.watcher else {
			return;
		};
		self.updates.jobs += 1;
		let number = self.updates.jobs;
		match jobs::converse("--update", watcher.reporter.clone(), move |said| Update::Updating(number, said)) {
			Ok((to, process)) => {
				if kind == Kind::Install {
					// 系统的管理员确认要弹在前面。
					let _ = unsafe { AllowSetForegroundWindow(process) };
				}
				let order = Order { errand, english: text::language() == Language::English, folder: self.update_folder(), rehearsal: self.updates.rehearsal.clone() };
				let _ = to.send(Sent::Start(Box::new(order)));
				self.updates.job = Some(Job { number, kind, to });
			}
			Err(error) => {
				log(format_args!("启动更新进程失败：{error}"));
				self.update_failed(kind, &text::reason(&error));
			}
		}
	}

	/// 子进程没能做成，说法按在做什么来定。
	fn update_failed(&mut self, kind: Kind, reason: &str) {
		match kind {
			Kind::Auto => log(format_args!("自动检查更新失败：{reason}")),
			Kind::Manual => self.fail_update(words::update_check_failed(reason), None),
			Kind::Install => {
				let release = self.updates.view.release.take();
				self.fail_update(words::update_download_failed(reason), release);
			}
		}
	}

	/// 设置窗口关着时另外弹一条通知，点开进「关于」页看原因、重试。
	fn fail_update(&mut self, reason: String, release: Option<Release>) {
		log(format_args!("更新没有成功：{reason}"));
		self.updates.confirming = None;
		if !self.panels.iter().any(|p| p.aim == panels::Aim::Settings) {
			let body = words::update_failed_body(&reason);
			self.notify(
				words::update_failed_title(),
				body,
				Some(Box::new(|app| {
					app.open_settings(Some(Page::About));
					Ok(())
				})),
			);
		}
		self.updates.view = View { status: Status::Failed, release, message: Some(reason), ..Default::default() };
	}

	/// 打开「关于」页，再检查一次。托盘和新版本的通知都是它。
	pub(super) fn show_updates(&mut self) {
		self.open_settings(Some(Page::About));
		self.check_updates(true);
	}

	/// 子进程说的话，空的是它结束了。
	pub(super) fn update_said(&mut self, number: u64, said: Option<Said>) {
		let Some(kind) = self.updates.job.as_ref().filter(|job| job.number == number).map(|job| job.kind) else {
			return;
		};
		match said {
			Some(Said::Stage(status)) => {
				self.updates.view.message = (status == Status::Installing).then(|| words::update_confirm_installer().to_owned());
				(self.updates.view.status, self.updates.view.progress) = (status, 0.0);
				return;
			}
			Some(Said::Progress(done)) => {
				self.updates.view.progress = done;
				return;
			}
			_ => self.updates.job = None,
		}
		let version = self.updates.view.release.as_ref().map(|r| r.tag.clone()).unwrap_or_default();
		// 退回可以再点「立即更新」的样子，不用再核对一次是不是最新。
		let again = |app: &mut Self, words: &str| {
			app.updates.manual = true;
			(app.updates.view.status, app.updates.view.message, app.updates.view.progress) = (Status::Available, Some(words.to_owned()), 0.0);
		};
		match said {
			Some(Said::Found(release)) => self.update_found(kind, release),
			Some(Said::Trouble(reason) | Said::Broken(reason)) => self.update_failed(kind, &reason),
			Some(Said::Refused) => {
				let release = self.updates.view.release.take();
				self.fail_update(words::update_signature_failed().to_owned(), release);
			}
			Some(Said::Canceled) => {
				log(format_args!("取消下载更新 {version}"));
				again(self, words::update_download_canceled());
			}
			Some(Said::Started) => {
				log(format_args!("开始安装更新 {version}"));
				self.updates.view.message = Some(words::update_installer_started().to_owned());
			}
			Some(Said::Declined) => {
				log(format_args!("在管理员确认里取消了安装更新 {version}"));
				again(self, words::update_install_canceled());
			}
			Some(Said::Stuck(reason)) => {
				let release = self.updates.view.release.take();
				self.fail_update(words::update_installer_failed(&reason), release);
			}
			None => self.update_failed(kind, words::update_interrupted()),
			Some(Said::Stage(_) | Said::Progress(_)) => {}
		}
		if std::mem::take(&mut self.updates.queued) {
			self.start_update(Kind::Manual, Errand::Check { manual: true });
		}
	}

	fn update_found(&mut self, kind: Kind, release: Option<Release>) {
		let own = Version::own();
		let Some(desk) = &mut self.desk else {
			return;
		};
		desk.settings.last_update_check = Moment::now().stamp();
		desk.save_soon();
		let skipped = desk.settings.skipped_version.clone();
		let newer = release.filter(|r| r.version > own);
		if kind == Kind::Manual {
			let Some(release) = newer else {
				log(format_args!("手动检查更新：已是最新版本 {own}"));
				self.updates.confirming = None;
				self.updates.view = View { status: Status::UpToDate, ..Default::default() };
				return;
			};
			// 自己点的，跳过过的版本也照样显示。
			log(format_args!("手动检查更新：发现新版本 {}", release.tag));
			let wanted = self.updates.confirming.take() == Some(release.version);
			self.updates.manual = true;
			self.updates.view = View { status: Status::Available, release: Some(release), ..Default::default() };
			if wanted {
				self.install_update();
			}
			return;
		}
		let Some(release) = newer.filter(|r| !skipped.is_some_and(|tag| tag.eq_ignore_ascii_case(&r.tag))) else {
			return;
		};
		log(format_args!("自动检查更新：发现新版本 {}", release.tag));
		let version = release.version.to_string();
		// 用户正看着手动检查的结果，或者正等着手动检查时，不拿后台的盖掉。
		if matches!(self.updates.view.status, Status::Idle | Status::UpToDate | Status::Failed) {
			self.updates.manual = false;
			self.updates.view = View { status: Status::Available, release: Some(release), ..Default::default() };
		}
		// 点通知时重新检查一次：可能隔了很久才点，这期间也许又发了新版本。
		let clicked: global::Clicked = Box::new(|app| {
			app.show_updates();
			Ok(())
		});
		self.notify(&words::update_notification_title(&version), words::update_notification_body(&own.to_string()), Some(clicked));
	}

	/// 「立即更新」。
	pub(super) fn install_update(&mut self) {
		let view = &self.updates.view;
		let Some(release) = view.release.clone().filter(|_| matches!(view.status, Status::Available | Status::Failed)) else {
			return;
		};
		if self.updates.rehearsal.is_none() && !single::installed() {
			return self.fail_update(words::update_not_installed().to_owned(), Some(release));
		}
		if !self.updates.manual {
			// 后台检查到的先重新查，还是这一版才下载；又有更新的就换成它，等用户再点一次。
			self.check_updates(true);
			self.updates.confirming = Some(release.version);
			return;
		}
		self.updates.view = View { status: Status::Downloading, release: Some(release.clone()), ..Default::default() };
		self.start_update(Kind::Install, Errand::Install(release));
	}

	/// 「跳过此版本」：自动检查不再提示这一版。
	pub(super) fn skip_update(&mut self) {
		let view = &self.updates.view;
		let Some(tag) = view.release.as_ref().filter(|_| matches!(view.status, Status::Available | Status::Failed)).map(|r| r.tag.clone()) else {
			return;
		};
		log(format_args!("跳过版本 {tag}"));
		self.updates.view = View { message: Some(words::update_skipped(&tag)), ..Default::default() };
		if let Some(desk) = &mut self.desk {
			desk.settings.skipped_version = Some(tag);
			desk.save_soon();
		}
	}

	/// 「取消」：只有点它才停止下载。
	pub(super) fn cancel_update(&mut self) {
		if let Some(job) = self.updates.job.as_ref().filter(|job| job.kind == Kind::Install) {
			let _ = job.to.send(Sent::Cancel);
		}
	}
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn checks_once_a_day() {
		let now = Moment::parse("2026-12-29T08:00:00+08:00").unwrap();
		assert!(overdue(None, now));
		assert!(overdue(Some("看不懂"), now));
		assert!(overdue(Some("2026-12-28T08:00:00+08:00"), now));
		assert!(!overdue(Some("2026-12-28T08:00:01+08:00"), now));
		// 时钟往回拨过，等它追上来。
		assert!(!overdue(Some("2026-12-30T08:00:00+08:00"), now));
	}
}
