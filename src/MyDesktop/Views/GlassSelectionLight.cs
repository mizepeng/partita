using System.Windows;
using System.Windows.Controls;
using System.Windows.Media;

namespace MyDesktop.Views;

/// <summary>
/// 选中光晕直接跟随各自的项目容器。悬停光源移到别的图标后，已选项目仍保留各自的颜色。
/// </summary>
internal sealed class GlassSelectionLight : FrameworkElement
{
	public static readonly DependencyProperty IconProperty = DependencyProperty.Register(nameof(Icon), typeof(ImageSource), typeof(GlassSelectionLight),
			new FrameworkPropertyMetadata(null, FrameworkPropertyMetadataOptions.AffectsRender));
	public static readonly DependencyProperty StrengthProperty = DependencyProperty.Register(nameof(Strength), typeof(double), typeof(GlassSelectionLight),
			new FrameworkPropertyMetadata(0.0, FrameworkPropertyMetadataOptions.AffectsRender));

	public ImageSource? Icon
	{
		get => (ImageSource?)GetValue(IconProperty);
		set => SetValue(IconProperty, value);
	}

	public double Strength
	{
		get => (double)GetValue(StrengthProperty);
		set => SetValue(StrengthProperty, value);
	}

	protected override void OnRender(DrawingContext dc)
	{
		if (Strength <= 0 || Icon == null || TemplatedParent is not ListBoxItem item || Privacy.GetIconsHidden(this)
				|| FenceWindow.VisibleIcon(item) is not { } image || Privacy.GetIconsHidden(image) || image.ActualWidth <= 0)
		{
			return;
		}
		var center = image.TranslatePoint(new Point(image.ActualWidth / 2, image.ActualHeight / 2), this);
		double radius = Math.Max(24, image.ActualWidth) * 1.15;
		var color = FenceWindow.IconTintFor(Icon);
		int peak = Math.Max(color.R, Math.Max(color.G, color.B));
		if (peak < 26)
		{
			color = Color.FromRgb(194, 204, 224);
		}
		else
		{
			color = Color.FromRgb((byte)(255 * color.R / peak), (byte)(255 * color.G / peak), (byte)(255 * color.B / peak));
		}
		var light = new RadialGradientBrush
		{
			MappingMode = BrushMappingMode.Absolute, Center = center, GradientOrigin = center, RadiusX = radius, RadiusY = radius,
		};
		foreach (var (at, amount) in new[] { (0.0, 0.45), (0.44, 1.0), (0.7, 0.52), (1.0, 0.0) })
		{
			color.A = (byte)(Math.Clamp(Strength, 0, 1) * amount * 255);
			light.GradientStops.Add(new GradientStop(color, at));
		}
		light.Freeze();
		dc.DrawRoundedRectangle(light, null, new Rect(RenderSize), 10, 10);
	}
}
