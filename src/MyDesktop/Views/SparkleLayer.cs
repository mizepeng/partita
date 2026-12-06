using System.Diagnostics;
using System.Windows;
using System.Windows.Media;

namespace MyDesktop.Views;

/// <summary>
/// 赞助版「关于」页感谢特效的光点层：从图标处散开的光点、星星、音符、小爱心，和卡片四周闪一下的星点。
/// 有光点时订阅 CompositionTarget.Rendering 逐帧推动，全部消失后退订；画面重画进同一个 DrawingGroup，不触发排版。
/// 寿命按真实时间算，界面线程卡住时光点也按时消失；位移的步长限在 0.1 秒以内，免得一帧跳太远。
/// </summary>
internal sealed class SparkleLayer : FrameworkElement
{
	sealed class Sparkle
	{
		public double X;
		public double Y;
		public double Vx;
		public double Vy;
		public double Gravity;
		// 每秒剩下的速度比例（0.1 即一秒后只剩一成）
		public double Drag;
		public double Life;
		public double Born;
		public double Size;
		public Shape Shape;
		// 星点：原地放大再缩小，不散开
		public bool Twinkle;
		public int Color;
		public double Rotation;
		public double Spin;
	}

	enum Shape
	{
		Dot,
		Star,
		Heart,
		// 八分音符 ♪：呼应产品名「格律」和图标里的五线谱（docs/dev/brand.md）
		Note,
	}

	static readonly Color[] Palette =
	[
		Color.FromRgb(0xFF, 0x6B, 0x9D),
		Color.FromRgb(0xFF, 0xB8, 0x6B),
		Color.FromRgb(0xFF, 0xE6, 0x6B),
		Color.FromRgb(0x6B, 0xFF, 0xB8),
		Color.FromRgb(0x6B, 0xC8, 0xFF),
		Color.FromRgb(0xB8, 0x6B, 0xFF),
		Color.FromRgb(0xFF, 0xFF, 0xFF),
	];

	// 浅色主题下白色光点看不见，换成金色
	static readonly Color LightWhite = Color.FromRgb(0xFF, 0xD3, 0x6B);

	static readonly Brush[] DarkBrushes = Palette.Select(c => Frozen(new SolidColorBrush(c))).ToArray();
	static readonly Brush[] LightBrushes = Palette.Select(c => Frozen(new SolidColorBrush(c == Palette[^1] ? LightWhite : c))).ToArray();

	/// <summary>
	/// 深色主题下光点带一圈辉光（演示页用的是叠加混合加 8 像素的模糊阴影），这里用中心半透明、边缘透明的径向渐变代替。
	/// </summary>
	static readonly Brush[] GlowBrushes = Palette.Select(c => Frozen(new RadialGradientBrush(Color.FromArgb(0x8C, c.R, c.G, c.B), Color.FromArgb(0, c.R, c.G, c.B)))).ToArray();

	static readonly Geometry StarGeometry = CreateStar();
	static readonly Geometry HeartGeometry = CreateHeart();
	static readonly Geometry NoteGeometry = CreateNote();

	readonly List<Sparkle> _sparkles = [];
	readonly DrawingGroup _drawing = new();
	readonly Stopwatch _clock = Stopwatch.StartNew();
	readonly Random _random = new();
	double _last;
	TimeSpan _lastRendering;
	bool _subscribed;

	/// <summary>
	/// 深色主题：光点带辉光；浅色主题：白色光点换成金色、不带辉光。
	/// </summary>
	public bool Dark { get; set; } = true;

	protected override void OnRender(DrawingContext dc) => dc.DrawDrawing(_drawing);

	/// <summary>
	/// 从 center（本层坐标）散开一把光点。
	/// </summary>
	public void Burst(Point center)
	{
		double now = Now;
		for (int i = 0; i < 54; i++)
		{
			double angle = _random.NextDouble() * Math.PI * 2;
			double speed = 160 + _random.NextDouble() * 380;
			double roll = _random.NextDouble();
			// 圆点 55%、星星 20%、音符 13%、爱心 12%
			var shape = roll < 0.55 ? Shape.Dot : roll < 0.75 ? Shape.Star : roll < 0.88 ? Shape.Note : Shape.Heart;
			// 音符比星星稍大、只小角度摆动（不整圈转），一眼认得出是音符
			bool note = shape == Shape.Note;
			_sparkles.Add(new Sparkle
			{
				X = center.X,
				Y = center.Y,
				Vx = Math.Cos(angle) * speed,
				Vy = Math.Sin(angle) * speed - 80,
				Gravity = 300,
				Drag = 0.1,
				Life = 1.1 + _random.NextDouble(),
				Born = now,
				Size = note ? 4 + _random.NextDouble() * 2.5 : 2 + _random.NextDouble() * 3.5,
				Shape = shape,
				Color = _random.Next(Palette.Length),
				Rotation = note ? (_random.NextDouble() - 0.5) * 0.5 : _random.NextDouble() * Math.PI,
				Spin = note ? (_random.NextDouble() - 0.5) * 0.3 : (_random.NextDouble() - 0.5) * 8,
			});
		}
		Start();
	}

	/// <summary>
	/// 在 bounds（本层坐标）的四条边上随机闪 count 颗星点。
	/// </summary>
	public void Twinkle(Rect bounds, int count)
	{
		double now = Now;
		for (int i = 0; i < count; i++)
		{
			double x;
			double y;
			if (_random.NextDouble() < 0.5)
			{
				x = bounds.Left + _random.NextDouble() * bounds.Width;
				y = _random.NextDouble() < 0.5 ? bounds.Top : bounds.Bottom;
			}
			else
			{
				x = _random.NextDouble() < 0.5 ? bounds.Left : bounds.Right;
				y = bounds.Top + _random.NextDouble() * bounds.Height;
			}
			_sparkles.Add(new Sparkle
			{
				X = x,
				Y = y,
				Drag = 1,
				Life = 0.6 + _random.NextDouble() * 0.4,
				Born = now,
				Size = 3 + _random.NextDouble() * 3.5,
				Shape = Shape.Star,
				Twinkle = true,
				Color = _random.Next(Palette.Length),
				Spin = 1.5,
			});
		}
		Start();
	}

	/// <summary>
	/// 立即清掉全部光点（离开「关于」页、窗口最小化或关闭时）。
	/// </summary>
	public void Clear()
	{
		_sparkles.Clear();
		Stop();
		using (_drawing.Open())
		{
		}
	}

	double Now => _clock.Elapsed.TotalSeconds;

	void Start()
	{
		if (_subscribed)
		{
			return;
		}
		_subscribed = true;
		_last = Now;
		CompositionTarget.Rendering += OnRendering;
	}

	void Stop()
	{
		if (!_subscribed)
		{
			return;
		}
		_subscribed = false;
		CompositionTarget.Rendering -= OnRendering;
	}

	void OnRendering(object? sender, EventArgs e)
	{
		// 同一帧里可能触发不止一次，按渲染时刻去重
		if (e is RenderingEventArgs args)
		{
			if (args.RenderingTime == _lastRendering)
			{
				return;
			}
			_lastRendering = args.RenderingTime;
		}
		double now = Now;
		double dt = Math.Min(0.1, now - _last);
		_last = now;
		_sparkles.RemoveAll(s => now - s.Born >= s.Life);
		using (var dc = _drawing.Open())
		{
			foreach (var sparkle in _sparkles)
			{
				Advance(sparkle, dt);
				Draw(dc, sparkle, now);
			}
		}
		if (_sparkles.Count == 0)
		{
			Stop();
		}
	}

	static void Advance(Sparkle s, double dt)
	{
		double keep = Math.Pow(s.Drag, dt);
		s.Vx *= keep;
		s.Vy = s.Vy * keep + s.Gravity * dt;
		s.X += s.Vx * dt;
		s.Y += s.Vy * dt;
		s.Rotation += s.Spin * dt;
	}

	void Draw(DrawingContext dc, Sparkle s, double now)
	{
		double k = Math.Max(0, now - s.Born) / s.Life;
		double alpha;
		double size = s.Size;
		if (s.Twinkle)
		{
			alpha = Math.Sin(Math.PI * k);
			size *= alpha;
		}
		else
		{
			// 很快亮起，之后越来越快地淡出
			alpha = k < 0.08 ? k / 0.08 : 1 - Math.Pow((k - 0.08) / 0.92, 2);
		}
		if (alpha <= 0 || size <= 0)
		{
			return;
		}
		dc.PushOpacity(alpha);
		if (Dark)
		{
			double glow = size + 6;
			dc.DrawEllipse(GlowBrushes[s.Color], null, new Point(s.X, s.Y), glow, glow);
		}
		var brush = Dark ? DarkBrushes[s.Color] : LightBrushes[s.Color];
		if (s.Shape == Shape.Dot)
		{
			dc.DrawEllipse(brush, null, new Point(s.X, s.Y), size * 0.75, size * 0.75);
		}
		else
		{
			var matrix = Matrix.Identity;
			matrix.Scale(size, size);
			matrix.Rotate(s.Rotation * 180 / Math.PI);
			matrix.Translate(s.X, s.Y);
			dc.PushTransform(new MatrixTransform(matrix));
			dc.DrawGeometry(brush, null, s.Shape == Shape.Star ? StarGeometry : s.Shape == Shape.Note ? NoteGeometry : HeartGeometry);
			dc.Pop();
		}
		dc.Pop();
	}

	/// <summary>
	/// 半径为 1 的四角星：八个顶点长短交替（1.6、0.45）。
	/// </summary>
	static Geometry CreateStar()
	{
		var geometry = new StreamGeometry();
		using (var context = geometry.Open())
		{
			for (int i = 0; i < 8; i++)
			{
				double angle = i * Math.PI / 4;
				double r = i % 2 == 0 ? 1.6 : 0.45;
				var point = new Point(Math.Cos(angle) * r, Math.Sin(angle) * r);
				if (i == 0)
				{
					context.BeginFigure(point, true, true);
				}
				else
				{
					context.LineTo(point, false, false);
				}
			}
		}
		geometry.Freeze();
		return geometry;
	}

	/// <summary>
	/// 尖朝下的小爱心，大小和演示页一样按半径 1.3 画。
	/// </summary>
	static Geometry CreateHeart()
	{
		const double r = 1.3;
		var geometry = new StreamGeometry();
		using (var context = geometry.Open())
		{
			context.BeginFigure(new Point(0, r), true, true);
			context.BezierTo(new Point(-r * 1.6, -r * 0.2), new Point(-r * 0.6, -r * 1.4), new Point(0, -r * 0.45), false, false);
			context.BezierTo(new Point(r * 0.6, -r * 1.4), new Point(r * 1.6, -r * 0.2), new Point(0, r), false, false);
		}
		geometry.Freeze();
		return geometry;
	}

	/// <summary>
	/// 八分音符 ♪：斜放的椭圆符头、符干在符头右边朝上、顶上一面朝右下垂的符尾；整体约 1.8 宽、2.6 高，以原点为中心。
	/// </summary>
	static Geometry CreateNote()
	{
		var head = new EllipseGeometry(new Point(-0.3, 0.8), 0.58, 0.42) { Transform = new RotateTransform(-22, -0.3, 0.8) };
		var stem = new RectangleGeometry(new Rect(0.07, -1.35, 0.23, 2.1));
		var flag = new StreamGeometry();
		using (var context = flag.Open())
		{
			context.BeginFigure(new Point(0.27, -1.35), true, true);
			context.BezierTo(new Point(0.35, -0.95), new Point(0.95, -0.85), new Point(0.8, -0.15), false, false);
			context.BezierTo(new Point(0.78, -0.55), new Point(0.45, -0.75), new Point(0.27, -0.9), false, false);
		}
		var geometry = new GeometryGroup { FillRule = FillRule.Nonzero, Children = { head, stem, flag } };
		geometry.Freeze();
		return geometry;
	}

	static T Frozen<T>(T freezable) where T : Freezable
	{
		freezable.Freeze();
		return freezable;
	}
}
