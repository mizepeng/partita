using System.Windows;
using System.Windows.Controls;
using System.Windows.Media;

namespace MyDesktop.Views;

/// <summary>
/// 自由摆放的图标视图（FenceSettings.FreeLayout）：图标排在一样大的格子里，每个图标放在自己记下的格子（FenceItem.FreeColumn、FreeRow），
/// 中间可以留空。没记格子的（新放进来的）接在最后一个记了格子的图标后面依次排，不去填用户特意留的空格；
/// 分区变窄、记下的列放不下时暂时也按没记格子排，记录不变，分区改回原来的宽度后回到原处。
/// 五线谱装饰（StaffDecoration.Content）开着时和图标视图一样，在有图标的每一行后面画一组五线谱。
/// </summary>
internal sealed class FreeGridPanel : Panel
{
	readonly Dictionary<UIElement, (int Column, int Row)> _cells = [];

	// 有图标的各行的顶边和最右边那个图标的右边（排列后算好），画五线谱用
	List<(double Top, double End)> _rows = [];

	/// <summary>
	/// 格子的宽高（DIP），按最大的图标算；没有图标时为 0。
	/// </summary>
	public double CellWidth { get; private set; }

	public double CellHeight { get; private set; }

	/// <summary>
	/// 现在一行排得下几列。
	/// </summary>
	public int Columns { get; private set; } = 1;

	/// <summary>
	/// 这个图标现在排在哪一格；还没排版时为 null。
	/// </summary>
	public (int Column, int Row)? CellOf(UIElement element) => _cells.TryGetValue(element, out var cell) ? cell : null;

	/// <summary>
	/// 使用面板自己的坐标计算落点，允许拖到现有行的下方留出空行。
	/// </summary>
	public (int Column, int Row)? CellAt(Point point)
	{
		if (CellWidth <= 0 || CellHeight <= 0)
		{
			return null;
		}
		return (Math.Clamp((int)Math.Floor(point.X / CellWidth), 0, Columns - 1), Math.Max(0, (int)Math.Floor(point.Y / CellHeight)));
	}

	public Rect CellBounds((int Column, int Row) cell) => new(cell.Column * CellWidth, cell.Row * CellHeight, CellWidth, CellHeight);

	protected override Size MeasureOverride(Size availableSize)
	{
		double width = 0;
		double height = 0;
		foreach (UIElement child in InternalChildren)
		{
			child.Measure(new Size(double.PositiveInfinity, double.PositiveInfinity));
			width = Math.Max(width, child.DesiredSize.Width);
			height = Math.Max(height, child.DesiredSize.Height);
		}
		CellWidth = width;
		CellHeight = height;
		Columns = width <= 0 || double.IsInfinity(availableSize.Width) ? Math.Max(1, InternalChildren.Count) : Math.Max(1, (int)Math.Floor((availableSize.Width + 0.01) / width));
		_cells.Clear();
		var used = new HashSet<(int, int)>();
		var auto = new List<UIElement>();
		int last = -1;
		foreach (UIElement child in InternalChildren)
		{
			if (child is FrameworkElement { DataContext: FenceItem item } && item.FreeColumn >= 0 && item.FreeColumn < Columns && item.FreeRow >= 0
					&& used.Add((item.FreeColumn, item.FreeRow)))
			{
				_cells[child] = (item.FreeColumn, item.FreeRow);
				last = Math.Max(last, item.FreeRow * Columns + item.FreeColumn);
			}
			else
			{
				auto.Add(child);
			}
		}
		int next = last + 1;
		foreach (var child in auto)
		{
			while (used.Contains((next % Columns, next / Columns)))
			{
				next++;
			}
			var cell = (next % Columns, next / Columns);
			used.Add(cell);
			_cells[child] = cell;
		}
		int rows = _cells.Count == 0 ? 0 : _cells.Values.Max(c => c.Row) + 1;
		double desiredWidth = double.IsInfinity(availableSize.Width) ? Columns * width : availableSize.Width;
		return new Size(desiredWidth, rows * height);
	}

	protected override Size ArrangeOverride(Size finalSize)
	{
		foreach (UIElement child in InternalChildren)
		{
			if (_cells.TryGetValue(child, out var cell))
			{
				var slot = CellBounds(cell);
				slot.Height = child.DesiredSize.Height;
				child.Arrange(slot);
			}
		}
		// 图标换了格子而面板大小没变时不会重画，五线谱开着就要求重画（重画只在下一次渲染，不会再触发排版）
		var rows = StaffDecoration.Rows(InternalChildren);
		if (StaffDecoration.GetContent(this) && !rows.SequenceEqual(_rows))
		{
			InvalidateVisual();
		}
		_rows = rows;
		return finalSize;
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
