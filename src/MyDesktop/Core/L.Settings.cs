using MyDesktop.Models;
using MyDesktop.Views;

namespace MyDesktop.Core;

/// <summary>
/// 设置窗口的文字。
/// </summary>
internal static partial class L
{
	/// <summary>
	/// 导航里各页的名字。
	/// </summary>
	public static string SettingsPageName(SettingsPage page)
	{
		return page switch
		{
			SettingsPage.General => T("常规", "General"),
			SettingsPage.Desktop => T("桌面", "Desktop"),
			SettingsPage.Fences => T("分区", "Zones"),
			SettingsPage.Appearance => T("外观", "Appearance"),
			SettingsPage.Privacy => T("隐私模式", "Privacy mode"),
			SettingsPage.Overlays => T("角标", "Overlays"),
			SettingsPage.Rules => T("整理规则", "Rules"),
			SettingsPage.Backup => T("备份", "Backup"),
			SettingsPage.ResetDefaults => T("恢复默认", "Reset"),
			SettingsPage.Help => T("使用说明", "Help"),
			SettingsPage.Thanks => T("致谢", "Credits"),
			SettingsPage.About => T("关于", "About"),
		};
	}

	public static string ResetPageTitle => T("恢复默认", "Reset to defaults");

	public static string ResetPageConfirm(SettingsPage page)
	{
		var name = SettingsPageName(page);
		return T($"把「{name}」页的设置恢复成默认值吗？", $"Reset the settings on the \"{name}\" page to their defaults?");
	}

	public static string ResetPageButton => T("恢复默认", "Reset");

	public static string LanguageSection => T("语言", "Language");

	public static string LanguageTitle => T("界面语言", "Display language");

	public static string LanguageHint => T($"改了要重启{ProductName}才生效。跟随系统：Windows 显示语言是中文时用简体中文，其他语言用英文",
			$"Takes effect after {ProductName} restarts. Follow system uses Simplified Chinese when the Windows display language is Chinese, and English otherwise.");

	/// <summary>
	/// 语言下拉框里的选项：两种语言写各自的原名，不翻译，看不懂当前界面的人也找得到自己的语言。
	/// </summary>
	public static string LanguageName(LanguagePreference preference)
	{
		return preference switch
		{
			LanguagePreference.FollowSystem => T("跟随系统", "Follow system"),
			LanguagePreference.Chinese => "简体中文",
			LanguagePreference.English => "English",
		};
	}

	/// <summary>
	/// 改了界面语言后问要不要重启：用切换后的语言写，选错了语言的人也看得懂。
	/// </summary>
	public static string LanguageRestartTitle(UiLanguage target) => Pick(target, $"重启{ProductNameFor(target)}", $"Restart {ProductNameFor(target)}");

	public static string LanguageRestartMessage(UiLanguage target)
	{
		var name = ProductNameFor(target);
		return Pick(target, $"界面语言要重启{name}才能切换。只是关掉再打开{name}，几秒钟就好，不会重启电脑。现在重启吗？",
				$"{name} needs to restart to switch the display language. It only closes and reopens {name}, which takes a few seconds; your PC won't restart. Restart now?");
	}

	public static string LanguageRestartNow(UiLanguage target) => Pick(target, "现在重启", "Restart now");

	public static string LanguageRestartLater(UiLanguage target) => Pick(target, "稍后", "Later");

	public static string RestartReasonOverlays => T($"取消勾选的角标处理程序：角标已不再显示，但已经载入的扩展要重启{ProductName}才会卸载",
			$"Unchecked overlay handlers: the overlays are no longer shown, but extensions that are already loaded are unloaded only after {ProductName} restarts");

	public static string RestartReasonHardware => T($"关掉了硬件加速：已改用 CPU 绘制，但显卡驱动已经占用的内存要重启{ProductName}才会释放",
			$"Hardware acceleration turned off: drawing now uses the CPU, but memory already held by the graphics driver is freed only after {ProductName} restarts");

	/// <summary>
	/// 关闭设置窗口时列出的「要重启才生效」的一项。
	/// </summary>
	public static string RestartReasonLanguage => T($"界面语言：要重启{ProductName}才会切换", $"Display language: switches after {ProductName} restarts");
}
