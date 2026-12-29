namespace MyDesktop.Core;

internal static partial class L
{
	public static string ArrangeZones => T("对齐与分布", "Align and distribute zones");
	public static string ZoneAlignLeft => T("左对齐", "Align left");
	public static string ZoneCenterX => T("水平居中", "Center horizontally");
	public static string ZoneAlignRight => T("右对齐", "Align right");
	public static string ZoneAlignTop => T("顶端对齐", "Align top");
	public static string ZoneCenterY => T("垂直居中", "Center vertically");
	public static string ZoneAlignBottom => T("底端对齐", "Align bottom");
	public static string ZoneDistributeX => T("水平等间距分布", "Space evenly horizontally");
	public static string ZoneDistributeY => T("垂直等间距分布", "Space evenly vertically");
	public static string ZoneSelectionChanged => T("选区已改变或仍在移动，请重新框选分区。", "The selection changed or is still moving. Select the zones again.");
	public static string ZoneWorkArea => T("请把所选分区完整放在同一屏幕的工作区内。", "Place all selected zones fully inside the same display’s work area.");
	public static string ZoneLocked => T("这次排列需要移动锁定的分区。请先解锁，或调整选区。", "This would move a locked zone. Unlock it or change the selection.");
	public static string ZoneNoSpace => T("可用空间不足，请拉开分区后重试。", "There isn’t enough room. Move the zones farther apart and try again.");
	public static string ZoneWouldOverlap => T("这样排列会让分区重叠。请先留出空间，或更换排列方向。", "Zones would overlap. Make room or choose another direction.");

	public static string ZoneGuidesLabel => T("吸附时对齐其他分区，并显示辅助线", "Align with other zones and show guides");
	public static string ZoneGuidesHint => T("还会吸到边缘、中心和等间距的位置。蓝线表示对齐，金线表示间距。框选后右键点击分区可批量排列", "Also snaps to edges, centers and equal gaps. Blue shows alignment, gold shows gaps. Right-click a selected zone to arrange the group.");
	public static string ScreenMarginLabel => T("吸附时屏幕边缘留白", "Screen margin when snapping");
	public static string ScreenMarginHint => T("从每块屏幕的工作区边缘算起，调整留白不会移动现有分区", "Measured from each display’s work area. Existing zones stay in place.");
}
