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
	CancellationTokenSource? _session;
	CancellationTokenSource? _query;
	Task<SearchEndpoint?>? _detection;
	SearchEndpoint? _endpoint;
	string _choice = FileSearch.Desktop;
	string[] _paths = [];
	List<Entry> _desktop = [];
	List<SearchFile> _files = [];
	bool _waiting, _composing, _truncated, _showDesktop, _showFiles, _opening;
	FenceItem? _lastDesktop;
	string? _lastFile;

	string Choice => _manager.Settings.PrivacyMode || !_manager.Settings.PeekShowSearch
			? FileSearch.Desktop : _manager.Settings.FileSearchTool;

	void StartSession()
	{
		_choice = Choice;
		Placeholder.Text = L.SearchPlaceholder;
		if (FileSearch.Choices(_choice).Length == 0)
		{
			return;
		}
		_paths = _manager.ProtectedSearchPaths();
		_session = new();
		_detection = DetectAsync(_choice, _session.Token);
	}

	async Task<SearchEndpoint?> DetectAsync(string choice, CancellationToken session)
	{
		using var time = CancellationTokenSource.CreateLinkedTokenSource(session);
		time.CancelAfter(FileSearch.Budget);
		var token = time.Token;
		try
		{
			var selected = await Task.Run(() => FileSearch.Select(choice, token), token).WaitAsync(token);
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
		_waiting = _truncated = _showDesktop = _showFiles = false;
		_lastFile = null;
		_lastDesktop = null;
		_desktop = [];
		_files = [];
	}

	internal void CheckSearchScope()
	{
		if (IsVisible && (_choice != Choice || _session != null && !_paths.SequenceEqual(_manager.ProtectedSearchPaths(), StringComparer.OrdinalIgnoreCase)))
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

	async void BeginQuery()
	{
		var text = QueryBox.Text.Trim();
		if (_session == null || _detection == null || !FileSearch.CanQuery(text) || _detection is { IsCompletedSuccessfully: true, Result: null })
		{
			return;
		}
		using var current = CancellationTokenSource.CreateLinkedTokenSource(_session.Token);
		_query = current;
		var token = current.Token;
		var paths = _paths;
		var detection = _detection;
		bool Valid() => _query == current && !token.IsCancellationRequested && IsVisible && _choice == Choice && text == QueryBox.Text.Trim()
				&& paths.SequenceEqual(_manager.ProtectedSearchPaths(), StringComparer.OrdinalIgnoreCase);
		try
		{
			if (detection.IsCompletedSuccessfully)
			{
				_waiting = true;
				UpdateResults(keepSelection: true);
			}
			await Task.Delay(150, token);
			current.CancelAfter(FileSearch.Budget);
			var endpoint = await detection.WaitAsync(token);
			if (endpoint == null || !Valid())
			{
				return;
			}
			_endpoint = endpoint;
			if (!_waiting)
			{
				_waiting = true;
				_showDesktop = ResultsList.SelectedIndex >= 4;
				UpdateResults(keepSelection: true);
			}
			var protection = await Task.Run(() => SearchProtection.Create(paths, token), token).WaitAsync(token);
			if (protection == null || !Valid())
			{
				return;
			}
			// 每次速览固定使用一个实例。发送后无论超时还是零命中都不向另一款工具重发。
			var batch = endpoint.Tool == FileSearch.Everything
					? await _everything.QueryAsync(endpoint, text, token)
					: await Task.Run(() => ListarySearch.QueryAsync(endpoint, text, token), token).WaitAsync(token);
			if (!Valid())
			{
				return;
			}
			string[] desktop = _desktop.Where(e => !e.Item.IsVirtual).Select(e => e.Item.FullPath).ToArray();
			var matches = await Task.Run(() =>
			{
				var results = SearchRanking.Files(batch, text, desktop, protection, token);
				return endpoint.Alive() ? results : [];
			}, token).WaitAsync(token);
			if (Valid())
			{
				_files = matches;
				_truncated = batch.Truncated && matches.Count > 0;
			}
		}
		catch (OperationCanceledException)
		{
		}
		catch
		{
			// 不记录可能含关键词、路径或 HTTP 正文的异常。
			Log.Warn("速览文件搜索不可用，保留桌面结果");
		}
		finally
		{
			if (_query == current)
			{
				_query = null;
				if (_waiting)
				{
					_waiting = false;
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
		var (desktop, files) = SearchRanking.Split(_desktop.Count, _waiting ? 4 : _files.Count);
		if (_files.Count > 0 && desktop > 0)
		{
			rows.Add(new Row { Header = L.SearchDesktopGroup, ExpandLabel = ExpandLabel(_desktop.Count - desktop, _showDesktop) });
		}
		rows.AddRange(_desktop.Take(_showDesktop ? _desktop.Count : desktop).Select(entry => new Row { Entry = entry }));
		if (_files.Count > 0)
		{
			rows.Add(new Row
			{
				Header = L.SearchFilesGroup,
				Provider = _endpoint?.Tool,
				IsFileGroup = true,
				ExpandLabel = ExpandLabel(_files.Count - files, _showFiles),
			});
			rows.AddRange(_files.Take(_showFiles ? _files.Count : files).Select(file => new Row { File = file }));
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
			if (_session != session || _files != files || !IsVisible || Choice != _choice)
			{
				return;
			}
			if (!allowed || !paths.SequenceEqual(_manager.ProtectedSearchPaths(), StringComparer.OrdinalIgnoreCase))
			{
				throw new IOException();
			}
			executing = true;
			_manager.FinishFileSearch();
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
