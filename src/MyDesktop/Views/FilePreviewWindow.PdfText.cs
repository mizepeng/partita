using System.Text;
using System.Windows;
using System.Windows.Controls;
using System.Windows.Input;
using System.Windows.Media;
using System.Windows.Threading;
using MyDesktop.Core;

namespace MyDesktop.Views;

/// <summary>
/// PDF 文字选择：工作进程解析出每页的文字层（字符和位置），界面在页面图像上画选区。
/// 从文字上按下拖动是选择，从空白处拖动仍是平移；选区可以跨页，复制时缺的页从工作进程补读纯文字。
/// 扫描件等没有文字层的页面没有可选的字。
/// </summary>
internal partial class FilePreviewWindow
{
	// 界面保留的带位置文字页数，超出后丢掉最久未用的。复制时缺的页另行读取，不依赖这里。
	const int TextCacheSize = 48;

	/// <summary>
	/// 页面图像上的选区，不参与命中测试，鼠标消息照旧落在页面图像上。
	/// </summary>
	sealed class SelectionLayer : FrameworkElement
	{
		public List<Rect> Areas { get; } = [];
		public Brush? Fill { get; set; }

		public SelectionLayer()
		{
			IsHitTestVisible = false;
		}

		protected override void OnRender(DrawingContext context)
		{
			if (Fill == null)
			{
				return;
			}
			foreach (var area in Areas)
			{
				context.DrawRectangle(Fill, null, new Rect(area.X * ActualWidth, area.Y * ActualHeight, area.Width * ActualWidth, area.Height * ActualHeight));
			}
		}
	}

	/// <summary>
	/// 文字里的插入点：整份文档里的页码，和这一页文字里的位置（0 到字数，int.MaxValue 表示页末）。
	/// </summary>
	internal readonly record struct TextPoint(int Page, int Index) : IComparable<TextPoint>
	{
		public int CompareTo(TextPoint other) => Page != other.Page ? Page.CompareTo(other.Page) : Index.CompareTo(other.Index);
	}

	readonly Dictionary<int, PdfSheetText> _sheetTexts = [];
	readonly LinkedList<int> _textOrder = new();
	readonly HashSet<int> _textRequested = [];
	// 页数和系统渲染器对不上，或文字请求失败过，这份文档不再提供文字选择。
	bool _textOff;
	TextPoint? _selectFrom;
	TextPoint? _selectTo;
	bool _selecting;
	Point _selectPointer;
	DispatcherTimer? _selectScroll;
	ContextMenu? _sheetMenu;

	void ClearSheetText()
	{
		StopSelecting();
		_sheetTexts.Clear();
		_textOrder.Clear();
		_textRequested.Clear();
		_textOff = false;
		_selectFrom = _selectTo = null;
	}

	bool HasSheetSelection => _selectFrom is { } from && _selectTo is { } to && from.CompareTo(to) != 0;

	// 视口里的页优先。页面图像都到齐以后才轮到文字。
	Sheet? NextText()
	{
		if (!_continuous || _textOff || _sheetTops.Length == 0)
		{
			return null;
		}
		return TextCandidates().FirstOrDefault(s => !_textRequested.Contains(_sideStart + s.Index) && !_sheetTexts.ContainsKey(_sideStart + s.Index));
	}

	// 只给离当前页最近、缓存装得下的这些页读文字。缩得很小时同时显示的页可能多于缓存，
	// 全都去读的话新读的页挤掉还要显示的页，被挤掉的又重新请求，没完没了。
	IEnumerable<Sheet> TextCandidates()
	{
		int current = _page - _sideStart;
		return _sheets.Values.OrderBy(s => Math.Abs(s.Index - current)).Take(TextCacheSize);
	}

	async Task FetchTextAsync(Sheet sheet, CancellationToken token)
	{
		int page = _sideStart + sheet.Index;
		_textRequested.Add(page);
		var result = await _worker.ReadAsync(new(0, _pagePath!, _showHidden, 1, page, TextPages: 1), token);
		token.ThrowIfCancellationRequested();
		if (result.Kind != PreviewKind.Pdf || !result.TextBoxes)
		{
			// 读不出文字层（结构损坏、超时、工作进程出错）就不再为这份文档读文字，免得每页都白跑一趟、连累页面渲染。
			_textOff = true;
			Log.Warn($"PDF 文字读取失败：{result.Status}");
			return;
		}
		if (result.ModifiedUtc != _version || result.Pages != _pages)
		{
			_textOff = true;
			return;
		}
		if (PdfSheetText.From(result) is { } text)
		{
			RememberText(page, text);
			if (_sheets.TryGetValue(sheet.Index, out var shown))
			{
				UpdateSelectionLayer(shown);
			}
		}
	}

	void RememberText(int page, PdfSheetText text)
	{
		_sheetTexts[page] = text;
		_textOrder.Remove(page);
		_textOrder.AddLast(page);
		if (_textOrder.Count <= TextCacheSize)
		{
			return;
		}
		// 先丢最久没用、而且不在当前要读文字的那些页里的；都在的话才丢最久没用的。
		var wanted = TextCandidates().Select(s => _sideStart + s.Index).ToHashSet();
		while (_textOrder.Count > TextCacheSize)
		{
			var node = _textOrder.First;
			while (node != null && wanted.Contains(node.Value))
			{
				node = node.Next;
			}
			node ??= _textOrder.First!;
			int old = node.Value;
			_textOrder.Remove(node);
			_sheetTexts.Remove(old);
			_textRequested.Remove(old);
		}
	}

	internal PdfSheetText? TextOf(int page)
	{
		if (!_sheetTexts.TryGetValue(page, out var text))
		{
			return null;
		}
		_textOrder.Remove(page);
		_textOrder.AddLast(page);
		return text;
	}

	/// <summary>
	/// 视口坐标处的文字位置。OnText 表示正好落在某个字上；不在字上时取最近的字，拖动选择时用它延伸选区。
	/// 位置是插入点：落在字的后半边时取下一个位置。
	/// </summary>
	internal (TextPoint Point, bool OnText)? HitText(Point point, bool nearest)
	{
		if (!_continuous || _sheetTops.Length == 0 || _sheetFactor <= 0)
		{
			return null;
		}
		var at = CanvasArea.TranslatePoint(point, Sheets);
		int index = SheetAt(at.Y);
		// 在页与页之间的空白里时，靠近下一页就算下一页的开头。
		if (index + 1 < _sheetTops.Length && at.Y > _sheetTops[index] + _sheetSizes[index].Height * _sheetFactor
				&& at.Y - _sheetTops[index] - _sheetSizes[index].Height * _sheetFactor > SheetGap / 2)
		{
			index++;
		}
		int page = _sideStart + index;
		if (TextOf(page) is not { } text || text.Text.Length == 0)
		{
			return null;
		}
		var size = _sheetSizes[index];
		double width = size.Width * _sheetFactor;
		double height = size.Height * _sheetFactor;
		double left = SheetMargin + (_sheetWidest - size.Width) * _sheetFactor / 2;
		double u = (at.X - left) / width;
		double v = (at.Y - _sheetTops[index]) / height;
		int best = -1;
		bool inside = false;
		// 不在字上时先找最近的一行：竖直距离近的优先，竖直距离一样（比如同一高度的两栏）再比水平距离。
		// 再在这一行里找最近的字，这样拖到行尾右边的空白处就选到这一行的末尾，而不是跳到上一行。
		int lineStart = 0;
		int bestStart = -1;
		int bestEnd = -1;
		double bestDy = double.MaxValue;
		double bestDx = double.MaxValue;
		double lineDy = double.MaxValue;
		double lineDx = double.MaxValue;
		for (int i = 0; i <= text.Text.Length; i++)
		{
			if (i == text.Text.Length || text.Text[i] == '\n')
			{
				if (lineDy < bestDy - 0.5 || lineDy <= bestDy + 0.5 && lineDx < bestDx)
				{
					bestDy = lineDy;
					bestDx = lineDx;
					bestStart = lineStart;
					bestEnd = i;
				}
				lineStart = i + 1;
				lineDy = lineDx = double.MaxValue;
				continue;
			}
			var (dx, dy) = Distance(text.Box(i));
			if (dx == 0 && dy == 0 && text.Box(i).Width > 0)
			{
				best = i;
				inside = true;
				break;
			}
			lineDy = Math.Min(lineDy, dy);
			lineDx = Math.Min(lineDx, dx);
		}
		if (!inside && nearest && bestStart >= 0)
		{
			double score = double.MaxValue;
			for (int i = bestStart; i < bestEnd; i++)
			{
				var (dx, dy) = Distance(text.Box(i));
				if (dx + dy < score)
				{
					score = dx + dy;
					best = i;
				}
			}
		}
		if (best < 0)
		{
			return null;
		}
		var hit = text.Box(best);
		// 竖排看同一行里相邻的字：相邻字在上下方向就按上下半边判断前后，单字成行按横排算。
		// 不能按字框高宽比判断，横排里 i、l 这类窄字母的字框也是瘦高的。
		int other = best + 1 < text.Text.Length && text.Text[best + 1] != '\n' ? best + 1 : best > 0 && text.Text[best - 1] != '\n' ? best - 1 : -1;
		bool vertical = false;
		if (other >= 0)
		{
			var near = text.Box(other);
			double offsetX = Math.Abs(near.X + near.Width / 2 - hit.X - hit.Width / 2) * width;
			double offsetY = Math.Abs(near.Y + near.Height / 2 - hit.Y - hit.Height / 2) * height;
			vertical = offsetY > offsetX;
		}
		bool after = vertical ? v > hit.Y + hit.Height / 2 : u > hit.X + hit.Width / 2;
		return (new TextPoint(page, best + (after ? 1 : 0)), inside);

		// 点到字框的水平、竖直距离，换算成画布上的长度；字框上下略放宽一点，行间的细缝也算在字上。
		(double X, double Y) Distance(PdfSheetText.Rect box)
		{
			double pad = box.Height * 0.15;
			double dx = u < box.X ? box.X - u : u > box.X + box.Width ? u - box.X - box.Width : 0;
			double dy = v < box.Y - pad ? box.Y - pad - v : v > box.Y + box.Height + pad ? v - box.Y - box.Height - pad : 0;
			return (dx * width, dy * height);
		}
	}

	// 从文字上按下时开始选择并返回 true；不在文字上时撤掉选区，交给平移处理。
	bool StartSelecting(MouseButtonEventArgs e)
	{
		var point = e.GetPosition(CanvasArea);
		if (HitText(point, false) is not ({ } hit, true))
		{
			if (_selectFrom != null)
			{
				_selectFrom = _selectTo = null;
				UpdateSelectionLayers();
			}
			return false;
		}
		ReleaseSheetTarget();
		if (e.ClickCount >= 2 && TextOf(hit.Page) is { } text)
		{
			int index = Math.Min(hit.Index, text.Text.Length - 1);
			var (start, end) = e.ClickCount == 2 ? WordAt(text.Text, HitIndex(text.Text, hit.Index, point)) : LineAt(text.Text, index);
			SelectSheetText(new TextPoint(hit.Page, start), new TextPoint(hit.Page, end));
			return true;
		}
		SelectSheetText(hit, hit);
		_selecting = true;
		_selectPointer = point;
		CanvasArea.CaptureMouse();
		CanvasArea.Cursor = Cursors.IBeam;
		return true;
	}

	internal void SelectSheetText(TextPoint from, TextPoint to)
	{
		_selectFrom = from;
		_selectTo = to;
		UpdateSelectionLayers();
	}

	// 双击时取被点中的那个字，而不是插入点后面的字。
	int HitIndex(string text, int caret, Point point)
	{
		int index = Math.Clamp(caret, 0, text.Length - 1);
		if (caret > 0 && HitText(point, false) is ({ } exact, true) && exact.Index == caret)
		{
			index = caret - 1;
		}
		return index;
	}

	static (int Start, int End) WordAt(string text, int index)
	{
		static int Kind(char c) => char.IsWhiteSpace(c) ? 0 : c is >= '\u2E80' and <= '\u9FFF' or >= '\uAC00' and <= '\uD7AF' ? 2
				: char.IsLetterOrDigit(c) || c is '_' or '\'' ? 1 : 3;
		int kind = Kind(text[index]);
		if (kind == 3)
		{
			return (index, index + 1);
		}
		int start = index;
		int end = index + 1;
		while (start > 0 && Kind(text[start - 1]) == kind && text[start - 1] != '\n')
		{
			start--;
		}
		while (end < text.Length && Kind(text[end]) == kind && text[end] != '\n')
		{
			end++;
		}
		return (start, end);
	}

	static (int Start, int End) LineAt(string text, int index)
	{
		int start = index > 0 ? text.LastIndexOf('\n', index - 1) + 1 : 0;
		int end = text.IndexOf('\n', index);
		return (start, end < 0 ? text.Length : end);
	}

	// 拖动选择时随鼠标延伸选区；拖出视口上下边缘时自动滚动。
	bool ExtendSelection(MouseEventArgs e)
	{
		if (!_selecting)
		{
			return false;
		}
		_selectPointer = e.GetPosition(CanvasArea);
		MoveSelectionEnd();
		bool outside = _selectPointer.Y < 0 || _selectPointer.Y > CanvasArea.ViewportHeight
				|| _selectPointer.X < 0 || _selectPointer.X > CanvasArea.ViewportWidth;
		if (outside && _selectScroll == null)
		{
			_selectScroll = new DispatcherTimer { Interval = TimeSpan.FromMilliseconds(30) };
			_selectScroll.Tick += (_, _) => ScrollWhileSelecting();
			_selectScroll.Start();
		}
		return true;
	}

	void MoveSelectionEnd()
	{
		var point = new Point(Math.Clamp(_selectPointer.X, 0, CanvasArea.ViewportWidth), Math.Clamp(_selectPointer.Y, 0, CanvasArea.ViewportHeight));
		if (HitText(point, true) is ({ } hit, _) && hit != _selectTo && _selectFrom is { } from)
		{
			SelectSheetText(from, hit);
		}
	}

	void ScrollWhileSelecting()
	{
		if (!_selecting)
		{
			StopSelecting();
			return;
		}
		double dy = _selectPointer.Y < 0 ? _selectPointer.Y : Math.Max(0, _selectPointer.Y - CanvasArea.ViewportHeight);
		double dx = _selectPointer.X < 0 ? _selectPointer.X : Math.Max(0, _selectPointer.X - CanvasArea.ViewportWidth);
		if (dx == 0 && dy == 0)
		{
			_selectScroll?.Stop();
			_selectScroll = null;
			return;
		}
		CanvasArea.ScrollToVerticalOffset(CanvasArea.VerticalOffset + Math.Clamp(dy / 2, -40, 40));
		CanvasArea.ScrollToHorizontalOffset(CanvasArea.HorizontalOffset + Math.Clamp(dx / 2, -40, 40));
		Dispatcher.BeginInvoke(DispatcherPriority.Input, MoveSelectionEnd);
	}

	bool StopSelecting()
	{
		_selectScroll?.Stop();
		_selectScroll = null;
		if (!_selecting)
		{
			return false;
		}
		_selecting = false;
		if (CanvasArea.IsMouseCaptured)
		{
			CanvasArea.ReleaseMouseCapture();
		}
		return true;
	}

	// 鼠标悬停在字上时显示文字光标。
	void UpdateTextPointer(MouseEventArgs e)
	{
		if (_selecting || _drag != null)
		{
			return;
		}
		bool onText = _continuous && !_textOff && HitText(e.GetPosition(CanvasArea), false) is (_, true);
		CanvasArea.Cursor = onText ? Cursors.IBeam : null;
	}

	internal void SelectAllSheets()
	{
		if (_continuous && _pages > 0)
		{
			SelectSheetText(new TextPoint(0, 0), new TextPoint(_pages - 1, int.MaxValue));
		}
	}

	void UpdateSelectionLayers()
	{
		foreach (var sheet in _sheets.Values)
		{
			UpdateSelectionLayer(sheet);
		}
	}

	void UpdateSelectionLayer(Sheet sheet)
	{
		var layer = sheet.Layer;
		layer.Areas.Clear();
		int page = _sideStart + sheet.Index;
		if (HasSheetSelection && _sheetTexts.TryGetValue(page, out var text))
		{
			var (from, to) = Ordered();
			if (page >= from.Page && page <= to.Page)
			{
				int start = page == from.Page ? Math.Min(from.Index, text.Text.Length) : 0;
				int end = page == to.Page ? Math.Min(to.Index, text.Text.Length) : text.Text.Length;
				Merge(text, start, end, layer.Areas);
			}
		}
		if (layer.Areas.Count > 0 && TryFindResource("Accent") is SolidColorBrush accent)
		{
			var fill = new SolidColorBrush(accent.Color) { Opacity = 0.35 };
			fill.Freeze();
			layer.Fill = fill;
		}
		layer.InvalidateVisual();
	}

	(TextPoint From, TextPoint To) Ordered() => _selectFrom!.Value.CompareTo(_selectTo!.Value) <= 0
			? (_selectFrom.Value, _selectTo.Value)
			: (_selectTo.Value, _selectFrom.Value);

	// 同一行上相邻的字合成一块，选区不会被字间缝隙切成碎片。
	static void Merge(PdfSheetText text, int start, int end, List<Rect> areas)
	{
		Rect? current = null;
		for (int i = start; i < end; i++)
		{
			var box = text.Box(i);
			if (box.Width <= 0 || box.Height <= 0)
			{
				continue;
			}
			var rect = new Rect(box.X, box.Y, box.Width, box.Height);
			if (current is { } group && SameRun(group, rect))
			{
				group.Union(rect);
				current = group;
				continue;
			}
			if (current is { } done)
			{
				areas.Add(done);
			}
			current = rect;
		}
		if (current is { } last)
		{
			areas.Add(last);
		}
	}

	static bool SameRun(Rect group, Rect box)
	{
		double overlapY = Math.Min(group.Bottom, box.Bottom) - Math.Max(group.Top, box.Top);
		double overlapX = Math.Min(group.Right, box.Right) - Math.Max(group.Left, box.Left);
		double gapX = Math.Max(group.Left, box.Left) - Math.Min(group.Right, box.Right);
		double gapY = Math.Max(group.Top, box.Top) - Math.Min(group.Bottom, box.Bottom);
		double height = Math.Min(group.Height, box.Height);
		double width = Math.Min(group.Width, box.Width);
		return overlapY >= height * 0.5 && gapX <= height * 0.6 || overlapX >= width * 0.5 && gapY <= width * 0.6;
	}

	/// <summary>
	/// 选区的纯文字。选区内缓存里没有的页向工作进程分批读取；读取失败时返回 null。
	/// </summary>
	internal async Task<string?> SheetSelectionTextAsync(CancellationToken token)
	{
		if (!HasSheetSelection || _pagePath == null)
		{
			return null;
		}
		var (from, to) = Ordered();
		string path = _pagePath;
		long version = _version;
		int pages = _pages;
		var plain = new Dictionary<int, string>();
		for (int page = from.Page; page <= to.Page; page++)
		{
			if (_sheetTexts.TryGetValue(page, out var known))
			{
				plain[page] = known.Text;
			}
		}
		for (int page = from.Page; page <= to.Page;)
		{
			if (plain.ContainsKey(page))
			{
				page++;
				continue;
			}
			int count = to.Page - page + 1;
			var result = await _worker.ReadAsync(new(0, path, _showHidden, 1, page, TextPages: Math.Max(2, count)), token);
			token.ThrowIfCancellationRequested();
			if (result.Kind != PreviewKind.Pdf || result.TextPages < 1 || result.Pixels == null && result.TextLength > 0
					|| result.ModifiedUtc != version || result.Pages != pages)
			{
				Log.Warn($"PDF 复制读取文字失败：{result.Status}");
				return null;
			}
			string chunk = result.Pixels is { } bytes ? Encoding.Unicode.GetString(bytes) : "";
			var parts = chunk.Split('\f');
			for (int i = 0; i < parts.Length && i < result.TextPages; i++)
			{
				plain.TryAdd(page + i, parts[i]);
			}
			page += Math.Max(1, Math.Min(parts.Length, result.TextPages));
		}
		var builder = new StringBuilder();
		for (int page = from.Page; page <= to.Page; page++)
		{
			string text = plain.GetValueOrDefault(page) ?? "";
			int start = page == from.Page ? Math.Min(from.Index, text.Length) : 0;
			int end = page == to.Page ? Math.Min(to.Index, text.Length) : text.Length;
			if (page > from.Page && builder.Length > 0 && builder[^1] != '\n')
			{
				builder.Append('\n');
			}
			builder.Append(text, start, Math.Max(0, end - start));
		}
		return builder.ToString().Replace("\n", Environment.NewLine);
	}

	async Task CopySheetSelectionAsync()
	{
		var series = _sheetSeries;
		if (series == null)
		{
			return;
		}
		try
		{
			if (await SheetSelectionTextAsync(series.Token) is { Length: > 0 } text && series == _sheetSeries && !_closed)
			{
				Clipboard.SetText(text);
			}
		}
		catch (OperationCanceledException)
		{
		}
		catch (Exception ex)
		{
			Log.Warn($"PDF 复制失败：{ex.GetType().Name}");
		}
	}

	void SetUpSheetMenu()
	{
		var copy = new MenuItem { Header = L.FilePreviewCopy };
		var all = new MenuItem { Header = L.SelectAll };
		copy.Click += (_, _) => _ = CopySheetSelectionAsync();
		all.Click += (_, _) => SelectAllSheets();
		_sheetMenu = new ContextMenu();
		_sheetMenu.Items.Add(copy);
		_sheetMenu.Items.Add(all);
		CanvasArea.ContextMenu = _sheetMenu;
		CanvasArea.ContextMenuOpening += (_, e) =>
		{
			// 只有连续阅读的 PDF 有文字时才弹出菜单，图片和幻灯片没有可复制的文字。
			if (!_continuous || _textOff || _sheetTexts.Values.All(t => t.Text.Length == 0) && !HasSheetSelection)
			{
				e.Handled = true;
				return;
			}
			copy.Header = L.FilePreviewCopy;
			all.Header = L.SelectAll;
			copy.IsEnabled = HasSheetSelection;
			_sheetMenu.Background = (Brush)Resources["Stage"];
			_sheetMenu.Foreground = (Brush)Resources["BodyInk"];
			_sheetMenu.BorderBrush = (Brush)Resources["Stroke"];
			_sheetMenu.FontFamily = FontFamily;
			_sheetMenu.FontSize = FontSize;
		};
	}
}
