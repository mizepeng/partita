using System.Windows;
using System.Windows.Media;
using System.Windows.Media.Effects;
using System.Windows.Media.Media3D;

namespace MyDesktop.Views;

/// <summary>
/// 仅处理选中背景的光晕。采样坐标以分区中心为原点，按冰晶尺度归一化，减少像素着色器的重复运算。
/// </summary>
internal sealed class GlassSelectionEffect : ShaderEffect
{
	static readonly PixelShader Shader = new() { UriSource = new Uri("pack://application:,,,/MyDesktop;component/Assets/Shaders/GlassSelection.ps") };

	static readonly DependencyProperty InputProperty = RegisterPixelShaderSamplerProperty("Input", typeof(GlassSelectionEffect), 0);
	static readonly DependencyProperty BoundsProperty = DependencyProperty.Register("Bounds", typeof(Point4D), typeof(GlassSelectionEffect),
			new UIPropertyMetadata(new Point4D(), PixelShaderConstantCallback(0)));
	static readonly DependencyProperty LampProperty = DependencyProperty.Register("Lamp", typeof(Point4D), typeof(GlassSelectionEffect),
			new UIPropertyMetadata(new Point4D(), PixelShaderConstantCallback(1)));
	double _cellSize;

	public GlassSelectionEffect()
	{
		PixelShader = Shader;
		UpdateShaderValue(InputProperty);
		UpdateShaderValue(BoundsProperty);
		UpdateShaderValue(LampProperty);
	}

	public void SetLight(Point center, double diameter, double intensity, double cellSize)
	{
		_cellSize = cellSize;
		SetValue(LampProperty, new Point4D(center.X / cellSize, center.Y / cellSize, 1.8 * cellSize / diameter, intensity));
	}

	public void Position(Point origin, Size size)
	{
		var bounds = new Point4D(origin.X / _cellSize, origin.Y / _cellSize, size.Width / _cellSize, size.Height / _cellSize);
		if ((Point4D)GetValue(BoundsProperty) != bounds)
		{
			SetValue(BoundsProperty, bounds);
		}
	}
}
