//! 左上角的搜索框：按名称、别名、分组和页名找设置，点了就切到那一页，滚过去圈起来。规则与 WPF 版 `SettingsWindow.Search` 和 `SettingsWindow.SearchCatalog` 一致，
//! 另外和文件搜索一样认英文单词的首字母。
//!
//! 只收界面上固定的名称，用户自己填的路径、规则和激活码都不收。

use super::super::parts::*;
use super::*;
use crate::badges::SYSTEM;
use crate::metrics::now;
use crate::settings::{BackgroundEffect, OverlayMode, PreviewProvider, StartupVisibility};
use crate::text::find::{self, alias};
use crate::text::{arrange, icons, read, switch as swap};
use crate::{bundled::Service, pinyin, search};

/// 一个名称，和去掉空白、转成小写以后两种语言的写法。
struct Both {
	shown: String,
	chinese: String,
	english: String,
}

impl Both {
	fn new<S: Into<String>>(name: impl Fn() -> S) -> Self {
		let plain = |language| pinyin::query(&read(language, || name().into()));
		Self { shown: name().into(), chinese: plain(Language::Chinese), english: plain(Language::English) }
	}

	/// 首字母只看界面上显示的，另一种语言的名称用户看不见，搜出来会莫名其妙。
	fn rank(&self, query: &str) -> Option<u8> {
		[&self.chinese, &self.english].into_iter().filter_map(|name| rank(name, query)).chain(initials(&self.shown, query)).min()
	}
}

/// 英文单词的首字母，规则和文件搜索一样。正好是全部单词的，和名称以输入开头一样靠前。
fn initials(name: &str, query: &str) -> Option<u8> {
	search::initials(name, query).map(|(_, complete)| if complete { 1 } else { 3 })
}

/// 匹配的程度，越小越靠前。没有汉字的名称不用管拼音。
fn rank(name: &str, query: &str) -> Option<u8> {
	if name == query {
		return Some(0);
	}
	if name.chars().any(|c| ('\u{4e00}'..='\u{9fff}').contains(&c)) {
		return pinyin::rank(name, query).map(|r| r + 1);
	}
	name.find(query).map(|at| if at == 0 { 1 } else { 2 })
}

/// 圈住哪个控件。它现在用不了时，圈的是先要改的那一项，并且说明为什么。
struct Spot {
	name: String,
	hint: Option<String>,
}

impl Spot {
	fn new(name: &str, hint: impl Into<String>) -> Self {
		Self { name: name.to_owned(), hint: Some(hint.into()) }
	}

	/// 要先开启 `name`。
	fn enable(name: &str) -> Self {
		Self::new(name, find::enable(name))
	}
}

type Name = Box<dyn Fn(&Window) -> String>;
type Instead = Box<dyn Fn(&Window) -> Option<Spot>>;

/// 搜得到的一项。
struct Entry {
	page: Page,
	title: Both,
	/// 在哪一页的哪一组。
	path: String,
	/// 原来的写法，和去掉空白、转成小写以后的。
	aliases: Vec<(String, String)>,
	section: Option<Rc<Both>>,
	page_name: Rc<Both>,
	/// 控件叫什么。
	name: Name,
	/// 用不了的时候改成圈哪里。
	instead: Option<Instead>,
}

impl Entry {
	/// 控件的名字和标题不一样。
	fn called<S: Into<String>>(&mut self, name: impl Fn(&Window) -> S + 'static) -> &mut Self {
		self.name = Box::new(move |w| name(w).into());
		self
	}

	fn unless(&mut self, instead: impl Fn(&Window) -> Option<Spot> + 'static) -> &mut Self {
		self.instead = Some(Box::new(instead));
		self
	}

	/// 先看选项和别名，再看分组和页名。
	fn rank(&self, query: &str) -> Option<u8> {
		let title = self.title.rank(query);
		if title.is_some_and(|rank| rank < 2) {
			return title;
		}
		// 别名在界面上看不见，首字母要一个不少才算。
		let whole = |name: &str| initials(name, query).filter(|&rank| rank == 1);
		let alias = self.aliases.iter().filter_map(|(name, plain)| rank(plain, query).into_iter().chain(whole(name)).min()).min().map(|rank| rank + 1);
		// 同分的算标题的，别名要更好才算数。
		let best = title.into_iter().chain(alias).min();
		best.or_else(|| self.section.as_ref()?.rank(query).map(|r| r + 6)).or_else(|| self.page_name.rank(query).map(|r| r + 12))
	}

	fn spot(&self, window: &Window) -> Spot {
		self.instead.as_ref().and_then(|instead| instead(window)).unwrap_or_else(|| Spot { name: (self.name)(window), hint: None })
	}
}

/// 按各页的次序登记。
struct Build {
	entries: Vec<Entry>,
	page: Page,
	page_name: Rc<Both>,
	section: Option<Rc<Both>>,
}

impl Build {
	fn new() -> Self {
		Self { entries: Vec::new(), page: Page::General, page_name: Rc::new(Both::new(|| Page::General.name())), section: None }
	}

	fn page(&mut self, page: Page) {
		(self.page, self.page_name, self.section) = (page, Rc::new(Both::new(|| page.name())), None);
	}

	fn section<S: Into<String>>(&mut self, name: impl Fn() -> S) {
		self.section = Some(Rc::new(Both::new(name)));
	}

	/// `aliases` 用竖线隔开。
	fn add<S: Into<String>>(&mut self, title: impl Fn() -> S + 'static, aliases: &str) -> &mut Entry {
		let shown = Both::new(&title);
		let path = self.section.as_ref().map_or_else(|| self.page_name.shown.clone(), |section| format!("{} › {}", self.page_name.shown, section.shown));
		self.entries.push(Entry {
			page: self.page,
			title: shown,
			path,
			aliases: aliases.split('|').filter(|a| !a.is_empty()).map(|a| (a.to_owned(), pinyin::query(a))).collect(),
			section: self.section.clone(),
			page_name: self.page_name.clone(),
			name: Box::new(move |_| title().into()),
			instead: None,
		});
		self.entries.last_mut().expect("刚放进去")
	}

	/// 页面最下面的「恢复默认」。
	fn restore(&mut self) {
		self.section = None;
		self.add(t::reset_page_title, alias::RESET).called(|_| t::reset_page_button());
	}
}

fn peek_search(w: &Window) -> Option<Spot> {
	if !w.settings.peek_show_search {
		return Some(Spot::enable(t::peek_search_label()));
	}
	w.searching_busy().then(|| Spot::new(t::file_search_title(), find::busy()))
}

/// 内置 Everything 的选项和服务，要用着内置的，也开着文件搜索。
fn bundled_search(w: &Window) -> Option<Spot> {
	let s = &w.settings;
	if let Some(spot) = peek_search(w) {
		return Some(spot);
	}
	if s.use_external_everything {
		return Some(Spot::new(t::built_in_search(), find::select(t::built_in_search())));
	}
	(!s.file_search_enabled).then(|| Spot::enable(t::file_search_title()))
}

fn paused(w: &Window) -> &'static str {
	if w.settings.privacy_mode { t::search_privacy_paused() } else { find::busy() }
}

/// 没装的预览工具选不了，正选着它的除外。
fn installed(kind: PreviewProvider) -> impl Fn(&Window) -> Option<Spot> {
	move |w| (w.settings.preview() != kind && !w.tool(kind).is_some_and(|t| t.installed)).then(|| Spot::new(t::redetect(), find::preview_tool()))
}

/// 要先选这个预览工具。
fn chosen(kind: PreviewProvider, name: fn() -> &'static str) -> impl Fn(&Window) -> Option<Spot> {
	move |w| (w.settings.preview() != kind).then(|| Spot::new(name(), find::select(name())))
}

/// 给 Pulse 装插件的两个按钮，`shown` 是现在有没有这个按钮。
fn pulse(shown: fn(&Window) -> bool) -> impl Fn(&Window) -> Option<Spot> {
	move |w| {
		if shown(w) {
			return None;
		}
		installed(PreviewProvider::Pulse)(w).or_else(|| Some(Spot::new(t::preview_pulse(), find::pulse_setup())))
	}
}

fn double_click(w: &Window) -> Option<Spot> {
	(!w.settings.double_click_to_hide).then(|| Spot::enable(t::double_click_hide_label()))
}

fn snapping(w: &Window) -> Option<Spot> {
	(!w.settings.snap_to_edges).then(|| Spot::enable(t::snap_label()))
}

fn glass(w: &Window) -> Option<Spot> {
	let effect = text::menu_background_effect();
	if !w.uses_glass() {
		Some(Spot::new(effect, find::glass_effect()))
	} else if !w.state.hardware {
		Some(Spot::new(effect, find::glass_hardware()))
	} else {
		w.state.editing.then(|| Spot::new(t::glass_edit(), find::glass_editing()))
	}
}

fn custom_order(w: &Window) -> Option<Spot> {
	let name = t::overlay_custom_order_label();
	(w.settings.overlay_mode != OverlayMode::Custom).then(|| Spot::new(t::overlay_order_label(), find::select(name)))
}

/// 自定义顺序里的一项，还没查到本机有哪些角标时不显示。
fn overlay(w: &Window) -> Option<Spot> {
	custom_order(w).or_else(|| (!w.badges.ready() || !w.settings.custom_overlay_handlers.iter().any(|h| h.id == SYSTEM)).then(|| Spot::new(t::overlay_custom_order_label(), t::overlay_checking())))
}

/// 有新版本时才显示的几项，`waiting` 是要等着用户决定的时候才有。
fn new_version(waiting: bool) -> impl Fn(&Window) -> Option<Spot> {
	move |w| {
		let view = &w.update;
		let Some(release) = &view.release else {
			return Some(Spot::new(t::check_update(), if view.busy() { find::busy() } else { find::no_update() }));
		};
		let ready = !waiting || matches!(view.status, Status::Available | Status::Failed);
		(!ready).then(|| Spot::new(&t::update_version_title(&release.version.to_string(), &Version::own().to_string()), find::busy()))
	}
}

fn catalog() -> Vec<Entry> {
	let mut b = Build::new();
	b.section(t::language_section);
	b.add(t::language_title, &alias::language());
	b.section(t::section_startup);
	b.add(t::auto_start_label, alias::AUTO_START);
	b.section(t::section_search);
	b.add(t::peek_hotkey_label, alias::HOTKEY);
	b.add(t::peek_search_label, "");
	b.add(t::peek_search_locked_label, "").unless(|w| (!w.settings.peek_show_search).then(|| Spot::enable(t::peek_search_label())));
	b.add(t::file_search_title, alias::FILES).unless(peek_search);
	b.add(t::built_in_search, alias::BUNDLED_SOURCE).unless(peek_search);
	b.add(find::installed_everything, alias::INSTALLED_SOURCE).called(|_| t::use_external_search()).unless(peek_search);
	b.add(find::detect_everything, alias::DETECT_SOURCE).unless(|w| {
		let name = t::use_external_search();
		peek_search(w).or_else(|| (!w.settings.use_external_everything).then(|| Spot::new(name, find::select(find::installed_everything())))).or_else(|| w.settings.privacy_mode.then(|| Spot::new(name, paused(w))))
	});
	b.add(t::search_options, "").unless(|w| bundled_search(w).or_else(|| (!w.can_open_options()).then(|| Spot::new(t::file_search_title(), paused(w)))));
	b.add(find::service, alias::INDEX).called(|w| if w.search_service_state() == Some(Service::Installed) { t::search_service_remove() } else { t::search_service_upgrade() }).unless(|w| {
		let shown = w.search_service_state() == Some(Service::Installed) && !w.settings.use_external_everything && w.settings.peek_show_search;
		if shown { None } else { bundled_search(w) }.or_else(|| (!w.can_change_service()).then(|| Spot::new(t::file_search_title(), paused(w))))
	});
	b.add(t::clear_file_usage, "");
	b.section(t::section_preview);
	b.add(t::space_preview_label, alias::PREVIEW);
	b.add(find::preview_off, alias::PREVIEW_OFF).called(|_| t::preview_off());
	b.add(t::redetect, "");
	b.add(t::built_in_preview, "");
	b.add(|| "QuickLook", "").unless(installed(PreviewProvider::QuickLook));
	b.add(|| "PowerToys Peek", "").unless(installed(PreviewProvider::PowerToysPeek));
	b.add(|| "Seer", "").unless(installed(PreviewProvider::Seer));
	b.add(t::preview_pulse, "").unless(installed(PreviewProvider::Pulse));
	b.add(t::pulse_install, "").unless(pulse(Window::can_install_pulse));
	b.add(t::pulse_export, "").unless(pulse(Window::can_export_pulse));
	b.add(t::preview_custom, "");
	b.add(t::preview_follow, "").unless(chosen(PreviewProvider::BuiltIn, t::built_in_preview));
	b.add(t::preview_background, "").unless(|w| {
		let follows = w.settings.preview_follows_appearance;
		chosen(PreviewProvider::BuiltIn, t::built_in_preview)(w).or_else(|| follows.then(|| Spot::new(t::preview_follow(), find::disable(t::preview_follow()))))
	});
	b.add(find::preview_path, "").unless(chosen(PreviewProvider::Custom, t::preview_custom));
	b.add(find::preview_args, "").unless(chosen(PreviewProvider::Custom, t::preview_custom));
	b.section(t::section_performance);
	b.add(t::hardware_acceleration_label, "GPU");
	b.restore();

	b.page(Page::Desktop);
	b.section(t::section_mouse);
	b.add(t::double_click_hide_label, alias::MOUSE);
	b.add(find::double_click_target, &alias::hide_targets()).called(|_| text::menu_double_click()).unless(double_click);
	b.add(t::startup_visibility_label, &alias::startup()).unless(double_click);
	b.add(find::startup_target, &alias::hide_targets())
		.called(|_| format!("{} · {}", t::startup_visibility_label(), t::startup_visibility_name(StartupVisibility::Hide)))
		.unless(|w| double_click(w).or_else(|| (w.settings.startup_visibility != StartupVisibility::Hide).then(|| Spot::new(t::startup_visibility_label(), find::startup_hide()))));
	b.add(t::draw_to_create_label, "");
	b.add(t::single_click_desktop_label, "");
	b.section(t::section_context_menu);
	b.add(t::show_in_desktop_menu_label, "");
	b.restore();

	b.page(Page::Zones);
	b.add(t::raise_fence_on_click_label, "");
	b.section(t::section_icons);
	b.add(t::single_click_fence_label, "");
	b.section(t::section_roll_up);
	b.add(t::hover_expand_label, alias::ROLL);
	b.add(t::yield_after_open_label, "");
	b.add(t::collapse_delay_label, "");
	b.add(t::show_title_bars_label, "");
	b.add(t::auto_hide_label, "").unless(|w| (!w.settings.show_title_bars).then(|| Spot::enable(t::show_title_bars_label())));
	b.add(t::auto_hide_line_label, "");
	b.add(t::auto_hide_line_color_label, "").unless(|w| (!w.settings.auto_hide_show_line).then(|| Spot::enable(t::auto_hide_line_label())));
	b.add(t::auto_hide_reveal_delay_label, "");
	b.section(t::section_tabs);
	b.add(t::tabs_fill_label, "");
	b.add(t::tab_alignment_label, alias::ALIGN).unless(|w| w.settings.tabs_fill_width.then(|| Spot::new(t::tabs_fill_label(), find::disable(t::tabs_fill_label()))));
	b.add(t::tab_hover_label, "");
	b.add(t::tab_hover_delay_label, "").unless(|w| (!w.settings.switch_tab_on_hover).then(|| Spot::enable(t::tab_hover_label())));
	b.section(t::section_move_resize);
	b.add(t::snap_label, "");
	b.add(t::snap_grid_label, "");
	b.add(t::snap_gap_label, alias::GAP).unless(snapping);
	b.add(arrange::margin_label, alias::SCREEN_MARGIN).unless(snapping);
	b.add(arrange::guides_label, alias::SNAP_GUIDES).unless(snapping);
	b.section(t::folder_zones);
	b.add(t::show_hidden_label, "");
	b.add(t::open_folders_in_explorer_label, "");
	b.section(t::section_manage_zones);
	b.add(text::new_fence_title, "");
	b.add(t::new_portal_fence_button, "");
	b.add(t::tidy_up_button, "");
	b.restore();

	b.page(Page::Appearance);
	b.add(text::menu_background_color, alias::COLOR);
	b.add(t::section_opacity, alias::OPACITY);
	b.section(t::section_opacity);
	b.add(t::fade_content_label, "");
	b.section(text::menu_background_effect);
	b.add(text::menu_background_effect, alias::EFFECT);
	b.add(find::capture, alias::CAPTURE).called(|w| if w.settings.glass_auto_capture { text::glass_stop() } else { text::glass_connect() }).unless(|w| {
		if !w.uses_glass() {
			return glass(w);
		}
		(!w.settings.glass_auto_capture && !w.state.hardware).then(|| Spot::new(text::glass_connect(), find::glass_hardware()))
	});
	b.add(t::glass_edit, alias::GLASS).unless(glass);
	b.add(t::blur_label, "").unless(|w| (w.settings.effect() != BackgroundEffect::Blur || w.state.live).then(|| Spot::new(text::menu_background_effect(), find::blur_effect())));
	b.add(t::show_border_label, "");
	b.section(t::glass_settings);
	b.add(t::glass_refraction, "").unless(glass);
	b.add(t::glass_softness, "").unless(glass);
	b.add(t::glass_dispersion, "").unless(glass);
	b.add(t::glass_shine, "").unless(glass);
	b.add(t::glass_pointer, "").unless(glass);
	b.section = None;
	b.add(t::section_corner_radius, "");
	b.section(t::settings_appearance_title);
	b.add(t::settings_follow, alias::SETTINGS_APPEARANCE);
	b.add(t::settings_background, alias::SETTINGS_BACKGROUND).unless(|w| w.settings.settings_follows_appearance.then(|| Spot::new(t::settings_follow(), find::disable(t::settings_follow()))));
	b.section(t::section_icons_and_text);
	b.add(find::icon_layout, alias::ICON_LAYOUT).called(|_| icons::adjust());
	b.add(t::default_icon_size_label, &alias::icons());
	b.add(t::fence_font_label, alias::FONT);
	b.add(find::fence_font_size, alias::FONT_SIZE);
	b.add(t::desktop_font_label, alias::FONT);
	b.add(find::desktop_font_size, alias::FONT_SIZE);
	b.add(t::follow_text_scale_label, "");
	b.add(t::show_icon_names_label, "");
	b.add(t::thumbnail_extensions_label, "");
	b.add(t::text_shadow_label, "");
	b.section(t::section_staff);
	b.add(t::staff_in_title_bar_label, "");
	b.add(t::bar_lines_between_tabs_label, "");
	b.add(t::staff_behind_icons_label, "");
	b.section(t::section_animation);
	b.add(t::flight_animation_label, "");
	b.section = None;
	b.add(t::reset_appearance_label, "").called(|_| t::reset_all_appearance());
	b.restore();

	b.page(Page::Privacy);
	b.add(t::menu_privacy_mode_label, alias::MASK);
	for (area, titled) in [(t::privacy_desktop_icons as fn() -> &'static str, false), (t::privacy_desktop_fences, true), (t::folder_zones, true), (t::privacy_smart_fences, true)] {
		b.section(|| format!("{} › {}", t::section_privacy_what(), area()));
		for part in [t::privacy_icons as fn() -> &'static str, text::menu_icon_names].into_iter().chain(titled.then_some(t::privacy_titles as fn() -> &'static str)) {
			b.add(part, "").called(move |_| format!("{} · {}", area(), part()));
		}
	}
	b.section(t::section_other);
	b.add(t::blur_label, "");
	b.add(t::privacy_reveal_label, &alias::reveal());
	b.add(t::privacy_hotkey_label, alias::HOTKEY);
	b.add(t::lock_method_label, "Windows Hello");
	b.add(t::password_lock_label, alias::PASSWORD).called(Window::password_button);
	b.add(t::clear_password, "").unless(|w| w.settings.fence_lock_password.is_none().then(|| Spot::new(w.password_button(), find::no_password())));
	b.add(t::relock_delay_label, "");
	b.restore();

	b.page(Page::Overlays);
	b.add(t::overlay_order_label, "");
	b.add(t::show_shortcut_arrows_label, alias::ARROWS).unless(|w| {
		let custom = w.settings.overlay_mode == OverlayMode::Custom;
		custom.then(|| overlay(w).unwrap_or_else(|| Spot { name: t::overlay_shortcut_arrow().to_owned(), hint: None }))
	});
	b.section(t::overlay_order_label);
	b.add(t::overlay_custom_order_label, "").unless(custom_order);
	b.add(t::select_all, "").unless(|w| overlay(w).or_else(|| (!w.can_select(true)).then(|| Spot::new(t::overlay_custom_order_label(), find::overlay_all()))));
	b.add(t::select_none, "").unless(|w| overlay(w).or_else(|| (!w.can_select(false)).then(|| Spot::new(t::overlay_custom_order_label(), find::overlay_none()))));
	b.add(t::system_overlays, "").unless(overlay);
	b.add(t::overlay_share, "").unless(overlay);
	b.add(t::overlay_other_system, "").unless(overlay);
	b.restore();

	b.page(Page::Rules);
	b.add(t::auto_organize_label, "");
	b.add(t::section_rule_list, alias::RULES);
	b.section(t::section_rule_list);
	b.add(text::add_rule_button, "");
	b.add(t::add_fallback_rule, "").unless(|w| w.settings.rules.iter().any(|r| r.is_fallback).then(|| Spot::new(text::add_rule_button(), find::fallback_exists())));
	b.add(t::reset_rules, "");
	b.add(t::tidy_up_now, "");
	b.section(t::section_categories);
	b.add(t::add_category_rules, "");
	b.add(t::edit_categories, "");

	b.page(Page::Backup);
	b.add(t::backup_now, "");
	b.add(t::export_settings_button, "");
	b.add(t::import_settings_button, alias::IMPORT);
	b.add(swap::section_backups, alias::SWITCH_BACKUP).unless(|w| w.switches.is_empty().then(|| Spot::new(t::section_backups(), swap::search_no_backup())));
	b.add(t::section_backups, alias::BACKUP);

	b.page(Page::Reset);
	b.add(t::reset_all_title, alias::RESET).called(|_| t::reset_all_button());
	b.page(Page::Help);
	b.add(|| Page::Help.name(), "");
	for i in 0..t::help_sections().len() {
		b.add(move || t::help_sections()[i].0, "");
	}
	b.page(Page::Credits);
	b.add(|| Page::Credits.name(), "");

	b.page(Page::About);
	b.add(|| Page::About.name(), "");
	b.add(find::version, "").called(Window::version_place);
	b.add(t::website_link, "").called(|w| if w.support.supporter.is_some() { w.version_place() } else { t::website_link().to_owned() });
	b.add(t::activate_sponsor_title, alias::SPONSOR).unless(|w| w.support.supporter.is_some().then(|| Spot::new(&w.version_place(), find::already_active())));
	b.section(t::section_updates);
	b.add(t::auto_update_label, "");
	b.add(t::check_update, "").unless(|w| {
		(w.update.busy() || w.back.busy()).then(|| Spot::new(t::check_update(), find::busy()))
	});
	b.add(find::update_notes, "").called(|w| w.update.release.as_ref().map_or_else(String::new, |r| t::update_version_title(&r.version.to_string(), &Version::own().to_string()))).unless(new_version(false));
	b.add(t::install_update, "").unless(new_version(true));
	b.add(t::skip_update, "").unless(new_version(true));
	b.add(swap::label, alias::SWITCH).called(|_| swap::button()).unless(|w| {
		let trying = crate::trial::active().then(|| Spot::new(&w.version_place(), swap::in_trial()));
		trying.or_else(|| (w.update.busy() || w.back.busy()).then(|| Spot::new(swap::label(), find::busy())))
	});
	b.section(t::section_data);
	b.add(t::data_dir_label, alias::DATA);
	b.section(t::section_feedback);
	b.add(t::feedback_button, alias::FEEDBACK);
	b.entries
}

/// 自动检查用：全部的项，所在的页、标题和路径。
pub fn searchable() -> Vec<(Page, String, String)> {
	catalog().into_iter().map(|e| (e.page, e.title.shown, e.path)).collect()
}

/// 找到的几项在 `entries` 里的序号，越像的越靠前，一样像的按界面上的次序。
fn search(entries: &[Entry], typed: &str) -> Vec<usize> {
	let query = pinyin::query(typed);
	if query.is_empty() {
		return Vec::new();
	}
	let typed = typed.to_lowercase();
	let mut words: Vec<&str> = Vec::new();
	for word in typed.split_whitespace() {
		if !words.contains(&word) {
			words.push(word);
		}
	}
	// 先按整句找，也可以把路径和标题拆开写。
	let score = |entry: &Entry| entry.rank(&query).or_else(|| (words.len() > 1 && words.iter().all(|word| entry.rank(word).is_some())).then_some(20));
	let mut found: Vec<(u8, usize)> = entries.iter().enumerate().filter_map(|(i, entry)| Some((score(entry)?, i))).collect();
	found.sort_unstable();
	found.into_iter().map(|(_, i)| i).collect()
}

/// 圈着的控件。
struct Shown {
	name: String,
	hint: Option<String>,
	/// 圈到什么时候。
	until: f64,
}

#[derive(Default)]
pub(super) struct Finder {
	catalog: OnceCell<Vec<Entry>>,
	typed: String,
	found: Vec<usize>,
	/// 选着第几个结果。
	at: usize,
	shown: Option<Shown>,
	/// 焦点在搜索框里。
	focused: bool,
	/// 正在录快捷键，按什么都不管。
	pub(super) recording: bool,
}

impl Finder {
	/// 真的在找，光是空格不算。
	fn searching(&self) -> bool {
		!pinyin::query(&self.typed).is_empty()
	}

	fn entries(&self) -> &[Entry] {
		self.catalog.get_or_init(catalog)
	}

	/// 换页以前收起来。
	pub(super) fn clear(&mut self) {
		(self.shown, self.typed, self.found, self.at) = (None, String::new(), Vec::new(), 0);
	}

	/// 圈着的控件叫什么。
	pub(super) fn ringed(&self) -> Option<&str> {
		self.shown.as_ref().map(|shown| shown.name.as_str())
	}

	/// 圈着的时候说的话。
	pub(super) fn guidance(&self) -> Option<&str> {
		self.shown.as_ref()?.hint.as_deref()
	}

	/// 过几秒不再圈了。
	pub(super) fn due(&self) -> Option<f64> {
		self.shown.as_ref().map(|shown| (shown.until - now()).max(0.0))
	}

	pub(super) fn tick(&mut self) {
		if self.shown.as_ref().is_some_and(|shown| now() + 0.005 >= shown.until) {
			self.shown = None;
		}
	}
}

/// 结果里的一行叫什么，一样的名称靠路径区分。
fn row_name(entry: &Entry) -> String {
	format!("{} · {}", entry.title.shown, entry.path)
}

impl Window {
	fn look_up(&mut self, typed: String) {
		if typed == self.finder.typed {
			return;
		}
		let found = search(self.finder.entries(), &typed);
		(self.finder.typed, self.finder.found, self.finder.at, self.finder.shown) = (typed, found, 0, None);
		self.show_result();
	}

	/// 滚到看得见选着的结果。
	fn show_result(&self) {
		if let Some(entry) = self.finder.found.get(self.finder.at).map(|&i| &self.finder.entries()[i]) {
			window::reveal(row_name(entry));
		}
	}

	/// 屏幕阅读器选中了一个结果，和用上下键选到它一样，不跳过去。
	pub(super) fn result_selected(&mut self, name: &str) -> bool {
		let Some(at) = self.finder.found.iter().position(|&i| row_name(&self.finder.entries()[i]) == name) else {
			return false;
		};
		self.finder.at = at;
		self.show_result();
		true
	}

	/// 切到这一项所在的页，滚到中间圈起来。焦点留在搜索框，尤其不能跑进录快捷键的框里。
	fn jump(&mut self, index: usize) {
		window::focus_on(find::title());
		let page = self.finder.entries()[index].page;
		self.go(page);
		let Spot { name, hint } = self.finder.entries()[index].spot(self);
		let last = if hint.is_some() { 6.0 } else { 2.0 };
		window::center(&*name);
		// 多了一行提示，导航能用的高度就小了。
		window::reveal(page.name());
		self.finder.shown = Some(Shown { name, hint, until: now() + last });
	}

	fn jump_chosen(&mut self) {
		if let Some(&index) = self.finder.found.get(self.finder.at) {
			self.jump(index);
		}
	}

	/// 搜索框和提示。
	pub(super) fn find_box(&self) -> N {
		let finder = &self.finder;
		let shown = Field { text: finder.typed.clone(), hint: find::title().to_owned(), lines: 1, inset: (20.0, if finder.typed.is_empty() { 0.0 } else { 24.0 }), ..Default::default() };
		let field = field(shown, Self::look_up).entered(Self::jump_chosen).named(find::title()).tip(find::tip()).tall(34.0);
		let clear = press(stack(vec![glyph('\u{E894}', 10.0).at(Align::Center)]), |w: &mut Self| w.look_up(String::new())).aside().back(Back::Subtle).corner(4.0).fixed(24.0).tall(24.0).named(format!("{} · {}", find::title(), t::clear()));
		let marks = row(vec![
			glyph('\u{E721}', 14.0).faint(0.75).margin(10.0, 0.0, 0.0, 0.0).at(Align::Center),
			nothing().fill(),
			clear.margin(0.0, 0.0, 5.0, 0.0).at(Align::Center).when(!finder.typed.is_empty()),
		]);
		column(vec![stack(vec![field, marks]).margin(0.0, 0.0, 16.0, 10.0), finder.guidance().map_or_else(nothing, |told| hint(told).live().margin(6.0, 0.0, 18.0, 10.0))])
	}

	/// 正在找的时候代替导航的结果。
	pub(super) fn results(&self) -> Option<N> {
		let finder = &self.finder;
		if !finder.searching() {
			return None;
		}
		if finder.found.is_empty() {
			return Some(column(vec![hint(t::search_no_matches()).live().margin(10.0, 8.0, 18.0, 0.0)]).growing());
		}
		let rows = finder.found.iter().enumerate().map(|(i, &index)| {
			let entry = &finder.entries()[index];
			press(column(vec![text(&entry.title.shown), hint(&entry.path)]), move |w: &mut Self| w.jump(index))
				.aside()
				.back(Back::Item(i == finder.at))
				.corner(6.0)
				.padding(10.0, 7.0, 10.0, 7.0)
				.margin(0.0, 1.0, 16.0, 1.0)
				.named(row_name(entry))
		});
		Some(scroll(column(rows.collect()).list(t::setting_matches())).growing())
	}

	/// 焦点到了叫这个名字的控件上。离开搜索框就不找了，导航照原样显示。
	pub(super) fn focus_moved(&mut self, name: &str) -> bool {
		self.finder.focused = name == find::title();
		if self.finder.focused || self.finder.typed.is_empty() {
			return false;
		}
		(self.finder.typed, self.finder.found, self.finder.at) = (String::new(), Vec::new(), 0);
		true
	}

	/// 按了 Ctrl+F。
	pub(super) fn find_key(&mut self, stroke: Stroke) -> bool {
		if self.finder.recording || self.dialog.is_some() || stroke != (Stroke { code: VK_F.0, control: true, ..Default::default() }) {
			return false;
		}
		window::focus_on(find::title());
		true
	}

	/// 在搜索框里按的上下键和 Esc。
	pub(super) fn result_key(&mut self, stroke: Stroke) -> bool {
		let finder = &mut self.finder;
		if !finder.focused && finder.typed.is_empty() {
			return false;
		}
		if stroke.is(VK_ESCAPE) {
			if finder.typed.is_empty() {
				finder.shown = None;
				window::focus_on(self.page.name());
			} else {
				self.look_up(String::new());
			}
			return true;
		}
		if finder.found.is_empty() || !(stroke.is(VK_UP) || stroke.is(VK_DOWN)) {
			return false;
		}
		finder.at = if stroke.is(VK_UP) { finder.at.saturating_sub(1) } else { (finder.at + 1).min(finder.found.len() - 1) };
		self.show_result();
		true
	}
}

#[cfg(test)]
mod tests {
	use serde::Deserialize;

	use super::*;

	/// 正式版搜出来的结果，由 `SettingsWindow` 自己的代码导出。
	#[derive(Deserialize)]
	struct Sample {
		/// 全部的项，标题和路径。
		all: Vec<(String, String)>,
		/// 搜的字和各个结果的序号。
		found: Vec<(String, Vec<usize>)>,
	}

	/// 有没有哪个名称的首字母是输入的这几个。正式版没有这条规则。
	fn abbreviated(entry: &Entry, typed: &str) -> bool {
		let names = [&entry.title.shown, &entry.page_name.shown].into_iter().chain(entry.section.iter().map(|s| &s.shown)).chain(entry.aliases.iter().map(|a| &a.0));
		let words: Vec<String> = typed.split_whitespace().map(str::to_owned).chain([pinyin::query(typed)]).collect();
		names.into_iter().any(|name| words.iter().any(|word| initials(name, word).is_some()))
	}

	#[test]
	fn words_can_be_shortened_to_their_initials() {
		let titles = |language, typed: &str| {
			let entries = read(language, catalog);
			search(&entries, typed).into_iter().map(|i| entries[i].title.shown.clone()).collect::<Vec<_>>()
		};
		let (chinese, english) = (|typed| titles(Language::Chinese, typed), |typed| titles(Language::English, typed));
		assert_eq!([&chinese("ql")[0], &chinese("ptp")[0], &chinese("tp")[0]], ["QuickLook", "PowerToys Peek", "PowerToys Peek"]);
		// Windows Hello 只写在别名里，几个单词都打全了才算。
		assert!(chinese("wh").iter().any(|title| title == t::lock_method_label()));
		assert_eq!(english("be")[0], "Background effect");
		// 单词的次序不对就搜不到。
		assert_eq!(english("dcthq"), [""; 0]);
	}

	/// 拼音和首字母每一项都搜得到。
	#[test]
	fn everything_is_found_by_sound() {
		let entries = read(Language::Chinese, catalog);
		for (i, entry) in entries.iter().enumerate() {
			let sounds = |short: bool| entry.title.shown.chars().filter(|c| c.is_alphanumeric()).map(|c| pinyin::first(c).map_or_else(|| c.to_string(), |s| s[..if short { 1 } else { s.len() }].to_owned())).collect::<String>();
			for typed in [sounds(false), sounds(true)] {
				assert!(search(&entries, &typed).contains(&i), "{} 用 {typed} 搜不到", entry.title.shown);
			}
		}
	}

	#[test]
	fn finds_the_same_as_the_original() {
		let samples: [Sample; 2] = serde_json::from_str(include_str!("../../../fixtures/settings-search.json")).unwrap();
		for (language, sample) in [Language::Chinese, Language::English].into_iter().zip(samples) {
			let mut entries = read(language, catalog);
			// 结果是 1.27.1 导出的，那时还没有换版本的这两项。
			let later = read(language, || [swap::section_backups(), swap::label()]);
			entries.retain(|entry| !later.contains(&entry.title.shown.as_str()));
			let all: Vec<(String, String)> = entries.iter().map(|e| (e.title.shown.clone(), e.path.clone())).collect();
			assert_eq!(all, sample.all);
			for (typed, mut wanted) in sample.found {
				// 导出时直接调用了查找的函数。正式版的界面上只有空格时不去找，显示导航。
				if typed.trim().is_empty() {
					wanted.clear();
				}
				let found = search(&entries, &typed);
				assert!(wanted.iter().all(|i| found.contains(i)), "{typed} 少了几项");
				// 按首字母找到的是多出来的，去掉以后要一样。
				let others = |all: &[usize]| all.iter().copied().filter(|&i| !abbreviated(&entries[i], &typed)).collect::<Vec<_>>();
				assert_eq!(others(&found), others(&wanted), "{typed}：{:?}", found.iter().map(|&i| &all[i]).collect::<Vec<_>>());
			}
		}
	}
}
