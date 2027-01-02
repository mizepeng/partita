//! 界面文字的中英对照，措辞与 WPF 版的 `Core/L*.cs` 一致。别处不写界面文字，也不拿界面文字当判断依据。

use std::cell::Cell;
use std::sync::atomic::{AtomicBool, Ordering};

use windows::Win32::Globalization::GetUserDefaultUILanguage;

use crate::settings::{BackgroundEffect, HideTarget, IconSizeMode, RollEdge, SortField};

/// 启动时定一次，之后不变，改语言要重启。
static ENGLISH: AtomicBool = AtomicBool::new(false);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Language {
	Chinese,
	English,
}

/// Windows 的显示语言是中文（含繁体）时用中文，其他都用英文。
pub fn system_language() -> Language {
	const CHINESE: u16 = 0x04;
	if unsafe { GetUserDefaultUILanguage() } & 0x3FF == CHINESE { Language::Chinese } else { Language::English }
}

pub fn set_language(language: Language) {
	ENGLISH.store(language == Language::English, Ordering::Relaxed);
}

pub fn language() -> Language {
	READING.get().unwrap_or_else(|| if ENGLISH.load(Ordering::Relaxed) { Language::English } else { Language::Chinese })
}

thread_local! {
	/// 这个线程正在读另一种语言的文字。
	static READING: Cell<Option<Language>> = const { Cell::new(None) };
}

/// 按指定的语言读一段文字，界面语言不变。
pub fn read<T>(language: Language, text: impl FnOnce() -> T) -> T {
	let before = READING.replace(Some(language));
	let text = text();
	READING.set(before);
	text
}

/// 给用户看的出错原因，去掉标准库加在后面的错误编号。
pub fn reason(error: &std::io::Error) -> String {
	let text = error.to_string();
	text.split_once(" (os error").map_or(text.as_str(), |(reason, _)| reason.trim_end()).to_owned()
}

fn choose<T>(chinese: T, english: T) -> T {
	match language() {
		Language::Chinese => chinese,
		Language::English => english,
	}
}

/// 带参数的文字，两种语言各写整句。
macro_rules! pick {
	($chinese:literal, $english:literal) => {
		match language() {
			Language::Chinese => format!($chinese),
			Language::English => format!($english),
		}
	};
}

macro_rules! texts {
	($($name:ident: $chinese:literal, $english:literal;)*) => {
		$(pub fn $name() -> &'static str {
			choose($chinese, $english)
		})*
	};
}

/// 设置窗口和各个对话框的文字。
pub mod settings;
pub mod arrange;
pub mod find;
pub mod icons;
pub mod lock;
pub mod switch;

texts! {
	product: "格律", "Partita";

	// 启动时的提示
	welcome_title: "欢迎使用格律", "Welcome to Partita";
	welcome_message: "格律用分区把桌面上的图标分门别类地收纳起来。\n\n要现在按文件类型一键整理桌面吗？整理只是把图标归入各个分区，文件仍留在桌面文件夹里，不会被移动；随时可以把图标拖回桌面。\n\n小提示：双击桌面空白处可以隐藏/显示所有图标和分区；右键托盘图标可以新建分区或打开设置。",
		"Partita sorts the icons on your desktop into zones.\n\nTidy up your desktop by file type now? Tidying up only places icons into zones. The files stay in your Desktop folder and aren't moved, and you can drag icons back onto the desktop at any time.\n\nTip: Double-click an empty area of the desktop to hide or show all icons and zones. Right-click the tray icon to create a zone or open settings.";
	welcome_tidy_up: "一键整理桌面", "Tidy up desktop";
	welcome_empty_zone: "先创建一个空分区", "Create an empty zone";
	running_in_background_title: "格律已在后台运行", "Partita is running in the background";
	running_in_background_text: "右键托盘图标可以新建分区或打开设置。", "Right-click the tray icon to create a zone or open settings.";
	updated_text: "新版本已安装完成，分区和设置保持不变。", "The new version is installed. Your zones and settings are unchanged.";
	trying_title: "正在试用 Rust 版", "You're trying the Rust preview";
	trying_text: "想回到正式版时，右键这个托盘图标，选「结束试用，回到正式版」。", "To return, right-click this tray icon and choose \"End preview and return to Partita\".";
	elevated_title: "格律正以管理员身份运行", "Partita is running as administrator";
	elevated_text: "图标右键菜单会缺少火绒、WinRAR 等部分软件的菜单项。以普通权限启动即可恢复。",
		"Icon context menus will be missing items from some apps, such as WinRAR. Start it without administrator rights to get them back.";

	// 分区
	new_fence_title: "新建分区", "New zone";
	drop_to_merge: "松手合并为标签页", "Release to combine as tabs";
	filter_placeholder: "筛选（支持拼音、首字母）", "Filter";
	empty_desktop_fence: "把桌面图标拖到这里", "Drag desktop icons here";
	empty_smart_fence: "没有符合条件的文件", "No files match the conditions";
	empty_folder_fence: "拖放文件到这里", "Drop files here";
	list_separator: "、", ", ";
	back_tip: "返回上一级（Backspace）", "Back (Backspace)";
	filter_tip: "筛选（Ctrl+F）", "Filter (Ctrl+F)";
	fence_menu_tip: "分区菜单", "Zone menu";
	column_name: "名称", "Name";
	column_modified: "修改日期", "Date modified";
	column_type: "类型", "Type";
	column_size: "大小", "Size";

	// 速览和搜索框
	search_title: "搜索桌面图标", "Search desktop icons";
	search_placeholder: "搜索桌面图标，可以用拼音或首字母", "Search desktop icons";
	search_no_result: "没有找到匹配的图标", "No matching icons";
	search_frequent: "常用", "Frequent";
	search_all: "全部", "All";
	search_source_desktop: "桌面", "Desktop";
	peek_hotkey_not_active: "速览的快捷键没有生效，可以在格律设置里换一个。", "The Peek shortcut isn't working. You can choose another one in Partita settings.";

	// 对话框
	open_failed_title: "打开失败", "Couldn't open";
	ok: "确定", "OK";
	cancel: "取消", "Cancel";
	later: "稍后", "Later";
	delete: "删除", "Delete";
	delete_mixed_title: "删除多个项目", "Delete multiple items";
	rename_title: "重命名", "Rename";
	rename_invalid_chars: "文件名不能包含下列任何字符：\n\\ / : * ? \" < > |", "A file name can't contain any of the following characters:\n\\ / : * ? \" < > |";
	drop_failed_title: "拖放失败", "Couldn't drop";
	new_folder_name: "新建文件夹", "New folder";
	pick_portal_folder: "选择要映射到分区的文件夹", "Choose a folder to show in a zone";
	pick_new_portal_folder: "选择要映射的文件夹", "Choose a folder";
	new_portal_fence_title: "新建映射分区", "New folder zone";
	change_portal_folder_title: "更换映射文件夹", "Change folder";
	folder_already_mapped: "这个文件夹已经有对应的分区了。", "This folder already has a zone.";
	no_desktop_portal: "桌面上的图标请直接拖进普通分区收纳，不需要映射桌面文件夹。", "Drag desktop icons straight into a regular zone. There's no need to show the Desktop folder in a zone.";
	tidy_up_title: "一键整理桌面", "Tidy up desktop";
	tidy_up_nothing: "桌面上没有需要整理的图标。", "There are no icons on the desktop to tidy up.";
	tidy_up_anyway: "仍然整理", "Tidy up anyway";
	tidy_up_start: "开始整理", "Tidy up";
	add_rule_title: "添加整理规则", "Add rule";
	add_rule_folders: "    · 所有文件夹", "    · All folders";
	add_rule_no_type: "这些图标既没有扩展名也不是能读出目标的快捷方式，没法按类型建规则。", "These icons have no extension and aren't shortcuts with a readable target, so a rule can't be made from their type.";
	add_rule_button: "添加规则", "Add rule";
	continue_without_backup: "不备份，继续", "Continue without backup";
	new_smart_fence_title: "新建智能分区", "New smart zone";
	map_to_zone: "映射到桌面分区", "Map to a desktop zone";
	delete_fence_title: "删除分区", "Delete zone";
	follow_global_title: "全部跟随全局设置", "Use global settings";
	follow_global_button: "跟随全局", "Use global";

	// 托盘、框选和开机启动
	menu_tidy_up: "一键整理桌面…", "Tidy up desktop…";
	menu_new_smart_zone: "新建智能分区…", "New smart zone…";
	menu_toggle_privacy: "开关隐私模式", "Toggle privacy mode";
	menu_smart_from_folder: "用这个文件夹新建智能分区", "New smart zone from this folder";
	menu_double_click: "双击桌面隐藏", "Double-click to hide";
	hide_all: "图标和分区", "Icons and zones";
	hide_icons: "只有桌面图标", "Desktop icons only";
	hide_fences: "只有分区", "Zones only";
	menu_lock_all: "锁定所有分区", "Lock all zones";
	menu_reset_positions: "重置分区位置", "Reset zone positions";
	menu_autostart: "开机自动启动", "Start with Windows";
	back_up_title: "备份配置", "Back up settings";
	desktop_not_ready_retry: "资源管理器的桌面尚未就绪，请稍后重试", "The File Explorer desktop isn't ready yet. Try again in a moment.";
	check_for_updates: "检查更新…", "Check for updates…";
	menu_exit: "退出", "Exit";
	end_trial: "结束试用，回到正式版", "End preview and return to Partita";
	trial_label: "试用 Rust 版（预览）", "Try the Rust version (preview)";
	trial_crashed: "试用的 Rust 版意外退出，已回到正式版", "The Rust preview closed unexpectedly. You're back on the regular version.";
	tray_new_fence: "新建分区", "New zone";
	tray_new_portal_fence: "新建文件夹映射分区…", "New folder zone…";
	tray_new_smart_fence: "新建智能分区", "New smart zone";
	draw_fence: "创建分区", "Create zone";
	draw_portal_fence: "创建映射分区…", "Create folder zone…";
	draw_smart_fence: "创建智能分区", "Create smart zone";
	retry: "重试", "Retry";
	close: "关闭", "Close";
	autostart_title: "格律开机启动", "Partita startup";
	autostart_description: "登录 Windows 时启动格律（等资源管理器的桌面就绪后由它启动主程序）", "Starts Partita when you sign in to Windows (it starts the main program once the File Explorer desktop is ready)";
	autostart_too_long: "开机自启命令超过 Windows Run 项的 260 字符限制，请缩短程序路径或数据目录", "The startup command is longer than the 260-character limit of the Windows Run key. Use a shorter program path or data folder.";
	no_desktop_window: "资源管理器的桌面窗口还没出现", "The File Explorer desktop window hasn't appeared yet";
	quit_installed_first: "已安装的格律还在运行。请先从托盘图标退出它，再打开这个版本。", "The installed Partita is still running. Exit it from the tray icon, then open this version.";
	not_responding: "格律正在运行，但没有响应。请稍后再试。", "Partita is running but isn't responding. Try again later.";

	// 智能分区的模板
	template_recent_downloads: "最近 7 天的下载", "Downloads from the last 7 days";
	template_large_downloads: "下载里大于 1 GB 的文件", "Downloads larger than 1 GB";
	template_installers: "下载的安装包", "Downloaded installers";
	template_archives: "下载的压缩包", "Downloaded archives";
	template_recent_documents: "最近 30 天的文档", "Documents from the last 30 days";

	// 分区菜单
	menu_new: "新建", "New";
	menu_new_fence: "分区", "Zone";
	menu_new_portal_fence: "文件夹映射分区…", "Folder zone…";
	menu_new_smart_fence: "智能分区", "Smart zone";
	menu_copy: "复制", "Copy";
	menu_cut: "剪切", "Cut";
	menu_select_all: "全选", "Select all";
	menu_paste: "粘贴\tCtrl+V", "Paste\tCtrl+V";
	menu_new_folder: "新建文件夹", "New folder";
	menu_refresh: "刷新\tF5", "Refresh\tF5";
	menu_sort_by: "排序方式", "Sort by";
	menu_ascending: "递增", "Ascending";
	menu_descending: "递减", "Descending";
	menu_free_layout: "自由摆放（可以留空格）", "Free layout (gaps allowed)";
	menu_compact_layout: "去掉空格，重新排紧", "Remove gaps";
	menu_view: "查看", "View";
	menu_highlight: "高亮", "Highlight";
	highlight_red: "红色", "Red";
	highlight_orange: "橙色", "Orange";
	highlight_yellow: "黄色", "Yellow";
	highlight_green: "绿色", "Green";
	highlight_blue: "蓝色", "Blue";
	highlight_purple: "紫色", "Purple";
	menu_custom_color: "自定义颜色…", "Custom color…";
	remove_highlight: "取消高亮", "Remove highlight";
	menu_add_rule: "以后把这类文件都放到这里…", "Always put files like these here…";
	menu_list: "列表", "List";
	menu_details: "详细信息", "Details";
	menu_appearance: "外观", "Appearance";
	menu_background_color: "背景颜色", "Background color";
	menu_opacity: "不透明度", "Opacity";
	menu_edit_smart_filter: "修改筛选条件…", "Edit conditions…";
	custom_conditions: "自定义条件…", "Custom conditions…";
	menu_settings: "设置…", "Settings…";
	menu_app_settings: "格律设置…", "Partita settings…";
	menu_background_effect: "背景效果", "Background effect";
	effect_translucent: "半透明", "Translucent";
	effect_blur: "毛玻璃", "Frosted glass";
	effect_blur_live: "毛玻璃（检测到动态壁纸）", "Frosted glass (live wallpaper)";
	effect_glass: "液态玻璃", "Liquid glass";
	effect_acrylic: "系统亚克力", "System acrylic";
	color_graphite: "石墨黑", "Graphite";
	color_space_gray: "深空灰", "Space gray";
	color_navy: "海军蓝", "Navy";
	color_sky: "天空蓝", "Sky blue";
	color_teal: "湖水青", "Teal";
	color_forest: "森林绿", "Forest green";
	color_twilight: "暮光紫", "Twilight purple";
	color_rose: "玫瑰红", "Rose";
	color_amber: "琥珀橙", "Amber";
	color_cloud: "云朵白", "Cloud white";
	menu_global_material: "使用全局材质", "Use global material";
	glass_stop: "停止取景", "Stop capture";
	glass_connect: "开启自动取景", "Enable auto capture";
	glass_running: "正在取景", "Capturing";
	glass_paused: "暂停取景", "Paused";
	menu_apply_to_all: "应用到所有分区…", "Apply to all zones…";
	apply_appearance_title: "外观应用到所有分区", "Apply appearance to all zones";
	apply: "应用", "Apply";
	menu_border: "边框", "Border";
	menu_icon_names: "图标名称", "Icon names";
	menu_icon_size: "图标大小", "Icon size";
	menu_show: "显示", "Show";
	menu_hide: "不显示", "Hide";
	menu_follow_global: "跟随全局", "Use global setting";
	menu_rename_fence: "重命名分区", "Rename zone";
	menu_tabs: "标签页", "Tabs";
	menu_detach_tab: "拆分为独立分区", "Make separate zone";
	menu_roll_up: "卷起分区", "Roll up zone";
	menu_roll_down: "展开分区", "Expand zone";
	menu_roll_and_title: "卷起与标题栏", "Roll-up and title bar";
	menu_roll_direction: "卷起方向", "Roll-up direction";
	menu_roll_auto: "自动（按贴着的屏幕边）", "Automatic (nearest screen edge)";
	menu_auto_hide: "卷起后自动隐藏标题栏", "Hide title bar when rolled up";
	menu_auto_hide_unavailable: "卷起后自动隐藏标题栏（不显示标题栏时不可用）", "Hide title bar when rolled up (needs the title bar shown)";
	menu_on: "开启", "On";
	menu_off: "关闭", "Off";
	menu_title_bar: "标题栏", "Title bar";
	menu_title_bar_hidden: "隐藏（按住 Alt 拖动分区）", "Hide (hold Alt to drag the zone)";
	menu_lock: "锁定", "Lock";
	menu_lock_position: "锁定位置和大小", "Lock position and size";
	menu_folder: "文件夹", "Folder";
	menu_open_folder: "在资源管理器中打开", "Open in File Explorer";
	menu_copy_path: "复制文件夹路径", "Copy folder path";
	menu_change_folder: "更换映射文件夹…", "Change folder…";
	menu_delete_fence: "删除分区…", "Delete zone…";

	// 图标菜单
	menu_move_out: "移出分区", "Move out of zone";
	menu_move_to_desktop: "移回桌面", "Move back to desktop";
	menu_pin: "在分区里置顶", "Pin to top of zone";
	menu_unpin: "取消置顶", "Unpin";

	// 整理规则
	rule_shortcuts: "快捷方式", "Shortcuts";
	rule_folders: "文件夹", "Folders";
	rule_documents: "文档", "Documents";
	rule_pictures: "图片", "Pictures";
	rule_media: "影音", "Audio & video";
	rule_archives: "压缩包", "Archives";
	rule_programs: "程序", "Programs";
	rule_other: "其他", "Other";
	category_table_empty: "文件内容为空", "The file is empty";

	// 智能分区的条件
	smart_subfolders_too: "子文件夹里也筛选", "Subfolders filtered too";
	smart_all_items: "全部项目", "All items";
}

/// 名称或者标题打了码，屏幕阅读器念这个。
pub fn hidden_name() -> &'static str {
	choose("名称已隐藏", "Hidden name")
}

pub fn fence_window_title() -> String {
	let product = product();
	pick!("{product}分区", "{product} zone")
}

pub fn desktop_layer_title() -> String {
	let product = product();
	pick!("{product}桌面图标", "{product} desktop icons")
}

/// 停在卷起按钮上的提示。
pub fn roll_tip(rolled_up: bool) -> &'static str {
	if rolled_up { choose("固定展开", "Keep expanded") } else { choose("卷起", "Roll up") }
}

/// 停在标签上的提示。
pub fn tab_tip(title: &str) -> String {
	pick!(
		"{title}\n按住 Shift 拖动标签可以调整顺序，拖出标题栏就拆成独立分区",
		"{title}\nHold Shift and drag a tab to reorder it; drag it off the title bar to make it a separate zone"
	)
}

/// 停在文件上的提示。还不知道类型时不写，文件夹没有大小。
pub fn item_tip(name: &str, kind: &str, size: &str, modified: &str) -> String {
	let mut lines = vec![name.to_owned()];
	if !kind.is_empty() {
		lines.push(pick!("类型：{kind}", "Type: {kind}"));
	}
	if !size.is_empty() {
		lines.push(pick!("大小：{size}", "Size: {size}"));
	}
	if !modified.is_empty() {
		lines.push(pick!("修改日期：{modified}", "Date modified: {modified}"));
	}
	lines.join("\n")
}

pub fn empty_no_match(filter: &str) -> String {
	pick!("没有名称匹配「{filter}」的项目", "No items match \"{filter}\"")
}

pub fn empty_folder_missing(folder: &str) -> String {
	pick!("文件夹不存在\n{folder}", "Folder not found\n{folder}")
}

pub fn delete_fence_confirm(title: &str, portal: bool) -> String {
	if portal {
		pick!("确定删除映射分区「{title}」吗？\n\n只删除分区本身，被映射的文件夹及其中的文件不受影响。", "Delete the folder zone \"{title}\"?\n\nOnly the zone is removed. The folder and the files in it aren't affected.")
	} else {
		pick!("确定删除分区「{title}」吗？\n\n分区中的图标会回到桌面上，文件不受影响。", "Delete the zone \"{title}\"?\n\nIts icons go back to the desktop. Files aren't affected.")
	}
}

/// 备份没写成，要做的事已经停下。
pub fn apply_appearance_confirm(title: &str, others: usize) -> String {
	let zones = if others == 1 { "zone".to_owned() } else { format!("{others} zones") };
	pick!(
		"把分区「{title}」的外观应用到其他 {others} 个分区？\n\n会照搬背景颜色、不透明度、背景效果、边框、图标大小、间距和是否显示图标名称。各分区的位置、大小、名称和里面的内容不变。\n\n应用前会自动备份当前配置，可以在设置里恢复。",
		"Apply the appearance of \"{title}\" to the other {zones}?\n\nThis copies the background color, opacity, background effect, border, icon size, spacing and whether icon names are shown. Each zone keeps its position, size, name and contents.\n\nYour current settings are backed up first, and you can restore them in settings."
	)
}

pub fn backup_failed_stopped(error: &str, folder: &str) -> String {
	pick!(
		"自动备份当前配置失败，为了安全这次没有继续：{error}\n\n可以检查数据目录 {folder} 是否可写，或先在设置 →「备份」里用「导出当前配置」另存一份。",
		"Couldn't back up your settings automatically, so nothing was changed, to be safe: {error}\n\nCheck that the data folder {folder} can be written to, or first save a copy with \"Export settings\" on the Backup page in settings."
	)
}

pub fn follow_global_confirm(title: &str, names: &[&str]) -> String {
	let list = names.iter().map(|name| format!("• {name}")).collect::<Vec<_>>().join("\n");
	pick!("「{title}」单独改过这些设置：\n\n{list}\n\n都改回跟随全局设置吗？", "\"{title}\" has its own values for these settings:\n\n{list}\n\nSwitch them all back to the global settings?")
}

/// 「双击桌面隐藏」「启动时隐藏」的对象。
pub fn hide_target(target: HideTarget) -> &'static str {
	match target {
		HideTarget::All => hide_all(),
		HideTarget::Icons => hide_icons(),
		HideTarget::Fences => hide_fences(),
	}
}

/// 新版右键菜单不显示第二级子菜单，「双击桌面隐藏」的几项直接展开时各带上前缀。
pub fn menu_double_click_choice(target: HideTarget) -> String {
	let name = hide_target(target);
	pick!("双击桌面隐藏：{name}", "Double-click to hide: {name}")
}

pub fn menu_follow_global_all(customized: usize) -> String {
	match (language(), customized) {
		(Language::Chinese, 0) => "全部跟随全局设置".to_owned(),
		(Language::Chinese, _) => format!("全部跟随全局设置…（单独改过 {customized} 项）"),
		(Language::English, 0) => "Use global settings for all".to_owned(),
		(Language::English, _) => format!("Use global settings for all… ({customized} changed)"),
	}
}

pub fn menu_follow_global_state(on: bool) -> &'static str {
	if on { choose("跟随全局（开启）", "Use global setting (on)") } else { choose("跟随全局（关闭）", "Use global setting (off)") }
}

pub fn menu_follow_global_shown(shown: bool) -> &'static str {
	if shown { choose("跟随全局（显示）", "Use global setting (shown)") } else { choose("跟随全局（隐藏）", "Use global setting (hidden)") }
}

pub fn menu_move_tab(forward: bool, vertical: bool) -> &'static str {
	match (forward, vertical) {
		(false, true) => choose("上移", "Move up"),
		(false, false) => choose("左移", "Move left"),
		(true, true) => choose("下移", "Move down"),
		(true, false) => choose("右移", "Move right"),
	}
}

/// 有动态壁纸时毛玻璃用不了，写明原因。
pub fn effect_name(effect: BackgroundEffect, live: bool) -> &'static str {
	match effect {
		BackgroundEffect::Translucent => effect_translucent(),
		BackgroundEffect::Blur if live => effect_blur_live(),
		BackgroundEffect::Blur => effect_blur(),
		BackgroundEffect::Acrylic => effect_acrylic(),
		BackgroundEffect::LiquidGlass => effect_glass(),
	}
}

pub fn icon_size_name(size: IconSizeMode) -> &'static str {
	match size {
		IconSizeMode::Small => choose("小图标", "Small icons"),
		IconSizeMode::Medium => choose("中等图标", "Medium icons"),
		IconSizeMode::Large => choose("大图标", "Large icons"),
		IconSizeMode::ExtraLarge => choose("超大图标", "Extra large icons"),
	}
}

pub fn sort_field_name(field: SortField) -> &'static str {
	match field {
		SortField::Name => column_name(),
		SortField::Type => column_type(),
		SortField::Size => column_size(),
		SortField::Modified => column_modified(),
		SortField::Custom => choose("自定义（拖动调整）", "Custom (drag to arrange)"),
	}
}

pub fn roll_edge_name(edge: RollEdge) -> &'static str {
	match edge {
		RollEdge::Top => choose("向上", "Up"),
		RollEdge::Bottom => choose("向下", "Down"),
		RollEdge::Left => choose("向左", "Left"),
		RollEdge::Right => choose("向右", "Right"),
	}
}

pub fn smart_source_unavailable(error: &str) -> String {
	pick!("取不到来源文件夹：{error}", "Couldn't get the source folder: {error}")
}

pub fn tidy_up_table_unreadable(file: &str, error: &str) -> String {
	pick!(
		"快捷方式分类表 {file} 读不出来，按快捷方式类别的规则这次不会生效：\n\n{error}",
		"The shortcut category list {file} can't be read, so rules that use shortcut categories won't work this time:\n\n{error}"
	)
}

/// 整理规则用到的类别分类表里没有。`ambiguous` 是中英文两种写法都用了的内置类别，写成「游戏 / Games」。
pub fn tidy_up_categories_missing(file: &str, missing: &[String], ambiguous: &[String]) -> String {
	let list = missing.iter().map(|c| pick!("「{c}」", "\"{c}\"")).collect::<Vec<_>>().join(list_separator());
	let mut text = pick!(
		"整理规则用到的这些快捷方式类别在分类表 {file} 里没有，按这些类别的规则这次不会生效：\n\n{list}",
		"These shortcut categories used by your rules aren't in the category list {file}, so those rules won't work this time:\n\n{list}"
	);
	if !ambiguous.is_empty() {
		let both = ambiguous.join(list_separator());
		text += &pick!(
			"\n\n{both} 是同一个内置类别的中英文两种写法，规则两种都用了，生成分类表时没法确定用哪个，就都没有写进去。",
			"\n\n{both} are the Chinese and English names of the same built-in category. Your rules use both, so neither was added when the list was created."
		);
	}
	text += choose(
		"\n\n可以在设置「整理规则」页点「编辑分类表」加上这些类别，或者修改规则里的类别名。",
		"\n\nTo fix this, click \"Edit category list\" on the Rules page in settings and add these categories, or change the category in the rules.",
	);
	text
}

pub fn add_rule_extensions(extensions: &[String]) -> String {
	let list = extensions.join(list_separator());
	pick!("    · 扩展名为 {list} 的文件", "    · Files with the extension {list}")
}

pub fn add_rule_targets(targets: &[String]) -> String {
	let list = targets.join(list_separator());
	pick!("    · 指向 {list} 的快捷方式", "    · Shortcuts to {list}")
}

pub fn add_rule_confirm(title: &str, lines: &[String]) -> String {
	let list = lines.join("\n");
	match language() {
		Language::Chinese => format!("以后整理桌面时，下面这些项目归入「{title}」分区：\n\n{list}\n\n新规则排在整理规则的最前面，可以在设置的「整理规则」里修改。已经在桌面上的图标不受影响，下次一键整理或自动整理新文件时才按它归入。"),
		Language::English => format!(
			"From now on, tidying up puts these items in the \"{title}\" zone:\n\n{list}\n\nThe new rule goes at the top of your rules, and you can change it on the Rules page in settings. Icons already on the desktop aren't affected; the rule applies the next time you tidy up or new files are tidied automatically."
		),
	}
}

/// 每一项是分区名称和图标个数。
pub fn tidy_up_confirm(groups: &[(&str, usize)]) -> String {
	let (total, zones): (usize, usize) = (groups.iter().map(|g| g.1).sum(), groups.len());
	let list = groups.iter().map(|(name, count)| pick!("    · {name}：{count} 个", "    · {name}: {count}")).collect::<Vec<_>>().join("\n");
	let icons = if total == 1 { "1 desktop icon".to_owned() } else { format!("{total} desktop icons") };
	let into = if zones == 1 { "1 zone".to_owned() } else { format!("{zones} zones") };
	match language() {
		Language::Chinese => format!("将把桌面上的 {total} 个图标归入 {zones} 个分区：\n\n{list}\n\n只是归类显示，文件仍留在桌面文件夹里，不会被移动；随时可以把图标拖回桌面。"),
		Language::English => format!(
			"{icons} will be sorted into {into}:\n\n{list}\n\nThis only changes how they're shown. The files stay in your Desktop folder and aren't moved, and you can drag icons back to the desktop at any time."
		),
	}
}

pub fn tidy_up_failed(error: &str) -> String {
	pick!("整理时出错：{error}", "Something went wrong while tidying up: {error}")
}

pub fn backup_failed_continue(error: &str) -> String {
	pick!(
		"自动备份当前配置失败：{error}\n\n继续的话，这次操作之前没有备份可以恢复。",
		"Couldn't back up your settings automatically: {error}\n\nIf you continue, there won't be a backup from before this change to restore."
	)
}

pub fn already_mapped(folder: &str, title: &str) -> String {
	pick!("「{folder}」已经映射成分区「{title}」了。", "\"{folder}\" is already shown in the zone \"{title}\".")
}

pub fn map_not_folders(list: &str) -> String {
	pick!("只能把文件夹映射成分区，下面这些不是文件夹：\n\n{list}", "Only folders can be shown in zones. These aren't folders:\n\n{list}")
}

pub fn smart_source_missing(folder: &str) -> String {
	pick!("来源文件夹不存在：{folder}", "The source folder doesn't exist: {folder}")
}

pub fn smart_modified_within(days: i32) -> String {
	if days == 1 { pick!("最近 {days} 天修改", "Modified in the last day") } else { pick!("最近 {days} 天修改", "Modified in the last {days} days") }
}

pub fn smart_name_is(patterns: &str) -> String {
	pick!("名称 {patterns}", "Name {patterns}")
}

pub fn smart_larger_than(mb: f64) -> String {
	pick!("大于 {mb} MB", "Larger than {mb} MB")
}

pub fn smart_smaller_than(mb: f64) -> String {
	pick!("小于 {mb} MB", "Smaller than {mb} MB")
}

pub fn not_settings_file() -> String {
	let name = product();
	pick!("这不是{name}的配置文件", "This isn't a {name} settings file")
}

pub fn not_settings_file_or_damaged() -> String {
	let name = product();
	pick!("这不是{name}的配置文件，或者文件已损坏", "This isn't a {name} settings file, or the file is damaged")
}

/// 快捷方式分类表开头的说明。
pub fn category_file_header() -> String {
	let name = product();
	pick!(
		r#"// {name}快捷方式分类表：整理规则里的「快捷方式类别」按这里的列表归类快捷方式。
// 格式："类别名": [ "目标程序", ... ]，可以增删类别和程序，保存后下次整理生效。
// 程序写 exe 文件名（如 "Photoshop.exe"），可以用 * 和 ? 通配（如 "gimp*.exe"）；
// 含有 \ / : 的按完整目标匹配，如 "D:\\Games\\*"、网址快捷方式 "steam://*"。不区分大小写。
// 新加的类别要在设置的「整理规则」里建一条规则，「快捷方式类别」填类别名才会用上。
"#,
		r#"// {name} shortcut category list: rules with a "shortcut category" sort shortcuts by the lists here.
// Format: "Category": [ "Program", ... ]. Add or remove categories and programs freely; changes apply the next time you tidy up.
// Write programs as exe file names (such as "Photoshop.exe"); * and ? are wildcards (such as "gimp*.exe").
// Entries containing \ / : match the full target, such as "D:\\Games\\*" or the web shortcut "steam://*". Case doesn't matter.
// To use a new category, add a rule on the Rules page in settings and enter the category name as its shortcut category.
"#
	)
}

/// 列表视图调整大小时的提示。
pub fn rows(rows: usize) -> String {
	match language() {
		Language::Chinese => format!("{rows} 行"),
		Language::English if rows == 1 => "1 row".to_owned(),
		Language::English => format!("{rows} rows"),
	}
}

pub fn bytes(bytes: u64) -> String {
	match language() {
		Language::Chinese => format!("{bytes} 字节"),
		Language::English if bytes == 1 => "1 byte".to_owned(),
		Language::English => format!("{bytes} bytes"),
	}
}

pub fn open_failed(name: &str, error: &str) -> String {
	pick!("无法打开「{name}」：\n{error}", "Couldn't open \"{name}\":\n{error}")
}

pub fn new_folder_failed(error: &str) -> String {
	pick!("创建失败：{error}", "Couldn't create the folder: {error}")
}

/// 新建的快捷方式叫什么，和资源管理器一样。
pub fn shortcut_name(name: &str) -> String {
	pick!("{name} - 快捷方式", "{name} - Shortcut")
}

/// 真实文件和系统图标混在一起删除时，说清楚各有几个、分别怎么处理。
pub fn delete_mixed_confirm(files: usize, system: usize, erase: bool) -> String {
	let total = files + system;
	match language() {
		Language::Chinese => {
			let how = if erase { "被永久删除，无法从回收站恢复" } else { "被移入回收站" };
			format!("确定删除这 {total} 项吗？\n\n• {files} 个文件或文件夹将{how}。\n• {system} 个系统图标仅从桌面移除，系统功能不受影响。")
		}
		Language::English => {
			let files = if files == 1 { "1 file or folder".to_owned() } else { format!("{files} files or folders") };
			let how = if erase { "permanently deleted and can't be restored from the Recycle Bin" } else { "moved to the Recycle Bin" };
			let system = if system == 1 { "1 system icon is".to_owned() } else { format!("{system} system icons are") };
			format!("Delete these {total} items?\n\n• {files} will be {how}.\n• {system} only removed from the desktop; Windows features aren't affected.")
		}
	}
}

/// 文件大小，和 WPF 版 `FenceItem.FormatSize` 一样最多留一两位小数，去掉末尾的零。
pub fn file_size(size: u64) -> String {
	const UNIT: f64 = 1024.0;
	let value = size as f64;
	let trimmed = |value: f64, digits: usize| {
		let text = format!("{value:.digits$}");
		text.trim_end_matches('0').trim_end_matches('.').to_owned()
	};
	match size {
		0..1024 => bytes(size),
		1024..1_048_576 => format!("{} KB", trimmed(value / UNIT, 1)),
		1_048_576..1_073_741_824 => format!("{} MB", trimmed(value / UNIT.powi(2), 1)),
		_ => format!("{} GB", trimmed(value / UNIT.powi(3), 2)),
	}
}

/// 忽略大小写比较，用于路径、扩展名和用户起的名称。
pub fn same(a: &str, b: &str) -> bool {
	a.eq_ignore_ascii_case(b) || (!(a.is_ascii() && b.is_ascii()) && a.chars().flat_map(char::to_uppercase).eq(b.chars().flat_map(char::to_uppercase)))
}

/// 统一大小写，用来当查找的键。
pub fn fold(text: &str) -> String {
	text.to_uppercase()
}

pub fn updated_title(version: &str) -> String {
	pick!("格律已更新到 {version}", "Partita has been updated to {version}")
}

pub fn autostart_failed(reason: &str) -> String {
	pick!("设置失败：{reason}", "Couldn't change this setting: {reason}")
}

/// 开机跳板等了这么久，桌面还没就绪，`detail` 是最后一次的错误。
pub fn desktop_not_ready(seconds: u32, detail: &str) -> String {
	let unit = if seconds == 1 { "second" } else { "seconds" };
	pick!(
		"等了 {seconds} 秒，资源管理器的桌面还没就绪，格律没有启动。\n\n{detail}",
		"Waited {seconds} {unit}, but the File Explorer desktop still isn't ready, so Partita didn't start.\n\n{detail}"
	)
}

pub fn smart_drop_title(folder: &str) -> String {
	pick!("已放入 {folder}", "Added to {folder}")
}

/// 放进智能分区的文件不符合条件，看不到。
pub fn smart_drop_text(hidden: &[String], title: &str) -> String {
	let (count, names) = (hidden.len(), hidden.iter().take(3).cloned().collect::<Vec<_>>().join(list_separator()));
	match language() {
		Language::Chinese => {
			let more = if count > 3 { format!(" 等 {count} 项") } else { String::new() };
			format!("{names}{more} 不符合「{title}」的筛选条件，不在分区里显示。")
		}
		Language::English => {
			let more = if count > 3 { format!(" and {} more", count - 3) } else { String::new() };
			let (verb, they) = if count == 1 { ("doesn't", "it isn't") } else { ("don't", "they aren't") };
			format!("{names}{more} {verb} match the conditions of \"{title}\", so {they} shown in the zone.")
		}
	}
}

pub fn search_more(more: usize) -> String {
	match language() {
		Language::Chinese => format!("还有 {more} 个图标，输入名称或拼音查找"),
		Language::English if more == 1 => "1 more icon. Type a name to find it.".to_owned(),
		Language::English => format!("{more} more icons. Type a name to find them."),
	}
}

pub fn search_source_fence(title: &str) -> String {
	pick!("分区：{title}", "Zone: {title}")
}

pub fn hotkey_taken(hotkey: &str) -> String {
	pick!("快捷键 {hotkey} 已被其他程序占用", "The shortcut {hotkey} is used by another app")
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn comparing_ignores_case() {
		assert!(same("Notepad.EXE", "notepad.exe"));
		assert!(same("Ärger.txt", "äRGER.TXT"));
		assert!(same("报告.Docx", "报告.docx"));
		assert!(!same("报告", "报告1"));
	}

	#[test]
	fn sizes_drop_trailing_zeros() {
		assert_eq!(file_size(1000), "1000 字节");
		assert_eq!((file_size(1024), file_size(1536)), ("1 KB".to_owned(), "1.5 KB".to_owned()));
		assert_eq!((file_size(10 << 20), file_size(5 << 28)), ("10 MB".to_owned(), "1.25 GB".to_owned()));
	}
}
