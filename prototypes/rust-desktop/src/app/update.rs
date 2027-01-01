//! 自动更新和「换回经典版」的状态：什么时候检查、点了按钮做什么、要不要弹通知。联网、核对和启动安装程序在 [`crate::update`] 的子进程里。
//!
//! 状态随主程序一直留着，关掉设置窗口下载照常进行。更新的规则与 WPF 版 `Services/Updater.cs` 一致，换版本的与 `Services/EditionSwitch.cs` 对称：
//! 安装程序让本程序退出之前，任何一步没成都留在 Rust 版，一切照常。

use std::sync::mpsc::Sender;

use super::*;
use crate::edition::Version;
use crate::moment::Moment;
use crate::settings::switch::Backup;
use crate::text::Language;
use crate::text::settings::{self as words, Page};
use crate::text::switch as swap;
use crate::update::{Bulletin, DECLINED, Errand, Latest, Order, Recall, Rehearsal, Release, Said, Sent, Status, Trouble, Verdict, View, verdict};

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
	/// 找能换回去的经典版。
	FindClassic,
	/// 下载经典版，换过去。
	GoBack,
}

impl Kind {
	/// 是在换版本，状态记在另一份里。
	fn switches(self) -> bool {
		matches!(self, Self::FindClassic | Self::GoBack)
	}
}

/// 正在跑的子进程，同时只有一个。
struct Job {
	number: u64,
	kind: Kind,
	to: Sender<Sent>,
}

#[derive(Default)]
pub(super) struct Updates {
	pub(super) view: View,
	/// 换回经典版到了哪一步。
	pub(super) back: View,
	/// 最近一次检查时，正在运行的这一版被召回了。
	pub(super) recall: Option<Recall>,
	/// 显示着的新版本是用户自己检查到的。后台检查到的，点「立即更新」时先重新查一次。
	manual: bool,
	job: Option<Job>,
	/// 一共开过几个子进程。
	pub(super) jobs: u64,
	/// 后台检查还没完时用户点了检查，等它结束再查一次。
	queued: bool,
	/// 用户点了「立即更新」，正在重新核对的那一版。
	confirming: Option<Version>,
	/// 换版本前刚写的备份，没有换成就删掉，它和现在的设置一样。
	backup: Option<Backup>,
	/// 最新的经典版没能下载，可是备好了另一份，下次先用它。
	spare: bool,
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

/// 没有取到 Rust 版的清单时的说法。
fn explain(trouble: Trouble) -> String {
	match trouble {
		Trouble::Refused => words::update_manifest_refused().to_owned(),
		Trouble::Missing | Trouble::Old(_) => words::update_manifest_missing().to_owned(),
		Trouble::Failed(reason) => words::update_check_failed(&reason),
	}
}

impl Updates {
	/// 设置窗口要显示的。
	pub(super) fn bulletin(&self) -> Bulletin {
		Bulletin { update: self.view.clone(), back: self.back.clone(), recall: self.recall }
	}
}

impl App {
	/// 安装好的程序用默认位置的数据时，过一会儿自动检查。
	pub(super) fn start_updates(&mut self) {
		let home = single::home();
		if self.desk.as_ref().is_some_and(|d| home.as_deref() == Some(d.store_folder())) && !self.isolated {
			self.updates.due = Some(now() + FIRST);
		}
	}

	/// 更新用的安装包下载到哪里。原型不用正式版的文件夹，免得动到它正在下载的。
	pub(super) fn update_folder(&self) -> PathBuf {
		match (&self.updates.rehearsal, &self.desk) {
			(Some(_), Some(desk)) => desk.store_folder().join("更新"),
			_ => std::env::temp_dir().join(if single::installed() { "MyDesktop-Update" } else { "PartitaRust-Update" }),
		}
	}

	/// 换版本用的安装包放在哪里，见 [`single::switch_folder`]。
	pub(super) fn switch_folder(&self) -> PathBuf {
		self.desk.as_ref().map(|desk| single::switch_folder(desk.store_folder())).unwrap_or_default()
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

	/// 检查新版本。用户点的会显示过程，连着点合并成一次；后台的只在有新版本时弹通知。正在下载、安装和换版本时都不检查。
	pub(super) fn check_updates(&mut self, manual: bool) {
		if self.updates.view.installing() || self.updates.back.busy() {
			return;
		}
		let running = self.updates.job.as_ref().map(|job| job.kind);
		if !manual {
			if running.is_none() {
				self.start_update(Kind::Auto, Errand::Check);
			}
			return;
		}
		if running == Some(Kind::Manual) || self.updates.queued {
			return;
		}
		if !self.may_install() {
			// 查到了也装不上，说有新版本反而让人以为能更新。
			self.updates.view = View { message: Some(words::update_not_installed().to_owned()), ..Default::default() };
			return;
		}
		self.updates.view = View { status: Status::Checking, ..Default::default() };
		if running.is_some() {
			self.updates.queued = true;
		} else {
			self.start_update(Kind::Manual, Errand::Check);
		}
	}

	/// 没有安装过的，安装程序不知道要换掉哪一份。
	fn may_install(&self) -> bool {
		self.updates.rehearsal.is_some() || single::installed()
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
		// 安装时系统的管理员确认要弹在前面。
		let (to, _) = jobs::converse("--update", matches!(kind, Kind::Install | Kind::GoBack), watcher.reporter.clone(), move |said| Update::Updating(number, said));
		let folder = if kind.switches() { self.switch_folder() } else { self.update_folder() };
		let order = Order { errand, english: text::language() == Language::English, folder, rehearsal: self.updates.rehearsal.clone() };
		let _ = to.send(Sent::Start(Box::new(order)));
		self.updates.job = Some(Job { number, kind, to });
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
			Kind::FindClassic | Kind::GoBack => self.fail_switch(swap::failed(reason)),
		}
	}

	/// 设置窗口关着时另外弹一条通知，点开进「关于」页看原因、重试。
	fn tell_failure(&mut self, title: &str, reason: &str) {
		if !self.panels.iter().any(|p| p.aim == panels::Aim::Settings) {
			let body = words::update_failed_body(reason);
			self.notify(
				title,
				body,
				Some(Box::new(|app| {
					app.open_settings(Some(Page::About));
					Ok(())
				})),
			);
		}
	}

	fn fail_update(&mut self, reason: String, release: Option<Release>) {
		log(format_args!("更新没有成功：{reason}"));
		self.updates.confirming = None;
		self.tell_failure(words::update_failed_title(), &reason);
		self.updates.view = View { status: Status::Failed, release, message: Some(reason), ..Default::default() };
	}

	/// 没有换成，刚写的备份不留。
	fn fail_switch(&mut self, reason: String) {
		log(format_args!("换回经典版没有成功，留在 Rust 版：{reason}"));
		self.drop_switch_backup();
		self.tell_failure(swap::label(), &reason);
		self.updates.back = View { status: Status::Failed, message: Some(reason), ..Default::default() };
	}

	/// 没有换，也不是出错，附带一句话。
	fn stay(&mut self, words: &str) {
		self.drop_switch_backup();
		self.updates.back = View { message: Some(words.to_owned()), ..Default::default() };
	}

	fn drop_switch_backup(&mut self) {
		if let Some(backup) = self.updates.backup.take() {
			backup.delete();
		}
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
		let view = if kind.switches() { &mut self.updates.back } else { &mut self.updates.view };
		match said {
			Some(Said::Stage(status)) => {
				view.message = (status == Status::Installing).then(|| words::update_confirm_installer().to_owned());
				(view.status, view.progress) = (status, 0.0);
				return;
			}
			Some(Said::Progress(done)) => {
				view.progress = done;
				return;
			}
			Some(Said::Ready) => return self.back_up_and_switch(),
			Some(Said::Started) => {
				log(format_args!("开始安装 {}", view.release.as_ref().map(Release::tag).unwrap_or_default()));
				view.message = Some(if kind.switches() { swap::installing() } else { words::update_installer_started() }.to_owned());
				return;
			}
			_ => self.updates.job = None,
		}
		if kind.switches() { self.switch_said(said) } else { self.update_ended(kind, said) }
		if std::mem::take(&mut self.updates.queued) {
			self.start_update(Kind::Manual, Errand::Check);
		}
	}

	/// 检查或者更新有了结果。
	fn update_ended(&mut self, kind: Kind, said: Option<Said>) {
		let version = self.updates.view.release.as_ref().map(|r| r.version.to_string()).unwrap_or_default();
		// 退回可以再点「立即更新」的样子，不用再核对一次是不是最新。
		let again = |app: &mut Self, words: &str| {
			app.updates.manual = true;
			(app.updates.view.status, app.updates.view.message, app.updates.view.progress) = (Status::Available, Some(words.to_owned()), 0.0);
		};
		match said {
			Some(Said::Latest(latest)) => self.update_found(kind, latest),
			Some(Said::Trouble(trouble)) => {
				let reason = explain(trouble);
				if kind == Kind::Manual { self.fail_update(reason, None) } else { self.update_failed(kind, &reason) }
			}
			Some(Said::Broken { reason, .. }) => self.update_failed(kind, &reason),
			Some(Said::Refused) => {
				let release = self.updates.view.release.take();
				self.fail_update(words::update_signature_failed().to_owned(), release);
			}
			Some(Said::Canceled) => {
				log(format_args!("取消下载更新 {version}"));
				again(self, words::update_download_canceled());
			}
			Some(Said::Ended(DECLINED)) => {
				log(format_args!("在管理员确认里取消了安装更新 {version}"));
				again(self, words::update_install_canceled());
			}
			Some(Said::Ended(code)) => {
				let release = self.updates.view.release.take();
				self.fail_update(swap::installer_exited(code), release);
			}
			Some(Said::Stuck(reason)) => {
				let release = self.updates.view.release.take();
				self.fail_update(words::update_installer_failed(&reason), release);
			}
			None | Some(Said::Classic(_) | Said::Stage(_) | Said::Progress(_) | Said::Ready | Said::Started) => self.update_failed(kind, words::update_interrupted()),
		}
	}

	fn update_found(&mut self, kind: Kind, Latest { release, recalled, paused }: Latest) {
		let own = Version::own();
		let Some(desk) = &mut self.desk else {
			return;
		};
		desk.settings.last_update_check = Moment::now().stamp();
		desk.save_soon();
		let skipped = desk.settings.skipped_rust_version.clone();
		// 有问题的新版本不提供。
		let (version, newer) = (release.version, Some(release).filter(|r| r.version > own && !paused));
		let recall = recalled.then(|| Recall { fixed: newer.as_ref().map(|r| r.version) });
		if recall.is_some() {
			log(format_args!("正在运行的 {own} 已经召回，{}", if newer.is_some() { format!("可以更新到 {version}") } else { "还没有修好的版本".to_owned() }));
		}
		self.updates.recall = recall;
		if kind == Kind::Manual {
			let Some(release) = newer else {
				log(format_args!("手动检查更新：没有比 {own} 新的版本，清单上是 {version}{}", if paused { "，已经召回" } else { "" }));
				self.updates.confirming = None;
				self.updates.view = if recalled {
					View::default()
				} else if paused && version > own {
					View { message: Some(swap::newest_paused(version, own)), ..Default::default() }
				} else {
					View { status: Status::UpToDate, ..Default::default() }
				};
				return;
			};
			// 自己点的，跳过过的版本也照样显示。
			log(format_args!("手动检查更新：发现新版本 {version}"));
			let wanted = self.updates.confirming.take() == Some(version);
			self.updates.manual = true;
			self.updates.view = View { status: Status::Available, release: Some(release), ..Default::default() };
			if wanted {
				self.install_update();
			}
			return;
		}
		// 召回的提示不管跳没跳过都要说。
		let newer = newer.filter(|r| recalled || skipped != Some(r.version.to_string()));
		if newer.is_none() && recall.is_none() {
			return;
		}
		// 用户正看着手动检查的结果，或者正等着手动检查时，不拿后台的盖掉。
		if matches!(self.updates.view.status, Status::Idle | Status::UpToDate | Status::Failed) {
			self.updates.manual = false;
			self.updates.view = View { status: if newer.is_some() { Status::Available } else { Status::Idle }, release: newer, ..Default::default() };
		}
		// 点通知时重新检查一次：可能隔了很久才点，这期间也许又发了新版本。
		let clicked: global::Clicked = Box::new(|app| {
			app.show_updates();
			Ok(())
		});
		if let Some(recall) = recall {
			self.notify(swap::recalled_title(), words::update_failed_body(&recall.words()), Some(clicked));
		} else {
			log(format_args!("自动检查更新：发现新版本 {version}"));
			self.notify(&words::update_notification_title(&version.to_string()), words::update_notification_body(&own.to_string()), Some(clicked));
		}
	}

	/// 「立即更新」。
	pub(super) fn install_update(&mut self) {
		let view = &self.updates.view;
		let Some(release) = view.release.clone().filter(|_| matches!(view.status, Status::Available | Status::Failed) && !self.updates.back.busy()) else {
			return;
		};
		if !self.may_install() {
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
		let Some(version) = view.release.as_ref().filter(|_| matches!(view.status, Status::Available | Status::Failed)).map(|r| r.version.to_string()) else {
			return;
		};
		log(format_args!("跳过版本 {version}"));
		self.updates.view = View { message: Some(words::update_skipped(&version)), ..Default::default() };
		if let Some(desk) = &mut self.desk {
			desk.settings.skipped_rust_version = Some(version);
			desk.save_soon();
		}
	}

	/// 「取消」：只有点它才停止下载。找经典版的时候还没有问过用户，直接不找了。
	pub(super) fn cancel_update(&mut self) {
		match self.updates.job.as_ref().map(|job| (job.kind, &job.to)) {
			Some((Kind::Install | Kind::GoBack, to)) => _ = to.send(Sent::Cancel),
			Some((Kind::FindClassic, _)) => {
				self.updates.job = None;
				self.stay(swap::canceled());
			}
			_ => {}
		}
	}

	/// 检查用：不管正在做的，扮演安装程序的子进程跟着结束。
	pub(super) fn forget_update(&mut self) {
		self.updates.job = None;
	}

	/// 托盘里的「换回经典版…」：打开「关于」页，接着找。
	pub(super) fn show_switch(&mut self) {
		self.open_settings(Some(Page::About));
		self.find_classic();
	}

	/// 「换回经典版…」：先看能换成哪一版，再向用户说明。
	pub(super) fn find_classic(&mut self) {
		if self.updates.back.busy() || self.updates.view.busy() {
			return;
		}
		if !self.may_install() {
			return self.stay(if crate::trial::active() { swap::in_trial() } else { swap::not_installed() });
		}
		// 后台的自动检查让一让，它的结果不要了。
		self.updates.job = None;
		self.updates.back = View { status: Status::Checking, ..Default::default() };
		self.start_update(Kind::FindClassic, Errand::FindClassic { spare: self.updates.spare });
	}

	/// 用户看过说明，答应了或者没有答应。
	pub(super) fn go_back(&mut self, agreed: bool) {
		let back = &self.updates.back;
		let Some(release) = back.release.clone().filter(|_| back.status == Status::Available) else {
			return;
		};
		if !agreed {
			self.updates.back = View::default();
			return;
		}
		if self.updates.view.busy() {
			return;
		}
		log(format_args!("用户同意换回经典版 {}", release.version));
		self.updates.job = None;
		self.updates.back = View { status: Status::Downloading, release: Some(release.clone()), ..Default::default() };
		self.start_update(Kind::GoBack, Errand::Install(release));
	}

	/// 安装包核对好了：整套备份，好了才让子进程启动安装程序。备份不了就不换，子进程在通道断开以后自己结束。
	fn back_up_and_switch(&mut self) {
		let Some(version) = self.updates.back.release.as_ref().map(|r| r.version) else {
			return;
		};
		(self.updates.back.status, self.updates.back.message) = (Status::BackingUp, None);
		let Some(desk) = &mut self.desk else {
			return;
		};
		match desk.back_up_switch(version) {
			Ok(backup) => {
				self.updates.backup = Some(backup);
				if let Some(job) = &self.updates.job {
					let _ = job.to.send(Sent::Go);
				}
			}
			Err(error) => {
				self.updates.job = None;
				self.fail_switch(swap::failed(&swap::backup_failed(&text::reason(&error))));
			}
		}
	}

	/// 找经典版或者换过去有了结果。
	fn switch_said(&mut self, said: Option<Said>) {
		if said.is_none() && self.updates.back.status == Status::Installing {
			// 不知道安装程序后来怎样，备份留着。
			self.updates.backup = None;
		}
		match verdict(said) {
			Verdict::Found(release) => {
				log(format_args!("可以换回经典版 {}", release.version));
				self.updates.back = View { status: Status::Available, release: Some(release), ..Default::default() };
			}
			Verdict::Stay(words) => {
				log(format_args!("没有换回经典版：{words}"));
				self.stay(&words);
			}
			Verdict::Failed { reason, spare } => {
				self.updates.spare = spare;
				self.fail_switch(reason);
			}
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
