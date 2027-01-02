using Microsoft.Win32;

namespace MyDesktop.Core;

/// <summary>
/// 在桌面右键菜单中提供 MyDesktop 子菜单，优先用已签名的扩展包（见 DesktopMenuPackage），
/// Windows 11 的新式菜单和「显示更多选项」中都会出现；没有扩展包或注册失败时，
/// 退回写当前用户注册表的静态菜单（只出现在「显示更多选项」里，部分预览版 Windows 会忽略）。
/// Windows 10 上扩展包只管文件夹，桌面空白处要靠注册表那份，两样都要有：清单里登记的是文件夹空白处（Directory\Background），
/// Windows 11 连桌面一起算，Windows 10 不算（19045 实测），专指桌面的 DesktopBackground 类型要 Windows 11 22H2 才有。
/// 注册表那份不写文件夹的菜单，否则和扩展包的重复。
/// </summary>
internal static class DesktopMenu
{
	const string KeyPath = @"Software\Classes\DesktopBackground\Shell\MyDesktop";
	const int SeparatorBefore = 0x20;
	static readonly object Gate = new();

	/// <summary>
	/// 在后台线程执行：注册扩展包要调用 PowerShell，耗时一两秒。
	/// </summary>
	public static void Apply(bool enabled)
	{
		Task.Run(() =>
		{
			lock (Gate)
			{
				try
				{
					Update(enabled, DesktopHost.IsWindows10);
				}
				catch (Exception ex)
				{
					Log.Warn("更新桌面右键菜单失败", ex);
				}
			}
		});
	}

	/// <summary>
	/// 每次启动都会走到这里，所以老用户更新后菜单自己出来，Windows 10 升级到 Windows 11 后注册表那份自己删掉。
	/// </summary>
	/// <param name="windows10">按系统版本判断：扩展包在 Windows 10 上也注册得成功，从注册结果看不出桌面上有没有菜单。</param>
	internal static void Update(bool enabled, bool windows10)
	{
		// 桌面空白处的菜单有没有由包提供
		bool packaged = false;
		if (StoreEdition.IsStore)
		{
			// 商店版的菜单由主包清单提供，一直注册着；设置里关掉时由菜单服务向主程序查询状态后隐藏（AppCommands.EncodeState）
			packaged = true;
		}
		else if (enabled)
		{
			packaged = DesktopMenuPackage.Register() && !windows10;
		}
		else
		{
			DesktopMenuPackage.Unregister();
		}
		// Windows 11 上两种方式同时存在时，「显示更多选项」里会出现两个 MyDesktop
		if (enabled && !packaged)
		{
			Register();
		}
		else
		{
			Registry.CurrentUser.DeleteSubKeyTree(KeyPath, false);
		}
	}

	static void Register()
	{
		var exe = Environment.ProcessPath;
		if (string.IsNullOrEmpty(exe))
		{
			return;
		}
		var icon = $"\"{exe}\",0";
		using var root = Registry.CurrentUser.CreateSubKey(KeyPath);
		root.SetValue("MUIVerb", L.ProductName);
		root.SetValue("Icon", icon);
		// 值为空字符串表示子命令定义在下面的 shell 子项里
		root.SetValue("SubCommands", string.Empty);
		using var shell = root.CreateSubKey("shell");
		foreach (var name in shell.GetSubKeyNames())
		{
			shell.DeleteSubKeyTree(name, false);
		}
		// 子项按名称排序显示，用数字前缀固定顺序；文字按主程序的界面语言，每次主程序启动时重写（见 FenceManager 启动时的 Apply）
		var language = L.Current;
		AddItem(shell, "1NewFence", L.MenuNewZone(language), AppCommand.NewFence, exe, 0);
		AddItem(shell, "2NewPortalFence", L.MenuNewFolderZone(language), AppCommand.NewPortalFence, exe, 0);
		AddItem(shell, "3NewSmartFence", L.MenuNewSmartZone(language), AppCommand.NewSmartFence, exe, 0);
		AddItem(shell, "4Organize", L.MenuTidyUp(language), AppCommand.Organize, exe, 0);
		AddItem(shell, "5Privacy", L.MenuTogglePrivacyMode(language), AppCommand.TogglePrivacy, exe, SeparatorBefore);
		AddItem(shell, "6Settings", L.MenuSettings(language), AppCommand.ShowSettings, exe, 0);
	}

	static void AddItem(RegistryKey shell, string key, string text, AppCommand command, string exe, int flags)
	{
		using var item = shell.CreateSubKey(key);
		item.SetValue("MUIVerb", text);
		if (flags != 0)
		{
			item.SetValue("CommandFlags", flags, RegistryValueKind.DWord);
		}
		using var commandKey = item.CreateSubKey("command");
		var line = $"\"{exe}\" --command {command.ToArgument()}";
		if (AppPaths.IsCustomDataDir)
		{
			line += $" --data \"{AppPaths.DataDir}\"";
		}
		commandKey.SetValue(string.Empty, line);
	}
}
