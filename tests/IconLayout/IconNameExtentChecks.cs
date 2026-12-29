using System.ComponentModel;
using System.Windows;
using System.Windows.Controls;
using System.Windows.Controls.Primitives;
using System.Windows.Input;
using System.Windows.Media;
using System.Windows.Threading;
using MyDesktop.Core;
using MyDesktop.Models;
using static MyDesktop.Services.FenceManager;

namespace MyDesktop.Views;

internal partial class FenceWindow
{
	// 只在独立测试窗口上变更 WPF 根视觉的 DPI，不操作系统显示设置。
	internal void CheckIconNameExtent()
	{
		const string longName = "第二项名称很长，需要分成多行才能显示全部文字和结尾标记";
		void Layout()
		{
			UpdateLayout();
			Dispatcher.Invoke(() => { }, DispatcherPriority.Background);
			UpdateLayout();
		}
		void Populate(string name)
		{
			_items.Clear();
			foreach (var text in new[] { "第一项", name })
			{
				var key = Path.Combine(AppPaths.DataDir, $"{_items.Count}.txt");
				var item = FenceItem.Create(new DesktopEntry(key, text, false, false, default));
				item.Icon = new DrawingImage(new GeometryDrawing(Brushes.SkyBlue, null, new RectangleGeometry(new Rect(0, 0, 48, 48), 6, 6)));
				item.IconPixelSize = (int)Math.Round(IconDip * ScaleFactor);
				_items.Add(item);
			}
		}

		Settings.DefaultIconLayout = IconLayout.Default;
		Model.ShowIconNames = true;
		EmptyHint.Visibility = Visibility.Collapsed;
		UpdateTitle();
		ApplyAppearance();
		ApplyViewMode();
		Show();
		Layout();
		var scroll = FindDescendant<ScrollViewer>(ItemsList)!;
		var viewport = FindDescendant<ScrollContentPresenter>(scroll)!;
		Rect Label()
		{
			var cell = Container(1);
			var text = _items[1].IsNameExpanded
					? FindDescendant<TextBlock>(ItemOps.FindChild<StackPanel>(cell, "ExpandedIconView")!)!
					: ItemOps.FindChild<TextBlock>(cell, "NameText")!;
			Check(text.IsVisible && text.ActualHeight > 0, "第二项名称应有实际尺寸");
			return text.TransformToAncestor(viewport).TransformBounds(new Rect(text.RenderSize));
		}

		foreach (double scale in new[] { 1, 1.25, 1.5, 1.75, 2, 2.25 })
		{
			VisualTreeHelper.SetRootDpi(this, new DpiScale(scale, scale));
			// 排版取整会在多次改变根 DPI 时累积。按同一窗口尺寸重新排版再比较选中前后的吸附位置。
			Width = 160;
			Height = 230;
			Layout();
			Width = 150;
			Height = 218;
			Layout();
			foreach (bool free in new[] { false, true })
			foreach (int font in new[] { 9, 12, 16 })
			foreach (int spacing in new[] { 100, 200, 300 })
			foreach (string name in new[] { "第二项", "第二项名称共十个文字", longName })
			{
				var id = $"{scale} / {free} / {font} / {spacing} / {name}";
				Model.FreeLayout = free;
				Model.IconOptions = new(48, 100, spacing);
				Settings.FenceFontSize = font;
				ApplyFonts();
				Populate(name);
				ApplyViewMode();
				scroll.ScrollToTop();
				Layout();
				Check(VisualTreeHelper.GetDpi(viewport).DpiScaleX == scale, id);
				var slot = LayoutInformation.GetLayoutSlot(Container(1));
				var extent = scroll.ExtentHeight;
				var grid = GridSizes();
				scroll.ScrollToBottom();
				Layout();
				Check(Label().Bottom <= scroll.ViewportHeight + 0.01, $"未展开时滚到底 {id}");
				scroll.ScrollToTop();
				Layout();
				ItemsList.SelectedIndex = 1;
				Layout();
				var selected = GridSizes();
				Check(slot == LayoutInformation.GetLayoutSlot(Container(1)), $"选中后不应改变格子 {id}");
				Check(grid.Widths.SequenceEqual(selected.Widths) && grid.Heights.SequenceEqual(selected.Heights), $"选中后不应改变吸附 {id}");
				ItemsList.ScrollIntoView(_items[1]);
				Layout();
				var label = Label();
				Check(label.Height > scroll.ViewportHeight || (label.Top >= -0.01 && label.Bottom <= scroll.ViewportHeight + 0.01), $"定位展开名称 {id} {label}");
				scroll.ScrollToBottom();
				Layout();
				Check(Label().Bottom <= scroll.ViewportHeight + 0.01, $"展开后滚到底 {id}");
				ItemsList.UnselectAll();
				Layout();
				Check(scroll.ExtentHeight == extent, $"取消选中后回收额外空间 {id}");
			}
		}

		Settings.FenceFontSize = 12;
		ApplyFonts();
		VisualTreeHelper.SetRootDpi(this, new DpiScale(1.5, 1.5));
		Height = 148;
		Layout();
		foreach (bool free in new[] { false, true })
		{
			Model.FreeLayout = free;
			Model.IconOptions = new(48, 100, 300);
			Populate(longName);
			ApplyViewMode();
			Layout();
			double original = scroll.ExtentHeight;
			ItemsList.SelectedIndex = 1;
			Layout();
			// 联测版 Shift+F10 先定位选中项并同步排版，随后读取锚点、打开菜单。这里只模拟定位和菜单期间的排版。
			scroll.ScrollToTop();
			Layout();
			ItemsList.ScrollIntoView(_items[1]);
			ItemsList.UpdateLayout();
			double anchor = TestImage(1).TranslatePoint(new Point(), viewport).Y;
			_menuOpen = true;
			Layout();
			_menuOpen = false;
			Layout();
			Check(Math.Abs(TestImage(1).TranslatePoint(new Point(), viewport).Y - anchor) < 0.01, "读取键盘菜单锚点后不应追加滚动");
			scroll.ScrollToBottom();
			Layout();
			double offset = scroll.VerticalOffset;
			Check(scroll.ExtentHeight > original, "展开末行长名称应增加滚动范围");
			var panel = (Panel)VisualTreeHelper.GetParent(Container(1));
			int changes = 0;
			var property = DependencyPropertyDescriptor.FromProperty(MinHeightProperty, typeof(Panel));
			EventHandler count = (_, _) => changes++;
			property.AddValueChanged(panel, count);
			for (int i = 0; i < 16; i++)
			{
				scroll.ScrollToVerticalOffset(i % 2 == 0 ? 0 : offset);
				Layout();
			}
			property.RemoveValueChanged(panel, count);
			Check(changes == 0, "反复滚动不应重写面板高度");
			foreach (var preview in new IconLayout[] { new(48, 100, 100), new(24, 200, 0) })
			{
				PreviewIconLayout(preview);
				Layout();
				Check(scroll.VerticalOffset < offset, "预览后原偏移应超出范围");
				EndIconPreview(false);
				Layout();
				Check(Math.Abs(scroll.VerticalOffset - offset) < 0.01, $"取消预览时恢复尾部位置 {scroll.VerticalOffset} / {offset}");
			}
			PreviewIconLayout(new(48, 100, 100));
			Layout();
			scroll.ScrollToBottom();
			Layout();
			Check(Label().Bottom <= scroll.ViewportHeight + 0.01, "间距预览中应能滚到末行");
			Model.IconOptions = new(48, 100, 100);
			EndIconPreview(true);
			Layout();
			PreviewIconLayout(new(48, 100, 300));
			Layout();
			scroll.ScrollToBottom();
			Layout();
			Check(Label().Bottom <= scroll.ViewportHeight + 0.01, "300% 间距预览中应能滚到末行");
			Model.IconOptions = new(48, 100, 300);
			EndIconPreview(true);
			Layout();
			scroll.ScrollToBottom();
			Layout();
			Check(Label().Bottom <= scroll.ViewportHeight + 0.01, "确认间距后应能滚到末行");
			ItemsList.SelectedIndex = 0;
			Layout();
			Check(scroll.ExtentHeight == original, "改选短名称时回收额外空间");
			scroll.ScrollToTop();
			// 设置选中项不会同时移动键盘焦点。先让测试窗口中的第一项获得焦点，避免上一轮的焦点仍在末项。
			Container(0).Focus();
			Layout();
			Check(Container(0).IsKeyboardFocusWithin, "End 前焦点应位于第一项");
			// 仅在测试控件树中派发 WPF 路由事件。
			Container(0).RaiseEvent(new KeyEventArgs(Keyboard.PrimaryDevice, PresentationSource.FromVisual(ItemsList), Environment.TickCount, Key.End)
			{
				RoutedEvent = Keyboard.KeyDownEvent,
			});
			Layout();
			Check(ItemsList.SelectedIndex == 1 && Label().Bottom <= scroll.ViewportHeight + 0.01, $"End 定位 {free} {ItemsList.SelectedIndex} {Keyboard.Modifiers}");
			ItemsList.SelectedIndex = 0;
			scroll.ScrollToTop();
			Layout();
			ItemsList.SelectedIndex = 1;
			ItemsList.ScrollIntoView(_items[1]);
			Layout();
			Check(Label().Bottom <= scroll.ViewportHeight + 0.01, "同一轮选中并定位时应带入完整名称");
			Model.FreeLayout = !free;
			ApplyViewMode();
			Layout();
			scroll.ScrollToBottom();
			Layout();
			Check(Label().Bottom <= scroll.ViewportHeight + 0.01, "切换布局应重新确定滚动范围");
			SetView(FenceView.List);
			Layout();
			Check(scroll.ScrollableHeight == 0, "切到列表后不留空白");
			SetView(FenceView.Icons);
			Layout();
			Model.ShowIconNames = false;
			ApplyViewMode();
			Layout();
			Check(scroll.ExtentHeight < original, "隐藏名称时回收额外空间");
			Model.ShowIconNames = true;
			ItemsList.UnselectAll();
			Populate("An extremely long English file name with many words and a visible suffix for testing the bottom of a very small icon view.txt");
			ApplyViewMode();
			ItemsList.SelectedIndex = 1;
			Layout();
			scroll.ScrollToBottom();
			Layout();
			Check(Label().Height > scroll.ViewportHeight && Label().Bottom <= scroll.ViewportHeight + 0.01, "名称比视口高时仍能滚到底");
			ItemsList.UnselectAll();
		}
	}
}
