//! 启动以后要说的：第一次运行的欢迎语，升级、换版本和管理员身份各提示一次。

use windows::Win32::Foundation::CloseHandle;
use windows::Win32::Security::{GetTokenInformation, TOKEN_ELEVATION, TOKEN_QUERY, TokenElevation};
use windows::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};

use super::*;
use crate::ask::{Answer, Question};
use crate::edition::{MINE, Version};
use crate::single::Order;
use crate::text::settings::Page;
use crate::text::switch as swap;

/// 上次运行的是哪个版本，说明这次是怎么来的。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Arrival {
	/// 和上次一样，或者第一次用。
	Same,
	Upgraded,
	/// 刚从经典版换过来。两版的版本号不能比大小，不算更新。
	Switched,
}

/// 按配置里上次运行的版本来看，规则见约定第 6 节。没有记过版本的是 1.0.2 和以前的经典版。
fn arrival(last: Option<&str>, own: Version, first: bool) -> Arrival {
	let last = last.and_then(Version::parse);
	if own.edition() != MINE {
		// 试用版和编译出来的原型用的是自己的数据，编号是 0.x，不分哪一版。
		return if last.map_or(!first, |last| last < own) { Arrival::Upgraded } else { Arrival::Same };
	}
	match last {
		None if first => Arrival::Same,
		Some(last) if last.edition() == MINE => if last < own { Arrival::Upgraded } else { Arrival::Same },
		_ => Arrival::Switched,
	}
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
	/// 安装程序让本程序退出以后没有装成，刚被它重新打开。
	pub(super) fn report_failed_install(&mut self) {
		log("安装程序没有装成，重新打开了原来的版本");
		let clicked: global::Clicked = Box::new(|app| {
			app.open_settings(Some(Page::About));
			Ok(())
		});
		self.notify(swap::install_failed_title(), swap::install_failed_text(Version::own()), Some(clicked));
	}

	/// 升级、换版本和管理员身份的提示，都只说一次。
	pub(super) fn give_notices(&mut self) {
		let Some(desk) = &mut self.desk else {
			return;
		};
		let own = Version::own();
		let last = desk.settings.last_run_version.replace(own.to_string());
		let (arrival, changed) = (arrival(last.as_deref(), own, desk.first), last != Some(own.to_string()));
		// 以打包方式注册的右键扩展，系统不给管理员身份的进程加载。
		let elevated = !desk.settings.elevated_notice_shown && elevated();
		desk.settings.elevated_notice_shown |= elevated;
		if elevated || changed {
			desk.save_soon();
		}
		self.settle_autostart(changed);
		match arrival {
			Arrival::Same => {}
			Arrival::Upgraded => self.notify(&text::updated_title(&own.to_string()), text::updated_text().to_owned(), None),
			Arrival::Switched => {
				log(format_args!("刚从经典版 {} 换过来", last.unwrap_or_default()));
				self.notify(
					&swap::arrived_title(own),
					swap::arrived_text().to_owned(),
					Some(Box::new(|app| {
						app.open_settings(Some(Page::About));
						Ok(())
					})),
				);
			}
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
		let own = Version(2, 0, 10);
		assert_eq!(arrival(Some("2.0.9"), own, false), Arrival::Upgraded);
		assert_eq!(arrival(Some("2.0.10"), own, false), Arrival::Same);
		// 装回了旧一点的。
		assert_eq!(arrival(Some("2.1.0"), own, false), Arrival::Same);
		assert_eq!(arrival(None, own, true), Arrival::Same);
	}

	/// 约定第 6 节的表。
	#[test]
	fn coming_from_the_other_edition_is_not_an_upgrade() {
		let own = Version(2, 0, 0);
		for last in [Some("1.28.0"), Some("1.0.3"), None, Some("看不懂")] {
			assert_eq!(arrival(last, own, false), Arrival::Switched, "{last:?}");
		}
	}

	/// 试用版的编号是 0.x，照原来的规则。
	#[test]
	fn previews_keep_their_own_rule() {
		let own = Version(0, 1, 2);
		assert_eq!(arrival(Some("0.1.1"), own, false), Arrival::Upgraded);
		assert_eq!(arrival(Some("1.28.0"), own, false), Arrival::Same);
		assert_eq!((arrival(None, own, false), arrival(None, own, true)), (Arrival::Upgraded, Arrival::Same));
	}
}
