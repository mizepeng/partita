using System.Windows;
using MyDesktop.Core;
using MyDesktop.Models;
using MyDesktop.Native;
using MyDesktop.Services;
using static MyDesktop.Native.NativeMethods;

namespace MyDesktop.Views;

/// <summary>
/// 分区和全局共用调节窗口。关闭前配置始终保持原样，自动保存和导出也不会写入预览值。
/// </summary>
internal partial class IconLayoutDialog : Window
{
	readonly FenceManager _manager;
	readonly FenceWindow? _zone;
	bool _loading = true;

	IconLayoutDialog(FenceManager manager, FenceWindow? zone)
	{
		_manager = manager;
		_zone = zone;
		InitializeComponent();
		manager.SettingsAppearance.Attach(this);
		var (work, scale) = GetMonitorWorkArea(MonitorFromPoint(NativeMethods.GetCursorPos(), MONITOR_DEFAULTTONEAREST));
		MaxHeight = work.Height / scale;
		Title = zone == null ? L.IconLayoutGlobalTitle : L.IconLayoutZoneTitle;
		ScopeHint.Text = zone == null ? L.IconLayoutGlobalHint : L.IconLayoutZoneHint;
		UseGlobalSize.Visibility = UseGlobalHorizontal.Visibility = UseGlobalVertical.Visibility = zone == null ? Visibility.Collapsed : Visibility.Visible;
		IconSizeSlider.Maximum = IconLayout.MaxSize;
		IconSizeSlider.Minimum = IconLayout.MinSize;
		HorizontalSpacingSlider.Maximum = IconLayout.MaxHorizontal;
		VerticalSpacingSlider.Maximum = IconLayout.MaxVertical;
		LoadOptions(zone?.Model.IconOptions ?? manager.Settings.DefaultIconLayout.Options);
		Loaded += (_, _) => IconSizeSlider.Focus();
	}

	public static void Edit(FenceManager manager, FenceWindow? zone = null, SettingsWindow? owner = null)
	{
		var dialog = new IconLayoutDialog(manager, zone) { Owner = owner };
		bool accepted = false;
		try
		{
			if (dialog.ShowDialog() != true)
			{
				return;
			}
			if (zone == null)
			{
				manager.Settings.DefaultIconLayout = dialog.Options.Resolve(IconLayout.Default);
			}
			else
			{
				zone.Model.IconOptions = dialog.Options;
			}
			accepted = true;
			manager.SaveSoon();
		}
		finally
		{
			foreach (var window in manager.Windows)
			{
				window.EndIconPreview(accepted);
			}
		}
	}

	IconLayoutOptions Options => new(
			UseGlobalSize.IsChecked == true ? null : (int)IconSizeSlider.Value,
			UseGlobalHorizontal.IsChecked == true ? null : (int)HorizontalSpacingSlider.Value,
			UseGlobalVertical.IsChecked == true ? null : (int)VerticalSpacingSlider.Value);

	void LoadOptions(IconLayoutOptions options)
	{
		_loading = true;
		var layout = options.Resolve(_manager.Settings.DefaultIconLayout);
		UseGlobalSize.IsChecked = options.Size == null;
		UseGlobalHorizontal.IsChecked = options.Horizontal == null;
		UseGlobalVertical.IsChecked = options.Vertical == null;
		IconSizeSlider.Value = layout.Size;
		HorizontalSpacingSlider.Value = layout.Horizontal;
		VerticalSpacingSlider.Value = layout.Vertical;
		UpdateLabels(layout);
		_loading = false;
	}

	void UpdateLabels(IconLayout layout)
	{
		SizeValue.Text = L.IconSizeValue(layout.Size);
		HorizontalValue.Text = L.IconSpacingValue(layout.Horizontal);
		VerticalValue.Text = L.IconSpacingValue(layout.Vertical);
	}

	void LayoutSlider_Changed(object sender, RoutedPropertyChangedEventArgs<double> e)
	{
		if (_loading)
		{
			return;
		}
		var follow = sender == IconSizeSlider ? UseGlobalSize : sender == HorizontalSpacingSlider ? UseGlobalHorizontal : UseGlobalVertical;
		follow.IsChecked = false;
		Preview();
	}

	void FollowGlobal_Click(object sender, RoutedEventArgs e)
	{
		LoadOptions(Options);
		Preview();
	}

	void ResetLayout_Click(object sender, RoutedEventArgs e)
	{
		LoadOptions(_zone == null ? IconLayout.Default.Options : default);
		Preview();
	}

	void Preview()
	{
		var layout = Options.Resolve(_manager.Settings.DefaultIconLayout);
		UpdateLabels(layout);
		if (_zone != null)
		{
			_zone.PreviewIconLayout(layout);
			return;
		}
		foreach (var window in _manager.Windows)
		{
			window.PreviewIconLayout(window.Model.IconOptions.Resolve(layout));
		}
	}

	void AcceptLayout_Click(object sender, RoutedEventArgs e) => DialogResult = true;
}
