using System.Windows;
using System.Windows.Controls;
using System.Windows.Media;

namespace MyDesktop.Views;

/// <summary>
/// 分区标题栏上的标签条：铺满时标签平分整条的宽度；否则按各自需要的宽度从左往右（或靠右）排，放不下时平分宽度（标题过长显示省略号）。
/// 竖放的标题栏是整体旋转的，这里同样按横排处理。
/// 五线谱装饰（StaffDecoration）也画在这里：标签之间的小节线，以及不平分时标签旁边空出来的那一段谱线。
/// </summary>
internal sealed class TabStripPanel : Panel
{
	/// <summary>
	/// 标签平分整条的宽度。可继承，设在标签条（ItemsControl）上传给这里。
	/// </summary>
	public static readonly DependencyProperty FillProperty = DependencyProperty.RegisterAttached("Fill", typeof(bool), typeof(TabStripPanel),
			new FrameworkPropertyMetadata(false, FrameworkPropertyMetadataOptions.Inherits | FrameworkPropertyMetadataOptions.AffectsMeasure));

	/// <summary>
	/// 不铺满时靠右排。可继承，设在标签条（ItemsControl）上传给这里。
	/// </summary>
	public static readonly DependencyProperty AlignRightProperty = DependencyProperty.RegisterAttached("AlignRight", typeof(bool), typeof(TabStripPanel),
			new FrameworkPropertyMetadata(false, FrameworkPropertyMetadataOptions.Inherits | FrameworkPropertyMetadataOptions.AffectsArrange));

	public static void SetFill(DependencyObject element, bool value) => element.SetValue(FillProperty, value);

	public static bool GetFill(DependencyObject element) => (bool)element.GetValue(FillProperty);

	public static void SetAlignRight(DependencyObject element, bool value) => element.SetValue(AlignRightProperty, value);

	public static bool GetAlignRight(DependencyObject element) => (bool)element.GetValue(AlignRightProperty);

	// 测量时是否平分宽度（铺满，或放不下），排列时沿用
	bool _shared;

	// 排列后各标签占的横向范围（含右边 4 的空隙），画小节线和谱线用
	List<(double X, double Width)> _slots = [];

	protected override Size MeasureOverride(Size availableSize)
	{
		double total = 0;
		double height = 0;
		foreach (UIElement child in InternalChildren)
		{
			child.Measure(new Size(double.PositiveInfinity, availableSize.Height));
			total += child.DesiredSize.Width;
			height = Math.Max(height, child.DesiredSize.Height);
		}
		bool fill = GetFill(this) && !double.IsInfinity(availableSize.Width);
		_shared = InternalChildren.Count > 0 && (fill || total > availableSize.Width);
		if (_shared)
		{
			double share = availableSize.Width / InternalChildren.Count;
			foreach (UIElement child in InternalChildren)
			{
				child.Measure(new Size(share, availableSize.Height));
			}
			total = availableSize.Width;
		}
		return new Size(total, height);
	}

	protected override Size ArrangeOverride(Size finalSize)
	{
		double share = InternalChildren.Count > 0 ? finalSize.Width / InternalChildren.Count : 0;
		double x = 0;
		if (!_shared && GetAlignRight(this))
		{
			x = Math.Max(0, finalSize.Width - InternalChildren.Cast<UIElement>().Sum(child => child.DesiredSize.Width));
		}
		var slots = new List<(double X, double Width)>();
		foreach (UIElement child in InternalChildren)
		{
			double width = _shared ? share : child.DesiredSize.Width;
			child.Arrange(new Rect(x, 0, width, finalSize.Height));
			slots.Add((x, width));
			x += width;
		}
		// 标签挪了位置而标签条大小没变时不会重画，装饰开着就要求重画（重画只在下一次渲染，不会再触发排版）
		if ((StaffDecoration.GetTitle(this) || StaffDecoration.GetTabBars(this)) && !slots.SequenceEqual(_slots))
		{
			InvalidateVisual();
		}
		_slots = slots;
		return finalSize;
	}

	protected override void OnRender(DrawingContext dc)
	{
		base.OnRender(dc);
		if (_slots.Count == 0)
		{
			return;
		}
		double center = ActualHeight / 2;
		// 每个标签看得见的部分右边空 4（标签模板的外边距），小节线画在相邻两个标签的空隙正中
		if (StaffDecoration.GetTabBars(this))
		{
			for (int i = 0; i < _slots.Count - 1; i++)
			{
				StaffDecoration.DrawTabBar(dc, this, _slots[i].X + _slots[i].Width - 1.5, center);
			}
		}
		// 平分时标签占满整条，没有地方放谱线；靠左时谱线接在最后一个标签后面，靠右时铺在第一个标签前面，和标签隔开 8
		if (StaffDecoration.GetTitle(this) && !_shared)
		{
			var (firstX, _) = _slots[0];
			var (lastX, lastWidth) = _slots[^1];
			if (GetAlignRight(this))
			{
				StaffDecoration.DrawTitleStaff(dc, this, 4, firstX - 8, center, true);
			}
			else
			{
				// 标签条右边比按钮那一列空 4（FenceWindow.xaml 里 TabStrip 的右边距），按钮藏着时再伸过那一列
				double end = ActualWidth + 4 + StaffDecoration.GetTitleOverhang(this) - StaffDecoration.TitleEndGap;
				StaffDecoration.DrawTitleStaff(dc, this, lastX + lastWidth + 4, end, center, true);
			}
		}
	}

	// 谱线只是装饰，不接收鼠标：面板没有背景时自己画的只有谱线，跳过命中测试，鼠标照常落到后面（图标照常命中）
	protected override HitTestResult? HitTestCore(PointHitTestParameters hitTestParameters) => Background is null ? null : base.HitTestCore(hitTestParameters);
}
