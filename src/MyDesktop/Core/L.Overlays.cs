namespace MyDesktop.Core;

/// <summary>
/// 设置「角标」页的文字。
/// </summary>
internal static partial class L
{
	public static string OverlaysPageHint => T($"图标上叠加的小标记：快捷方式箭头、共享，以及 TortoiseGit、网盘等软件的状态角标。一个图标只显示一个角标。这里的设置只影响 {ProductName} 显示的图标，不改系统设置。",
			"Small marks on top of icons: shortcut arrows, sharing, and status overlays from apps such as TortoiseGit and cloud drives. An icon shows only one overlay. These "
			+ $"settings only affect icons shown by {ProductName}, not Windows settings.");

	public static string OverlayOrderLabel => T("角标顺序", "Overlay order");

	public static string OverlayFollowSystemHint => T("跟随系统：和资源管理器一样，由 Windows 加载的角标处理程序按各自报告的优先级决定；Windows 的角标位置有限，按名称排在后面的处理程序分不到位置就不显示",
			"Follow system: like File Explorer, the overlay handlers loaded by Windows decide by the priority each one reports. Windows has a limited number of overlay slots, so "
			+ "handlers later in name order may not get one and aren't shown.");

	public static string OverlayCustomHint => T($"自定义顺序：由 {ProductName} 自己加载勾选的角标处理程序，按下面列表的顺序取第一个认领的角标",
			$"Custom order: {ProductName} loads the checked overlay handlers itself and uses the first overlay claimed in the order of the list below.");

	public static string ShowShortcutArrowsLabel => T("显示快捷方式小箭头", "Show shortcut arrows");

	public static string ShowShortcutArrowsHint => T("快捷方式图标左下角的箭头", "The arrow at the lower left of shortcut icons");

	public static string OverlayCustomOrderLabel => T("自定义顺序", "Custom order");

	public static string OverlayCustomOrderHint => T($"拖动左边的把手调整顺序，越靠前越优先，图标显示第一个认领它的角标。每项注明它在系统里的加载情况；处理程序自己没有提供角标、无法加载的不能勾选。取消勾选后角标立即不再显示，但已经载入的扩展要重启 {ProductName} "
			+ "软件才会卸载（不用重启电脑）",
			"Drag the handle on the left to reorder; items higher in the list take priority, and an icon shows the first overlay that claims it. Each item shows how it's loaded "
			+ "in Windows; handlers that provide no overlay or can't be loaded can't be checked. Unchecked overlays stop showing right away, but extensions that are already "
			+ $"loaded are unloaded only after {ProductName} restarts (no PC restart needed).");

	public static string SelectAll => T("全选", "Select all");

	public static string OverlayChecking => T("正在检查角标处理程序…", "Checking overlay handlers…");

	public static string SystemOverlays => T("系统角标", "System overlays");

	public static string SystemOverlaysHint => T("Windows 内置的角标，包含下面三项", "Overlays built into Windows, including the three below");

	public static string OverlayStateText(Native.OverlayHandlerState state)
	{
		return state switch
		{
			Native.OverlayHandlerState.Loaded => T("系统已加载，资源管理器里也显示", "Loaded by Windows and shown in File Explorer too"),
			Native.OverlayHandlerState.SlotsFull => T("系统角标位置已满，资源管理器里不显示", "Windows overlay slots are full, so it isn't shown in File Explorer"),
			Native.OverlayHandlerState.NoOverlay => T("处理程序自己没有提供角标（可能在它的设置里关掉了），不能勾选",
					"The handler provides no overlay (it may be turned off in its own settings), so it can't be checked"),
			Native.OverlayHandlerState.Failed => T("无法加载，不能勾选", "Can't be loaded, so it can't be checked"),
		};
	}

	public static string OverlayStateUnknown => T("加载情况未知", "Load status unknown");

	public static string DragToReorder => T("拖动调整顺序", "Drag to reorder");

	public static string OverlayShortcutArrow => T("快捷方式箭头", "Shortcut arrow");

	public static string OverlayShortcutArrowHint => T("快捷方式、目录联接左下角的箭头", "The arrow at the lower left of shortcuts and directory junctions");

	public static string OverlayShare => T("共享", "Sharing");

	public static string OverlayShareHint => T("共享出去的文件夹", "Shared folders");

	public static string OverlayOtherSystem => T("其他系统角标", "Other system overlays");

	public static string OverlayOtherSystemHint => T("Windows 的其他内置角标，没法事先列全", "Other overlays built into Windows; they can't all be listed in advance");

	public static string OverlaySeen => T("遇到过：", "Seen so far:");

	public static string OverlaySeenItem(int overlay, string path) => T($"序号 {overlay}，例如 {path}", $"Index {overlay}, for example {path}");

	public static string SelectNone => T("全不选", "Select none");
}
