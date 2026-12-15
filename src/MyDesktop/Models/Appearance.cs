using System.Windows.Media;
using MyDesktop.Core;

namespace MyDesktop.Models;

/// <summary>
/// 分区外观相关的预设值与换算。
/// </summary>
public static class Appearance
{
	// 预览和分区使用同一叠色，至少保留 1/255，避免分层窗口的空白区域点穿。
	internal static Color Surface(Color tint, double opacity) =>
			Color.FromArgb((byte)Math.Clamp(Math.Round(opacity * 255), 1, 255), tint.R, tint.G, tint.B);

	internal static Color Rim(bool light) => light ? Color.FromArgb(0x30, 0, 0, 0) : Color.FromArgb(0x38, 0xFF, 0xFF, 0xFF);

	// 标题栏在背景不透明度低于 45% 后同步淡出，液态玻璃下减弱暗色叠层。
	internal static Color TitleShade(bool light, double opacity, bool glass)
	{
		var alpha = (byte)Math.Max(1, Math.Round((light ? 0x12 : 0x30) * Math.Min(1, opacity / 0.45)));
		return Color.FromArgb(glass ? (byte)Math.Max(1, alpha / 4) : alpha, 0, 0, 0);
	}

	internal static double Radius(double radius, bool acrylic, double materialRadius) =>
			materialRadius >= 0 ? materialRadius : !acrylic ? radius : radius <= 0 ? 0 : radius <= 4 ? 4 : 8;

	static (string Name, string Hex)[]? _colorPresets;

	/// <summary>
	/// 预设的背景颜色；名称按界面语言，第一次用到时生成（界面语言定下之后）。
	/// </summary>
	public static (string Name, string Hex)[] ColorPresets => _colorPresets ??=
	[
		(L.ColorGraphite, "#1E1E1E"),
		(L.ColorSpaceGray, "#3A3F4B"),
		(L.ColorNavy, "#1E3A8A"),
		(L.ColorSkyBlue, "#2563EB"),
		(L.ColorTeal, "#0F766E"),
		(L.ColorForest, "#166534"),
		(L.ColorTwilight, "#6D28D9"),
		(L.ColorRose, "#BE123C"),
		(L.ColorAmber, "#C2410C"),
		(L.ColorCloud, "#F5F5F5"),
	];

	/// <summary>
	/// 列表视图下的图标尺寸（DIP）。
	/// </summary>
	public const double ListIconDip = 20;

	public static double ToDip(this IconSizeMode size)
	{
		return size switch
		{
			IconSizeMode.Small => 32,
			IconSizeMode.Medium => 48,
			IconSizeMode.Large => 64,
			IconSizeMode.ExtraLarge => 96,
		};
	}

	public static string DisplayName(this OverlayMode mode) => L.OverlayModeName(mode);

	public static string DisplayName(this IconSizeMode size) => L.IconSizeName(size);

	public static string DisplayName(this SortField field) => L.SortFieldName(field);

	public static string DisplayName(this RollEdge edge) => L.RollEdgeName(edge);

	public static string DisplayName(this HideTarget target) => L.HideTargetName(target, L.Current);

	public static string DisplayName(this StartupVisibility visibility) => L.StartupVisibilityName(visibility);

	public static string DisplayName(this BackgroundEffect effect) => L.BackgroundEffectName(effect);

	public static string DisplayName(this PrivacyReveal reveal) => L.PrivacyRevealName(reveal);

	public static string DisplayName(this TabAlignment alignment) => L.TabAlignmentName(alignment);

	/// <summary>
	/// 隐藏这个对象时是否藏起桌面图标、是否藏起分区。
	/// </summary>
	public static (bool Icons, bool Fences) Parts(this HideTarget target)
	{
		return target switch
		{
			HideTarget.All => (true, true),
			HideTarget.Icons => (true, false),
			HideTarget.Fences => (false, true),
		};
	}

	public static Color ParseColor(string? text, Color fallback)
	{
		return TryParseColor(text, out var color) ? color : fallback;
	}

	public static bool TryParseColor(string? text, out Color color)
	{
		color = default;
		if (string.IsNullOrWhiteSpace(text))
		{
			return false;
		}
		try
		{
			color = (Color)ColorConverter.ConvertFromString(text);
			return true;
		}
		catch (Exception)
		{
			return false;
		}
	}

	public static string ToHex(Color color) => $"#{color.R:X2}{color.G:X2}{color.B:X2}";

	/// <summary>
	/// 相对亮度（0~1），用于决定文字用深色还是浅色。
	/// </summary>
	public static double Luminance(Color color) => (0.2126 * color.R + 0.7152 * color.G + 0.0722 * color.B) / 255;
}
