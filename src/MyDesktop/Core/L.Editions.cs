namespace MyDesktop.Core;

/// <summary>
/// 经典版和 Rust 版之间更换的文字。
/// </summary>
internal static partial class L
{
	// 设置「关于」页的卡片
	public static string SwitchLabel => T("换成 Rust 版", "Switch to the Rust version");

	public static string SwitchHint => T($"用 Rust 重写的{ProductName}，占用内存更少，功能和现在的经典版保持同步。分区和设置都会保留，也可以先不安装、试用一下",
			$"{ProductName} rewritten in Rust. It uses less memory and keeps the same features as this Classic version. Your zones and settings are kept, and you can try it first "
			+ "without installing.");

	public static string SwitchButton => T("换成 Rust 版…", "Switch…");

	public static string SwitchChecking => T("正在查找 Rust 版…", "Looking for the Rust version…");

	public static string SwitchNotReleased => T("Rust 版还没有正式发布，现在可以先试用预览版", "The Rust version hasn't been released yet. You can try the preview for now.");

	public static string SwitchPaused => T("Rust 版暂停提供：最新的一版有问题，等修好再换。预览版照样可以试用",
			"The Rust version is paused because the latest release has a problem. Please wait for the fix. You can still try the preview.");

	public static string SwitchConsentTitle(string version) => T($"换成 Rust 版 {version}", $"Switch to the Rust version {version}");

	/// <summary>
	/// 换之前的说明，一行一条。
	/// </summary>
	public static string SwitchConsent(string size, string current)
	{
		return T($"Rust 版会装在现在这一版的位置，代替经典版 {current}。同一时间只有一个版本。\n"
				+ $"• 先下载约 {size} MB 的安装包并核对，再备好经典版 {current} 的安装包，换回来时用。\n"
				+ "• 分区、设置和赞助版激活码都接着用。换之前整套备份一份，可以在「设置 → 备份」里恢复。\n"
				+ "• 桌面上的文件不会动。\n"
				+ $"• Windows 会请求管理员权限。随后{ProductName}退出，装完自动打开 Rust 版。\n"
				+ "• 下载、核对、备份没有成功，或者管理员权限点了「否」，都会留在经典版，什么都不变。",
				$"The Rust version is installed in the same place and replaces Classic {current}. Only one version is installed at a time.\n"
				+ $"• Downloads and verifies an installer of about {size} MB, then keeps the Classic {current} installer ready so you can switch back.\n"
				+ "• Your zones, settings and supporter activation code are kept. Everything is backed up first and can be restored under Settings → Backup.\n"
				+ "• The files on your desktop aren't touched.\n"
				+ $"• Windows asks for administrator permission. {ProductName} then closes, and the Rust version opens when setup is done.\n"
				+ "• If the download, verification or backup fails, or you click No when Windows asks for permission, you stay on Classic and nothing changes.");
	}

	public static string SwitchStart => T("下载并更换", "Download and switch");

	public static string SwitchDownloading(string? version) => T($"正在下载 Rust 版 {version}", $"Downloading the Rust version {version}");

	public static string SwitchVerifying => T("正在核对安装包…", "Verifying the installer…");

	public static string SwitchKeepingClassic(string version) => T($"正在备好经典版 {version} 的安装包，换回来时用", $"Getting the Classic {version} installer ready so you can switch back");

	public static string SwitchBackingUp => T("正在备份分区和设置…", "Backing up your zones and settings…");

	public static string SwitchInstalling => T($"安装程序已启动，请在系统弹出的确认里点「是」。{ProductName}随后会退出，装完自动打开 Rust 版",
			$"The installer has started. Click Yes when Windows asks for permission. {ProductName} will close, and the Rust version opens when setup is done.");

	public static string SwitchCanceled => T("已取消，还是经典版，什么都没有变", "Canceled. You're still on Classic and nothing changed.");

	public static string SwitchDeclined => T("没有得到管理员权限，还是经典版，什么都没有变。想换时可以再点一次",
			"Administrator permission wasn't granted. You're still on Classic and nothing changed. Click the button again when you want to switch.");

	public static string SwitchSignatureFailed => T("Rust 版没有通过完整性或签名核对，没有安装，还是经典版。请稍后再试。",
			"The Rust version failed the integrity or signature check and wasn't installed. You're still on Classic. Please try again later.");

	public static string SwitchFailed(string error) => T($"没有换成，还是经典版：{error}", $"Couldn't switch. You're still on Classic: {error}");

	public static string SwitchClassicMissing(string version, string error) => T($"没能备好经典版 {version} 的安装包，换过去以后可能回不来。{error}",
			$"Couldn't get the Classic {version} installer ready, so you might not be able to switch back. {error}");

	/// <summary>
	/// 换之前要先把现在的设置存进 <paramref name="file"/>，存不进去就不换。<paramref name="error"/> 是系统说的原因，为空是只读或者被占着，
	/// 系统只会说「拒绝访问」，所以自己说明白。
	/// </summary>
	public static string SwitchSettingsUnsaved(string file, string? error)
	{
		return error == null
				? T($"设置文件写不进去，可能被设成了只读，或者正被别的程序占着。处理好以后可以再点一次「{SwitchLabel}」。文件：{file}",
						$"The settings file couldn't be saved. It may be read-only or in use by another app. Fix that and try again. File: {file}")
				: T($"设置文件写不进去，处理好以后可以再点一次「{SwitchLabel}」。文件：{file}。原因：{error}",
						$"The settings file couldn't be saved. Fix that and try again. File: {file}. Reason: {error}");
	}

	public static string SwitchBackupFailed(string error) => T($"备份分区和设置失败。{error}", $"Couldn't back up your zones and settings. {error}");

	/// <summary>
	/// 安装程序结束了而本程序还在运行，自动更新和换版本共用。
	/// </summary>
	public static string InstallerExited(int code) => T($"安装没有完成（代码 {code}），还是现在这一版，分区和设置没有变。可以稍后再试。",
			$"Setup didn't finish (code {code}). You're still on the current version, and your zones and settings are unchanged. Please try again later.");

	// 换过来以后第一次启动、安装中途失败的通知
	public static string SwitchedBackTitle(string version) => T($"已换回经典版 {version}", $"You're back on Classic {version}");

	public static string SwitchedBackText => T("分区和设置都接着用。想用换版本之前的设置，点这里恢复。", "Your zones and settings were kept. To go back to the settings from before the switch, click here.");

	public static string InstallFailedTitle => T("安装没有完成", "Setup didn't finish");

	public static string InstallFailedText(string version) => T($"还是原来的经典版 {version}，分区和设置没有变。可以稍后再试。",
			$"You're still on Classic {version}, and your zones and settings are unchanged. Please try again later.");

	// 设置「备份」页
	public static string SectionSwitchBackups => T("换版本前的设置", "Settings from before switching versions");

	public static string SwitchBackupsHint => T("经典版和 Rust 版之间更换时自动备份，只保留最近 5 份。换版本以后设置是接着用的，想回到更换之前的样子时才需要恢复。",
			"Backed up automatically when you switch between Classic and the Rust version. The latest 5 are kept. Your settings carry over when you switch, so restore one only "
			+ "if you want things back the way they were before.");

	public static string SwitchBackupText(Edition from, string fromVersion, Edition to, string toVersion)
	{
		return T($"从{EditionNumber(from, fromVersion)}换到{EditionNumber(to, toVersion)}之前",
				$"Before switching from {EditionNumber(from, fromVersion)} to {EditionNumber(to, toVersion)}");
	}

	static string EditionNumber(Edition edition, string version) => edition switch
	{
		Edition.Classic => T($"经典版 {version} ", $"Classic {version}"),
		Edition.Rust => T($" Rust 版 {version} ", $"Rust {version}"),
	};

	public static string RestoreSwitchBackupTitle => T("恢复换版本前的设置", "Restore settings from before the switch");

	public static string RestoreSwitchBackupConfirm(string time)
	{
		return T($"用 {time} 换版本之前的分区和设置替换现在的，快捷方式分类表也换回那时的，程序会重新启动。版本不会变，还是现在的经典版。\n\n"
				+ "现在的配置会先自动备份一份，恢复错了可以再恢复回来。",
				$"Your current zones and settings will be replaced with the ones from before the switch on {time}. The shortcut category list goes back too, and {ProductName} "
				+ "will restart. You stay on Classic.\n\nYour current settings are backed up first, so you can go back if needed.");
	}

	public static string SwitchBackupDamaged(string name) => T($"备份里的 {name} 被改过或者损坏了", $"{name} in this backup was changed or is damaged");

	/// <summary>
	/// 刚写好的备份读回来对不上。
	/// </summary>
	public static string SwitchBackupMismatch(string name) => T($"写进备份的 {name} 读回来不一样", $"{name} didn't read back correctly from the backup");

	public static string SwitchBackupUnreadable(string error) => T($"没有恢复，现在的设置没有变：{error}", $"Nothing was restored, and your current settings are unchanged: {error}");

	public static string SearchNoSwitchBackup => T("还没有换过版本，换了以后会在这里列出。", "You haven't switched versions yet. Backups appear here after you do.");
}
