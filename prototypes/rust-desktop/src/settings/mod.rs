//! 全部设置和全部分区，格式与 WPF 版的 `settings.json` 相同，两边可以互相读。
//! 不认识的字段原样留着再写回去，免得新版本的设置经过这里就丢了。

pub mod categories;
pub mod glass;
pub mod icons;
mod kept;
pub mod rules;
pub mod store;
pub mod switch;

use std::collections::BTreeMap;

use serde::de::{DeserializeOwned, MapAccess, Visitor};
use serde::ser::SerializeMap;
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use serde_json::{Map, Value};
use windows::Win32::System::Com::CoCreateGuid;

use crate::model::Rect;
use crate::text::{self, same};
use glass::{GlassQuality, GlassStyle};
pub use kept::Kept;
use rules::{OrganizeRule, SmartFilter};

macro_rules! choices {
	($($(#[$note:meta])* $name:ident { $first:ident $(, $other:ident)* $(,)? })*) => {
		$($(#[$note])*
		#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
		pub enum $name {
			#[default]
			$first,
			$($other,)*
		}

		impl $name {
			/// 存在配置里的名称，按编号排。
			#[allow(dead_code)]
			const NAMES: &[&str] = &[stringify!($first), $(stringify!($other),)*];
		})*
	};
}

choices! {
	SortField { Name, Type, Size, Modified, Custom }
	/// 角标跟系统一样取，还是按自己排的顺序取。
	OverlayMode { FollowSystem, Custom }
	PreviewProvider { None, QuickLook, PowerToysPeek, Seer, Custom, Pulse, BuiltIn }
	IconSizeMode { Medium, Small, Large, ExtraLarge }
	FenceView { Icons, List, Details }
	/// 分区卷起后收向哪条边，标题栏就在这一侧。
	RollEdge { Top, Bottom, Left, Right }
	HideTarget { All, Icons, Fences }
	LanguagePreference { FollowSystem, Chinese, English }
	StartupVisibility { Show, Hide, Restore }
	/// 保存时没有液态玻璃，它写成毛玻璃加一个标记，旧版也能读。
	BackgroundEffect { Translucent, Blur, Acrylic, LiquidGlass }
	TabAlignment { Left, Right }
	FenceLockMethod { Password, WindowsHello }
	/// 隐私模式下打码的内容什么时候露出来。
	PrivacyReveal { Hover, DesktopActive, Never }
}

impl BackgroundEffect {
	/// 菜单和设置里的次序。
	pub const ALL: [Self; 4] = [Self::Translucent, Self::Blur, Self::Acrylic, Self::LiquidGlass];
}

impl IconSizeMode {
	pub fn dip(self) -> i32 {
		match self {
			Self::Small => 32,
			Self::Medium => 48,
			Self::Large => 64,
			Self::ExtraLarge => 96,
		}
	}
}

impl HideTarget {
	/// 要不要藏图标、要不要藏分区。
	pub fn parts(self) -> (bool, bool) {
		match self {
			Self::All => (true, true),
			Self::Icons => (true, false),
			Self::Fences => (false, true),
		}
	}
}

/// 保持先后顺序的键值表，按键查找时不区分大小写。
#[derive(Clone, Debug, PartialEq)]
pub struct Pairs<T>(pub Vec<(String, T)>);

impl<T> Default for Pairs<T> {
	fn default() -> Self {
		Self(Vec::new())
	}
}

impl<T> Pairs<T> {
	pub fn get(&self, key: &str) -> Option<&T> {
		self.0.iter().find(|(k, _)| same(k, key)).map(|(_, v)| v)
	}

	pub fn set(&mut self, key: &str, value: T) {
		match self.0.iter_mut().find(|(k, _)| same(k, key)) {
			Some(pair) => pair.1 = value,
			None => self.0.push((key.to_owned(), value)),
		}
	}

	pub fn remove(&mut self, key: &str) -> Option<T> {
		self.0.iter().position(|(k, _)| same(k, key)).map(|at| self.0.remove(at).1)
	}
}

impl<T: Serialize> Serialize for Pairs<T> {
	fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
		let mut map = serializer.serialize_map(Some(self.0.len()))?;
		for (key, value) in &self.0 {
			map.serialize_entry(key, value)?;
		}
		map.end()
	}
}

impl<'de, T: Deserialize<'de>> Deserialize<'de> for Pairs<T> {
	fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
		struct Reader<T>(std::marker::PhantomData<T>);
		impl<'de, T: Deserialize<'de>> Visitor<'de> for Reader<T> {
			type Value = Pairs<T>;

			fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
				f.write_str("一个对象")
			}

			fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
				let mut pairs = Pairs::default();
				while let Some((key, value)) = map.next_entry::<String, T>()? {
					pairs.set(&key, value);
				}
				Ok(pairs)
			}
		}
		deserializer.deserialize_map(Reader(std::marker::PhantomData))
	}
}

/// 后来加的设置写坏了只丢这一项，不连累整份配置。
fn lenient<'de, D: Deserializer<'de>, T: DeserializeOwned + Default>(deserializer: D) -> Result<T, D::Error> {
	Ok(serde_json::from_value(Value::deserialize(deserializer)?).unwrap_or_default())
}

fn is_false(value: &bool) -> bool {
	!value
}

/// 隐私模式在一个区域里打码哪些内容。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "PascalCase")]
pub struct PrivacyContent {
	pub icons: bool,
	pub names: bool,
	/// 散放的桌面图标没有标题，始终为否。
	pub titles: bool,
	#[serde(flatten)]
	pub extra: Kept,
}

impl PrivacyContent {
	const NONE: Self = Self { icons: false, names: false, titles: false, extra: Kept::NONE };
	const ALL: Self = Self { icons: true, names: true, titles: true, extra: Kept::NONE };
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase")]
pub struct PrivacyAreas {
	#[serde(default)]
	pub desktop_icons: PrivacyContent,
	#[serde(default)]
	pub desktop_fences: PrivacyContent,
	#[serde(default)]
	pub portal_fences: PrivacyContent,
	#[serde(default)]
	pub smart_fences: PrivacyContent,
	/// 旧配置没有这一项，读完要按旧的开关补。
	#[serde(skip)]
	missing: bool,
	#[serde(flatten)]
	pub extra: Kept,
}

impl PrivacyAreas {
	/// 四个区域都用旧版的全局开关。
	fn from_legacy(icons: bool, names: bool, titles: bool) -> Self {
		let fence = PrivacyContent { icons, names, titles, extra: Kept::NONE };
		Self {
			desktop_icons: PrivacyContent { titles: false, ..fence },
			desktop_fences: fence,
			portal_fences: fence,
			smart_fences: fence,
			missing: false,
			extra: Kept::NONE,
		}
	}

	fn missing() -> Self {
		Self { missing: true, ..Self::default() }
	}
}

impl Default for PrivacyAreas {
	fn default() -> Self {
		Self {
			desktop_icons: PrivacyContent::NONE,
			desktop_fences: PrivacyContent::ALL,
			portal_fences: PrivacyContent::ALL,
			smart_fences: PrivacyContent::ALL,
			missing: false,
			extra: Kept::NONE,
		}
	}
}

/// 自定义顺序里的一个角标处理程序。
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "PascalCase")]
pub struct OverlayHandler {
	pub id: String,
	pub enabled: bool,
	#[serde(flatten)]
	pub extra: Kept,
}

/// 分区在某个缩放比例下的位置，屏幕物理像素。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "PascalCase")]
pub struct FenceBounds {
	pub x: i32,
	pub y: i32,
	pub width: i32,
	pub height: i32,
	#[serde(flatten)]
	pub extra: Kept,
}

/// 分区在某种显示器组合下的位置，以及当时的缩放和标题栏在哪边。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "PascalCase")]
pub struct FenceLayout {
	pub x: i32,
	pub y: i32,
	pub width: i32,
	pub height: i32,
	pub dpi: i32,
	pub roll_edge: RollEdge,
	#[serde(flatten)]
	pub extra: Kept,
}

/// 自由摆放时一个图标所在的格子。
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "PascalCase")]
pub struct FreeCell {
	pub key: String,
	pub column: i32,
	pub row: i32,
	#[serde(flatten)]
	pub extra: Kept,
}

/// 合并成标签页的一组分区，位置和大小全组一致。
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "PascalCase")]
pub struct FenceGroup {
	pub members: Vec<String>,
	pub active: String,
	#[serde(flatten)]
	pub extra: Kept,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "PascalCase")]
pub struct FenceSettings {
	pub id: String,
	pub title: String,
	/// 映射分区和智能分区对应的文件夹。
	pub folder_path: String,
	pub is_portal: bool,
	/// 有筛选条件的是智能分区，这时 `is_portal` 也为真。
	pub smart: Option<SmartFilter>,
	/// 桌面分区的成员。文件是完整路径，此电脑等系统图标是 `::{CLSID}`。
	pub members: Vec<String>,
	pub x: i32,
	pub y: i32,
	pub width: i32,
	/// 展开时的高度。
	pub height: i32,
	pub layout_dpi: i32,
	pub bounds_by_dpi: BTreeMap<i32, FenceBounds>,
	pub layout_by_display: Pairs<FenceLayout>,
	pub rolled_up: bool,
	/// 指定的卷起方向，为空就自动决定。
	pub roll_direction: Option<RollEdge>,
	pub roll_edge: RollEdge,
	pub auto_hide: Option<bool>,
	pub show_title_bar: Option<bool>,
	pub locked: bool,
	pub password_locked: bool,
	// 下面的外观为空时都跟随全局设置。
	pub color: Option<String>,
	pub opacity: Option<f64>,
	pub background: Option<BackgroundEffect>,
	#[serde(skip_serializing_if = "is_false", deserialize_with = "lenient")]
	pub glass: bool,
	#[serde(skip_serializing_if = "Option::is_none")]
	pub glass_material: Option<GlassStyle>,
	pub border: Option<bool>,
	/// 最接近的一档，旧版只认得它。不正好时下面另有精确的，读写都经过 `icon_options`。
	pub icon_size: Option<IconSizeMode>,
	#[serde(skip_serializing_if = "Option::is_none")]
	pub icon_size_dip: Option<i32>,
	#[serde(skip_serializing_if = "Option::is_none")]
	pub icon_horizontal_spacing: Option<i32>,
	#[serde(skip_serializing_if = "Option::is_none")]
	pub icon_vertical_spacing: Option<i32>,
	pub show_icon_names: Option<bool>,
	pub view: FenceView,
	pub sort_by: SortField,
	pub sort_descending: bool,
	pub details_date_width: Option<f64>,
	pub details_type_width: Option<f64>,
	pub details_size_width: Option<f64>,
	/// 桌面分区记成员的键，映射分区记文件名。下面两个也一样。
	pub custom_order: Vec<String>,
	pub pinned: Vec<String>,
	pub free_layout: bool,
	pub free_cells: Vec<FreeCell>,
	#[serde(flatten)]
	pub extra: Map<String, Value>,
}

impl Default for FenceSettings {
	fn default() -> Self {
		Self {
			id: new_id(),
			title: text::new_fence_title().to_owned(),
			folder_path: String::new(),
			is_portal: false,
			smart: None,
			members: Vec::new(),
			x: 0,
			y: 0,
			width: 0,
			height: 0,
			layout_dpi: 0,
			bounds_by_dpi: BTreeMap::new(),
			layout_by_display: Pairs::default(),
			rolled_up: false,
			roll_direction: None,
			roll_edge: RollEdge::Top,
			auto_hide: None,
			show_title_bar: None,
			locked: false,
			password_locked: false,
			color: None,
			opacity: None,
			background: None,
			glass: false,
			glass_material: None,
			border: None,
			icon_size: None,
			icon_size_dip: None,
			icon_horizontal_spacing: None,
			icon_vertical_spacing: None,
			show_icon_names: None,
			view: FenceView::Icons,
			sort_by: SortField::Name,
			sort_descending: false,
			details_date_width: None,
			details_type_width: None,
			details_size_width: None,
			custom_order: Vec::new(),
			pinned: Vec::new(),
			free_layout: false,
			free_cells: Vec::new(),
			extra: Map::new(),
		}
	}
}

impl FenceSettings {
	/// 合并成标签页的几个分区位置、大小和窗口方面的设置都要一样。
	pub fn copy_frame(&mut self, from: &Self) {
		(self.x, self.y, self.width, self.height, self.layout_dpi) = (from.x, from.y, from.width, from.height, from.layout_dpi);
		self.bounds_by_dpi.clone_from(&from.bounds_by_dpi);
		self.layout_by_display = from.layout_by_display.clone();
		(self.rolled_up, self.roll_direction, self.roll_edge) = (from.rolled_up, from.roll_direction, from.roll_edge);
		(self.auto_hide, self.show_title_bar, self.locked) = (from.auto_hide, from.show_title_bar, from.locked);
	}

	pub fn bounds(&self) -> Rect {
		Rect::new(self.x, self.y, self.width, self.height)
	}

	pub const fn set_bounds(&mut self, bounds: Rect) {
		(self.x, self.y, self.width, self.height) = (bounds.left, bounds.top, bounds.width(), bounds.height());
	}

	pub fn effect(&self) -> Option<BackgroundEffect> {
		if self.glass && self.background == Some(BackgroundEffect::Blur) { Some(BackgroundEffect::LiquidGlass) } else { self.background }
	}

	pub fn set_effect(&mut self, effect: Option<BackgroundEffect>) {
		kept::chose(&mut self.extra, kept::BACKGROUND);
		self.glass = effect == Some(BackgroundEffect::LiquidGlass);
		if self.glass {
			self.background = Some(BackgroundEffect::Blur);
		} else {
			self.background = effect;
			self.glass_material = None;
		}
	}

	/// 去掉自定义顺序、置顶和自由摆放的格子里符合条件的记录，返回去掉了几条。
	pub fn forget_keys(&mut self, stale: impl Fn(&str) -> bool) -> usize {
		let count = |f: &Self| f.custom_order.len() + f.pinned.len() + f.free_cells.len();
		let before = count(self);
		self.custom_order.retain(|k| !stale(k));
		self.pinned.retain(|k| !stale(k));
		self.free_cells.retain(|c| !stale(&c.key));
		before - count(self)
	}

	/// 项目改名后保持原来的位置。
	pub fn rename_key(&mut self, old: &str, new: &str) {
		// 新名称下的记录是以前的同名文件留下的，不去掉的话会跳到那个旧位置。
		if !same(old, new) {
			self.forget_keys(|key| same(key, new));
		}
		for list in [&mut self.custom_order, &mut self.pinned] {
			if let Some(key) = list.iter_mut().find(|k| same(k, old)) {
				*key = new.to_owned();
			}
		}
		for cell in self.free_cells.iter_mut().filter(|c| same(&c.key, old)) {
			cell.key = new.to_owned();
		}
	}
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "PascalCase")]
pub struct AppSettings {
	/// 旧配置没有这一项，升级后仍用中文。
	#[serde(default = "legacy::language")]
	pub language: LanguagePreference,
	pub double_click_to_hide: bool,
	pub double_click_target: HideTarget,
	pub startup_visibility: StartupVisibility,
	pub startup_hide_target: HideTarget,
	/// 正藏着的对象，为空表示都显示着。
	pub last_hidden: Option<HideTarget>,
	pub tabs_fill_width: bool,
	pub tab_alignment: TabAlignment,
	pub switch_tab_on_hover: bool,
	pub tab_hover_delay: i32,
	pub expand_on_hover: bool,
	pub yield_after_open: bool,
	pub raise_fence_on_click: bool,
	pub fence_single_click_open: bool,
	pub desktop_single_click_open: bool,
	pub collapse_delay: i32,
	pub auto_hide: bool,
	pub show_title_bars: bool,
	pub auto_hide_show_line: bool,
	pub auto_hide_line_color: String,
	pub auto_hide_reveal_delay: i32,
	pub snap_to_edges: bool,
	/// 吸附后分区之间留多宽，DIP。
	pub snap_gap: f64,
	pub snap_to_grid: bool,
	/// 吸附时还对齐别的分区的边、中心和等间距的位置，并画出提示线。关着时只吸屏幕边缘和挨着的分区。
	pub show_snap_guides: bool,
	/// 1.26.0 和 1.26.1 默认显示提示线，并把它写进了每份配置，分不出是不是用户自己开的。
	/// 读到没有这一项的旧配置时关掉一次，之后按用户的选择。
	#[serde(default)]
	pub snap_guides_defaulted_off: bool,
	/// 吸附到屏幕边缘时留多宽，DIP，和分区之间的间距分开算。
	pub snap_screen_margin: f64,
	pub draw_to_create: bool,
	pub desktop_context_menu: bool,
	pub auto_check_updates: bool,
	pub last_update_check: Option<String>,
	/// 只归经典版用，这里原样留着。
	skipped_version: Option<String>,
	/// 用户跳过的版本，写成 `2.0.1`。
	#[serde(skip_serializing_if = "Option::is_none")]
	pub skipped_rust_version: Option<String>,
	pub show_hidden_files: bool,
	pub open_portal_folders_in_explorer: bool,
	pub auto_organize: bool,
	pub peek_hotkey: String,
	pub peek_show_search: bool,
	pub peek_search_locked_zones: bool,
	pub file_search_enabled: bool,
	/// 用已经装好的 Everything 搜文件，不用自带的。
	pub use_external_everything: bool,
	/// 只搜选定文件夹的人换到已安装的 Everything 时记下，换回自带的以后接着用原来的范围。
	pub resume_bundled_folder_search: bool,
	pub privacy_mode: bool,
	#[serde(default = "PrivacyAreas::missing")]
	pub privacy_areas: PrivacyAreas,
	pub privacy_reveal: PrivacyReveal,
	pub privacy_blur_level: i32,
	pub privacy_hotkey: String,
	/// 只存校验值，不存密码本身。
	pub fence_lock_password: Option<String>,
	pub fence_lock_method: FenceLockMethod,
	pub fence_relock_seconds: f64,
	pub preview_follows_appearance: bool,
	#[serde(skip_serializing_if = "Option::is_none")]
	pub preview_background: Option<BackgroundEffect>,
	/// 设置窗口和对话框用分区的背景效果。跟随时也留着上次手动选的。
	pub settings_follows_appearance: bool,
	#[serde(skip_serializing_if = "Option::is_none")]
	pub settings_background: Option<BackgroundEffect>,
	/// 内置预览和 Pulse 存成「无」加标记，旧版读到就当没有启用。取用一律经过 [`Self::preview`]。
	#[serde(rename = "PreviewTool", default = "legacy::preview_tool", deserialize_with = "legacy::read_preview_tool")]
	stored_preview_tool: PreviewProvider,
	#[serde(default, skip_serializing_if = "is_false")]
	use_built_in_preview: bool,
	#[serde(default, skip_serializing_if = "is_false")]
	use_pulse_preview: bool,
	pub custom_preview_path: Option<String>,
	pub custom_preview_args: String,
	pub category_rules_migrated: bool,
	pub text_shadow: bool,
	pub thumbnail_extensions: String,
	pub show_shortcut_arrows: bool,
	pub overlay_mode: OverlayMode,
	pub show_share_overlay: bool,
	pub show_other_system_overlays: bool,
	pub custom_overlay_handlers: Vec<OverlayHandler>,
	pub show_icon_names: bool,
	pub hardware_acceleration: bool,
	pub flight_animation: bool,
	pub default_color: String,
	pub default_opacity: f64,
	pub content_follows_opacity: bool,
	pub staff_in_title_bar: bool,
	pub bar_lines_between_tabs: bool,
	pub staff_behind_icons: bool,
	pub corner_radius: f64,
	/// 同分区里的，读写都经过 `icon_layout`。
	pub default_icon_size: IconSizeMode,
	#[serde(skip_serializing_if = "Option::is_none")]
	pub default_icon_size_dip: Option<i32>,
	pub default_icon_horizontal_spacing: i32,
	pub default_icon_vertical_spacing: i32,
	/// 旧配置省略了当时的默认值毛玻璃。
	#[serde(default = "legacy::background")]
	pub default_background: BackgroundEffect,
	#[serde(skip_serializing_if = "is_false", deserialize_with = "lenient")]
	pub default_glass: bool,
	pub glass_material: GlassStyle,
	#[serde(default, deserialize_with = "lenient")]
	pub glass_preset_revision: i32,
	#[serde(deserialize_with = "lenient")]
	pub glass_quality: GlassQuality,
	#[serde(deserialize_with = "lenient")]
	pub glass_auto_capture: bool,
	#[serde(deserialize_with = "lenient")]
	pub glass_library: Pairs<GlassStyle>,
	pub blur_radius: f64,
	pub default_border: bool,
	pub fence_font_family: Option<String>,
	pub fence_font_size: f64,
	pub follow_text_scale: bool,
	pub desktop_font_family: Option<String>,
	pub desktop_font_size: f64,
	/// 高亮的图标：完整路径对应颜色。
	pub highlights: Pairs<String>,
	pub last_run_version: Option<String>,
	pub elevated_notice_shown: bool,
	pub runtime_notice_date: Option<String>,
	/// 现在的位置属于哪种显示器组合。
	pub display_key: Option<String>,
	pub fences: Vec<FenceSettings>,
	pub groups: Vec<FenceGroup>,
	pub rules: Vec<OrganizeRule>,
	/// 正在预览的图标大小和间距，只放在拿去画的那一份里。
	#[serde(skip)]
	pub icon_trial: Option<icons::IconTrial>,
	#[serde(flatten)]
	pub extra: Map<String, Value>,
}

impl Default for AppSettings {
	fn default() -> Self {
		Self {
			language: LanguagePreference::FollowSystem,
			double_click_to_hide: true,
			double_click_target: HideTarget::All,
			startup_visibility: StartupVisibility::Show,
			startup_hide_target: HideTarget::All,
			last_hidden: None,
			tabs_fill_width: true,
			tab_alignment: TabAlignment::Left,
			switch_tab_on_hover: true,
			tab_hover_delay: 200,
			expand_on_hover: true,
			yield_after_open: true,
			raise_fence_on_click: true,
			fence_single_click_open: false,
			desktop_single_click_open: false,
			collapse_delay: 400,
			auto_hide: false,
			show_title_bars: true,
			auto_hide_show_line: false,
			auto_hide_line_color: "#FFFFFF".to_owned(),
			auto_hide_reveal_delay: 50,
			snap_to_edges: true,
			snap_gap: 0.0,
			snap_to_grid: true,
			show_snap_guides: false,
			snap_guides_defaulted_off: true,
			snap_screen_margin: 0.0,
			draw_to_create: true,
			desktop_context_menu: true,
			auto_check_updates: true,
			last_update_check: None,
			skipped_version: None,
			skipped_rust_version: None,
			show_hidden_files: false,
			open_portal_folders_in_explorer: false,
			auto_organize: false,
			peek_hotkey: "Ctrl+Alt+Space".to_owned(),
			peek_show_search: true,
			peek_search_locked_zones: false,
			file_search_enabled: false,
			use_external_everything: false,
			resume_bundled_folder_search: false,
			privacy_mode: false,
			privacy_areas: PrivacyAreas::default(),
			privacy_reveal: PrivacyReveal::Hover,
			privacy_blur_level: 8,
			privacy_hotkey: "Ctrl+Alt+P".to_owned(),
			fence_lock_password: None,
			fence_lock_method: FenceLockMethod::Password,
			fence_relock_seconds: 3.0,
			preview_follows_appearance: true,
			preview_background: None,
			settings_follows_appearance: false,
			settings_background: None,
			stored_preview_tool: PreviewProvider::None,
			use_built_in_preview: true,
			use_pulse_preview: false,
			custom_preview_path: None,
			custom_preview_args: "\"{path}\"".to_owned(),
			category_rules_migrated: false,
			text_shadow: true,
			thumbnail_extensions: "jpg jpeg png gif bmp webp heic tif tiff ico mp4 mkv mov avi wmv flv webm m4v".to_owned(),
			show_shortcut_arrows: true,
			overlay_mode: OverlayMode::FollowSystem,
			show_share_overlay: true,
			show_other_system_overlays: true,
			custom_overlay_handlers: Vec::new(),
			show_icon_names: true,
			hardware_acceleration: true,
			flight_animation: true,
			default_color: "#1E1E1E".to_owned(),
			default_opacity: 0.25,
			content_follows_opacity: false,
			staff_in_title_bar: false,
			bar_lines_between_tabs: false,
			staff_behind_icons: false,
			corner_radius: 8.0,
			default_icon_size: IconSizeMode::Medium,
			default_icon_size_dip: None,
			default_icon_horizontal_spacing: 100,
			default_icon_vertical_spacing: 100,
			default_background: BackgroundEffect::Acrylic,
			default_glass: false,
			glass_material: GlassStyle::STANDARD,
			glass_preset_revision: 1,
			glass_quality: GlassQuality::STANDARD,
			glass_auto_capture: true,
			glass_library: Pairs::default(),
			blur_radius: 6.0,
			default_border: false,
			fence_font_family: None,
			fence_font_size: 12.0,
			follow_text_scale: true,
			desktop_font_family: None,
			desktop_font_size: 12.0,
			highlights: Pairs::default(),
			last_run_version: None,
			elevated_notice_shown: false,
			runtime_notice_date: None,
			display_key: None,
			fences: Vec::new(),
			groups: Vec::new(),
			rules: OrganizeRule::defaults([]),
			icon_trial: None,
			extra: Map::new(),
		}
	}
}

impl AppSettings {
	pub fn parse(text: &str) -> serde_json::Result<Self> {
		// 用记事本改过的文件可能带 BOM。
		let mut content: Value = serde_json::from_str(text.trim_start_matches('\u{feff}'))?;
		let odd = kept::set_aside(&mut content);
		let mut settings: Self = serde_json::from_value(content)?;
		settings.migrate();
		if odd { kept::note(&settings) } else { Ok(settings) }
	}

	/// 写进文件的样子。
	pub fn to_json(&self) -> serde_json::Result<String> {
		if !kept::any(self) {
			return serde_json::to_string_pretty(self);
		}
		let mut content = serde_json::to_value(self)?;
		kept::put_back(&mut content);
		serde_json::to_string_pretty(&content)
	}

	/// 保存之前调用：用户改过的选项不再留着原来不认识的值，免得以后改回默认值时又变成它。
	pub fn forget_changed(&mut self) {
		if kept::any(self) {
			match kept::forget_changed(self) {
				Ok(tidy) => *self = Self { icon_trial: self.icon_trial.take(), ..tidy },
				Err(error) => crate::metrics::log(format_args!("整理不认识的选项值失败：{error}")),
			}
		}
	}

	/// 把旧版的字段换成现在的。旧字段都落在 `extra` 里，取走以后就不再写回去。
	fn migrate(&mut self) {
		let mut take = |name: &str| self.extra.remove(name);
		if let Some(open) = take("SingleClickOpen").and_then(|v| v.as_bool()) {
			self.fence_single_click_open = open;
			self.desktop_single_click_open = open;
		}
		if let Some(hotkey) = take("SearchHotkey") {
			// 旧快捷键的默认值被系统的窗口菜单占着，从来没有生效过。
			if let Some(hotkey) = hotkey.as_str().filter(|h| *h != "Alt+Space") {
				self.peek_hotkey = hotkey.to_owned();
			}
		}
		if take("DefaultBlur").and_then(|v| v.as_bool()) == Some(false) {
			self.default_background = BackgroundEffect::Translucent;
		}
		let [icons, names, titles] = ["PrivacyIcons", "PrivacyNames", "PrivacyTitles"].map(|name| take(name).and_then(|v| v.as_bool()).unwrap_or(true));
		if self.privacy_areas.missing {
			self.privacy_areas = PrivacyAreas::from_legacy(icons, names, titles);
		}
		for fence in &mut self.fences {
			if let Some(blur) = fence.extra.remove("Blur").and_then(|v| v.as_bool()) {
				fence.background = Some(if blur { BackgroundEffect::Blur } else { BackgroundEffect::Translucent });
			}
		}
		if self.glass_preset_revision < 1 {
			self.glass_material = self.glass_material.without_old_ice();
			for fence in &mut self.fences {
				fence.glass_material = fence.glass_material.map(GlassStyle::without_old_ice);
			}
			self.glass_preset_revision = 1;
		}
		if !std::mem::replace(&mut self.snap_guides_defaulted_off, true) {
			self.show_snap_guides = false;
		}
		self.glass_quality = self.glass_quality.validated();
		self.glass_library.0.retain(|(name, _)| (1..=48).contains(&name.encode_utf16().count()));
		self.glass_library.0.truncate(100);
		// 不认识的工具连同旁边两个标记都原样留着。
		if !kept::is_odd(&self.extra, kept::PREVIEW_TOOL) {
			self.set_preview(self.preview());
		}
	}

	pub fn effect(&self) -> BackgroundEffect {
		if self.default_glass && self.default_background == BackgroundEffect::Blur { BackgroundEffect::LiquidGlass } else { self.default_background }
	}

	pub fn set_effect(&mut self, effect: BackgroundEffect) {
		kept::chose(&mut self.extra, kept::DEFAULT_BACKGROUND);
		self.default_glass = effect == BackgroundEffect::LiquidGlass;
		self.default_background = if self.default_glass { BackgroundEffect::Blur } else { effect };
	}

	pub fn preview(&self) -> PreviewProvider {
		match self.stored_preview_tool {
			PreviewProvider::None if self.use_built_in_preview => PreviewProvider::BuiltIn,
			PreviewProvider::None if self.use_pulse_preview => PreviewProvider::Pulse,
			other => other,
		}
	}

	pub fn set_preview(&mut self, tool: PreviewProvider) {
		kept::chose(&mut self.extra, kept::PREVIEW_TOOL);
		self.use_built_in_preview = tool == PreviewProvider::BuiltIn;
		self.use_pulse_preview = tool == PreviewProvider::Pulse;
		self.stored_preview_tool = if self.use_built_in_preview || self.use_pulse_preview { PreviewProvider::None } else { tool };
	}

	/// 加锁分区里的文件夹和图标，在速览里搜文件时不能露出来。
	pub fn locked_paths(&self) -> Vec<String> {
		let inside = |f: &FenceSettings| if f.is_portal { vec![f.folder_path.clone()] } else { f.members.iter().filter(|m| !m.starts_with("::{")).cloned().collect() };
		self.fences.iter().filter(|f| f.password_locked).flat_map(inside).collect()
	}

	/// 去掉标签组里已经不存在的和重复的分区，不足两个的组解散，同组的位置和大小以当前标签为准。返回有没有变。
	pub fn normalize_groups(&mut self) -> bool {
		let mut changed = false;
		let mut taken: Vec<String> = Vec::new();
		let fences = &mut self.fences;
		self.groups.retain_mut(|group| {
			let before = group.members.len();
			group.members.retain(|id| {
				let keep = fences.iter().any(|f| same(&f.id, id)) && !taken.iter().any(|t| same(t, id));
				if keep {
					taken.push(id.clone());
				}
				keep
			});
			changed |= group.members.len() != before;
			if group.members.len() < 2 {
				changed = true;
				return false;
			}
			if !group.members.iter().any(|id| same(id, &group.active)) {
				group.active.clone_from(&group.members[0]);
				changed = true;
			}
			if let Some(shown) = fences.iter().find(|f| same(&f.id, &group.active)).cloned() {
				fences.iter_mut().filter(|f| f.id != shown.id && group.members.iter().any(|id| same(id, &f.id))).for_each(|f| f.copy_frame(&shown));
			}
			true
		});
		changed
	}

	pub fn fence(&self, id: &str) -> Option<&FenceSettings> {
		self.fences.iter().find(|f| same(&f.id, id))
	}
}

/// 旧配置没写某一项时的意思，和新装的默认值不同。
mod legacy {
	use super::*;

	pub fn language() -> LanguagePreference {
		LanguagePreference::Chinese
	}

	pub fn background() -> BackgroundEffect {
		BackgroundEffect::Blur
	}

	pub fn preview_tool() -> PreviewProvider {
		PreviewProvider::BuiltIn
	}

	/// 早期的「自动」改成内置预览，不认识的当没有启用。
	pub fn read_preview_tool<'de, D: Deserializer<'de>>(deserializer: D) -> Result<PreviewProvider, D::Error> {
		use PreviewProvider::*;
		Ok(match Value::deserialize(deserializer)? {
			Value::String(name) => match name.trim().to_ascii_lowercase().as_str() {
				"auto" | "builtin" => BuiltIn,
				"quicklook" => QuickLook,
				"powertoyspeek" => PowerToysPeek,
				"seer" => Seer,
				"custom" => Custom,
				"pulse" => Pulse,
				_ => None,
			},
			Value::Number(number) => match number.as_i64() {
				Some(1 | 7) => BuiltIn,
				Some(2) => QuickLook,
				Some(3) => PowerToysPeek,
				Some(4) => Seer,
				Some(5) => Custom,
				Some(6) => Pulse,
				_ => None,
			},
			_ => None,
		})
	}
}

/// 新分区的编号，格式同 .NET 的 Guid。
pub fn new_id() -> String {
	let id = unsafe { CoCreateGuid() }.unwrap_or_default();
	let [a, b, c, d, e, f, g, h] = id.data4;
	format!("{:08x}-{:04x}-{:04x}-{a:02x}{b:02x}-{c:02x}{d:02x}{e:02x}{f:02x}{g:02x}{h:02x}", id.data1, id.data2, id.data3)
}

/// `#AARRGGBB` 或者 `#RRGGBB`，返回红绿蓝和不透明度。认不出来时为空。
pub fn parse_color(text: &str) -> Option<[f32; 4]> {
	let digits = text.trim().strip_prefix('#')?;
	let value = u32::from_str_radix(digits, 16).ok()?;
	let argb = match digits.len() {
		8 => value,
		6 => value | 0xFF00_0000,
		_ => return None,
	};
	let part = |shift: u32| (argb >> shift & 0xFF) as f32 / 255.0;
	Some([part(16), part(8), part(0), part(24)])
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn colors_are_argb() {
		assert_eq!(parse_color("#FFFFFF"), Some([1.0; 4]));
		assert_eq!(parse_color("#00FF0000"), Some([1.0, 0.0, 0.0, 0.0]));
		assert_eq!(parse_color("白色"), None);
	}

	#[test]
	fn groups_are_tidied() {
		let fence = |id: &str, x: i32| FenceSettings { id: id.to_owned(), x, ..Default::default() };
		let group = |members: &[&str], active: &str| FenceGroup { members: members.iter().map(|m| (*m).to_owned()).collect(), active: active.to_owned(), ..Default::default() };
		let mut settings = AppSettings {
			fences: vec![fence("a", 1), fence("b", 2), fence("c", 3), fence("d", 4), fence("e", 5)],
			groups: vec![group(&["a", "没有", "b"], "b"), group(&["b", "c"], "c"), group(&["c", "d", "e"], "没有")],
			..Default::default()
		};
		assert!(settings.normalize_groups());
		// 归进过前面的组就不再归进后面的，和 WPF 版一样，哪怕前面的组解散了。
		assert_eq!(settings.groups, [group(&["a", "b"], "b"), group(&["d", "e"], "d")]);
		assert_eq!(settings.fences.iter().map(|f| f.x).collect::<Vec<_>>(), [2, 2, 3, 4, 4]);
		assert!(!settings.normalize_groups());
	}

	#[test]
	fn defaults_survive_saving() {
		let settings = AppSettings::default();
		assert_eq!(AppSettings::parse(&settings.to_json().unwrap()).unwrap(), settings);
		assert_eq!(settings.preview(), PreviewProvider::BuiltIn);
	}

	/// 数字统一成小数再比，.NET 写 `6`，这边写 `6.0`。
	fn normalized(value: Value) -> Value {
		match value {
			Value::Number(n) => Value::from(n.as_f64().unwrap()),
			Value::Array(items) => items.into_iter().map(normalized).collect(),
			Value::Object(map) => map.into_iter().map(|(k, v)| (k, normalized(v))).collect(),
			other => other,
		}
	}

	/// 对照文件由 WPF 版自己的代码写出，见 `fixtures/export`。
	#[test]
	fn defaults_match_the_wpf_version() {
		let theirs: Value = serde_json::from_str(include_str!("../../fixtures/settings-default.json")).unwrap();
		let ours: Value = serde_json::from_str(&AppSettings::default().to_json().unwrap()).unwrap();
		assert_eq!(normalized(ours), normalized(theirs));
	}

	#[test]
	fn every_wpf_setting_is_understood_and_written_back() {
		let text = include_str!("../../fixtures/settings-full.json");
		let settings = AppSettings::parse(text).unwrap();
		let theirs: Value = serde_json::from_str(text).unwrap();
		let written = settings.to_json().unwrap();
		// 反过来让 WPF 版读一遍时用，见 `fixtures/export`。
		if let Some(path) = std::env::var_os("PARTITA_WRITE_SETTINGS") {
			std::fs::write(path, &written).unwrap();
		}
		let ours: Value = serde_json::from_str(&written).unwrap();
		assert_eq!(normalized(ours), normalized(theirs));
		// 不认识的字段会落在 `extra` 里，这里必须是空的。
		assert!(settings.extra.is_empty(), "{:?}", settings.extra.keys());
		assert!(settings.fences.iter().all(|f| f.extra.is_empty() && f.smart.as_ref().is_some_and(|s| s.extra.is_empty())));
		assert!(settings.rules.iter().all(|r| r.extra.is_empty()));
	}

	#[test]
	fn empty_object_is_an_old_file() {
		let settings = AppSettings::parse("{}").unwrap();
		assert_eq!(settings.language, LanguagePreference::Chinese);
		assert_eq!(settings.default_background, BackgroundEffect::Blur);
		assert_eq!(settings.preview(), PreviewProvider::BuiltIn);
		assert_eq!(settings.privacy_areas.desktop_icons, PrivacyContent { icons: true, names: true, ..Default::default() });
		assert_eq!(settings.glass_preset_revision, 1);
	}

	#[test]
	fn legacy_switches_are_migrated_once() {
		let text = r#"{ "SingleClickOpen": true, "SearchHotkey": "Ctrl+F1", "DefaultBlur": false, "PrivacyNames": false,
			"Fences": [{ "Blur": true }, { "Blur": false }] }"#;
		let settings = AppSettings::parse(text).unwrap();
		assert!(settings.fence_single_click_open && settings.desktop_single_click_open);
		assert_eq!(settings.peek_hotkey, "Ctrl+F1");
		assert_eq!(settings.effect(), BackgroundEffect::Translucent);
		assert!(!settings.privacy_areas.smart_fences.names && settings.privacy_areas.smart_fences.titles);
		assert_eq!(settings.fences[0].background, Some(BackgroundEffect::Blur));
		assert_eq!(settings.fences[1].background, Some(BackgroundEffect::Translucent));
		assert!(settings.extra.is_empty() && settings.fences[0].extra.is_empty());
		assert_eq!(AppSettings::parse(r#"{ "SearchHotkey": "Alt+Space" }"#).unwrap().peek_hotkey, "Ctrl+Alt+Space");
	}

	#[test]
	fn snap_guides_are_turned_off_once() {
		// 1.26.1 写的：开着，没有后一项。
		let mut settings = AppSettings::parse(r#"{ "ShowSnapGuides": true }"#).unwrap();
		assert!(!settings.show_snap_guides && settings.snap_guides_defaulted_off);
		// 自己打开以后不再被关。
		settings.show_snap_guides = true;
		let again = AppSettings::parse(&settings.to_json().unwrap()).unwrap();
		assert!(again.show_snap_guides && again.snap_guides_defaulted_off);
		assert!(!AppSettings::default().show_snap_guides);
	}

	#[test]
	fn unknown_fields_are_kept() {
		let settings = AppSettings::parse(r#"{ "NewThing": { "A": [1, 2] }, "Fences": [{ "Later": "x" }] }"#).unwrap();
		let again: Value = serde_json::from_str(&settings.to_json().unwrap()).unwrap();
		assert_eq!(again["NewThing"]["A"][1], 2);
		assert_eq!(again["Fences"][0]["Later"], "x");
	}

	#[test]
	fn broken_glass_does_not_lose_the_rest() {
		let text = r#"{ "GlassMaterial": 5, "GlassQuality": "x", "GlassLibrary": null, "GlassAutoCapture": [], "DefaultGlass": "yes", "SnapGap": 6 }"#;
		let settings = AppSettings::parse(text).unwrap();
		assert_eq!((settings.glass_material, settings.glass_quality), (GlassStyle::STANDARD, GlassQuality::STANDARD));
		assert_eq!(settings.snap_gap, 6.0);
	}

	#[test]
	fn liquid_glass_is_saved_as_blur() {
		let mut settings = AppSettings::default();
		settings.set_effect(BackgroundEffect::LiquidGlass);
		let mut fence = FenceSettings::default();
		fence.set_effect(Some(BackgroundEffect::LiquidGlass));
		settings.fences.push(fence);
		let value: Value = serde_json::from_str(&settings.to_json().unwrap()).unwrap();
		assert_eq!((&value["DefaultBackground"], &value["DefaultGlass"]), (&Value::from("Blur"), &Value::from(true)));
		assert_eq!(value["Fences"][0]["Background"], "Blur");
		let mut again = AppSettings::parse(&settings.to_json().unwrap()).unwrap();
		assert_eq!((again.effect(), again.fences[0].effect()), (BackgroundEffect::LiquidGlass, Some(BackgroundEffect::LiquidGlass)));
		again.fences[0].set_effect(None);
		assert_eq!(again.fences[0].effect(), None);
	}

	#[test]
	fn old_preview_choices() {
		let tool = |text: &str| AppSettings::parse(text).unwrap().preview();
		assert_eq!(tool(r#"{ "PreviewTool": "Auto" }"#), PreviewProvider::BuiltIn);
		assert_eq!(tool(r#"{ "PreviewTool": 1 }"#), PreviewProvider::BuiltIn);
		assert_eq!(tool(r#"{ "PreviewTool": "None" }"#), PreviewProvider::None);
		assert_eq!(tool(r#"{ "PreviewTool": "None", "UsePulsePreview": true }"#), PreviewProvider::Pulse);
		assert_eq!(tool(r#"{ "PreviewTool": "Seer" }"#), PreviewProvider::Seer);
		assert_eq!(tool(r#"{ "PreviewTool": {} }"#), PreviewProvider::None);
	}

	#[test]
	fn pairs_keep_order_and_ignore_case() {
		let mut pairs: Pairs<i32> = serde_json::from_str(r#"{ "b": 1, "A": 2, "B": 3 }"#).unwrap();
		assert_eq!(pairs.0, [("b".to_owned(), 3), ("A".to_owned(), 2)]);
		assert_eq!(pairs.get("a"), Some(&2));
		assert_eq!((pairs.remove("B"), pairs.0.len()), (Some(3), 1));
	}

	#[test]
	fn renaming_keeps_the_place() {
		let mut fence = FenceSettings { custom_order: vec!["a.txt".into(), "B.txt".into()], pinned: vec!["b.TXT".into()], ..Default::default() };
		fence.free_cells.push(FreeCell { key: "b.txt".into(), column: 2, row: 1, ..Default::default() });
		fence.rename_key("b.txt", "c.txt");
		assert_eq!((fence.custom_order[1].as_str(), fence.pinned[0].as_str(), fence.free_cells[0].key.as_str()), ("c.txt", "c.txt", "c.txt"));
		// 以前有过同名的文件，它的位置不能拿来用。只改大小写不算。
		fence.free_cells.insert(0, FreeCell { key: "D.txt".into(), column: 5, row: 5, ..Default::default() });
		fence.rename_key("c.txt", "d.txt");
		fence.rename_key("d.txt", "D.TXT");
		assert_eq!((fence.custom_order.len(), fence.pinned[0].as_str()), (2, "D.TXT"));
		assert_eq!(fence.free_cells, [FreeCell { key: "D.TXT".into(), column: 2, row: 1, ..Default::default() }]);
	}

	#[test]
	fn ids_look_like_guids() {
		let id = new_id();
		assert_eq!(id.len(), 36);
		assert_ne!(id, new_id());
	}
}
