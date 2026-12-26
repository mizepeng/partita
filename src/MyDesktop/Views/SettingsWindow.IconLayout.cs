using System.Windows;
using System.Windows.Controls;
using MyDesktop.Core;
using MyDesktop.Models;

namespace MyDesktop.Views;

internal partial class SettingsWindow
{
	void LoadIconLayout()
	{
		bool loading = _loading;
		_loading = true;
		var layout = Settings.DefaultIconLayout;
		var presets = Enum.GetValues<IconSizeMode>();
		var labels = presets.Select(s => s.DisplayName()).ToList();
		int index = Array.FindIndex(presets, s => s.ToDip() == layout.Size);
		if (index < 0)
		{
			index = labels.Count;
			labels.Add(L.CustomIconSize(layout.Size));
		}
		IconSizeBox.ItemsSource = labels;
		IconSizeBox.SelectedIndex = index;
		IconLayoutSummary.Text = L.IconLayoutSummary(layout);
		_loading = loading;
	}

	void IconSizeBox_SelectionChanged(object sender, SelectionChangedEventArgs e)
	{
		if (_loading || IconSizeBox.SelectedIndex < 0 || !Enum.IsDefined((IconSizeMode)IconSizeBox.SelectedIndex))
		{
			return;
		}
		var preset = (IconSizeMode)IconSizeBox.SelectedIndex;
		Settings.DefaultIconLayout = Settings.DefaultIconLayout with { Size = preset.ToDip() };
		LoadIconLayout();
		_manager.RefreshAllViewMode();
		_manager.SaveSoon();
	}

	void AdjustIconLayout_Click(object sender, RoutedEventArgs e)
	{
		IconLayoutDialog.Edit(_manager, owner: this);
		LoadIconLayout();
	}
}
