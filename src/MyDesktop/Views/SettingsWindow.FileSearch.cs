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
	Func<bool> _stopBundled = BundledEverything.Stop;
	Func<CancellationToken, ToolState> _detectExternal = FileSearch.DetectExternal;

	void ShowSearchSource()
	{
		bool external = Settings.UseExternalEverything;
		BundledSearchRadio.IsChecked = !external;
		ExternalSearchRadio.IsChecked = external;
		SearchSourceHint.Text = external ? L.ExternalSearchHint : L.SearchOptionsHint;
		SearchOptionsButton.Visibility = external ? Visibility.Collapsed : Visibility.Visible;
		SearchServiceButton.Visibility = Visibility.Collapsed;
		ExternalSearchRefreshButton.Visibility = external ? Visibility.Visible : Visibility.Collapsed;
		ExternalSearchRefreshButton.IsEnabled = !Settings.PrivacyMode;
		SearchActual.Text = "";
	}

	void LoadFileSearch()
	{
		FileSearchBox.IsChecked = Settings.FileSearchEnabled;
		ShowSearchSource();
		SearchOptionsButton.IsEnabled = SearchServiceButton.IsEnabled = false;
		if (IsLoaded)
		{
			RefreshFileSearch();
		}
	}

	void ApplyFileSearch(bool enabled, bool external = false, bool resumeFolders = false)
	{
		// 等待旧客户端退出期间，先前的异步探测不得再显示旧来源的状态或服务按钮。
		_fileScan?.Cancel();
		_fileScan = null;
		Settings.FileSearchEnabled = enabled;
		Settings.UseExternalEverything = external;
		Settings.ResumeBundledFolderSearch = resumeFolders;
		FileSearchBox.IsChecked = enabled;
		ShowSearchSource();
		_manager.RefreshPeekSearch();
		_manager.SaveSoon();
	}

	void ExternalSearchRefresh_Click(object sender, RoutedEventArgs e) => RefreshFileSearch();

	async void SearchSource_Click(object sender, RoutedEventArgs e)
	{
		bool external = sender == ExternalSearchRadio;
		if (_fileAction != null || external == Settings.UseExternalEverything)
		{
			return;
		}
		if (!Settings.FileSearchEnabled)
		{
			// 可先选外部版，再开启文件搜索，避免为不使用的内置版请求提权。
			ApplyFileSearch(false, external);
			RefreshFileSearch();
			return;
		}
		if (external)
		{
			bool resumeFolders = _inspectService() == EverythingIndexService.State.Absent && File.Exists(BundledEverything.Config);
			// 先取消速览的旧请求，防止关闭内置实例后，旧查询又尝试冷启动。
			ApplyFileSearch(true, external: true, resumeFolders: resumeFolders);
			if (!await StopBundledAsync() && IsLoaded && Settings.UseExternalEverything)
			{
				ApplyFileSearch(true);
				RefreshFileSearch();
			}
			return;
		}
		if (Settings.ResumeBundledFolderSearch && File.Exists(BundledEverything.Config) && _inspectService() == EverythingIndexService.State.Absent)
		{
			ApplyFileSearch(true);
			RefreshFileSearch();
			return;
		}
		// 保持外部选择直到内置版成功启用，取消授权不影响原有搜索。
		ShowSearchSource();
		if (!await EnableFileSearchAsync() && IsLoaded)
		{
			RefreshFileSearch();
		}
	}

	Task<bool> StopBundledAsync() => RunSearchActionAsync(_ => Task.Run(() =>
	{
		if (!_stopBundled())
		{
			throw new IOException();
		}
		return true;
	}));

	async void FileSearch_Click(object sender, RoutedEventArgs e)
	{
		bool enabled = FileSearchBox.IsChecked == true;
		if (Settings.UseExternalEverything)
		{
			ApplyFileSearch(enabled, external: true);
			RefreshFileSearch();
			return;
		}
		FileSearchBox.IsChecked = Settings.FileSearchEnabled;
		if (!enabled)
		{
			ApplyFileSearch(false);
			await StopBundledAsync();
			return;
		}
		await EnableFileSearchAsync();
	}

	/// <summary>
	/// 新启用内置搜索时需要专属索引服务。没装时先说明用途，再请求一次管理员授权，不授权就不开启。
	/// </summary>
	async Task<bool> EnableFileSearchAsync()
	{
		var service = _inspectService();
		if (service == EverythingIndexService.State.Restricted)
		{
			MessageDialog.Show(_manager, L.BuiltInSearch, L.SearchServiceBlocked, L.Ok);
			return false;
		}
		if (service == EverythingIndexService.State.Absent
				&& MessageDialog.Show(_manager, L.BuiltInSearch, L.SearchServiceConsent, L.SearchInstallService, L.Cancel) != 0)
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
		if (Settings.PrivacyMode || !Settings.PeekShowSearch)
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
		if (!Settings.UseExternalEverything && Settings.FileSearchEnabled && !Settings.PrivacyMode)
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
		if (Settings.UseExternalEverything || _serviceState == EverythingIndexService.State.Restricted)
		{
			return;
		}
		if (_serviceState == EverythingIndexService.State.Absent)
		{
			await EnableFileSearchAsync();
			return;
		}
		if (MessageDialog.Show(_manager, L.BuiltInSearch, L.SearchServiceRemoveConsent, L.SearchRemoveService, L.Cancel) != 0)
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
			return await action(source.Token) && !source.IsCancellationRequested && IsLoaded;
		}
		catch (OperationCanceledException)
		{
			return false;
		}
		catch
		{
			if (IsLoaded)
			{
				MessageDialog.Show(_manager, L.BuiltInSearch, L.SearchControlFailed, L.Ok);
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
		ExternalSearchRefreshButton.IsEnabled = !Settings.PrivacyMode;
		try
		{
			var paths = _manager.ProtectedSearchPaths();
			bool checkPaths = Settings.FileSearchEnabled && Settings.PeekShowSearch && !Settings.PrivacyMode;
			if (Settings.UseExternalEverything)
			{
				if (Settings.PrivacyMode)
				{
					SearchActual.Text = L.SearchPrivacyPaused;
					return;
				}
				var statusText = await Task.Run(() =>
				{
					if (checkPaths && SearchProtection.Create(paths, token) == null)
					{
						return L.SearchScopePaused;
					}
					var client = _detectExternal(token);
					return client.Endpoint != null && checkPaths ? client.Status : client.Status + " · " + L.SearchDesktopFallback;
				}, token).WaitAsync(token);
				if (_fileScan == scan && IsLoaded)
				{
					SearchActual.Text = statusText;
				}
				return;
			}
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
				SearchActual.Text = Settings.UseExternalEverything ? L.ExternalSearchRestricted : L.SearchRestricted;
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
		while (IsLoaded && !Settings.UseExternalEverything && Settings.FileSearchEnabled && Settings.PeekShowSearch && !Settings.PrivacyMode
				&& Indexing((await Task.Run(() => FileSearch.Detect(false, CancellationToken.None))).Issue));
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
