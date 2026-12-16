using System.Globalization;
using System.Windows;
using System.Windows.Media;
using System.Windows.Media.Imaging;
using System.Xml.Linq;

namespace MyDesktop.Core;

internal sealed partial class PreviewArchive
{
	static string? Attribute(XElement? node, string name) => node?.Attributes().FirstOrDefault(a => a.Name.LocalName == name)?.Value;

	static int CountOf(XElement element, string key, int limit) =>
			int.TryParse(Attribute(element, key), out int count) ? Math.Clamp(count, 1, limit) : 1;

	// 仅从当前归档读图片。统一限制读取量，并拒绝 URL、外部关系与可执行的图形指令。
	BitmapSource? ReadPicture(string? path, int width)
	{
		if (path == null || !(path.StartsWith("ppt/media/", StringComparison.Ordinal) || path.StartsWith("word/media/", StringComparison.Ordinal)
				|| path.StartsWith("Pictures/", StringComparison.Ordinal)) || path.Contains("..")
				|| Path.GetExtension(path).ToLowerInvariant() is not (".jpg" or ".png" or ".jpeg" or ".bmp" or ".gif")
				|| Entry(path) is not { } entry || entry.Length > _pictureBytes)
		{
			_partial = true;
			return null;
		}
		_pictureBytes -= (int)entry.Length;
		try
		{
			using var source = entry.Open();
			using var input = new MemoryStream();
			input.SetLength(entry.Length);
			source.ReadExactly(input.GetBuffer().AsSpan(0, (int)entry.Length));
			var decoder = BitmapDecoder.Create(input, BitmapCreateOptions.PreservePixelFormat, BitmapCacheOption.OnDemand);
			var frame = decoder.Frames[0];
			if (frame.PixelWidth is < 1 or > 32768 || frame.PixelHeight is < 1 or > 32768 || (long)frame.PixelWidth * frame.PixelHeight > 40000000)
			{
				_partial = true;
				return null;
			}
			input.Position = 0;
			var image = new BitmapImage();
			image.BeginInit();
			image.CacheOption = BitmapCacheOption.OnLoad;
			image.StreamSource = input;
			if (frame.PixelHeight > frame.PixelWidth)
			{
				image.DecodePixelHeight = Math.Min(frame.PixelHeight, width);
			}
			else
			{
				image.DecodePixelWidth = Math.Min(frame.PixelWidth, width);
			}
			image.EndInit();
			image.Freeze();
			return image;
		}
		catch (Exception ex) when (ex is IOException or NotSupportedException or ArgumentException or InvalidOperationException)
		{
			_partial = true;
			return null;
		}
	}

	// 保留段落、实际标题层级和表格各行。插图在工作进程解码，按行号关联受限像素，阅读窗口不再打开归档。
	PreviewResult Document(bool odt)
	{
		var xml = Load(odt ? "content.xml" : "word/document.xml");
		var links = odt ? null : PackageLinks("word/document.xml");
		var images = new List<PreviewPicture>();
		using var buffer = new MemoryStream();
		const int width = 800;
		int height = 0;
		int line = 0;
		var body = Elements(xml, odt ? "text" : "body").FirstOrDefault() ?? xml.Root!;
		foreach (var block in body.Elements())
		{
			if (_text.Length >= PreviewProtocol.MaxText)
			{
				_partial = true;
				break;
			}
			if (block.Name.LocalName is "tbl" or "table")
			{
				foreach (var row in Elements(block, odt ? "table-row" : "tr"))
				{
					var values = row.Elements().Where(e => e.Name.LocalName is "tc" or "table-cell" or "covered-table-cell")
							.Take(12).Select(c => (odt ? c.Value : Content(c)).Replace('|', '｜').Replace('\n', ' ').Replace('\r', ' '));
					if (!Append("|" + string.Join('|', values) + "|"))
					{
						break;
					}
					line++;
				}
				Append("");
				line++;
				continue;
			}
			if (block.Name.LocalName is not ("p" or "h"))
			{
				continue;
			}
			string style = odt ? Attribute(block, "style-name") ?? "" : Attribute(Elements(block, "pStyle").FirstOrDefault(), "val") ?? "";
			int level = style == "Title" ? 1 : block.Name.LocalName == "h" ? CountOf(block, "outline-level", 5) + 1
					: style.StartsWith("Heading", StringComparison.OrdinalIgnoreCase) && int.TryParse(style[7..].Trim(), out int depth) ? Math.Clamp(depth, 0, 5) + 1 : 0;
			var text = (odt ? block.Value : Content(block)).Replace('\r', ' ').Replace('\n', ' ').Trim();
			if (text.Length != 0)
			{
				if (!Append((level > 0 ? new string('#', level) + " " : "") + text))
				{
					break;
				}
				line++;
			}
			foreach (var pic in Elements(block, odt ? "image" : "blip"))
			{
				if (images.Count >= 10 || height >= PreviewProtocol.MaxEdge - 50)
				{
					_partial = true;
					break;
				}
				var path = odt ? Attribute(pic, "href") : links!.GetValueOrDefault(Attribute(pic, "embed") ?? "");
				var image = ReadPicture(path, Math.Min(width, PreviewProtocol.MaxEdge - height));
				if (image == null)
				{
					continue;
				}
				var formatted = new FormatConvertedBitmap(image, PixelFormats.Pbgra32, null, 0);
				int bytes = width * formatted.PixelHeight * 4;
				int offset = (int)buffer.Length;
				buffer.SetLength(offset + bytes);
				formatted.CopyPixels(buffer.GetBuffer(), width * 4, offset);
				images.Add(new(line++, height, image.PixelWidth, image.PixelHeight));
				height += image.PixelHeight;
				Append("");
			}
		}
		var result = Finish(PreviewKind.Document);
		return images.Count == 0 ? result : result with { Illustrations = images.ToArray(), Width = width, Height = height, Pixels = buffer.ToArray() };
	}

	PreviewResult OpenSheets(PreviewRequest request)
	{
		var doc = Load("content.xml");
		var sheets = Elements(doc, "table").Where(t => Attribute(t, "display") != "false").Take(128).ToArray();
		if ((uint)request.Page >= sheets.Length)
		{
			return PreviewResult.Info(PreviewStatus.Unavailable);
		}
		int rows = 0;
		foreach (var row in Elements(sheets[request.Page], "table-row"))
		{
			if (Attribute(row, "visibility") is "collapse" or "filter")
			{
				continue;
			}
			var values = new List<string>();
			foreach (var cell in row.Elements().Where(e => e.Name.LocalName is "table-cell" or "covered-table-cell"))
			{
				string value = string.Join(" ", Elements(cell, "p").Select(p => p.Value)).Replace('\n', ' ').Replace('\t', ' ').Replace('\r', ' ');
				int count = CountOf(cell, "number-columns-repeated", 64);
				if (values.Count + count > 64 && value.Length > 0)
				{
					_partial = true;
				}
				values.AddRange(Enumerable.Repeat(value, Math.Min(64 - values.Count, count)));
			}
			string line = string.Join('\t', values).TrimEnd();
			if (line.Length == 0)
			{
				continue;
			}
			if (++rows > 300 || !Append(line))
			{
				_partial = true;
				break;
			}
		}
		return Finish(PreviewKind.Spreadsheet) with
		{
			Pages = sheets.Length,
			SheetNames = sheets.Select((s, i) => new string((Attribute(s, "name") ?? (i + 1).ToString()).Take(64).ToArray())).ToArray(),
		};
	}

	static double Points(string? length, double fallback = 0)
	{
		if (length == null || length.Length < 3 || !double.TryParse(length[..^2], NumberStyles.Number, CultureInfo.InvariantCulture, out double n))
		{
			return fallback;
		}
		return Math.Clamp(length[^2..] switch
		{
			"cm" => n * 72 / 2.54, "mm" => n * 72 / 25.4, "in" => n * 72, "pt" => n, "px" => n * 0.75, _ => fallback,
		}, -4096, 4096);
	}

	PreviewResult OpenSlides(PreviewRequest request)
	{
		var xml = Load("content.xml");
		var pages = Elements(xml, "page").ToArray();
		if ((uint)request.Page >= pages.Length)
		{
			return PreviewResult.Info(PreviewStatus.Unavailable);
		}
		var page = pages[request.Page];
		var styles = Elements(xml, "style").ToLookup(s => Attribute(s, "name"));
		XElement? Properties(XElement element, string name) => Child(styles[Attribute(element, "style-name")].FirstOrDefault(), name);
		static Color Parse(string? value, Color fallback) =>
				value is { Length: 7 } && value[0] == '#' && uint.TryParse(value[1..], NumberStyles.HexNumber, CultureInfo.InvariantCulture, out uint rgb)
				? Color.FromRgb((byte)(rgb >> 16), (byte)(rgb >> 8), (byte)rgb) : fallback;

		var format = Entry("styles.xml") != null ? Elements(Load("styles.xml"), "page-layout-properties")
				.FirstOrDefault(x => Attribute(x, "print-orientation") == "landscape") : null;
		double w = Math.Max(64, Points(Attribute(format, "page-width"), 960));
		double h = Math.Max(64, Points(Attribute(format, "page-height"), 540));
		double ratio = request.Edge / Math.Max(w, h);
		int width = Math.Max(1, (int)Math.Round(w * ratio));
		int height = Math.Max(1, (int)Math.Round(h * ratio));
		var paper = Parse(Attribute(Properties(page, "drawing-page-properties"), "fill-color"), Colors.White);
		var ink = paper.R + paper.G + paper.B > 382 ? Colors.Black : Colors.White;
		var drawing = new DrawingVisual();
		using (var dc = drawing.RenderOpen())
		{
			dc.PushTransform(new ScaleTransform(ratio, ratio));
			dc.DrawRectangle(new SolidColorBrush(paper), null, new Rect(0, 0, w, h));
			foreach (var part in page.Elements().Where(e => e.Name.LocalName is "frame" or "custom-shape" or "rect").Take(400))
			{
				var box = new Rect(Points(Attribute(part, "x")), Points(Attribute(part, "y")), Math.Max(1, Points(Attribute(part, "width"))),
						Math.Max(1, Points(Attribute(part, "height"))));
				dc.PushClip(new RectangleGeometry(box));
				if (Child(part, "image") is { } pic)
				{
					if (ReadPicture(Attribute(pic, "href"), Math.Min(request.Edge, 1600)) is { } image)
					{
						dc.DrawImage(image, box);
					}
				}
				else
				{
					double y = box.Top;
					foreach (var p in Elements(part, "p"))
					{
						string text = p.Value;
						var props = Properties(Child(p, "span") ?? p, "text-properties");
						var brush = new SolidColorBrush(Parse(Attribute(props, "color"), ink));
						double size = Math.Clamp(Points(Attribute(props, "font-size"), 18), 5, 190);
						if (y >= box.Bottom || !Append(text))
						{
							_partial = true;
							break;
						}
						y += DrawText(dc, text, new Rect(box.X, y, box.Width, box.Bottom - y), brush, size, Attribute(props, "font-weight") == "bold", TextAlignment.Left);
					}
				}
				dc.Pop();
			}
			dc.Pop();
		}
		return RenderSlide(drawing, width, height, pages.Length);
	}
}
