using System.Windows;
using System.Windows.Controls;
using System.Windows.Threading;
using MyDesktop.Models;

namespace MyDesktop.Views;

/// <summary>
/// 自由摆放测试用的分区操作。落点和真实拖放一样由鼠标位置换算（TrackFreeCell），之后走松手时调用的同一组方法，只是不经过系统的拖放消息。
/// </summary>
internal partial class FenceWindow
{
	internal void OpenForFreeCells()
	{
		ApplyFonts();
		ApplyAppearance();
		Show();
		ApplyViewMode();
		RefreshAndLayout();
	}

	internal void RefreshAndLayout()
	{
		RefreshItems();
		UpdateLayout();
		Dispatcher.Invoke(() => { }, DispatcherPriority.Background);
		UpdateLayout();
	}

	/// <summary>
	/// 在分区里把图标拖到这一格。
	/// </summary>
	internal void DragInside(string name, int column, int row)
	{
		MoveToFreeCell([OrderKey(Shown(name)!)], Aim(column, row));
		RefreshAndLayout();
	}

	/// <summary>
	/// 把桌面上的图标拖进桌面分区的这一格，只改归属。
	/// </summary>
	internal void DropFromDesktop(string[] paths, int column, int row)
	{
		PlaceDropped(paths, -1, Aim(column, row));
		_manager.AssignToFence(this, paths);
		RefreshAndLayout();
	}

	/// <summary>
	/// 把别处的文件拖进映射分区的这一格，文件真的复制进映射的文件夹。
	/// </summary>
	internal void DropFiles(string[] paths, int column, int row)
	{
		PerformDrop(paths, DragDropEffects.Copy, -1, Aim(column, row));
		_refreshTimer.Stop();
		RefreshAndLayout();
	}

	/// <summary>
	/// 图标现在画在哪一格，没显示时为 null。
	/// </summary>
	internal (int Column, int Row)? CellOf(string name)
	{
		return Shown(name) is { } item && ItemsList.ItemContainerGenerator.ContainerFromItem(item) is UIElement container ? FreePanel.CellOf(container) : null;
	}

	internal int FreeColumns => FreePanel.Columns;

	/// <summary>
	/// 不滚动时能不能看到整个图标。
	/// </summary>
	internal bool InView(string name)
	{
		var viewer = FindDescendant<ScrollViewer>(ItemsList)!;
		viewer.ScrollToTop();
		UpdateLayout();
		return CellOf(name) is { } cell && (cell.Row + 1) * FreePanel.CellHeight <= viewer.ViewportHeight + 1;
	}

	FreeGridPanel FreePanel => FindDescendant<FreeGridPanel>(ItemsList)!;

	FenceItem? Shown(string name) => _items.FirstOrDefault(i => string.Equals(i.FileName, name, StringComparison.OrdinalIgnoreCase));

	(int Column, int Row)? Aim(int column, int row)
	{
		var panel = FreePanel;
		TrackFreeCell(panel.TranslatePoint(new Point(panel.CellWidth * (column + 0.5), panel.CellHeight * (row + 0.5)), ContentHost));
		var cell = _freeDropCell;
		_freeDropCell = null;
		InsertMarker.Visibility = Visibility.Collapsed;
		return cell;
	}
}
