using System.Windows;
using System.Windows.Media;
using System.Windows.Media.Imaging;

namespace MyDesktop.Views;

/// <summary>
/// 赞助版卡片的卡面：深蓝紫渐变、两处径向光、香槟金细边和卡片外的投影。深色、浅色系统下都是这张深色卡，只有投影不同。
/// 投影按高斯模糊的公式直接算成位图，不用 BlurEffect：动效播放时整张卡逐帧重画，效果会跟着反复重算。大小或深浅色变了才重画。
/// 高对比度主题下只画系统的窗口底色和边框。
/// </summary>
internal sealed class SponsorCardFace : FrameworkElement
{
	public const double Radius = 12;

	// 投影位图伸出卡片四周的宽度，和每个像素代表的 DIP（投影本来就是糊的，按一半大小算，放大后看不出来）
	const double ShadowPad = 44;
	const double ShadowPixel = 2;

	bool _dark = true;
	bool _highContrast;

	public void SetAppearance(bool dark, bool highContrast)
	{
		_dark = dark;
		_highContrast = highContrast;
		InvalidateVisual();
	}

	protected override void OnRenderSizeChanged(SizeChangedInfo sizeInfo)
	{
		base.OnRenderSizeChanged(sizeInfo);
		InvalidateVisual();
	}

	protected override void OnRender(DrawingContext dc)
	{
		double width = ActualWidth;
		double height = ActualHeight;
		if (width < Radius * 2 || height < Radius * 2)
		{
			return;
		}
		var card = new Rect(0, 0, width, height);
		// 细边按整数个物理像素画，缩放 125%、150% 时四边一样细
		double dpi = VisualTreeHelper.GetDpi(this).DpiScaleX;
		double line = Math.Max(1, Math.Floor(dpi)) / dpi;
		var edge = Rect.Inflate(card, -line / 2, -line / 2);
		if (_highContrast)
		{
			dc.DrawRoundedRectangle(SystemColors.WindowBrush, new Pen(SystemColors.WindowTextBrush, line), edge, Radius, Radius);
			return;
		}
		dc.DrawImage(CreateShadow(width, height, _dark), Rect.Inflate(card, ShadowPad, ShadowPad));
		dc.DrawRoundedRectangle(Linear(card, 118, (Color.FromRgb(0x12, 0x14, 0x2B), 0), (Color.FromRgb(0x1A, 0x18, 0x40), 0.52), (Color.FromRgb(0x25, 0x1C, 0x55), 1)),
				null, card, Radius, Radius);
		// 卡片比设计稿（612）宽时两处光跟着铺开，中间不会空出一大片平的底色
		double spread = Math.Sqrt(Math.Max(1, width / 612));
		dc.DrawRoundedRectangle(Glow(new Point(width * 0.08, height * 1.18), 266 * spread, 168, Color.FromArgb(0x61, 56, 92, 220)), null, card, Radius, Radius);
		dc.DrawRoundedRectangle(Glow(new Point(width * 0.88, height * -0.12), 294 * spread, 182, Color.FromArgb(0x8C, 126, 104, 255)), null, card, Radius, Radius);
		var gold = Color.FromRgb(255, 232, 190);
		var stroke = Linear(card, 120, (Alpha(gold, 0.75), 0), (Alpha(gold, 0.12), 0.32), (Alpha(gold, 0.08), 0.62), (Alpha(gold, 0.62), 1));
		dc.DrawRoundedRectangle(null, new Pen(stroke, line), edge, Radius - line / 2, Radius - line / 2);
	}

	/// <summary>
	/// 按 CSS 的 linear-gradient(角度) 摆放：0 度朝上、顺时针转，渐变线两端正好对着最远的两个角。
	/// </summary>
	static LinearGradientBrush Linear(Rect rect, double degrees, params (Color Color, double Offset)[] stops)
	{
		double radians = degrees * Math.PI / 180;
		var direction = new Vector(Math.Sin(radians), -Math.Cos(radians));
		var half = direction * ((Math.Abs(rect.Width * direction.X) + Math.Abs(rect.Height * direction.Y)) / 2);
		var center = new Point(rect.X + rect.Width / 2, rect.Y + rect.Height / 2);
		var brush = new LinearGradientBrush(new GradientStopCollection(stops.Select(s => new GradientStop(s.Color, s.Offset))), center - half, center + half)
		{
			MappingMode = BrushMappingMode.Absolute,
		};
		brush.Freeze();
		return brush;
	}

	static RadialGradientBrush Glow(Point center, double radiusX, double radiusY, Color color)
	{
		var brush = new RadialGradientBrush(color, Alpha(color, 0))
		{
			MappingMode = BrushMappingMode.Absolute,
			Center = center,
			GradientOrigin = center,
			RadiusX = radiusX,
			RadiusY = radiusY,
		};
		brush.Freeze();
		return brush;
	}

	static Color Alpha(Color color, double alpha) => Color.FromArgb((byte)Math.Round(alpha * 255), color.R, color.G, color.B);

	/// <summary>
	/// 两层投影叠成一张位图：大的一层比卡片四周各缩 10、下移、很散，横竖两个方向的模糊各算一遍再相乘；
	/// 小的一层紧贴卡片，圆角看得出来，按到圆角矩形边缘的距离算。
	/// </summary>
	static BitmapSource CreateShadow(double cardWidth, double cardHeight, bool dark)
	{
		// 颜色、不透明度、下移、模糊的标准差（CSS 模糊半径的一半），同设计稿的两条 box-shadow
		var (far, farAlpha, farY, farSigma) = dark ? (Color.FromRgb(48, 34, 130), 0.55, 10.0, 14.0) : (Color.FromRgb(58, 40, 150), 0.45, 12.0, 13.0);
		var (near, nearAlpha, nearY, nearSigma) = dark ? (Color.FromRgb(10, 8, 40), 0.28, 2.0, 3.0) : (Color.FromRgb(20, 16, 60), 0.18, 2.0, 2.5);
		const double shrink = 10;
		int width = (int)Math.Ceiling((cardWidth + ShadowPad * 2) / ShadowPixel);
		int height = (int)Math.Ceiling((cardHeight + ShadowPad * 2) / ShadowPixel);
		double stepX = (cardWidth + ShadowPad * 2) / width;
		double stepY = (cardHeight + ShadowPad * 2) / height;
		var across = new double[width];
		for (int x = 0; x < width; x++)
		{
			double px = (x + 0.5) * stepX - ShadowPad;
			across[x] = Coverage((px - shrink) / farSigma) - Coverage((px - cardWidth + shrink) / farSigma);
		}
		var pixels = new int[width * height];
		for (int y = 0; y < height; y++)
		{
			double py = (y + 0.5) * stepY - ShadowPad;
			double down = Coverage((py - farY - shrink) / farSigma) - Coverage((py - farY - cardHeight + shrink) / farSigma);
			for (int x = 0; x < width; x++)
			{
				double px = (x + 0.5) * stepX - ShadowPad;
				double qx = Math.Abs(px - cardWidth / 2) - cardWidth / 2 + Radius;
				double qy = Math.Abs(py - nearY - cardHeight / 2) - cardHeight / 2 + Radius;
				double distance = Math.Sqrt(Math.Pow(Math.Max(qx, 0), 2) + Math.Pow(Math.Max(qy, 0), 2)) + Math.Min(Math.Max(qx, qy), 0) - Radius;
				double a = nearAlpha * Coverage(-distance / nearSigma);
				double b = farAlpha * across[x] * down;
				// 远的一层在上（同 CSS 的先后），预乘透明度后叠加
				double under = a * (1 - b);
				pixels[y * width + x] = Channel(a + b - a * b) << 24
						| Channel((far.R * b + near.R * under) / 255) << 16
						| Channel((far.G * b + near.G * under) / 255) << 8
						| Channel((far.B * b + near.B * under) / 255);
			}
		}
		var bitmap = BitmapSource.Create(width, height, 96, 96, PixelFormats.Pbgra32, null, pixels, width * 4);
		bitmap.Freeze();
		return bitmap;
	}

	static int Channel(double value) => (int)Math.Round(Math.Clamp(value, 0, 1) * 255);

	/// <summary>
	/// 标准正态分布的累积值，用逻辑函数近似（误差不到 0.01，投影上看不出来）。
	/// </summary>
	static double Coverage(double x) => 1 / (1 + Math.Exp(-0.07056 * x * x * x - 1.5976 * x));
}
