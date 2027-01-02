using System.Diagnostics;
using System.Windows;
using System.Windows.Controls;
using System.Windows.Input;
using MyDesktop.Core;
using MyDesktop.Services;

namespace MyDesktop.Views;

internal partial class SearchWindow
{
	readonly FenceManager _manager;
	readonly EverythingSearch _everything = new();
	readonly EverythingStartup _startup;
	Func<CancellationToken, ToolState> _detectExternal = FileSearch.DetectExternal;
	readonly HashSet<string> _reported = [];
	CancellationTokenSource? _session;
	CancellationTokenSource? _query;
	Task<SearchEndpoint?>? _detection;
	SearchEndpoint? _endpoint;
	bool _enabled;
	bool _external;
	bool _externalUnavailable;
	string[] _paths = [];
	List<Entry> _desktop = [];
	List<SearchFile> _files = [];
	bool _startupChecked;
	bool _waiting, _building, _composing, _truncated, _showDesktop, _showFiles, _opening;
	FenceItem? _lastDesktop;
	string? _lastFile;

	bool Enabled => _manager.Settings.PeekShowSearch && _manager.Settings.FileSearchEnabled && !_manager.Settings.PrivacyMode;

	// 启动检查之后，只在本程序启动过组件、或组件已在运行但未就绪时继续检查就绪状态，缺失、受限或启动失败时本会话不再尝试。
	bool MayStartEverything => !_external && Enabled && (!_startupChecked || _startup.Started || _startup.Running);

	void StartSession()
	{
		_enabled = Enabled;
		_external = _manager.Settings.UseExternalEverything;
		_startupChecked = false;
		_reported.Clear();
		Placeholder.Text = L.SearchPlaceholder;
		if (!_enabled)
		{
			return;
		}
		_paths = _manager.ProtectedSearchPaths();
		_session = new();
		_detection = DetectAsync(_session.Token);
	}

	async Task<SearchEndpoint?> DetectAsync(CancellationToken session)
	{
		using var time = CancellationTokenSource.CreateLinkedTokenSource(session);
		time.CancelAfter(FileSearch.Budget);
		var token = time.Token;
		try
		{
			bool external = _external;
			var selected = await Task.Run(() => external ? _detectExternal(token).Endpoint : _startup.Probe(token), token).WaitAsync(token);
			if (selected != null && !session.IsCancellationRequested)
			{
				Placeholder.Text = L.FileSearchPlaceholder;
			}
			return selected;
		}
		catch
		{
			return null;
		}
	}

	void StopSession()
	{
		CancelQuery();
		_session?.Cancel();
		_session?.Dispose();
		_session = null;
		_detection = null;
		_endpoint = null;
		_paths = [];
		_composing = false;
	}

	void CancelQuery()
	{
		var previous = _query;
		_query = null;
		previous?.Cancel();
		_externalUnavailable = false;
		_waiting = _building = _truncated = _showDesktop = _showFiles = false;
		_lastFile = null;
		_lastDesktop = null;
		_desktop = [];
		_files = [];
	}

	internal void CheckSearchScope()
	{
		if (IsVisible && (_enabled != Enabled || _external != _manager.Settings.UseExternalEverything
				|| _session != null && !_paths.SequenceEqual(_manager.ProtectedSearchPaths(), StringComparer.OrdinalIgnoreCase)))
		{
			_manager.RefreshPeekSearch();
		}
	}

	void ResetScope()
	{
		StopSession();
		StartSession();
		UpdateResults(keepSelection: true);
	}

	void BeginComposition(object sender, TextCompositionEventArgs e)
	{
		_composing = true;
		CancelQuery();
		UpdateResults(keepSelection: true);
	}

	void FinishComposition(object sender, TextCompositionEventArgs e)
	{
		if (!_composing)
		{
			return;
		}
		_composing = false;
		// 输入法可能已将最终文本写入编辑框，不一定再触发 TextChanged。
		var session = _session;
		Dispatcher.InvokeAsync(() =>
		{
			if (session != null && _session == session && !_composing && _query == null)
			{
				BeginQuery();
			}
		});
	}

	// 同一速览会话内每类原因只记一次，避免连续输入刷屏。只记状态和耗时，不记搜索词和路径。
	void Report(string kind, string message)
	{
		if (_reported.Add(kind))
		{
			Log.Warn("速览文件搜索：" + message);
		}
	}

	async Task<SearchEndpoint?> StartForQueryAsync(IProgress<bool> building, CancellationToken token)
	{
		using var time = CancellationTokenSource.CreateLinkedTokenSource(token);
		time.CancelAfter(EverythingStartup.Budget);
		var bounded = time.Token;
		var watch = Stopwatch.StartNew();
		bool ended = false;
		var launched = new Progress<bool>(fresh =>
		{
			if (!ended)
			{
				// 索引坏了时，启动以前要先扔掉它，那段时间不算在内。
				time.CancelAfter(EverythingStartup.Budget);
				building.Report(fresh);
			}
		});
		try
		{
			var endpoint = await Task.Run(() => _startup.EnsureAsync(bounded, launched), bounded).WaitAsync(bounded);
			if (endpoint == null && !token.IsCancellationRequested)
			{
				Report("start", $"冷启动未成功（{watch.ElapsedMilliseconds} ms）：{FileSearch.Describe(_startup.LastIssue)}"
						+ (_startup.Running ? "，组件已在运行，继续等它就绪" : ""));
			}
			return endpoint;
		}
		catch (Exception) when (!token.IsCancellationRequested)
		{
			// 只在发送关键词前回退。启动失败不弹窗，不覆盖用户的选择。
			Report("start", bounded.IsCancellationRequested
					? $"冷启动 {EverythingStartup.Budget} ms 内未就绪：{FileSearch.Describe(_startup.LastIssue)}"
					: $"冷启动出错（{watch.ElapsedMilliseconds} ms）：{FileSearch.Describe(_startup.LastIssue)}");
			return null;
		}
		finally
		{
			ended = true;
		}
	}

	async void BeginQuery()
	{
		var text = QueryBox.Text.Trim();
		if (_session == null || _detection == null || !FileSearch.CanQuery(text)
				|| !_external && !MayStartEverything && _detection is { IsCompletedSuccessfully: true, Result: null })
		{
			return;
		}
		using var current = CancellationTokenSource.CreateLinkedTokenSource(_session.Token);
		_query = current;
		var token = current.Token;
		var paths = _paths;
		var detection = _detection;
		bool Current() => _query == current && IsVisible && _enabled == Enabled && _external == _manager.Settings.UseExternalEverything && text == QueryBox.Text.Trim();
		bool Valid() => Current() && !token.IsCancellationRequested && paths.SequenceEqual(_manager.ProtectedSearchPaths(), StringComparer.OrdinalIgnoreCase);
		void ExternalUnavailable()
		{
			if (_external && Current())
			{
				_externalUnavailable = true;
				_endpoint = null;
				_detection = Task.FromResult<SearchEndpoint?>(null);
				Placeholder.Text = L.SearchPlaceholder;
			}
		}
		// 组件的情况在后台线程里看，正在建索引时回到这里换一句话。
		var building = new Progress<bool>(on =>
		{
			if (_query == current && _waiting && _building != on)
			{
				_building = on;
				UpdateResults(keepSelection: true);
			}
		});
		// 诊断日志用的阶段名，不含搜索词。
		var stage = "检测";
		try
		{
			if (detection.IsCompletedSuccessfully)
			{
				_waiting = true;
				_building = !_external && _startup.Building;
				UpdateResults(keepSelection: true);
			}
			await Task.Delay(150, token);
			current.CancelAfter(FileSearch.Budget);
			var endpoint = await detection.WaitAsync(token);
			if (!Valid() || endpoint == null && !_external && !MayStartEverything)
			{
				return;
			}
			if (!_waiting)
			{
				_waiting = true;
				_building = !_external && _startup.Building;
				_showDesktop = ResultsList.SelectedIndex >= 4;
				UpdateResults(keepSelection: true);
			}
			stage = "核对保护范围";
			var protection = await Task.Run(() => SearchProtection.Create(paths, token), token).WaitAsync(token);
			if (!Valid())
			{
				return;
			}
			if (protection == null)
			{
				Report("scope", $"保护范围无法确认，跳过文件查询（{paths.Length} 个受保护位置）");
				return;
			}
			if (_external)
			{
				// 外部客户端可能在速览打开后才启动，或已由用户重启。只重查窗口，绝不启动程序。
				if (endpoint == null || !endpoint.Alive())
				{
					stage = "检测外部实例";
					var state = await Task.Run(() => _detectExternal(token), token).WaitAsync(token);
					if (!Valid())
					{
						return;
					}
					if (state.Endpoint == null)
					{
						Report("external", "外部实例不可用：" + FileSearch.Describe(state.Issue));
						ExternalUnavailable();
						return;
					}
					endpoint = state.Endpoint;
					_detection = Task.FromResult<SearchEndpoint?>(endpoint);
					Placeholder.Text = L.FileSearchPlaceholder;
				}
			}
			else if (MayStartEverything && endpoint == null)
			{
				if (_startupChecked)
				{
					stage = "检测";
					endpoint = await Task.Run(() => _startup.Probe(token), token).WaitAsync(token);
					if (!Valid())
					{
						return;
					}
					if (endpoint == null)
					{
						Report("probe", "仍不可用：" + FileSearch.Describe(_startup.LastIssue));
					}
				}
				// 单独给冷启动和建索引留时间。用户改词、关闭速览或切换隐私时立即取消本次等待。
				current.CancelAfter(Timeout.Infinite);
				if (!_startupChecked)
				{
					stage = "冷启动";
					endpoint = await StartForQueryAsync(building, token);
					if (!Valid())
					{
						return;
					}
					_startupChecked = true;
				}
				if (endpoint == null && _startup.Unready)
				{
					stage = "等索引";
					endpoint = await Task.Run(() => _startup.WaitAsync(building, token), token).WaitAsync(token);
					// 可能等了很久，受保护的位置要重新核对。
					protection = await Task.Run(() => SearchProtection.Create(paths, token), token).WaitAsync(token);
					if (!Valid() || protection == null)
					{
						return;
					}
				}
				_detection = Task.FromResult(endpoint);
				current.CancelAfter(FileSearch.Budget);
			}
			if (endpoint == null)
			{
				return;
			}
			_endpoint = endpoint;
			stage = "查询";
			var batch = await _everything.QueryAsync(endpoint, text, token);
			if (!Valid())
			{
				return;
			}
			stage = "排序";
			string[] desktop = _desktop.Where(e => !e.Item.IsVirtual).Select(e => e.Item.FullPath).ToArray();
			var matches = await Task.Run(() =>
			{
				var results = SearchRanking.Files(batch, text, desktop, protection, token);
				return endpoint.Alive() ? results : [];
			}, token).WaitAsync(token);
			if (Valid())
			{
				if (_external && !endpoint.Alive())
				{
					ExternalUnavailable();
					return;
				}
				_files = matches;
				_truncated = batch.Truncated && matches.Count > 0;
			}
		}
		catch (OperationCanceledException)
		{
			// 改词、关闭速览或切换隐私时不记，只记本次查询仍有效却被限时取消的情况。
			if (Current())
			{
				ExternalUnavailable();
				Report("timeout", $"{stage}超过 {FileSearch.Budget} ms，保留桌面结果");
			}
		}
		catch (Exception ex)
		{
			ExternalUnavailable();
			// 不记录可能含关键词、路径或 HTTP 正文的异常，只记阶段和异常类型。
			Report("error", $"{stage}失败（{ex.GetType().Name}），保留桌面结果");
		}
		finally
		{
			if (_query == current)
			{
				_query = null;
				if (_waiting || _externalUnavailable)
				{
					// 建索引时桌面图标全列着，选中了靠后的，文件到了也不收起来。
					_showDesktop |= _building && ResultsList.SelectedIndex >= 4;
					_waiting = _building = false;
					UpdateResults(keepSelection: true, arriving: true);
				}
			}
		}
	}

	void AppendMatches(List<Row> rows, string query)
	{
		if (_desktop.Count == 0)
		{
			_desktop = SearchRanking.Desktop(_entries, QueryBox.Text.Trim(), query);
		}
		// 等文件时先给它们留位置。建索引要等很久，不留。
		var (desktop, files) = SearchRanking.Split(_desktop.Count, _waiting && !_building ? 4 : _files.Count);
		if (_files.Count > 0 && desktop > 0)
		{
			rows.Add(new Row { Header = L.SearchDesktopGroup, ExpandLabel = ExpandLabel(_desktop.Count - desktop, _showDesktop) });
		}
		string text = QueryBox.Text.Trim();
		rows.AddRange(_desktop.Take(_showDesktop ? _desktop.Count : desktop).Select(entry => new Row { Entry = entry, Query = text }));
		if (_files.Count > 0)
		{
			rows.Add(new Row
			{
				Header = L.SearchFilesGroup,
				Provider = _external ? L.ExternalSearch : L.BuiltInSearch,
				IsFileGroup = true,
				ExpandLabel = ExpandLabel(_files.Count - files, _showFiles),
			});
			rows.AddRange(_files.Take(_showFiles ? _files.Count : files).Select(file => new Row { File = file, Query = text }));
		}
	}

	static string? ExpandLabel(int more, bool expanded) => more <= 0 ? null : expanded ? L.SearchCollapse : L.SearchExpand(more);

	void ExpandGroup_Click(object sender, RoutedEventArgs e)
	{
		if (sender is not Button { DataContext: Row header } || !ResultsList.Items.Contains(header))
		{
			return;
		}
		if (header.IsFileGroup)
		{
			_showFiles = !_showFiles;
		}
		else
		{
			_showDesktop = !_showDesktop;
		}
		UpdateResults(keepSelection: true);
		if (ResultsList.SelectedItem == null && ResultsList.ItemsSource is List<Row> rows)
		{
			ResultsList.SelectedItem = rows.FirstOrDefault(r => header.IsFileGroup ? r.File != null : r.Entry != null);
		}
		QueryBox.Focus();
	}

	void SwitchGroup()
	{
		if (_desktop.Count == 0 || _files.Count == 0 || ResultsList.ItemsSource is not List<Row> rows)
		{
			return;
		}
		if (ResultsList.SelectedItem is Row { File: { } file })
		{
			_lastFile = file.Path;
			ResultsList.SelectedItem = rows.FirstOrDefault(r => r.Entry != null && r.Entry.Item == _lastDesktop) ?? rows.First(r => r.Entry != null);
		}
		else
		{
			_lastDesktop = (ResultsList.SelectedItem as Row)?.Entry?.Item;
			ResultsList.SelectedItem = rows.FirstOrDefault(r => r.File != null && r.File.Path == _lastFile) ?? rows.First(r => r.File != null);
		}
		ResultsList.ScrollIntoView(ResultsList.SelectedItem);
	}

	void Locate_Click(object sender, RoutedEventArgs e)
	{
		e.Handled = true;
		if (sender is Button { DataContext: Row { File: { } file } row } && ResultsList.Items.Contains(row))
		{
			ActivateFile(file, true);
		}
	}

	async void ActivateFile(SearchFile file, bool locate)
	{
		if (_opening || _session == null || _endpoint == null || !_files.Contains(file))
		{
			return;
		}
		_opening = true;
		var session = _session;
		var files = _files;
		var paths = _paths;
		var endpoint = _endpoint;
		bool executing = false;
		try
		{
			using var time = CancellationTokenSource.CreateLinkedTokenSource(session.Token);
			time.CancelAfter(FileSearch.Budget);
			var token = time.Token;
			bool allowed = await Task.Run(() => endpoint.Alive() && SearchProtection.Create(paths, token)?.Allows(file.Path) == true, token).WaitAsync(token);
			if (_session != session || _files != files || !IsVisible || Enabled != _enabled || _external != _manager.Settings.UseExternalEverything)
			{
				return;
			}
			if (!allowed || !paths.SequenceEqual(_manager.ProtectedSearchPaths(), StringComparer.OrdinalIgnoreCase))
			{
				throw new IOException();
			}
			executing = true;
			_manager.FinishFileSearch();
			// 定位时打开的是资源管理器，不能把文件本身的程序提上来
			LaunchForeground.Begin(locate ? [] : new[] { file.Path });
			if (locate)
			{
				ExplorerShell.Locate(file.Path);
			}
			else
			{
				ExplorerShell.Open(file.Path, Path.GetDirectoryName(file.Path)!);
				FileSearchUsage.Add(file.Path);
			}
		}
		catch
		{
			if (executing || _session == session && files == _files)
			{
				_manager.ShowNotice(L.FileSearchTitle, L.SearchFileFailed);
			}
		}
		finally
		{
			_opening = false;
		}
	}
}
