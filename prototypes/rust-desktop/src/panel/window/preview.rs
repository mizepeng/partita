//! 「常规」页里的文件预览：用哪个工具、预览窗口的外观、自己指定的程序，和给 Pulse 装插件。规则与 WPF 版 `SettingsWindow` 的同一段一致。

use super::super::parts::*;
use super::general::mark;
use super::*;
use crate::settings::{BackgroundEffect, PreviewProvider};
use crate::tools::Tool;
use crate::tools::extension::{self, Extension};
use crate::tools::find as tools;

/// 查到的几个工具，前面是第几次查的。
pub(super) struct Found(u64, Vec<Tool>);

/// 装好了插件，或者没有装成。
pub(super) struct Installed(std::result::Result<(), String>);

#[derive(Default)]
pub(super) struct Previews {
	turn: u64,
	tools: Vec<Tool>,
	/// 正在装插件。
	installing: bool,
}

/// 工具旁边的状态。
fn status(tool: &Tool) -> &'static str {
	match (tool.kind, tool.running, tool.installed) {
		(PreviewProvider::Pulse, ..) if tool.ready => t::preview_pulse_ready(),
		(PreviewProvider::Pulse, ..) if tool.extension == Extension::Enabled => t::pulse_installed(),
		(PreviewProvider::Pulse, ..) if tool.extension == Extension::Disabled => t::pulse_off(),
		(PreviewProvider::Pulse, true, _) => t::preview_pulse_disconnected(),
		(_, true, _) if tool.kind == PreviewProvider::QuickLook && tool.is_from_store() => t::preview_tool_running_store(),
		(_, true, _) => t::preview_tool_running(),
		(PreviewProvider::QuickLook | PreviewProvider::Pulse, false, true) => t::preview_tool_installed_not_running(),
		(_, false, true) => t::preview_tool_installed(),
		(_, false, false) => t::preview_tool_not_found(),
	}
}

/// Pulse 的插件还没连上时，告诉用户接下来怎么做。
fn advice(tool: &Tool) -> Option<&'static str> {
	(tool.installed && !tool.ready).then(|| match tool.extension {
		Extension::Installable => t::pulse_install_hint(),
		Extension::Enabled if tool.running => t::pulse_restart(),
		Extension::Enabled => t::pulse_start(),
		Extension::Disabled => t::pulse_disabled(),
		Extension::Manual => t::pulse_manual(),
		Extension::Unknown => t::preview_pulse_setup(),
	})
}

impl Window {
	/// 去后台看哪些工具装了、在不在运行。
	pub(super) fn look_for_tools(&mut self) {
		let Some(poster) = self.poster else {
			return;
		};
		self.previews.turn += 1;
		let turn = self.previews.turn;
		// 隔离桌面上看到的是这台电脑真的装了什么，没有准备替身时就当作什么也没有。
		let blind = self.state.sandbox && crate::tools::stand_in::folder().is_none();
		std::thread::spawn(move || poster.send(Found(turn, if blind { Vec::new() } else { tools::all() })));
	}

	pub(super) fn found_tools(&mut self, Found(turn, tools): Found) {
		if turn == self.previews.turn {
			self.previews.tools = tools;
		}
	}

	pub(super) fn tool(&self, kind: PreviewProvider) -> Option<&Tool> {
		self.previews.tools.iter().find(|t| t.kind == kind)
	}

	/// 一个工具，没装的选不了。正选着它就不变灰，免得现在的选项成了选不了的。
	fn tool_row(&self, kind: PreviewProvider, name: &'static str) -> N {
		let (now, tool) = (self.settings.preview(), self.tool(kind));
		let state = if kind == PreviewProvider::BuiltIn { t::preview_included() } else { tool.map_or("", status) };
		let external = !matches!(kind, PreviewProvider::None | PreviewProvider::BuiltIn | PreviewProvider::Custom);
		let words = row(vec![text(name).unwrapped().at(Align::Center), hint(state).margin(10.0, 0.0, 0.0, 0.0).at(Align::Center).fill().when(!state.is_empty())]);
		let can = !external || now == kind || tool.is_some_and(|t| t.installed);
		radio(now == kind, words, move |w: &mut Self| w.change(|s| s.set_preview(kind))).named(name).enabled(can)
	}

	/// 选着 Pulse，它的插件又没装好时，那个工具。
	fn pulse_waiting(&self) -> Option<&Tool> {
		self.tool(PreviewProvider::Pulse).filter(|t| self.settings.preview() == PreviewProvider::Pulse && advice(t).is_some())
	}

	/// 有没有安装和导出插件的按钮。
	pub(super) fn can_install_pulse(&self) -> bool {
		self.pulse_waiting().is_some_and(|t| t.extension == Extension::Installable)
	}

	pub(super) fn can_export_pulse(&self) -> bool {
		self.pulse_waiting().is_some_and(|t| matches!(t.extension, Extension::Installable | Extension::Manual)) && extension::available()
	}

	/// Pulse 的插件要怎么装。
	fn pulse_panel(&self) -> N {
		let Some(advice) = self.pulse_waiting().and_then(advice) else {
			return nothing();
		};
		let install = button(t::pulse_install(), Self::install_pulse).enabled(!self.previews.installing).margin(0.0, 6.0, 8.0, 0.0);
		let export = button(t::pulse_export(), Self::export_pulse).margin(0.0, 6.0, 0.0, 0.0);
		column(vec![hint(advice), row(vec![install.when(self.can_install_pulse()), export.when(self.can_export_pulse())])]).margin(30.0, 0.0, 0.0, 10.0)
	}

	/// 插件在 Pulse 里以用户的权限运行，装之前要说清楚。
	fn install_pulse(&mut self) {
		self.confirm(t::preview_pulse(), t::pulse_consent(), t::pulse_install(), |w| {
			let program = w.tool(PreviewProvider::Pulse).filter(|t| t.extension == Extension::Installable).and_then(|t| t.program.clone());
			let Some((program, poster)) = program.zip(w.poster).filter(|_| !w.previews.installing) else {
				return;
			};
			w.previews.installing = true;
			std::thread::spawn(move || poster.send(Installed(extension::install(&program).map_err(|e| e.to_string()))));
		});
	}

	pub(super) fn installed_pulse(&mut self, Installed(done): Installed) {
		self.previews.installing = false;
		if let Err(error) = done {
			log(format_args!("给 Pulse 装插件失败：{error}"));
			self.tell(t::preview_pulse(), t::pulse_failed());
		}
		self.look_for_tools();
	}

	fn export_pulse(&mut self) {
		let file = ask::File { title: t::pulse_export(), filter: "Pulse (*.pulse-ext)|*.pulse-ext", name: Some(extension::FILE), start: documents() };
		let Some(to) = self.pick_path(&file) else {
			return;
		};
		let done = extension::export(&to).inspect_err(|error| log(format_args!("导出 Pulse 的插件失败：{error}")));
		self.tell(t::preview_pulse(), if done.is_ok() { t::pulse_exported() } else { t::pulse_failed() });
	}

	/// 内置预览的窗口用什么外观。不跟着格律时可以另选一种，也可以用它自己的默认外观。
	fn preview_looks(&self) -> N {
		let s = &self.settings;
		let choose = self.backgrounds(t::preview_default(), s.preview_background, |s, effect| s.preview_background = effect);
		column(vec![
			mark(t::preview_follow(), "", s.preview_follows_appearance, |s, on| s.preview_follows_appearance = on).margin(0.0, 10.0, 0.0, 0.0),
			beside(text(t::preview_background()), choose.named(t::preview_background()).fixed(220.0)).margin(24.0, 8.0, 0.0, 0.0).when(!s.preview_follows_appearance),
			hint(t::preview_follow_hint()).margin(24.0, 4.0, 0.0, 0.0).when(s.hardware_acceleration),
		])
	}

	/// 给窗口单独选一种背景。第一项 `standard` 是不选。
	pub(super) fn backgrounds(&self, standard: &str, now: Option<BackgroundEffect>, set: fn(&mut AppSettings, Option<BackgroundEffect>)) -> N {
		let live = self.state.live;
		let mut items = vec![Item { text: standard.to_owned(), ..Default::default() }];
		items.extend(BackgroundEffect::ALL.map(|e| Item { text: text::effect_name(e, live).to_owned(), disabled: live && e == BackgroundEffect::Blur, family: None }));
		let chosen = now.map_or(Some(0), |effect| BackgroundEffect::ALL.iter().position(|&e| e == effect).map(|i| i + 1));
		combo_of(items, chosen, move |w: &mut Self, i| w.change(|s| set(s, i.checked_sub(1).map(|i| BackgroundEffect::ALL[i]))))
	}

	/// 自己指定的程序和它的参数。
	fn custom_preview(&self) -> N {
		let s = &self.settings;
		let path = self.late("preview-path", find::preview_path(), s.custom_preview_path.as_deref().unwrap_or_default(), |w, text| {
			let text = text.trim().to_owned();
			w.change(|s| s.custom_preview_path = (!text.is_empty()).then_some(text));
		});
		let arguments = self.late("preview-arguments", find::preview_args(), &s.custom_preview_args, |w, text| {
			let text = if text.trim().is_empty() { AppSettings::default().custom_preview_args } else { text.to_owned() };
			w.change(|s| s.custom_preview_args = text);
		});
		let browse = button(t::browse(), |w: &mut Self| {
			let file = ask::File { title: t::pick_preview_program(), filter: t::exe_filter(), name: None, start: None };
			if let Some(path) = w.pick_path(&file) {
				w.drafts.remove("preview-path");
				w.change(|s| s.custom_preview_path = Some(path.to_string_lossy().into_owned()));
			}
		});
		column(vec![row(vec![path.fill(), browse.margin(8.0, 0.0, 0.0, 0.0)]), hint(t::preview_args_hint()).margin(0.0, 6.0, 0.0, 4.0), arguments]).margin(24.0, 10.0, 0.0, 0.0)
	}

	pub(super) fn preview_card(&self) -> N {
		let now = self.settings.preview();
		let again = button(t::redetect(), Self::look_for_tools);
		card(column(vec![
			beside(words(t::space_preview_label(), t::space_preview_hint()), again).margin(0.0, 0.0, 0.0, 8.0),
			self.tool_row(PreviewProvider::None, t::preview_off()),
			self.tool_row(PreviewProvider::BuiltIn, t::built_in_preview()),
			self.tool_row(PreviewProvider::QuickLook, "QuickLook"),
			self.tool_row(PreviewProvider::PowerToysPeek, "PowerToys Peek"),
			self.tool_row(PreviewProvider::Seer, "Seer"),
			self.tool_row(PreviewProvider::Pulse, t::preview_pulse()),
			self.pulse_panel(),
			self.tool_row(PreviewProvider::Custom, t::preview_custom()),
			self.preview_looks().when(now == PreviewProvider::BuiltIn),
			self.custom_preview().when(now == PreviewProvider::Custom),
		]))
	}
}

#[cfg(test)]
mod tests {
	use super::*;

	fn tool(kind: PreviewProvider, installed: bool, running: bool, extension: Extension) -> Tool {
		Tool { kind, program: None, installed, running, ready: false, extension }
	}

	#[test]
	fn each_tool_tells_its_state() {
		use Extension::{Disabled, Enabled, Installable, Unknown};
		use PreviewProvider::{PowerToysPeek, Pulse, QuickLook, Seer};
		for (tool, wanted) in [
			(tool(QuickLook, false, false, Unknown), t::preview_tool_not_found()),
			(tool(QuickLook, true, false, Unknown), t::preview_tool_installed_not_running()),
			(tool(QuickLook, true, true, Unknown), t::preview_tool_running()),
			(tool(PowerToysPeek, true, false, Unknown), t::preview_tool_installed()),
			(tool(Seer, true, false, Unknown), t::preview_tool_installed()),
			(tool(Seer, true, true, Unknown), t::preview_tool_running()),
			(tool(Pulse, true, false, Installable), t::preview_tool_installed_not_running()),
			(tool(Pulse, true, true, Installable), t::preview_pulse_disconnected()),
			(tool(Pulse, true, true, Enabled), t::pulse_installed()),
			(tool(Pulse, true, false, Disabled), t::pulse_off()),
			(Tool { ready: true, ..tool(Pulse, true, true, Unknown) }, t::preview_pulse_ready()),
		] {
			assert_eq!(status(&tool), wanted, "{tool:?}");
		}
	}

	#[test]
	fn advice_follows_the_extension() {
		let pulse = |running, extension| tool(PreviewProvider::Pulse, true, running, extension);
		assert_eq!(advice(&pulse(true, Extension::Enabled)), Some(t::pulse_restart()));
		assert_eq!(advice(&pulse(false, Extension::Enabled)), Some(t::pulse_start()));
		assert_eq!(advice(&pulse(false, Extension::Unknown)), Some(t::preview_pulse_setup()));
		assert_eq!(advice(&Tool { ready: true, ..pulse(true, Extension::Unknown) }), None);
		assert_eq!(advice(&Tool { installed: false, ..pulse(false, Extension::Unknown) }), None);
	}
}
