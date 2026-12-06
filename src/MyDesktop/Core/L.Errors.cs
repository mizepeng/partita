namespace MyDesktop.Core;

/// <summary>
/// 自家抛出、会显示给用户的异常和备份相关的文字；只进日志的内部异常仍写中文，不在这里。
/// </summary>
internal static partial class L
{
	// 开机自启（商店版的清单启动任务开不了的原因，接在 AutoStartFailed 后面显示）
	public static string StartupTaskDisabledByUser => T($"已在任务管理器的「启动应用」里被关掉，只能在那里重新启用 {ProductName}",
			$"It was turned off under Startup apps in Task Manager; {ProductName} can only be turned back on there");

	public static string StartupTaskDisabledByPolicy => T("被组策略禁止", "It's blocked by Group Policy");

	public static string StartupTaskDisabled => T("系统没有开启启动任务", "Windows didn't turn on the startup task");

	/// <summary>
	/// 开机自启计划任务的说明，在任务计划程序里显示；任务名是标识，不翻译（见 AutoStart.TaskPrefix）。
	/// </summary>
	public static string StartupTaskDescription => T($"登录 Windows 时启动 {ProductName}（等资源管理器的桌面就绪后由它启动主程序）",
			$"Starts {ProductName} when you sign in to Windows (it starts the main program once the File Explorer desktop is ready)");

	public static string RunCommandTooLong => T("开机自启命令超过 Windows Run 项的 260 字符限制，请缩短程序路径或数据目录",
			"The startup command is longer than the 260-character limit of the Windows Run key. Use a shorter program path or data folder.");

	public static string NoTaskScheduler => T("系统中没有任务计划程序", "Task Scheduler isn't available on this PC");

	public static string TaskSchedulerUnavailable => T("无法连接任务计划程序", "Couldn't connect to Task Scheduler");

	public static string DesktopNotReadyRetry => T("资源管理器的桌面尚未就绪，请稍后重试", "The File Explorer desktop isn't ready yet. Try again in a moment.");

	// 配置文件
	public static string SettingsFileEmpty(string file) => T($"配置文件内容为空：{file}", $"The settings file is empty: {file}");

	public static string NotSettingsFile => T($"这不是 {ProductName} 的配置文件", $"This isn't a {ProductName} settings file");

	public static string NotSettingsFileOrDamaged => T($"这不是 {ProductName} 的配置文件，或者文件已损坏", $"This isn't a {ProductName} settings file, or the file is damaged");

	/// <summary>
	/// 文件夹名替换掉非法字符后什么都不剩时用的名字。
	/// </summary>
	public static string FallbackFolderName => T("分区", "Zone");

	// 备份
	public static string BackupReasonText(Services.BackupReason reason)
	{
		return reason switch
		{
			Services.BackupReason.Manual => T("手动备份", "Manual backup"),
			Services.BackupReason.Organize => T("一键整理前自动备份", "Automatic backup before tidying up"),
			Services.BackupReason.DeleteFence => T("删除分区前自动备份", "Automatic backup before deleting a zone"),
			Services.BackupReason.Restore => T("恢复配置前自动备份", "Automatic backup before restoring settings"),
			Services.BackupReason.ApplyAppearance => T("外观应用到所有分区前自动备份", "Automatic backup before applying an appearance to all zones"),
			Services.BackupReason.ResetAll => T("恢复全部默认设置前自动备份", "Automatic backup before resetting all settings"),
		};
	}

	public static string BackupTitle => T("备份配置", "Back up settings");

	public static string BackupFailed(string error, string folder)
	{
		return T($"备份当前配置失败：{error}\n\n请检查数据目录 {folder} 是否可写。", $"Couldn't back up your settings: {error}\n\nCheck that the data folder {folder} can be written to.");
	}

	public static string AutoBackupFailedContinue(string error)
	{
		return T($"自动备份当前配置失败：{error}\n\n继续的话，这次操作之前没有备份可以恢复。",
				$"Couldn't back up your settings automatically: {error}\n\nIf you continue, there won't be a backup from before this change to restore.");
	}

	public static string ContinueWithoutBackup => T("不备份，继续", "Continue without backup");

	public static string AutoBackupFailedStopped(string error, string folder)
	{
		return T($"自动备份当前配置失败，为了安全这次没有继续：{error}\n\n可以检查数据目录 {folder} 是否可写，或先在设置 →「备份」里用「导出当前配置」另存一份。",
				$"Couldn't back up your settings automatically, so nothing was changed, to be safe: {error}\n\n"
				+ $"Check that the data folder {folder} can be written to, or first save a copy with \"Export settings\" on the Backup page in settings.");
	}
}
