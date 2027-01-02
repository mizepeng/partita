//! 「常规」页里的文件搜索：开关、用内置的还是自己装的 Everything、状态、索引服务和打开记录。规则与 WPF 版 `SettingsWindow.FileSearch` 一致。

use std::path::Path;
use std::time::Duration;

use super::super::parts::*;
use super::*;
use crate::bundled::{Bundle, Endpoint, External, Issue, Rebuild, Service, Startup as Launch, State as Engine};
use crate::guard::Guard;
use crate::usage::clear_files;

/// 查到的内置的那一份的情况。
struct Scan {
	engine: Engine,
	available: bool,
	service: Service,
	/// 加锁分区的保护范围算得出来。
	safe: bool,
}

/// 查到的用户自己装的那一份的情况。
struct Outside {
	found: std::result::Result<Endpoint, Issue>,
	safe: bool,
}

/// 查到的情况，前面是第几次查的。
pub(super) struct Scanned(u64, std::result::Result<Scan, Outside>);

/// 要花时间的操作，在后台做。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Act {
	/// 开启。真值是还要先装索引服务。
	Enable(bool),
	/// 开启以后马上启动，建好索引。
	Warm,
	Stop,
	/// 换成用户自己装的那一份，让内置的退出。
	Leave,
	Options,
	Remove,
}

/// 做完了一件，成了没有。假值是用户取消了授权。
pub(super) struct Acted(Act, std::result::Result<bool, ()>);

/// 索引加载好了，或者它不在运行了。
pub(super) struct Indexed;

#[derive(Default)]
pub(super) struct Search {
	turn: u64,
	scan: Option<Scan>,
	outside: Option<Outside>,
	busy: bool,
	/// 开启以后接着打开它的选项。
	then_options: bool,
	/// 正等着索引加载好。
	indexing: bool,
	/// 刚清过打开记录，成了没有。
	cleared: Option<bool>,
	/// 从这个窗口里启动过它。
	launched: bool,
}

impl Window {
	fn bundle(&self) -> Bundle {
		let mut bundle = if self.state.sandbox { Bundle::stand_in(&self.state.folder) } else { Bundle::new(&self.state.folder) };
		bundle.rebuild = self.state.rebuild;
		bundle
	}

	/// 能搜文件：总的开关开着，也没有开隐私模式。
	fn seeks_files(&self) -> bool {
		let s = &self.settings;
		s.file_search_enabled && s.peek_show_search && !s.privacy_mode
	}

	fn external(&self) -> External {
		if self.state.sandbox { External::stand_in(&self.state.folder) } else { External::new() }
	}

	/// 去后台看它在不在运行、服务装了没有。
	pub(super) fn scan_search(&mut self) {
		let Some(poster) = self.poster else {
			return;
		};
		self.search.turn += 1;
		let (turn, bundle, locked) = (self.search.turn, self.bundle(), self.seeks_files().then(|| self.settings.locked_paths()));
		let external = self.settings.use_external_everything.then(|| self.external());
		if external.is_some() && self.settings.privacy_mode {
			return;
		}
		std::thread::spawn(move || {
			use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx};
			let _ = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
			let safe = locked.is_none_or(|paths| Guard::new(&paths, shortcut).is_some());
			poster.send(Scanned(turn, match external {
				Some(external) => Err(Outside { found: external.detect(), safe }),
				None => Ok(Scan { engine: bundle.detect(true), available: bundle.available(), service: bundle.service(), safe }),
			}));
		});
	}

	pub(super) fn scanned(&mut self, Scanned(turn, scan): Scanned) {
		if turn != self.search.turn {
			return;
		}
		let scan = match scan {
			Ok(scan) => scan,
			Err(outside) => return self.search.outside = Some(outside),
		};
		let indexing = matches!(scan.engine.issue(), Some(Issue::Loading | Issue::Silent));
		self.search.scan = Some(scan);
		// 第一次建索引要一会儿，建好以后自己更新状态。只看它一个，不反复查整块，免得按钮闪。
		if let Some(poster) = self.poster.filter(|_| indexing && self.seeks_files() && !self.search.indexing) {
			self.search.indexing = true;
			let bundle = self.bundle();
			std::thread::spawn(move || {
				loop {
					std::thread::sleep(Duration::from_millis(1500));
					if !matches!(bundle.detect(false).issue(), Some(Issue::Loading | Issue::Silent)) {
						return poster.send(Indexed);
					}
				}
			});
		}
	}

	pub(super) fn indexed(&mut self) {
		self.search.indexing = false;
		if !self.search.busy {
			self.scan_search();
		}
	}

	fn act(&mut self, act: Act) {
		let Some(poster) = self.poster.filter(|_| !self.search.busy) else {
			return;
		};
		self.search.busy = true;
		let (mut bundle, launched) = (self.bundle(), self.search.launched);
		self.search.launched = act == Act::Warm;
		std::thread::spawn(move || {
			use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx};
			let _ = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
			let sure = |done: bool| done.then_some(true).ok_or(());
			let before = bundle.rebuild;
			let tell = |now: Rebuild| {
				if now != before {
					say(&Said::Rebuild(now));
				}
			};
			let change = |install: bool| bundle.change_service(install).map_err(|error| log(format_args!("更改索引服务失败：{error}")));
			let mut warming = None;
			let done = match act {
				Act::Enable(true) => change(true),
				Act::Enable(false) => sure(bundle.available() && bundle.initialize().is_ok()),
				Act::Stop | Act::Leave => sure(bundle.stop(launched)),
				Act::Options => {
					let done = bundle.open_options();
					tell(bundle.rebuild);
					sure(done)
				}
				Act::Remove => change(false),
				Act::Warm => {
					let mut launch = Launch::new(bundle, None);
					let _ = launch.ensure(|_, time| {
						std::thread::sleep(time);
						Ok::<_, std::convert::Infallible>(())
					});
					tell(launch.bundle.rebuild);
					warming = Some(launch);
					Ok(true)
				}
			};
			poster.send(Acted(act, done));
			// 坏的索引正在重建，看着它建好。窗口先关掉了，就由下一次速览说。
			let Some(mut launch) = warming.filter(|l| l.bundle.rebuild == Rebuild::Going) else {
				return;
			};
			while launch.probe().is_none() {
				if !launch.building() {
					return;
				}
				std::thread::sleep(Duration::from_millis(250));
			}
			launch.bundle.rebuilt(launch.started);
			tell(Rebuild::Done);
		});
	}

	pub(super) fn acted(&mut self, Acted(act, done): Acted) {
		self.search.busy = false;
		let options = std::mem::take(&mut self.search.then_options);
		// 内置的停不下来，就还用它。
		if act == Act::Leave && done.is_err() && self.settings.use_external_everything {
			self.set_search(true, false, false);
		}
		match (act, done) {
			(_, Err(())) => self.tell(t::built_in_search(), t::search_control_failed()),
			(Act::Enable(_), Ok(true)) => {
				self.set_search(true, false, false);
				if options {
					self.act(Act::Options);
				} else if self.seeks_files() {
					self.act(Act::Warm);
				}
			}
			(Act::Remove, Ok(true)) => self.set_search(false, false, false),
			_ => {}
		}
		self.scan_search();
	}

	/// 不再搜文件了，让内置的退出。用户自己装的那一份不去动它。
	pub(super) fn stop_search(&mut self) {
		if self.settings.use_external_everything {
			self.scan_search();
		} else {
			self.act(Act::Stop);
		}
	}

	/// 改开关和来源。以前查到的是旧来源的情况，不要了。
	fn set_search(&mut self, on: bool, external: bool, resume: bool) {
		self.search.turn += 1;
		(self.search.scan, self.search.outside) = (None, None);
		self.change(|s| (s.file_search_enabled, s.use_external_everything, s.resume_bundled_folder_search) = (on, external, resume));
	}

	/// 换用内置的或者自己装的。没有开启时只记下来，免得为了不用的那一份去要授权。
	fn choose_source(&mut self, external: bool) {
		let s = &self.settings;
		let (on, resume) = (s.file_search_enabled, s.resume_bundled_folder_search);
		if self.search.busy || external == s.use_external_everything {
			return;
		}
		if !on {
			self.set_search(false, external, false);
			return self.scan_search();
		}
		// 旧版本里只搜指定文件夹的用户没有索引服务，换出去再换回来不用重新授权。
		let folders = self.bundle().config().is_file() && self.bundle().service() == Service::Absent;
		if external {
			// 先换来源，免得内置的退出以后，速览里旧的搜索又把它启动起来。
			self.set_search(true, true, folders);
			self.act(Act::Leave);
		} else if resume && folders {
			self.set_search(true, false, false);
			self.scan_search();
		} else {
			// 启用成功以前还用着自己装的，取消授权不影响原来的搜索。
			self.enable_search();
		}
	}

	/// 搜的是整台电脑，要有自己的索引服务。没装时先说明用途，再请求一次管理员授权，不同意就不开启。
	fn enable_search(&mut self) {
		match self.bundle().service() {
			Service::Restricted => self.tell(t::built_in_search(), t::search_service_blocked()),
			Service::Installed => self.act(Act::Enable(false)),
			Service::Absent => self.ask(t::built_in_search(), t::search_service_consent(), &[t::search_install_service(), text::cancel()], |w, i| {
				if i == 0 {
					w.act(Act::Enable(true));
				} else {
					w.search.then_options = false;
				}
			}),
		}
	}

	fn switch_search(&mut self) {
		let on = !self.settings.file_search_enabled;
		if self.settings.use_external_everything {
			self.set_search(on, true, false);
			self.scan_search();
		} else if !on {
			self.set_search(false, false, false);
			self.stop_search();
		} else {
			self.enable_search();
		}
	}

	fn search_options(&mut self) {
		if self.bundle().config().is_file() {
			self.act(Act::Options);
		} else {
			self.search.then_options = true;
			self.enable_search();
		}
	}

	fn search_service(&mut self) {
		if self.search.scan.as_ref().is_some_and(|s| s.service == Service::Absent) {
			return self.enable_search();
		}
		self.ask(t::built_in_search(), t::search_service_remove_consent(), &[t::search_remove_service(), text::cancel()], |w, i| {
			if i == 0 {
				w.act(Act::Remove);
			}
		});
	}

	/// 用着自己装的那一份时，状态那一行。
	fn outside_status(&self) -> String {
		let Some(outside) = self.search.outside.as_ref().filter(|_| !self.settings.privacy_mode) else {
			return if self.settings.privacy_mode { t::search_privacy_paused().to_owned() } else { String::new() };
		};
		let status = External::status(outside.found);
		if !outside.safe {
			t::search_scope_paused().to_owned()
		} else if outside.found.is_ok() && self.seeks_files() {
			status.to_owned()
		} else {
			format!("{status} · {}", t::search_desktop_fallback())
		}
	}

	/// 用着内置的那一份时，状态那一行。
	fn search_status(&self, scan: &Scan) -> String {
		let s = &self.settings;
		let mode = match scan.service {
			Service::Installed => Some(t::search_service_status()),
			Service::Absent => s.file_search_enabled.then(t::search_folder_status),
			Service::Restricted => Some(t::search_service_restricted()),
		};
		let status = if !scan.available {
			t::search_component_missing()
		} else if !s.file_search_enabled || !s.peek_show_search {
			t::search_desktop_fallback()
		} else if s.privacy_mode {
			t::search_privacy_paused()
		} else if !scan.safe {
			t::search_scope_paused()
		} else {
			scan.engine.status()
		};
		mode.map_or_else(|| status.to_owned(), |mode| format!("{mode} · {status}"))
	}

	/// 有一件要花时间的事还没做完，几个控件都不能用。
	pub(super) fn searching_busy(&self) -> bool {
		self.search.busy
	}

	/// 索引服务装了没有，还没查到时为空。
	pub(super) fn search_service_state(&self) -> Option<Service> {
		self.search.scan.as_ref().map(|s| s.service)
	}

	pub(super) fn can_open_options(&self) -> bool {
		self.seeks_files() && self.search.scan.as_ref().is_some_and(|s| s.available)
	}

	pub(super) fn can_change_service(&self) -> bool {
		let s = &self.settings;
		let installed = self.search_service_state() == Some(Service::Installed);
		self.search.scan.as_ref().is_some_and(|s| s.available && s.service != Service::Restricted) && (installed || s.peek_show_search && !s.privacy_mode)
	}

	pub(super) fn search_card(&self) -> N {
		let (s, external) = (&self.settings, self.settings.use_external_everything);
		let toggle = check(s.file_search_enabled, words(t::file_search_title(), t::file_search_hint()), Self::switch_search).named(t::file_search_title()).enabled(s.peek_show_search);
		let source = |name: &'static str, outside: bool| radio(external == outside, text(name), move |w: &mut Self| w.choose_source(outside)).named(name).enabled(s.peek_show_search);
		let status = if external { self.outside_status() } else { self.search.scan.as_ref().map_or_else(String::new, |scan| self.search_status(scan)) };
		let buttons = if external {
			row(vec![button(t::redetect(), Self::scan_search).named(find::detect_everything()).enabled(!s.privacy_mode).margin(0.0, 0.0, 8.0, 4.0)])
		} else {
			// 没装服务却开着的，是旧版本里只选了文件夹的用户，给一个改成搜整台电脑的入口。别的情况勾上开关就会安装。
			let installed = self.search_service_state() == Some(Service::Installed);
			let options = button(t::search_options(), Self::search_options).enabled(self.can_open_options()).margin(0.0, 0.0, 8.0, 4.0);
			let service = button(if installed { t::search_service_remove() } else { t::search_service_upgrade() }, Self::search_service).enabled(self.can_change_service()).margin(0.0, 0.0, 8.0, 4.0);
			row(vec![options, service.when(installed || s.file_search_enabled && self.search.scan.is_some())])
		};
		let above = column(vec![
			toggle,
			source(t::built_in_search(), false).margin(0.0, 10.0, 0.0, 0.0),
			source(t::use_external_search(), true).margin(0.0, 6.0, 0.0, 0.0),
			hint(if external { t::external_search_hint() } else { t::search_options_hint() }).margin(0.0, 6.0, 0.0, 0.0),
			hint(status).margin(0.0, 8.0, 0.0, 0.0),
			buttons.margin(0.0, 10.0, 0.0, 0.0),
		])
		.enabled(!self.search.busy);
		let kept = match self.search.cleared {
			None => t::file_usage_hint(),
			Some(true) => t::cleared_file_usage(),
			Some(false) => t::clear_file_usage_failed(),
		};
		let clear = button(t::clear_file_usage(), |w: &mut Self| w.search.cleared = Some(clear_files(&w.state.folder)));
		card(column(vec![above, beside(hint(kept), clear).margin(0.0, 12.0, 0.0, 0.0)]))
	}
}

/// 快捷方式指向哪里。
fn shortcut(path: &Path) -> Option<String> {
	crate::helper::link_target(path).ok().filter(|target| !target.is_empty())
}
