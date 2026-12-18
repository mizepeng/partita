using System.Windows;
using System.Windows.Controls;
using System.Windows.Input;
using MyDesktop.Core;

namespace MyDesktop.Views;

internal partial class FilePreviewWindow
{
	internal sealed class Listing(string name, string path, int depth, bool folder, long? size)
	{
		public string Name => name;
		public string PathText => path;
		public bool Folder => folder;
		public long? Size => size;
		public string Detail => Folder ? L.FilePreviewFolder : Size is long length ? FenceItem.FormatSize(length) : "";
		public List<Listing> Children { get; } = [];
		public bool Expanded { get; set; } = true;
		public string Arrow => Children.Count == 0 ? "" : Expanded ? "\uE70D" : "\uE76C";
		public Thickness Indent => new(Math.Min(depth, 8) * 20, 0, 0, 0);
		public Cursor Pointer => Children.Count > 0 ? Cursors.Hand : Cursors.Arrow;
		public string Icon => Glyph(Folder ? PreviewKind.Folder : Path.GetExtension(Name).ToLowerInvariant() switch
		{
			".jpg" or ".jpeg" or ".png" or ".bmp" or ".gif" or ".webp" or ".svg" => PreviewKind.Image,
			".pdf" => PreviewKind.Pdf,
			".zip" or ".7z" or ".rar" or ".tar" => PreviewKind.Archive,
			".pptx" or ".odp" => PreviewKind.Slides,
			".csv" or ".tsv" or ".xlsx" or ".ods" => PreviewKind.Spreadsheet,
			".mp3" or ".wav" or ".flac" => PreviewKind.Audio,
			".mkv" or ".mp4" or ".mov" => PreviewKind.Video,
			_ => PreviewKind.Document,
		});
	}

	/// <summary>
	/// 进入子文件夹前记下的上一层。
	/// 返回时直接用当时读到的清单，恢复标题、状态、选中项和滚动位置，不再请求工作进程。
	/// </summary>
	sealed record FolderStop(string Path, string Title, List<Listing> Entries, string Status, Listing? Selected, double Offset, bool BySize, bool Descending);

	List<Listing> _entries = [];
	bool _bySize;
	bool _descending;
	readonly List<FolderStop> _trail = [];
	// 当前列出的子文件夹。为空时就是最初预览的文件夹。
	string? _folder;
	string _listingStatus = "";

	// 只用清单字符串构造目录，不解析为本地路径。压缩包可能省略文件夹记录，也可能先列文件再列目录。
	static List<Listing> BuildListing(PreviewEntry[] rows, bool archive)
	{
		var root = new List<Listing>();
		foreach (var row in rows)
		{
			string[] parts = archive ? row.Name.Split(['/', '\\'], 9, StringSplitOptions.RemoveEmptyEntries) : [row.Name];
			var parent = root;
			for (int i = 0; i < parts.Length; i++)
			{
				string name = parts[i];
				bool folder = i < parts.Length - 1 || row.Folder;
				if (!folder)
				{
					parent.Add(new Listing(name, row.Name, i, false, row.Size));
					break;
				}
				var next = parent.FirstOrDefault(item => item.Folder && item.Name == name);
				if (next == null)
				{
					next = new Listing(name, string.Join('/', parts, 0, i + 1), i, true, null);
					parent.Add(next);
				}
				parent = next.Children;
			}
		}
		return root;
	}

	static bool HasSizes(List<Listing> items) => items.Any(e => !e.Folder && e.Size.HasValue || HasSizes(e.Children));

	void ShowEntries(PreviewEntry[] rows, string note)
	{
		ShowListing(BuildListing(rows, _kind == PreviewKind.Archive), true);
		Status.Text = _listingStatus = Join(L.FilePreviewCount(Entries.Items.Count), note);
	}

	// 新打开的预览从名称升序开始。子文件夹之间沿用当前排序，空列表改为居中提示。
	void ShowListing(List<Listing> entries, bool restart)
	{
		_entries = entries;
		bool any = entries.Count > 0;
		Sorting.Visibility = Tools.Visibility = Entries.Visibility = any ? Visibility.Visible : Visibility.Collapsed;
		Notice.Visibility = Visibility.Collapsed;
		if (!any)
		{
			Entries.ItemsSource = null;
			ShowNotice(L.FilePreviewEmpty);
			return;
		}
		SortSize.Visibility = HasSizes(entries) ? Visibility.Visible : Visibility.Collapsed;
		if (restart || _bySize && SortSize.Visibility != Visibility.Visible)
		{
			SortEntries(false, true);
		}
		else
		{
			RefreshEntries();
		}
	}

	void SortEntries(bool bySize, bool first = false)
	{
		_descending = first || bySize != _bySize ? bySize : !_descending;
		_bySize = bySize;
		RefreshEntries();
		if (Entries.Items.Count > 0)
		{
			Entries.ScrollIntoView(Entries.Items[0]);
		}
	}

	void RefreshEntries()
	{
		string arrow = _descending ? " ↓" : " ↑";
		SortName.Content = L.FilePreviewByName + (_bySize ? "" : arrow);
		SortSize.Content = L.FilePreviewBySize + (_bySize ? arrow : "");
		SortName.SetResourceReference(BackgroundProperty, _bySize ? "Group" : "Selection");
		SortSize.SetResourceReference(BackgroundProperty, _bySize ? "Selection" : "Group");
		Entries.ItemsSource = VisibleEntries(_entries).ToArray();
	}

	IEnumerable<Listing> VisibleEntries(List<Listing> items)
	{
		var ordered = items.OrderByDescending(e => e.Folder);
		if (_bySize)
		{
			ordered = _descending ? ordered.ThenByDescending(e => e.Size) : ordered.ThenBy(e => e.Size);
		}
		ordered = !_bySize && _descending
				? ordered.ThenByDescending(e => e.Name, StringComparer.CurrentCultureIgnoreCase)
				: ordered.ThenBy(e => e.Name, StringComparer.CurrentCultureIgnoreCase);
		foreach (var entry in ordered)
		{
			yield return entry;
			if (entry.Expanded && entry.Children.Count > 0)
			{
				foreach (var child in VisibleEntries(entry.Children))
				{
					yield return child;
				}
			}
		}
	}

	void EntryClick(object sender, MouseButtonEventArgs e)
	{
		if (e.ChangedButton == MouseButton.Left && e.OriginalSource is DependencyObject source
				&& ItemsControl.ContainerFromElement(Entries, source) is ListBoxItem { IsSelected: true, Content: Listing entry })
		{
			ToggleEntry(entry);
		}
	}

	// 文件夹视图里双击子文件夹进入。双击文件、压缩包里的目录仍按单击处理，不另加动作。
	void EntryDoubleClick(object sender, MouseButtonEventArgs e)
	{
		if (e.ChangedButton == MouseButton.Left && _kind == PreviewKind.Folder && e.OriginalSource is DependencyObject source
				&& ItemsControl.ContainerFromElement(Entries, source) is ListBoxItem { Content: Listing entry })
		{
			e.Handled = true;
			ActivateEntry(entry);
		}
	}

	// 文件夹视图里子文件夹进入、文件用默认程序打开；压缩包仍是展开、收起。
	void ActivateEntry(Listing entry)
	{
		if (_kind != PreviewKind.Folder)
		{
			ToggleEntry(entry);
		}
		else if (entry.Folder)
		{
			OpenFolder(entry);
		}
		else
		{
			OpenFile(entry);
		}
	}

	void ToggleEntry(Listing entry)
	{
		if (entry.Children.Count == 0)
		{
			return;
		}
		entry.Expanded = !entry.Expanded;
		Entries.ItemsSource = VisibleEntries(_entries).ToArray();
		Entries.SelectedItem = entry;
		Entries.ScrollIntoView(entry);
	}

	ScrollViewer? EntriesScroller() => ItemOps.FindDescendant<ScrollViewer>(Entries);

	// 名称来自工作进程枚举的单层目录。拒绝任何路径成分，只能落在最初预览的文件夹或它下面逐层进入的子文件夹里。
	string? EntryPath(Listing entry)
	{
		string name = entry.Name;
		if (_item == null || _closed || name.Length == 0 || name is "." or ".." || name.AsSpan().IndexOfAny('\\', '/', ':') >= 0)
		{
			return null;
		}
		return Path.Join(_folder ?? _item.FullPath, name);
	}

	void OpenFolder(Listing entry)
	{
		if (EntryPath(entry) is { } path)
		{
			_ = EnterFolderAsync(path, entry);
		}
	}

	// 交给预览控制器关闭预览后用默认程序打开。列出后已被删除的文件停在当前列表，只在标题下方说明。
	void OpenFile(Listing entry)
	{
		if (EntryPath(entry) is not { } path || _valid?.Invoke(_item!) != true)
		{
			return;
		}
		if (!File.Exists(path))
		{
			Status.Text = Join(L.FilePreviewCantOpen(entry.Name), L.FilePreviewMessage(PreviewStatus.Unavailable));
			return;
		}
		OpenEntry?.Invoke(path);
	}

	async Task EnterFolderAsync(string path, Listing entry)
	{
		_request?.Cancel();
		_request?.Dispose();
		_request = new CancellationTokenSource();
		var token = _request.Token;
		var request = new PreviewRequest(++_generation, path, _showHidden, DecodeEdge(_item!));
		try
		{
			var task = _worker.ReadAsync(request, token);
			if (await Task.WhenAny(task, Task.Delay(150, token)) != task && !token.IsCancellationRequested)
			{
				Status.Text = L.FilePreviewLoading;
			}
			var result = await task;
			token.ThrowIfCancellationRequested();
			if (_closed || request.Id != _generation || _item is not { } item || _valid?.Invoke(item) != true)
			{
				return;
			}
			if (result.Kind != PreviewKind.Folder)
			{
				// 没有权限、已删除或属于链接目标时停在当前列表，只在标题下方说明原因。
				Status.Text = Join(L.FilePreviewCantOpen(entry.Name), L.FilePreviewMessage(result.Status));
				return;
			}
			double offset = EntriesScroller()?.VerticalOffset ?? 0;
			_trail.Add(new FolderStop(_folder ?? item.FullPath, FileTitle.Text, _entries, _listingStatus, entry, offset, _bySize, _descending));
			_folder = path;
			FileTitle.Text = entry.Name;
			ShowListing(BuildListing(result.Entries ?? [], false), false);
			Status.Text = _listingStatus = Join(L.FilePreviewCount(Entries.Items.Count), L.FilePreviewMessage(result.Status));
			EntriesScroller()?.ScrollToTop();
			UpdateFolderBack();
			UpdateLayoutMode();
		}
		catch (OperationCanceledException) when (token.IsCancellationRequested)
		{
		}
		catch (Exception ex)
		{
			if (!token.IsCancellationRequested && !_closed)
			{
				Log.Warn($"预览子文件夹读取失败：{ex.GetType().Name}");
				Status.Text = Join(L.FilePreviewCantOpen(entry.Name), L.FilePreviewMessage(PreviewStatus.Invalid));
			}
		}
	}

	// 退回上一层，最多退到最初预览的文件夹。用进入前记下的清单，排序没变时恢复原滚动位置。
	bool LeaveFolder()
	{
		if (_trail.Count == 0 || _kind != PreviewKind.Folder || _closed)
		{
			return false;
		}
		// 作废仍在读取的下一层，避免读完后再压入一层。
		_request?.Cancel();
		++_generation;
		var stop = _trail[^1];
		_trail.RemoveAt(_trail.Count - 1);
		_folder = _trail.Count == 0 ? null : stop.Path;
		FileTitle.Text = stop.Title;
		bool sameOrder = stop.BySize == _bySize && stop.Descending == _descending;
		ShowListing(stop.Entries, false);
		Status.Text = _listingStatus = stop.Status;
		if (Entries.Items.Count > 0)
		{
			Entries.SelectedItem = stop.Selected;
			Entries.UpdateLayout();
			if (sameOrder)
			{
				EntriesScroller()?.ScrollToVerticalOffset(stop.Offset);
			}
			else if (stop.Selected != null)
			{
				Entries.ScrollIntoView(stop.Selected);
			}
		}
		UpdateFolderBack();
		UpdateLayoutMode();
		return true;
	}

	void ResetFolders()
	{
		_trail.Clear();
		_folder = null;
		UpdateFolderBack();
	}

	void UpdateFolderBack()
	{
		bool inside = _trail.Count > 0;
		FolderBack.Visibility = inside ? Visibility.Visible : Visibility.Collapsed;
		FolderBack.ToolTip = inside ? L.FilePreviewBack(_trail[^1].Title) : null;
	}
}
