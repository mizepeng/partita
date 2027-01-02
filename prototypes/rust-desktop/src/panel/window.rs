//! 设置窗口：左边一列导航，右边是各页。
//!
//! 流程与 WPF 版 `Views/SettingsWindow.xaml(.cs)` 一致，设置都是改完立即生效。

mod about;
mod appearance;
mod backup;
mod badges;
pub mod finder;
mod general;
mod preview;
mod rules;
mod search;
mod support;
mod update;

use std::any::Any;
use std::cell::OnceCell;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use windows::Win32::Graphics::DirectWrite::{DWRITE_FACTORY_TYPE_SHARED, DWriteCreateFactory, IDWriteFactory, IDWriteLocalizedStrings};
use windows::Win32::UI::Input::KeyboardAndMouse::{VK_DOWN, VK_ESCAPE, VK_F, VK_RETURN, VK_UP};
use windows::Win32::UI::Shell::ShellExecuteW;
use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
use windows::core::{BOOL, HSTRING, PCWSTR, Result, w};

use super::coat;
use super::parts::covering;
use super::sync::Sync;
use super::{Deed, Gone, Reply, Said, Sent, State, say, startup_line};
use crate::edition::Version;
use crate::hello::{self, Hello};
use crate::metrics::log;
use crate::settings::store::{Backup, Store};
use crate::settings::switch;
use crate::settings::{AppSettings, LanguagePreference};
use crate::text::settings::{self as t, Page};
use crate::text::{self, Language, find};
use crate::ui::window::{self, App, Fresh, Options, Poster, Stroke};
use crate::ui::*;
use crate::update::{Bulletin, Recall, Status, View};
use crate::{ask, autostart};

type N = Node<Window>;

/// 用文本框里的字改设置。
type Apply = Rc<dyn Fn(&mut Window, &str)>;
/// 点了对话框的第几个按钮。
type Answer = Rc<dyn Fn(&mut Window, usize)>;

/// 改到一半的文本框：现在的文字，和离开时怎么生效。
struct Draft {
	text: String,
	apply: Apply,
}

/// 盖在窗口上的对话框。
struct Dialog {
	title: String,
	text: String,
	buttons: Vec<String>,
	done: Answer,
}

pub struct Window {
	page: Page,
	settings: AppSettings,
	state: State,
	sync: Sync,
	poster: Option<Poster>,
	dialog: Option<Dialog>,
	drafts: BTreeMap<String, Draft>,
	store: Option<Store>,
	/// 自动检查时系统对话框的回答。
	replies: Vec<Option<Reply>>,
	icon: Option<Rc<Picture>>,
	/// 本机的字体：存进配置的名称和显示的名称，第一项是系统默认。
	fonts: OnceCell<Vec<(Option<String>, String)>>,
	/// 开机启动现在开着没有，还没查到时为空。
	startup: Option<bool>,
	/// Windows Hello 能不能用，或者没查成的原因，还没查到时为空。
	hello: Option<std::result::Result<Hello, String>>,
	backups: Vec<Backup>,
	/// 换版本前的整套备份。
	switches: Vec<switch::Backup>,
	rules: rules::Table,
	badges: badges::Survey,
	search: search::Search,
	finder: finder::Finder,
	previews: preview::Previews,
	credits: OnceCell<std::result::Result<Vec<about::Person>, String>>,
	support: support::Support,
	update: View,
	/// 换回经典版到了哪一步。
	back: View,
	/// 正在运行的这一版被召回了。
	recall: Option<Recall>,
	/// 已经问过要不要重启的几条原因。
	reasons: Vec<&'static str>,
}

/// 后台线程查到的开机启动的状态，或者没能改成的原因。
struct Startup(std::result::Result<bool, String>);

/// 后台线程查到的 Windows Hello 能不能用，或者没查成的原因。
struct Checked(std::result::Result<Hello, String>);

/// 窗口多大，最小多大。
const SIZE: (f32, f32) = (840.0, 620.0);
const LEAST: (f32, f32) = (700.0, 480.0);

pub fn open(page: Page, settings: AppSettings, state: State, listen: impl FnOnce(Poster)) -> Result<()> {
	let sync = Sync::new(&settings);
	let store = Store::new(&state.folder).inspect_err(|error| log(format_args!("打不开数据目录：{error}"))).ok();
	let support = support::Support::new(&state);
	let mut app = Window {
		page,
		settings,
		state,
		sync,
		poster: None,
		dialog: None,
		drafts: BTreeMap::new(),
		store,
		replies: Vec::new(),
		icon: super::brand::icon().inspect_err(|error| log(format_args!("取不到程序图标：{error}"))).ok(),
		fonts: OnceCell::new(),
		startup: None,
		hello: None,
		backups: Vec::new(),
		switches: Vec::new(),
		rules: rules::Table::default(),
		badges: badges::Survey::default(),
		search: search::Search::default(),
		finder: finder::Finder::default(),
		previews: preview::Previews::default(),
		credits: OnceCell::new(),
		support,
		update: View::default(),
		back: View::default(),
		recall: None,
		reasons: Vec::new(),
	};
	app.reasons = app.restart_reasons();
	window::run(app, Options { size: SIZE, least: LEAST, ..Default::default() }, move |poster| {
		poster.send(poster);
		listen(poster);
	})?;
	Ok(())
}

/// 本机的字体，按界面语言的名称排。界面语言没有名称的用另一种。
fn installed_fonts() -> Result<Vec<(String, String)>> {
	unsafe fn named(names: &IDWriteLocalizedStrings, locale: PCWSTR) -> Option<String> {
		let (mut index, mut found) = (0, BOOL(0));
		unsafe {
			names.FindLocaleName(locale, &mut index, &mut found).ok()?;
			if !found.as_bool() {
				return None;
			}
			let mut name = vec![0u16; names.GetStringLength(index).ok()? as usize + 1];
			names.GetString(index, &mut name).ok()?;
			Some(String::from_utf16_lossy(&name[..name.len() - 1]))
		}
	}
	let mut fonts = Vec::new();
	unsafe {
		let factory: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?;
		let mut collection = None;
		factory.GetSystemFontCollection(&mut collection, false)?;
		let collection = collection.expect("系统报告成功却没有返回字体");
		for i in 0..collection.GetFontFamilyCount() {
			let names = collection.GetFontFamily(i)?.GetFamilyNames()?;
			let (chinese, english) = (named(&names, w!("zh-cn")), named(&names, w!("en-us")));
			let Some(source) = english.clone().or_else(|| chinese.clone()) else {
				continue;
			};
			let shown = if text::language() == Language::Chinese { chinese.or(english) } else { english.or(chinese) };
			fonts.push((source.clone(), shown.unwrap_or(source)));
		}
	}
	fonts.sort_by(|a, b| crate::files::compare_names(&a.1, &b.1));
	fonts.dedup_by(|a, b| text::same(&a.0, &b.0));
	Ok(fonts)
}

/// 配置里的选择对应哪种界面语言。
fn resolve(language: LanguagePreference) -> Language {
	match language {
		LanguagePreference::FollowSystem => text::system_language(),
		LanguagePreference::Chinese => Language::Chinese,
		LanguagePreference::English => Language::English,
	}
}

impl Window {
	/// 改配置，马上生效。
	fn change(&mut self, change: impl FnOnce(&mut AppSettings)) {
		change(&mut self.settings);
		self.publish();
	}

	/// 把还没说过的改动交给主程序。
	fn publish(&mut self) {
		if let Some((number, changes)) = self.sync.changes(&self.settings) {
			say(&Said::Set(number, changes));
		}
		self.refit();
	}

	/// 窗口自己的外衣跟着配置变。
	fn refit(&self) {
		if coat::measure(&self.settings, &self.state) {
			window::restyle();
		}
	}

	fn deed(&mut self, deed: Deed) {
		self.settle();
		say(&Said::Do(deed));
	}

	/// 改到一半的文本框都生效。
	fn settle(&mut self) {
		while let Some((_, draft)) = self.drafts.pop_first() {
			(draft.apply)(self, &draft.text);
		}
		self.publish();
	}

	/// 在窗口里弹一个对话框，点了哪个就做什么。最后一个按钮也是按 Esc 的回答。
	fn ask(&mut self, title: impl Into<String>, words: impl Into<String>, buttons: &[&str], done: impl Fn(&mut Self, usize) + 'static) {
		self.dialog = Some(Dialog { title: title.into(), text: words.into(), buttons: buttons.iter().map(|b| (*b).to_owned()).collect(), done: Rc::new(done) });
	}

	fn tell(&mut self, title: impl Into<String>, words: impl Into<String>) {
		self.ask(title, words, &[text::ok()], |_, _| {});
	}

	/// 点第一个按钮才做。
	fn confirm(&mut self, title: impl Into<String>, words: impl Into<String>, yes: &str, act: impl Fn(&mut Self) + 'static) {
		self.ask(title, words, &[yes, text::cancel()], move |w, i| {
			if i == 0 {
				act(w);
			}
		});
	}

	fn answer(&mut self, button: usize) {
		if let Some(dialog) = self.dialog.take() {
			(dialog.done)(self, button);
		}
	}

	/// 按了回车或者离开才生效的文本框。`apply` 不认的话，下次就又显示原来的值。
	fn late(&self, key: impl Into<String>, name: &str, value: &str, apply: impl Fn(&mut Self, &str) + 'static) -> N {
		self.late_field(key, name, Field { text: value.to_owned(), lines: 1, ..Default::default() }, apply)
	}

	fn late_field(&self, key: impl Into<String>, name: &str, mut shown: Field, apply: impl Fn(&mut Self, &str) + 'static) -> N {
		let (key, apply): (String, Apply) = (key.into(), Rc::new(apply));
		if let Some(draft) = self.drafts.get(&key) {
			shown.text.clone_from(&draft.text);
		}
		let done = {
			let key = key.clone();
			move |w: &mut Self| {
				if let Some(draft) = w.drafts.remove(&key) {
					(draft.apply)(w, &draft.text);
				}
			}
		};
		field(shown, move |w: &mut Self, text| _ = w.drafts.insert(key.clone(), Draft { text, apply: apply.clone() })).entered(done.clone()).left(done).named(name)
	}

	/// 弹系统的对话框。自动检查时不真的弹，用准备好的回答。
	fn system(&mut self, show: impl FnOnce() -> Option<Reply>) -> Option<Reply> {
		if self.state.sandbox {
			return if self.replies.is_empty() { None } else { self.replies.remove(0) };
		}
		show()
	}

	fn pick_color(&mut self, start: Option<[f32; 4]>) -> Option<[f32; 4]> {
		let start = start.unwrap_or_default();
		let start = [0, 1, 2].map(|i| (start[i] * 255.0).round() as u8);
		match self.system(|| ask::color(Some(window::handle()), start).map(Reply::Color)) {
			Some(Reply::Color([r, g, b])) => Some([r, g, b, 255].map(|v| f32::from(v) / 255.0)),
			_ => None,
		}
	}

	fn pick_path(&mut self, file: &ask::File) -> Option<PathBuf> {
		match self.system(|| ask::file(Some(window::handle()), file).unwrap_or_default().map(Reply::Path)) {
			Some(Reply::Path(path)) => Some(path),
			_ => None,
		}
	}

	/// 打开文件夹、文件或者网址，返回打开了没有。
	fn open(&self, target: &str) -> bool {
		self.open_with(target, "")
	}

	fn open_with(&self, target: &str, arguments: &str) -> bool {
		if self.state.sandbox {
			say(&Said::Opened(format!("{target} {arguments}").trim_end().to_owned()));
			return true;
		}
		let result = unsafe { ShellExecuteW(Some(window::handle()), w!("open"), &HSTRING::from(target), &HSTRING::from(arguments), None, SW_SHOWNORMAL) };
		if result.0 as usize <= 32 {
			log(format_args!("打不开 {target}：{}", result.0 as usize));
			return false;
		}
		true
	}

	fn go(&mut self, page: Page) {
		self.settle();
		self.finder.clear();
		if self.page != page {
			self.page = page;
			self.show_support();
			window::to_top();
			// 导航放不下时，选中的一项要看得到。
			window::reveal(page.name());
		}
		self.arrive();
	}

	/// 到了一页，或者又切回窗口：这一页要看的情况重新读一遍。
	fn arrive(&mut self) {
		match self.page {
			Page::General => {
				self.scan_search();
				self.look_for_tools();
			}
			Page::Backup => self.list_backups(),
			Page::Rules => self.read_categories(),
			Page::Overlays => self.look_for_handlers(),
			Page::Privacy => self.ask_hello(),
			_ => {}
		}
	}

	/// 改过的设置里，要重启才完全生效的几项。
	fn restart_reasons(&self) -> Vec<&'static str> {
		let mut reasons = Vec::new();
		if self.state.hardware != self.settings.hardware_acceleration {
			reasons.push(t::restart_reason_rendering());
		}
		if resolve(self.settings.language) != text::language() {
			reasons.push(t::restart_reason_language());
		}
		reasons
	}

	/// 去后台查开机启动开着没有。`wanted` 有值时先改成它。试用时只查不改：开机启动归正式版管，恢复默认也不能登记试用的程序。
	fn ask_startup(&self, wanted: Option<bool>) {
		let wanted = wanted.filter(|_| !crate::trial::active());
		let (Some(poster), arguments, sandbox) = (self.poster, self.state.arguments.clone(), self.state.sandbox) else {
			return;
		};
		std::thread::spawn(move || {
			use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx};
			let _ = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
			let changed = match wanted {
				Some(on) if sandbox => {
					say(&Said::Opened(startup_line(on)));
					return poster.send(Startup(Ok(on)));
				}
				Some(on) => autostart::set(on, &arguments),
				None => Ok(()),
			};
			poster.send(Startup(changed.map(|()| autostart::is_on()).map_err(|e| e.message())));
		});
	}

	/// 去后台查 Windows Hello 能不能用，不弹任何界面。
	fn ask_hello(&mut self) {
		let Some(poster) = self.poster else {
			return;
		};
		if self.state.sandbox {
			// 自动检查没有交代的，当作能用。
			let next = self.replies.iter().position(|r| matches!(r, Some(Reply::Hello(_)))).and_then(|i| self.replies.remove(i));
			self.hello = Some(Ok(if let Some(Reply::Hello(state)) = next { state } else { Hello::Ready }));
			return;
		}
		std::thread::spawn(move || {
			use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx};
			let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
			poster.send(Checked(hello::check().map_err(|e| e.message())));
		});
	}

	/// 主程序说的话。
	fn hear(&mut self, sent: Sent) {
		match sent {
			Sent::State { settings, state, heard } => {
				self.publish();
				self.settings = self.sync.merge(*settings, heard);
				self.state = state;
				self.refit();
			}
			Sent::Open(page) => {
				if let Some(page) = page {
					self.go(page);
				}
				window::come_forward();
			}
			Sent::Update(bulletin) => {
				let Bulletin { update, back, recall } = *bulletin;
				let found = back.status == Status::Available && self.back.status != Status::Available;
				(self.update, self.back, self.recall) = (update, back, recall);
				if found {
					self.explain_switch();
				}
			}
			Sent::Reply(reply) => self.replies.push(reply),
			Sent::Close => {
				self.settle();
				window::close();
			}
			Sent::Start { .. } | Sent::Unfinished | Sent::Probe(_) => {}
		}
	}

	fn side(&self) -> N {
		let brand = row(vec![
			self.icon.as_ref().map_or_else(nothing, |icon| picture(icon.clone(), 30.0, 30.0)).at(Align::Center),
			text(text::product()).size(18.0).bold().unwrapped().margin(10.0, 0.0, 0.0, 0.0).at(Align::Center),
		]);
		let pages = Page::ALL.map(|page| {
			let on = page == self.page;
			let name = stack(vec![text(page.name()).unwrapped().at(Align::Center)]);
			press(row(vec![name.at(Align::Center)]), move |w: &mut Self| w.go(page)).back(Back::Item(on)).corner(window::card_corner()).padding(12.0, 0.0, 12.0, 0.0).tall(41.0).margin(0.0, 1.0, 16.0, 1.0).named(page.name())
		});
		let list = scroll(column(pages.into())).growing();
		column(vec![brand.margin(8.0, 0.0, 0.0, 18.0), self.find_box(), self.results().unwrap_or(list), self.support_button()]).padding(12.0, 18.0, 0.0, 16.0).fixed(210.0).at(Align::Stretch)
	}

	/// 「关于」页里写着版本的那一行。
	fn version_place(&self) -> String {
		t::version_label(&Version::own().to_string())
	}

	fn contents(&self) -> Vec<N> {
		match self.page {
			Page::General => self.general(),
			Page::Desktop => self.desktop(),
			Page::Zones => self.zones(),
			Page::Appearance => self.appearance(),
			Page::Privacy => self.privacy(),
			Page::Overlays => self.overlays(),
			Page::Rules => self.rules_page(),
			Page::Backup => self.backup(),
			Page::Reset => self.reset(),
			Page::Help => self.help(),
			Page::Credits => self.credits_page(),
			Page::About => self.about(),
		}
	}

	/// 盖在上面的对话框。
	fn covering(&self) -> N {
		self.dialog.as_ref().map_or_else(nothing, |d| covering(&d.title, &d.text, &d.buttons, |w: &mut Self, i| w.answer(i)))
	}
}

impl App for Window {
	fn view(&self) -> N {
		let page = column(self.contents()).padding(18.0, 14.0, 28.0, 28.0);
		stack(vec![row(vec![self.side(), scroll(page).fill().at(Align::Stretch)]), self.covering()])
	}

	fn title(&self) -> String {
		t::settings_title().to_owned()
	}

	fn heard(&mut self, what: Box<dyn Any + Send>) {
		let what = match what.downcast::<Sent>() {
			Ok(sent) => return self.hear(*sent),
			Err(what) => what,
		};
		if what.is::<Gone>() {
			return window::close();
		}
		if let Some(&poster) = what.downcast_ref::<Poster>() {
			self.poster = Some(poster);
			self.ask_startup(None);
			self.show_support();
			window::reveal(self.page.name());
			return self.arrive();
		}
		let what = match what.downcast::<Startup>() {
			Ok(startup) => {
				match startup.0 {
					Ok(on) => self.startup = Some(on),
					Err(error) => {
						self.tell(text::autostart_title(), error);
						self.ask_startup(None);
					}
				}
				return;
			}
			Err(what) => what,
		};
		let what = match what.downcast::<Checked>() {
			Ok(checked) => {
				if let Err(error) = &checked.0 {
					log(format_args!("检查 Windows Hello 能不能用失败：{error}"));
				}
				return self.hello = Some(checked.0);
			}
			Err(what) => what,
		};
		let what = match what.downcast::<Vec<crate::badges::Installed>>() {
			Ok(found) => return self.found_handlers(*found),
			Err(what) => what,
		};
		let what = match what.downcast::<search::Scanned>() {
			Ok(scanned) => return self.scanned(*scanned),
			Err(what) => what,
		};
		let what = match what.downcast::<preview::Found>() {
			Ok(found) => return self.found_tools(*found),
			Err(what) => what,
		};
		let what = match what.downcast::<preview::Installed>() {
			Ok(installed) => return self.installed_pulse(*installed),
			Err(what) => what,
		};
		match what.downcast::<search::Acted>() {
			Ok(acted) => self.acted(*acted),
			Err(what) if what.is::<search::Indexed>() => self.indexed(),
			Err(_) => {}
		}
	}

	fn probed(&mut self, answer: String) {
		say(&Said::Probed(answer));
	}

	fn activated(&mut self) {
		self.arrive();
	}

	fn moving(&self) -> bool {
		self.support_moving() || self.checking_updates()
	}

	fn fresh(&mut self) -> Fresh {
		if self.support.card.growing() { Fresh::Layout } else { Fresh::Draw }
	}

	fn recording(&mut self, on: bool) {
		self.finder.recording = on;
		say(&Said::Do(Deed::Recording(on)));
	}

	fn focused(&mut self, name: &str) -> bool {
		self.focus_moved(name)
	}

	fn selected(&mut self, name: &str) -> bool {
		self.result_selected(name)
	}

	fn ringed(&self) -> Option<&str> {
		self.finder.ringed()
	}

	fn describe(&self) -> String {
		self.finder.guidance().map_or_else(String::new, |hint| format!("提示：{hint}"))
	}

	fn due(&self) -> Option<f64> {
		self.finder.due()
	}

	fn tick(&mut self) {
		self.finder.tick();
	}

	fn intercept(&mut self, stroke: Stroke) -> bool {
		self.find_key(stroke)
	}

	/// 有新的原因要重启才完全生效时，先问一句。
	fn closing(&mut self) -> bool {
		if self.dialog.is_some() {
			return false;
		}
		self.settle();
		let reasons = self.restart_reasons();
		if reasons.iter().all(|r| self.reasons.contains(r)) {
			return true;
		}
		self.reasons.clone_from(&reasons);
		self.ask(t::restart_app_title(), t::restart_app_message(&reasons), &[t::restart_app_now(), t::restart_app_later()], |w, i| {
			if i == 0 {
				w.deed(Deed::Restart);
			}
			window::close();
		});
		false
	}

	fn key(&mut self, stroke: Stroke) -> bool {
		let Some(dialog) = &self.dialog else {
			return self.result_key(stroke);
		};
		let last = dialog.buttons.len() - 1;
		if stroke.is(VK_RETURN) {
			self.answer(0);
		} else if stroke.is(VK_ESCAPE) {
			self.answer(last);
		} else {
			return false;
		}
		true
	}
}

/// 打开对话框以前停在哪个文件夹。
fn documents() -> Option<PathBuf> {
	std::env::var_os("USERPROFILE").map(|home| Path::new(&home).join("Documents")).filter(|p| p.is_dir())
}
