using System.Windows;

namespace MyDesktop.Models;

/// <summary>
/// 分区覆盖按项生效。大小用 DIP，间距是原有留白的百分比，为空的项始终跟随全局。
/// </summary>
internal readonly record struct IconLayoutOptions(int? Size, int? Horizontal, int? Vertical)
{
	public IconLayout Resolve(IconLayout defaults) => new(
			Math.Clamp(Size ?? defaults.Size, IconLayout.MinSize, IconLayout.MaxSize),
			Math.Clamp(Horizontal ?? defaults.Horizontal, 0, IconLayout.MaxHorizontal),
			Math.Clamp(Vertical ?? defaults.Vertical, 0, IconLayout.MaxVertical));
}

internal readonly record struct IconLayout(int Size, int Horizontal, int Vertical)
{
	public const int MinSize = 24;
	public const int MaxSize = 96;
	public const int MaxHorizontal = 200;
	public const int MaxVertical = 300;

	public static readonly IconLayout Default = new(IconSizeMode.Medium.ToDip(), 100, 100);
	public IconLayoutOptions Options => new(Size, Horizontal, Vertical);

	// 旧版导入时仍能读到最接近的预设，新版优先读精确值。
	public static IconSizeMode NearestPreset(int size) => Enum.GetValues<IconSizeMode>().MinBy(mode => Math.Abs(mode.ToDip() - size));

	/// <summary>
	/// 保留名称的换行空间，字号很大时不超过原来的默认宽度。横向不动容器两侧的边框、内外边距。
	/// 纵向只缩放可选留白，显示名称时图片和名称之间仍有 4 DIP。
	/// </summary>
	public double ContentWidth(bool names, double fontSize)
	{
		double extra = names ? 44 : 16;
		double minWidth = names ? Math.Clamp(Math.Ceiling(fontSize * 3), Size, Size + extra) : Size;
		return Horizontal < 100 ? minWidth + (Size + extra - minWidth) * Horizontal / 100 : Size + extra * Horizontal / 100;
	}

	public Thickness Padding => new(3, 5 * Vertical / 100.0, 3, 4 * Vertical / 100.0);

	public Thickness ImageMargin(bool names) => new(0, 0, 0, names ? 4 : 4 * Vertical / 100.0);
}
