using System.Windows;
using System.Windows.Controls;
using System.Windows.Media;
using MyDesktop.Core;
using MyDesktop.Models;
using MyDesktop.Native;

namespace MyDesktop.Views;

internal partial class FenceWindow
{
	IconLayout? _iconPreview;
	double? _scrollBeforePreview;
	ListBoxItem? _expandedContainer;
	Panel? _expandedPanel;
	bool _locateExpandedName;

	// 展开名称画在 Canvas 上，不参与格子测量。只在图标视图有展开项时跟踪，换行、字号或间距变化后重新计算。
	void TrackExpandedIconName(bool selectionChanged = false)
	{
		ItemsList.LayoutUpdated -= UpdateExpandedExtent;
		_expandedContainer = null;
		// 方向键和 End 先把焦点移到普通格子，之后才改变选中项。新展开的名称需要再定位一次。
		_locateExpandedName = selectionChanged && _pressedItem == null && !_rubberBand && ItemsList.IsKeyboardFocusWithin;
		if (_expandedName != null && Model.View == FenceView.Icons)
		{
			if (ItemsList.IsVisible)
			{
				ItemsList.LayoutUpdated += UpdateExpandedExtent;
			}
		}
		else if (_expandedPanel != null)
		{
			_expandedPanel.ClearValue(MinHeightProperty);
			_expandedPanel = null;
		}
	}

	void UpdateExpandedExtent(object? sender, EventArgs e)
	{
		if (_expandedName == null || Model.View != FenceView.Icons || !ItemsList.IsVisible)
		{
			return;
		}
		if (_expandedContainer is not { IsVisible: true } || _expandedContainer.DataContext != _expandedName)
		{
			_expandedContainer = ItemsList.ItemContainerGenerator.ContainerFromItem(_expandedName) as ListBoxItem;
		}
		if (_expandedContainer is not { IsVisible: true } item || VisualTreeHelper.GetParent(item) is not Panel panel || panel is not (StaffWrapPanel or FreeGridPanel))
		{
			return;
		}
		_expandedPanel = panel;
		// 只延长滚动范围，不拉高格子，避免后续图标、吸附和拖放位置跟着变动。
		var expanded = ExpandedBorder(item);
		double bottom = expanded == null ? 0 : VisualTreeHelper.GetOffset(item).Y + expanded.ActualHeight + item.Margin.Bottom;
		if (panel.MinHeight != bottom)
		{
			panel.MinHeight = bottom;
		}
		if (_locateExpandedName)
		{
			_locateExpandedName = false;
			if (item.IsKeyboardFocusWithin && expanded != null && !_menuOpen)
			{
				BringExpandedNameIntoView(expanded);
			}
		}
	}

	static Border? ExpandedBorder(ListBoxItem item) =>
			item.Template?.FindName("ExpandedBd", item) is Border { IsVisible: true } border && border.ActualHeight > item.ActualHeight ? border : null;

	// 键盘定位时让展开层和原格子在同一次排版里滚入视口，避免获取右键菜单锚点后图标再移动。鼠标点选不主动挪动图标。
	void ShowExpandedIconName(object sender, RequestBringIntoViewEventArgs e)
	{
		if (Model.View != FenceView.Icons || _pressedItem != null || _menuOpen || e.TargetObject is not ListBoxItem item
				|| _expandedName == null || item.DataContext != _expandedName || ExpandedBorder(item) is not { } expanded)
		{
			return;
		}
		_locateExpandedName = false;
		BringExpandedNameIntoView(expanded);
	}

	void BringExpandedNameIntoView(Border expanded)
	{
		// 整个展开项超过一屏时优先显示名称，用户仍能滚回上方查看图标。
		_scroller ??= FindDescendant<ScrollViewer>(ItemsList);
		if (expanded.ActualHeight > _scroller?.ViewportHeight && FindDescendant<TextBlock>(expanded) is { } name)
		{
			name.BringIntoView();
		}
		else
		{
			expanded.BringIntoView();
		}
	}

	List<ExtraMenuItem> ViewMenuItems()
	{
		bool icons = Model.View == FenceView.Icons;
		int dip = EffectiveIconLayout.Size;
		var view = Enum.GetValues<IconSizeMode>()
				.Select(size => new ExtraMenuItem(size.DisplayName(), () => SetView(FenceView.Icons, size), Checked: icons && dip == size.ToDip(), Radio: true))
				.ToList();
		if (IconLayout.NearestPreset(dip).ToDip() != dip)
		{
			view.Add(new(L.CustomIconSize(dip), () => SetView(FenceView.Icons), Checked: icons, Radio: true));
		}
		view.Add(new(L.MenuList, () => SetView(FenceView.List), Checked: Model.View == FenceView.List, Radio: true));
		view.Add(new(L.MenuDetails, () => SetView(FenceView.Details), Checked: Model.View == FenceView.Details, Radio: true));
		view.Add(ExtraMenuItem.Separator);
		view.Add(new(L.AdjustIconLayout, () => IconLayoutDialog.Edit(_manager, this), Enabled: icons));
		view.Add(new(L.MenuIconLayoutFollowGlobal, () =>
		{
			Model.IconOptions = default;
			SetView(Model.View);
		}, Checked: Model.IconOptions == default));
		return view;
	}

	void SetView(FenceView view, IconSizeMode? size = null)
	{
		Model.View = view;
		if (size.HasValue)
		{
			Model.IconOptions = Model.IconOptions with { Size = size.Value.ToDip() };
		}
		ApplyViewMode();
		_manager.SaveSoon();
	}

	/// <summary>
	/// 预览只调整实际模板的布局。Shell 请求仍按已保存的大小发出，避免拖动时每经过一个尺寸就重载所有图标。
	/// </summary>
	internal void PreviewIconLayout(IconLayout layout)
	{
		if (Model.View != FenceView.Icons || layout == (_iconPreview ?? EffectiveIconLayout))
		{
			return;
		}
		_scroller ??= FindDescendant<ScrollViewer>(ItemsList);
		_scrollBeforePreview ??= _scroller?.VerticalOffset;
		_iconPreview = layout;
		UpdateIconLayout();
	}

	internal void EndIconPreview(bool accepted)
	{
		if (_iconPreview == null)
		{
			return;
		}
		_iconPreview = null;
		UpdateIconLayout();
		if (accepted)
		{
			foreach (var item in _items)
			{
				RequestIcon(item);
			}
		}
		else if (_scrollBeforePreview is double offset)
		{
			_scroller?.ScrollToVerticalOffset(offset);
		}
		_scrollBeforePreview = null;
	}

	void UpdateIconLayout()
	{
		if (Model.View != FenceView.Icons)
		{
			return;
		}
		var layout = _iconPreview ?? EffectiveIconLayout;
		double width = layout.ContentWidth(ShowIconNames, FontSize);
		if (_scroller?.ViewportWidth is > 0 and var viewport)
		{
			// 单列也放不下时先收窄名称和留白，再缩小图片。两侧各有外边距 1、边框 1、内边距 3，分别给像素取整留足位置。
			double scale = ScaleFactor;
			double side = (2 * Math.Round(scale) + Math.Ceiling(3 * scale)) / scale;
			width = Math.Min(width, Math.Max(1, viewport - 2 * side));
		}
		SetResource("CellWidth", width);
		bool resized = SetResource("IconSize", Math.Min(layout.Size, width));
		SetResource("IconImageMargin", layout.ImageMargin(ShowIconNames));
		bool padded = SetResource("IconCellPadding", layout.Padding);
		// 单行且格宽不变时，行坐标也不会变，但谱线的中心和线距仍要跟随图标。
		if ((resized || padded) && Settings.StaffBehindIcons && ItemsList.ItemContainerGenerator.ContainerFromIndex(0) is ListBoxItem item
				&& VisualTreeHelper.GetParent(item) is Panel panel)
		{
			panel.InvalidateVisual();
		}

		bool SetResource(string key, object value)
		{
			if (Equals(Resources[key], value))
			{
				return false;
			}
			Resources[key] = value;
			return true;
		}
	}
}
