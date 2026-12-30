//! 「关于」页的更新：检查的按钮和结果、新版本的内容、下载的进度。状态都由主程序告诉。

use super::super::parts::*;
use super::general::mark;
use super::*;
use crate::moment::Moment;
use crate::update::{RELEASES, Release, Status, Version};

impl Window {
	/// 检查更新的卡片，有新版本时底下再多一张。
	pub(super) fn updates(&self) -> Vec<N> {
		if crate::trial::active() {
			return vec![card(hint(t::update_in_trial()))];
		}
		let view = &self.update;
		let busy = matches!(view.status, Status::Checking | Status::Downloading | Status::Verifying | Status::Installing);
		let auto = mark(t::auto_update_label(), t::auto_update_hint(), self.settings.auto_check_updates, |s, on| s.auto_check_updates = on);
		let check = button(t::check_update(), |w: &mut Self| w.deed(Deed::CheckUpdate)).enabled(!busy);
		let mut words = vec![(self.update_status(), None)];
		if view.status == Status::Failed {
			let releases: Act<Self> = Rc::new(|w: &mut Self| _ = w.open(RELEASES));
			words.extend([(" ".to_owned(), None), (t::open_releases_page().to_owned(), Some(releases))]);
		}
		let waiting = progress(None).fixed(64.0).margin(0.0, 0.0, 10.0, 0.0).at(Align::Center).when(view.status == Status::Checking);
		let status = row(vec![waiting, linked(words).fill().at(Align::Center)]).margin(0.0, 10.0, 0.0, 0.0);
		let mut cards = vec![card(column(vec![beside(auto, check), status]))];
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
			Status::Failed => said().unwrap_or_default(),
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
			let go = accent_button(t::install_update(), act(Deed::InstallUpdate)).at_least(96.0, 0.0);
			let skip = button(t::skip_update(), act(Deed::SkipUpdate)).at_least(96.0, 0.0).margin(8.0, 0.0, 0.0, 0.0);
			column(vec![hint(t::update_install_hint()), row(vec![go, skip]).margin(0.0, 8.0, 0.0, 0.0)])
		} else {
			let total = release.size as f64 / 1_048_576.0;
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

	/// 进度条正来回走。
	pub(super) fn checking_updates(&self) -> bool {
		self.page == Page::About && self.update.status == Status::Checking
	}
}
