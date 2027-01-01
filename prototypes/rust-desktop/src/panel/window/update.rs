//! 「关于」页的更新和「换回经典版」：检查的按钮和结果、新版本的内容、下载的进度。状态都由主程序告诉。

use super::super::parts::*;
use super::general::mark;
use super::*;
use crate::moment::Moment;
use crate::text::switch as swap;
use crate::update::{RELEASES, Release, Status};

impl Window {
	/// 检查更新的卡片，有新版本时底下再多一张。
	pub(super) fn updates(&self) -> Vec<N> {
		if crate::trial::active() {
			return vec![card(hint(t::update_in_trial()))];
		}
		let view = &self.update;
		let busy = view.busy() || self.back.busy();
		let auto = mark(t::auto_update_label(), t::auto_update_hint(), self.settings.auto_check_updates, |s, on| s.auto_check_updates = on);
		let check = button(t::check_update(), |w: &mut Self| w.deed(Deed::CheckUpdate)).enabled(!busy);
		let mut words = vec![(self.update_status(), None)];
		if view.status == Status::Failed {
			let releases: Act<Self> = Rc::new(|w: &mut Self| _ = w.open(RELEASES));
			words.extend([(" ".to_owned(), None), (t::open_releases_page().to_owned(), Some(releases))]);
		}
		let waiting = progress(None).fixed(64.0).margin(0.0, 0.0, 10.0, 0.0).at(Align::Center).when(view.status == Status::Checking);
		let status = row(vec![waiting, linked(words).fill().at(Align::Center)]).margin(0.0, 10.0, 0.0, 0.0);
		let warning = self.recall.map_or_else(nothing, |recall| caution(recall.words()).margin(0.0, 10.0, 0.0, 0.0));
		let mut cards = vec![card(column(vec![beside(auto, check), warning, status]))];
		cards.extend(view.release.as_ref().map(|release| self.new_version(release)));
		cards
	}

	/// 检查、下载到了哪一步的那一行。
	fn update_status(&self) -> String {
		let view = &self.update;
		let version = view.release.as_ref().map(|r| r.version.to_string()).unwrap_or_default();
		let said = || view.message.clone();
		match view.status {
			Status::Idle => said().unwrap_or_else(|| self.last_check()),
			Status::Checking => t::update_checking().to_owned(),
			Status::UpToDate => t::update_up_to_date(&Version::own().to_string()),
			Status::Available => said().unwrap_or_else(|| t::update_found(&version)),
			Status::Downloading => t::update_downloading(&version),
			Status::Verifying => t::update_verifying().to_owned(),
			Status::Installing => said().unwrap_or_else(|| t::update_starting_installer().to_owned()),
			Status::BackingUp | Status::Failed => said().unwrap_or_default(),
		}
	}

	fn last_check(&self) -> String {
		let last = self.settings.last_update_check.as_deref().and_then(Moment::parse).and_then(Moment::local);
		last.zip(Moment::now().local()).map_or_else(|| t::update_never_checked().to_owned(), |(last, today)| t::update_last_checked(&last, &today))
	}

	fn new_version(&self, release: &Release) -> N {
		let view = &self.update;
		let page = {
			let page = release.page();
			move |w: &mut Self| _ = w.open(&page)
		};
		// 更新内容只有中文，英文界面只给打开网页的按钮。
		let notes = if text::language() == Language::English {
			row(vec![button(t::release_notes_chinese(), page)]).margin(0.0, 10.0, 0.0, 0.0)
		} else {
			match release.notes.as_deref() {
				Some("") => nothing(),
				// 滚动条落在卡片右边的留白里，不压着字。换了版本从头显示。
				Some(notes) => scroll(passage(notes).padding(0.0, 0.0, 16.0, 0.0)).margin(0.0, 10.0, -16.0, 0.0).at_most(f32::INFINITY, 260.0).keyed(u64::from(release.version.0) << 40 | u64::from(release.version.1) << 20 | u64::from(release.version.2)),
				None => linked(vec![(t::update_notes_missing_prefix().to_owned(), None), (t::view_on_releases_page().to_owned(), Some(Rc::new(page) as Act<Self>))]).margin(0.0, 10.0, 0.0, 0.0),
			}
		};
		let act = |deed: Deed| move |w: &mut Self| w.deed(deed.clone());
		let below = if matches!(view.status, Status::Available | Status::Failed) {
			let go = accent_button(t::install_update(), act(Deed::InstallUpdate)).at_least(96.0, 0.0).enabled(!self.back.busy());
			let skip = button(t::skip_update(), act(Deed::SkipUpdate)).at_least(96.0, 0.0).margin(8.0, 0.0, 0.0, 0.0);
			column(vec![hint(t::update_install_hint()), row(vec![go, skip]).margin(0.0, 8.0, 0.0, 0.0)])
		} else {
			let total = release.seal.as_ref().map_or(0, |seal| seal.size) as f64 / 1_048_576.0;
			// 核对和启动安装只要一会儿，进度条停在满格。
			let (words, done) = match view.status {
				Status::Downloading => (format!("{:.1} / {total:.1} MB", total * view.progress), view.progress),
				Status::Verifying => (t::update_downloaded().to_owned(), 1.0),
				_ => (String::new(), 1.0),
			};
			let bar = column(vec![hint(words), progress(Some(done as f32)).margin(0.0, 6.0, 0.0, 0.0)]).fill().at(Align::Center);
			let cancel = button(text::cancel(), act(Deed::CancelUpdate)).at_least(96.0, 0.0).margin(12.0, 0.0, 0.0, 0.0).at(Align::Center);
			row(vec![bar, cancel.when(view.status == Status::Downloading)])
		};
		let title = text(t::update_version_title(&release.version.to_string(), &Version::own().to_string())).size(16.0).bold();
		card(column(vec![title, notes, below.margin(0.0, 12.0, 0.0, 0.0)]))
	}

	/// 「换回经典版」的卡片，找、下载和换的过程都在这里显示。试用时没有安装，不给。
	pub(super) fn switch(&self) -> Option<N> {
		if crate::trial::active() {
			return None;
		}
		let view = &self.back;
		let go = button(swap::button(), |w: &mut Self| w.deed(Deed::FindClassic)).at_least(96.0, 0.0).enabled(!view.busy() && !self.update.busy());
		let status = self.switch_status();
		let bar = match view.status {
			Status::Downloading => Some(progress(Some(view.progress as f32))),
			Status::Checking | Status::Verifying | Status::BackingUp | Status::Installing => Some(progress(None)),
			Status::Idle | Status::UpToDate | Status::Available | Status::Failed => None,
		};
		let cancel = button(text::cancel(), |w: &mut Self| w.deed(Deed::CancelUpdate)).named(format!("{} · {}", text::cancel(), swap::label()));
		let cancel = cancel.at_least(96.0, 0.0).margin(12.0, 0.0, 0.0, 0.0).at(Align::Center).when(matches!(view.status, Status::Checking | Status::Downloading));
		let below = status.map_or_else(nothing, |status| {
			let words = column(vec![text(status).size(12.0), bar.map_or_else(nothing, |bar| bar.margin(0.0, 6.0, 0.0, 0.0))]).fill().at(Align::Center);
			row(vec![words, cancel]).margin(0.0, 10.0, 0.0, 0.0)
		});
		Some(card(column(vec![beside(words(swap::label(), swap::hint()), go), below])))
	}

	fn switch_status(&self) -> Option<String> {
		let view = &self.back;
		let version = view.release.as_ref().map(|r| r.version).unwrap_or_default();
		match view.status {
			Status::Idle | Status::UpToDate | Status::Available | Status::Failed => view.message.clone(),
			Status::Checking => Some(swap::checking().to_owned()),
			Status::Downloading => Some(swap::downloading(version)),
			Status::Verifying => Some(swap::verifying().to_owned()),
			Status::BackingUp => Some(swap::backing_up().to_owned()),
			Status::Installing => view.message.clone().or_else(|| Some(t::update_starting_installer().to_owned())),
		}
	}

	/// 找到了可以换的经典版，说明会发生什么，用户同意才继续。
	pub(super) fn explain_switch(&mut self) {
		let Some(release) = self.back.release.clone() else {
			return;
		};
		// 备好的没有清单，也不是从镜像来的。下载过的同样不用再下。
		let ready = self.store.as_ref().is_some_and(|store| crate::single::switch_folder(store.folder()).join(release.version.installer()).exists());
		let words = swap::consent(release.megabytes().as_deref(), ready, Version::own());
		self.ask(swap::consent_title(release.version), words, &[if ready { swap::start_ready() } else { swap::start() }, text::cancel()], |w, button| w.deed(Deed::GoBack(button == 0)));
	}

	/// 进度条正来回走。
	pub(super) fn checking_updates(&self) -> bool {
		let moving = matches!(self.back.status, Status::Checking | Status::Verifying | Status::BackingUp | Status::Installing);
		self.page == Page::About && (self.update.status == Status::Checking || moving)
	}
}
