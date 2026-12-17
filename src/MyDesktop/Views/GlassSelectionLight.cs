using System.Windows;
using System.Windows.Controls;
using System.Windows.Media;
using MyDesktop.Models;

namespace MyDesktop.Views;

/// <summary>
/// 选中光晕直接跟随各自的项目容器。悬停光源移到别的图标后，已选项目仍保留各自的颜色。
/// </summary>
internal sealed class GlassSelectionLight : FrameworkElement
{
	public static readonly DependencyProperty IconProperty = DependencyProperty.Register(nameof(Icon), typeof(ImageSource), typeof(GlassSelectionLight),
			new FrameworkPropertyMetadata(null, FrameworkPropertyMetadataOptions.AffectsRender));
	public static readonly DependencyProperty MaterialProperty = DependencyProperty.Register(nameof(Material), typeof(GlassStyle), typeof(GlassSelectionLight),
			new FrameworkPropertyMetadata(null, FrameworkPropertyMetadataOptions.AffectsRender));

	public ImageSource? Icon
	{
		get => (ImageSource?)GetValue(IconProperty);
		set => SetValue(IconProperty, value);
	}

	public GlassStyle? Material
	{
		get => (GlassStyle?)GetValue(MaterialProperty);
		set => SetValue(MaterialProperty, value);
	}

	public double Strength => (Material?.Glow ?? 0) * 0.01;

	FenceWindow? _fence;
	Point _center;
	double _diameter;

	// 窗口或列表被暂时隐藏后，WPF 可能保留旧绘图，重新显示时需要恢复选中光。
	void VisibilityChanged(object sender, DependencyPropertyChangedEventArgs e)
	{
		if (IsVisible)
		{
			IsVisibleChanged -= VisibilityChanged;
			InvalidateVisual();
		}
		else
		{
			StopIce();
		}
	}

	void StopIce()
	{
		if (_fence != null)
		{
			_fence.TrackIceLight(this, false);
			_fence = null;
			Effect = null;
		}
	}

	void ApplyIce(Point center, double diameter)
	{
		if (Material is not { Ice: > 0 } || Window.GetWindow(this) is not FenceWindow fence)
		{
			StopIce();
			return;
		}
		_center = center;
		_diameter = diameter;
		if (_fence == null)
		{
			_fence = fence;
			IsVisibleChanged -= VisibilityChanged;
			IsVisibleChanged += VisibilityChanged;
			_fence.TrackIceLight(this, true);
		}
		Position(fence, true);
	}

	internal void Position(FenceWindow fence, bool refresh)
	{
		if (Material is not { Ice: > 0 } m || TemplatedParent is not ListBoxItem item || !fence.InIceViewport(item))
		{
			if (Effect != null)
			{
				Effect = null;
			}
			return;
		}
		var effect = Effect as GlassSelectionEffect;
		if (effect == null)
		{
			Effect = effect = new GlassSelectionEffect();
			refresh = true;
		}
		if (refresh)
		{
			effect.SetLight(_center, _diameter, m.Ice * 0.01, m.IceScale);
		}
		var offset = TranslatePoint(default, fence);
		effect.Position(new Point(offset.X - fence.ActualWidth / 2, offset.Y - fence.ActualHeight / 2), RenderSize);
	}

	static Color Filter(Color color, GlassStyle m)
	{
		// 与分区着色器相同的色相和双程透射。ScRGB 分量在线性空间计算，保留一部分未经染色的表面反射。
		float Channel(float light, float offset)
		{
			float hue = (m.TintHue / 360f + offset) % 1;
			float pass = Math.Clamp(Math.Abs(hue * 6 - 3) - 1, 0, 1);
			float filter = 1 - (1 - pass) * m.Tint * 0.01f;
			return light * (0.12f + 0.88f * filter * filter);
		}
		return Color.FromScRgb(1, Channel(color.ScR, 0), Channel(color.ScG, 2f / 3), Channel(color.ScB, 1f / 3));
	}

	protected override void OnRender(DrawingContext dc)
	{
		if (Strength <= 0 || Icon == null || TemplatedParent is not ListBoxItem item || Privacy.GetIconsHidden(this)
				|| FenceWindow.VisibleIcon(item) is not { } image || Privacy.GetIconsHidden(image) || image.ActualWidth <= 0)
		{
			StopIce();
			return;
		}
		var center = image.TranslatePoint(new Point(image.ActualWidth / 2, image.ActualHeight / 2), this);
		double diameter = Math.Max(24, image.ActualWidth);
		double radius = diameter * 1.15;
		ApplyIce(center, diameter);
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
		if (Material is { Tint: > 0 } m)
		{
			color = Filter(color, m);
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
