namespace MyDesktop.Core;

/// <summary>
/// 新建、映射、删除分区，高亮，外观应用到所有分区，恢复配置，分区密码锁和 Windows Hello 的文字。
/// </summary>
internal static partial class L
{
	// 新建与映射
	public static string PickPortalFolder => T("选择要映射到分区的文件夹", "Choose a folder to show in a zone");

	public static string NewPortalFenceTitle => T("新建映射分区", "New folder zone");

	public static string FolderAlreadyMapped => T("这个文件夹已经有对应的分区了。", "This folder already has a zone.");

	public static string SmartFenceDefaultTitle => T("智能分区", "Smart zone");

	public static string NewSmartFenceTitle => T("新建智能分区", "New smart zone");

	public static string SmartSourceUnavailable(string error) => T($"取不到来源文件夹：{error}", $"Couldn't get the source folder: {error}");

	public static string SmartSourceMissing(string folder) => T($"来源文件夹不存在：{folder}", $"The source folder doesn't exist: {folder}");

	public static string SmartNotFolders(IEnumerable<string> items)
	{
		var list = string.Join("\n", items);
		return T($"只能用文件夹新建智能分区，下面这些不是文件夹：\n\n{list}", $"Smart zones can only be made from folders. These aren't folders:\n\n{list}");
	}

	public static string AlreadyMapped(string folder, string title) => T($"「{folder}」已经映射成分区「{title}」了。", $"\"{folder}\" is already shown in the zone \"{title}\".");

	public static string MapNotFolders(IEnumerable<string> items)
	{
		var list = string.Join("\n", items);
		return T($"只能把文件夹映射成分区，下面这些不是文件夹：\n\n{list}", $"Only folders can be shown in zones. These aren't folders:\n\n{list}");
	}

	public static string PickNewPortalFolder => T("选择要映射的文件夹", "Choose a folder");

	public static string ChangePortalFolderTitle => T("更换映射文件夹", "Change folder");

	public static string NoDesktopPortal => T("桌面上的图标请直接拖进普通分区收纳，不需要映射桌面文件夹。",
			"Drag desktop icons straight into a regular zone. There's no need to show the Desktop folder in a zone.");

	// 删除分区
	public static string DeleteFenceTitle => T("删除分区", "Delete zone");

	public static string DeleteFenceConfirm(string title, bool portal)
	{
		return portal
				? T($"确定删除映射分区「{title}」吗？\n\n只删除分区本身，被映射的文件夹及其中的文件不受影响。",
						$"Delete the folder zone \"{title}\"?\n\nOnly the zone is removed. The folder and the files in it aren't affected.")
				: T($"确定删除分区「{title}」吗？\n\n分区中的图标会回到桌面上，文件不受影响。",
						$"Delete the zone \"{title}\"?\n\nIts icons go back to the desktop. Files aren't affected.");
	}

	// 桌面上框选空白处后弹出的菜单
	public static string DrawCreateFence => T("创建分区", "Create zone");

	public static string DrawCreatePortalFence => T("创建映射分区…", "Create folder zone…");

	public static string DrawCreateSmartFence => T("创建智能分区", "Create smart zone");

	// 高亮
	public static string HighlightRed => T("红色", "Red");

	public static string HighlightOrange => T("橙色", "Orange");

	public static string HighlightYellow => T("黄色", "Yellow");

	public static string HighlightGreen => T("绿色", "Green");

	public static string HighlightBlue => T("蓝色", "Blue");

	public static string HighlightPurple => T("紫色", "Purple");

	public static string RemoveHighlight => T("取消高亮", "Remove highlight");

	public static string Highlight => T("高亮", "Highlight");

	// 外观应用到所有分区
	public static string ApplyAppearanceTitle => T("外观应用到所有分区", "Apply appearance to all zones");

	public static string ApplyAppearanceConfirm(string title, int others)
	{
		return T($"把分区「{title}」的外观应用到其他 {others} 个分区？\n\n会照搬背景颜色、不透明度、背景效果、边框、图标大小、间距和是否显示图标名称。各分区的位置、大小、名称和里面的内容不变。\n\n应用前会自动备份当前配置，可以在设置里恢复。",
				$"Apply the appearance of \"{title}\" to the other {(others == 1 ? "zone" : $"{others} zones")}?\n\n"
				+ "This copies the background color, opacity, background effect, border, icon size, spacing and whether icon names are shown. "
				+ "Each zone keeps its position, size, name and contents.\n\n"
				+ "Your current settings are backed up first, and you can restore them in settings.");
	}

	public static string Apply => T("应用", "Apply");

	// 恢复配置
	public static string RestoreSettingsTitle => T("恢复配置", "Restore settings");

	public static string RestoreUnreadable(string error) => T($"无法读取这个配置文件：{error}", $"Couldn't read this settings file: {error}");

	public static string RestoreConfirm => T("将用这份配置替换当前的全部分区和设置，程序会重新启动。\n\n当前配置会先自动备份一份，恢复错了可以再恢复回来。",
			$"All your current zones and settings will be replaced with this file, and {ProductName} will restart.\n\nYour current settings are backed up first, so you can switch "
			+ "back if needed.");

	public static string RestoreAndRestart => T("恢复并重启", "Restore and restart");

	// 分区密码锁
	public static string SetFencePasswordTitle => T("设置分区密码", "Set zone password");

	public static string ChangeFencePasswordTitle => T("修改分区密码", "Change zone password");

	public static string SetFencePasswordFirst => T("上了密码锁的分区要输入这个密码才显示里面的图标，卷起或鼠标离开后自动重新锁上。所有分区共用这一个密码，可以在设置的「隐私模式」页修改，也可以改用 Windows Hello 解锁。",
			"Zones with a password lock show their icons only after you enter this password, and lock again when rolled up or when the pointer leaves. All zones share this "
			+ "password. You can change it on the Privacy mode page in settings, or unlock with Windows Hello instead.");

	public static string FencePasswordBackup => T("解锁方式是 Windows Hello，这个密码在 Hello 用不了时备用。所有分区共用这一个密码。",
			"Zones unlock with Windows Hello. This password is a backup for when Windows Hello isn't available. All zones share this password.");

	public static string FencePasswordMain => T("上了密码锁的分区要输入这个密码才显示里面的图标。所有分区共用这一个密码。",
			"Zones with a password lock show their icons only after you enter this password. All zones share this password.");

	public static string ClearFencePasswordTitle => T("清除分区密码", "Clear zone password");

	public static string ClearFencePasswordMessage(bool hello)
	{
		return hello
				? T("输入当前密码。清除后 Windows Hello 用不了时就没有备用的解锁办法了。",
				"Enter the current password. Once it's cleared, there's no backup way to unlock when Windows Hello isn't available.")
				: T("输入当前密码。清除后所有分区的密码锁一起取消。", "Enter the current password. Clearing it removes the password lock from all zones.");
	}

	public static string CannotLockTitle => T("没法上锁", "Can't lock");

	public static string CannotLockNoHello(string reason)
	{
		return T($"解锁方式选的是 Windows Hello，但{reason}，也没有设备用密码，上了锁就打不开了。\n\n可以在 Windows 设置里设置 Windows Hello，或者在{ProductName}设置的「隐私模式」页改用密码解锁、设一个备用密码。",
				$"Zones are set to unlock with Windows Hello, but {LowerFirst(reason)}, and there's no backup password, so a locked zone couldn't be opened.\n\n"
				+ $"Set up Windows Hello in Windows Settings, or on the Privacy mode page in {ProductName} settings, switch to a password or set a backup password.");
	}

	public static string HelloFallbackToPassword(string reason) => T($"Windows Hello 现在用不了（{reason}），请输入备用密码。",
			$"Windows Hello isn't available right now ({LowerFirst(reason)}). Enter the backup password.");

	public static string HelloUnavailableNoPassword(string reason)
	{
		return T($"Windows Hello 现在用不了：{reason}。\n\n设置好 Windows Hello 后再试；或者在{ProductName}设置的「隐私模式」页设一个备用密码，用密码解锁。",
				$"Windows Hello isn't available right now: {LowerFirst(reason)}.\n\nTry again after setting up Windows Hello, or set a backup password on the Privacy mode page in "
				+ $"{ProductName} settings to unlock with a password.");
	}

	public static string HelloUnavailableTitle => T("Windows Hello 用不了", "Windows Hello isn't available");

	public static string HelloSetupHint(string reason)
	{
		return T($"{reason}。可以在 Windows 设置 → 账户 → 登录选项里设置 PIN、指纹或人脸。", $"{reason}. You can set up a PIN, fingerprint or face in Windows Settings > Accounts > Sign-in options.");
	}

	public static string HelloVerifyToSwitch => T("验证一次，之后分区密码锁用 Windows Hello 解锁", "Verify once to unlock zones with Windows Hello from now on");

	// Windows Hello 状态（单独成句时首字母大写，嵌进英文句子里时用 LowerFirst）
	public static string HelloAvailable => T("可以使用", "Available");

	public static string HelloDeviceNotPresent => T("这台电脑没有可用的 Windows Hello 设备", "This PC has no Windows Hello device");

	public static string HelloNotConfigured => T("还没有设置 Windows Hello（PIN、指纹或人脸）", "Windows Hello (PIN, fingerprint or face) isn't set up");

	public static string HelloDisabledByPolicy => T("Windows Hello 被组策略禁用了", "Windows Hello is turned off by Group Policy");

	public static string HelloDeviceBusy => T("Windows Hello 设备正忙", "The Windows Hello device is busy");

	public static string HelloVerified => T("验证通过", "Verified");

	public static string HelloRetriesExhausted => T("验证失败次数太多", "Too many failed attempts");

	public static string HelloCanceled => T("取消了验证", "Verification was canceled");

	/// <summary>
	/// 英文嵌进句子中间时把首字母改成小写（Windows 等专有名词开头的不改）；中文原样返回。
	/// </summary>
	static string LowerFirst(string text)
	{
		if (Current == UiLanguage.Chinese || text.Length == 0 || text.StartsWith("Windows", StringComparison.Ordinal))
		{
			return text;
		}
		return char.ToLowerInvariant(text[0]) + text[1..];
	}
}
