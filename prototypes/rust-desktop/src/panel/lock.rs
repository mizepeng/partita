//! 分区密码锁的验证、上锁前的准备和换密码：按设置用 Windows Hello 或者密码。规则与 WPF 版 `FenceManager.VerifyFenceLockAsync` 那一段一致，
//! 密码的对话框对应 `Views/PasswordDialog.xaml(.cs)`。明文不出这个进程，交给主程序的只有「通过了」和新密码的校验串。

use std::any::Any;

use windows::Win32::UI::Input::KeyboardAndMouse::{GetKeyState, VK_CAPITAL, VK_ESCAPE, VK_RETURN};
use windows::core::Result;

use super::dialogs::{follow, framed, heading, sized, tell};
use super::parts::answers;
use super::{Deed, Errand, Heard, Reply, Said, Sent, relay, say};
use crate::hello::{self, Hello};
use crate::metrics::log;
use crate::password;
use crate::settings::{AppSettings, FenceLockMethod};
use crate::text::settings as t;
use crate::text::{self, lock as words};
use crate::ui::theme::Tone;
use crate::ui::window::{self, App, Options, Stroke};
use crate::ui::*;

/// 接下来让用户看什么。
#[derive(Debug, PartialEq)]
enum Next {
	/// 不用看了，通过没有。
	Done(bool),
	/// 输入密码。`fresh` 是设一个新的，先前有密码时要先输对。
	Password { title: &'static str, words: String, fresh: bool },
	/// 说一件事，没有通过。
	Tell { title: &'static str, words: String },
}

/// Windows Hello，自动检查时不真的弹验证框，由主程序那边说结果。
trait Verifier {
	fn check(&mut self) -> Result<Hello>;
	fn verify(&mut self, words: &str) -> Result<Hello>;
}

struct System<'a>(&'a Heard);

struct Pretend<'a>(&'a Heard);

impl Verifier for System<'_> {
	fn check(&mut self) -> Result<Hello> {
		hello::check()
	}

	fn verify(&mut self, words: &str) -> Result<Hello> {
		hello::verify(words, || {
			let mut again = false;
			while let Ok(said) = self.0.try_recv() {
				again |= matches!(said, Sent::Open(_));
			}
			again
		})
	}
}

impl Pretend<'_> {
	fn answer(&self) -> Hello {
		loop {
			match self.0.recv() {
				Ok(Sent::Reply(Some(Reply::Hello(state)))) => return state,
				Ok(Sent::Open(_)) => log("把 Windows Hello 的验证框切回前台"),
				Ok(Sent::Close) | Err(_) => return Hello::Canceled,
				Ok(_) => {}
			}
		}
	}
}

impl Verifier for Pretend<'_> {
	fn check(&mut self) -> Result<Hello> {
		Ok(self.answer())
	}

	fn verify(&mut self, words: &str) -> Result<Hello> {
		log(format_args!("Windows Hello 的验证框：{words}"));
		Ok(self.answer())
	}
}

/// 按设置定要做什么，要用 Windows Hello 的当场验证。
fn plan(errand: Errand, zone: &str, settings: &AppSettings, system: &mut impl Verifier) -> Result<Next> {
	let (stored, by_hello) = (settings.fence_lock_password.is_some(), settings.fence_lock_method == FenceLockMethod::WindowsHello);
	let change = || Next::Password {
		title: if stored { t::change_fence_password_title() } else { t::set_fence_password_title() },
		words: if by_hello { t::fence_password_backup() } else { t::fence_password_main() }.to_owned(),
		fresh: true,
	};
	let (title, message) = match errand {
		Errand::Unlock => (words::unlock_title(), words::unlock_message().to_owned()),
		Errand::Remove => (words::remove_title(), words::remove_message(zone)),
		Errand::Search => (t::peek_search_locked_label(), words::search_locked_verify().to_owned()),
		Errand::Prepare if !by_hello => {
			return Ok(if stored { Next::Done(true) } else { Next::Password { title: t::set_fence_password_title(), words: t::set_fence_password_first().to_owned(), fresh: true } });
		}
		Errand::Prepare => {
			let state = system.check()?;
			if state == Hello::Ready || stored {
				return Ok(Next::Done(true));
			}
			log(format_args!("上密码锁失败：解锁方式是 Windows Hello，但{}，也没有备用密码", words::hello(state)));
			return Ok(Next::Tell { title: t::cannot_lock_title(), words: words::cannot_lock(state) });
		}
		Errand::Method(FenceLockMethod::WindowsHello) => {
			let state = system.check()?;
			if state != Hello::Ready {
				return Ok(Next::Tell { title: t::hello_unavailable_title(), words: words::set_up_hint(state) });
			}
			let result = system.verify(t::hello_verify_to_switch())?;
			if result != Hello::Verified {
				log(format_args!("改用 Windows Hello 解锁没有完成：{}", words::hello(result)));
			}
			return Ok(Next::Done(result == Hello::Verified));
		}
		Errand::Method(FenceLockMethod::Password) => return Ok(if stored { Next::Done(true) } else { change() }),
		Errand::Change => return Ok(change()),
		Errand::Clear => {
			let words = if by_hello { words::clear_backup_message() } else { words::clear_password_message() }.to_owned();
			return Ok(if stored { Next::Password { title: t::clear_fence_password_title(), words, fresh: false } } else { Next::Done(false) });
		}
	};
	if !by_hello {
		return Ok(if stored { Next::Password { title, words: message, fresh: false } } else { Next::Done(false) });
	}
	let mut state = system.check()?;
	if state == Hello::Ready {
		state = system.verify(&message)?;
		log(format_args!("Windows Hello 验证：{}", words::hello(state)));
		// 用户自己取消，或者试了太多次，就是没有通过，不换成密码。
		if matches!(state, Hello::Verified | Hello::Canceled | Hello::Exhausted) {
			return Ok(Next::Done(state == Hello::Verified));
		}
	}
	log(format_args!("Windows Hello 用不了：{}，{}", words::hello(state), if stored { "改用备用密码" } else { "没有备用密码" }));
	Ok(if stored { Next::Password { title, words: words::use_backup(state), fresh: false } } else { Next::Tell { title, words: words::no_backup(state) } })
}

/// 出错时说什么。
fn trouble(errand: Errand, error: &str) -> (&'static str, String) {
	match errand {
		Errand::Unlock => (words::unlock_title(), words::verify_failed(error)),
		Errand::Search => (words::password_lock_title(), words::verify_failed(error)),
		Errand::Method(_) => (t::lock_method_title(), t::lock_method_change_failed(error)),
		Errand::Remove | Errand::Prepare | Errand::Change | Errand::Clear => (words::password_lock_title(), words::toggle_failed(error)),
	}
}

pub fn open(errand: Errand, zone: &str, settings: AppSettings, sandbox: bool, heard: Heard) -> Result<()> {
	let next = if sandbox { plan(errand, zone, &settings, &mut Pretend(&heard)) } else { plan(errand, zone, &settings, &mut System(&heard)) };
	let next = next.unwrap_or_else(|error| {
		log(format_args!("验证分区密码锁失败：{error}"));
		let (title, words) = trouble(errand, &error.message());
		Next::Tell { title, words }
	});
	let passed = match next {
		Next::Done(passed) => passed.then_some(None),
		Next::Tell { title, words } => {
			tell(title, &words, relay(heard))?;
			None
		}
		Next::Password { title, words, fresh } => {
			let app = Password { title, words, stored: settings.fence_lock_password, fresh, typed: Default::default(), wrong: None, capital: false, passed: None };
			window::focus_on(if app.stored.is_some() { words::password_current() } else { words::password_new() });
			window::run(app, Options { quiet: true, ..sized(400.0) }, relay(heard))?.passed
		}
	};
	if let Some(fresh) = passed {
		say(&Said::Do(Deed::Passed(fresh)));
	}
	Ok(())
}

/// 三个输入框：当前密码、新密码、再输一遍。
const CURRENT: usize = 0;
const NEW: usize = 1;
const CONFIRM: usize = 2;

struct Password {
	title: &'static str,
	words: String,
	/// 现在的密码的校验串，有就要先输对。
	stored: Option<String>,
	/// 设一个新密码，不只是验证。
	fresh: bool,
	typed: [String; 3],
	wrong: Option<&'static str>,
	/// 大写锁定开着。
	capital: bool,
	/// 通过了，设了新密码时带着它的校验串。
	passed: Option<Option<String>>,
}

fn name_of(index: usize) -> &'static str {
	[words::password_current(), words::password_new(), words::password_confirm()][index]
}

impl Password {
	/// 核对填的。不对的说出哪里不对，和要重填的是哪一个。
	fn check(&self) -> std::result::Result<Option<String>, (&'static str, usize)> {
		if let Some(stored) = &self.stored {
			let right = password::verify(&self.typed[CURRENT], stored).unwrap_or_else(|| {
				log("配置里分区密码锁的校验串格式不对");
				false
			});
			if !right {
				log("分区密码锁：密码输错");
				return Err((words::password_wrong(self.fresh), CURRENT));
			}
		}
		if !self.fresh {
			return Ok(None);
		}
		if self.typed[NEW].is_empty() {
			return Err((words::password_empty(), NEW));
		}
		if self.typed[NEW] != self.typed[CONFIRM] {
			return Err((words::password_mismatch(), CONFIRM));
		}
		Ok(Some(password::hash(&self.typed[NEW])))
	}

	fn answer(&mut self, button: usize) {
		if button == 0 {
			match self.check() {
				Ok(fresh) => self.passed = Some(fresh),
				Err((wrong, index)) => {
					self.wrong = Some(wrong);
					self.typed[index].clear();
					return window::focus_on(name_of(index));
				}
			}
		}
		window::close();
	}

	fn look_at_keys(&mut self) {
		self.capital = unsafe { GetKeyState(i32::from(VK_CAPITAL.0)) } & 1 != 0;
	}
}

impl App for Password {
	fn view(&self) -> Node<Self> {
		let edit = |index: usize| {
			field(Field { text: self.typed[index].clone(), lines: 1, secret: true, ..Default::default() }, move |w: &mut Self, text| w.typed[index] = text).named(name_of(index)).keyed(index as u64)
		};
		let label = |index: usize| text(name_of(index)).margin(0.0, if index == CURRENT { 4.0 } else { 12.0 }, 0.0, 4.0);
		let mut all = vec![heading(self.title).margin(0.0, 0.0, 0.0, 8.0), text(&self.words).line_height(21.0).margin(0.0, 0.0, 0.0, 12.0)];
		if self.stored.is_some() {
			// 只验证时不写「当前密码」，免得像是还有下一步。
			if self.fresh {
				all.push(label(CURRENT));
			}
			all.push(edit(CURRENT));
		}
		if self.fresh {
			all.extend([label(NEW), edit(NEW), label(CONFIRM), edit(CONFIRM)]);
		}
		if self.capital {
			all.push(text(t::caps_lock_on()).tone(Tone::Caution).margin(0.0, 8.0, 0.0, 0.0));
		}
		if let Some(wrong) = self.wrong {
			all.push(text(wrong).tone(Tone::Critical).margin(0.0, 8.0, 0.0, 0.0));
		}
		all.push(answers(&[text::ok().to_owned(), text::cancel().to_owned()], Self::answer));
		framed(all)
	}

	fn title(&self) -> String {
		self.title.to_owned()
	}

	fn activated(&mut self) {
		self.look_at_keys();
	}

	fn intercept(&mut self, _stroke: Stroke) -> bool {
		self.look_at_keys();
		false
	}

	fn heard(&mut self, what: Box<dyn Any + Send>) {
		follow(what.as_ref());
	}

	fn probed(&mut self, answer: String) {
		say(&Said::Probed(answer));
	}

	fn key(&mut self, stroke: Stroke) -> bool {
		let button = if stroke.is(VK_RETURN) { 0 } else { 1 };
		let known = button == 0 || stroke.is(VK_ESCAPE);
		if known {
			self.answer(button);
		}
		known
	}
}

#[cfg(test)]
mod tests {
	use super::*;

	/// 依次给出这些结果，用完了还问就是多问了。
	struct Script(Vec<Hello>);

	impl Verifier for Script {
		fn check(&mut self) -> Result<Hello> {
			Ok(self.0.remove(0))
		}

		fn verify(&mut self, _words: &str) -> Result<Hello> {
			Ok(self.0.remove(0))
		}
	}

	fn planned(errand: Errand, by_hello: bool, stored: bool, results: &[Hello]) -> Next {
		let mut settings = AppSettings::default();
		settings.fence_lock_method = if by_hello { FenceLockMethod::WindowsHello } else { FenceLockMethod::Password };
		settings.fence_lock_password = stored.then(|| "校验串".to_owned());
		let mut script = Script(results.to_vec());
		let next = plan(errand, "工作", &settings, &mut script).unwrap();
		assert!(script.0.is_empty(), "{errand:?} 少问了 {:?}", script.0);
		next
	}

	fn asks(next: &Next, wanted: &str, new: bool) -> bool {
		matches!(next, Next::Password { words, fresh, .. } if words == wanted && *fresh == new)
	}

	#[test]
	fn a_password_is_asked_for_when_that_is_the_method() {
		assert!(asks(&planned(Errand::Unlock, false, true, &[]), words::unlock_message(), false));
		assert!(asks(&planned(Errand::Remove, false, true, &[]), &words::remove_message("工作"), false));
		assert!(asks(&planned(Errand::Search, false, true, &[]), words::search_locked_verify(), false));
		assert_eq!(planned(Errand::Unlock, false, false, &[]), Next::Done(false));
	}

	#[test]
	fn hello_decides_and_the_password_only_steps_in_when_it_cannot() {
		use Hello::*;
		for (result, passed) in [(Verified, true), (Canceled, false), (Exhausted, false)] {
			assert_eq!(planned(Errand::Unlock, true, true, &[Ready, result]), Next::Done(passed));
		}
		assert!(asks(&planned(Errand::Unlock, true, true, &[Ready, Busy]), &words::use_backup(Busy), false));
		assert!(asks(&planned(Errand::Unlock, true, true, &[NotSetUp]), &words::use_backup(NotSetUp), false));
		assert_eq!(planned(Errand::Unlock, true, false, &[NoDevice]), Next::Tell { title: words::unlock_title(), words: words::no_backup(NoDevice) });
	}

	#[test]
	fn a_zone_is_only_locked_when_it_can_be_opened_again() {
		use Hello::*;
		assert!(asks(&planned(Errand::Prepare, false, false, &[]), t::set_fence_password_first(), true));
		assert_eq!(planned(Errand::Prepare, false, true, &[]), Next::Done(true));
		assert_eq!((planned(Errand::Prepare, true, false, &[Ready]), planned(Errand::Prepare, true, true, &[NotSetUp])), (Next::Done(true), Next::Done(true)));
		assert!(matches!(planned(Errand::Prepare, true, false, &[Disabled]), Next::Tell { .. }));
	}

	#[test]
	fn switching_the_method_proves_it_works_first() {
		use Hello::*;
		let to_hello = Errand::Method(FenceLockMethod::WindowsHello);
		assert_eq!((planned(to_hello, false, true, &[Ready, Verified]), planned(to_hello, false, true, &[Ready, Canceled])), (Next::Done(true), Next::Done(false)));
		assert!(matches!(planned(to_hello, false, true, &[NotSetUp]), Next::Tell { .. }));
		let to_password = Errand::Method(FenceLockMethod::Password);
		assert_eq!(planned(to_password, true, true, &[]), Next::Done(true));
		assert!(asks(&planned(to_password, true, false, &[]), t::fence_password_backup(), true));
	}

	#[test]
	fn the_password_is_changed_or_cleared_after_the_old_one() {
		assert!(asks(&planned(Errand::Change, false, true, &[]), t::fence_password_main(), true));
		assert!(asks(&planned(Errand::Change, true, false, &[]), t::fence_password_backup(), true));
		assert!(asks(&planned(Errand::Clear, false, true, &[]), words::clear_password_message(), false));
		assert!(asks(&planned(Errand::Clear, true, true, &[]), words::clear_backup_message(), false));
		assert_eq!(planned(Errand::Clear, false, false, &[]), Next::Done(false));
	}

	#[test]
	fn mistakes_point_at_the_box_to_fill_again() {
		let typed = |all: [&str; 3]| all.map(str::to_owned);
		let form = |stored: bool, fresh: bool, all: [&str; 3]| Password {
			title: "",
			words: String::new(),
			stored: stored.then(|| password::hash("旧的")),
			fresh,
			typed: typed(all),
			wrong: None,
			capital: false,
			passed: None,
		};
		assert_eq!(form(true, false, ["不对", "", ""]).check(), Err((words::password_wrong(false), CURRENT)));
		assert_eq!(form(true, false, ["旧的", "", ""]).check(), Ok(None));
		assert_eq!(form(true, true, ["不对", "甲", "甲"]).check(), Err((words::password_wrong(true), CURRENT)));
		assert_eq!(form(true, true, ["旧的", "", ""]).check(), Err((words::password_empty(), NEW)));
		assert_eq!(form(false, true, ["", "甲", "乙"]).check(), Err((words::password_mismatch(), CONFIRM)));
		let made = form(false, true, ["", "甲", "甲"]).check().unwrap().unwrap();
		assert_eq!(password::verify("甲", &made), Some(true));
	}
}
