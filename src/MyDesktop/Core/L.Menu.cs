using MyDesktop.Models;

namespace MyDesktop.Core;

/// <summary>
/// 桌面、文件夹右键菜单（DesktopMenuServer、注册表备用菜单 DesktopMenu）和托盘菜单共用的文字。
/// 带语言参数：右键菜单服务进程按主程序当时的语言显示，不用本进程启动时定下的语言。
/// </summary>
internal static partial class L
{
	public static string MenuNewZone(UiLanguage language) => Pick(language, "新建分区", "New zone");

	public static string MenuNewFolderZone(UiLanguage language) => Pick(language, "新建文件夹映射分区…", "New folder zone…");

	public static string MenuNewSmartZone(UiLanguage language) => Pick(language, "新建智能分区…", "New smart zone…");

	public static string MenuTidyUp(UiLanguage language) => Pick(language, "一键整理桌面…", "Tidy up desktop…");

	public static string MenuDoubleClickToHide(UiLanguage language) => Pick(language, "双击桌面隐藏", "Double-click to hide");

	/// <summary>
	/// 新版右键菜单不显示第二级子菜单，「双击桌面隐藏」的选项直接展开时每项带上前缀。
	/// </summary>
	public static string MenuDoubleClickToHideChoice(UiLanguage language, HideTarget target)
	{
		var name = HideTargetName(target, language);
		return Pick(language, $"双击桌面隐藏：{name}", $"Double-click to hide: {name}");
	}

	public static string MenuPrivacyMode(UiLanguage language) => Pick(language, "隐私模式", "Privacy mode");

	/// <summary>
	/// 注册表备用菜单不能打勾，写成开关。
	/// </summary>
	public static string MenuTogglePrivacyMode(UiLanguage language) => Pick(language, "开关隐私模式", "Toggle privacy mode");

	public static string MenuSettings(UiLanguage language) => Pick(language, "设置…", "Settings…");

	public static string MenuMapToZone(UiLanguage language) => Pick(language, "映射到桌面分区", "Map to a desktop zone");

	public static string MenuNewSmartZoneFromFolder(UiLanguage language) => Pick(language, "用这个文件夹新建智能分区", "New smart zone from this folder");

	/// <summary>
	/// 「双击桌面隐藏」「启动时隐藏」的对象。
	/// </summary>
	public static string HideTargetName(HideTarget target, UiLanguage language)
	{
		return target switch
		{
			HideTarget.All => Pick(language, "图标和分区", "Icons and zones"),
			HideTarget.Icons => Pick(language, "只有桌面图标", "Desktop icons only"),
			HideTarget.Fences => Pick(language, "只有分区", "Zones only"),
		};
	}
}
