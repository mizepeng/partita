//! 「备份」和「恢复默认」两页。

use super::super::parts::*;
use super::*;
use crate::settings::store::{BackupReason, read_exported, stamp};
use crate::settings::switch;
use crate::text::switch as swap;

/// 备份的时间写成 `2026-12-28 09:30:05`。
fn written(time: &str) -> String {
	let part = |from: usize, to: usize| time.get(from..to).unwrap_or_default();
	format!("{}-{}-{} {}:{}:{}", part(0, 4), part(4, 6), part(6, 8), part(9, 11), part(11, 13), part(13, 15))
}

impl Window {
	pub(super) fn list_backups(&mut self) {
		self.backups = self.store.as_ref().map(Store::backups).unwrap_or_default();
		self.switches = self.store.as_ref().map(Store::switch_backups).unwrap_or_default();
	}

	/// 备份一份现在的配置。没成功就说明原因。
	fn back_up(&mut self, reason: BackupReason) -> bool {
		self.settle();
		let Some(store) = &self.store else {
			return false;
		};
		if let Err(error) = store.back_up(&self.settings, reason) {
			log(format_args!("备份配置失败：{error}"));
			self.tell(text::back_up_title(), t::backup_failed(&text::reason(&error), &self.state.folder.to_string_lossy()));
			return false;
		}
		self.list_backups();
		true
	}

	fn export(&mut self) {
		self.settle();
		let today = written(&stamp());
		let name = t::export_file_name(&today[..10]);
		let Some(path) = self.pick_path(&ask::File { title: t::export_settings_title(), filter: t::settings_file_filter(), name: Some(&name), start: documents() }) else {
			return;
		};
		let saved = self.settings.to_json().map_err(std::io::Error::from).and_then(|text| std::fs::write(&path, text));
		if let Err(error) = saved {
			log(format_args!("导出配置失败：{error}"));
			self.tell(t::export_settings_title(), t::export_failed(&text::reason(&error)));
		}
	}

	fn import(&mut self) {
		if let Some(path) = self.pick_path(&ask::File { title: t::import_settings_title(), filter: t::settings_file_filter(), name: None, start: documents() }) {
			self.restore(path);
		}
	}

	/// 换成这份配置，要先读得出来，用户也答应。
	fn restore(&mut self, path: PathBuf) {
		self.settle();
		match read_exported(&path) {
			Ok(_) => self.confirm(t::restore_settings_title(), t::restore_confirm(), t::restore_and_restart(), move |w| w.deed(Deed::Restore(path.clone()))),
			Err(error) => self.tell(t::restore_settings_title(), t::restore_unreadable(&error)),
		}
	}

	/// 换成换版本前的设置，要先整份核对过，用户也答应。
	fn restore_switch(&mut self, backup: &switch::Backup) {
		self.settle();
		let folder = backup.folder.clone();
		match backup.load() {
			Ok(_) => self.confirm(swap::restore_title(), swap::restore_confirm(&written(&backup.time)), t::restore_and_restart(), move |w| w.deed(Deed::RestoreSwitch(folder.clone()))),
			Err(error) => self.tell(swap::restore_title(), swap::backup_unreadable(&error)),
		}
	}

	/// 换过版本才有的一节。
	fn switch_backups(&self) -> Vec<N> {
		if self.switches.is_empty() {
			return Vec::new();
		}
		let mut page = vec![section(swap::section_backups()), hint(swap::backups_hint()).margin(0.0, 0.0, 0.0, 8.0)];
		page.extend(self.switches.iter().map(|backup| {
			let (time, restored, deleted) = (written(&backup.time), backup.clone(), backup.clone());
			let remove = move |w: &mut Self| {
				deleted.delete();
				w.list_backups();
			};
			let about = swap::backup_text(backup.from, backup.to);
			card(beside(
				words(&time, &about),
				row(vec![
					button(t::restore(), move |w: &mut Self| w.restore_switch(&restored)).named(format!("{} · {about}", t::restore())),
					icon_button('\u{E74D}', format!("{about} · {}", t::delete_backup()), remove).tip(t::delete_backup()).margin(8.0, 0.0, 0.0, 0.0),
				]),
			))
		}));
		page
	}

	pub(super) fn backup(&self) -> Vec<N> {
		let act = |name: &str, act: fn(&mut Self)| button(name, act);
		let buttons = vec![
			act(t::backup_now(), |w| _ = w.back_up(BackupReason::Manual)),
			act(t::export_settings_button(), Self::export),
			act(t::import_settings_button(), Self::import),
		];
		let mut page = vec![
			page_title(Page::Backup.name()),
			hint(t::backup_page_hint()),
			wrap(buttons, 8.0, 8.0).margin(0.0, 16.0, 0.0, 0.0),
		];
		page.extend(self.switch_backups());
		page.extend([section(t::section_backups()), hint(t::no_backups()).when(self.backups.is_empty())]);
		page.extend(self.backups.iter().map(|backup| {
			let (time, restored, deleted) = (written(&backup.time), backup.file.clone(), backup.file.clone());
			let remove = move |w: &mut Self| {
				if let Err(error) = std::fs::remove_file(&deleted) {
					log(format_args!("删除备份失败：{error}"));
				}
				w.list_backups();
			};
			card(beside(
				words(&time, t::backup_reason(backup.reason)),
				row(vec![
					button(t::restore(), move |w: &mut Self| w.restore(restored.clone())).named(format!("{} · {time}", t::restore())),
					icon_button('\u{E74D}', format!("{} · {time}", t::delete_backup()), remove).tip(t::delete_backup()).margin(8.0, 0.0, 0.0, 0.0),
				]),
			))
		}));
		page
	}

	pub(super) fn reset(&self) -> Vec<N> {
		let all = button(t::reset_all_button(), |w: &mut Self| {
			w.confirm(t::reset_all_title(), t::reset_all_confirm(), t::reset_all_button_short(), |w| w.reset_all());
		});
		vec![
			page_title(t::reset_page_button()),
			hint(t::reset_page_hint()),
			card(beside(words(t::reset_all_title(), t::reset_all_hint()), all)).margin(0.0, 16.0, 0.0, 4.0),
		]
	}

	/// 各页的设置和整理规则都改回默认的，分区和它们各自的外观不动。
	/// 先把默认规则算好，算不出来就什么都不改。
	fn reset_all(&mut self) {
		let Some(rules) = self.default_rules() else {
			return;
		};
		if !self.back_up(BackupReason::ResetAll) {
			return;
		}
		for page in [Page::General, Page::Desktop, Page::Zones, Page::Appearance, Page::Privacy, Page::Overlays] {
			self.restore_page(page);
		}
		self.change(|s| {
			s.rules = rules;
			s.auto_organize = AppSettings::default().auto_organize;
		});
	}
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn backup_time_is_readable() {
		assert_eq!(written("20261228-093005-120"), "2026-12-28 09:30:05");
	}
}
