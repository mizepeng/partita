using System.ComponentModel;
using System.Windows;
using System.Windows.Controls;
using System.Windows.Documents;
using System.Windows.Media;
using System.Windows.Media.Imaging;
using System.Windows.Threading;
using MyDesktop.Core;

namespace MyDesktop.Views;

internal partial class FilePreviewWindow
{
	sealed class Section(string caption, double height = 0, int indent = 0) : INotifyPropertyChanged
	{
		public string Caption => caption;
		public double TileHeight => Preview == null ? height : Math.Clamp(120.0 * Preview.PixelHeight / Preview.PixelWidth, 52, 146);
		public Thickness Indent => new(indent, 0, 0, 0);
		public Visibility PreviewVisibility => height > 0 ? Visibility.Visible : Visibility.Collapsed;
		public TextAlignment Alignment => height > 0 ? TextAlignment.Center : TextAlignment.Left;
		public BitmapSource? Preview { get; private set; }
		public bool Attempted { get; set; }
		public event PropertyChangedEventHandler? PropertyChanged;

		public void SetImage(BitmapSource? image)
		{
			Preview = image;
			Attempted = image != null;
			PropertyChanged?.Invoke(this, new(nameof(Preview)));
			PropertyChanged?.Invoke(this, new(nameof(TileHeight)));
		}
	}

	Section[] _sections = [];
	readonly List<Block> _anchors = [];
	bool _sectionChange;
	bool _sideWanted = true;
	bool _renderingPage;
	bool _fetchingTile;
	int _sideStart;
	int _targetThumb;
	int _lastPageCount;
	string? _pagePath;
	PreviewKind _kind;
	long _version;
	CancellationTokenSource? _tiles;
	readonly Queue<Section> _recent = new();

	void ResetNavigation()
	{
		_tiles?.Cancel();
		_tiles?.Dispose();
		_tiles = null;
		_recent.Clear();
		_pagePath = null;
		_lastPageCount = 0;
		_sideStart = 0;
		_targetThumb = 0;
		_anchors.Clear();
		_sectionChange = true;
		Sections.ItemsSource = null;
		_sectionChange = false;
		_sections = [];
		ToggleSide.Visibility = Sidebar.Visibility = Visibility.Collapsed;
	}

	void SetSections(string title, Section[] items, int current)
	{
		_sections = items;
		SideTitle.Text = title;
		_sectionChange = true;
		Sections.ItemsSource = items;
		_sectionChange = false;
		SelectSection(current);
		UpdateSidebar();
	}

	void SelectSection(int index)
	{
		if ((uint)index >= _sections.Length || Sections.SelectedIndex == index)
		{
			return;
		}
		_sectionChange = true;
		Sections.SelectedIndex = index;
		Sections.ScrollIntoView(_sections[index]);
		_sectionChange = false;
	}

	void UpdateSidebar()
	{
		bool available = _sections.Length > 0 && !_rawMode;
		ToggleSide.Visibility = available ? Visibility.Visible : Visibility.Collapsed;
		bool shown = available && _sideWanted;
		Sidebar.Visibility = shown ? Visibility.Visible : Visibility.Collapsed;
		Sidebar.Width = Math.Min(_kind is PreviewKind.Slides or PreviewKind.Pdf ? 170 : 205, Math.Max(116, ActualWidth * 0.29));
		ToggleSide.SetResourceReference(BackgroundProperty, shown ? "Selection" : "Group");
		if (shown)
		{
			RequestTiles();
		}
	}

	void SectionSelected(object sender, SelectionChangedEventArgs e)
	{
		int index = Sections.SelectedIndex;
		if (_sectionChange || (uint)index >= _sections.Length)
		{
			return;
		}
		if (_kind is PreviewKind.Pdf or PreviewKind.Slides or PreviewKind.Spreadsheet)
		{
			TurnPage(_sideStart + index - _page);
		}
		else if (index < _anchors.Count && AnchorTop(index) is { } top)
		{
			Reader.ScrollToVerticalOffset(Math.Max(0, top - 6));
		}
	}

	/// <summary>
	/// 标题在正文里的纵向位置，正文还没排好版时返回 null。
	/// 只在正文显示着、标题属于当前文档时取位置：文本视图未挂上时 WPF 会直接结束进程，不能交给它判断。
	/// </summary>
	double? AnchorTop(int index)
	{
		var anchor = _anchors[index];
		if (!Body.IsLoaded || !Body.IsVisible || anchor.Parent != Body.Document)
		{
			return null;
		}
		var rect = anchor.ContentStart.GetCharacterRect(LogicalDirection.Forward);
		return rect.IsEmpty ? null : Body.TranslatePoint(rect.TopLeft, TextSurface).Y;
	}

	void ReadingScrolled(object sender, ScrollChangedEventArgs e)
	{
		// 正文控件里面还有一层滚动视图，它的滚动事件也会冒泡到这里，只认阅读区自己的滚动。
		if (e.OriginalSource != Reader || _anchors.Count == 0 || !_article || _rawMode || !Reader.IsVisible)
		{
			return;
		}
		// 文末不能再滚到标题顶端，保留点击的可见标题，避免目录选中项跳回上一节。
		if (Reader.ScrollableHeight > 0 && Reader.VerticalOffset >= Reader.ScrollableHeight - 1)
		{
			int current = Sections.SelectedIndex;
			if ((uint)current >= _anchors.Count || AnchorTop(current) is not { } top || top < Reader.VerticalOffset - 1)
			{
				SelectSection(_anchors.Count - 1);
			}
			return;
		}
		int low = 0;
		int high = _anchors.Count;
		while (low < high)
		{
			int middle = (low + high) / 2;
			if (AnchorTop(middle) is not { } top)
			{
				return;
			}
			if (top <= Reader.VerticalOffset + 10)
			{
				low = middle + 1;
			}
			else
			{
				high = middle;
			}
		}
		SelectSection(Math.Max(0, low - 1));
	}

	void ShowPages(FenceItem item, PreviewResult result)
	{
		_pages = result.Pages;
		bool slides = result.Kind == PreviewKind.Slides;
		PageLabel.Text = slides ? L.FilePreviewSlide(_page + 1, _pages) : L.FilePreviewPage(_page + 1, _pages);
		BackPage.IsEnabled = _page > 0;
		ForwardPage.IsEnabled = _page + 1 < _pages;
		Pages.Visibility = Visibility.Visible;
		if (_lastPageCount != _pages || _version != result.ModifiedUtc || _page < _sideStart || _page >= _sideStart + _sections.Length)
		{
			ResetNavigation();
			_pagePath = item.FullPath;
			_lastPageCount = _pages;
			_version = result.ModifiedUtc;
			_tiles = new CancellationTokenSource();
			// 极长文档的目录分段创建，避免按文件声明的总页数分配图片。
			_sideStart = _page / PreviewProtocol.LayoutSpan * PreviewProtocol.LayoutSpan;
			var items = Enumerable.Range(_sideStart, Math.Min(_pages - _sideStart, PreviewProtocol.LayoutSpan))
					.Select(i => new Section((i + 1).ToString(), slides ? 69 : 144)).ToArray();
			SetSections(slides ? L.FilePreviewDeck : L.FilePreviewPages, items, _page - _sideStart);
		}
		SelectSection(_page - _sideStart);
		RequestTiles();
	}

	void SectionsScrolled(object sender, ScrollChangedEventArgs e)
	{
		if (e.VerticalChange != 0 || e.ExtentHeightChange != 0 || e.ViewportHeightChange != 0)
		{
			RequestTiles();
		}
	}

	void RequestTiles()
	{
		// 主视图里缺像素的 PDF 页面优先，补齐后再生成目录缩略图。
		if (_continuous && (_fetchingSheet || NextSheet() != null))
		{
			RequestSheets();
			return;
		}
		if (_tiles == null || _fetchingTile || _renderingPage || _closed || Sidebar.Visibility != Visibility.Visible)
		{
			return;
		}
		_fetchingTile = true;
		Dispatcher.BeginInvoke(DispatcherPriority.Background, () => _ = FetchTileAsync());
	}

	async Task FetchTileAsync()
	{
		var series = _tiles;
		bool more = false;
		try
		{
			if (series == null || _renderingPage || _closed || _pagePath == null || !Sidebar.IsVisible ||
					ItemOps.FindDescendant<VirtualizingStackPanel>(Sections) is not { } panel)
			{
				return;
			}
			// 只解码当前可见区域及虚拟化面板预留的邻页，始终只有一条缩略图请求。
			var candidates = panel.Children.OfType<ListBoxItem>()
					.Where(c => c.IsVisible && c.TranslatePoint(new Point(), Sections).Y is var y && y > -2 * c.ActualHeight && y < Sections.ActualHeight + c.ActualHeight)
					.Select(c => Sections.ItemContainerGenerator.IndexFromContainer(c)).Take(20)
					.Where(i => (uint)i < _sections.Length && !_sections[i].Attempted)
					.OrderBy(i => Math.Abs(i - _targetThumb)).ToArray();
			if (candidates.Length == 0)
			{
				return;
			}
			int index = candidates[0];
			_targetThumb = index;
			var tile = _sections[index];
			tile.Attempted = true;
			var token = series.Token;
			var result = await _worker.ReadAsync(new(0, _pagePath, _showHidden, 240, _sideStart + index), token);
			token.ThrowIfCancellationRequested();
			if (result.Pixels != null && result.ModifiedUtc == _version && result.Pages == _pages && result.Kind == _kind)
			{
				var bitmap = BitmapSource.Create(result.Width, result.Height, 96, 96, PixelFormats.Pbgra32, null, result.Pixels, result.Width * 4);
				bitmap.Freeze();
				tile.SetImage(bitmap);
				_recent.Enqueue(tile);
				if (_recent.Count > 24)
				{
					_recent.Dequeue().SetImage(null);
				}
			}
			more = candidates.Length > 1;
		}
		catch (OperationCanceledException)
		{
		}
		catch (Exception ex)
		{
			Log.Warn($"预览缩略图生成失败：{ex.GetType().Name}");
		}
		finally
		{
			_fetchingTile = false;
			if (more || series != _tiles)
			{
				RequestTiles();
			}
		}
	}
}
