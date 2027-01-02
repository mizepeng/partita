//! 速览里的文件搜索：什么时候能搜、把输入交给子进程、结果放进搜索框、打开搜到的文件。
//! 规则与 WPF 版 `SearchWindow.Files` 一致，检测和查询在 [`crate::finder`]。

use std::time::Instant;

use super::*;
use crate::finder::{Begin, Finder, Order, Said};
use crate::launch::{Opening, Searched};
use crate::search::searchable;
use crate::text::settings as t;

/// 一次速览里的文件搜索，扔掉就结束那个子进程。
pub(super) struct Quest {
	finder: Finder,
	/// 第几次输入，结果回来时对照，旧的不要。
	number: u64,
	/// 开始时要保护的。
	locked: Vec<String>,
	/// 问的是用户自己装的那一份。
	external: bool,
}

impl App {
	/// 开着文件搜索，也没有开隐私模式。
	fn seeks_files(&self) -> bool {
		self.desk.as_ref().is_some_and(|d| d.settings.peek_show_search && d.settings.file_search_enabled && !d.settings.privacy_mode)
	}

	/// 加锁分区里的文件夹和图标，搜文件时不能露出来。
	fn locked_paths(&self) -> Vec<String> {
		let Some(desk) = &self.desk else {
			return Vec::new();
		};
		let mut paths = desk.settings.locked_paths();
		let locked = |t: &&Tab| t.mapped().is_none() && desk.settings.fences.iter().any(|f| f.id == t.group.id && f.password_locked);
		paths.extend(self.tabs().filter(locked).flat_map(|t| t.all()).filter_map(|i| Some(i.path.as_ref()?.to_string_lossy().into_owned())).filter(|p| !p.starts_with("::")));
		paths.sort();
		paths.dedup();
		paths
	}

	/// 弹出搜索框以后，还有开关或者保护范围变了的时候：重新开始。
	pub(super) fn renew_quest(&mut self) {
		let external = self.desk.as_ref().is_some_and(|d| d.settings.use_external_everything);
		let wanted = self.seeks_files().then(|| self.locked_paths());
		let begin = wanted.clone().and_then(|locked| {
			let started = self.engine_started.map(|at| at.elapsed().as_secs_f64());
			Some(Begin { store: self.desk.as_ref()?.store_folder().to_owned(), locked, started, external, stand_in: self.fake_engine, rebuild: self.index_rebuild })
		});
		let reporter = self.watcher.as_ref().map(|w| w.reporter.clone());
		let Some(peek) = self.peeking.as_mut().filter(|p| p.finder.is_some()) else {
			return;
		};
		if peek.quest.as_ref().map(|q| (&q.locked, q.external)) == wanted.as_ref().map(|w| (w, external)) {
			return;
		}
		peek.quest = match (begin, reporter, peek.quest.take()) {
			(Some(begin), _, Some(old)) => {
				old.finder.send(Order::Begin(begin));
				Some(Quest { number: old.number + 1, locked: wanted.unwrap_or_default(), external, ..old })
			}
			(Some(begin), Some(reporter), None) => Some(Quest { finder: Finder::start(begin, reporter), number: 0, locked: wanted.unwrap_or_default(), external }),
			_ => None,
		};
		if let Some(finder) = &peek.finder {
			finder.change(|b| {
				b.set_external(external);
				b.arrive(Vec::new(), false, false, false);
			});
		}
		self.seek();
	}

	/// 按现在的输入搜一次。
	pub(super) fn seek(&mut self) {
		let Some((quest, finder)) = self.peeking.as_mut().and_then(|p| Some((p.quest.as_mut()?, p.finder.as_ref()?))) else {
			return;
		};
		quest.number += 1;
		let (text, desktop) = finder.look(|b| (b.text().to_owned(), b.listed()));
		quest.finder.send(if searchable(&text) { Order::Find { number: quest.number, text, desktop } } else { Order::Cancel });
	}

	/// 打开搜到的文件以前，请子进程再核对一次。
	pub(super) fn open_found(&mut self, path: String, locate: bool) {
		if let Some(quest) = self.peeking.as_ref().and_then(|p| p.quest.as_ref()) {
			quest.finder.send(Order::Open { number: quest.number, path, locate });
		}
	}

	/// 子进程说了一件事。
	pub(super) fn found(&mut self, turn: u64, said: Said) {
		match said {
			Said::Started => self.engine_started = Some(Instant::now()),
			Said::Rebuild(rebuild) => self.index_rebuild = self.index_rebuild.max(rebuild),
			_ => {}
		}
		let Some((quest, finder)) = self.peeking.as_ref().and_then(|p| Some((p.quest.as_ref().filter(|q| q.finder.turn == turn)?, p.finder.as_ref()?))) else {
			return;
		};
		match said {
			Said::Started | Said::Rebuild(_) => {}
			Said::Ready => finder.change(|b| b.set_state(search_box::Files::Ready)),
			Said::Looking(number) if number == quest.number => finder.change(|b| b.set_state(search_box::Files::Waiting)),
			Said::Building(number) if number == quest.number => finder.change(|b| b.set_state(search_box::Files::Building)),
			Said::Found { number, files, more, served, lost } if number == quest.number => finder.change(|b| b.arrive(files, more, served, lost)),
			Said::Checked { number, path, locate, allowed } if number == quest.number && finder.look(|b| b.finds(&path)) => {
				if !allowed {
					return self.notify(t::file_search_title(), t::search_file_failed().to_owned(), None);
				}
				let name = Path::new(&path).file_name().map_or(String::new(), |n| n.to_string_lossy().into_owned());
				let store = self.desk.as_ref().map(|d| d.store_folder().to_owned()).unwrap_or_default();
				self.hand_over_to_explorer(vec![Opening { searched: Some(Searched { store, locate }), ..Opening::new(name, path.into(), false) }]);
			}
			// 又输入了别的，或者保护范围变了。
			Said::Looking(_) | Said::Building(_) | Said::Found { .. } | Said::Checked { .. } => {}
		}
	}
}
