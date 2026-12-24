using System.Windows;
using MyDesktop.Core;
using MyDesktop.Services;

namespace MyDesktop.Views;

internal partial class SettingsWindow
{
	CancellationTokenSource? _fileScan;
	CancellationTokenSource? _fileAction;
	EverythingIndexService.State _serviceState = EverythingIndexService.State.Restricted;
	bool _waitingIndex;
	// 单独放成字段，回归测试换成假的服务，不去装卸真实服务
	Func<EverythingIndexService.State> _inspectService = EverythingIndexService.Inspect;
	Func<bool, CancellationToken, Task<bool>> _changeService = EverythingIndexService.ChangeAsync;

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
		await EnableFileSearchAsync();
	}

	/// <summary>
	/// 本机文件搜索固定搜整台电脑，必须有专属索引服务。没装时先说明用途，再请求一次管理员授权，不授权就不开启。
	/// </summary>
	async Task<bool> EnableFileSearchAsync()
	{
		var service = _inspectService();
		if (service == EverythingIndexService.State.Restricted)
		{
			MessageDialog.Show(L.BuiltInSearch, L.SearchServiceBlocked, L.Ok);
			return false;
		}
		if (service == EverythingIndexService.State.Absent
				&& MessageDialog.Show(L.BuiltInSearch, L.SearchServiceConsent, L.SearchInstallService, L.Cancel) != 0)
		{
			return false;
		}
		if (!await RunSearchActionAsync(token => Task.Run(async () =>
		{
			if (service == EverythingIndexService.State.Absent)
			{
				return await _changeService(true, token);
			}
			if (!BundledEverything.Available())
			{
				throw new IOException();
			}
			token.ThrowIfCancellationRequested();
			BundledEverything.Initialize();
			return true;
		}, token)))
		{
			return false;
		}
		ApplyFileSearch(true);
		if (Settings.PrivacyMode)
		{
			RefreshFileSearch();
			return true;
		}
		// 开启后马上启动组件建索引，第一次搜索就有结果
		await RunSearchActionAsync(token => Task.Run(async () =>
		{
			await new EverythingStartup().EnsureAsync(token);
			return true;
		}, token));
		return true;
	}

	async void SearchOptions_Click(object sender, RoutedEventArgs e)
	{
		if (Settings.FileSearchEnabled && !Settings.PrivacyMode)
		{
			if (!File.Exists(BundledEverything.Config) && !await EnableFileSearchAsync())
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
		if (_serviceState == EverythingIndexService.State.Absent)
		{
			await EnableFileSearchAsync();
			return;
		}
		if (MessageDialog.Show(L.BuiltInSearch, L.SearchServiceRemoveConsent, L.SearchRemoveService, L.Cancel) != 0)
		{
			return;
		}
		if (await RunSearchActionAsync(token => Task.Run(() => _changeService(false, token), token)))
		{
			ApplyFileSearch(false);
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
					Service: _inspectService(), Safe: !checkPaths || SearchProtection.Create(paths, token) != null), token).WaitAsync(token);
			if (_fileScan != scan || !IsLoaded)
			{
				return;
			}
			_serviceState = state.Service;
			bool installed = state.Service == EverythingIndexService.State.Installed;
			SearchOptionsButton.IsEnabled = state.Available && checkPaths;
			// 没装服务却开着的，是旧版本里只选了文件夹的用户，给一个改搜整台电脑的入口。其他情况勾选开关就会安装
			SearchServiceButton.Visibility = installed || Settings.FileSearchEnabled ? Visibility.Visible : Visibility.Collapsed;
			SearchServiceButton.Content = installed ? L.SearchServiceRemove : L.SearchServiceUpgrade;
			SearchServiceButton.IsEnabled = state.Available && state.Service != EverythingIndexService.State.Restricted
					&& (installed || Settings.PeekShowSearch && !Settings.PrivacyMode);
			string mode = state.Service switch
			{
				EverythingIndexService.State.Installed => L.SearchServiceStatus + " · ",
				EverythingIndexService.State.Absent => Settings.FileSearchEnabled ? L.SearchFolderStatus + " · " : "",
				EverythingIndexService.State.Restricted => L.SearchServiceRestricted + " · ",
			};
			string status = !state.Available ? L.SearchComponentMissing
					: !Settings.FileSearchEnabled || !Settings.PeekShowSearch ? L.SearchDesktopFallback
					: Settings.PrivacyMode ? L.SearchPrivacyPaused : !state.Safe ? L.SearchScopePaused : state.Client.Status;
			SearchActual.Text = mode + status;
			if (checkPaths && Indexing(state.Client.Issue))
			{
				WaitForIndex();
			}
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

	static bool Indexing(ToolIssue issue) => issue is ToolIssue.Loading or ToolIssue.NoResponse;

	/// <summary>
	/// 第一次建索引要一会儿，建好后自动更新状态文字。只检查组件，不反复刷新整块设置，免得按钮闪。
	/// </summary>
	async void WaitForIndex()
	{
		if (_waitingIndex)
		{
			return;
		}
		_waitingIndex = true;
		do
		{
			await Task.Delay(1500);
		}
		while (IsLoaded && Settings.FileSearchEnabled && Indexing((await Task.Run(() => FileSearch.Detect(false, CancellationToken.None))).Issue));
		_waitingIndex = false;
		if (IsLoaded && _fileAction == null)
		{
			RefreshFileSearch();
		}
	}

	void ClearFileUsage_Click(object sender, RoutedEventArgs e)
	{
		FileUsageHint.Text = FileSearchUsage.Clear() ? L.ClearedFileUsage : L.ClearFileUsageFailed;
		_manager.RefreshPeekSearch();
	}
}
