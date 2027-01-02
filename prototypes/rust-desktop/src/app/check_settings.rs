//! 在隔离桌面和替身桌面上检查设置窗口：真的打开那个进程，用名字找到控件来点，再看主程序跟着变了没有。只动自己生成的测试文件夹。

use std::cell::Cell;

use super::check::*;
use super::check_commands::count;
use super::*;
use crate::panel::{Reply, Sent, startup_line};
use crate::badges::SYSTEM;
use crate::settings::{AppSettings, BackgroundEffect, HideTarget, IconSizeMode, OverlayHandler, OverlayMode};
use crate::text::settings::{self as t, Page};
use crate::ui::window::{Probe, Stroke};

pub fn prepare_settings(root: &Path) -> Result<Takeover> {
	prepare_with(root, false, |settings| settings.fences[3].members.clear())
}

thread_local! {
	/// 上次再看一次时是第几个窗口、有几条回答。
	static ASKED: Cell<Option<(u64, usize)>> = const { Cell::new(None) };
}

/// 让窗口做一件事，结果在 `replies` 里。
pub(super) fn probe(app: &mut App, probe: Probe) -> Result<()> {
	app.replies.clear();
	// 回答从头数起，条数可能和上次一样。
	ASKED.set(None);
	app.tell_panel(Sent::Probe(probe));
	Ok(())
}

pub(super) fn tap(app: &mut App, name: &str) -> Result<()> {
	probe(app, Probe::Click(name.to_owned()))
}

pub(super) fn pick(app: &mut App, name: &str, option: &str) -> Result<()> {
	probe(app, Probe::Choose(name.to_owned(), option.to_owned()))
}

pub(super) fn slide(app: &mut App, name: &str, value: f64) -> Result<()> {
	probe(app, Probe::Slide(name.to_owned(), value))
}

/// 换掉一个文本框里的字，再按回车。
pub(super) fn fill(app: &mut App, name: &str, text: &str) -> Result<()> {
	probe(app, Probe::Write(name.to_owned(), text.to_owned()))?;
	app.tell_panel(Sent::Probe(Probe::Press(Stroke { code: 0x0D, ..Default::default() })));
	Ok(())
}

pub(super) fn look(app: &mut App) -> Result<()> {
	probe(app, Probe::Look)
}

/// 鼠标移到一个控件上，再列出全部控件，里面有现在的指针。
pub(super) fn over(app: &mut App, name: &str) -> Result<()> {
	probe(app, Probe::Over(name.to_owned()))?;
	app.tell_panel(Sent::Probe(Probe::Look));
	Ok(())
}

/// 窗口里有合要求的一行。没有就再看一次，等它变。
pub(super) fn finds(app: &App, wanted: impl Fn(&str) -> bool) -> bool {
	let found = app.replies.iter().rev().find(|r| r.contains('\n')).is_some_and(|r| r.lines().any(wanted));
	let asked = Some((app.opened_panels, app.replies.len()));
	if !found && ASKED.replace(asked) != asked {
		app.tell_panel(Sent::Probe(Probe::Look));
	}
	found
}

pub(super) fn shows(app: &App, line: &str) -> bool {
	finds(app, |l| l == line)
}

/// 换到一页，要求存图时存一张，再列出全部控件。
fn turn(app: &mut App, page: Page) -> Result<()> {
	tap(app, page.name())?;
	if let Some(folder) = app.sketches.clone() {
		app.tell_panel(Sent::Probe(Probe::Sketch(folder.join(format!("设置-{page:?}.png")))));
	}
	app.tell_panel(Sent::Probe(Probe::Look));
	Ok(())
}

/// 这一页的标题和「常规」以外的内容都出来了。
fn on_page(app: &App, page: Page, line: &str) -> bool {
	shows(app, &format!("{}：一项 是", page.name())) && shows(app, line)
}

pub(super) fn now(app: &App) -> &AppSettings {
	&desk(app).settings
}

fn handlers(app: &App) -> &[OverlayHandler] {
	&now(app).custom_overlay_handlers
}

/// 把往下滚一屏的画面也存一张。
pub(super) fn rest(app: &mut App, name: &str) -> Result<()> {
	if let Some(folder) = app.sketches.clone() {
		app.tell_panel(Sent::Probe(Probe::Roll(540.0)));
		app.tell_panel(Sent::Probe(Probe::Sketch(folder.join(format!("设置-{name}.png")))));
	}
	look(app)
}

pub fn settings_window() -> VecDeque<Step> {
	let check = Step::Check;
	let act = Step::Do;
	let mut steps = VecDeque::new();
	steps.extend(settled());
	steps.extend([
		act("从托盘打开设置", |a| {
			a.order(Order::Settings)?;
			look(a)
		}),
		check("窗口打开了，停在常规页", |a| on_page(a, Page::General, &format!("{}：下拉 {}", t::language_title(), t::language_name(crate::settings::LanguagePreference::Chinese))), 5.0),
		act("再打开一次，指明是桌面页", |a| {
			a.open_settings(Some(Page::Desktop));
			look(a)
		}),
		check("还是同一个窗口，换了一页", |a| a.panels.len() == 1 && on_page(a, Page::Desktop, &format!("{}：勾选 是", t::double_click_hide_label())), 2.0),
		// 常规。
		act("常规", |a| turn(a, Page::General)),
		check("开机启动的状态查到了", |a| finds(a, |l| l.starts_with(t::auto_start_label())), 2.0),
		act("关掉速览里的搜索", |a| tap(a, t::peek_search_label())),
		check("主程序收到了", |a| !now(a).peek_show_search, 2.0),
		act("看一眼", look),
		check("下面那项不能用了", |a| finds(a, |l| l.starts_with(&format!("×{}", t::peek_search_locked_label()))), 2.0),
		act("恢复这一页的默认", |a| tap(a, t::reset_page_button())),
		act("看一眼", look),
		check("先问一句", |a| shows(a, &format!("文字：{}", t::reset_page_confirm(Page::General))), 2.0),
		act("按 Esc 不恢复", |a| probe(a, Probe::Press(Stroke { code: 0x1B, ..Default::default() }))),
		act("看一眼", look),
		check("对话框没了，设置没变", |a| a.replies.last().is_some_and(|r| r.contains('\n') && !r.contains(&t::reset_page_confirm(Page::General))) && !now(a).peek_show_search, 2.0),
		act("再来一次，点恢复", |a| {
			tap(a, t::reset_page_button())?;
			tap(a, t::reset_page_button())
		}),
		check("恢复了，开机启动也改成开着", |a| now(a).peek_show_search && a.replies.contains(&startup_line(true)), 2.0),
		// 桌面。
		act("桌面", |a| turn(a, Page::Desktop)),
		check("到了", |a| on_page(a, Page::Desktop, &format!("{}：勾选 是", t::draw_to_create_label())), 2.0),
		act("藏起图标和分区", |a| {
			a.toggle_veil();
			Ok(())
		}),
		check("藏着", |a| a.veil.icons && a.veil.fences, 1.0),
		act("关掉双击隐藏", |a| tap(a, t::double_click_hide_label())),
		check("先露出来，不留下恢复不了的", |a| !now(a).double_click_to_hide && !a.veil.on(), 2.0),
		act("再打开，只藏图标", |a| {
			tap(a, t::double_click_hide_label())?;
			pick(a, text::menu_double_click(), text::hide_icons())
		}),
		check("改好了", |a| now(a).double_click_to_hide && now(a).double_click_target == HideTarget::Icons, 2.0),
		// 分区。
		act("分区", |a| turn(a, Page::Zones)),
		check("到了", |a| on_page(a, Page::Zones, &format!("{}：滑块 {}", t::collapse_delay_label(), 400)), 2.0),
		act("往下看", |a| rest(a, "Zones2")),
		act("间距调到 12", |a| slide(a, t::snap_gap_label(), 12.0)),
		check("分区的间距跟着变", |a| now(a).snap_gap == 12.0 && a.screens[0].metrics.gap == (12.0 * a.screens[0].metrics.scale).round() as i32, 2.0),
		act("屏幕边缘留白调到 16，还对齐其他分区", |a| {
			slide(a, text::arrange::margin_label(), 16.0)?;
			tap(a, text::arrange::guides_label())
		}),
		check("都存下来了", |a| now(a).snap_screen_margin == 16.0 && now(a).show_snap_guides, 2.0),
		act("不自动吸附", |a| {
			tap(a, t::snap_label())?;
			look(a)
		}),
		check("对齐其他分区的开关不能用了，选过的还留着", |a| finds(a, |l| l.starts_with(&format!("×{}", text::arrange::guides_label()))) && !now(a).snap_to_edges && now(a).show_snap_guides, 2.0),
		act("再打开", |a| {
			tap(a, t::snap_label())?;
			look(a)
		}),
		check("又能用了", |a| finds(a, |l| l.starts_with(text::arrange::guides_label())) && now(a).snap_to_edges && now(a).show_snap_guides, 2.0),
		act("不显示标题栏", |a| tap(a, t::show_title_bars_label())),
		check("分区的标题栏没了", |a| fence(a, "工作").tab().style.bare, 2.0),
		act("留一道细线，改它的颜色", |a| {
			tap(a, t::auto_hide_line_label())?;
			fill(a, t::auto_hide_line_color_label(), "00ff7f")
		}),
		check("补上井号，写成大写", |a| now(a).auto_hide_line_color == "#00FF7F", 2.0),
		act("写一个不是颜色的", |a| {
			fill(a, t::auto_hide_line_color_label(), "黄色")?;
			look(a)
		}),
		check("不认，还显示原来的", |a| now(a).auto_hide_line_color == "#00FF7F" && shows(a, &format!("{}：文本 #00FF7F", t::auto_hide_line_color_label())), 2.0),
		act("用取色对话框选", |a| {
			a.tell_panel(Sent::Reply(Some(Reply::Color([18, 52, 86]))));
			tap(a, &format!("{} · {}", t::auto_hide_line_color_label(), t::pick_color()))
		}),
		check("改了", |a| now(a).auto_hide_line_color == "#123456", 2.0),
		act("新建分区", |a| {
			NOTED.set(count(a) as u64);
			tap(a, text::new_fence_title())
		}),
		check("多了一个", |a| count(a) as u64 == NOTED.get() + 1, 2.0),
		act("恢复这一页的默认", |a| {
			tap(a, t::reset_page_button())?;
			tap(a, t::reset_page_button())
		}),
		check("都改回来了", |a| now(a).show_title_bars && now(a).snap_gap == AppSettings::default().snap_gap && now(a).snap_screen_margin == 0.0 && !now(a).show_snap_guides && !fence(a, "工作").tab().style.bare, 2.0),
		// 外观。
		act("外观", |a| turn(a, Page::Appearance)),
		check("到了", |a| on_page(a, Page::Appearance, &format!("{}：下拉 {}", text::menu_background_effect(), text::effect_name(BackgroundEffect::Acrylic, false))), 2.0),
		act("往下看", |a| rest(a, "Appearance2")),
		act("往下看", |a| rest(a, "Appearance3")),
		act("换成毛玻璃，模糊得厉害些", |a| {
			pick(a, text::menu_background_effect(), text::effect_name(BackgroundEffect::Blur, false))?;
			slide(a, t::blur_label(), 11.0)
		}),
		check("分区换了，壁纸也重新模糊了", |a| now(a).effect() == BackgroundEffect::Blur && now(a).blur_radius == 11.0 && a.screens.iter().all(|s| s.supplied(11.0)), 3.0),
		act("换成液态玻璃，存一张", |a| {
			pick(a, text::menu_background_effect(), text::effect_name(BackgroundEffect::LiquidGlass, false))?;
			probe(a, Probe::Roll(-3000.0))?;
			rest(a, "Glass")
		}),
		check("出来了玻璃的几项", |a| finds(a, |l| l.starts_with(t::glass_refraction())), 2.0),
		act("折射调到 -50", |a| slide(a, t::glass_refraction(), -50.0)),
		check("分区的玻璃跟着变", |a| fence(a, "工作").skin().material.refraction == -50, 2.0),
		act("改底色、字号、图标大小", |a| {
			fill(a, text::menu_background_color(), "#203040")?;
			slide(a, text::find::fence_font_size(), 15.0)?;
			pick(a, t::default_icon_size_label(), text::icon_size_name(IconSizeMode::Large))
		}),
		check("都用上了", |a| now(a).default_color == "#203040" && now(a).fence_font_size == 15.0 && now(a).default_icon_size == IconSizeMode::Large, 2.0),
		act("缩略图只留一种", |a| fill(a, t::thumbnail_extensions_label(), "png")),
		check("存下来了", |a| now(a).thumbnail_extensions == "png", 2.0),
		act("给一个分区单独设颜色，再全部清除", |a| {
			let number = check_commands::number(a, "工作");
			a.change_settings(number, false, |own| own.color = Some("#FF0000".to_owned()));
			tap(a, t::reset_all_appearance())?;
			tap(a, t::reset_page_button())
		}),
		check("清掉了", |a| now(a).fences.iter().all(|f| f.color.is_none()), 2.0),
		// 隐私。
		act("隐私", |a| turn(a, Page::Privacy)),
		check("到了", |a| on_page(a, Page::Privacy, &format!("{}：下拉 {}", t::lock_method_label(), t::lock_method_password())), 2.0),
		act("往下看", |a| rest(a, "Privacy2")),
		act("录一个快捷键", |a| {
			tap(a, t::privacy_hotkey_label())?;
			probe(a, Probe::Press(Stroke { code: u16::from(b'H'), control: true, alt: true, ..Default::default() }))
		}),
		check("记下来了", |a| now(a).privacy_hotkey == "Ctrl+Alt+H", 2.0),
		act("清掉", |a| tap(a, &format!("{} · {}", t::privacy_hotkey_label(), t::clear()))),
		check("清掉了", |a| now(a).privacy_hotkey.is_empty(), 2.0),
		// 角标。
		act("角标", |a| turn(a, Page::Overlays)),
		check("到了", |a| shows(a, &format!("{}：一项 是", Page::Overlays.name())), 2.0),
		Step::Wait(1.0),
		act("改成自定义次序", |a| pick(a, t::overlay_order_label(), t::overlay_mode_name(OverlayMode::Custom))),
		check("查到了处理程序，系统角标排最后", |a| now(a).overlay_mode == OverlayMode::Custom && handlers(a).last().is_some_and(|h| h.id == SYSTEM), 8.0),
		act("存图，记下有几个", |a| {
			NOTED.set(handlers(a).len() as u64);
			turn(a, Page::Overlays)
		}),
		check("列出来了", |a| finds(a, |l| l == format!("{}：勾选 是", t::system_overlays())), 2.0),
		act("鼠标移到第一个的把手上", |a| {
			let first = handlers(a)[0].id.clone();
			over(a, &format!("{} · {first}", t::drag_to_reorder()))
		}),
		check("是上下箭头", |a| shows(a, "指针：上下"), 2.0),
		act("把第一个拖到最下面", |a| {
			let first = handlers(a)[0].id.clone();
			probe(a, Probe::Drag(format!("{} · {first}", t::drag_to_reorder()), 1500.0))
		}),
		check("次序换了，一个没少", |a| handlers(a).len() as u64 == NOTED.get() && (NOTED.get() < 2 || handlers(a).iter().rev().nth(1).is_some_and(|h| h.id == SYSTEM)), 2.0),
		act("全不选", |a| tap(a, t::select_none())),
		check("都关了", |a| handlers(a).iter().all(|h| h.id == SYSTEM || !h.enabled) && !now(a).show_shortcut_arrows && !now(a).show_share_overlay && !now(a).show_other_system_overlays, 2.0),
		act("勾系统角标", |a| tap(a, t::system_overlays())),
		check("三项都开了", |a| now(a).show_shortcut_arrows && now(a).show_share_overlay && now(a).show_other_system_overlays, 2.0),
		act("改回跟随系统", |a| {
			pick(a, t::overlay_order_label(), t::overlay_mode_name(OverlayMode::FollowSystem))?;
			look(a)
		}),
		check("改回来了", |a| now(a).overlay_mode == OverlayMode::FollowSystem && finds(a, |l| l.starts_with(t::show_shortcut_arrows_label())), 2.0),
		// 整理规则。
		act("整理规则", |a| {
			NOTED.set(now(a).rules.len() as u64);
			turn(a, Page::Rules)
		}),
		check("到了", |a| on_page(a, Page::Rules, &format!("{}：按钮", text::add_rule_button())), 2.0),
		act("加一条，填上", |a| {
			tap(a, text::add_rule_button())?;
			let place = now(a).rules.len();
			fill(a, &format!("name {place}"), "图纸")?;
			fill(a, &format!("extensions {place}"), "dwg dxf")
		}),
		check("加在兜底那条前面", |a| {
			let rules = &now(a).rules;
			let added = &rules[rules.len() - 2];
			rules.len() as u64 == NOTED.get() + 1 && added.name == "图纸" && added.extensions == "dwg dxf" && rules[rules.len() - 1].is_fallback
		}, 2.0),
		act("鼠标移到名称框里", |a| over(a, &format!("name {}", now(a).rules.len() - 1))),
		check("是竖线", |a| shows(a, "指针：竖线"), 2.0),
		act("删掉它", |a| {
			let place = now(a).rules.len() - 1;
			tap(a, &format!("{} {place}", t::delete_rule()))
		}),
		check("删了", |a| now(a).rules.len() as u64 == NOTED.get() && now(a).rules.iter().all(|r| r.name != "图纸"), 2.0),
		act("编辑分类表", |a| tap(a, t::edit_categories())),
		check("用记事本打开它，文件已经有了", |a| a.replies.iter().any(|r| r.starts_with("notepad.exe") && r.contains("shortcut-categories.json")) && desk(a).categories().file.exists(), 2.0),
		// 备份。
		act("备份", |a| {
			NOTED.set(desk(a).backups() as u64);
			turn(a, Page::Backup)
		}),
		check("到了", |a| on_page(a, Page::Backup, &format!("{}：按钮", t::backup_now())), 2.0),
		act("现在备份", |a| tap(a, t::backup_now())),
		check("多了一份", |a| desk(a).backups() as u64 == NOTED.get() + 1, 2.0),
		act("列表里有它，存一张", |a| turn(a, Page::Backup)),
		check("能恢复", |a| finds(a, |l| l.starts_with(&format!("{} · ", t::restore()))), 2.0),
		act("导出", |a| {
			let file = desk(a).store_folder().join("导出.json");
			a.tell_panel(Sent::Reply(Some(Reply::Path(file))));
			tap(a, t::export_settings_button())
		}),
		check("导出了", |a| desk(a).store_folder().join("导出.json").exists(), 2.0),
		act("改一项再导入", |a| {
			let file = desk(a).store_folder().join("导出.json");
			a.desk.as_mut().expect("检查接管时一定有").settings.default_color = "#ABCDEF".to_owned();
			a.tell_panel(Sent::Reply(Some(Reply::Path(file))));
			tap(a, t::import_settings_button())
		}),
		act("看一眼，存一张", |a| {
			if let Some(folder) = a.sketches.clone() {
				probe(a, Probe::Sketch(folder.join("设置-对话框.png")))?;
			}
			look(a)
		}),
		check("先问一句", |a| shows(a, &format!("文字：{}", t::restore_settings_title())), 2.0),
		act("恢复", |a| {
			NOTED.set(desk(a).backups() as u64);
			tap(a, t::restore_and_restart())
		}),
		check("备份了，换上导出的，再重启", |a| {
			let saved = std::fs::read_to_string(desk(a).store_folder().join("settings.json")).unwrap_or_default();
			desk(a).backups() as u64 == NOTED.get() + 1 && saved.contains("#203040") && a.invoked.last().is_some_and(|i| i.0.starts_with("--restart --data "))
		}, 2.0),
		// 恢复默认。
		act("恢复默认", |a| turn(a, Page::Reset)),
		check("到了", |a| on_page(a, Page::Reset, &format!("{}：按钮", t::reset_all_button())), 2.0),
		act("全部恢复", |a| {
			tap(a, t::reset_all_button())?;
			tap(a, t::reset_all_button_short())
		}),
		check("改回默认，分区还在", |a| {
			let new = AppSettings::default();
			let s = now(a);
			s.default_color == new.default_color && s.effect() == new.effect() && s.fence_font_size == new.fence_font_size && s.thumbnail_extensions == new.thumbnail_extensions && s.fences.len() > 4
		}, 2.0),
		// 说明、致谢、关于。
		act("使用说明", |a| turn(a, Page::Help)),
		check("到了", |a| shows(a, &format!("{}：一项 是", Page::Help.name())), 2.0),
		act("致谢", |a| turn(a, Page::Credits)),
		check("名单在", |a| shows(a, "文字：lzk2652"), 2.0),
		act("关于", |a| turn(a, Page::About)),
		check("到了", |a| on_page(a, Page::About, &format!("{}：按钮", t::feedback_button())), 2.0),
		act("打开数据文件夹", |a| tap(a, &format!("{} · {}", t::open(), t::data_dir_label()))),
		check("要打开的是它", |a| a.replies.iter().any(|r| Path::new(r) == desk(a).store_folder()), 2.0),
		// 主程序这边改了，窗口跟着变。
		act("主程序把双击改成只藏分区", |a| {
			tap(a, Page::Desktop.name())?;
			a.run(Command::HideTarget(HideTarget::Fences))
		}),
		Step::Wait(0.2),
		act("看一眼", look),
		check("窗口里也变了", |a| shows(a, &format!("{}：下拉 {}", text::menu_double_click(), text::hide_fences())), 2.0),
		// 换语言。
		act("换成英文", |a| {
			tap(a, Page::General.name())?;
			pick(a, t::language_title(), t::language_name(crate::settings::LanguagePreference::English))
		}),
		act("看一眼", look),
		check("用英文问要不要重启", |a| finds(a, |l| l.contains("Restart")), 2.0),
		act("先不重启，关掉窗口", |a| {
			probe(a, Probe::Press(Stroke { code: 0x1B, ..Default::default() }))?;
			a.tell_panel(Sent::Close);
			Ok(())
		}),
		check("窗口的进程没了，改动都留着", |a| a.panels.is_empty() && now(a).language == crate::settings::LanguagePreference::English, 3.0),
		check("也写进了文件", |a| std::fs::read_to_string(desk(a).store_folder().join("settings.json")).is_ok_and(|s| s.contains("\"English\"")), 3.0),
		Step::Quit,
	]);
	steps
}
