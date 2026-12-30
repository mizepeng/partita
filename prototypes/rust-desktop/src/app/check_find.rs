//! 在隔离桌面上检查设置窗口里的搜索：目录里的每一项都要能跳到，圈着的控件要看得见。跳转不改设置，也不碰用户自己装的 Everything。

use super::check::*;
use super::check_settings::{finds, look, now as current, probe, shows, tap};
use super::*;
use crate::panel::Sent;
use crate::settings::{AppSettings, BackgroundEffect, OverlayMode, PreviewProvider};
use crate::text::find;
use crate::text::settings::{self as t, Page};
use crate::ui::window::{Probe, Stroke};

pub fn prepare_find(root: &Path) -> Result<Takeover> {
	prepare_with(root, false, |_| {})
}

/// 逐项跳转走到哪了。
#[derive(Default)]
struct Tour {
	at: usize,
	/// 这一项之前有多少条回答。
	before: usize,
	waiting: bool,
	hints: usize,
	bad: Vec<String>,
}

thread_local! {
	static TOUR: RefCell<Tour> = RefCell::default();
	static BEFORE: RefCell<String> = const { RefCell::new(String::new()) };
}

fn written(app: &App) -> String {
	serde_json::to_string(current(app)).unwrap_or_default()
}

fn press(app: &App, code: u16, control: bool) {
	app.tell_panel(Sent::Probe(Probe::Press(Stroke { code, control, ..Default::default() })));
}

fn write(app: &mut App, words: &str) -> Result<()> {
	probe(app, Probe::Write(find::title().to_owned(), words.to_owned()))?;
	app.tell_panel(Sent::Probe(Probe::Look));
	Ok(())
}

/// 圈着的那一行，没有圈着的就是空的。
fn ring(look: &str) -> &str {
	look.lines().find_map(|l| l.strip_prefix("圈着：")).unwrap_or_default()
}

/// 最后一次看到的样子。
fn seen(app: &App) -> &str {
	app.replies.iter().rev().find(|r| r.contains('\n')).map_or("", |r| r)
}

/// 看到的样子合要求，没有就再看一次。
fn sees(app: &App, wanted: impl Fn(&str) -> bool) -> bool {
	wanted(seen(app)) || finds(app, |_| false) || wanted(seen(app))
}

/// 导航显示着，正停在这一页。
fn at_page(look: &str, page: Page) -> bool {
	look.lines().any(|l| l == format!("{}：一项 是", page.name()))
}

fn begin(app: &mut App) -> Result<()> {
	app.replies.clear();
	TOUR.set(Tour::default());
	BEFORE.set(written(app));
	Ok(())
}

/// 从头到尾每一项都搜出来点一下，记下没有圈好的。
fn toured(app: &App) -> bool {
	let entries = crate::panel::searchable();
	TOUR.with_borrow_mut(|tour| {
		if tour.waiting {
			let Some(look) = app.replies.get(tour.before..).and_then(|new| new.iter().find(|r| r.contains('\n'))) else {
				return false;
			};
			let (page, title, path) = &entries[tour.at];
			let empty = format!("{}：文本 ", find::title());
			if !ring(look).ends_with(" 看得见") || !at_page(look, *page) || !look.lines().any(|l| l == empty) {
				tour.bad.push(format!("{title}（{path}）：{}", ring(look)));
			}
			tour.hints += usize::from(look.lines().any(|l| l.starts_with("提示：")));
			(tour.waiting, tour.at) = (false, tour.at + 1);
		}
		if let Some((_, title, path)) = entries.get(tour.at) {
			(tour.before, tour.waiting) = (app.replies.len(), true);
			for probe in [Probe::Write(find::title().to_owned(), title.clone()), Probe::Click(format!("{title} · {path}")), Probe::Look] {
				app.tell_panel(Sent::Probe(probe));
			}
			return false;
		}
		true
	})
}

fn all_ringed(app: &App) -> bool {
	TOUR.with_borrow(|tour| {
		log(format_args!("跳了 {} 项，{} 项有提示，{} 项不对", tour.at, tour.hints, tour.bad.len()));
		for bad in &tour.bad {
			log(format_args!("没有圈好：{bad}"));
		}
		tour.at > 150 && tour.bad.is_empty()
	}) && BEFORE.with_borrow(|before| {
		let after = written(app);
		if *before != after {
			let changed: Vec<_> = before.split(",\"").zip(after.split(",\"")).filter(|(b, a)| b != a).take(3).collect();
			log(format_args!("设置变了：{changed:?}"));
		}
		*before == after
	})
}

/// 让各处的前置条件都换成另一边。
fn turn_around(s: &mut AppSettings) {
	s.set_effect(BackgroundEffect::LiquidGlass);
	s.set_preview(PreviewProvider::Custom);
	(s.auto_hide, s.auto_hide_show_line, s.show_title_bars) = (true, true, false);
	(s.peek_show_search, s.file_search_enabled, s.use_external_everything) = (false, false, true);
	(s.double_click_to_hide, s.snap_to_edges, s.expand_on_hover, s.tabs_fill_width) = (false, false, false, false);
	s.overlay_mode = OverlayMode::Custom;
	s.fence_lock_password = Some("只供检查".to_owned());
	s.rules.retain(|r| !r.is_fallback);
	// 指着不存在的文件，主程序随时会把它去掉。
	s.fences.iter_mut().for_each(|f| f.members.retain(|m| Path::new(m).exists()));
}

pub fn setting_search() -> VecDeque<Step> {
	let check = Step::Check;
	let act = Step::Do;
	let mut steps = VecDeque::new();
	steps.extend(settled());
	steps.extend([
		act("打开设置", |a| {
			a.open_settings(None);
			look(a)
		}),
		check("有搜索框，导航在", |a| sees(a, |l| at_page(l, Page::General) && l.contains(find::title())), 5.0),
		act("按 Ctrl+F 再打字", |a| {
			press(a, u16::from(b'F'), true);
			probe(a, Probe::Type("lsv".to_owned()))?;
			look(a)
		}),
		check("找不到时说没有", |a| sees(a, |l| l.lines().any(|l| l == format!("文字：{}", t::search_no_matches())) && !at_page(l, Page::General)), 2.0),
		act("只有空格", |a| write(a, "   ")),
		check("还是导航", |a| sees(a, |l| at_page(l, Page::General)), 2.0),
		act("输入首字母", |a| write(a, "yjcd")),
		check("列出来了，导航让开", |a| sees(a, |l| l.contains(" › ") && !at_page(l, Page::General)), 2.0),
		act("存图", |a| match a.sketches.clone() {
			Some(folder) => probe(a, Probe::Sketch(folder.join("设置-搜索.png"))),
			None => Ok(()),
		}),
		act("按 Esc", |a| {
			press(a, 0x1B, false);
			look(a)
		}),
		check("清空了，导航回来，窗口还开着", |a| a.panels.len() == 1 && sees(a, |l| at_page(l, Page::General)), 2.0),
		act("搜背景效果，往下走一个，再回来按回车", |a| {
			write(a, text::menu_background_effect())?;
			for code in [0x28, 0x26, 0x0D] {
				press(a, code, false);
			}
			look(a)
		}),
		check("跳过去圈起来了，搜索框空着", |a| sees(a, |l| ring(l) == format!("{} 看得见", text::menu_background_effect()) && at_page(l, Page::Appearance) && l.lines().any(|l| l == format!("{}：文本 ", find::title()))), 2.0),
		act("存图", |a| match a.sketches.clone() {
			Some(folder) => probe(a, Probe::Sketch(folder.join("设置-搜索-圈着.png"))),
			None => Ok(()),
		}),
		Step::Wait(2.2),
		act("再看一次", look),
		check("过两秒不圈了", |a| finds(a, |l| l.starts_with(&format!("{}：文本 ", find::title()))) && ring(seen(a)).is_empty(), 4.0),
		act("输入一半，点页面里的控件", |a| {
			write(a, "a")?;
			tap(a, text::menu_background_effect())?;
			look(a)
		}),
		check("不找了，导航回来", |a| sees(a, |l| at_page(l, Page::Appearance)), 2.0),
		act("收起下拉框，去录快捷键", |a| {
			press(a, 0x1B, false);
			tap(a, Page::General.name())?;
			tap(a, t::peek_hotkey_label())?;
			press(a, u16::from(b'F'), true);
			Ok(())
		}),
		check("录的是 Ctrl+F，没有跳到搜索框", |a| current(a).peek_hotkey == "Ctrl+F", 2.0),
		act("改回去", |a| {
			tap(a, t::reset_page_button())?;
			tap(a, t::reset_page_button())
		}),
		check("改回去了", |a| current(a).peek_hotkey == AppSettings::default().peek_hotkey, 2.0),
		Step::Wait(0.3),
		act("逐项跳转", begin),
		check("都跳过了", toured, 60.0),
		check("每一项都圈着看得见的控件，设置没变", all_ringed, 0.0),
		act("前置条件都换成另一边", |a| {
			turn_around(&mut a.desk.as_mut().expect("接管着").settings);
			a.received += 1;
			look(a)
		}),
		check("窗口知道了", |a| shows(a, &format!("{}：一项 是", Page::About.name())), 2.0),
		// 选了自定义而名单是空的，第一次到角标页会按装着的程序填上，和跳转没有关系。
		act("先到角标页", |a| tap(a, Page::Overlays.name())),
		check("名单填上了", |a| !current(a).custom_overlay_handlers.is_empty(), 8.0),
		Step::Wait(0.3),
		act("再逐项跳转一遍", begin),
		check("都跳过了", toured, 60.0),
		check("每一项都圈着看得见的控件，设置没变", all_ringed, 0.0),
		act("自动吸附关着时，找对齐其他分区的开关", |a| {
			let name = text::arrange::guides_label();
			let (_, title, path) = crate::panel::searchable().into_iter().find(|e| e.1 == name).expect("目录里有");
			write(a, &title)?;
			probe(a, Probe::Click(format!("{title} · {path}")))?;
			look(a)
		}),
		check("圈着自动吸附，说先打开它", |a| sees(a, |l| ring(l) == format!("{} 看得见", t::snap_label()) && l.lines().any(|l| l.starts_with("提示：") && l.contains(&find::enable(t::snap_label())))), 2.0),
		Step::Quit,
	]);
	steps
}
