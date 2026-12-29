using System.Windows;
using System.Windows.Controls;
using System.Windows.Controls.Primitives;
using System.Windows.Media;
using MyDesktop.Core;
using MyDesktop.Models;
using MyDesktop.Services;
using static MyDesktop.Services.FenceManager;

namespace MyDesktop.Views;

internal partial class SettingsWindow
{
	// 只初始化外观入口需要的控件，不加载注册表、搜索服务或检查更新。
	internal SettingsWindow(FenceManager manager, SettingsPage page)
	{
		_manager = manager;
		InitializeComponent();
		_rules = [];
		_restartReasons = [];
		ShowPage(page);
		_loading = false;
	}

	internal void CheckIconPresets()
	{
		Settings.DefaultIconLayout = new(33, 48, 170);
		LoadIconLayout();
		Width = MinWidth;
		ShowActivated = false;
		Show();
		IconLayoutCard.BringIntoView();
		UpdateLayout();
		CaptureLayout(IconLayoutCard, "settings");
		Check(IconLayoutSummary.ActualHeight < IconLayoutSummary.FontSize * 2, "最窄窗口里的间距摘要应排在一行");
		Hide();
		Check(IconSizeBox.Items.Count == 5 && IconSizeBox.SelectedIndex == 4, "自定义大小回显");
		IconSizeBox.SelectedIndex = 0;
		Check(IconSizeBox.Items.Count == 4 && Settings.DefaultIconLayout == new IconLayout(32, 48, 170), "快捷预设只改大小");
	}
}

internal partial class FenceWindow
{
	internal void LoadLayoutItems()
	{
		ApplyFonts();
		ApplyAppearance();
		ApplyViewMode();
		EmptyHint.Visibility = Visibility.Collapsed;
		for (int i = 0; i < 12; i++)
		{
			string name = (i % 3) switch { 0 => "图", 1 => "很长的中文名称和英文名称混排 2026.txt", _ => "LongFileNameWithoutAnySpaces123456789.txt" };
			var key = Path.Combine(AppPaths.DataDir, $"{i}.txt");
			File.WriteAllText(key, name);
			var item = FenceItem.Create(new DesktopEntry(key, name, false, false, default));
			item.Icon = new DrawingImage(new GeometryDrawing(Brushes.Blue, null, new RectangleGeometry(new Rect(0, 0, 48, 48))));
			_items.Add(item);
		}
	}

	ListBoxItem Container(int i) => (ListBoxItem)ItemsList.ItemContainerGenerator.ContainerFromIndex(i);
	Image TestImage(int i) => ItemOps.FindChild<Image>(Container(i), "IconImage")!;

	internal void CheckLayoutGrid()
	{
		void Refresh()
		{
			ApplyViewMode();
			UpdateLayout();
			Dispatcher.Invoke(() => { }, System.Windows.Threading.DispatcherPriority.Background);
			UpdateLayout();
		}

		Refresh();
		var original = LayoutInformation.GetLayoutSlot(Container(0));
		CaptureLayout((FrameworkElement)Content, "standard");
		Check((double)Resources["IconSize"] == 48 && (double)Resources["CellWidth"] == 92, "默认中等图标");
		Check(Container(0).Padding == new Thickness(3, 5, 3, 4), "默认容器边距");
		var wrap = FindDescendant<StaffWrapPanel>(ItemsList)!;
		var gutter = wrap.TranslatePoint(new Point(original.Width * 0.2, original.Bottom - 2), ContentHost);
		Check(GetInsertIndex(gutter, out var marker) == 0 && marker.HasValue, "长短名称混排时的行内留白落点");
		var normalGrid = GridSizes();
		Check(Math.Abs(normalGrid.Widths[1] - normalGrid.Widths[0] - original.Width * ScaleFactor) < 1, "普通视图整列吸附");
		foreach (bool free in new[] { false, true })
		{
			Model.FreeLayout = free;
			foreach (bool names in new[] { true, false })
			{
				Model.ShowIconNames = names;
				foreach (var layout in new IconLayout[] { new(24, 0, 0), new(43, 47, 63), new(96, 200, 300), IconLayout.Default })
				{
					Model.IconOptions = layout.Options;
					Refresh();
					var image = TestImage(0);
					Check(Math.Abs(image.ActualWidth - layout.Size) < 1 && image.ActualWidth == image.ActualHeight, $"图像尺寸 {layout} {image.RenderSize}");
					Check(Container(0).Padding == layout.Padding && TestImage(0).Margin == layout.ImageMargin(names), "图标和容器边距");
					Check(_items.All(item => item.IconPixelSize == Math.Round(layout.Size * ScaleFactor)), "按屏幕 DPI 加载");
					var rectangles = new List<Rect>();
					for (int i = 0; i < _items.Count; i++)
					{
						var cell = Container(i);
						var rect = cell.TransformToAncestor(ItemsList).TransformBounds(new Rect(cell.RenderSize));
						Check(rectangles.All(r => !r.IntersectsWith(rect)), "图标容器重叠");
						rectangles.Add(rect);
						var label = ItemOps.FindChild<TextBlock>(cell, "NameText")!;
						Check(names == (label.Visibility == Visibility.Visible) && label.ActualHeight <= label.MaxHeight + 1, "名称显隐和两行高度");
					}
					if (layout.Size == 24)
					{
						Check(rectangles[0].Width < original.Width && rectangles[1].Height < original.Height, "紧凑布局确实变小");
					}
				}
			}
			Width = 120;
			Model.ShowIconNames = true;
			Model.IconOptions = new(96, 200, 300);
			Refresh();
			var viewer = FindDescendant<ScrollViewer>(ItemsList)!;
			Check(Container(0).ActualWidth <= viewer.ViewportWidth + 0.1, $"窄分区裁切 {Container(0).ActualWidth}/{viewer.ViewportWidth}");
			Width = 430;
			Refresh();
			Check((double)Resources["CellWidth"] == 184, "变宽后恢复留白");
		}

		string first = OrderKey(_items[0]);
		string second = OrderKey(_items[1]);
		Model.FreeCells = [new() { Key = first, Column = 5, Row = 2 }, new() { Key = second, Column = 1, Row = 3 }];
		Model.IconOptions = new(27, 10, 20);
		ApplyFreeCells(_items);
		Refresh();
		var panel = FindDescendant<FreeGridPanel>(ItemsList)!;
		Check(panel.CellOf(Container(0)) == (5, 2), "保存的行列");
		var grid = GridSizes();
		Check(grid.Heights.Count > 1 && Math.Abs(grid.Heights[1] - grid.Heights[0] - panel.CellHeight * ScaleFactor) < 1, "空行吸附");
		Check(grid.Widths.Count > 1 && Math.Abs(grid.Widths[1] - grid.Widths[0] - panel.CellWidth * ScaleFactor) < 1, "整列吸附");
		TrackFreeCell(panel.TranslatePoint(new Point(panel.CellWidth * 2.4, panel.CellHeight * 1.4), ContentHost));
		Check(_freeDropCell == (2, 1), "拖放标记");
		Check(Math.Abs(InsertMarker.Width + 2 - panel.CellWidth) < 0.01 && Math.Abs(InsertMarker.Height + 2 - panel.CellHeight) < 0.01, "拖放标记大小");
		Check(panel.CellAt(new Point(-10, -10)) == (0, 0) && panel.CellAt(new Point(2000, 0)) == (panel.Columns - 1, 0), "落点限制到可用列");
		InsertMarker.Visibility = Visibility.Collapsed;
		Model.IconOptions = new(96, 200, 0);
		Refresh();
		Check(panel.CellOf(Container(0)) != (5, 2), "宽度不足时暂排");
		MoveToFreeCell([second], (0, 1));
		Check(Model.FreeCells.Any(c => c.Key == first && c.Column == 5 && c.Row == 2), "移动其他项目保留原列");
		foreach (var view in new[] { FenceView.List, FenceView.Details })
		{
			SetView(view);
			ApplyFreeCells(_items);
			Refresh();
			Check(TestImage(0).Width == 20 && Container(0).Padding == new Thickness(4, 3, 4, 3), "列表和详细信息");
			Check(_items[0].FreeColumn == -1, "不在图标视图中暂时清除");
			Model.IconOptions = new(27, 10, 20);
			if (view == FenceView.List)
			{
				SetView(FenceView.Icons, IconSizeMode.Small);
				Check(Model.IconOptions == new IconLayoutOptions(32, 10, 20), "单分区快捷预设保留间距");
			}
			else
			{
				SetFreeLayout();
				Check(Model.IconOptions == new IconLayoutOptions(27, 10, 20), "自由摆放入口保留自定义尺寸");
			}
			Refresh();
			Check(FindDescendant<FreeGridPanel>(ItemsList)!.CellOf(Container(0)) == (5, 2), "切换后恢复格子");
		}
		if (Model.IsPortal)
		{
			_filter = "txt";
			UpdateItemsPanel();
			ApplyFreeCells(_items);
			Refresh();
			Check(FindDescendant<StaffWrapPanel>(ItemsList) != null, "筛选后临时排紧");
			_filter = string.Empty;
			Refresh();
			Check(FindDescendant<FreeGridPanel>(ItemsList)!.CellOf(Container(0)) == (5, 2), "清除筛选后还原位置");
		}
		Check(ViewMenuItems().Single(m => m.Radio && m.Checked).Text == L.CustomIconSize(27), "查看菜单显示自定义大小");
		ViewMenuItems().Single(m => m.Text == L.MenuList).Action!();
		Check(!ViewMenuItems().Single(m => m.Text == L.AdjustIconLayout).Enabled, "列表不调节图标布局");
		ViewMenuItems().Single(m => m.Text == L.CustomIconSize(27)).Action!();
		Check(Model.View == FenceView.Icons && Model.IconOptions == new IconLayoutOptions(27, 10, 20), "从列表切回自定义大小");
		ViewMenuItems().Single(m => m.Text == L.MenuIconLayoutFollowGlobal).Action!();
		Check(Model.IconOptions == default && ViewMenuItems().Last().Checked, "图标布局全部跟随全局");
		Model.FreeLayout = false;
		Model.FreeCells = [];
		Model.ShowIconNames = null;
		Refresh();
	}

	// 在独立视觉树中模拟多种缩放，使用实际图标模板和容器，不更改显示器设置。
	internal void CheckLayoutDpi()
	{
		foreach (double scale in new[] { 1, 1.25, 1.5, 1.75, 2, 2.25 })
		{
			foreach (bool free in new[] { false, true })
			{
				var list = new ListBox
				{
					UseLayoutRounding = true,
					FontSize = 36,
					Style = ItemsList.Style,
					ItemTemplate = ItemsList.ItemTemplate,
					ItemContainerStyle = ItemsList.ItemContainerStyle,
					ItemsPanel = (ItemsPanelTemplate)Resources[free ? "FreePanel" : "IconsPanel"],
					ItemsSource = _items,
				};
				VisualTreeHelper.SetRootDpi(list, new DpiScale(scale, scale));
				TextShadow.SetUseGdi(list, true);
				var layout = new IconLayout(25, 0, 23);
				list.Resources["IconSize"] = (double)layout.Size;
				list.Resources["CellWidth"] = layout.ContentWidth(true, list.FontSize);
				list.Resources["IconCellPadding"] = layout.Padding;
				list.Resources["IconImageMargin"] = layout.ImageMargin(true);
				list.Resources["NameMaxHeight"] = Math.Ceiling(list.FontFamily.LineSpacing * list.FontSize * 2) + 2;
				list.Resources["IconNameVisibility"] = Visibility.Visible;
				list.Measure(new Size(340, 280));
				list.Arrange(new Rect(0, 0, 340, 280));
				list.UpdateLayout();
				var rects = new List<Rect>();
				for (int i = 0; i < _items.Count; i++)
				{
					var cell = (ListBoxItem)list.ItemContainerGenerator.ContainerFromIndex(i);
					var rect = cell.TransformToAncestor(list).TransformBounds(new Rect(cell.RenderSize));
					var image = ItemOps.FindChild<Image>(cell, "IconImage")!;
					var label = ItemOps.FindChild<TextBlock>(cell, "NameText")!;
					Check(VisualTreeHelper.GetDpi(image).DpiScaleX == scale && Math.Abs(image.ActualWidth * scale - Math.Round(25 * scale)) <= 1, $"缩放 {scale}");
					Check(label.ActualHeight > 0 && label.ActualHeight <= label.MaxHeight + 1 && label.ActualWidth <= rect.Width, $"大字号换行 {scale}");
					Check(rects.All(r => !r.IntersectsWith(rect)) && rect.Right <= 340, $"缩放后格子重叠或越界 {scale}");
					rects.Add(rect);
				}
			}
		}
	}
}
