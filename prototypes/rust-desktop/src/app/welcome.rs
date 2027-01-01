//! 启动以后要说的：第一次运行的欢迎语，升级和管理员身份各提示一次。

use windows::Win32::Foundation::CloseHandle;
use windows::Win32::Security::{GetTokenInformation, TOKEN_ELEVATION, TOKEN_QUERY, TokenElevation};
use windows::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};

use super::*;
use crate::ask::{Answer, Question};
use crate::single::Order;

pub(super) const VERSION: &str = env!("CARGO_PKG_VERSION");

/// 从旧版本升级上来的。旧版本没有记过版本，有配置文件就算是。
fn upgraded(last: Option<&str>, now: &str, first: bool) -> bool {
	let number = |text: &str| text.split('.').map(|part| part.trim().parse::<u32>().ok()).collect::<Option<Vec<_>>>().filter(|n| n.len() >= 2);
	last.and_then(number).map_or(!first, |last| number(now).is_some_and(|now| last < now))
}

/// 以管理员身份运行着。
pub fn elevated() -> bool {
	unsafe {
		let mut token = HANDLE::default();
		if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token).is_err() {
			return false;
		}
		let (mut elevation, mut size) = (TOKEN_ELEVATION::default(), 0);
		let read = GetTokenInformation(token, TokenElevation, Some((&raw mut elevation).cast()), size_of::<TOKEN_ELEVATION>() as u32, &mut size);
		let _ = CloseHandle(token);
		read.is_ok() && elevation.TokenIsElevated != 0
	}
}

impl App {
	/// 升级和管理员身份的提示，都只说一次。
	pub(super) fn give_notices(&mut self) {
		let Some(desk) = &mut self.desk else {
			return;
		};
		let last = desk.settings.last_run_version.replace(VERSION.to_owned());
		let (upgraded, changed) = (upgraded(last.as_deref(), VERSION, desk.first), last.as_deref() != Some(VERSION));
		// 以打包方式注册的右键扩展，系统不给管理员身份的进程加载。
		let elevated = !desk.settings.elevated_notice_shown && elevated();
		desk.settings.elevated_notice_shown |= elevated;
		if elevated || changed {
			desk.save_soon();
		}
		self.settle_autostart(changed);
		if upgraded {
			self.notify(&text::updated_title(VERSION), text::updated_text().to_owned(), None);
		}
		if crate::trial::active() {
			self.notify(text::trying_title(), text::trying_text().to_owned(), None);
		}
		if elevated {
			self.notify(text::elevated_title(), text::elevated_text().to_owned(), None);
		}
	}

	/// 第一次运行，接管好桌面以后打个招呼，问要不要现在就整理。
	pub(super) fn tend_welcome(&mut self) -> Result<()> {
		if !self.desk.as_mut().is_some_and(|d| d.settled() && std::mem::take(&mut d.first)) {
			return Ok(());
		}
		let buttons = [text::welcome_tidy_up(), text::welcome_empty_zone(), text::later()].map(str::to_owned).to_vec();
		let question = Question::Welcome { title: text::welcome_title().to_owned(), text: text::welcome_message().to_owned(), buttons, sketch: None };
		self.ask(question, |app, answer| match answer {
			Answer::Button(0) => app.order(Order::Organize),
			Answer::Button(1) => app.order(Order::NewFence),
			_ => {
				app.notify(text::running_in_background_title(), text::running_in_background_text().to_owned(), None);
				Ok(())
			}
		})
	}
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn only_newer_versions_count_as_an_upgrade() {
		assert!(upgraded(Some("1.9.0"), "1.10.0", false));
		assert!(!upgraded(Some("1.10.0"), "1.10.0", false));
		assert!(!upgraded(Some("2.0.0"), "1.10.0", false));
		// 没有记过版本：有配置就是旧版本留下的，没有就是新装的。
		assert!(upgraded(None, "1.10.0", false));
		assert!(!upgraded(None, "1.10.0", true));
		assert!(upgraded(Some("看不懂"), "1.10.0", false));
	}
}
