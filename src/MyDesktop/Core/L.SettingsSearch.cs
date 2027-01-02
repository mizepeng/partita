using MyDesktop.Models;

namespace MyDesktop.Core;

internal static partial class L
{
	public static string FindSetting => T("搜索设置", "Find a setting");
	public static string FindSettingTip => T("搜索设置 (Ctrl+F)", "Find a setting (Ctrl+F)");
	public static string SettingMatches => T("匹配的设置", "Matching settings");
	public static string SearchDoubleClickTarget => T("双击时隐藏哪些内容", "What to hide on double-click");
	public static string SearchStartupTarget => T("启动时隐藏哪些内容", "What to hide at startup");
	public static string PreviewQuickLook => T("QuickLook", "QuickLook");
	public static string PreviewPowerToys => T("PowerToys Peek", "PowerToys Peek");
	public static string PreviewSeer => T("Seer", "Seer");
	public static string SearchPreviewArgs => T("自定义程序的命令行参数", "Custom program arguments");
	public static string SearchPreviewPath => T("自定义预览程序路径", "Custom preview program path");
	public static string SearchService => T("索引服务", "Indexing service");
	public static string SearchInstalledEverything => T("使用已安装的 Everything", "Use my installed copy of Everything");
	public static string SearchDetectEverything => T("重新检测 Everything", "Detect Everything again");
	public static string SearchIconLayout => T("图标大小和间距", "Icon size and spacing");
	public static string SearchScreenMargin => T("吸附时屏幕边缘留白", "Screen margin when snapping");
	public static string SearchSnapGuides => T("吸附时对齐其他分区，并显示辅助线", "Align with other zones and show guides");
	public static string SearchFenceFontSize => T("分区文字大小", "Zone font size");
	public static string SearchDesktopFontSize => T("桌面图标文字大小", "Desktop icon font size");
	public static string SearchVersion => T("版本信息", "Version information");
	public static string SearchPreviewOff => T("关闭空格预览", "Turn off Space preview");
	public static string SearchUpdateNotes => T("更新内容", "Release notes");
	public static string SearchCapture => T("自动取景", "Auto capture");

	public static string SearchEnable(string name) => T($"请先开启「{name}」。", $"Turn on “{name}” first.");
	public static string SearchDisable(string name) => T($"请先关闭「{name}」。", $"Turn off “{name}” first.");
	public static string SearchChoose(string name) => T($"请先选择「{name}」。", $"Select “{name}” first.");
	public static string SearchStartupHide => T("请先将「启动时」设为「隐藏」。", "Set “At startup” to “Hide” first.");
	public static string SearchPreviewTool => T("请先安装对应的预览工具，再点「重新检测」。", "Install the preview tool, then select “Detect again”.");
	public static string SearchPulseSetup => T("请先选择 Pulse，查看插件安装提示。", "Select Pulse to see extension setup instructions.");
	public static string SearchOverlayAll => T("已选中全部可用角标。", "All available overlays are selected.");
	public static string SearchOverlayNone => T("没有已选中的角标。", "No overlays are selected.");
	public static string SearchBusy => T("暂时不可用，请查看这里的状态提示。", "Currently unavailable. Check the status here.");
	public static string SearchGlassEffect => T("请先将背景效果设为「液态玻璃」。", "Set the background effect to “Liquid glass” first.");
	public static string SearchGlassEditing => T("请先关闭液态玻璃调节窗口。", "Close the glass editor first.");
	public static string SearchGlassHardware => T("请先到「常规」开启硬件加速。", "Turn on hardware acceleration in General first.");
	public static string SearchBlurEffect => T("使用静态壁纸并将背景效果设为「毛玻璃」后可调节。", "Use a static wallpaper and select “Frosted glass” to adjust this.");
	public static string SearchFallbackExists => T("已有兜底规则，在规则列表末尾。", "A catch-all rule already exists at the end of the list.");
	public static string SearchNoPassword => T("尚未设置分区密码。", "No zone password has been set.");
	public static string SearchAlreadyActive => T("赞助版已激活。", "The supporter edition is already active.");
	public static string SearchNoUpdate => T("检查到新版本后，这里会显示更新内容和操作。", "Release notes and actions appear here when an update is available.");

	// 仅作匹配词，不在界面显示。用竖线隔开，避免相邻别名拼出无关结果。
	internal static class SettingAliases
	{
		static string Options<T>(Func<T, string> label) where T : struct, Enum
		{
			string Names() => string.Join('|', Enum.GetValues<T>().Select(label));
			return ReadText(UiLanguage.Chinese, Names) + "|" + ReadText(UiLanguage.English, Names);
		}

		public static string Language => "中文|英文|Chinese|" + Options<LanguagePreference>(LanguageName);
		public const string AutoStart = "自启|自启动|开机自启|开机自启动|开机启动|autorun|autostart|launch at startup";
		public const string Hotkey = "热键|hotkey|keyboard shortcut";
		public const string Files = "文件搜索|本机搜索|file search|Everything";
		public const string BundledSource = "内置搜索|内置版|搜索来源|bundled Everything|search source";
		public const string InstalledSource = "外部 Everything|已安装 Everything|复用 Everything|外部搜索|搜索来源|installed Everything|external Everything|search source";
		public const string DetectSource = "重新检测外部 Everything|Everything 重新检测|redetect Everything|detect again Everything";
		public const string Index = "搜索整台电脑|移除索引服务|whole PC|remove indexing service";
		public const string Preview = "空格键|spacebar";
		public const string PreviewOff = "关闭预览|preview off";
		public const string Mouse = "双击隐藏|隐藏桌面图标|double click to hide";
		public static string HideTargets => Options<HideTarget>(v => HideTargetName(v, TextLanguage));
		public static string Startup => "启动隐藏|启动显示|" + Options<StartupVisibility>(StartupVisibilityName);
		public const string Roll = "悬停展开|hover expand";
		public const string Align = "标签对齐|左对齐|右对齐|align tabs";
		public const string Gap = "分区间距|zone spacing";
		public const string ScreenMargin = "屏幕留白|屏幕边距|屏幕边缘间距|屏幕边缘距离|边缘留白|工作区边距|screen edge margin|screen padding|edge spacing|work area margin";
		public const string SnapGuides = "对齐辅助线|智能对齐|智能参考线|吸附辅助线|间距辅助线|等间距|对齐线|snap guides|smart guides|alignment guides|spacing guides|equal spacing";
		public const string Color = "自定义颜色|调色|custom color";
		public const string Opacity = "透明度|背景透明度|transparency";
		public const string SettingsAppearance = "设置界面外观|设置外观|设置样式|设置主题|跟随外观|settings appearance|settings theme|settings style";
		public const string SettingsBackground = "设置背景|设置界面背景|手动指定|系统默认|settings background|dialog background|system default|settings liquid glass|设置液态玻璃|" + Effect;
		public const string Effect = "毛玻璃|半透明|系统亚克力|acrylic|frosted glass|translucent";
		public const string Capture = "开启自动取景|停止取景|enable auto capture|stop capture";
		public const string Glass = "液态玻璃|液态玻璃设置|glass editor";
		public static string Icons => "图标尺寸|icon size|" + Options<IconSizeMode>(IconSizeName);
		public const string IconLayout = "调节图标大小和间距|图标间距|图标间隔|水平间距|垂直间距|横向间距|纵向间距|图标水平间距|图标垂直间距|icon spacing|horizontal spacing|vertical spacing";
		public const string Font = "字体|font family|typeface";
		public const string FontSize = "字号|字体大小|font size";
		public static string Reveal => Options<PrivacyReveal>(PrivacyRevealName);
		public const string Mask = "打码|马赛克|遮挡|obscure|mask";
		public const string Password = "设置密码|修改密码|更改密码|set password|change password";
		public const string Arrows = "快捷方式箭头|小箭头|shortcut arrow";
		public const string Rules = "扩展名|文件夹|通配符|名称条件|快捷方式目标|extension|wildcard|folder|shortcut target";
		public const string Import = "导入配置|导入设置|import settings";
		public const string Backup = "恢复备份|还原|删除备份|restore backup|delete backup";
		public const string Reset = "重置|还原默认|restore defaults";
		public const string Sponsor = "激活码|支持作者|购买赞助版|爱发电|activation code|support the author|buy supporter edition";
		public const string Switch = "更换版本|换版本|经典版|切换版本|switch version|classic";
		public const string SwitchBackup = "换版本|换回经典版|switch version";
		public const string RustTrial = "预览版|体验版|测试版|内测|beta";
		public const string Data = "配置文件|日志文件|数据目录|app.log|settings.json|data folder";
		public const string Feedback = "问题反馈|建议|GitHub|issue|feedback";
	}
}
