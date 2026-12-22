using System.Windows;
using System.Windows.Media;

namespace MyDesktop.Views;

/// <summary>
/// 赞助版卡片的纹样和扫光：五条平行的谱线、四个方块音符和一颗心，呼应产品名和图标里的五线谱（docs/dev/brand.md）。
/// 画面只由 Played（谱线和音符播到第几秒）和 Sweep（扫光走到哪）决定，动效就是推动这两个数，停在任何一刻都能离屏画出来。
/// 默认值是播完的样子：谱线和音符都在，扫光已经走出卡片。
/// 坐标按设计稿（卡片宽 612，纹样占 230～612）写，画的时候贴着卡片右边摆，卡片窄或左上角的文字长时横向压缩、放平起伏，不压到文字。
/// </summary>
internal sealed class SponsorCardScore : FrameworkElement
{
	const double DesignLeft = 230;
	const double DesignRight = 612;
	const double DesignAmplitude = 25;

	/// <summary>
	/// 谱线从开始画到心落稳的秒数。
	/// </summary>
	public const double PlayedSeconds = 1.9;

	const double LineStart = 0.1;
	const double LineSeconds = 1;
	const double LandSeconds = 0.5;
	const double HeartStart = 1.4;
	// 谱线画出来时前端淡入的长度，占纹样宽度的比例
	const double LineFade = 0.16;

	public static readonly DependencyProperty PlayedProperty = DependencyProperty.Register(nameof(Played), typeof(double), typeof(SponsorCardScore),
			new FrameworkPropertyMetadata(PlayedSeconds, FrameworkPropertyMetadataOptions.AffectsRender));

	public static readonly DependencyProperty SweepProperty = DependencyProperty.Register(nameof(Sweep), typeof(double), typeof(SponsorCardScore),
			new FrameworkPropertyMetadata(1.0, FrameworkPropertyMetadataOptions.AffectsRender));

	/// <summary>
	/// 左上角那块文字的右下角（本层坐标），谱线从它下面和右边绕开。
	/// </summary>
	public static readonly DependencyProperty HeaderCornerProperty = DependencyProperty.Register(nameof(HeaderCorner), typeof(Point), typeof(SponsorCardScore),
			new FrameworkPropertyMetadata(new Point(264, 82), FrameworkPropertyMetadataOptions.AffectsRender));

	// 横坐标、落在第几条线上（0 是中间，负的在上）、边长、不透明度、倾斜角度、开始落下的时刻
	static readonly (double X, double Line, double Size, double Opacity, double Angle, double Start)[] Notes =
	[
		(338, 1, 11, 0.62, -8, 0.5),
		(388, 0, 12, 0.72, -5, 0.7),
		(438, -1, 13, 0.82, 3, 0.9),
		(488, 0.5, 14, 0.92, 8, 1.1),
	];

	const double HeartX = 546;

	static readonly Color LineStartColor = Color.FromRgb(0xF3, 0xD9, 0xA6);
	static readonly Color LineEndColor = Color.FromRgb(0xFF, 0xF0, 0xCF);
	static readonly Color NoteColor = Color.FromRgb(0xFF, 0xE9, 0xC2);
	static readonly Color SheenColor = Color.FromRgb(0xFF, 0xF4, 0xDC);

	/// <summary>
	/// 24×24 的爱心，赞助版徽章上的也是它。
	/// </summary>
	public static readonly Geometry Heart = Geometry.Parse(
			"M12,20.6 C5.4,16 2.5,12.6 2.5,8.7 2.5,5.8 4.7,3.6 7.5,3.6 9.3,3.6 11,4.5 12,6 13,4.5 14.7,3.6 16.5,3.6 19.3,3.6 21.5,5.8 21.5,8.7 21.5,12.6 18.6,16 12,20.6 Z");

	Placement? _linesFor;
	Geometry? _lines;

	public double Played
	{
		get => (double)GetValue(PlayedProperty);
		set => SetValue(PlayedProperty, value);
	}

	public double Sweep
	{
		get => (double)GetValue(SweepProperty);
		set => SetValue(SweepProperty, value);
	}

	public Point HeaderCorner
	{
		get => (Point)GetValue(HeaderCornerProperty);
		set => SetValue(HeaderCornerProperty, value);
	}

	/// <summary>
	/// 纹样在卡片上的摆法：左端、横向比例、中间那条线的基准高度和起伏幅度。
	/// </summary>
	readonly record struct Placement(double Left, double Scale, double Middle, double Amplitude)
	{
		public double X(double x) => Left + (x - DesignLeft) * Scale;

		public double Y(double x, double line) => Middle - Amplitude * Wave(x) + line * Gap(x);
	}

	static double Wave(double x) => Math.Sin((x - 262) / 104);

	static double Gap(double x) => 6.5 + (x - 250) * 0.009;

	/// <summary>
	/// 设计稿里纹样左端淡入的一段在链接下方，和左上角的文字横向重叠约 34；文字更长时让纹样变窄，最窄 230。
	/// 仍和文字上下相邻的那一段，起伏放平到不碰文字。
	/// </summary>
	static Placement Place(double width, Point corner)
	{
		double art = Math.Clamp(width - corner.X + 90, 230, DesignRight - DesignLeft);
		double left = width - art;
		double scale = art / (DesignRight - DesignLeft);
		double middle = corner.Y + 30;
		double amplitude = DesignAmplitude;
		for (double x = DesignLeft; x <= DesignRight && left + (x - DesignLeft) * scale < corner.X + 8; x += 6)
		{
			double wave = Wave(x);
			if (wave > 0)
			{
				amplitude = Math.Min(amplitude, (middle - 2 * Gap(x) - corner.Y - 4) / wave);
			}
		}
		return new Placement(left, scale, middle, Math.Max(0, amplitude));
	}

	protected override void OnRender(DrawingContext dc)
	{
		if (ActualWidth <= 0 || ActualHeight <= 0)
		{
			return;
		}
		var place = Place(ActualWidth, HeaderCorner);
		DrawLines(dc, place);
		foreach (var note in Notes)
		{
			double x = place.X(note.X);
			double y = place.Y(note.X, note.Line);
			Land(dc, note.Start, x, y, note.Angle, NoteColor, note.Opacity,
					brush => dc.DrawRoundedRectangle(brush, null, new Rect(-note.Size / 2, -note.Size / 2, note.Size, note.Size), 3, 3));
		}
		Land(dc, HeartStart, place.X(HeartX), place.Y(HeartX, -1), 0, NoteColor, 1, brush =>
		{
			dc.PushTransform(new MatrixTransform(0.84, 0, 0, 0.84, -10, -10));
			dc.DrawGeometry(brush, null, Heart);
			dc.Pop();
		});
		DrawSheen(dc);
	}

	void DrawLines(DrawingContext dc, Placement place)
	{
		double progress = Math.Clamp((Played - LineStart) / LineSeconds, 0, 1);
		if (progress <= 0)
		{
			return;
		}
		if (_linesFor != place)
		{
			_linesFor = place;
			_lines = CreateLines(place);
		}
		// 前端多走一段淡入的长度，走完时整条线都是最终的样子
		double front = (1 - Math.Pow(1 - progress, 2)) * (1 + LineFade);
		var stops = new GradientStopCollection();
		foreach (double at in new[] { 0, 0.4, 1 })
		{
			if (at < front - LineFade || progress >= 1)
			{
				stops.Add(new GradientStop(LineColor(at), at));
			}
		}
		if (progress < 1)
		{
			double solid = Math.Clamp(front - LineFade, 0, 1);
			stops.Add(new GradientStop(LineColor(solid), solid));
			stops.Add(new GradientStop(WithAlpha(LineColor(Math.Min(front, 1)), Math.Clamp((front - 1) / LineFade, 0, 1)), Math.Min(front, 1)));
		}
		var brush = new LinearGradientBrush(stops, new Point(place.Left, 0), new Point(ActualWidth, 0)) { MappingMode = BrushMappingMode.Absolute };
		brush.Freeze();
		var pen = new Pen(brush, 1);
		pen.Freeze();
		dc.DrawGeometry(null, pen, _lines);
	}

	/// <summary>
	/// 谱线从左到右的颜色：左端全透明，四成处 34%，右端 50%。
	/// </summary>
	static Color LineColor(double at)
	{
		double alpha = at < 0.4 ? at / 0.4 * 0.34 : 0.34 + (at - 0.4) / 0.6 * 0.16;
		double mix = Math.Max(0, (at - 0.4) / 0.6);
		return Color.FromArgb((byte)Math.Round(alpha * 255), Mix(LineStartColor.R, LineEndColor.R, mix), Mix(LineStartColor.G, LineEndColor.G, mix),
				Mix(LineStartColor.B, LineEndColor.B, mix));
	}

	static byte Mix(byte from, byte to, double at) => (byte)Math.Round(from + (to - from) * at);

	static Color WithAlpha(Color color, double factor) => Color.FromArgb((byte)Math.Round(color.A * factor), color.R, color.G, color.B);

	static Geometry CreateLines(Placement place)
	{
		var geometry = new StreamGeometry();
		using (var context = geometry.Open())
		{
			for (int line = -2; line <= 2; line++)
			{
				context.BeginFigure(new Point(place.X(DesignLeft), place.Y(DesignLeft, line)), false, false);
				for (double x = DesignLeft + 4; x < DesignRight; x += 4)
				{
					context.LineTo(new Point(place.X(x), place.Y(x, line)), true, true);
				}
				context.LineTo(new Point(place.X(DesignRight), place.Y(DesignRight, line)), true, true);
			}
		}
		geometry.Freeze();
		return geometry;
	}

	/// <summary>
	/// 一个音符（或心）从上方落到线上：边落边显出来、放大，略微过头再回到位。
	/// </summary>
	void Land(DrawingContext dc, double start, double x, double y, double angle, Color color, double opacity, Action<Brush> draw)
	{
		double progress = Math.Clamp((Played - start) / LandSeconds, 0, 1);
		if (progress <= 0)
		{
			return;
		}
		double back = progress - 1;
		double landed = 1 + 2.4 * back * back * back + 1.4 * back * back;
		var matrix = Matrix.Identity;
		matrix.Scale(0.6 + 0.4 * landed, 0.6 + 0.4 * landed);
		matrix.Rotate(angle);
		matrix.Translate(x, y - 22 * (1 - landed));
		var brush = new SolidColorBrush(color) { Opacity = opacity * Math.Min(1, progress / 0.4) };
		brush.Freeze();
		dc.PushTransform(new MatrixTransform(matrix));
		draw(brush);
		dc.Pop();
	}

	/// <summary>
	/// 扫光是倾斜 18 度、宽 210 的一条淡光，用渐变画刷直接涂在卡片的圆角矩形上，不用另外裁切。
	/// </summary>
	void DrawSheen(DrawingContext dc)
	{
		double sweep = Sweep;
		if (sweep <= 0 || sweep >= 1)
		{
			return;
		}
		var center = new Point(-155 + (ActualWidth + 408) * sweep, ActualHeight / 2);
		var half = new Vector(Math.Cos(Math.PI / 10), Math.Sin(Math.PI / 10)) * 105;
		var brush = new LinearGradientBrush(new GradientStopCollection
		{
			new(WithOpacity(0), 0),
			new(WithOpacity(0.03), 0.2),
			new(WithOpacity(0.1), 0.5),
			new(WithOpacity(0.03), 0.8),
			new(WithOpacity(0), 1),
		}, center - half, center + half)
		{
			MappingMode = BrushMappingMode.Absolute,
		};
		brush.Freeze();
		dc.DrawRoundedRectangle(brush, null, new Rect(RenderSize), SponsorCardFace.Radius, SponsorCardFace.Radius);
	}

	static Color WithOpacity(double opacity) => Color.FromArgb((byte)Math.Round(opacity * 255), SheenColor.R, SheenColor.G, SheenColor.B);
}
