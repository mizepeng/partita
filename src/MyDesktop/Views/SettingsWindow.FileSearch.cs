using System.Windows;
using Microsoft.Win32;
using MyDesktop.Core;
using MyDesktop.Services;

namespace MyDesktop.Views;

internal partial class SettingsWindow
{
	CancellationTokenSource? _fileScan;
	CancellationTokenSource? _fileAction;
	EverythingIndexService.State _serviceState = EverythingIndexService.State.Restricted;

	void LoadFileSearch()
	{
		FileSearchBox.IsChecked = Settings.FileSearchEnabled;
		SearchOptionsButton.IsEnabled = SearchServiceButton.IsEnabled = false;
		if (IsLoaded)
		{
			RefreshFileSearch();
		}
	}

	void ApplyFileSearch(bool enabled)
	{
		Settings.FileSearchEnabled = enabled;
		FileSearchBox.IsChecked = enabled;
		_manager.RefreshPeekSearch();
		_manager.SaveSoon();
	}

	async void FileSearch_Click(object sender, RoutedEventArgs e)
	{
		bool enabled = FileSearchBox.IsChecked == true;
		FileSearchBox.IsChecked = Settings.FileSearchEnabled;
		if (!enabled)
		{
			ApplyFileSearch(false);
			await RunSearchActionAsync(_ => Task.Run(() =>
			{
				if (!BundledEverything.Stop())
				{
					throw new IOException();
				}
				return true;
			}));
			return;
		}
		await EnableFolderSearchAsync();
	}

	async Task<bool> EnableFolderSearchAsync()
	{
		string[] folders = [];
		if (!File.Exists(BundledEverything.Config))
		{
			var picker = new OpenFolderDialog { Title = L.SearchPickFolders, Multiselect = true };
			if (picker.ShowDialog(this) != true)
			{
				return false;
			}
			folders = picker.FolderNames;
		}
		if (await RunSearchActionAsync(token => Task.Run(() =>
		{
			if (!BundledEverything.Available())
			{
				throw new IOException();
			}
			token.ThrowIfCancellationRequested();
			BundledEverything.Initialize(folders, false);
			return true;
		}, token)))
		{
			ApplyFileSearch(true);
			RefreshFileSearch();
			return true;
		}
		return false;
	}

	async void SearchOptions_Click(object sender, RoutedEventArgs e)
	{
		if (Settings.FileSearchEnabled && !Settings.PrivacyMode)
		{
			if (!File.Exists(BundledEverything.Config) && !await EnableFolderSearchAsync())
			{
				return;
			}
			await RunSearchActionAsync(token => Task.Run(async () =>
			{
				if (!await BundledEverything.OpenOptionsAsync(token))
				{
					throw new IOException();
				}
				return true;
			}, token));
		}
	}

	async void SearchService_Click(object sender, RoutedEventArgs e)
	{
		if (_serviceState == EverythingIndexService.State.Restricted)
		{
			return;
		}
		bool install = _serviceState == EverythingIndexService.State.Absent;
		if (MessageDialog.Show(L.BuiltInSearch, install ? L.SearchFastConsent : L.SearchFastRemoveConsent,
				install ? L.SearchInstallService : L.SearchRemoveService, L.Cancel) != 0)
		{
			return;
		}
		if (await RunSearchActionAsync(token => Task.Run(() => EverythingIndexService.ChangeAsync(install, token), token)) && install)
		{
			ApplyFileSearch(true);
			RefreshFileSearch();
		}
	}

	async Task<bool> RunSearchActionAsync(Func<CancellationToken, Task<bool>> action)
	{
		if (_fileAction != null)
		{
			return false;
		}
		using var source = new CancellationTokenSource();
		_fileAction = source;
		FileSearchPanel.IsEnabled = false;
		try
		{
			return await action(source.Token) && IsLoaded;
		}
		catch (OperationCanceledException)
		{
			return false;
		}
		catch
		{
			if (IsLoaded)
			{
				MessageDialog.Show(L.BuiltInSearch, L.SearchControlFailed, L.Ok);
			}
			return false;
		}
		finally
		{
			_fileAction = null;
			FileSearchPanel.IsEnabled = true;
			if (IsLoaded)
			{
				RefreshFileSearch();
			}
		}
	}

	internal async void RefreshFileSearch()
	{
		_fileScan?.Cancel();
		using var scan = new CancellationTokenSource(TimeSpan.FromSeconds(5));
		_fileScan = scan;
		var token = scan.Token;
		SearchOptionsButton.IsEnabled = SearchServiceButton.IsEnabled = false;
		try
		{
			var paths = _manager.ProtectedSearchPaths();
			bool checkPaths = Settings.FileSearchEnabled && Settings.PeekShowSearch && !Settings.PrivacyMode;
			var state = await Task.Run(() => (Client: FileSearch.Detect(true, token), Available: BundledEverything.Available(),
					Service: EverythingIndexService.Inspect(), Safe: !checkPaths || SearchProtection.Create(paths, token) != null), token).WaitAsync(token);
			if (_fileScan != scan || !IsLoaded)
			{
				return;
			}
			_serviceState = state.Service;
			bool installed = state.Service == EverythingIndexService.State.Installed;
			SearchOptionsButton.IsEnabled = state.Available && checkPaths;
			SearchServiceButton.Content = installed ? L.SearchFastDisable : L.SearchFastEnable;
			SearchServiceButton.IsEnabled = state.Available && state.Service != EverythingIndexService.State.Restricted
					&& (installed || Settings.PeekShowSearch && !Settings.PrivacyMode);
			string mode = state.Service switch
			{
				EverythingIndexService.State.Installed => L.SearchFastStatus,
				EverythingIndexService.State.Absent => L.SearchNormalStatus,
				EverythingIndexService.State.Restricted => L.SearchServiceRestricted,
			};
			string status = !state.Available ? L.SearchComponentMissing
					: !Settings.FileSearchEnabled || !Settings.PeekShowSearch ? L.SearchDesktopFallback
					: Settings.PrivacyMode ? L.SearchPrivacyPaused : !state.Safe ? L.SearchScopePaused : state.Client.Status;
			SearchActual.Text = mode + " · " + status;
		}
		catch
		{
			if (_fileScan == scan && IsLoaded)
			{
				SearchActual.Text = L.SearchRestricted;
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
