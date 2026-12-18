using System.Globalization;
using System.Text;
using System.Text.RegularExpressions;
using System.Windows;
using System.Windows.Controls;
using System.Windows.Data;
using System.Windows.Documents;
using System.Windows.Input;
using System.Windows.Media;
using System.Windows.Media.Imaging;
using MyDesktop.Core;
using DocumentSection = System.Windows.Documents.Section;
using DocumentTable = System.Windows.Documents.Table;

namespace MyDesktop.Views;

internal partial class FilePreviewWindow
{
	static readonly FontFamily CodeFamily = new("Cascadia Mono, Consolas, Microsoft YaHei UI");
	PreviewResult? _reading;
	BitmapSource? _pictures;
	bool _rawMode;
	// 正文按 Markdown 或 Word 排版显示，目录跟随标题。
	bool _article;
	// 纯文本和代码的行高，行号列按同一行高对齐。
	double _lineHeight = 24;
	double _articleSize = 16;

	static string Glyph(PreviewKind kind) => kind switch
	{
		PreviewKind.Folder => "\uE8B7",
		PreviewKind.Archive => "\uF012",
		PreviewKind.Image => "\uEB9F",
		PreviewKind.Audio => "\uE8D6",
		PreviewKind.Video => "\uE714",
		PreviewKind.Pdf => "\uEA90",
		PreviewKind.Spreadsheet => "\uE80A",
		PreviewKind.Slides => "\uE7F4",
		PreviewKind.Text or PreviewKind.Document => "\uE8A5",
		PreviewKind.Information => "\uE946",
	};

	void SwitchRaw(bool raw)
	{
		if (_rawMode == raw || _reading == null || _item == null)
		{
			return;
		}
		_rawMode = raw;
		ShowReading(_item, _reading);
		UpdateLayoutMode();
	}

	void ShowReading(FenceItem item, PreviewResult result)
	{
		_reading = result;
		string ext = Path.GetExtension(item.FullPath).ToLowerInvariant();
		string text = result.Text ?? "";
		bool markdown = ext is ".md" or ".markdown" or ".mdown";
		bool data = ext is ".csv" or ".tsv";
		bool sheet = result.Kind == PreviewKind.Spreadsheet;
		bool document = result.Kind == PreviewKind.Document;
		Notice.Visibility = Body.Visibility = Reader.Visibility = Table.Visibility = Visibility.Collapsed;
		LineNumbers.Text = "";
		LineNumbers.Visibility = Visibility.Collapsed;
		ClearBody();
		Table.ItemsSource = null;
		Table.Columns.Clear();
		if (string.IsNullOrWhiteSpace(text) && !sheet && _pictures == null)
		{
			ShowNotice(L.FilePreviewEmpty);
			return;
		}
		if (data || markdown)
		{
			Tools.Visibility = TextModes.Visibility = Visibility.Visible;
			Formatted.Content = Formatted.ToolTip = data ? L.FilePreviewGrid : L.FilePreviewReading;
			Formatted.SetResourceReference(BackgroundProperty, _rawMode ? "Group" : "Selection");
			SourceMode.SetResourceReference(BackgroundProperty, _rawMode ? "Selection" : "Group");
		}
		var label = sheet ? L.FilePreviewCells : document ? L.FilePreviewDocument : result.Encoding;
		Status.Text = Join(label, item.SizeText, L.FilePreviewMessage(result.Status));
		if (sheet)
		{
			_pages = result.Pages;
			PageLabel.Text = L.FilePreviewSheet(_page + 1, _pages);
			Pages.Visibility = Tools.Visibility = Visibility.Visible;
			ForwardPage.IsEnabled = _page + 1 < _pages;
			BackPage.IsEnabled = _page > 0;
			if (_sections.Length != _pages || !_sections.Select(section => section.Caption).SequenceEqual(result.SheetNames!))
			{
				SetSections(L.FilePreviewSheets, result.SheetNames!.Select(n => new Section(n)).ToArray(), _page);
			}
			SelectSection(_page);
		}
		if (!_rawMode && (data || sheet))
		{
			ShowGrid(text, sheet || ext == ".tsv" ? '\t' : ',', sheet);
			return;
		}
		Reader.Visibility = Body.Visibility = Visibility.Visible;
		Reader.ScrollToHome();
		if (!_rawMode && (markdown || document))
		{
			_article = true;
			Reader.HorizontalScrollBarVisibility = ScrollBarVisibility.Disabled;
			Body.MaxWidth = 870;
			Body.MinWidth = 0;
			_articleSize = Body.FontSize + 1;
			ShowArticle(text);
			return;
		}
		bool code = ext is not ("" or ".txt" or ".text" or ".srt" or ".vtt");
		text = text.TrimEnd('\r', '\n');
		Body.MaxWidth = double.PositiveInfinity;
		Reader.HorizontalScrollBarVisibility = code ? ScrollBarVisibility.Auto : ScrollBarVisibility.Disabled;
		if (code)
		{
			LineNumbers.Visibility = Visibility.Visible;
			LineNumbers.FontFamily = CodeFamily;
			LineNumbers.Text = string.Join('\n', Enumerable.Range(1, text.Count(c => c == '\n') + 1));
		}
		var paragraph = new Paragraph { Margin = new Thickness(0) };
		if (ext is ".cs" or ".c" or ".cpp" or ".h" or ".java" or ".py" or ".js" or ".jsx" or ".tsx" or ".ts" or ".go" or ".rs"
				or ".json" or ".ps1" or ".sh" or ".rb" or ".php" or ".yaml" or ".yml" or ".toml")
		{
			AddCode(paragraph.Inlines, text, ext is ".py" or ".ps1" or ".sh" or ".rb" or ".yaml" or ".yml" or ".toml");
		}
		else
		{
			AddLines(paragraph.Inlines, text);
		}
		var plain = NewDocument(paragraph);
		plain.FontFamily = code ? CodeFamily : FontFamily;
		plain.LineHeight = _lineHeight;
		plain.LineStackingStrategy = LineStackingStrategy.BlockLineHeight;
		// 正文控件在横向不限宽时不会按页宽报出所需宽度，要显式撑开，阅读区才会出现横向滚动条。
		Body.MinWidth = code ? plain.PageWidth = WidestLine(text) : 0;
		ShowDocument(plain);
	}

	/// <summary>
	/// 阅读视图都放在只读 RichTextBox 里，文字可以拖选、全选和复制。
	/// 页边距归零，行距、字号和段距由各视图自己设定。
	/// </summary>
	static FlowDocument NewDocument(params Block[] blocks)
	{
		var document = new FlowDocument { TextAlignment = TextAlignment.Left };
		document.Blocks.AddRange(blocks);
		return document;
	}

	// RichTextBox 会把文档页边距固定成左右各 5，改不掉。控件本身左右各缩进 5 抵消，正文和原来一样贴齐左边。
	void ShowDocument(FlowDocument document) => Body.Document = document;

	void ClearBody()
	{
		_article = false;
		_anchors.Clear();
		ShowDocument(NewDocument());
	}

	// 代码不折行，按最长的一行定页宽。制表符按八个空格估算，宁宽勿窄：折了行，左边的行号就对不上了。
	double WidestLine(string text)
	{
		var typeface = new Typeface(CodeFamily, FontStyles.Normal, FontWeights.Normal, FontStretches.Normal);
		double dip = VisualTreeHelper.GetDpi(this).PixelsPerDip;
		double widest = 0;
		// 一个字符最宽按一个字号估算，比当前最宽还短的行不用再量。
		foreach (string line in text.Split('\n').Select(line => line.TrimEnd('\r').Replace("\t", "        ")).OrderByDescending(line => line.Length))
		{
			if (line.Length * Body.FontSize <= widest)
			{
				break;
			}
			var shape = new FormattedText(line, CultureInfo.InvariantCulture, FlowDirection.LeftToRight, typeface, Body.FontSize, Brushes.Black, dip);
			widest = Math.Max(widest, shape.WidthIncludingTrailingWhitespace);
		}
		return Math.Ceiling(widest + Body.FontSize);
	}

	// 换行拆成 LineBreak，复制出来是 Windows 换行，排版也不依赖 Run 里换行符的处理。
	static void AddLines(InlineCollection inlines, string text)
	{
		int start = 0;
		while (true)
		{
			int end = text.IndexOf('\n', start);
			string line = (end < 0 ? text[start..] : text[start..end]).TrimEnd('\r');
			if (line.Length > 0)
			{
				inlines.Add(new Run(line));
			}
			if (end < 0)
			{
				return;
			}
			inlines.Add(new LineBreak());
			start = end + 1;
		}
	}

	// 右键菜单只放复制和全选，文字走字符串表。菜单在单独的弹出层里，打开前按当前主题和语言刷新。
	void SetUpTextMenu()
	{
		var copy = new MenuItem { Header = L.FilePreviewCopy, Command = ApplicationCommands.Copy, CommandTarget = Body };
		var all = new MenuItem { Header = L.SelectAll, Command = ApplicationCommands.SelectAll, CommandTarget = Body };
		var menu = new ContextMenu();
		menu.Items.Add(copy);
		menu.Items.Add(all);
		Body.ContextMenu = menu;
		Body.ContextMenuOpening += (_, _) =>
		{
			copy.Header = L.FilePreviewCopy;
			all.Header = L.SelectAll;
			menu.Background = (Brush)Resources["Stage"];
			menu.Foreground = (Brush)Resources["BodyInk"];
			menu.BorderBrush = (Brush)Resources["Stroke"];
			menu.FontFamily = FontFamily;
			menu.FontSize = FontSize;
		};
	}

	static readonly HashSet<string> Keywords = new(("as async await break case catch class const continue def do else enum export false False finally fn "
			+ "for foreach from func function if import in interface let match namespace new None null package private public raise return static struct switch "
			+ "throw true True try using var void while with yield").Split(' '));

	// 仅按词着色，不运行脚本。限制富文本节点数量，其余内容仍完整显示为普通文本。
	const string Tokens = """|"(?:\\.|[^"\\\n])*"|'(?:\\.|[^'\\\n])*'|\b(?:\d+(?:\.\d+)?|[a-zA-Z_]\w*)\b""";
	static readonly Regex SlashCode = new(@"//[^\n]*" + Tokens, RegexOptions.NonBacktracking);
	static readonly Regex HashCode = new(@"#[^\n]*" + Tokens, RegexOptions.NonBacktracking);

	static void AddCode(InlineCollection inlines, string text, bool hash)
	{
		int start = 0;
		int count = 0;
		foreach (Match token in (hash ? HashCode : SlashCode).Matches(text))
		{
			string? color = token.Value[0] switch
			{
				'/' or '#' => "CommentInk",
				'"' or '\'' => "StringInk",
				>= '0' and <= '9' => "NumberInk",
				_ when Keywords.Contains(token.Value) => "KeywordInk",
				_ => null,
			};
			if (color == null)
			{
				continue;
			}
			if (token.Index > start)
			{
				AddLines(inlines, text[start..token.Index]);
			}
			// 行尾注释可能带着回车，回车留给后面的换行处理。
			var span = new Run(token.Value.TrimEnd('\r'));
			span.SetResourceReference(TextElement.ForegroundProperty, color);
			inlines.Add(span);
			start = token.Index + token.Length;
			if (++count == 600)
			{
				break;
			}
		}
		AddLines(inlines, text[start..]);
	}

	// 逐字符读取带双引号的 CSV，保留转义引号和单元格内部的换行。表格只接受纯文字，不执行公式。
	void ShowGrid(string text, char separator, bool sheet)
	{
		var rows = new List<string[]>();
		var cells = new List<string>();
		var cell = new StringBuilder();
		bool quoted = false;
		bool limited = false;
		for (int i = 0; i <= text.Length; i++)
		{
			char c = i == text.Length ? '\n' : text[i];
			if (!sheet && c == '"' && (quoted || cell.Length == 0))
			{
				if (quoted && i + 1 < text.Length && text[i + 1] == '"')
				{
					cell.Append('"');
					i++;
				}
				else
				{
					quoted = !quoted;
				}
			}
			else if (i == text.Length || !quoted && (c == separator || c == '\n'))
			{
				if (i == text.Length && cells.Count == 0 && cell.Length == 0)
				{
					break;
				}
				if (cells.Count < 64)
				{
					cells.Add(cell.ToString());
				}
				else
				{
					limited = true;
				}
				cell.Clear();
				if (c == '\n')
				{
					if (rows.Count >= 500)
					{
						limited = true;
						break;
					}
					rows.Add(cells.ToArray());
					cells.Clear();
				}
			}
			else
			{
				cell.Append(c);
			}
		}
		if (rows.Count == 0)
		{
			ShowNotice(L.FilePreviewEmpty);
			return;
		}
		int columns = rows.Max(row => row.Length);
		var style = new Style(typeof(TextBlock));
		style.Setters.Add(new Setter(MarginProperty, new Thickness(10, 7, 10, 7)));
		style.Setters.Add(new Setter(TextBlock.TextTrimmingProperty, TextTrimming.CharacterEllipsis));
		for (int i = 0; i < columns; i++)
		{
			string label = (i < 26 ? "" : ((char)('A' + i / 26 - 1)).ToString()) + (char)('A' + i % 26);
			Table.Columns.Add(new DataGridTextColumn
			{
				Header = label, MinWidth = 95, Width = DataGridLength.SizeToCells, MaxWidth = 330,
				Binding = new Binding($"[{i}]") { Mode = BindingMode.OneWay }, ElementStyle = style,
			});
		}
		Table.ItemsSource = rows.Select(row => row.Length == columns ? row : row.Concat(Enumerable.Repeat("", columns - row.Length)).ToArray()).ToArray();
		Table.Visibility = Visibility.Visible;
		Table.ScrollIntoView(Table.Items[0], Table.Columns[0]);
		Status.Text = Join(L.FilePreviewTableSize(rows.Count, columns), _reading?.Encoding,
				limited || quoted || _reading?.Status == PreviewStatus.Partial ? L.FilePreviewMessage(PreviewStatus.Partial) : null);
	}

	static readonly Regex Heading = new(@"^(#{1,6})[ \t]+(.+?)\s*#*\s*$", RegexOptions.CultureInvariant | RegexOptions.NonBacktracking);
	static readonly Regex ListLine = new(@"^(?:[-+*]|\d{1,4}[.)])\s+", RegexOptions.CultureInvariant | RegexOptions.NonBacktracking);
	static readonly Regex Inline = new(@"\*\*[^*\n]+\*\*|`[^`\n]+`|!?\[[^\]\n]+\]\([^)]+\)|\*[^*\n]+\*", RegexOptions.NonBacktracking);

	int _inlineCount;

	Paragraph Prose(string text, bool markup = true)
	{
		// 段距放在内边距里：FlowDocument 相邻段落的外边距会合并，原来各段的上下间距是相加的。
		var block = new Paragraph { Margin = new Thickness(0), Padding = new Thickness(0, 2, 0, 8), LineHeight = Math.Ceiling(_articleSize * 1.72) };
		if (!markup)
		{
			AddLines(block.Inlines, text);
			return block;
		}
		int last = 0;
		foreach (Match part in Inline.Matches(text))
		{
			if (++_inlineCount > 1000)
			{
				break;
			}
			block.Inlines.Add(text[last..part.Index]);
			var word = part.Value;
			if (word.StartsWith("**"))
			{
				block.Inlines.Add(new Bold(new Run(word[2..^2])));
			}
			else if (word.StartsWith('*'))
			{
				block.Inlines.Add(new Italic(new Run(word[1..^1])));
			}
			else if (word.StartsWith('`'))
			{
				block.Inlines.Add(new Run(word[1..^1]) { FontFamily = CodeFamily, Background = (Brush)Resources["Selection"] });
			}
			else
			{
				// 不访问链接、远程图片或引用的其他文件，只显示描述文字。
				block.Inlines.Add(new Run(word[(word.IndexOf('[') + 1)..word.IndexOf(']')]) { Foreground = (Brush)Resources["Accent"] });
			}
			last = part.Index + part.Length;
		}
		block.Inlines.Add(text[last..]);
		return block;
	}

	void ShowArticle(string text)
	{
		_inlineCount = 0;
		var sections = new List<Section>();
		var article = NewDocument();
		article.FontSize = _articleSize;
		var blocks = article.Blocks;
		string[] lines = text.Split('\n');
		var code = new StringBuilder();
		string? fence = null;
		DocumentTable? table = null;
		int count = 0;
		for (int i = 0; i < lines.Length; i++)
		{
			if (_pictures != null && _reading?.Illustrations?.FirstOrDefault(pic => pic.Line == i) is { } picture)
			{
				var source = new CroppedBitmap(_pictures, new Int32Rect(0, picture.Y, picture.Width, picture.Height));
				source.Freeze();
				var image = new Image { Source = source, MaxWidth = picture.Width, MaxHeight = picture.Height, Stretch = Stretch.Uniform };
				RenderOptions.SetBitmapScalingMode(image, BitmapScalingMode.HighQuality);
				blocks.Add(new BlockUIContainer(image) { Margin = new Thickness(0, 8, 0, 16) });
				continue;
			}
			string line = lines[i].Trim();
			if (fence != null)
			{
				if (!line.StartsWith(fence, StringComparison.Ordinal))
				{
					code.AppendLine(lines[i]);
					if (i != lines.Length - 1)
					{
						continue;
					}
				}
				var mono = Prose(code.ToString().TrimEnd(), false);
				mono.FontFamily = CodeFamily;
				mono.Padding = new Thickness(0);
				blocks.Add(new DocumentSection(mono)
				{
					Background = (Brush)Resources["SideFill"], Padding = new Thickness(14, 10, 14, 10), Margin = new Thickness(0, 5, 0, 15),
				});
				fence = null;
				code.Clear();
				continue;
			}
			if (line.Length == 0)
			{
				table = null;
				continue;
			}
			if (++count > 550)
			{
				Status.Text = Join(Status.Text, L.FilePreviewMessage(PreviewStatus.Partial));
				break;
			}
			if (line.StartsWith("```") || line.StartsWith("~~~"))
			{
				fence = line[..3];
				continue;
			}
			if (_kind == PreviewKind.Text && i + 1 < lines.Length && line[0] != '#' && !line.StartsWith('|'))
			{
				string underline = lines[i + 1].Trim();
				if (underline.Length >= 2 && (underline.All(c => c == '=') || underline.All(c => c == '-')))
				{
					line = (underline[0] == '=' ? "# " : "## ") + line;
					i++;
				}
			}
			var heading = Heading.Match(line);
			if (heading.Success)
			{
				table = null;
				int depth = heading.Groups[1].Length;
				var h = Prose(heading.Groups[2].Value);
				h.FontWeight = FontWeights.SemiBold;
				h.FontSize = _articleSize * (depth == 1 ? 1.65 : depth == 2 ? 1.32 : 1.12);
				h.LineHeight = Math.Ceiling(h.FontSize * 1.42);
				h.Padding = new Thickness(0, sections.Count == 0 ? 0 : 16, 0, 10);
				blocks.Add(h);
				_anchors.Add(h);
				sections.Add(new Section(new TextRange(h.ContentStart, h.ContentEnd).Text, indent: (depth - 1) * 10));
			}
			else if (line.StartsWith('>'))
			{
				table = null;
				var quote = Prose(line.TrimStart('>', ' '));
				quote.Padding = new Thickness(0);
				blocks.Add(new DocumentSection(quote)
				{
					BorderThickness = new Thickness(3, 0, 0, 0), BorderBrush = (Brush)Resources["Accent"],
					Padding = new Thickness(14, 6, 4, 6), Margin = new Thickness(0, 4, 0, 12),
				});
			}
			else if (line.StartsWith('|') && line.EndsWith('|') && line.Length > 2)
			{
				if (line.All(c => c is '-' or '|' or ':' or ' '))
				{
					continue;
				}
				var cells = line[1..^1].Split('|').Take(12).ToArray();
				bool head = table == null;
				if (table == null)
				{
					table = new DocumentTable { CellSpacing = 0, Margin = new Thickness(0, 0, 0, 12) };
					for (int column = 0; column < cells.Length; column++)
					{
						table.Columns.Add(new TableColumn { Width = new GridLength(1, GridUnitType.Star) });
					}
					table.RowGroups.Add(new TableRowGroup());
					blocks.Add(table);
				}
				var row = new TableRow { Background = (Brush)Resources[head ? "Group" : "Stage"] };
				foreach (string cell in cells)
				{
					var value = Prose(cell.Trim());
					value.Padding = new Thickness(0);
					if (head)
					{
						value.FontWeight = FontWeights.SemiBold;
					}
					row.Cells.Add(new TableCell(value)
					{
						Padding = new Thickness(10, 5, 10, 5), BorderBrush = (Brush)Resources["Stroke"], BorderThickness = new Thickness(0, 0, 0, 1),
					});
				}
				table.RowGroups[0].Rows.Add(row);
			}
			else if (line is "---" or "***" or "___")
			{
				table = null;
				blocks.Add(new BlockUIContainer(new Border { Height = 1, Background = (Brush)Resources["Stroke"] }) { Margin = new Thickness(0, 10, 0, 12) });
			}
			else
			{
				table = null;
				var list = ListLine.Match(line);
				if (list.Success)
				{
					var detail = line[list.Length..];
					line = detail switch
					{
						_ when detail.StartsWith("[x]", StringComparison.OrdinalIgnoreCase) => "☑  " + detail[3..],
						_ when detail.StartsWith("[ ]") => "☐  " + detail[3..],
						_ => (char.IsDigit(line[0]) ? list.Value : "•   ") + detail,
					};
				}
				var paragraph = Prose(line);
				if (list.Success)
				{
					paragraph.Padding = new Thickness(12, 0, 0, 3);
				}
				blocks.Add(paragraph);
			}
		}
		ShowDocument(article);
		SetSections(L.FilePreviewOverview, sections.ToArray(), 0);
	}

}
