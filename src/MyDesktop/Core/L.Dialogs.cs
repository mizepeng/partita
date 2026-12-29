namespace MyDesktop.Core;

/// <summary>
/// 图标操作和几个子对话框（不透明度、密码、智能分区）的文字。
/// </summary>
internal static partial class L
{
	// 图标操作
	public static string DiskIcon => T("磁盘", "Drive");

	public static string DiskChanged => T("磁盘未就绪或已更换。请刷新桌面后重新选择。", "The drive is unavailable or has changed. Refresh the desktop and select it again.");

	public static string DiskActionUnavailable => T("桌面磁盘图标不支持此操作。其他项目未改动，请单独选择后再试。",
			"The selection includes a desktop drive icon that doesn't support this action. Select the other items separately. No items were changed.");

	public static string OpenFailedTitle => T("打开失败", "Couldn't open");

	public static string OpenFailed(string name, string error) => T($"无法打开「{name}」：\n{error}", $"Couldn't open \"{name}\":\n{error}");

	public static string DeleteMixedTitle => T("删除多个项目", "Delete multiple items");

	public static string DeleteMixedConfirm(int files, int shellItems, bool permanent)
	{
		int total = files + shellItems;
		var zh = $"确定删除这 {total} 项吗？\n\n"
				+ $"• {files} 个文件或文件夹将{(permanent ? "被永久删除，无法从回收站恢复" : "被移入回收站")}。\n"
				+ $"• {shellItems} 个系统图标仅从桌面移除，系统功能不受影响。";
		var en = $"Delete these {total} items?\n\n"
				+ $"• {(files == 1 ? "1 file or folder" : $"{files} files or folders")} will be "
				+ $"{(permanent ? "permanently deleted and can't be restored from the Recycle Bin" : "moved to the Recycle Bin")}.\n"
				+ $"• {(shellItems == 1 ? "1 system icon is" : $"{shellItems} system icons are")} only removed from the desktop; Windows features aren't affected.";
		return T(zh, en);
	}

	public static string Delete => T("删除", "Delete");

	public static string RenameTitle => T("重命名", "Rename");

	public static string RenameInvalidChars => T("文件名不能包含下列任何字符：\n\\ / : * ? \" < > |", "A file name can't contain any of the following characters:\n\\ / : * ? \" < > |");

	public static string DropFailedTitle => T("拖放失败", "Couldn't drop");

	/// <summary>
	/// 「创建快捷方式」生成的快捷方式名，同资源管理器的「名称 - 快捷方式」。
	/// </summary>
	public static string ShortcutName(string name) => T($"{name} - 快捷方式", $"{name} - Shortcut");

	// 不透明度对话框
	public static string OpacityDialogTitle => T("分区不透明度", "Zone opacity");

	public static string OpacityDialogHint => T("拖动滑块调整背景的不透明度，分区会实时预览；方向键每次调 1%。",
			"Drag the slider to adjust the background opacity. The zone previews the change as you go; the arrow keys change it by 1%.");

	// 密码对话框
	public static string PasswordCurrent => T("当前密码", "Current password");

	public static string PasswordNew => T("新密码", "New password");

	public static string PasswordConfirm => T("再输一遍新密码", "Confirm new password");

	public static string CapsLockOn => T("大写锁定已打开", "Caps Lock is on");

	public static string PasswordWrong(bool askNew) => askNew ? T("当前密码不对", "The current password is incorrect") : T("密码不对，请重新输入", "Incorrect password. Try again.");

	public static string PasswordEmpty => T("新密码不能为空", "The new password can't be empty");

	public static string PasswordMismatch => T("两次输入的新密码不一样", "The new passwords don't match");

	// 智能分区对话框
	public static string SmartDialogTitle(bool isNew) => isNew ? T("新建智能分区", "New smart zone") : T("修改智能分区", "Edit smart zone");

	public static string SmartDialogWindowTitle => T("智能分区", "Smart zone");

	public static string SmartDialogOk(bool isNew) => isNew ? T("创建", "Create") : Ok;

	/// <summary>
	/// XAML 里的初始标题和按钮文字（新建），打开时按新建或修改由上面两个方法重设。
	/// </summary>
	public static string SmartDialogNewTitle => SmartDialogTitle(true);

	public static string SmartDialogCreate => SmartDialogOk(true);

	public static string SmartDialogHint => T("分区实时显示来源文件夹里符合下面全部条件的项目，只是显示，文件不移动。留空的条件不参与；只看来源文件夹这一层，文件夹按它自己的修改时间判断，设了扩展名或大小时不显示文件夹。",
			"The zone shows the items in the source folder that meet all the conditions below. It only shows them; files aren't moved. Empty conditions are ignored. Only the top "
			+ "level of the source folder is checked; folders are judged by their own modified date and are hidden when an extension or size is set.");

	public static string SmartDialogName => T("分区名称", "Zone name");

	public static string SmartDialogFolder => T("来源文件夹", "Source folder");

	public static string Browse => T("浏览…", "Browse…");

	public static string SmartDialogModified => T("修改时间", "Modified");

	public static string SmartDialogWithinPrefix => T("最近", "Within the last");

	public static string SmartDialogWithinSuffix => T("天以内（留空不限）", "days (leave empty for any)");

	public static string SmartDialogExtensions => T("扩展名", "Extensions");

	public static string SmartDialogExtensionsTip => T("用分号分隔，例如 .zip; .7z；留空不限", "Separate with semicolons, for example .zip; .7z. Leave empty for any.");

	public static string SmartDialogNames => T("名称", "Name");

	public static string SmartDialogNamesTip => T("用分号分隔，带 * 或 ? 的是通配符（如 截图*），不带的是包含；留空不限",
			"Separate with semicolons. Patterns with * or ? are wildcards (such as Screenshot*); others match names that contain them. Leave empty for any.");

	public static string SmartDialogSize => T("大小", "Size");

	public static string SmartDialogLargerThan => T("大于", "Larger than");

	public static string SmartDialogSmallerThan => T("MB，小于", "MB, smaller than");

	public static string SmartDialogSubfolders => T("进入子文件夹后也按这些条件筛选", "Also filter inside subfolders");

	public static string SmartDialogSubfoldersHint => T("关闭时，在分区里双击文件夹进入后显示里面的全部内容", "When off, opening a folder in the zone shows everything inside it");

	public static string SmartDialogPickFolder => T("选择智能分区的来源文件夹", "Choose the source folder for the smart zone");

	public static string SmartDialogNeedName => T("请填写分区名称。", "Enter a zone name.");

	public static string SmartDialogFolderMissing(string folder) => T($"来源文件夹不存在：{folder}", $"The source folder doesn't exist: {folder}");

	public static string SmartDialogNoDesktop => T("桌面上的图标已经由分区和桌面显示，来源文件夹不能选桌面。",
			"Desktop icons are already shown by zones and the desktop, so the source folder can't be the desktop.");

	public static string SmartDialogBadDays => T("修改时间的天数要填正整数，不限就留空。", "Enter a whole number of days for the modified date, or leave it empty for any.");

	public static string SmartDialogBadSize => T("大小要填不小于 0 的数字（单位 MB），不限就留空。", "Enter a size of 0 or more (in MB), or leave it empty for any.");

	public static string SmartDialogBadRange => T("「大于」要比「小于」的值小，否则没有文件符合。", "\"Larger than\" must be less than \"smaller than\", or no files will match.");
}
