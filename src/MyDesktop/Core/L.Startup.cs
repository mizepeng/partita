namespace MyDesktop.Core;

/// <summary>
/// 启动阶段、主界面出来之前的提示：开机跳板等不到桌面、商店版要先卸载免费版、文件夹交不给正在运行的实例。
/// </summary>
internal static partial class L
{
	public static string MapToDesktopZone => MenuMapToZone(Current);

	public static string InstanceNotResponding => T($"{ProductName} 正在运行，但没有响应。请稍后再试。", $"{ProductName} is running but isn't responding. Try again later.");

	public static string AutoStartTitle => T($"{ProductName} 开机启动", $"{ProductName} startup");

	/// <summary>
	/// 开机跳板等了 seconds 秒资源管理器的桌面还没就绪；detail 是最后一次的错误。
	/// </summary>
	public static string DesktopNotReady(int seconds, string detail)
	{
		return T($"等了 {seconds} 秒，资源管理器的桌面还没就绪，{ProductName} 没有启动。\n\n{detail}",
				$"Waited {seconds} {(seconds == 1 ? "second" : "seconds")}, but the File Explorer desktop still isn't ready, so {ProductName} didn't start.\n\n{detail}");
	}

	public static string DesktopWindowMissing => T("资源管理器的桌面窗口还没出现", "The File Explorer desktop window hasn't appeared yet");

	public static string SponsorEditionTitle => T($"{ProductName} 赞助版", $"{ProductName} Sponsor Edition");

	public static string FreeEditionInstalled => T($"电脑上还装着免费版 {ProductName}。两个版本不能同时使用（桌面右键菜单、开机启动会冲突），请先卸载免费版。\n\n"
					+ "分区和设置两个版本共用：卸载最后问是否删除分区设置时选「保留」，换成赞助版后原样保留。\n\n"
					+ $"卸载完成后，从开始菜单重新打开 {ProductName}。",
			$"The free edition of {ProductName} is still installed on this PC. The two editions can't be used at the same time "
					+ "(their desktop context menus and startup entries conflict), so uninstall the free edition first.\n\n"
					+ "Both editions share the same zones and settings. When the uninstaller asks at the end whether to delete them, choose \"Keep\", "
					+ "and the Sponsor Edition will pick them up as they are.\n\n"
					+ $"After uninstalling, open {ProductName} again from the Start menu.");

	public static string UninstallFreeEdition => T("卸载免费版", "Uninstall free edition");

	/// <summary>
	/// 没能打开免费版的卸载程序；displayName 是卸载项里实际的名字，用户在「已安装的应用」里按它找。
	/// </summary>
	public static string UninstallerOpenFailed(string reason, string displayName)
	{
		return T($"没能打开免费版的卸载程序：{reason}\n\n请到「设置 → 应用 → 已安装的应用」里卸载「{displayName}」。",
				$"Couldn't open the free edition's uninstaller: {reason}\n\nUninstall \"{displayName}\" in Settings > Apps > Installed apps.");
	}
}
