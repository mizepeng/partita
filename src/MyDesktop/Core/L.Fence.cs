namespace MyDesktop.Core;

/// <summary>
/// 分区窗口、标签页、分区菜单、图标和桌面层的文字。
/// </summary>
internal static partial class L
{
	/// <summary>
	/// 列举时的分隔符（「甲、乙」/「A, B」）。
	/// </summary>
	public static string ListSeparator => T("、", ", ");

	public static string FenceWindowTitle => T($"{ProductName}分区", $"{ProductName} zone");

	public static string DesktopLayerTitle => T($"{ProductName}桌面图标", $"{ProductName} desktop icons");

	public static string NewFenceTitle => T("新建分区", "New zone");

	public static string NewFolderName => T("新建文件夹", "New folder");

	public static string TabToolTip(string title)
	{
		return T($"{title}\n按住 Shift 拖动标签可以调整顺序，拖出标题栏就拆成独立分区",
				$"{title}\nHold Shift and drag a tab to reorder it; drag it off the title bar to make it a separate zone");
	}

	public static string LockToolTip(bool lockedAway) => lockedAway ? T("验证后显示内容", "Verify to show contents") : T("立即锁上", "Lock now");

	public static string GridHintRows(int rows) => T($"{rows} 行", rows == 1 ? "1 row" : $"{rows} rows");

	public static string RollToolTip(bool rolledUp) => rolledUp ? T("固定展开", "Keep expanded") : T("卷起", "Roll up");

	/// <summary>
	/// 卷起按钮在 XAML 里的初始提示，之后按状态由 RollToolTip 更新。
	/// </summary>
	public static string RollToolTipDefault => RollToolTip(false);

	public static string BackToolTip => T("返回上一级（Backspace）", "Back (Backspace)");

	public static string FilterPlaceholder => T("筛选（支持拼音、首字母）", "Filter");

	public static string FilterToolTip => T("筛选（Ctrl+F）", "Filter (Ctrl+F)");

	public static string FenceMenuToolTip => T("分区菜单", "Zone menu");

	public static string DropToMergeTabs => T("松手合并为标签页", "Release to combine as tabs");

	public static string ColumnName => T("名称", "Name");

	public static string ColumnModified => T("修改日期", "Date modified");

	public static string ColumnType => T("类型", "Type");

	public static string ColumnSize => T("大小", "Size");

	public static string EmptyNoFilterMatch(string filter) => T($"没有名称匹配「{filter}」的项目", $"No items match \"{filter}\"");

	public static string EmptyDesktopFence => T("把桌面图标拖到这里", "Drag desktop icons here");

	public static string EmptyFolderMissing(string folder) => T($"文件夹不存在\n{folder}", $"Folder not found\n{folder}");

	public static string EmptySmartFence => T("没有符合条件的文件", "No files match the conditions");

	public static string EmptyFolderFence => T("拖放文件到这里", "Drop files here");

	public static string ItemToolTipType(string type) => T($"类型：{type}", $"Type: {type}");

	public static string ItemToolTipSize(string size) => T($"大小：{size}", $"Size: {size}");

	public static string ItemToolTipModified(string modified) => T($"修改日期：{modified}", $"Date modified: {modified}");

	public static string Bytes(long bytes) => T($"{bytes} 字节", bytes == 1 ? "1 byte" : $"{bytes} bytes");

	// 分区菜单
	public static string MenuNew => T("新建", "New");

	public static string MenuNewFenceShort => T("分区", "Zone");

	public static string MenuNewPortalFence => T("文件夹映射分区…", "Folder zone…");

	public static string MenuNewSmartFenceShort => T("智能分区", "Smart zone");

	public static string MenuPaste => T("粘贴\tCtrl+V", "Paste\tCtrl+V");

	public static string MenuNewFolder => T("新建文件夹", "New folder");

	public static string MenuRefresh => T("刷新\tF5", "Refresh\tF5");

	public static string MenuFreeLayout => T("自由摆放（可以留空格）", "Free layout (gaps allowed)");

	public static string MenuAscending => T("递增", "Ascending");

	public static string MenuDescending => T("递减", "Descending");

	public static string MenuCompactLayout => T("去掉空格，重新排紧", "Remove gaps");

	public static string MenuSortBy => T("排序方式", "Sort by");

	public static string MenuList => T("列表", "List");

	public static string MenuDetails => T("详细信息", "Details");

	public static string MenuIconLayoutFollowGlobal => T("图标大小和间距跟随全局", "Use global icon size and spacing");

	public static string MenuView => T("查看", "View");

	public static string MenuCustomColor => T("自定义颜色…", "Custom color…");

	public static string MenuFollowGlobal => T("跟随全局", "Use global setting");

	public static string MenuFollowGlobalState(bool on)
	{
		return on ? T("跟随全局（开启）", "Use global setting (on)") : T("跟随全局（关闭）", "Use global setting (off)");
	}

	public static string MenuFollowGlobalShown(bool shown)
	{
		return shown ? T("跟随全局（显示）", "Use global setting (shown)") : T("跟随全局（隐藏）", "Use global setting (hidden)");
	}

	public static string MenuBackgroundColor => T("背景颜色", "Background color");

	public static string MenuOpacity => T("不透明度", "Opacity");

	public static string MenuAdjustOpacity(double percent) => T($"调整…（当前 {percent:0}%）", $"Adjust… (now {percent:0}%)");

	public static string MenuBackgroundEffect => T("背景效果", "Background effect");

	public static string MenuBorder => T("边框", "Border");

	public static string MenuShow => T("显示", "Show");

	public static string MenuHide => T("不显示", "Hide");

	public static string MenuIconNames => T("图标名称", "Icon names");

	public static string MenuIconSize => T("图标大小", "Icon size");

	public static string MenuApplyToAll => T("应用到所有分区…", "Apply to all zones…");

	public static string MenuAppearance => T("外观", "Appearance");

	public static string MenuRenameFence => T("重命名分区", "Rename zone");

	public static string MenuTabs => T("标签页", "Tabs");

	public static string MenuMoveTabBack(bool vertical) => vertical ? T("上移", "Move up") : T("左移", "Move left");

	public static string MenuMoveTabForward(bool vertical) => vertical ? T("下移", "Move down") : T("右移", "Move right");

	public static string MenuDetachTab => T("拆分为独立分区", "Make separate zone");

	public static string MenuRollUp(bool rolledUp) => rolledUp ? T("展开分区", "Expand zone") : T("卷起分区", "Roll up zone");

	public static string MenuRollAuto => T("自动（按贴着的屏幕边）", "Automatic (nearest screen edge)");

	public static string MenuRollDirection => T("卷起方向", "Roll-up direction");

	public static string MenuAutoHideTitleBar => T("卷起后自动隐藏标题栏", "Hide title bar when rolled up");

	public static string MenuAutoHideTitleBarUnavailable => T("卷起后自动隐藏标题栏（不显示标题栏时不可用）", "Hide title bar when rolled up (needs the title bar shown)");

	public static string MenuOn => T("开启", "On");

	public static string MenuOff => T("关闭", "Off");

	public static string MenuTitleBar => T("标题栏", "Title bar");

	public static string MenuTitleBarHidden => T("隐藏（按住 Alt 拖动分区）", "Hide (hold Alt to drag the zone)");

	public static string MenuRollAndTitleBar => T("卷起与标题栏", "Roll-up and title bar");

	public static string MenuLock => T("锁定", "Lock");

	public static string MenuLockPosition => T("锁定位置和大小", "Lock position and size");

	public static string MenuPasswordLock => T("密码锁（验证后才显示内容）", "Password lock (verify to show contents)");

	public static string MenuFolder => T("文件夹", "Folder");

	public static string MenuOpenInExplorer => T("在资源管理器中打开", "Open in File Explorer");

	public static string MenuCopyFolderPath => T("复制文件夹路径", "Copy folder path");

	public static string MenuEditSmartFilter => T("修改筛选条件…", "Edit conditions…");

	public static string MenuChangePortalFolder => T("更换映射文件夹…", "Change folder…");

	public static string MenuFollowGlobalAll(int customized)
	{
		if (customized == 0)
		{
			return T("全部跟随全局设置", "Use global settings for all");
		}
		return T($"全部跟随全局设置…（单独改过 {customized} 项）", customized == 1 ? "Use global settings for all… (1 changed)" : $"Use global settings for all… ({customized} changed)");
	}

	public static string MenuAppSettings => T($"{ProductName}设置…", $"{ProductName} settings…");

	public static string MenuDeleteFence => T("删除分区…", "Delete zone…");

	// 图标菜单
	public static string MenuMoveOutOfFence => T("移出分区", "Move out of zone");

	public static string MenuMoveToDesktop => T("移回桌面", "Move back to desktop");

	public static string MenuPin(bool allPinned) => allPinned ? T("取消置顶", "Unpin") : T("在分区里置顶", "Pin to top of zone");

	public static string MenuAddRuleFromItems => T("以后把这类文件都放到这里…", "Always put files like these here…");

	// 全部跟随全局设置
	public static string FollowGlobalTitle => T("全部跟随全局设置", "Use global settings");

	public static string FollowGlobalConfirm(string title, IEnumerable<string> names)
	{
		var list = string.Join("\n", names.Select(name => $"• {name}"));
		return T($"「{title}」单独改过这些设置：\n\n{list}\n\n都改回跟随全局设置吗？",
				$"\"{title}\" has its own values for these settings:\n\n{list}\n\nSwitch them all back to the global settings?");
	}

	public static string FollowGlobalButton => T("跟随全局", "Use global");

	// 密码锁
	public static string RemovePasswordLockTitle => T("取消密码锁", "Remove password lock");

	public static string RemovePasswordLockMessage(string title) => T($"验证后取消「{title}」的密码锁。", $"Verify to remove the password lock from \"{title}\".");

	public static string PasswordLockTitle => T("密码锁", "Password lock");

	public static string PasswordLockToggleFailed(string error) => T($"开关密码锁时出错：{error}", $"Couldn't change the password lock: {error}");

	public static string UnlockFenceTitle => T("解锁分区", "Unlock zone");

	public static string UnlockFenceMessage => T("验证后查看分区里的内容。", "Verify to see what's in the zone.");

	public static string VerifyFailed(string error) => T($"验证时出错：{error}", $"Verification failed: {error}");

	public static string NewFolderFailed(string error) => T($"创建失败：{error}", $"Couldn't create the folder: {error}");

	public static string SmartDropHiddenTitle(string folder) => T($"已放入 {folder}", $"Added to {folder}");

	public static string SmartDropHiddenText(IReadOnlyList<string> hidden, string title)
	{
		var names = string.Join(ListSeparator, hidden.Take(3));
		return T($"{names}{(hidden.Count > 3 ? $" 等 {hidden.Count} 项" : string.Empty)} 不符合「{title}」的筛选条件，不在分区里显示。",
				$"{names}{(hidden.Count > 3 ? $" and {hidden.Count - 3} more" : string.Empty)} {(hidden.Count == 1 ? "doesn't" : "don't")} match the conditions of \"{title}\", so "
				+ $"{(hidden.Count == 1 ? "it isn't" : "they aren't")} shown in the zone.");
	}

	// 搜索窗
	public static string SearchTitle => T("搜索桌面图标", "Search desktop icons");

	public static string SearchPlaceholder => T("搜索桌面图标，可以用拼音或首字母", "Search desktop icons");

	public static string SearchNoResult => T("没有找到匹配的图标", "No matching icons");

	public static string SearchFrequent => T("常用", "Frequent");

	public static string SearchAll => T("全部", "All");

	public static string SearchMore(int more)
	{
		return T($"还有 {more} 个图标，输入名称或拼音查找", more == 1 ? "1 more icon. Type a name to find it." : $"{more} more icons. Type a name to find them.");
	}

	public static string SearchSourceFence(string title) => T($"分区：{title}", $"Zone: {title}");

	public static string SearchSourceDesktop => T("桌面", "Desktop");
}
