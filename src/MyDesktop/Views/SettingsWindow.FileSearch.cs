using System.Windows;
using MyDesktop.Core;
using MyDesktop.Services;

namespace MyDesktop.Views;

internal partial class SettingsWindow
{
	CancellationTokenSource? _fileScan;

	void LoadFileSearch()
	{
		SearchAutoRadio.IsChecked = Settings.FileSearchTool == FileSearch.Auto;
		SearchEverythingRadio.IsChecked = Settings.FileSearchTool == FileSearch.Everything;
		SearchListaryRadio.IsChecked = Settings.FileSearchTool == FileSearch.Listary;
		SearchDesktopRadio.IsChecked = FileSearch.Choices(Settings.FileSearchTool).Length == 0;
		if (IsLoaded)
		{
			RefreshFileSearch();
		}
	}

	void SearchTool_Click(object sender, RoutedEventArgs e)
	{
		Settings.FileSearchTool = sender == SearchAutoRadio ? FileSearch.Auto
				: sender == SearchEverythingRadio ? FileSearch.Everything
				: sender == SearchListaryRadio ? FileSearch.Listary : FileSearch.Desktop;
		_manager.RefreshPeekSearch();
		_manager.SaveSoon();
		RefreshFileSearch();
	}

	void RefreshFileSearch_Click(object sender, RoutedEventArgs e) => RefreshFileSearch();

	internal async void RefreshFileSearch()
	{
		_fileScan?.Cancel();
		using var scan = new CancellationTokenSource(TimeSpan.FromSeconds(5));
		_fileScan = scan;
		var token = scan.Token;
		SearchActual.Text = "";
		try
		{
			var paths = _manager.ProtectedSearchPaths();
			var states = await Task.Run(() => (Everything: FileSearch.Detect(FileSearch.Everything, true, token),
					Listary: FileSearch.Detect(FileSearch.Listary, true, token), Safe: SearchProtection.Create(paths, token) != null), token).WaitAsync(token);
			if (_fileScan != scan || !IsLoaded)
			{
				return;
			}
			SearchEverythingStatus.Text = states.Everything.Status;
			SearchListaryStatus.Text = states.Listary.Status;
			var selected = FileSearch.Choices(Settings.FileSearchTool).Select(tool => tool == FileSearch.Everything ? states.Everything : states.Listary)
					.FirstOrDefault(state => state.Endpoint != null)?.Endpoint;
			SearchActual.Text = FileSearch.Choices(Settings.FileSearchTool).Length == 0 ? L.SearchDesktopFallback
					: Settings.PrivacyMode ? L.SearchPrivacyPaused : !states.Safe ? L.SearchScopePaused
					: selected == null ? L.SearchDesktopFallback : L.SearchCurrent(selected.Tool);
		}
		catch
		{
			if (_fileScan == scan && IsLoaded)
			{
				SearchEverythingStatus.Text = SearchListaryStatus.Text = L.SearchRestricted;
				SearchActual.Text = L.SearchDesktopFallback;
			}
		}
		finally
		{
			if (_fileScan == scan)
			{
				_fileScan = null;
			}
		}
	}

	void ClearFileUsage_Click(object sender, RoutedEventArgs e)
	{
		FileUsageHint.Text = FileSearchUsage.Clear() ? L.ClearedFileUsage : L.ClearFileUsageFailed;
		_manager.RefreshPeekSearch();
	}
}
