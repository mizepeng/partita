namespace MyDesktop.Core;

/// <summary>
/// 托盘菜单、通知区提示和欢迎对话框的文字。
/// </summary>
internal static partial class L
{
	public static string NewSmartZone => T("新建智能分区", "New smart zone");

	public static string CustomConditions => T("自定义条件…", "Custom conditions…");

	public static string LockAllZones => T("锁定所有分区", "Lock all zones");

	public static string ResetZonePositions => T("重置分区位置", "Reset zone positions");

	public static string StartWithWindows => T("开机自动启动", "Start with Windows");

	public static string CheckForUpdates => T("检查更新…", "Check for updates…");

	/// <summary>
	/// 免费版托盘菜单里打开赞助版商店页的一项。
	/// </summary>
	public static string SupportAuthorMenu => T("支持作者（赞助版）…", "Support the author (supporter edition)…");

	public static string StorePageOpenFailed(string url) => T($"没能打开微软商店，可以在浏览器里打开下面的链接：\n\n{url}", $"Couldn't open Microsoft Store. You can open this link in a browser:\n\n{url}");

	public static string AutoStartFailed(string reason) => T($"设置失败：{reason}", $"Couldn't change this setting: {reason}");

	public static string HotkeyTaken(string hotkey) => T($"快捷键 {hotkey} 已被其他程序占用", $"The shortcut {hotkey} is used by another app");

	public static string PeekHotkeyNotActive => T($"速览的快捷键没有生效，可以在{ProductName}设置里换一个。", $"The Peek shortcut isn't working. You can choose another one in {ProductName} settings.");

	public static string PrivacyHotkeyNotActive => T($"隐私模式的快捷键没有生效，可以在{ProductName}设置里换一个。",
			$"The privacy mode shortcut isn't working. You can choose another one in {ProductName} settings.");

	public static string AutoStartOnTitle => T("已开启开机自动启动", "Start with Windows is on");

	/// <summary>
	/// 商店版默认开启开机自启时告诉用户怎么关（通知和欢迎语共用）。
	/// </summary>
	public static string AutoStartOnHint => T($"{ProductName}会在登录 Windows 时自动启动。不需要的话，右键托盘图标，取消勾选「开机自动启动」。",
			$"{ProductName} starts when you sign in to Windows. To turn this off, right-click the tray icon and uncheck \"Start with Windows\".");

	public static string RunningInBackgroundTitle => T($"{ProductName}已在后台运行", $"{ProductName} is running in the background");

	public static string RunningInBackgroundText => T("右键托盘图标可以新建分区或打开设置。", "Right-click the tray icon to create a zone or open settings.");

	public static string WelcomeTitle => T($"欢迎使用{ProductName}", $"Welcome to {ProductName}");

	/// <summary>
	/// 第一次运行的欢迎语；商店版默认开了开机自启时插一段怎么关。
	/// </summary>
	public static string WelcomeMessage(bool autoStartOn)
	{
		return T($"{ProductName}用分区把桌面上的图标分门别类地收纳起来。\n\n"
						+ "要现在按文件类型一键整理桌面吗？整理只是把图标归入各个分区，文件仍留在桌面文件夹里，不会被移动；随时可以把图标拖回桌面。\n\n"
						+ (autoStartOn ? "已开启开机自动启动。不需要的话，右键托盘图标，取消勾选「开机自动启动」。\n\n" : string.Empty)
						+ "小提示：双击桌面空白处可以隐藏/显示所有图标和分区；右键托盘图标可以新建分区或打开设置。",
				$"{ProductName} sorts the icons on your desktop into zones.\n\n"
						+ "Tidy up your desktop by file type now? Tidying up only places icons into zones. The files stay in your Desktop folder and aren't moved, "
						+ "and you can drag icons back onto the desktop at any time.\n\n"
						+ (autoStartOn ? "Start with Windows is on. To turn it off, right-click the tray icon and uncheck \"Start with Windows\".\n\n" : string.Empty)
						+ "Tip: Double-click an empty area of the desktop to hide or show all icons and zones. Right-click the tray icon to create a zone or open settings.");
	}

	public static string WelcomeTidyUp => T("一键整理桌面", "Tidy up desktop");

	public static string WelcomeEmptyZone => T("先创建一个空分区", "Create an empty zone");

	public static string UpdatedTitle(string version) => T($"{ProductName}已更新到 {version}", $"{ProductName} has been updated to {version}");

	public static string UpdatedText => T("新版本已安装完成，分区和设置保持不变。", "The new version is installed. Your zones and settings are unchanged.");

	public static string ElevatedTitle => T($"{ProductName}正以管理员身份运行", $"{ProductName} is running as administrator");

	public static string ElevatedText => T("图标右键菜单会缺少火绒、WinRAR 等部分软件的菜单项。以普通权限启动即可恢复。",
			"Icon context menus will be missing items from some apps, such as WinRAR. Start it without administrator rights to get them back.");

	public static string RuntimeOutdatedTitle => T(".NET 运行时版本过旧", ".NET runtime is out of date");

	public static string RuntimeOutdatedText(string current, string minimum) => T($"{ProductName}正在用 .NET 桌面运行时 {current}，建议更新到 {minimum} 或更新版本。点击此处下载。",
			$"{ProductName} is using .NET Desktop Runtime {current}. Update to {minimum} or later. Click here to download it.");

	public static string BrowserOpenFailed(string url) => T($"没能打开浏览器，请手动打开下面的链接下载：\n\n{url}", $"Couldn't open the browser. Open this link to download it:\n\n{url}");
}
