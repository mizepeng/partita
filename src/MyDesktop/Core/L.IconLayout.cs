using MyDesktop.Models;

namespace MyDesktop.Core;

internal static partial class L
{
	public static string AdjustIconLayout => T("调节图标大小和间距…", "Icon size and spacing…");
	public static string CustomIconSize(int dip) => T($"自定义（{dip} DIP）", $"Custom ({dip} DIP)");
	public static string IconLayoutSummary(IconLayout layout) => T($"水平间距 {layout.Horizontal}%　垂直间距 {layout.Vertical}%",
			$"Horizontal {layout.Horizontal}% · Vertical {layout.Vertical}%");
	public static string IconLayoutGlobalTitle => T("默认图标大小和间距", "Default icon size and spacing");
	public static string IconLayoutZoneTitle => T("此分区的图标大小和间距", "Icon size and spacing for this zone");
	public static string IconLayoutGlobalHint => T("拖动滑块，在跟随全局设置的分区中预览。只影响分区的图标视图。",
			"Drag the sliders to preview changes in zones using global settings. Only the icon view is affected.");
	public static string IconLayoutZoneHint => T("拖动滑块可单独调整某一项，勾选「跟随全局」可恢复同步。",
			"Drag a slider to override that setting for this zone. Select “Use global” to follow the global setting.");
	public static string IconSpacingHint => T("100% 为原有间距。调到 0% 仍会保留图标边框和名称所需的空间。",
			"100% is the original spacing. At 0%, there is still room for icon borders and names.");
	public static string IconHorizontalSpacing => T("水平间距", "Horizontal spacing");
	public static string IconVerticalSpacing => T("垂直间距", "Vertical spacing");
	public static string IconSizeValue(int dip) => T($"{dip} DIP", $"{dip} DIP");
	public static string IconSpacingValue(int percent) => T($"{percent}%", $"{percent}%");
}
