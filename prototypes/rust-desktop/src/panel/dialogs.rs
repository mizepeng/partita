//! 几个小对话框：说一件事、调一个分区的不透明度、填智能分区的条件。都和 WPF 版 `Views/*Dialog.xaml(.cs)` 一样。

use std::any::Any;
use std::path::{Path, PathBuf};

use windows::Win32::UI::Input::KeyboardAndMouse::{VK_ESCAPE, VK_RETURN};
use windows::core::Result;

use super::brand::Staff;
use super::parts::{answers, measured, passage};
use super::{Conditions, Deed, Gone, Reply, Said, Sent, say};
use crate::ask;
use crate::settings::rules::SmartFilter;
use crate::text::settings as t;
use crate::text::{self, Language};
use crate::ui::theme::Tone;
use crate::ui::window::{self, App, Options, Poster, Probe, Stroke};
use crate::ui::*;

/// 对话框的标题。
pub(super) fn heading<T>(words: &str) -> Node<T> {
	text(words).size(18.0).bold().margin(0.0, 0.0, 0.0, 12.0)
}

pub(super) fn framed<T>(children: Vec<Node<T>>) -> Node<T> {
	column(children).padding(24.0, 20.0, 24.0, 20.0)
}

/// 高按内容来的窗口。
pub(super) fn sized(width: f32) -> Options {
	Options { size: (width, 0.0), topmost: true, ..Default::default() }
}

/// 说一件事，或者问一句。
struct Message {
	title: String,
	text: String,
	buttons: Vec<String>,
	chosen: Option<usize>,
	/// 上面的程序图标和五线谱，只有欢迎语有。
	staff: Option<Staff>,
	/// 由主程序的面板打开，自动检查问的结果写给它。问句的标准输出里只能有回答。
	reports: bool,
}

impl Message {
	fn choose(&mut self, button: usize) {
		self.chosen = Some(button);
		window::close();
	}
}

/// 弹出来等用户点，返回点了第几个，直接关掉是空的。`probe` 是自动测试，自己按一下回车。
pub fn message(title: &str, words: &str, buttons: &[String], probe: bool) -> Result<Option<usize>> {
	let app = Message { title: title.to_owned(), text: words.to_owned(), buttons: buttons.to_vec(), chosen: None, staff: None, reports: false };
	let started = move |poster: Poster| {
		if probe {
			poster.send(Probe::Press(Stroke { code: VK_RETURN.0, ..Default::default() }));
		}
	};
	window::run(app, sized(480.0), started).map(|app| app.chosen)
}

/// 说一件事，主程序可以随时要它关掉。
pub(super) fn tell(title: &str, words: &str, listen: impl FnOnce(Poster)) -> Result<()> {
	let app = Message { title: title.to_owned(), text: words.to_owned(), buttons: vec![text::ok().to_owned()], chosen: None, staff: None, reports: true };
	window::run(app, sized(480.0), listen).map(|_| ())
}

/// 第一次运行的欢迎语，直接关掉和点最后一个按钮一样。`sketch` 是自动检查，存一张画面再按 Esc。
pub fn welcome(title: &str, words: &str, buttons: &[String], sketch: Option<PathBuf>) -> Result<usize> {
	let app = Message { title: title.to_owned(), text: words.to_owned(), buttons: buttons.to_vec(), chosen: None, staff: Some(Staff::new()), reports: false };
	let started = move |poster: Poster| {
		if let Some(path) = sketch {
			std::thread::spawn(move || {
				// 等音符动起来。
				std::thread::sleep(std::time::Duration::from_millis(1500));
				poster.send(Probe::Sketch(path));
				poster.send(Probe::Press(Stroke { code: VK_ESCAPE.0, ..Default::default() }));
			});
		}
	};
	window::run(app, sized(480.0), started).map(|app| app.chosen.unwrap_or(buttons.len() - 1))
}

impl App for Message {
	fn view(&self) -> Node<Self> {
		// 最多显示 20 行，再长就在里面滚动。滚动条落在右边的留白里，不压着字。
		let body = scroll(passage(&self.text).padding(0.0, 0.0, 16.0, 0.0)).margin(0.0, 0.0, -16.0, 0.0).at_most(f32::INFINITY, 420.0).growing();
		framed(vec![self.staff.as_ref().map_or_else(nothing, Staff::header), heading(&self.title), body, answers(&self.buttons, Self::choose)])
	}

	fn title(&self) -> String {
		self.title.clone()
	}

	fn heard(&mut self, what: Box<dyn Any + Send>) {
		follow(what.as_ref());
	}

	fn probed(&mut self, answer: String) {
		if self.reports {
			say(&Said::Probed(answer));
		}
	}

	fn moving(&self) -> bool {
		self.staff.as_ref().is_some_and(|s| s.moving)
	}

	fn key(&mut self, stroke: Stroke) -> bool {
		if stroke.is(VK_RETURN) {
			self.choose(0);
		} else if stroke.is(VK_ESCAPE) {
			self.choose(self.buttons.len() - 1);
		} else {
			return false;
		}
		true
	}
}

/// 用滑块调一个分区的不透明度，拖动时分区跟着变。
struct Opacity {
	percent: f64,
}

pub fn opacity(start: f64, listen: impl FnOnce(Poster)) -> Result<()> {
	window::focus_on(t::opacity_dialog_title());
	window::run(Opacity { percent: (start.clamp(0.0, 1.0) * 100.0).round() }, Options { quiet: true, ..sized(420.0) }, listen).map(|_| ())
}

impl Opacity {
	fn answer(&mut self, button: usize) {
		if button == 0 {
			say(&Said::Do(Deed::Opacity(self.percent / 100.0, true)));
		}
		window::close();
	}
}

impl App for Opacity {
	fn view(&self) -> Node<Self> {
		let slider = slider(0.0, 100.0, 1.0, self.percent, |w: &mut Self, (percent, _)| {
			if w.percent != percent {
				w.percent = percent;
				say(&Said::Do(Deed::Opacity(percent / 100.0, false)));
			}
		});
		framed(vec![
			heading(t::opacity_dialog_title()),
			text(t::opacity_dialog_hint()).margin(0.0, 0.0, 0.0, 8.0),
			measured(slider.named(t::opacity_dialog_title()), format!("{:.0}%", self.percent), 52.0),
			answers(&[text::ok().to_owned(), text::cancel().to_owned()], Self::answer),
		])
	}

	fn title(&self) -> String {
		t::opacity_dialog_title().to_owned()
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

/// 主程序要它关，或者又打开一次。
pub(super) fn follow(what: &(dyn Any + Send)) {
	match what.downcast_ref::<Sent>() {
		Some(Sent::Close) => window::close(),
		Some(Sent::Open(_)) => window::come_forward(),
		_ if what.is::<Gone>() => window::close(),
		_ => {}
	}
}

/// 新建智能分区，或者改它的条件。每一栏都是还没检查过的文字。
struct Smart {
	new: bool,
	title: String,
	folder: String,
	days: String,
	extensions: String,
	names: String,
	least: String,
	most: String,
	subfolders: bool,
	error: Option<String>,
	/// 桌面是哪几个文件夹，不能选它们。
	desktops: Vec<PathBuf>,
	filter: SmartFilter,
	/// 自动检查时，选文件夹的对话框的回答。
	sandbox: bool,
	replies: Vec<Option<Reply>>,
}

pub fn smart(form: Conditions, new: bool, desktops: Vec<PathBuf>, sandbox: bool, listen: impl FnOnce(Poster)) -> Result<()> {
	window::focus_on(t::smart_dialog_name());
	window::run(Smart::new(form, new, desktops, sandbox), sized(520.0), listen).map(|_| ())
}

/// 空的是不限，不是数或者小于 0 的不认。
fn megabytes(text: &str) -> std::result::Result<Option<f64>, ()> {
	match text.trim() {
		"" => Ok(None),
		text => text.parse().ok().filter(|v: &f64| v.is_finite() && *v >= 0.0).map(Some).ok_or(()),
	}
}

fn same_folder(a: &str, b: &Path) -> bool {
	let clean = |p: &str| p.trim_end_matches(['\\', '/']).to_owned();
	text::same(&clean(a), &clean(&b.to_string_lossy()))
}

impl Smart {
	fn new(form: Conditions, new: bool, desktops: Vec<PathBuf>, sandbox: bool) -> Self {
		let number = |v: Option<f64>| v.map_or_else(String::new, |v| v.to_string());
		let filter = form.filter;
		Self {
			new,
			title: form.title,
			folder: form.folder,
			days: filter.modified_within_days.map_or_else(String::new, |d| d.to_string()),
			extensions: filter.extensions.clone(),
			names: filter.name_patterns.clone(),
			least: number(filter.min_size_mb),
			most: number(filter.max_size_mb),
			subfolders: filter.filter_subfolders,
			error: None,
			desktops,
			filter,
			sandbox,
			replies: Vec::new(),
		}
	}

	/// 检查填的内容，有问题时说是什么。
	fn check(&self) -> std::result::Result<Conditions, String> {
		let title = self.title.trim();
		if title.is_empty() {
			return Err(t::smart_dialog_need_name().to_owned());
		}
		let folder = self.folder.trim();
		if !Path::new(folder).is_dir() {
			return Err(t::smart_dialog_folder_missing(folder));
		}
		if self.desktops.iter().any(|d| same_folder(folder, d)) {
			return Err(t::smart_dialog_no_desktop().to_owned());
		}
		let days = match self.days.trim() {
			"" => None,
			days => Some(days).filter(|d| d.bytes().all(|b| b.is_ascii_digit())).and_then(|d| d.parse().ok()).filter(|d| *d > 0).map(Some).ok_or_else(|| t::smart_dialog_bad_days().to_owned())?,
		};
		let (Ok(least), Ok(most)) = (megabytes(&self.least), megabytes(&self.most)) else {
			return Err(t::smart_dialog_bad_size().to_owned());
		};
		if least.zip(most).is_some_and(|(least, most)| least >= most) {
			return Err(t::smart_dialog_bad_range().to_owned());
		}
		let filter = SmartFilter {
			modified_within_days: days,
			extensions: self.extensions.trim().to_owned(),
			name_patterns: self.names.trim().to_owned(),
			min_size_mb: least,
			max_size_mb: most,
			filter_subfolders: self.subfolders,
			..self.filter.clone()
		};
		Ok(Conditions { title: title.to_owned(), folder: folder.to_owned(), filter })
	}

	fn answer(&mut self, button: usize) {
		if button == 0 {
			match self.check() {
				Ok(form) => say(&Said::Do(Deed::Smart(Box::new(form)))),
				Err(error) => return self.error = Some(error),
			}
		}
		window::close();
	}

	fn browse(&mut self) {
		let picked = if self.sandbox {
			match if self.replies.is_empty() { None } else { self.replies.remove(0) } {
				Some(Reply::Path(path)) => Some(path.to_string_lossy().into_owned()),
				_ => None,
			}
		} else {
			let start = Some(self.folder.trim()).filter(|f| Path::new(f).is_dir());
			ask::folder(Some(window::handle()), t::smart_dialog_pick_folder(), start).unwrap_or_default()
		};
		if let Some(folder) = picked {
			self.folder = folder;
		}
	}
}

impl App for Smart {
	fn view(&self) -> Node<Self> {
		type Pick = fn(&mut Smart) -> &mut String;
		let left = if text::language() == Language::Chinese { 72.0 } else { 92.0 };
		let edit = |name: &str, now: &str, pick: Pick| field(Field { text: now.to_owned(), lines: 1, ..Default::default() }, move |w: &mut Self, text| *pick(w) = text).named(name);
		let line = |name: &str, content: Node<Self>| row(vec![text(name).fixed(left).margin(0.0, 0.0, 12.0, 0.0).at(Align::Center), content.fill()]).margin(0.0, 0.0, 0.0, 8.0);
		let word = |word: &str| text(word).unwrapped().at(Align::Center);
		let folder = row(vec![
			edit(t::smart_dialog_folder(), &self.folder, |w| &mut w.folder).fill(),
			button(t::browse(), Self::browse).margin(8.0, 0.0, 0.0, 0.0).at(Align::Center),
		]);
		let days = row(vec![
			word(t::smart_dialog_within_prefix()),
			edit(t::smart_dialog_modified(), &self.days, |w| &mut w.days).fixed(72.0).margin(8.0, 0.0, 8.0, 0.0),
			word(t::smart_dialog_within_suffix()),
		]);
		let size = row(vec![
			word(t::smart_dialog_larger_than()),
			edit(t::smart_dialog_larger_than(), &self.least, |w| &mut w.least).fixed(80.0).margin(8.0, 0.0, 8.0, 0.0),
			word(t::smart_dialog_smaller_than()),
			edit(t::smart_dialog_smaller_than(), &self.most, |w| &mut w.most).fixed(80.0).margin(8.0, 0.0, 8.0, 0.0),
			word("MB"),
		]);
		let hint = |words: &str| text(words).size(12.0).faint(0.7);
		let subfolders = check(self.subfolders, column(vec![text(t::smart_dialog_subfolders()), hint(t::smart_dialog_subfolders_hint())]), |w: &mut Self| w.subfolders = !w.subfolders);
		framed(vec![
			heading(t::smart_dialog_title(self.new)).margin(0.0, 0.0, 0.0, 4.0),
			hint(t::smart_dialog_hint()).margin(0.0, 0.0, 0.0, 16.0),
			line(t::smart_dialog_name(), edit(t::smart_dialog_name(), &self.title, |w| &mut w.title)),
			line(t::smart_dialog_folder(), folder),
			line(t::smart_dialog_modified(), days),
			line(t::smart_dialog_extensions(), edit(t::smart_dialog_extensions(), &self.extensions, |w| &mut w.extensions).tip(t::smart_dialog_extensions_tip())),
			line(t::smart_dialog_names(), edit(t::smart_dialog_names(), &self.names, |w| &mut w.names).tip(t::smart_dialog_names_tip())),
			line(t::smart_dialog_size(), size),
			subfolders.named(t::smart_dialog_subfolders()).margin(0.0, 4.0, 0.0, 0.0),
			self.error.as_ref().map_or_else(nothing, |error| text(error).tone(Tone::Critical).margin(0.0, 12.0, 0.0, 0.0)),
			answers(&[t::smart_dialog_ok(self.new).to_owned(), text::cancel().to_owned()], Self::answer),
		])
	}

	fn title(&self) -> String {
		t::smart_dialog_title(self.new).to_owned()
	}

	fn heard(&mut self, what: Box<dyn Any + Send>) {
		if let Some(Sent::Reply(reply)) = what.downcast_ref::<Sent>() {
			self.replies.push(reply.clone());
		}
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

	fn form() -> Smart {
		let folder = std::env::temp_dir().to_string_lossy().into_owned();
		let filter = SmartFilter { modified_within_days: Some(7), min_size_mb: Some(1.5), ..Default::default() };
		Smart::new(Conditions { title: "新的".into(), folder, filter }, true, vec![PathBuf::from("C:/桌面")], true)
	}

	#[test]
	fn conditions_survive_the_dialog() {
		let form = form();
		assert_eq!((form.days.as_str(), form.least.as_str(), form.most.as_str()), ("7", "1.5", ""));
		let read = form.check().unwrap();
		assert_eq!((read.filter.modified_within_days, read.filter.min_size_mb, read.filter.max_size_mb), (Some(7), Some(1.5), None));
	}

	#[test]
	fn mistakes_are_explained_in_order() {
		let said = |edit: fn(&mut Smart)| {
			let mut form = form();
			edit(&mut form);
			form.check().unwrap_err()
		};
		assert_eq!(said(|f| (f.title, f.days) = ("  ".into(), "x".into())), t::smart_dialog_need_name());
		assert_eq!(said(|f| f.folder = "C:/没有这个/文件夹".into()), t::smart_dialog_folder_missing("C:/没有这个/文件夹"));
		assert_eq!(said(|f| f.desktops = vec![PathBuf::from(f.folder.trim_end_matches('\\').to_uppercase())]), t::smart_dialog_no_desktop());
		for days in ["0", "-1", "1.5", "+3", "七"] {
			let mut form = form();
			form.days = days.into();
			assert_eq!(form.check().unwrap_err(), t::smart_dialog_bad_days(), "{days}");
		}
		assert_eq!(said(|f| f.least = "-1".into()), t::smart_dialog_bad_size());
		assert_eq!(said(|f| f.most = "NaN".into()), t::smart_dialog_bad_size());
		assert_eq!(said(|f| f.most = "1.5".into()), t::smart_dialog_bad_range());
	}

	#[test]
	fn empty_fields_mean_no_limit() {
		let mut form = form();
		(form.days, form.least) = (String::new(), " ".into());
		let filter = form.check().unwrap().filter;
		assert_eq!((filter.modified_within_days, filter.min_size_mb), (None, None));
	}
}
