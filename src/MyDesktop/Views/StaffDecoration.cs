using System.Windows;
using System.Windows.Controls;
using System.Windows.Media;

namespace MyDesktop.Views;

/// <summary>
/// 分区里的五线谱装饰（品牌规范见 docs/dev/brand.md）：设置「外观 → 五线谱装饰」三个开关，默认都关。
/// <list type="bullet">
/// <item>标题栏谱线：单个分区画在标题后面（StaffLines），标签页画在标签条空出来的地方（TabStripPanel），从左边渐显，末尾一组 logo 音符和一道小节线。</item>
/// <item>标签之间的小节线：标签页相邻两个标签之间一道细竖线（TabStripPanel）。</item>
/// <item>图标后面的谱线：图标视图每一行图标后面一组五线谱（StaffWrapPanel、FreeGridPanel），行尾空着时补一组 logo 音符；列表、详细信息视图不画。</item>
/// </list>
/// 开关和颜色都是往下继承的附加属性，由 FenceWindow 设在窗口上。线都是静态的，只在本来就要重画时一起画，不加动画：
/// 透明窗口大面积连续重画会让显卡驱动内存冲高（见 docs/dev/constraints.md）。线宽 1 个物理像素、对齐像素，颜色取分区文字色。
/// </summary>
internal static class StaffDecoration
{
	public static readonly DependencyProperty TitleProperty = DependencyProperty.RegisterAttached("Title", typeof(bool), typeof(StaffDecoration),
			new FrameworkPropertyMetadata(false, FrameworkPropertyMetadataOptions.Inherits | FrameworkPropertyMetadataOptions.AffectsRender));

	public static readonly DependencyProperty TabBarsProperty = DependencyProperty.RegisterAttached("TabBars", typeof(bool), typeof(StaffDecoration),
			new FrameworkPropertyMetadata(false, FrameworkPropertyMetadataOptions.Inherits | FrameworkPropertyMetadataOptions.AffectsRender));

	public static readonly DependencyProperty ContentProperty = DependencyProperty.RegisterAttached("Content", typeof(bool), typeof(StaffDecoration),
			new FrameworkPropertyMetadata(false, FrameworkPropertyMetadataOptions.Inherits | FrameworkPropertyMetadataOptions.AffectsRender));

	/// <summary>
	/// 线的颜色：分区文字色（FenceForeground），浅色分区上是深灰。
	/// </summary>
	public static readonly DependencyProperty BrushProperty = DependencyProperty.RegisterAttached("Brush", typeof(Brush), typeof(StaffDecoration),
			new FrameworkPropertyMetadata(Brushes.White, FrameworkPropertyMetadataOptions.Inherits | FrameworkPropertyMetadataOptions.AffectsRender));

	/// <summary>
	/// 标题栏谱线能伸出自己右边多远：标题栏按钮藏着时是按钮那一列的宽度，谱线铺到标题栏右端；按钮出现时为 0，谱线收回到按钮前。
	/// FenceWindow 设在 TitleContent 上（只往标题栏里继承，鼠标进出分区时不用遍历整个窗口）。
	/// </summary>
	public static readonly DependencyProperty TitleOverhangProperty = DependencyProperty.RegisterAttached("TitleOverhang", typeof(double), typeof(StaffDecoration),
			new FrameworkPropertyMetadata(0.0, FrameworkPropertyMetadataOptions.Inherits | FrameworkPropertyMetadataOptions.AffectsRender));

	public static void SetTitle(DependencyObject element, bool value) => element.SetValue(TitleProperty, value);

	public static bool GetTitle(DependencyObject element) => (bool)element.GetValue(TitleProperty);

	public static void SetTabBars(DependencyObject element, bool value) => element.SetValue(TabBarsProperty, value);

	public static bool GetTabBars(DependencyObject element) => (bool)element.GetValue(TabBarsProperty);

	public static void SetContent(DependencyObject element, bool value) => element.SetValue(ContentProperty, value);

	public static bool GetContent(DependencyObject element) => (bool)element.GetValue(ContentProperty);

	public static void SetBrush(DependencyObject element, Brush value) => element.SetValue(BrushProperty, value);

	public static Brush GetBrush(DependencyObject element) => (Brush)element.GetValue(BrushProperty);

	public static void SetTitleOverhang(DependencyObject element, double value) => element.SetValue(TitleOverhangProperty, value);

	public static double GetTitleOverhang(DependencyObject element) => (double)element.GetValue(TitleOverhangProperty);

	/// <summary>
	/// 标题栏谱线：五条线的间距和整组高度（16，在 30 高的标题栏里居中），起头渐显的长度，至少要多长才画，
	/// 末端离右边界（标题栏按钮，或按钮藏着时标题栏内容区的右边）多远：内容区右边距 4，加上 6 正好离标题栏右端 10，和标题左边对称。
	/// </summary>
	const double TitleGap = 4;

	public const double TitleEndGap = 6;

	const double TitleFade = 36;

	public const double MinTitleLength = 24;

	/// <summary>
	/// 图标后面的谱线：线距按图标边长算（48 时 9），左右离边缘 8。图像顶边离图标格子顶边 6：容器边框 1 加内边距 5（FenceStyles.xaml 的 FenceItemContainer）。
	/// </summary>
	const double ContentGapRatio = 9.0 / 48;

	const double ContentInset = 8;

	const double IconImageTop = 6;

	/// <summary>
	/// 标题栏谱线：x0～x1，以 centerY 为中线，起头渐显；endBar 时末尾加一道贯穿五条线的小节线，前面贴着一组 logo 音符（放不下就不放）。
	/// 太短（不到 MinTitleLength）时不画。
	/// </summary>
	public static void DrawTitleStaff(DrawingContext dc, Visual visual, double x0, double x1, double centerY, bool endBar)
	{
		if (x1 - x0 < MinTitleLength)
		{
			return;
		}
		var (line, bar) = TitleOpacity(visual);
		DrawStaff(dc, visual, x0, x1, centerY, TitleGap, line, TitleFade);
		if (endBar)
		{
			DrawBar(dc, visual, x1, centerY, TitleGap * 4, bar);
			// 音符的右边离末尾小节线 8；前面至少留出渐显那一段再空 24，免得音符挤在标题旁边
			double width = MotifWidth(TitleGap);
			if (x1 - x0 >= TitleFade + width + 24)
			{
				DrawMotif(dc, visual, x1 - 9 - width, centerY, TitleGap, IsLight(visual) ? 0.19 : 0.16, bar);
			}
		}
	}

	/// <summary>
	/// 标签之间的小节线：和标题栏谱线一样高，从第一线到第五线。
	/// </summary>
	public static void DrawTabBar(DrawingContext dc, Visual visual, double x, double centerY)
	{
		DrawBar(dc, visual, x, centerY, TitleGap * 4, TitleOpacity(visual).Bar);
	}

	/// <summary>
	/// 图标后面的谱线：rows 是每一行图标格子的顶边和这一行最右边那个图标的右边（面板坐标），每行一组五线谱，右端一道贯穿五条线的小节线；
	/// 行尾空着、放得下时，小节线前面贴一组 logo 音符（比标题栏的淡，不和图标抢）。
	/// </summary>
	public static void DrawContentRows(DrawingContext dc, FrameworkElement panel, IEnumerable<(double Top, double End)> rows)
	{
		double iconSize = panel.TryFindResource("IconSize") is double size ? size : 48;
		double gap = Math.Round(iconSize * ContentGapRatio);
		double x0 = ContentInset;
		double x1 = panel.ActualWidth - ContentInset;
		if (x1 - x0 < MinTitleLength)
		{
			return;
		}
		bool light = IsLight(panel);
		double line = light ? 0.06 : 0.05;
		double bar = light ? 0.1 : 0.08;
		double width = MotifWidth(gap);
		// 音符的右边离末尾小节线 12，左边离这一行最后一个图标至少 16
		double motifX = x1 - 13 - width;
		foreach (var (top, end) in rows)
		{
			double center = top + IconImageTop + iconSize / 2;
			DrawStaff(dc, panel, x0, x1, center, gap, line, 0);
			DrawBar(dc, panel, x1, center, gap * 4, bar);
			if (motifX >= end + 16)
			{
				DrawMotif(dc, panel, motifX, center, gap, light ? 0.14 : 0.12, bar);
			}
		}
	}

	/// <summary>
	/// 面板里的各行图标：可见的子元素按左上角的纵坐标分行，记下每行的顶边和最右边那个图标的右边（排版后调用，偏移已经算好）。传面板的 InternalChildren。
	/// </summary>
	public static List<(double Top, double End)> Rows(UIElementCollection children)
	{
		var rows = new SortedDictionary<double, double>();
		foreach (UIElement child in children)
		{
			if (child.Visibility == Visibility.Visible)
			{
				var offset = VisualTreeHelper.GetOffset(child);
				double top = Math.Round(offset.Y, 2);
				double end = Math.Round(offset.X + child.RenderSize.Width, 2);
				rows[top] = rows.TryGetValue(top, out double known) ? Math.Max(known, end) : end;
			}
		}
		return [.. rows.Select(row => (row.Key, row.Value))];
	}

	/// <summary>
	/// 照 logo 的一组音符：两个音符、一道小节线、两个音符，四个圆角方块沿四个间从低到高。
	/// 比例照 logo（256 画布里线距 28、方块 36 见方、圆角 10）：方块边长是线距的 36/28；同一小节里两个音符相隔 2.25 个线距，离中间的小节线各 1 个线距。
	/// </summary>
	static double MotifWidth(double gap) => gap * 2.25 * 2 + gap * 36 / 28 * 2 + gap * 2 + 1;

	/// <summary>
	/// 画一组 logo 音符，x 是左边，centerY 是五线谱的中线；方块外框对齐像素。
	/// </summary>
	static void DrawMotif(DrawingContext dc, Visual visual, double x, double centerY, double gap, double noteOpacity, double barOpacity)
	{
		double px = Pixel(visual);
		double size = Math.Max(px, Math.Round(gap * 36 / 28 / px) * px);
		double step = gap * 2.25;
		double barRight = x + step + gap * 36 / 28 + gap + 1;
		double[] xs = [x, x + step, barRight + gap, barRight + gap + step];
		var color = ColorOf(visual);
		var brush = new SolidColorBrush(Color.FromArgb((byte)Math.Round(noteOpacity * 255), color.R, color.G, color.B));
		brush.Freeze();
		double radius = size * 10 / 36;
		for (int i = 0; i < 4; i++)
		{
			// 从下往上第 1～4 个间的中心
			double y = centerY + (1.5 - i) * gap;
			dc.DrawRoundedRectangle(brush, null, new Rect(Snap(xs[i], px), Snap(y - size / 2, px), size, size), radius, radius);
		}
		DrawBar(dc, visual, barRight, centerY, gap * 4, barOpacity);
	}

	// 深色分区上白线 6%、小节线 9%；浅色分区上深灰线稍浓一点才看得出
	static (double Line, double Bar) TitleOpacity(Visual visual) => IsLight(visual) ? (0.07, 0.11) : (0.06, 0.09);

	static bool IsLight(Visual visual) => visual is DependencyObject d && GetBrush(d) is SolidColorBrush { Color: var c } && c.R + c.G + c.B < 384;

	static Color ColorOf(Visual visual) => GetBrush(visual) is SolidColorBrush brush ? brush.Color : Colors.White;

	static double Pixel(Visual visual) => 1 / VisualTreeHelper.GetDpi(visual).DpiScaleY;

	static double Snap(double value, double pixel) => Math.Round(value / pixel) * pixel;

	/// <summary>
	/// 五条横线，每条 1 个物理像素高、上下边对齐像素；fade 大于 0 时从 x0 起渐显。
	/// </summary>
	static void DrawStaff(DrawingContext dc, Visual visual, double x0, double x1, double centerY, double gap, double opacity, double fade)
	{
		double px = Pixel(visual);
		var color = ColorOf(visual);
		var solid = Color.FromArgb((byte)Math.Round(opacity * 255), color.R, color.G, color.B);
		Brush brush = fade > 0
				? new LinearGradientBrush(Color.FromArgb(0, color.R, color.G, color.B), solid, new Point(x0, 0), new Point(x0 + fade, 0)) { MappingMode = BrushMappingMode.Absolute }
				: new SolidColorBrush(solid);
		brush.Freeze();
		double left = Snap(x0, px);
		double right = Snap(x1, px);
		for (int i = -2; i <= 2; i++)
		{
			double y = Snap(centerY + i * gap - px / 2, px);
			dc.DrawRectangle(brush, null, new Rect(left, y, right - left, px));
		}
	}

	/// <summary>
	/// 一道竖着的小节线：1 个物理像素宽，高 height、以 centerY 为中线，右边贴着 x。
	/// </summary>
	static void DrawBar(DrawingContext dc, Visual visual, double x, double centerY, double height, double opacity)
	{
		double px = Pixel(visual);
		var color = ColorOf(visual);
		var brush = new SolidColorBrush(Color.FromArgb((byte)Math.Round(opacity * 255), color.R, color.G, color.B));
		brush.Freeze();
		double top = Snap(centerY - height / 2 - px / 2, px);
		double bottom = Snap(centerY + height / 2 + px / 2, px);
		dc.DrawRectangle(brush, null, new Rect(Snap(x, px) - px, top, px, bottom - top));
	}
}

/// <summary>
/// 分区标题后面的一行五线谱（StaffDecoration.Title 开着时画）：按钮藏着时铺到标题栏右端，按钮出现时收到按钮前，末尾一道小节线。不接收鼠标，拖标题栏照常。
/// </summary>
internal sealed class StaffLines : FrameworkElement
{
	public StaffLines()
	{
		IsHitTestVisible = false;
	}

	protected override void OnRender(DrawingContext dc)
	{
		if (StaffDecoration.GetTitle(this))
		{
			// 自己的右边就是标题栏按钮那一列的左边，按钮藏着时再伸过那一列
			double end = ActualWidth + StaffDecoration.GetTitleOverhang(this) - StaffDecoration.TitleEndGap;
			StaffDecoration.DrawTitleStaff(dc, this, 0, end, ActualHeight / 2, true);
		}
	}
}

/// <summary>
/// 图标视图的面板：照常按行排图标，StaffDecoration.Content 开着时在每一行图标后面画一组五线谱。
/// </summary>
internal sealed class StaffWrapPanel : WrapPanel
{
	List<(double Top, double End)> _rows = [];

	protected override Size ArrangeOverride(Size finalSize)
	{
		var size = base.ArrangeOverride(finalSize);
		// 图标增减、换行时面板大小可能不变、不会重画，行的位置变了才要求重画（重画只在下一次渲染，不会再触发排版）
		var rows = StaffDecoration.Rows(InternalChildren);
		if (StaffDecoration.GetContent(this) && !rows.SequenceEqual(_rows))
		{
			InvalidateVisual();
		}
		_rows = rows;
		return size;
	}

	protected override void OnRender(DrawingContext dc)
	{
		base.OnRender(dc);
		if (StaffDecoration.GetContent(this))
		{
			StaffDecoration.DrawContentRows(dc, this, _rows);
		}
	}

	// 谱线只是装饰，不接收鼠标：面板没有背景时自己画的只有谱线，跳过命中测试，鼠标照常落到后面（图标照常命中）
	protected override HitTestResult? HitTestCore(PointHitTestParameters hitTestParameters) => Background is null ? null : base.HitTestCore(hitTestParameters);
}
