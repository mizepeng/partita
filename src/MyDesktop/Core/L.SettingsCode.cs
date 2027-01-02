using System.Globalization;

namespace MyDesktop.Core;

/// <summary>
/// 设置窗口代码里按状态拼出来的文字：版本、快捷键、密码锁状态、滑块读数、更新状态、致谢、使用说明等。
/// </summary>
internal static partial class L
{
	public static string VersionLabel(string version) => T($"版本 {version}（经典版）", $"Version {version} (Classic)");

	// 文件预览
	public static string BuiltInPreview => T("格律内置预览", "Partita Preview");

	public static string PreviewIncluded => T("无需安装", "Built in");

	public static string PreviewToolInstalled => T("已安装", "Installed");

	public static string PreviewToolNotFound => T("未检测到", "Not found");

	public static string PreviewToolRunning => T("运行中", "Running");

	public static string PreviewToolRunningStore => T("运行中（商店版可能受沙盒限制）", "Running (the Store version may be limited by its sandbox)");

	public static string PreviewToolInstalledNotRunning => T("已安装（未运行）", "Installed (not running)");

	public static string PreviewPulse => T("Pulse", "Pulse");

	public static string PreviewPulseReady => T("插件已连接", "Extension connected");

	public static string PreviewPulseDisconnected => T("运行中，插件未连接", "Running, extension disconnected");

	public static string PreviewPulseSetup => T("在 Pulse 的「扩展商店」中选择「从文件安装」，导入 Partita.PulsePreview.pulse-ext，启用后重启 Pulse，再点「重新检测」。预览时保持 Pulse 运行。",
			"In the Pulse extension store, install Partita.PulsePreview.pulse-ext from file. Enable it, restart Pulse and click Detect again. Keep Pulse running.");

	public static string PulseInstall => T("安装并启用插件", "Install and enable");
	public static string PulseExport => T("导出插件…", "Export extension…");
	public static string PulseInstallHint => T("格律已附带预览插件。安装并启用后，请启动或重启 Pulse。", "The extension is included. Start or restart Pulse after installation.");
	public static string PulseConsent => T("安装并启用格律自带的本地原生扩展？该扩展将在 Pulse 进程内以你的权限运行，接收选中文件的路径。安装后需要重启 Pulse。",
			"Install and enable the bundled native extension? It runs with your privileges in Pulse and receives selected file paths. Restart Pulse after installation.");
	public static string PulseInstalled => T("插件已安装，等待连接", "Installed, waiting for Pulse");
	public static string PulseOff => T("插件已停用", "Extension disabled");
	public static string PulseDisabled => T("请在 Pulse 扩展商店启用「格律预览」，然后重启 Pulse。", "Enable Partita Preview in Pulse’s extension store and restart Pulse.");
	public static string PulseRestart => T("请重启 Pulse 后重新检测。", "Restart Pulse, then click Detect again.");
	public static string PulseStart => T("请启动 Pulse 后重新检测。", "Start Pulse, then click Detect again.");
	public static string PulseManual => T("无法安全地自动安装。请在 Pulse 中检查现有插件，或导出插件并在扩展商店选择「从文件安装」。",
			"Check the extension in Pulse or export it and choose Install from file in the Pulse extension store.");
	public static string PulseFailed => T("操作未完成。请检查扩展目录、文件是否已存在及 Pulse 的签名策略，再重新检测。",
			"Check the extension folder, existing files and Pulse signature policy, then click Detect again.");
	public static string PulseExported => T("插件已导出。请在 Pulse 扩展商店选择「从文件安装」。", "Exported. Choose Install from file in the Pulse extension store.");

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

	public static string BlurUnavailable => T("检测到动态壁纸，毛玻璃暂不可用。切回静态壁纸后恢复。", "Frosted glass is unavailable while live wallpaper is active.");

	public static string BackgroundEffectHint(Models.BackgroundEffect effect)
	{
		return effect switch
		{
			Models.BackgroundEffect.Translucent => T("只有背景颜色，后面的壁纸原样透出来", "Only the background color; the wallpaper behind shows through as is"),
			Models.BackgroundEffect.Blur => T("分区后面的壁纸模糊后透出来，不透明度越低越通透；用动态壁纸或视频壁纸时自动改为半透明",
					"The wallpaper behind the zone shows through blurred; lower opacity makes it clearer. Switches to translucent automatically with animated or video "
					+ "wallpapers."),
			Models.BackgroundEffect.LiquidGlass => T("默认自动取景，分区和内置预览可折射下方应用。画面仅在本机处理，不保存、不上传。可随时停止。",
					"Zones and previews can refract other apps. Display capture is on by default. Frames stay on this PC and are never saved or uploaded. Stop at any time."),
			Models.BackgroundEffect.Acrylic => T("系统实时模糊背景，支持动态壁纸。圆角有三档。系统关闭透明效果或开启节电时可能不显示模糊。",
					"Windows blurs the background in real time, including live wallpapers. Three corner sizes are available. Energy saver or disabled transparency may remove the blur."),
		};
	}

	public static string SystemDefaultFont => T("系统默认", "System default");

	public static string SnapGapTouching => T("紧贴", "Touching");

	public static string Immediately => T("立即", "Immediately");

	public static string ResetAppearanceTitle => T("重置外观", "Reset appearance");

	public static string ResetAppearanceConfirm => T("所有分区单独设置的颜色、不透明度、背景效果、边框、图标大小、间距和图标名称都将清除，改用默认外观。",
			"Each zone's own color, opacity, background effect, border, icon size, spacing and icon name settings will be cleared. All zones will use the default appearance.");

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

	public static string UpdateInstallerStarted => T($"安装程序已启动，请在系统弹出的确认里点「是」。{ProductName}随后会退出，装完自动重新启动",
			$"The installer has started. Click Yes when Windows asks for permission. {ProductName} will close and start again after the update.");

	public static string UpdateInstallCanceled => T("已取消安装，可以再点「立即更新」", "Installation canceled. You can click Update now again.");

	public static string RustTrialChecking => T("正在查找试用版…", "Looking for the preview…");

	public static string RustTrialConsentTitle(string version) => T($"试用 Rust 版 {version}", $"Try the Rust version {version}");

	/// <summary>
	/// 下载之前的说明，一行一条。
	/// </summary>
	public static string RustTrialConsent(string size)
	{
		return T($"这是用 Rust 重写的{ProductName}，还在预览阶段，可能有没发现的问题。\n"
				+ $"• 下载约 {size} MB，不安装，也不改动现在这一版。\n"
				+ "• 会复制一份现在的分区和设置给它用，试用时改的设置不会带回来。\n"
				+ "• 桌面上的文件是真的：试用时移动、改名、删除文件，和平时一样会生效。\n"
				+ "• 想回来时，右键托盘图标选「结束试用，回到正式版」。它意外退出时会自动回来，重启电脑后用的也是现在这一版。",
				$"This is {ProductName} rewritten in Rust. It's still a preview and may have undiscovered problems.\n"
				+ $"• Downloads about {size} MB. Nothing is installed, and your current version isn't changed.\n"
				+ "• It uses a copy of your current zones and settings. Settings you change in the preview aren't brought back.\n"
				+ "• Your desktop files are real: moving, renaming or deleting them in the preview works as usual.\n"
				+ "• To return, right-click the tray icon and choose \"End preview and return to Partita\". If the preview crashes, you return automatically, "
				+ "and restarting your PC also brings back this version.");
	}

	public static string RustTrialStart => T("下载并试用", "Download and try");

	public static string RustTrialDownloading(string? version) => T($"正在下载试用版 {version}", $"Downloading preview {version}");

	public static string RustTrialVerifying => T("正在核对试用版…", "Verifying the preview…");

	public static string RustTrialStarting => T($"正在打开试用版，{ProductName}会先退出…", $"Opening the preview. {ProductName} will close first…");

	public static string RustTrialCanceled => T("已取消", "Canceled");

	public static string RustTrialNotAvailable => T("现在没有可以试用的版本", "No preview is available right now");

	public static string RustTrialUnsupported => T("试用版在这台电脑上运行不了，没有做任何改动", "The preview can't run on this PC. Nothing was changed.");

	public static string RustTrialSignatureFailed => T("试用版未通过完整性或签名校验，请重试。", "The preview failed the integrity or signature check. Please try again.");

	public static string RustTrialTimeout => T("连接超时", "The connection timed out");

	public static string RustTrialFailed(string error) => T($"没能打开试用版：{error}", $"Couldn't open the preview: {error}");

	public static string RustTrialCrashed => T("试用的 Rust 版意外退出，已回到正式版", "The Rust preview closed unexpectedly. You're back on the regular version.");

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
