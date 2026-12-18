using System.Windows;
using System.Windows.Controls;
using System.Windows.Media;
using System.Windows.Media.Imaging;
using System.Windows.Threading;
using MyDesktop.Core;

namespace MyDesktop.Views;

/// <summary>
/// PDF 连续阅读：同一分段（最多 PreviewProtocol.LayoutSpan 页）按各页尺寸从上到下排成一列，滚动条贯穿整段。
/// 只给视口及上下各一页创建控件并向工作进程请求像素，滚出去就释放，内存只随屏幕上的页数增长。
/// </summary>
internal partial class FilePreviewWindow
{
	const double SheetMargin = 8;
	const double SheetGap = 12;
	// 预览窗口滚动条的宽度。连续阅读几乎总要竖向滚动，适应宽度时预先让出。
	const double SheetBar = 11;

	sealed class Sheet
	{
		public Sheet(int index)
		{
			Index = index;
			Picture = new Image { Stretch = Stretch.Fill, Tag = this };
			RenderOptions.SetBitmapScalingMode(Picture, BitmapScalingMode.HighQuality);
			var stack = new Grid();
			stack.Children.Add(Picture);
			stack.Children.Add(Layer);
			// PDF 页面按白底渲染，占位也用白色，像素到达时不闪色。
			View = new Border { Child = stack, Tag = this, Background = Brushes.White };
		}

		public int Index { get; }
		public Border View { get; }
		public Image Picture { get; }
		public SelectionLayer Layer { get; } = new();
		public int Edge { get; private set; }
		// 已经请求过的长边像素，失败后不会对同一尺寸反复请求。
		public int Requested { get; set; }

		public void Show(BitmapSource image)
		{
			Picture.Source = image;
			Edge = Math.Max(image.PixelWidth, image.PixelHeight);
			Requested = Math.Max(Requested, Edge);
		}
	}

	bool _continuous;
	Size[] _sheetSizes = [];
	double[] _sheetTops = [];
	double _sheetWidest;
	double _sheetFactor;
	// 点目录、翻页按钮或按键跳到的页。用户自己滚动之前一直把它当作当前页，避免短页或页底被相邻页抢走。
	int _sheetTarget = -1;
	// 跳转请求的滚动位置。ScrollViewer 在之后的排版周期里才执行滚动命令，执行前收到的滚动通知仍是旧位置，不能据此改页码或释放控件。
	double _sheetPending = double.NaN;
	bool _fetchingSheet;
	CancellationTokenSource? _sheetSeries;
	readonly Dictionary<int, Sheet> _sheets = [];

	bool ShowSheets(PreviewResult result, BitmapSource? image, bool paging)
	{
		ClearSheets();
		int count = Math.Min(PreviewProtocol.LayoutSpan, result.Pages - _sideStart);
		if (result.PageSizes is not { } sizes || image == null || count < 1 || sizes.Length != count * 2 || _page < _sideStart || _page >= _sideStart + count)
		{
			return false;
		}
		_continuous = true;
		_sheetSizes = Enumerable.Range(0, count).Select(i => new Size(sizes[2 * i], sizes[2 * i + 1])).ToArray();
		_sheetWidest = _sheetSizes.Max(s => s.Width);
		_sheetSeries = new CancellationTokenSource();
		Picture.Source = null;
		Picture.Visibility = Visibility.Collapsed;
		Sheets.Visibility = Visibility.Visible;
		if (!paging)
		{
			_zoom = 1;
		}
		LayoutSheets();
		EnsureSheet(_page - _sideStart).Show(image);
		CanvasArea.ScrollToLeftEnd();
		ScrollToSheet(_page - _sideStart);
		return true;
	}

	void ClearSheets()
	{
		_sheetSeries?.Cancel();
		_sheetSeries?.Dispose();
		_sheetSeries = null;
		_sheets.Clear();
		Sheets.Children.Clear();
		_sheetSizes = [];
		_sheetTops = [];
		_sheetFactor = 0;
		_sheetTarget = -1;
		_sheetPending = double.NaN;
		_continuous = false;
		ClearSheetText();
		Sheets.Visibility = Visibility.Collapsed;
		Picture.Visibility = Visibility.Visible;
	}

	// 适应宽度：整段里最宽的页撑满视口宽度，所有页按同一比例缩放，保持页与页之间原有的大小关系。
	// 多减 1 DIP 吸收分数缩放下的取整误差，避免适应时出现横向滚动条。
	void LayoutSheets()
	{
		double width = CanvasArea.ActualWidth > 0 ? CanvasArea.ActualWidth : Viewport.ActualWidth;
		if (!_continuous || width < 1)
		{
			return;
		}
		double fit = (width - 2 * SheetMargin - SheetBar - 1) / _sheetWidest;
		_sheetFactor = Math.Max(0.001, fit) * _zoom;
		_sheetTops = new double[_sheetSizes.Length];
		double y = SheetMargin;
		for (int i = 0; i < _sheetSizes.Length; i++)
		{
			_sheetTops[i] = y;
			y += _sheetSizes[i].Height * _sheetFactor + SheetGap;
		}
		Sheets.Width = _sheetWidest * _sheetFactor + 2 * SheetMargin;
		Sheets.Height = y - SheetGap + SheetMargin;
		foreach (var sheet in _sheets.Values)
		{
			PlaceSheet(sheet);
		}
		Scale.Text = $"{_zoom:P0}";
		UpdateZoomButtons();
	}

	void PlaceSheet(Sheet sheet)
	{
		var size = _sheetSizes[sheet.Index];
		sheet.View.Width = Math.Max(1, size.Width * _sheetFactor);
		sheet.View.Height = Math.Max(1, size.Height * _sheetFactor);
		Canvas.SetLeft(sheet.View, SheetMargin + (_sheetWidest - size.Width) * _sheetFactor / 2);
		Canvas.SetTop(sheet.View, _sheetTops[sheet.Index]);
	}

	Sheet EnsureSheet(int index)
	{
		if (!_sheets.TryGetValue(index, out var sheet))
		{
			sheet = new Sheet(index);
			_sheets[index] = sheet;
			PlaceSheet(sheet);
			Sheets.Children.Add(sheet.View);
			UpdateSelectionLayer(sheet);
		}
		return sheet;
	}

	// 改变缩放或视口大小后重新排版，视口里 point 处的页面内容保持在原位。
	void RelayoutSheets(double zoom, Point point)
	{
		// 刚跳到某页时滚动命令可能还没执行，界面上仍是旧位置，按目标页重新对齐，不按画面取锚点。
		if (_sheetTarget >= 0 && _sheetTops.Length > 0)
		{
			int target = _sheetTarget;
			_zoom = zoom;
			LayoutSheets();
			ScrollToSheet(target);
			return;
		}
		if (_sheetTops.Length == 0 || _sheetFactor <= 0 || !Sheets.IsVisible)
		{
			_zoom = zoom;
			LayoutSheets();
			return;
		}
		var at = CanvasArea.TranslatePoint(point, Sheets);
		int index = SheetAt(at.Y);
		double height = _sheetSizes[index].Height * _sheetFactor;
		double down = (at.Y - _sheetTops[index]) / height;
		double across = (at.X - SheetMargin) / _sheetFactor;
		_zoom = zoom;
		LayoutSheets();
		double y = _sheetTops[index] + down * _sheetSizes[index].Height * _sheetFactor;
		double x = SheetMargin + across * _sheetFactor;
		// 画布比视口窄时居中且不能横向滚动，比视口矮时同理。滚动位置在下一次排版时按新的范围生效。
		CanvasArea.ScrollToHorizontalOffset(Math.Max(0, x - point.X));
		CanvasArea.ScrollToVerticalOffset(Math.Max(0, y - point.Y));
	}

	// 顶端不高于 y 的最后一页；y 在页间空白里时算上一页。
	int SheetAt(double y)
	{
		int low = 0;
		int high = _sheetTops.Length;
		while (low < high)
		{
			int middle = (low + high) / 2;
			if (_sheetTops[middle] <= y)
			{
				low = middle + 1;
			}
			else
			{
				high = middle;
			}
		}
		return Math.Clamp(low - 1, 0, _sheetTops.Length - 1);
	}

	void ScrollToSheet(int index)
	{
		_sheetTarget = index;
		double pending = Math.Max(0, _sheetTops[index] - SheetMargin);
		_sheetPending = pending;
		CanvasArea.ScrollToVerticalOffset(pending);
		// 位置本来就对时不会有滚动通知。排版做完后撤掉等待，免得之后拖动滚动条也被当成旧位置忽略。
		Dispatcher.BeginInvoke(DispatcherPriority.Background, () =>
		{
			if (_sheetPending.Equals(pending))
			{
				_sheetPending = double.NaN;
			}
		});
		SetSheetPage(_sideStart + index);
	}

	// 跳到整份文档里的某一页：在本段内就滚过去，跨段时重新读取那一段。
	void GoToPage(int page)
	{
		page = Math.Clamp(page, 0, Math.Max(0, _pages - 1));
		if (_continuous && page >= _sideStart && page < _sideStart + _sheetSizes.Length)
		{
			ScrollToSheet(page - _sideStart);
		}
		else
		{
			TurnPage(page - _page);
		}
	}

	void SetSheetPage(int page)
	{
		// 跨段读取期间 _page 是正在读取的页，保持不变，读完由新段重新对齐。
		if (_renderingPage || page == _page && PageLabel.Text.Length > 0)
		{
			return;
		}
		_page = page;
		PageLabel.Text = L.FilePreviewPage(_page + 1, _pages);
		BackPage.IsEnabled = _page > 0;
		ForwardPage.IsEnabled = _page + 1 < _pages;
		SelectSection(_page - _sideStart);
	}

	void SheetsScrolled(object sender, ScrollChangedEventArgs e)
	{
		// 跨段重新读取期间旧段仍在显示，不能用它改写正要读取的页码。
		if (!_continuous || _renderingPage || _sheetTops.Length == 0 || !Sheets.IsVisible)
		{
			return;
		}
		if (!double.IsNaN(_sheetPending))
		{
			if (Math.Abs(CanvasArea.VerticalOffset - Math.Min(_sheetPending, CanvasArea.ScrollableHeight)) > 1)
			{
				return;
			}
			_sheetPending = double.NaN;
		}
		double top = -Sheets.TranslatePoint(new Point(), CanvasArea).Y;
		double bottom = top + CanvasArea.ViewportHeight;
		int first = SheetAt(top);
		if (_sheetTops[first] + _sheetSizes[first].Height * _sheetFactor < top && first + 1 < _sheetTops.Length)
		{
			first++;
		}
		int last = Math.Max(first, SheetAt(bottom));
		int keepFrom = Math.Max(0, first - 1);
		int keepTo = Math.Min(_sheetTops.Length - 1, last + 1);
		foreach (var index in _sheets.Keys.Where(i => i < keepFrom || i > keepTo).ToArray())
		{
			Sheets.Children.Remove(_sheets[index].View);
			_sheets.Remove(index);
		}
		for (int i = keepFrom; i <= keepTo; i++)
		{
			EnsureSheet(i);
		}
		if (_sheetTarget < first || _sheetTarget > last)
		{
			_sheetTarget = -1;
		}
		SetSheetPage(_sideStart + (_sheetTarget >= 0 ? _sheetTarget : MostVisible(first, last, top, bottom)));
		RequestSheets();
	}

	// 露出比例最大的一页，比例相同时取靠前的；滚到底时取最后一页。
	int MostVisible(int first, int last, double top, double bottom)
	{
		if (CanvasArea.ScrollableHeight >= 1 && CanvasArea.VerticalOffset >= CanvasArea.ScrollableHeight - 1)
		{
			return last;
		}
		int best = first;
		double share = -1;
		for (int i = first; i <= last; i++)
		{
			double height = _sheetSizes[i].Height * _sheetFactor;
			double shown = Math.Min(bottom, _sheetTops[i] + height) - Math.Max(top, _sheetTops[i]);
			if (shown / height > share + 0.01)
			{
				share = shown / height;
				best = i;
			}
		}
		return best;
	}

	// 用户自己滚动、拖动或缩放后，当前页改由视口里露出最多的页决定。
	void ReleaseSheetTarget()
	{
		_sheetTarget = -1;
		_sheetPending = double.NaN;
	}

	// 当前缩放下这一页在屏幕上的长边像素，按 64 取整，避免缩放时每一级都重新渲染。
	int SheetEdge(int index)
	{
		var size = _sheetSizes[index];
		double pixels = Math.Max(size.Width, size.Height) * _sheetFactor * VisualTreeHelper.GetDpi(this).DpiScaleX;
		return Math.Clamp((int)Math.Ceiling(pixels / 64) * 64, 256, PreviewProtocol.MaxEdge);
	}

	// 视口里的页优先，其次是上下各留的一页。像素不够当前缩放的八成时重新渲染。
	(Sheet Sheet, int Edge)? NextSheet()
	{
		if (!_continuous || _sheetTops.Length == 0)
		{
			return null;
		}
		int current = _page - _sideStart;
		foreach (var sheet in _sheets.Values.OrderBy(s => Math.Abs(s.Index - current)))
		{
			int edge = SheetEdge(sheet.Index);
			if (sheet.Requested == 0 || sheet.Requested < edge * 0.8)
			{
				return (sheet, edge);
			}
		}
		return null;
	}

	void RequestSheets()
	{
		if (!_continuous || _fetchingSheet || _renderingPage || _closed || _sheetSeries == null || NextSheet() == null && NextText() == null)
		{
			return;
		}
		_fetchingSheet = true;
		Dispatcher.BeginInvoke(DispatcherPriority.Background, () => _ = FetchSheetAsync());
	}

	async Task FetchSheetAsync()
	{
		var series = _sheetSeries;
		try
		{
			if (series == null || _renderingPage || _closed || _pagePath == null)
			{
				return;
			}
			var token = series.Token;
			if (NextSheet() is not var (sheet, edge))
			{
				if (NextText() is { } reading)
				{
					await FetchTextAsync(reading, token);
				}
				return;
			}
			sheet.Requested = edge;
			var result = await _worker.ReadAsync(new(0, _pagePath, _showHidden, edge, _sideStart + sheet.Index), token);
			token.ThrowIfCancellationRequested();
			if (result.Pixels is { } pixels && result.Kind == PreviewKind.Pdf && result.ModifiedUtc == _version && result.Pages == _pages)
			{
				var image = await Task.Run(() =>
				{
					var bitmap = BitmapSource.Create(result.Width, result.Height, 96, 96, PixelFormats.Pbgra32, null, pixels, result.Width * 4);
					bitmap.Freeze();
					return bitmap;
				}, token);
				result.Pixels = null;
				if (series == _sheetSeries && _sheets.TryGetValue(sheet.Index, out var shown) && shown == sheet)
				{
					sheet.Show(image);
				}
			}
		}
		catch (OperationCanceledException)
		{
		}
		catch (Exception ex)
		{
			Log.Warn($"PDF 页面渲染失败：{ex.GetType().Name}");
		}
		finally
		{
			_fetchingSheet = false;
			if (series == _sheetSeries && !_closed)
			{
				if (NextSheet() != null || NextText() != null)
				{
					RequestSheets();
				}
				else
				{
					RequestTiles();
				}
			}
		}
	}
}
