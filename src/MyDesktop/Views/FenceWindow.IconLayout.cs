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
