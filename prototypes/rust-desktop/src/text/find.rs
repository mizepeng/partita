//! 在设置里搜索选项的文字和别名，与 WPF 版的 `L.SettingsSearch.cs` 一致。

use super::{Language, choose, language};

texts! {
	title: "搜索设置", "Find a setting";
	tip: "搜索设置 (Ctrl+F)", "Find a setting (Ctrl+F)";
	double_click_target: "双击时隐藏哪些内容", "What to hide on double-click";
	startup_target: "启动时隐藏哪些内容", "What to hide at startup";
	preview_args: "自定义程序的命令行参数", "Custom program arguments";
	preview_path: "自定义预览程序路径", "Custom preview program path";
	service: "索引服务", "Indexing service";
	installed_everything: "使用已安装的 Everything", "Use my installed copy of Everything";
	detect_everything: "重新检测 Everything", "Detect Everything again";
	icon_layout: "图标大小和间距", "Icon size and spacing";
	fence_font_size: "分区文字大小", "Zone font size";
	desktop_font_size: "桌面图标文字大小", "Desktop icon font size";
	version: "版本信息", "Version information";
	preview_off: "关闭空格预览", "Turn off Space preview";
	update_notes: "更新内容", "Release notes";
	capture: "自动取景", "Auto capture";
	startup_hide: "请先将「启动时」设为「隐藏」。", "Set “At startup” to “Hide” first.";
	preview_tool: "请先安装对应的预览工具，再点「重新检测」。", "Install the preview tool, then select “Detect again”.";
	pulse_setup: "请先选择 Pulse，查看插件安装提示。", "Select Pulse to see extension setup instructions.";
	overlay_all: "已选中全部可用角标。", "All available overlays are selected.";
	overlay_none: "没有已选中的角标。", "No overlays are selected.";
	busy: "暂时不可用，请查看这里的状态提示。", "Currently unavailable. Check the status here.";
	glass_effect: "请先将背景效果设为「液态玻璃」。", "Set the background effect to “Liquid glass” first.";
	glass_editing: "请先关闭液态玻璃调节窗口。", "Close the glass editor first.";
	glass_hardware: "请先到「常规」开启硬件加速。", "Turn on hardware acceleration in General first.";
	blur_effect: "使用静态壁纸并将背景效果设为「毛玻璃」后可调节。", "Use a static wallpaper and select “Frosted glass” to adjust this.";
	fallback_exists: "已有兜底规则，在规则列表末尾。", "A catch-all rule already exists at the end of the list.";
	no_password: "尚未设置分区密码。", "No zone password has been set.";
	already_active: "赞助版已激活。", "The supporter edition is already active.";
	no_update: "检查到新版本后，这里会显示更新内容和操作。", "Release notes and actions appear here when an update is available.";
}

pub fn enable(name: &str) -> String {
	pick!("请先开启「{name}」。", "Turn on “{name}” first.")
}

pub fn disable(name: &str) -> String {
	pick!("请先关闭「{name}」。", "Turn off “{name}” first.")
}

pub fn select(name: &str) -> String {
	pick!("请先选择「{name}」。", "Select “{name}” first.")
}

/// 只用来匹配，不在界面上显示。用竖线隔开，免得相邻的两个连起来搜出不相干的结果。
pub mod alias {
	use super::super::{self as text, Language, read, settings as t};
	use crate::settings::{HideTarget, IconSizeMode, LanguagePreference, PrivacyReveal, StartupVisibility};

	pub const AUTO_START: &str = "自启|自启动|开机自启|开机自启动|开机启动|autorun|autostart|launch at startup";
	pub const HOTKEY: &str = "热键|hotkey|keyboard shortcut";
	pub const FILES: &str = "文件搜索|本机搜索|file search|Everything";
	pub const BUNDLED_SOURCE: &str = "内置搜索|内置版|搜索来源|bundled Everything|search source";
	pub const INSTALLED_SOURCE: &str = "外部 Everything|已安装 Everything|复用 Everything|外部搜索|搜索来源|installed Everything|external Everything|search source";
	pub const DETECT_SOURCE: &str = "重新检测外部 Everything|Everything 重新检测|redetect Everything|detect again Everything";
	pub const INDEX: &str = "搜索整台电脑|移除索引服务|whole PC|remove indexing service";
	pub const PREVIEW: &str = "空格键|spacebar";
	pub const PREVIEW_OFF: &str = "关闭预览|preview off";
	pub const MOUSE: &str = "双击隐藏|隐藏桌面图标|double click to hide";
	pub const ROLL: &str = "悬停展开|hover expand";
	pub const ALIGN: &str = "标签对齐|左对齐|右对齐|align tabs";
	pub const GAP: &str = "分区间距|zone spacing";
	pub const SCREEN_MARGIN: &str = "屏幕留白|屏幕边距|屏幕边缘间距|屏幕边缘距离|边缘留白|工作区边距|screen edge margin|screen padding|edge spacing|work area margin";
	pub const SNAP_GUIDES: &str = "对齐辅助线|智能对齐|智能参考线|吸附辅助线|间距辅助线|等间距|对齐线|snap guides|smart guides|alignment guides|spacing guides|equal spacing";
	pub const COLOR: &str = "自定义颜色|调色|custom color";
	pub const OPACITY: &str = "透明度|背景透明度|transparency";
	pub const SETTINGS_APPEARANCE: &str = "设置界面外观|设置外观|设置样式|设置主题|跟随外观|settings appearance|settings theme|settings style";
	pub const SETTINGS_BACKGROUND: &str = "设置背景|设置界面背景|手动指定|系统默认|settings background|dialog background|system default|settings liquid glass|设置液态玻璃|毛玻璃|半透明|系统亚克力|acrylic|frosted glass|translucent";
	pub const EFFECT: &str = "毛玻璃|半透明|系统亚克力|acrylic|frosted glass|translucent";
	pub const CAPTURE: &str = "开启自动取景|停止取景|enable auto capture|stop capture";
	pub const GLASS: &str = "液态玻璃|液态玻璃设置|glass editor";
	pub const ICON_LAYOUT: &str = "调节图标大小和间距|图标间距|图标间隔|水平间距|垂直间距|横向间距|纵向间距|图标水平间距|图标垂直间距|icon spacing|horizontal spacing|vertical spacing";
	pub const FONT: &str = "字体|font family|typeface";
	pub const FONT_SIZE: &str = "字号|字体大小|font size";
	pub const MASK: &str = "打码|马赛克|遮挡|obscure|mask";
	pub const PASSWORD: &str = "设置密码|修改密码|更改密码|set password|change password";
	pub const ARROWS: &str = "快捷方式箭头|小箭头|shortcut arrow";
	pub const RULES: &str = "扩展名|文件夹|通配符|名称条件|快捷方式目标|extension|wildcard|folder|shortcut target";
	pub const IMPORT: &str = "导入配置|导入设置|import settings";
	pub const BACKUP: &str = "恢复备份|还原|删除备份|restore backup|delete backup";
	pub const SWITCH: &str = "更换版本|换版本|Rust 版|切换版本|switch version|rust";
	pub const SWITCH_BACKUP: &str = "换版本|换成 Rust 版|switch version";
	pub const RESET: &str = "重置|还原默认|restore defaults";
	pub const SPONSOR: &str = "激活码|支持作者|购买赞助版|爱发电|activation code|support the author|buy supporter edition";
	pub const DATA: &str = "配置文件|日志文件|数据目录|app.log|settings.json|data folder";
	pub const FEEDBACK: &str = "问题反馈|建议|GitHub|issue|feedback";

	/// 几个选项在两种语言里的名称。
	fn both<S: AsRef<str>>(names: impl Fn() -> Vec<S>) -> String {
		let one = |language| read(language, || names().iter().map(|n| n.as_ref().to_owned()).collect::<Vec<_>>().join("|"));
		format!("{}|{}", one(Language::Chinese), one(Language::English))
	}

	pub fn language() -> String {
		"中文|英文|Chinese|".to_owned() + &both(|| [LanguagePreference::FollowSystem, LanguagePreference::Chinese, LanguagePreference::English].map(t::language_name).into())
	}

	pub fn hide_targets() -> String {
		both(|| [HideTarget::All, HideTarget::Icons, HideTarget::Fences].map(text::hide_target).into())
	}

	pub fn startup() -> String {
		"启动隐藏|启动显示|".to_owned() + &both(|| [StartupVisibility::Show, StartupVisibility::Hide, StartupVisibility::Restore].map(t::startup_visibility_name).into())
	}

	pub fn icons() -> String {
		"图标尺寸|icon size|".to_owned() + &both(|| IconSizeMode::ALL.map(text::icon_size_name).into())
	}

	pub fn reveal() -> String {
		both(|| [PrivacyReveal::Hover, PrivacyReveal::DesktopActive, PrivacyReveal::Never].map(t::privacy_reveal_name).into())
	}
}
