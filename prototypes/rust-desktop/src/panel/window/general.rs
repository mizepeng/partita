//! 「常规」「桌面」「分区」「隐私模式」几页，都是一项一项的开关。

use super::super::parts::*;
use super::*;
use crate::hello::Hello;
use crate::hotkey::Hotkey;
use crate::panel::Errand;
use crate::settings::{FenceLockMethod, HideTarget, PrivacyContent, PrivacyReveal, StartupVisibility, TabAlignment, parse_color};
use crate::text::arrange;

const TARGETS: [HideTarget; 3] = [HideTarget::All, HideTarget::Icons, HideTarget::Fences];

fn target_name(target: HideTarget) -> &'static str {
	match target {
		HideTarget::All => text::hide_all(),
		HideTarget::Icons => text::hide_icons(),
		HideTarget::Fences => text::hide_fences(),
	}
}

/// 离开分区多久再锁上，秒。
const RELOCK: [f64; 8] = [0.0, 1.0, 3.0, 5.0, 10.0, 30.0, 60.0, 300.0];

/// 几个选项的下拉框。
pub(super) fn options<V: Copy + PartialEq + 'static>(all: &[V], name: impl Fn(V) -> String, now: V, act: impl Fn(&mut AppSettings, V) + 'static) -> N {
	let values = all.to_vec();
	combo(all.iter().map(|&v| name(v)), all.iter().position(|&v| v == now), move |w: &mut Window, i| w.change(|s| act(s, values[i])))
}

/// 一项开关。
pub(super) fn switch(label: &str, about: &str, on: bool, act: impl Fn(&mut AppSettings, bool) + 'static) -> N {
	tick(label, about, on, move |w: &mut Window| w.change(|s| act(s, !on)))
}

/// 光是一个勾选框，不带卡片。
pub(super) fn mark(label: &str, about: &str, on: bool, act: impl Fn(&mut AppSettings, bool) + 'static) -> N {
	check(on, words(label, about), move |w: &mut Window| w.change(|s| act(s, !on))).named(label)
}

/// 标题、说明和下面的滑块。
fn dial(label: &str, about: &str, (from, to, step): (f64, f64, f64), value: f64, shown: String, wide: f32, act: impl Fn(&mut AppSettings, f64) + 'static) -> N {
	let slider = slider(from, to, step, value, move |w: &mut Window, (v, _)| w.change(|s| act(s, v))).named(label);
	card(column(vec![words(label, about), measured(slider, shown, wide).margin(0.0, 8.0, 0.0, 0.0)]))
}

fn wait(value: i32) -> String {
	if value == 0 { t::immediately().to_owned() } else { t::milliseconds(value) }
}

impl Window {
	/// 每页最下面的「恢复默认」。
	pub(super) fn restore_row(&self) -> N {
		let page = self.page;
		let button = button(t::reset_page_button(), move |w: &mut Self| {
			w.confirm(t::reset_page_title(), t::reset_page_confirm(page), t::reset_page_button(), move |w| w.restore_page(page));
		});
		card(beside(text(t::reset_page_label()), button)).margin(0.0, 16.0, 0.0, 4.0)
	}

	/// 一页的设置改回新装时的默认值。
	pub(super) fn restore_page(&mut self, page: Page) {
		self.drafts.clear();
		if page == Page::General {
			self.startup = Some(true);
			self.ask_startup(Some(true));
			self.stop_search();
		}
		self.change(|s| reset(s, page));
	}

	/// 录快捷键的一行。`old` 是现在的，清掉就是空的。
	/// `taken` 是已经被别的程序占用了，没有生效。
	fn hotkey_row(&self, label: &str, about: &str, (old, taken): (&str, bool), act: fn(&mut AppSettings, String)) -> N {
		let shown = Hotkey::parse(old).map_or_else(|| t::hotkey_not_set().to_owned(), |h| h.to_string());
		let keys = keys(shown, t::hotkey_press().to_owned(), move |w: &mut Self, key: Hotkey| w.change(|s| act(s, key.to_string()))).named(label).fixed(170.0);
		let clear = button(t::clear(), move |w: &mut Self| w.change(|s| act(s, String::new()))).margin(8.0, 0.0, 0.0, 0.0).at(Align::Center).named(format!("{label} · {}", t::clear()));
		let told = words(label, about);
		let told = if taken { column(vec![told, caution(t::hotkey_in_use(old))]) } else { told };
		card(beside(told, row(vec![keys, clear])))
	}

	/// 一块颜色和旁边的色号框，`old` 是现在的颜色。
	pub(super) fn color_box(&self, key: &str, name: &str, old: &str, act: fn(&mut AppSettings, String)) -> N {
		let now = parse_color(old);
		let pick = move |w: &mut Self| {
			if let Some(color) = w.pick_color(now) {
				w.change(|s| act(s, hex(color)));
			}
		};
		let typed = move |w: &mut Self, text: &str| {
			let text = text.trim();
			let text = if text.starts_with('#') { text.to_owned() } else { format!("#{text}") };
			if let Some(color) = parse_color(&text) {
				w.change(|s| act(s, hex(color)));
			}
		};
		row(vec![
			swatch(now, 24.0, 2.0, t::pick_color(), pick).named(format!("{name} · {}", t::pick_color())).at(Align::Center),
			self.late(key, name, &now.map_or_else(|| old.to_owned(), hex), typed).fixed(120.0).margin(8.0, 0.0, 0.0, 0.0),
		])
	}

	/// 允许或者不允许速览搜索锁着的桌面分区。有锁着的时，打开前要先验证，不然能打开设置就能绕过密码锁。
	fn search_locked(&mut self) {
		if !self.settings.peek_search_locked_zones && self.settings.fences.iter().any(|f| !f.is_portal && f.password_locked) {
			self.deed(Deed::Lock(Errand::Search));
		} else {
			self.change(|s| s.peek_search_locked_zones = !s.peek_search_locked_zones);
		}
	}

	pub(super) fn general(&self) -> Vec<N> {
		let s = &self.settings;
		const LANGUAGES: [LanguagePreference; 3] = [LanguagePreference::FollowSystem, LanguagePreference::Chinese, LanguagePreference::English];
		let language = combo(LANGUAGES.map(t::language_name), LANGUAGES.iter().position(|&l| l == s.language), |w: &mut Self, i| w.choose_language(LANGUAGES[i]));
		let (startup, trying) = (self.startup.unwrap_or(false), crate::trial::active());
		vec![
			page_title(t::page_general()),
			section(t::language_section()),
			card(beside(words(t::language_title(), t::language_hint()), language.named(t::language_title()).fixed(150.0))),
			section(t::section_startup()),
			usable(
				tick(t::auto_start_label(), if trying { t::auto_start_in_trial() } else { t::auto_start_hint() }, startup && !trying, move |w: &mut Self| {
					w.startup = Some(!startup);
					w.ask_startup(Some(!startup));
				}),
				self.startup.is_some() && !trying,
			),
			section(t::section_search()),
			self.hotkey_row(t::peek_hotkey_label(), t::peek_hotkey_hint(), (&s.peek_hotkey, self.state.peek_taken), |s, key| s.peek_hotkey = key),
			tick(t::peek_search_label(), t::peek_search_hint(), s.peek_show_search, |w: &mut Self| {
				w.change(|s| s.peek_show_search = !s.peek_show_search);
				if w.settings.peek_show_search { w.scan_search() } else { w.stop_search() }
			}),
			usable(tick(t::peek_search_locked_label(), t::peek_search_locked_hint(), s.peek_search_locked_zones, Self::search_locked), s.peek_show_search),
			self.search_card(),
			section(t::section_preview()),
			self.preview_card(),
			section(t::section_performance()),
			switch(t::hardware_acceleration_label(), t::hardware_acceleration_hint(), s.hardware_acceleration, |s, on| s.hardware_acceleration = on),
			self.restore_row(),
		]
	}

	/// 换界面语言。真的会变才问要不要重启，用换了以后的语言问。
	fn choose_language(&mut self, language: LanguagePreference) {
		self.change(|s| s.language = language);
		let target = resolve(language);
		if target != text::language() {
			let (title, words, buttons) = t::language_restart(target);
			self.ask(title, words, &buttons, |w, i| {
				if i == 0 {
					w.deed(Deed::Restart);
				}
			});
		}
	}

	pub(super) fn desktop(&self) -> Vec<N> {
		const SHOWN: [StartupVisibility; 3] = [StartupVisibility::Show, StartupVisibility::Hide, StartupVisibility::Restore];
		let s = &self.settings;
		let on = s.double_click_to_hide;
		let hidden = options(&TARGETS, |v| target_name(v).to_owned(), s.double_click_target, |s, v| s.double_click_target = v);
		let double_click = beside(
			mark(t::double_click_hide_label(), t::double_click_hide_hint(), on, |s, on| s.double_click_to_hide = on),
			hidden.named(text::menu_double_click()).fixed(170.0).enabled(on),
		);
		let start = row(vec![
			options(&SHOWN, |v| t::startup_visibility_name(v).to_owned(), s.startup_visibility, |s, v| s.startup_visibility = v).named(t::startup_visibility_label()).fixed(170.0),
			options(&TARGETS, |v| target_name(v).to_owned(), s.startup_hide_target, |s, v| s.startup_hide_target = v)
				.named(format!("{} · {}", t::startup_visibility_label(), t::startup_visibility_name(StartupVisibility::Hide)))
				.fixed(170.0)
				.margin(8.0, 0.0, 0.0, 0.0)
				.enabled(s.startup_visibility == StartupVisibility::Hide),
		]);
		vec![
			page_title(Page::Desktop.name()),
			hint(t::desktop_page_hint()),
			section(t::section_mouse()),
			card(double_click),
			usable(card(column(vec![words(t::startup_visibility_label(), t::startup_visibility_hint()), start.margin(0.0, 8.0, 0.0, 0.0)])), on),
			switch(t::draw_to_create_label(), t::draw_to_create_hint(), s.draw_to_create, |s, on| s.draw_to_create = on),
			switch(t::single_click_desktop_label(), t::single_click_desktop_hint(), s.desktop_single_click_open, |s, on| s.desktop_single_click_open = on),
			section(t::section_context_menu()),
			switch(t::show_in_desktop_menu_label(), t::show_in_desktop_menu_hint(), s.desktop_context_menu, |s, on| s.desktop_context_menu = on),
			self.restore_row(),
		]
	}

	pub(super) fn zones(&self) -> Vec<N> {
		let s = &self.settings;
		let sides = options(&[TabAlignment::Left, TabAlignment::Right], |v| t::tab_alignment_name(v).to_owned(), s.tab_alignment, |s, v| s.tab_alignment = v);
		let wide = |v: f64| if v == 0.0 { t::snap_gap_touching().to_owned() } else { format!("{v:.0}") };
		let act = |label: &str, deed: Deed| button(label, move |w: &mut Self| w.deed(deed.clone())).margin(0.0, 0.0, 8.0, 0.0);
		vec![
			page_title(Page::Zones.name()),
			switch(t::raise_fence_on_click_label(), t::raise_fence_on_click_hint(), s.raise_fence_on_click, |s, on| s.raise_fence_on_click = on),
			section(t::section_icons()),
			switch(t::single_click_fence_label(), t::single_click_fence_hint(), s.fence_single_click_open, |s, on| s.fence_single_click_open = on),
			section(t::section_roll_up()),
			switch(t::hover_expand_label(), t::hover_expand_hint(), s.expand_on_hover, |s, on| s.expand_on_hover = on),
			switch(t::yield_after_open_label(), t::yield_after_open_hint(), s.yield_after_open, |s, on| s.yield_after_open = on),
			dial(t::collapse_delay_label(), "", (100.0, 2000.0, 100.0), f64::from(s.collapse_delay), t::milliseconds(s.collapse_delay), 72.0, |s, v| s.collapse_delay = v as i32),
			switch(t::show_title_bars_label(), t::show_title_bars_hint(), s.show_title_bars, |s, on| s.show_title_bars = on),
			// 总开关关着时，卷起后标题栏本来就藏着。
			usable(switch(t::auto_hide_label(), t::auto_hide_hint(), s.auto_hide, |s, on| s.auto_hide = on), s.show_title_bars),
			switch(t::auto_hide_line_label(), t::auto_hide_line_hint(), s.auto_hide_show_line, |s, on| s.auto_hide_show_line = on),
			usable(
				card(beside(text(t::auto_hide_line_color_label()), self.color_box("line", t::auto_hide_line_color_label(), &s.auto_hide_line_color, |s, c| s.auto_hide_line_color = c))),
				s.auto_hide_show_line,
			),
			dial(t::auto_hide_reveal_delay_label(), "", (0.0, 1000.0, 50.0), f64::from(s.auto_hide_reveal_delay), wait(s.auto_hide_reveal_delay), 72.0, |s, v| {
				s.auto_hide_reveal_delay = v as i32;
			}),
			section(t::section_tabs()),
			switch(t::tabs_fill_label(), t::tabs_fill_hint(), s.tabs_fill_width, |s, on| s.tabs_fill_width = on),
			usable(card(beside(words(t::tab_alignment_label(), t::tab_alignment_hint()), sides.named(t::tab_alignment_label()).fixed(150.0))), !s.tabs_fill_width),
			switch(t::tab_hover_label(), t::tab_hover_hint(), s.switch_tab_on_hover, |s, on| s.switch_tab_on_hover = on),
			usable(
				dial(t::tab_hover_delay_label(), "", (0.0, 1000.0, 50.0), f64::from(s.tab_hover_delay), wait(s.tab_hover_delay), 72.0, |s, v| s.tab_hover_delay = v as i32),
				s.switch_tab_on_hover,
			),
			section(t::section_move_resize()),
			switch(t::snap_label(), t::snap_hint(), s.snap_to_edges, |s, on| s.snap_to_edges = on),
			switch(t::snap_grid_label(), t::snap_grid_hint(), s.snap_to_grid, |s, on| s.snap_to_grid = on),
			usable(dial(t::snap_gap_label(), t::snap_gap_hint(), (0.0, 24.0, 2.0), s.snap_gap, wide(s.snap_gap), 64.0, |s, v| s.snap_gap = v), s.snap_to_edges),
			usable(dial(arrange::margin_label(), arrange::margin_hint(), (0.0, 48.0, 2.0), s.snap_screen_margin, wide(s.snap_screen_margin), 64.0, |s, v| s.snap_screen_margin = v), s.snap_to_edges),
			usable(switch(arrange::guides_label(), arrange::guides_hint(), s.show_snap_guides, |s, on| s.show_snap_guides = on), s.snap_to_edges),
			section(t::folder_zones()),
			switch(t::show_hidden_label(), t::show_hidden_hint(), s.show_hidden_files, |s, on| s.show_hidden_files = on),
			switch(t::open_folders_in_explorer_label(), t::open_folders_in_explorer_hint(), s.open_portal_folders_in_explorer, |s, on| s.open_portal_folders_in_explorer = on),
			section(t::section_manage_zones()),
			card(row(vec![act(text::new_fence_title(), Deed::NewZone), act(t::new_portal_fence_button(), Deed::NewFolderZone), act(t::tidy_up_button(), Deed::TidyUp)])),
			self.restore_row(),
		]
	}

	pub(super) fn privacy(&self) -> Vec<N> {
		const REVEAL: [PrivacyReveal; 3] = [PrivacyReveal::Hover, PrivacyReveal::DesktopActive, PrivacyReveal::Never];
		type Pick = fn(&mut AppSettings) -> &mut PrivacyContent;
		let s = &self.settings;
		let areas = s.privacy_areas;
		// 桌面图标没有标题，留出位置和下面的对齐。
		let area = |label: &'static str, about: &str, now: PrivacyContent, titled: bool, pick: Pick| {
			let part = |name: &'static str, on: bool, act: fn(&mut PrivacyContent, bool)| {
				check(on, text(name).unwrapped(), move |w: &mut Self| w.change(|s| act(pick(s), !on))).named(format!("{label} · {name}")).margin(12.0, 0.0, 0.0, 0.0)
			};
			let titles = part(t::privacy_titles(), now.titles && titled, |a, on| a.titles = on);
			card(beside(
				words(label, about),
				row(vec![
					part(t::privacy_icons(), now.icons, |a, on| a.icons = on),
					part(text::menu_icon_names(), now.names, |a, on| a.names = on),
					if titled { titles } else { titles.enabled(false).faint(0.0).named("") },
				]),
			))
		};
		let any = |a: PrivacyContent| a.icons || a.names;
		let nothing_checked = !any(areas.desktop_icons) && [areas.desktop_fences, areas.portal_fences, areas.smart_fences].iter().all(|&a| !any(a) && !a.titles);
		let blur = f64::from(s.privacy_blur_level);
		// 配置里写了别的秒数，也列出来。
		let mut delays = RELOCK.to_vec();
		if !delays.contains(&s.fence_relock_seconds) {
			delays.push(s.fence_relock_seconds);
			delays.sort_by(f64::total_cmp);
		}
		let relock = options(&delays, t::relock_delay, s.fence_relock_seconds, |s, v| s.fence_relock_seconds = v);
		vec![
			page_title(Page::Privacy.name()),
			switch(t::menu_privacy_mode_label(), t::privacy_mode_hint(), s.privacy_mode, |s, on| s.privacy_mode = on),
			section(t::section_privacy_what()),
			area(t::privacy_desktop_icons(), t::privacy_desktop_icons_hint(), areas.desktop_icons, false, |s| &mut s.privacy_areas.desktop_icons),
			area(t::privacy_desktop_fences(), t::privacy_desktop_fences_hint(), areas.desktop_fences, true, |s| &mut s.privacy_areas.desktop_fences),
			area(t::folder_zones(), t::privacy_portal_fences_hint(), areas.portal_fences, true, |s| &mut s.privacy_areas.portal_fences),
			area(t::privacy_smart_fences(), t::privacy_smart_fences_hint(), areas.smart_fences, true, |s| &mut s.privacy_areas.smart_fences),
			caution(t::privacy_nothing_checked()).when(nothing_checked),
			section(t::section_other()),
			card(column(vec![gauge(t::blur_label(), 80.0, slider(1.0, 10.0, 1.0, blur, |w: &mut Self, (v, _)| w.change(|s| s.privacy_blur_level = v as i32)), format!("{blur:.0}")), hint(t::privacy_blur_hint())])),
			card(beside(
				words(t::privacy_reveal_label(), t::privacy_reveal_hint()),
				options(&REVEAL, |v| t::privacy_reveal_name(v).to_owned(), s.privacy_reveal, |s, v| s.privacy_reveal = v).named(t::privacy_reveal_label()).fixed(220.0),
			)),
			self.hotkey_row(t::privacy_hotkey_label(), t::privacy_hotkey_hint(), (&s.privacy_hotkey, self.state.privacy_taken), |s, key| s.privacy_hotkey = key),
			self.method_row(),
			self.password_row(),
			card(beside(words(t::relock_delay_label(), t::relock_delay_hint()), relock.named(t::relock_delay_label()).fixed(170.0))),
			self.restore_row(),
		]
	}
}

impl Window {
	/// 分区密码锁的解锁方式。换的时候要当场验证或者设密码，没换成就还是原来的。
	fn method_row(&self) -> N {
		const METHODS: [FenceLockMethod; 2] = [FenceLockMethod::Password, FenceLockMethod::WindowsHello];
		let s = &self.settings;
		let (now, backup) = (s.fence_lock_method, s.fence_lock_password.is_some());
		let by_hello = now == FenceLockMethod::WindowsHello;
		let status = match &self.hello {
			None | Some(Ok(Hello::Ready)) => None,
			Some(Ok(state)) => Some(text::lock::hello_status(*state, by_hello, backup)),
			Some(Err(error)) => Some(t::hello_check_failed(error)),
		};
		let item = |method: FenceLockMethod| match method {
			FenceLockMethod::Password => Item { text: t::lock_method_password().to_owned(), ..Default::default() },
			// 正选着它就不变灰，免得现在的选项成了选不了的。
			FenceLockMethod::WindowsHello => Item { text: "Windows Hello".to_owned(), disabled: status.is_some() && !by_hello, ..Default::default() },
		};
		let choose = combo_of(METHODS.map(item).to_vec(), METHODS.iter().position(|&m| m == now), move |w: &mut Self, i| {
			if METHODS[i] != now {
				w.deed(Deed::Lock(Errand::Method(METHODS[i])));
			}
		});
		let left = column(vec![words(t::lock_method_label(), t::lock_method_hint()), status.map_or_else(nothing, caution)]);
		card(beside(left, choose.named(t::lock_method_label()).fixed(170.0)))
	}

	/// 设置、修改和清除分区密码锁的密码。
	/// 设置或者修改密码的那个按钮写着什么。
	pub(super) fn password_button(&self) -> &'static str {
		let s = &self.settings;
		t::fence_lock_password_button(s.fence_lock_password.is_some(), s.fence_lock_method == FenceLockMethod::WindowsHello)
	}

	fn password_row(&self) -> N {
		let s = &self.settings;
		let (set, by_hello) = (s.fence_lock_password.is_some(), s.fence_lock_method == FenceLockMethod::WindowsHello);
		let locked = s.fences.iter().filter(|f| f.password_locked).count();
		let buttons = row(vec![
			button(self.password_button(), |w: &mut Self| w.deed(Deed::Lock(Errand::Change))),
			button(t::clear_password(), |w: &mut Self| w.deed(Deed::Lock(Errand::Clear))).enabled(set).margin(8.0, 0.0, 0.0, 0.0),
		]);
		card(beside(column(vec![words(t::password_lock_label(), t::password_lock_hint()), hint(t::fence_lock_status(by_hello, set, locked))]), buttons))
	}
}

/// 把一页的设置改回新装时的默认值，只有带「恢复默认」按钮的几页才有。
pub(super) fn reset(s: &mut AppSettings, page: Page) {
	let new = AppSettings::default();
	macro_rules! put {
		($($field:ident),* $(,)?) => {
			{ $(s.$field = new.$field.clone();)* }
		};
	}
	match page {
		Page::General => {
			put!(language, peek_hotkey, peek_show_search, peek_search_locked_zones, file_search_enabled, use_external_everything, resume_bundled_folder_search, preview_follows_appearance, preview_background, custom_preview_path, custom_preview_args, hardware_acceleration);
			s.set_preview(new.preview());
		}
		Page::Desktop => put!(double_click_to_hide, double_click_target, startup_visibility, startup_hide_target, draw_to_create, desktop_single_click_open, desktop_context_menu),
		Page::Zones => put!(
			expand_on_hover, yield_after_open, raise_fence_on_click, fence_single_click_open, collapse_delay, show_title_bars, auto_hide, auto_hide_show_line, auto_hide_line_color,
			auto_hide_reveal_delay, tabs_fill_width, tab_alignment, switch_tab_on_hover, tab_hover_delay, snap_to_edges, snap_to_grid, snap_gap, snap_screen_margin, show_snap_guides,
			show_hidden_files, open_portal_folders_in_explorer,
		),
		Page::Appearance => {
			put!(
				default_color, default_opacity, content_follows_opacity, staff_in_title_bar, bar_lines_between_tabs, staff_behind_icons, glass_material, glass_quality, glass_auto_capture,
				blur_radius, default_border, corner_radius, settings_follows_appearance, settings_background, default_icon_size, default_icon_size_dip, default_icon_horizontal_spacing, default_icon_vertical_spacing, fence_font_family, fence_font_size, desktop_font_family, desktop_font_size, show_icon_names, follow_text_scale,
				text_shadow, flight_animation, thumbnail_extensions,
			);
			s.set_effect(new.effect());
		}
		Page::Privacy => put!(privacy_mode, privacy_areas, privacy_blur_level, privacy_reveal, privacy_hotkey, fence_relock_seconds),
		Page::Overlays => put!(overlay_mode, show_shortcut_arrows, show_share_overlay, show_other_system_overlays, custom_overlay_handlers),
		Page::Rules | Page::Backup | Page::Reset | Page::Help | Page::Credits | Page::About => {}
	}
}
