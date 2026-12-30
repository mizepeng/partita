//! 配置两边各有一份，这里算出改了哪几项，再把两边的改动合到一起。

use serde_json::{Map, Value};

use crate::settings::AppSettings;

/// 归主程序管的几项，窗口不改也不送。
const FOREIGN: [&str; 3] = ["Fences", "Groups", "Highlights"];

/// 窗口这一侧记着说过什么。
pub struct Sync {
	/// 上次说到第几次。
	number: u64,
	/// 主程序现在应该有的样子。
	known: Map<String, Value>,
	/// 说了还没有回音的几次改动。
	waiting: Vec<(u64, Map<String, Value>)>,
}

fn fields(settings: &AppSettings) -> Map<String, Value> {
	match serde_json::to_value(settings) {
		Ok(Value::Object(mut all)) => {
			FOREIGN.iter().for_each(|f| _ = all.remove(*f));
			all
		}
		_ => Map::new(),
	}
}

impl Sync {
	pub fn new(settings: &AppSettings) -> Self {
		Self { number: 0, known: fields(settings), waiting: Vec::new() }
	}

	/// 比上次说的多改了哪几项，没有就是空的。
	pub fn changes(&mut self, settings: &AppSettings) -> Option<(u64, Map<String, Value>)> {
		let now = fields(settings);
		let mut changes: Map<String, Value> = now.iter().filter(|(k, v)| self.known.get(*k) != Some(v)).map(|(k, v)| (k.clone(), v.clone())).collect();
		// 默认值不写进配置的几项，恢复默认就是去掉它。
		changes.extend(self.known.keys().filter(|k| !now.contains_key(*k)).map(|k| (k.clone(), Value::Null)));
		if changes.is_empty() {
			return None;
		}
		self.number += 1;
		self.known = now;
		self.waiting.push((self.number, changes.clone()));
		Some((self.number, changes))
	}

	/// 主程序发来它的一份，`heard` 是它收到了第几次改动。还没收到的几次盖在上面。
	pub fn merge(&mut self, fresh: AppSettings, heard: u64) -> AppSettings {
		self.waiting.retain(|(number, _)| *number > heard);
		let merged = self.waiting.iter().fold(fresh, |settings, (_, changes)| apply(&settings, changes).unwrap_or(settings));
		self.known = fields(&merged);
		merged
	}
}

/// 把改动合进去。有认不得的内容时整个不要。
pub fn apply(settings: &AppSettings, changes: &Map<String, Value>) -> Option<AppSettings> {
	let Ok(Value::Object(mut all)) = serde_json::to_value(settings) else {
		return None;
	};
	for (key, value) in changes.iter().filter(|(k, _)| !FOREIGN.contains(&k.as_str())) {
		if value.is_null() {
			all.remove(key);
		} else {
			all.insert(key.clone(), value.clone());
		}
	}
	serde_json::from_value(Value::Object(all)).ok()
}

#[cfg(test)]
mod tests {
	use super::*;
	use crate::settings::{BackgroundEffect, FenceSettings, PreviewProvider};

	#[test]
	fn only_changed_fields_are_sent() {
		let mut settings = AppSettings::default();
		let mut sync = Sync::new(&settings);
		assert_eq!(sync.changes(&settings), None);
		settings.snap_gap = 6.0;
		let (number, changes) = sync.changes(&settings).unwrap();
		assert_eq!((number, changes.len(), changes["SnapGap"].as_f64()), (1, 1, Some(6.0)));
		assert_eq!(sync.changes(&settings), None);
	}

	#[test]
	fn applying_changes_gives_the_same_settings() {
		let mut main = AppSettings::default();
		main.fences.push(FenceSettings::default());
		let mut own = main.clone();
		let mut sync = Sync::new(&own);
		own.set_effect(BackgroundEffect::LiquidGlass);
		own.set_preview(PreviewProvider::Pulse);
		own.preview_background = Some(BackgroundEffect::Blur);
		own.rules.truncate(2);
		let main = apply(&main, &sync.changes(&own).unwrap().1).unwrap();
		assert!(main == own);
		// 再改回默认值，不写进配置的几项也要跟着去掉。
		own.set_effect(BackgroundEffect::Acrylic);
		own.set_preview(PreviewProvider::BuiltIn);
		own.preview_background = None;
		let main = apply(&main, &sync.changes(&own).unwrap().1).unwrap();
		assert!(main == own);
	}

	#[test]
	fn zones_stay_with_the_main_program() {
		let mut main = AppSettings::default();
		main.fences.push(FenceSettings::default());
		let mut changes = Map::new();
		changes.insert("Fences".to_owned(), Value::Array(Vec::new()));
		assert_eq!(apply(&main, &changes).unwrap().fences.len(), 1);
	}

	#[test]
	fn unheard_changes_survive_an_older_copy() {
		let main = AppSettings::default();
		let mut own = main.clone();
		let mut sync = Sync::new(&own);
		own.collapse_delay = 700;
		sync.changes(&own);
		own.collapse_delay = 800;
		sync.changes(&own);
		// 主程序只收到第一次改动时发来的，里面还改了别的。
		let mut older = main;
		(older.collapse_delay, older.show_hidden_files) = (700, true);
		let mut own = sync.merge(older, 1);
		assert_eq!((own.collapse_delay, own.show_hidden_files), (800, true));
		assert_eq!(sync.changes(&own), None);
		// 都收到以后按主程序的来。
		own.collapse_delay = 900;
		assert_eq!(sync.merge(own, 2).collapse_delay, 900);
	}
}
