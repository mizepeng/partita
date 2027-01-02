using System.ComponentModel;
using System.Windows;
using System.Windows.Controls;
using System.Windows.Input;
using System.Windows.Interop;
using System.Windows.Media;
using MyDesktop.Core;
using MyDesktop.Models;
using MyDesktop.Native;
using MyDesktop.Services;
using static MyDesktop.Native.NativeMethods;

namespace MyDesktop.Views;

/// <summary>
/// 速览时弹出的搜索框：立即匹配桌面图标，异步补充用户已启用的本机文件结果。
/// 弹在鼠标所在显示器的上方，失去焦点时收起；Esc、再按一次快捷键由速览统一处理（FenceManager.EndPeek）。
/// </summary>
internal partial class SearchWindow : Window
{
	/// <summary>
	/// 四周给阴影留的宽度。
	/// </summary>
	public static readonly Thickness ShadowMargin = new(GlassOcclusion.FloatingMargin);

	/// <summary>
	/// 还没输入时：常用最多列 4 个，常用和全部合起来最多 10 行，全部只列前面一部分。
	/// </summary>
	const int MaxFrequent = 4;

	const int MaxBrowseRows = 10;

	/// <summary>
	/// 一个候选图标、它所在的位置（哪个分区，或桌面上）和隐私模式下按哪个区域打码（构建时写明，不从名称、路径反推）。
	/// </summary>
	public sealed record Entry(FenceItem Item, string Location, PrivacyArea Area, bool RequiresQuery = false);

	/// <summary>
	/// 结果列表的一行：分类标题（常用、全部）或一个图标，只有图标行能选中。
	/// 用类而不是记录：同一个图标可能同时出现在常用和全部里，两行要是不同的对象，列表才能分别选中。
	/// </summary>
	public sealed class Row : INotifyPropertyChanged
	{
		public event PropertyChangedEventHandler? PropertyChanged;

		public string? Header { get; init; }

		public Entry? Entry { get; init; }

		public SearchFile? File { get; init; }

		public string Query { get; init; } = "";

		public bool IsFileGroup { get; init; }

		public string? ExpandLabel { get; init; }

		public string? Provider { get; init; }

		public string? FileName => Path.GetFileName(File?.Path);

		public string? Folder
		{
			get
			{
				string? folder = Path.GetDirectoryName(File?.Path);
				if (folder is not { Length: > 56 })
				{
					return folder;
				}
				int boundary = folder.IndexOf('\\', folder.Length - 49);
				if (boundary >= 0)
				{
					return folder[..3] + "…" + folder[boundary..];
				}
				int start = folder.Length - 48;
				return folder[..3] + "…" + folder[(char.IsLowSurrogate(folder[start]) ? start + 1 : start)..];
			}
		}

		public bool IsSelectable => Entry != null || File != null;

		/// <summary>
		/// 隐私模式下这一行按来源区域要打码的内容，由 ResultContainer 样式里的触发器设到行上。
		/// 「桌面」行的位置文字不是分区标题，桌面图标区域的 Titles 始终为 false。
		/// </summary>
		PrivacyMask Mask => Entry is { } entry ? Privacy.Current.For(entry.Area) : default;

		public bool IconsObscured => Mask.Icons;

		public bool NamesObscured => Mask.Names;

		public bool TitlesObscured => Mask.Titles;

		public void NotifyPrivacyChanged()
		{
			PropertyChanged?.Invoke(this, new PropertyChangedEventArgs(nameof(IconsObscured)));
			PropertyChanged?.Invoke(this, new PropertyChangedEventArgs(nameof(NamesObscured)));
			PropertyChanged?.Invoke(this, new PropertyChangedEventArgs(nameof(TitlesObscured)));
		}
	}

	readonly Action<FenceItem> _open;
	List<Entry> _entries = [];
	Row? _pressedRow;
	IntPtr _hwnd;
	// 弹出位置的工作区和窗口上边（物理像素），结果变多时窗口往上挪，不伸出屏幕
	RECT _workArea;
	int _preferredTop;

	public SearchWindow(Action<FenceItem> open, FenceManager manager, EverythingStartup? startup = null)
	{
		_open = open;
		_manager = manager;
		_startup = startup ?? new();
		InitializeComponent();
		TextCompositionManager.AddPreviewTextInputStartHandler(QueryBox, BeginComposition);
		TextCompositionManager.AddPreviewTextInputUpdateHandler(QueryBox, BeginComposition);
		TextCompositionManager.AddPreviewTextInputHandler(QueryBox, FinishComposition);
		Closed += (_, _) =>
		{
			_manager.Glass.SetFloatingWindow(0);
			StopSession();
			_everything.Dispose();
		};
		PreviewKeyDown += OnPreviewKeyDown;
		// 点分区、图标层等本程序的窗口时，这里是在系统激活那个窗口的半途被调用的：此时同步隐藏，系统会改去激活别的程序，
		// 打断这次激活并吞掉这次鼠标按下，双击图标只剩一下而打不开。所以等激活完成再收起，期间又被激活了就不收。
		Deactivated += (_, _) => Dispatcher.InvokeAsync(() =>
		{
			if (!IsActive)
			{
				Dismiss();
			}
		});
		SizeChanged += (_, _) => KeepOnScreen();
		// 分区盖着搜索框时，鼠标移到露出来的部分或接着打字就让搜索框回到上面
		MouseEnter += (_, _) => _manager.RaisePeekSearch();
		PreviewKeyDown += (_, _) => _manager.RaisePeekSearch();
		Privacy.ApplyShared(this, Privacy.Current);
		Privacy.Changed += ApplyPrivacy;
		Closed += (_, _) => Privacy.Changed -= ApplyPrivacy;
	}

	/// <summary>
	/// 行来自不同区域，窗口上只设露出时机和模糊程度，各行按自己的区域由样式里的触发器打码；开着时改了隐私设置，各行跟着刷新。
	/// </summary>
	void ApplyPrivacy()
	{
		Privacy.ApplyShared(this, Privacy.Current);
		if (ResultsList.ItemsSource is List<Row> rows)
		{
			foreach (var row in rows)
			{
				row.NotifyPrivacyChanged();
			}
		}
	}

	protected override void OnSourceInitialized(EventArgs e)
	{
		base.OnSourceInitialized(e);
		_hwnd = new WindowInteropHelper(this).Handle;
		// 不出现在任务栏和 Alt+Tab 里
		long exStyle = GetWindowLongPtr(_hwnd, GWL_EXSTYLE).ToInt64();
		SetWindowLongPtr(_hwnd, GWL_EXSTYLE, new IntPtr((exStyle | WS_EX_TOOLWINDOW) & ~WS_EX_APPWINDOW));
		// 分区盖在搜索框上时，液态玻璃要透出搜索框，而不是它后面的程序
		_manager.Glass.SetFloatingWindow(_hwnd);
	}

	/// <summary>
	/// 在鼠标所在的显示器上弹出，候选是此刻分区里和桌面上的全部图标。
	/// </summary>
	public void Popup(List<Entry> entries)
	{
		StopSession();
		_entries = entries;
		ApplyTheme();
		QueryBox.Text = string.Empty;
		UpdateResults();
		_hwnd = new WindowInteropHelper(this).EnsureHandle();
		var monitor = MonitorFromPoint(NativeMethods.GetCursorPos(), MONITOR_DEFAULTTONEAREST);
		var (work, scale) = GetMonitorWorkArea(monitor);
		int width = (int)Math.Round(Width * scale);
		_workArea = work;
		_preferredTop = work.Top + work.Height / 5;
		SetWindowPos(_hwnd, HWND_TOPMOST, work.Left + (work.Width - width) / 2, _preferredTop, 0, 0, SWP_NOSIZE | SWP_NOACTIVATE);
		ResultsList.MaxHeight = Math.Max(90, work.Height / scale - 150);
		Show();
		StartSession();
		KeepOnScreen();
		Activate();
		// 按下全局快捷键时本程序有权切换前台
		SetForegroundWindow(_hwnd);
		QueryBox.Focus();
	}

	/// <summary>
	/// 回到所有置顶窗口之上，不改变焦点。
	/// </summary>
	public void BringToTop() => SetWindowPos(_hwnd, HWND_TOPMOST, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);

	/// <summary>
	/// 窗口高度随结果变化：放得下时停在原来的位置，屏幕矮、结果多时往上挪，底边不伸出工作区。
	/// </summary>
	void KeepOnScreen()
	{
		if (!IsVisible || _hwnd == IntPtr.Zero)
		{
			return;
		}
		var rect = GetWindowRect(_hwnd);
		int top = Math.Max(_workArea.Top, Math.Min(_preferredTop, _workArea.Bottom - rect.Height));
		if (top != rect.Top)
		{
			SetWindowPos(_hwnd, IntPtr.Zero, rect.Left, top, 0, 0, SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE);
		}
	}

	/// <summary>
	/// 密码锁或搜索范围变化时同步刷新常用、全部和当前查询，不改变输入或焦点。
	/// </summary>
	public void RefreshEntries(List<Entry> entries)
	{
		_entries = entries;
		ResetScope();
	}

	public void Dismiss()
	{
		StopSession();
		if (IsVisible)
		{
			Hide();
		}
		// 不留着图标的引用
		_entries = [];
		_pressedRow = null;
		ResultsList.ItemsSource = null;
	}

	void ApplyTheme()
	{
		bool dark = SystemTheme.IsDark();
		SetBrush("SearchBackground", dark ? 0xFA2B2B2Bu : 0xFAF9F9F9u);
		SetBrush("SearchBorder", dark ? 0x33FFFFFFu : 0x1F000000u);
		SetBrush("SearchForeground", dark ? 0xFFFFFFFFu : 0xFF1B1B1Bu);
		SetBrush("SearchSecondary", dark ? 0x99FFFFFFu : 0x8A000000u);
		SetBrush("SearchHover", dark ? 0x12FFFFFFu : 0x0A000000u);
		SetBrush("SearchSelected", dark ? 0x24FFFFFFu : 0x14000000u);
		SetBrush("SearchHit", dark ? 0xFFFFBA70u : 0xFF9B4000u);
	}

	void SetBrush(string key, uint argb)
	{
		var brush = new SolidColorBrush(Color.FromArgb((byte)(argb >> 24), (byte)(argb >> 16), (byte)(argb >> 8), (byte)argb));
		brush.Freeze();
		Resources[key] = brush;
	}

	static ScrollViewer? FindScrollViewer(DependencyObject parent)
	{
		if (parent is ScrollViewer viewer)
		{
			return viewer;
		}
		for (int i = 0; i < VisualTreeHelper.GetChildrenCount(parent); i++)
		{
			if (FindScrollViewer(VisualTreeHelper.GetChild(parent, i)) is { } found)
			{
				return found;
			}
		}
		return null;
	}

	void QueryBox_TextChanged(object sender, TextChangedEventArgs e)
	{
		CancelQuery();
		UpdateResults();
		if (!_composing)
		{
			BeginQuery();
		}
	}

	/// <summary>
	/// 还没输入时分「常用」和「全部」两类列出：常用按打开记录排（还没有记录时不列），全部按分区、桌面的顺序只列前面一部分。
	/// 输入后先排桌面，再在当前输入的同一轮次追加文件。
	/// </summary>
	void UpdateResults(bool keepSelection = false, bool arriving = false)
	{
		_pressedRow = null;
		var selected = ResultsList.SelectedItem as Row;
		var scroll = FindScrollViewer(ResultsList);
		double offset = scroll?.VerticalOffset ?? 0;
		Placeholder.Visibility = QueryBox.Text.Length == 0 ? Visibility.Visible : Visibility.Collapsed;
		var query = PinyinMatcher.NormalizeQuery(QueryBox.Text);
		var rows = new List<Row>();
		int more = 0;
		if (query.Length == 0)
		{
			// 允许主动搜索加锁图标时，也不在速览刚弹出或清空输入后直接展示。
			var browse = _entries.Where(entry => !entry.RequiresQuery).ToList();
			var frequent = browse
					.Select(entry => (Entry: entry, Score: UsageStats.Score(entry.Item.FullPath)))
					.Where(x => x.Score > 0)
					.OrderByDescending(x => x.Score)
					.Take(MaxFrequent)
					.Select(x => x.Entry)
					.ToList();
			if (frequent.Count > 0)
			{
				rows.Add(new Row { Header = L.SearchFrequent });
				rows.AddRange(frequent.Select(entry => new Row { Entry = entry }));
			}
			if (browse.Count > 0)
			{
				int shown = Math.Min(browse.Count, MaxBrowseRows - frequent.Count);
				rows.Add(new Row { Header = L.SearchAll });
				rows.AddRange(browse.Take(shown).Select(entry => new Row { Entry = entry }));
				more = browse.Count - shown;
			}
		}
		else
		{
			AppendMatches(rows, query);
		}
		ResultsList.ItemsSource = rows;
		// 未输入新词时保留原选中项。仅本地没有命中时，才选中刚到达的第一条文件。
		ResultsList.SelectedItem = !keepSelection || arriving && selected == null && _desktop.Count == 0
				? rows.FirstOrDefault(r => r.IsSelectable)
				: rows.FirstOrDefault(r => r.Entry != null && r.Entry.Item == selected?.Entry?.Item || r.File != null && r.File.Path == selected?.File?.Path);
		scroll?.ScrollToVerticalOffset(keepSelection ? offset : 0);
		NoResultText.Text = _building ? L.SearchIndexBuilding : _waiting ? L.SearchingFiles : _endpoint == null ? L.SearchNoResult : L.SearchNoMatches;
		ResultsList.Visibility = rows.Count > 0 ? Visibility.Visible : Visibility.Collapsed;
		NoResultText.Visibility = query.Length > 0 && rows.Count == 0 ? Visibility.Visible : Visibility.Collapsed;
		// 搜到了桌面图标时，正在建索引写在结果下面
		bool building = _building && rows.Count > 0;
		MoreText.Text = _externalUnavailable ? L.ExternalSearchFallback : building ? L.SearchIndexBuilding : _truncated ? L.RefineFileSearch : L.SearchMore(more);
		MoreText.Visibility = _externalUnavailable || building || _truncated || more > 0 ? Visibility.Visible : Visibility.Collapsed;
		// 桌面上一个图标都没有、也没输入时只留搜索框
		ResultsPanel.Visibility = query.Length == 0 && rows.Count == 0 ? Visibility.Collapsed : Visibility.Visible;
	}

	void OnPreviewKeyDown(object sender, KeyEventArgs e)
	{
		if (_composing || e.Key == Key.ImeProcessed)
		{
			return;
		}
		switch (e.Key)
		{
			case Key.Escape:
				Dismiss();
				e.Handled = true;
				break;
			case Key.Down:
				MoveSelection(1);
				e.Handled = true;
				break;
			case Key.Up:
				MoveSelection(-1);
				e.Handled = true;
				break;
			case Key.Tab:
				SwitchGroup();
				e.Handled = true;
				break;
			case Key.Enter:
				OpenSelected((Keyboard.Modifiers & ModifierKeys.Control) != 0);
				e.Handled = true;
				break;
		}
	}

	/// <summary>
	/// 上下键在图标行之间移动，跳过分类标题，到头后从另一头接着走。
	/// </summary>
	void MoveSelection(int delta)
	{
		if (ResultsList.ItemsSource is not List<Row> rows || !rows.Any(r => r.IsSelectable))
		{
			return;
		}
		// 没有选中时从头（向下）或从尾（向上）开始
		int index = ResultsList.SelectedIndex >= 0 ? ResultsList.SelectedIndex : delta > 0 ? -1 : rows.Count;
		do
		{
			index = ((index + delta) % rows.Count + rows.Count) % rows.Count;
		}
		while (!rows[index].IsSelectable);
		ResultsList.SelectedIndex = index;
		ResultsList.ScrollIntoView(rows[index]);
	}

	void OpenSelected(bool locate = false)
	{
		if (ResultsList.SelectedItem is Row { File: { } file })
		{
			ActivateFile(file, locate);
		}
		else if (!locate && ResultsList.SelectedItem is Row { Entry: { } entry })
		{
			Dismiss();
			_open(entry.Item);
		}
	}

	Row? ClickedRow(MouseButtonEventArgs e) =>
			(ItemsControl.ContainerFromElement(ResultsList, (DependencyObject)e.OriginalSource) as ListBoxItem)?.DataContext as Row;

	void ResultsList_PreviewMouseLeftButtonDown(object sender, MouseButtonEventArgs e)
	{
		_pressedRow = null;
		for (var current = e.OriginalSource as DependencyObject; current != null && current != ResultsList;
				current = current is Visual ? VisualTreeHelper.GetParent(current) : LogicalTreeHelper.GetParent(current))
		{
			if (current is Button)
			{
				return;
			}
		}
		_pressedRow = ClickedRow(e);
		if (_pressedRow is { IsSelectable: false })
		{
			e.Handled = true;
		}
	}

	void ResultsList_PreviewMouseLeftButtonUp(object sender, MouseButtonEventArgs e)
	{
		// 按下和松开之间搜索范围可能变化，不能打开补到同一位置的另一行。
		var pressed = _pressedRow;
		_pressedRow = null;
		if (pressed is { IsSelectable: true } && pressed == ClickedRow(e))
		{
			ResultsList.SelectedItem = pressed;
			OpenSelected();
		}
	}
}
