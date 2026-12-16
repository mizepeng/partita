using MyDesktop.Models;

namespace MyDesktop.Core;

/// <summary>
/// 各选项（枚举）的显示名和预设颜色名，设置窗口和分区菜单共用。
/// </summary>
internal static partial class L
{
	public static string OverlayModeName(OverlayMode mode)
	{
		return mode switch
		{
			OverlayMode.FollowSystem => T("跟随系统", "Follow system"),
			OverlayMode.Custom => T("自定义顺序", "Custom order"),
		};
	}

	public static string IconSizeName(IconSizeMode size)
	{
		return size switch
		{
			IconSizeMode.Small => T("小图标", "Small icons"),
			IconSizeMode.Medium => T("中等图标", "Medium icons"),
			IconSizeMode.Large => T("大图标", "Large icons"),
			IconSizeMode.ExtraLarge => T("超大图标", "Extra large icons"),
		};
	}

	public static string SortFieldName(SortField field)
	{
		return field switch
		{
			SortField.Name => T("名称", "Name"),
			SortField.Type => T("类型", "Type"),
			SortField.Size => T("大小", "Size"),
			SortField.Modified => T("修改日期", "Date modified"),
			SortField.Custom => T("自定义（拖动调整）", "Custom (drag to arrange)"),
		};
	}

	public static string RollEdgeName(RollEdge edge)
	{
		return edge switch
		{
			RollEdge.Top => T("向上", "Up"),
			RollEdge.Bottom => T("向下", "Down"),
			RollEdge.Left => T("向左", "Left"),
			RollEdge.Right => T("向右", "Right"),
		};
	}

	public static string StartupVisibilityName(StartupVisibility visibility)
	{
		return visibility switch
		{
			StartupVisibility.Show => T("全部显示", "Show all"),
			StartupVisibility.Hide => T("隐藏", "Hide"),
			StartupVisibility.Restore => T("和上次退出时一样", "Same as last time"),
		};
	}

	public static string BackgroundEffectName(BackgroundEffect effect, bool liveWallpaper = false)
	{
		return effect switch
		{
			BackgroundEffect.Translucent => T("半透明", "Translucent"),
			BackgroundEffect.Blur when liveWallpaper => T("毛玻璃（检测到动态壁纸）", "Frosted glass (live wallpaper)"),
			BackgroundEffect.Blur => T("毛玻璃", "Frosted glass"),
			BackgroundEffect.LiquidGlass => T("液态玻璃", "Liquid glass"),
			BackgroundEffect.Acrylic => T("系统亚克力", "System acrylic"),
		};
	}

	public static string PrivacyRevealName(PrivacyReveal reveal)
	{
		return reveal switch
		{
			PrivacyReveal.Hover => T("鼠标指着时露出", "On hover"),
			PrivacyReveal.DesktopActive => T("桌面在前台时露出", "When the desktop is active"),
			PrivacyReveal.Never => T("一直不露出", "Never"),
		};
	}

	public static string TabAlignmentName(TabAlignment alignment)
	{
		return alignment switch
		{
			TabAlignment.Left => T("靠左", "Left"),
			TabAlignment.Right => T("靠右", "Right"),
		};
	}

	// 分区背景的预设颜色
	public static string ColorGraphite => T("石墨黑", "Graphite");

	public static string ColorSpaceGray => T("深空灰", "Space gray");

	public static string ColorNavy => T("海军蓝", "Navy");

	public static string ColorSkyBlue => T("天空蓝", "Sky blue");

	public static string ColorTeal => T("湖水青", "Teal");

	public static string ColorForest => T("森林绿", "Forest green");

	public static string ColorTwilight => T("暮光紫", "Twilight purple");

	public static string ColorRose => T("玫瑰红", "Rose");

	public static string ColorAmber => T("琥珀橙", "Amber");

	public static string ColorCloud => T("云朵白", "Cloud white");
}
