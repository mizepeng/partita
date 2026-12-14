using System.Text;
using System.Text.RegularExpressions;
using System.Windows;
using System.Windows.Controls;
using System.Windows.Data;
using System.Windows.Documents;
using System.Windows.Media;
using System.Windows.Media.Imaging;
using MyDesktop.Core;

namespace MyDesktop.Views;

internal partial class FilePreviewWindow
{
	static readonly FontFamily CodeFamily = new("Cascadia Mono, Consolas, Microsoft YaHei UI");
	PreviewResult? _reading;
	BitmapSource? _pictures;
	bool _rawMode;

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

	PreviewEntry[] _entries = [];
	bool _bySize;
	bool _descending;

	void ShowEntries(PreviewEntry[] rows)
	{
		if (rows.Length == 0)
		{
			ShowNotice(L.FilePreviewEmpty);
			return;
		}
		_entries = rows;
		Sorting.Visibility = Tools.Visibility = Entries.Visibility = Visibility.Visible;
		SortSize.Visibility = rows.Any(e => e.Size.HasValue) ? Visibility.Visible : Visibility.Collapsed;
		SortEntries(false, true);
	}

	void SortEntries(bool bySize, bool first = false)
	{
		_descending = first || bySize != _bySize ? bySize : !_descending;
		_bySize = bySize;
		string arrow = _descending ? " ↓" : " ↑";
		SortName.Content = L.FilePreviewByName + (bySize ? "" : arrow);
		SortSize.Content = L.FilePreviewBySize + (bySize ? arrow : "");
		SortName.SetResourceReference(BackgroundProperty, bySize ? "Group" : "Selection");
		SortSize.SetResourceReference(BackgroundProperty, bySize ? "Selection" : "Group");
		var ordered = _entries.OrderByDescending(e => e.Folder);
		if (bySize)
		{
			ordered = _descending ? ordered.ThenByDescending(e => e.Size) : ordered.ThenBy(e => e.Size);
		}
		ordered = !bySize && _descending
				? ordered.ThenByDescending(e => e.Name, StringComparer.CurrentCultureIgnoreCase)
				: ordered.ThenBy(e => e.Name, StringComparer.CurrentCultureIgnoreCase);
		Entries.ItemsSource = ordered.Select(e => new
		{
			e.Name,
			Detail = e.Folder ? L.FilePreviewFolder : e.Size is long size ? FenceItem.FormatSize(size) : "",
			Glyph = Glyph(e.Folder ? PreviewKind.Folder : Path.GetExtension(e.Name).ToLowerInvariant() switch
			{
				".jpg" or ".jpeg" or ".png" or ".bmp" or ".gif" or ".webp" or ".svg" => PreviewKind.Image,
				".pdf" => PreviewKind.Pdf,
				".zip" or ".7z" or ".rar" or ".tar" => PreviewKind.Archive,
				".pptx" or ".odp" => PreviewKind.Slides,
				".csv" or ".tsv" or ".xlsx" or ".ods" => PreviewKind.Spreadsheet,
				".mp3" or ".wav" or ".flac" => PreviewKind.Audio,
				".mkv" or ".mp4" or ".mov" => PreviewKind.Video,
				_ => PreviewKind.Document,
			}),
		}).ToArray();
		Entries.ScrollIntoView(Entries.Items[0]);
	}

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
		Notice.Visibility = Article.Visibility = Body.Visibility = Reader.Visibility = Table.Visibility = Visibility.Collapsed;
		LineNumbers.Text = "";
		LineNumbers.Visibility = Visibility.Collapsed;
		Body.Text = "";
		Article.Children.Clear();
		_anchors.Clear();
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
		Reader.Visibility = Visibility.Visible;
		Reader.ScrollToHome();
		if (!_rawMode && (markdown || document))
		{
			Article.Visibility = Visibility.Visible;
			Reader.HorizontalScrollBarVisibility = ScrollBarVisibility.Disabled;
			TextElement.SetFontSize(Article, Body.FontSize + 1);
			ShowArticle(text);
			return;
		}
		bool code = ext is not ("" or ".txt" or ".text" or ".srt" or ".vtt");
		Body.Visibility = Visibility.Visible;
		Body.FontFamily = code ? CodeFamily : FontFamily;
		Body.TextWrapping = code ? TextWrapping.NoWrap : TextWrapping.Wrap;
		Reader.HorizontalScrollBarVisibility = code ? ScrollBarVisibility.Auto : ScrollBarVisibility.Disabled;
		if (code)
		{
			LineNumbers.Visibility = Visibility.Visible;
			LineNumbers.FontFamily = CodeFamily;
			LineNumbers.Text = string.Join('\n', Enumerable.Range(1, text.TrimEnd('\n').Count(c => c == '\n') + 1));
		}
		if (ext is ".cs" or ".c" or ".cpp" or ".h" or ".java" or ".py" or ".js" or ".jsx" or ".tsx" or ".ts" or ".go" or ".rs"
				or ".json" or ".ps1" or ".sh" or ".rb" or ".php" or ".yaml" or ".yml" or ".toml")
		{
			ShowCode(text, ext is ".py" or ".ps1" or ".sh" or ".rb" or ".yaml" or ".yml" or ".toml");
		}
		else
		{
			Body.Text = text;
		}
	}

	static readonly HashSet<string> Keywords = new(("as async await break case catch class const continue def do else enum export false False finally fn "
			+ "for foreach from func function if import in interface let match namespace new None null package private public raise return static struct switch "
			+ "throw true True try using var void while with yield").Split(' '));

	// 仅按词着色，不运行脚本。限制富文本节点数量，其余内容仍完整显示为普通文本。
	const string Tokens = """|"(?:\\.|[^"\\\n])*"|'(?:\\.|[^'\\\n])*'|\b(?:\d+(?:\.\d+)?|[a-zA-Z_]\w*)\b""";
	static readonly Regex SlashCode = new(@"//[^\n]*" + Tokens, RegexOptions.NonBacktracking);
	static readonly Regex HashCode = new(@"#[^\n]*" + Tokens, RegexOptions.NonBacktracking);

	void ShowCode(string text, bool hash)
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
				Body.Inlines.Add(text[start..token.Index]);
			}
			var span = new Run(token.Value);
			span.SetResourceReference(TextElement.ForegroundProperty, color);
			Body.Inlines.Add(span);
			start = token.Index + token.Length;
			if (++count == 600)
			{
				break;
			}
		}
		Body.Inlines.Add(text[start..]);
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

	TextBlock Paragraph(string text, bool markup = true)
	{
		var block = new TextBlock
		{
			TextWrapping = TextWrapping.Wrap, Margin = new Thickness(0, 2, 0, 8),
			LineHeight = Math.Ceiling(TextElement.GetFontSize(Article) * 1.72),
		};
		block.SetResourceReference(TextBlock.ForegroundProperty, "BodyInk");
		if (!markup)
		{
			block.Text = text;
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
		string[] lines = text.Split('\n');
		var code = new StringBuilder();
		string? fence = null;
		bool table = false;
		int blocks = 0;
		for (int i = 0; i < lines.Length; i++)
		{
			if (_pictures != null && _reading?.Illustrations?.FirstOrDefault(pic => pic.Line == i) is { } picture)
			{
				var source = new CroppedBitmap(_pictures, new Int32Rect(0, picture.Y, picture.Width, picture.Height));
				source.Freeze();
				var image = new Image { Source = source, MaxWidth = picture.Width, MaxHeight = picture.Height, Stretch = Stretch.Uniform, Margin = new Thickness(0, 8, 0, 16) };
				RenderOptions.SetBitmapScalingMode(image, BitmapScalingMode.HighQuality);
				Article.Children.Add(image);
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
				var mono = Paragraph(code.ToString().TrimEnd(), false);
				mono.FontFamily = CodeFamily;
				mono.Margin = new Thickness(14, 10, 14, 10);
				Article.Children.Add(new Border
				{
					Background = (Brush)Resources["SideFill"], CornerRadius = (CornerRadius)Resources["ButtonRadius"],
					Child = mono, Margin = new Thickness(0, 5, 0, 15),
				});
				fence = null;
				code.Clear();
				continue;
			}
			if (line.Length == 0)
			{
				if (table && Article.Children.Count > 0 && Article.Children[^1] is Border row)
				{
					row.Margin = new Thickness(0, 0, 0, 12);
				}
				table = false;
				continue;
			}
			if (++blocks > 550)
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
				int depth = heading.Groups[1].Length;
				string caption = heading.Groups[2].Value;
				var h = Paragraph(caption);
				h.FontWeight = FontWeights.SemiBold;
				h.FontSize = TextElement.GetFontSize(Article) * (depth == 1 ? 1.65 : depth == 2 ? 1.32 : 1.12);
				h.LineHeight = Math.Ceiling(h.FontSize * 1.42);
				h.Margin = new Thickness(0, sections.Count == 0 ? 0 : 16, 0, 10);
				_anchors.Add(h);
				sections.Add(new Section(h.Text, indent: (depth - 1) * 10));
				Article.Children.Add(h);
			}
			else if (line.StartsWith('>'))
			{
				var quote = Paragraph(line.TrimStart('>', ' '));
				quote.Margin = new Thickness(14, 6, 4, 6);
				Article.Children.Add(new Border
				{
					BorderThickness = new Thickness(3, 0, 0, 0), BorderBrush = (Brush)Resources["Accent"],
					Margin = new Thickness(0, 4, 0, 12), Child = quote,
				});
			}
			else if (line.StartsWith('|') && line.EndsWith('|') && line.Length > 2)
			{
				if (line.All(c => c is '-' or '|' or ':' or ' '))
				{
					continue;
				}
				var cells = line[1..^1].Split('|').Take(12).ToArray();
				var grid = new System.Windows.Controls.Primitives.UniformGrid { Rows = 1, Columns = cells.Length };
				foreach (string cell in cells)
				{
					var value = Paragraph(cell.Trim());
					value.Margin = new Thickness(10, 5, 10, 5);
					if (!table)
					{
						value.FontWeight = FontWeights.SemiBold;
					}
					grid.Children.Add(value);
				}
				Article.Children.Add(new Border
				{
					Background = (Brush)Resources[table ? "Stage" : "Group"], BorderBrush = (Brush)Resources["Stroke"],
					BorderThickness = new Thickness(0, 0, 0, 1), Child = grid,
				});
				table = true;
			}
			else if (line is "---" or "***" or "___")
			{
				Article.Children.Add(new Border { Height = 1, Background = (Brush)Resources["Stroke"], Margin = new Thickness(0, 10, 0, 12) });
			}
			else
			{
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
				var paragraph = Paragraph(line);
				if (list.Success)
				{
					paragraph.Margin = new Thickness(12, 0, 0, 3);
				}
				Article.Children.Add(paragraph);
			}
		}
		SetSections(L.FilePreviewOverview, sections.ToArray(), 0);
	}
}
