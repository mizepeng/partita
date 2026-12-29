using System.Windows;
using System.Windows.Controls;
using System.Windows.Documents;
using System.Windows.Input;
using System.Windows.Media;
using System.Windows.Threading;
using MyDesktop.Core;

namespace MyDesktop.Views;

internal partial class SettingsWindow
{
	sealed class SettingText(Func<string> read)
	{
		public string Display { get; } = read();
		public string Chinese { get; } = PinyinMatcher.NormalizeQuery(L.ReadText(UiLanguage.Chinese, read));
		public string English { get; } = PinyinMatcher.NormalizeQuery(L.ReadText(UiLanguage.English, read));
	}

	sealed class SettingEntry(SettingsPage page, SettingText name, SettingText pageName, SettingText? section, string aliases, Func<SearchLocation> locate)
	{
		readonly string[] _aliases = aliases.Split('|', StringSplitOptions.RemoveEmptyEntries).Select(PinyinMatcher.NormalizeQuery).ToArray();

		public SettingsPage Page => page;
		public string Title => name.Display;
		public string Path => section == null ? pageName.Display : $"{pageName.Display} › {section.Display}";
		public SearchLocation Locate() => locate();

		// 同分保留界面顺序。先找选项和别名，分组和页名排在后面。
		public int? Rank(string query)
		{
			int? rank = Match(name, query);
			if (rank is 0 or 1)
			{
				return rank;
			}
			foreach (string alias in _aliases)
			{
				if (Match(alias, query) is int score && (rank == null || score + 1 < rank))
				{
					rank = score + 1;
				}
			}
			return rank ?? (section == null ? null : Match(section, query) + 6) ?? Match(pageName, query) + 12;
		}

		static int? Match(SettingText text, string query)
		{
			int? zh = Match(text.Chinese, query);
			int? en = Match(text.English, query);
			return zh == null || en < zh ? en : zh;
		}

		static int? Match(string text, string query)
		{
			if (text == query)
			{
				return 0;
			}
			if (!text.AsSpan().ContainsAnyInRange('\u4e00', '\u9fff'))
			{
				return text.IndexOf(query, StringComparison.Ordinal) switch { 0 => 1, > 0 => 2, _ => null };
			}
			return PinyinMatcher.Rank(text, query) + 1;
		}
	}

	List<SettingEntry>? _settingsCatalog;
	bool _searchComposing;
	string _lastSearch = "";
	AdornerLayer? _highlightLayer;
	SettingHighlight? _highlight;
	readonly DispatcherTimer _highlightTimer = new();

	void InitSettingsSearch()
	{
		PreviewKeyDown += SettingsSearch_KeyDown;
		SettingsSearchBox.TextChanged += (_, _) => UpdateSettingsSearch();
		TextCompositionManager.AddPreviewTextInputStartHandler(this, StartSearchComposition);
		TextCompositionManager.AddPreviewTextInputUpdateHandler(this, StartSearchComposition);
		TextCompositionManager.AddPreviewTextInputHandler(this, (_, _) => FinishSearchComposition());
		LostKeyboardFocus += (_, _) => FinishSearchComposition();
		// 用户也可能直接从结果旁边进入快捷键录入。还原导航，录入结束时才有地方放焦点。
		PageScroll.GotKeyboardFocus += (_, _) => SettingsSearchBox.Clear();
		_highlightTimer.Tick += (_, _) => ClearSearchHighlight();
		Closed += (_, _) => ClearSearchHighlight();
	}

	void StartSearchComposition(object sender, TextCompositionEventArgs e)
	{
		_searchComposing = true;
	}

	void FinishSearchComposition()
	{
		if (_searchComposing)
		{
			_searchComposing = false;
			// 上屏或取消时可能不再有 TextChanged，等输入框处理完再取最终文本。
			if (SettingsSearchBox.IsKeyboardFocusWithin || _lastSearch != SettingsSearchBox.Text)
			{
				Dispatcher.InvokeAsync(UpdateSettingsSearch);
			}
		}
	}

	void UpdateSettingsSearch()
	{
		string input = SettingsSearchBox.Text;
		SearchPlaceholder.Visibility = input.Length == 0 ? Visibility.Visible : Visibility.Collapsed;
		if (_searchComposing || input == _lastSearch)
		{
			return;
		}
		_lastSearch = input;
		ClearSearchHighlight();
		string query = PinyinMatcher.NormalizeQuery(input);
		bool searching = query.Length > 0;
		NavList.Visibility = searching ? Visibility.Collapsed : Visibility.Visible;
		SettingsResults.Visibility = searching ? Visibility.Visible : Visibility.Collapsed;
		SettingsResults.ItemsSource = searching ? FindSettings(input, query) : null;
		SettingsNoResults.Visibility = searching && SettingsResults.Items.Count == 0 ? Visibility.Visible : Visibility.Collapsed;
		if (SettingsResults.Items.Count > 0)
		{
			SelectSetting(0);
		}
	}

	List<SettingEntry> FindSettings(string input, string query)
	{
		_settingsCatalog ??= BuildSettingsCatalog();
		string[] words = input.ToLowerInvariant().Split((char[]?)null, StringSplitOptions.RemoveEmptyEntries).Distinct().ToArray();
		int? Score(SettingEntry item)
		{
			// 先按整句匹配英文和拼音，也允许把路径、标题拆开搜。
			if (item.Rank(query) is int rank)
			{
				return rank;
			}
			return words.Length > 1 && words.All(word => item.Rank(word) != null) ? 20 : null;
		}
		return _settingsCatalog.Select(item => (Item: item, Score: Score(item))).Where(hit => hit.Score != null)
				.OrderBy(hit => hit.Score).Select(hit => hit.Item).ToList();
	}

	void SettingsSearch_KeyDown(object sender, KeyEventArgs e)
	{
		if (_capturingHotkey || _searchComposing || e.Key == Key.ImeProcessed)
		{
			return;
		}
		if (e.Key == Key.F && Keyboard.Modifiers == ModifierKeys.Control)
		{
			e.Handled = true;
			SettingsSearchBox.Focus();
			SettingsSearchBox.SelectAll();
			return;
		}
		if (Keyboard.Modifiers != ModifierKeys.None || !(SettingsSearchBox.IsKeyboardFocusWithin || SettingsResults.IsKeyboardFocusWithin))
		{
			return;
		}
		if (e.Key == Key.Escape)
		{
			e.Handled = true;
			if (SettingsSearchBox.Text.Length > 0)
			{
				SettingsSearchBox.Clear();
				SettingsSearchBox.Focus();
			}
			else
			{
				ClearSearchHighlight();
				NavList.Focus();
			}
		}
		else if (SettingsResults.SelectedItem is SettingEntry selected)
		{
			if (e.Key is Key.Up or Key.Down)
			{
				e.Handled = true;
				SelectSetting(SettingsResults.SelectedIndex + (e.Key == Key.Up ? -1 : 1));
			}
			else if (e.Key == Key.Enter)
			{
				e.Handled = true;
				JumpToSetting(selected);
			}
		}
	}

	void SelectSetting(int index)
	{
		SettingsResults.SelectedIndex = Math.Clamp(index, 0, SettingsResults.Items.Count - 1);
		SettingsResults.ScrollIntoView(SettingsResults.SelectedItem);
	}

	void SettingsResults_MouseUp(object sender, MouseButtonEventArgs e)
	{
		if (!_searchComposing && e.OriginalSource is DependencyObject source
				&& ItemsControl.ContainerFromElement(SettingsResults, source) is ListBoxItem { IsSelected: true, Content: SettingEntry item })
		{
			e.Handled = true;
			JumpToSetting(item);
		}
	}

	void JumpToSetting(SettingEntry entry)
	{
		// 只切换已有页面。焦点留在搜索框，尤其不能给两个录制快捷键的文本框焦点。
		SettingsSearchBox.Focus();
		ShowPage(entry.Page);
		PageScroll.UpdateLayout();
		var (target, hint) = entry.Locate();
		if (!target.IsVisible || !PageScroll.IsAncestorOf(target))
		{
			return;
		}
		if (hint != null)
		{
			SearchGuidance.Text = hint;
			SearchGuidance.Visibility = Visibility.Visible;
			// 提示会压缩导航列表的可用高度，重新保证已选页完整可见。
			NavList.UpdateLayout();
			NavList.ScrollIntoView(NavList.SelectedItem);
		}
		double top = target.TranslatePoint(new Point(), PageScroll).Y + PageScroll.VerticalOffset;
		double offset = top - Math.Max(0, (PageScroll.ViewportHeight - target.ActualHeight) / 2);
		PageScroll.ScrollToVerticalOffset(Math.Clamp(offset, 0, PageScroll.ScrollableHeight));
		if (AdornerLayer.GetAdornerLayer(target) is { } layer)
		{
			_highlightLayer = layer;
			_highlight = new(target);
			layer.Add(_highlight);
		}
		_highlightTimer.Interval = TimeSpan.FromSeconds(hint == null ? 2 : 6);
		_highlightTimer.Start();
	}

	void ClearSearchHighlight()
	{
		_highlightTimer.Stop();
		if (_highlight != null)
		{
			_highlightLayer?.Remove(_highlight);
			_highlight = null;
			_highlightLayer = null;
		}
		SearchGuidance.Visibility = Visibility.Collapsed;
	}

	/// <summary>
	/// 在控件外面画一圈强调色，不改控件样式、绑定或鼠标命中。
	/// </summary>
	sealed class SettingHighlight : Adorner
	{
		public SettingHighlight(FrameworkElement target) : base(target)
		{
			IsHitTestVisible = false;
		}

		protected override void OnRender(DrawingContext drawingContext)
		{
			var brush = TryFindResource("AccentFillColorDefaultBrush") as Brush ?? SystemColors.HighlightBrush;
			var rect = new Rect(AdornedElement.RenderSize);
			rect.Inflate(4, 3);
			drawingContext.DrawRoundedRectangle(null, new Pen(brush, 2), rect, 6, 6);
		}
	}
}
