using System.Globalization;

namespace MyDesktop.Core;

/// <summary>
/// 设置窗口代码里按状态拼出来的文字：版本、快捷键、密码锁状态、滑块读数、更新状态、致谢、使用说明等。
/// </summary>
internal static partial class L
{
	public static string VersionLabel(string version) => T($"版本 {version}", $"Version {version}");

	// 文件预览
	public static string PreviewAutoCurrent(string name, string status) => T($"当前：{name}（{status}）", $"Current: {name} ({status})");

	public static string PreviewAutoNone => T("未检测到已安装的预览工具", "No preview tool found");

	public static string PreviewToolInstalled => T("已安装", "Installed");

	public static string PreviewToolNotFound => T("未检测到", "Not found");

	public static string PreviewToolRunning => T("运行中", "Running");

	public static string PreviewToolRunningStore => T("运行中（商店版可能受沙盒限制）", "Running (the Store version may be limited by its sandbox)");

	public static string PreviewToolInstalledNotRunning => T("已安装（未运行）", "Installed (not running)");

	public static string PreviewPulse => T("Pulse", "Pulse");

	public static string PreviewPulseReady => T("预览已就绪", "Ready to preview");

	public static string PreviewPulseDisconnected => T("运行中（预览插件未连接）", "Running (preview extension not connected)");

	public static string PreviewPulseSetup => T("首次使用时，请在 Pulse 中导入并启用「格律预览」插件，然后重启 Pulse。预览时请保持 Pulse 运行。",
			"To set up previews, import and enable Partita Preview in Pulse, then restart Pulse. Keep Pulse running to preview files.");

	public static string PickPreviewProgram => T("选择预览程序", "Choose a preview program");

	public static string ExeFilter => T("可执行文件 (*.exe)|*.exe|所有文件 (*.*)|*.*", "Programs (*.exe)|*.exe|All files (*.*)|*.*");

	// 关闭设置窗口时提示重启
	public static string RestartAppTitle => T($"重启{ProductName}软件", $"Restart {ProductName}");

	public static string RestartAppMessage(IEnumerable<string> reasons)
	{
		var list = string.Join("\n", reasons.Select(r => $"· {r}"));
		return T($"这次改的设置已经生效，但下面这些要重启{ProductName}软件才能完全清掉：\n\n{list}\n\n只是关掉再打开{ProductName}，几秒钟就好，不会重启电脑。现在重启{ProductName}吗？",
				$"Your changes have taken effect, but these are fully cleared only after {ProductName} restarts:\n\n{list}\n\n"
				+ $"This only closes and reopens {ProductName}, which takes a few seconds; your PC won't restart. Restart {ProductName} now?");
	}

	public static string RestartAppNow => T($"现在重启{ProductName}", $"Restart {ProductName} now");

	// 快捷键
	public static string HotkeyNotSet => T("未设置", "Not set");

	public static string HotkeyPress => T("请按下组合键", "Press a key combination");

	public static string HotkeyInUse(string hotkey) => T($"{hotkey} 已被其他程序占用，请换一个组合键", $"{hotkey} is used by another app. Choose a different combination.");

	// 分区密码锁
	public static string FenceLockPasswordButton(bool hasPassword, bool hello)
	{
		return hasPassword
				? hello ? T("修改备用密码", "Change backup password") : T("修改密码", "Change password")
				: hello ? T("设置备用密码", "Set backup password") : T("设置密码", "Set password");
	}

	public static string FenceLockStatus(bool hello, bool hasPassword, int locked)
	{
		var zhLocked = locked == 0 ? "还没有分区上锁" : $"{locked} 个分区上了密码锁";
		var enLocked = locked == 0 ? "no zones are locked yet" : locked == 1 ? "1 zone is locked" : $"{locked} zones are locked";
		if (hello)
		{
			return T($"用 Windows Hello 解锁，{(hasPassword ? "设了备用密码" : "没设备用密码")}，{zhLocked}",
					$"Unlocks with Windows Hello, {(hasPassword ? "backup password set" : "no backup password")}, {enLocked}");
		}
		return hasPassword ? T($"已设密码，{zhLocked}", $"Password set, {enLocked}") : T("还没设密码", "No password set yet");
	}

	public static string HelloCheckFailed(string error) => T($"检查 Windows Hello 时出错：{error}", $"Couldn't check Windows Hello: {error}");

	public static string HelloUnavailableUseBackup(string reason)
	{
		return T($"Windows Hello 现在用不了：{reason}，解锁时会改用备用密码", $"Windows Hello isn't available right now: {LowerFirst(reason)}. The backup password will be used to unlock.");
	}

	public static string HelloUnavailableNoBackup(string reason)
	{
		return T($"Windows Hello 现在用不了：{reason}，又没设备用密码，上了锁的分区暂时打不开",
				$"Windows Hello isn't available right now: {LowerFirst(reason)}, and there's no backup password, so locked zones can't be opened for now.");
	}

	public static string HelloNotSelectable(string reason) => T($"Windows Hello 不可选：{reason}", $"Windows Hello can't be selected: {LowerFirst(reason)}");

	public static string RelockImmediately => T("离开就锁", "Immediately");

	public static string Minutes(double minutes) => T($"{minutes:0} 分钟", minutes == 1 ? "1 minute" : $"{minutes:0} minutes");

	public static string Seconds(double seconds) => T($"{seconds:0.#} 秒", seconds == 1 ? "1 second" : $"{seconds:0.#} seconds");

	public static string Milliseconds(double ms) => T($"{ms:0} 毫秒", $"{ms:0} ms");

	public static string LockMethodTitle => T("解锁方式", "Unlock method");

	public static string LockMethodChangeFailed(string error) => T($"更换时出错：{error}", $"Couldn't change it: {error}");

	// 外观
	public static string RadiusSquare => T("直角", "Square");

	public static string RadiusSmall => T("小圆角", "Slightly rounded");

	public static string RadiusRound => T("圆角", "Rounded");

	public static string GlassRefraction => T("折射强度", "Refraction");
	public static string GlassSoftness => T("柔化程度", "Softness");
	public static string GlassDispersion => T("边缘色散", "Dispersion");
	public static string GlassShine => T("反光强度", "Highlights");
	public static string GlassPointer => T("高光跟随鼠标", "Highlights follow the pointer");
	public static string GlassSettings => T("液态玻璃", "Liquid glass");
	public static string GlassHint => T("折射强度设为负值可反转弯曲方向。仅影响使用液态玻璃的分区。", "Negative refraction reverses the bend. Only affects liquid glass zones.");

	public static string BackgroundEffectHint(Models.BackgroundEffect effect)
	{
		return effect switch
		{
			Models.BackgroundEffect.Translucent => T("只有背景颜色，后面的壁纸原样透出来", "Only the background color; the wallpaper behind shows through as is"),
			Models.BackgroundEffect.Blur => T("分区后面的壁纸模糊后透出来，不透明度越低越通透；用动态壁纸或视频壁纸时自动改为半透明",
					"The wallpaper behind the zone shows through blurred; lower opacity makes it clearer. Switches to translucent automatically with animated or video "
					+ "wallpapers."),
			Models.BackgroundEffect.LiquidGlass => T("默认折射静态壁纸。实时取景请在液态玻璃设置中单独开启。关闭硬件加速或渲染不可用时回到毛玻璃。",
					"Uses static wallpaper by default. Enable live capture in the glass editor. Falls back to frosted glass without GPU rendering."),
			Models.BackgroundEffect.Acrylic => T("由系统实时模糊，动态壁纸、视频壁纸也能透出来；用的是系统未公开的功能，可能有显示问题，以后的 Windows 版本也可能失效；"
					+ "圆角只有直角、小圆角、圆角三档。系统关掉透明效果或开着节电模式时没有模糊",
					"Windows blurs what's behind in real time, including animated and video wallpapers. It relies on an undocumented Windows feature, so it may have display "
					+ "issues "
					+ "or stop working in future versions of Windows. Only three corner options are available. There's no blur when transparency effects are off or energy saver "
					+ "is on."),
		};
	}

	public static string SystemDefaultFont => T("系统默认", "System default");

	public static string SnapGapTouching => T("紧贴", "Touching");

	public static string Immediately => T("立即", "Immediately");

	public static string ResetAppearanceTitle => T("重置外观", "Reset appearance");

	public static string ResetAppearanceConfirm => T("所有分区单独设置的颜色、不透明度、背景效果、边框、图标大小和图标名称都将清除，改用默认外观。",
			"Each zone's own color, opacity, background effect, border, icon size and icon name settings will be cleared, and all zones will use the default appearance.");

	public static string ResetAllConfirm => T("常规、桌面、分区、外观、隐私模式、角标各页的选项和整理规则都将恢复成默认值，自己加的整理规则会被删除。\n\n已经建好的分区、分区里的图标和各分区单独设置的外观都不受影响。\n\n恢复前会自动备份一份，可以在「备份」页的备份列表里找回。",
			"The options on the General, Desktop, Zones, Appearance, Privacy mode and Overlays pages and the rules will be reset to their defaults, and rules you added will be "
			+ "deleted.\n\n"
			+ "Existing zones, their icons and each zone's own appearance aren't affected.\n\nA backup is made first, and you can find it in the list on the Backup page.");

	public static string ResetAllButtonShort => T("全部恢复", "Reset all");

	// 整理规则
	public static string NewRuleName => T("新规则", "New rule");

	public static string AllCategoriesHaveRules => T("分类表里的每个类别都已经有规则了。", "Every category in the list already has a rule.");

	public static string EditCategoriesTitle => T("编辑分类表", "Edit category list");

	public static string EditCategoriesFailed(string error) => T($"打不开分类表：{error}", $"Couldn't open the category list: {error}");

	public static string ResetRulesConfirm => T("当前规则将被替换为默认规则，确定吗？", "Your current rules will be replaced with the default rules. Continue?");

	public static string CategoryMissingHint => T("分类表里没有这个类别", "This category isn't in the category list");

	// 备份
	public static string ExportSettingsTitle => T("导出当前配置", "Export settings");

	public static string ExportFileName(DateTime date) => T($"{ProductName}配置 {date:yyyy-MM-dd}.json", $"{ProductName} settings {date:yyyy-MM-dd}.json");

	public static string SettingsFileFilter => T($"{ProductName}配置 (*.json)|*.json", $"{ProductName} settings (*.json)|*.json");

	public static string ExportFailed(string error) => T($"导出失败：{error}", $"Couldn't export: {error}");

	public static string ImportSettingsTitle => T("从文件恢复配置", "Restore settings from a file");

	// 更新
	public static string UpdateChecking => T("正在检查…", "Checking…");

	public static string UpdateUpToDate(string version) => T($"已是最新版本 {version}", $"You're up to date ({version})");

	public static string UpdateFound(string? version) => T($"发现新版本 {version}", $"New version available: {version}");

	public static string UpdateDownloading(string? version) => T($"正在下载 {version}", $"Downloading {version}");

	public static string UpdateVerifying => T("正在核对安装包…", "Verifying the installer…");

	public static string UpdateStartingInstaller => T("正在启动安装程序…", "Starting the installer…");

	public static string UpdateVersionTitle(string version, string current)
	{
		return T($"{ProductName} {version}（当前版本 {current}）", $"{ProductName} {version} (current version {current})");
	}

	public static string UpdateDownloaded => T("下载完成", "Download complete");

	public static string UpdateNeverChecked => T("尚未检查", "Not checked yet");

	/// <summary>
	/// 上次检查更新的时间：今天、昨天只写时刻，更早的写日期；英文固定用 en-US 的月份名，不跟系统区域。
	/// </summary>
	public static string UpdateLastChecked(DateTime last)
	{
		int days = (DateTime.Today - last.Date).Days;
		bool thisYear = last.Year == DateTime.Today.Year;
		var zhDay = days switch
		{
			0 => "今天",
			1 => "昨天",
			_ => thisYear ? $"{last.Month} 月 {last.Day} 日" : $"{last.Year} 年 {last.Month} 月 {last.Day} 日",
		};
		var us = CultureInfo.GetCultureInfo("en-US");
		var en = days switch
		{
			0 => $"Today, {last:HH:mm}",
			1 => $"Yesterday, {last:HH:mm}",
			_ => thisYear ? last.ToString("MMM d, HH:mm", us) : last.ToString("MMM d, yyyy, HH:mm", us),
		};
		return T($"上次检查：{zhDay} {last:HH:mm}", $"Last checked: {en}");
	}

	public static string UpdateCheckFailed(string error) => T($"无法获取最新版本信息：{error}", $"Couldn't get the latest version info: {error}");

	public static string GitHubRateLimited(string detail) => T($"GitHub 接口被限流（{detail}）", $"GitHub's API rate limit was reached ({detail})");

	public static string RateLimitResetsAt(DateTime time) => T($"，额度在 {time:HH:mm} 恢复", $", resets at {time:HH:mm}");

	public static string UpdateNotificationTitle(string version) => T($"{ProductName} {version} 已发布", $"{ProductName} {version} is available");

	public static string UpdateNotificationBody(string current) => T($"当前版本 {current}，点击查看更新内容并更新。", $"You have version {current}. Click for details and to update.");

	public static string UpdateFailedTitle => T($"{ProductName}更新失败", $"{ProductName} update failed");

	public static string UpdateFailedBody(string reason) => T($"{reason}\n点击查看详情。", $"{reason}\nClick for details.");

	public static string UpdateSkipped(string tag) => T($"已跳过 {tag}", $"Skipped {tag}");

	public static string UpdateDownloadCanceled => T("已取消下载", "Download canceled");

	public static string UpdateDownloadFailed(string error) => T($"下载安装包失败：{error}", $"Couldn't download the installer: {error}");

	public static string UpdateSignatureFailed => T("安装包未通过完整性或签名校验，请重试。", "The installer failed the integrity or signature check. Please try again.");

	public static string UpdateConfirmInstaller => T("正在启动安装程序，请在系统弹出的确认里点「是」", "Starting the installer. Click Yes when Windows asks for permission.");

	public static string UpdateInstallerStarted => T($"安装程序已启动，{ProductName}即将退出，装完会自动重新启动",
			$"The installer has started. {ProductName} will close now and start again after the update.");

	public static string UpdateInstallCanceled => T("已取消安装，可以再点「立即更新」", "Installation canceled. You can click Update now again.");

	public static string UpdateInstallerFailed(string error) => T($"无法启动安装程序：{error}", $"Couldn't start the installer: {error}");

	/// <summary>
	/// 英文界面「关于」页的按钮：发行说明只有中文，点了打开这一版的发行版页面（中文界面不显示这个按钮）。
	/// </summary>
	public static string ReleaseNotesChinese => T("在发行版页面查看更新内容", "Release notes (Chinese)");

	/// <summary>
	/// 「关于」页版本号下面的官网链接。
	/// </summary>
	public static string WebsiteLink => T("官网", "Website");

	// 致谢
	public static string ThanksLink(int count) => T($"感谢 {count} 位用户的帮助 →", count == 1 ? "Thanks to 1 user for their help →" : $"Thanks to {count} users for their help →");

	public static string ThanksLoadFailed(string error) => T($"致谢名单读取失败：{error}", $"Couldn't load the credits: {error}");

	public static string ThanksLoadFailedLink => T("致谢名单读取失败 →", "Couldn't load the credits →");

	/// <summary>
	/// 「使用说明」页的各组说明。
	/// </summary>
	public static (string Title, string[] Items)[] HelpSections()
	{
		return
		[
			(T("收纳图标", "Storing icons"),
			[
				T("把桌面上的图标拖进分区即可收纳，从分区拖回桌面即可还原；文件始终留在桌面文件夹里，退出后桌面保持原样",
						"Drag desktop icons into a zone to store them, and drag them back to the desktop to restore them. Files always stay in your Desktop folder, and the "
						+ "desktop is unchanged when you exit."),
				T("拖入时按住 Ctrl 为复制，按住 Alt 为创建快捷方式", "Hold Ctrl while dragging in to copy, or Alt to create a shortcut"),
				T("在分区内拖动图标可以自由调整顺序", "Drag icons within a zone to rearrange them"),
			]),
			(T("新建分区", "Creating zones"),
			[
				T("用左键在桌面空白处拖出选框，松开后在选框旁点「创建分区」或「创建映射分区」",
						"Drag with the left button on empty desktop space, then click \"Create zone\" or \"Create folder zone\" next to the box"),
				T("框住图标时只是选中它们；按住 Alt 框选，新建的分区会把框住的图标一起收进去", "A box around icons just selects them; hold Alt while drawing to create a zone that holds them"),
			]),
			(T("调整分区", "Arranging zones"),
			[
				T("拖动标题栏移动分区、拖动边缘调整大小（会按整行整列吸附），双击标题栏卷起/展开",
						"Drag the title bar to move a zone and drag its edges to resize it (snapping to whole rows and columns). Double-click the title bar to roll it up or "
						+ "expand it."),
				T("把一个分区拖到另一个分区的标题栏上松手，就合并成标签页；按住 Shift 拖动标签可以调整顺序，拖出标题栏就拆成独立分区",
						"Drop a zone onto another zone's title bar to combine them as tabs. Hold Shift and drag a tab to reorder it; drag it off the title bar to make it a "
						+ "separate zone."),
				T("右键分区空白处或点击标题栏的「⋯」打开分区菜单，可修改颜色、排序、视图等；映射分区的菜单里可以复制文件夹路径",
						"Right-click empty space in a zone or click \"⋯\" on the title bar to open the zone menu, where you can change the color, sorting, view and more. A "
						+ "folder zone's menu can copy the folder path."),
			]),
			(T("文件操作", "Working with files"),
			[
				T("右键文件弹出系统右键菜单", "Right-click a file for the Windows context menu"),
				T("想突出重要的文件，右键选「高亮」给它铺上一种颜色，分区和桌面上的图标都可以",
						"To make an important file stand out, right-click it and choose \"Highlight\" to give it a color. Works for icons in zones and on the desktop."),
				T("F2 重命名，Delete 删除到回收站", "F2 renames, Delete moves to the Recycle Bin"),
				T("想单击就打开图标，分区里的在「分区」页、桌面上的在「桌面」页分别打开「单击打开」",
						"To open icons with a single click, turn on single-click opening on the Zones page for icons in zones and on the Desktop page for desktop icons"),
			]),
			(T("桌面与搜索", "Desktop and search"),
			[
				T("双击桌面空白处可以一键隐藏/显示图标和分区；隐藏哪些可以在「桌面」页、托盘菜单或桌面右键菜单里选",
						"Double-click empty desktop space to hide or show icons and zones. Choose what to hide on the Desktop page, in the tray menu or in the desktop context "
						+ "menu."),
				T("按速览快捷键（默认 Ctrl+Alt+Space，可在「常规」里修改），分区和桌面图标浮到当前窗口上面，同时弹出搜索框（也可以在「常规」里关掉）：输入名称、全拼或首字母找到图标，回车打开；按 Esc 或点空白处退出",
						"Press the Peek shortcut (Ctrl+Alt+Space by default; change it on the General page) to bring zones and desktop icons above the current window with a "
						+ "search box (you can turn it off on the General page). "
						+ "Type a name to find an icon and press Enter to open it; press Esc or click an empty area to exit."),
				T($"桌面空白处的右键菜单里有{ProductName}子菜单", $"Right-clicking empty desktop space shows a {ProductName} submenu"),
			]),
		];
	}
}
