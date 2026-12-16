using System.Globalization;
using System.Windows;
using System.Windows.Media;
using System.Windows.Media.Imaging;
using System.Xml.Linq;

namespace MyDesktop.Core;

// 幻灯片只解析包内静态内容。主图和侧栏共用这条路径，按请求的边长分别生成像素。
internal sealed partial class PreviewArchive
{
	readonly Dictionary<string, Color> _slideColors = new()
	{
		["dk1"] = Colors.Black, ["lt1"] = Colors.White, ["accent1"] = Colors.SteelBlue,
	};
	int _pictureBytes = 24 * 1024 * 1024;
	int _shapes;
	int _slideEdge;

	PreviewResult Slides(PreviewRequest request)
	{
		var parts = Parts("ppt/presentation.xml", "sldId", "slides").ToArray();
		if ((uint)request.Page >= parts.Length)
		{
			return PreviewResult.Info(PreviewStatus.Unavailable);
		}
		_slideEdge = request.Edge;
		var path = parts[request.Page].Name;
		var slide = Load(path);
		var size = Elements(Load("ppt/presentation.xml"), "sldSz").FirstOrDefault();
		double w = Math.Clamp(Number(size, "cx", 12192000) / 12700, 64, 4096);
		double h = Math.Clamp(Number(size, "cy", 6858000) / 12700, 64, 4096);
		double scale = request.Edge / Math.Max(w, h);
		int width = Math.Max(1, (int)Math.Round(w * scale));
		int height = Math.Max(1, (int)Math.Round(h * scale));
		foreach (var paragraph in Elements(slide, "p"))
		{
			if (!Append(Content(paragraph)))
			{
				break;
			}
		}
		var links = PackageLinks(path);
		string? layoutPath = links.Values.FirstOrDefault(p => p.StartsWith("ppt/slideLayouts/", StringComparison.Ordinal));
		var layout = layoutPath == null ? null : Load(layoutPath);
		string? masterPath = layoutPath == null ? null : PackageLinks(layoutPath).Values.FirstOrDefault(p => p.StartsWith("ppt/slideMasters/", StringComparison.Ordinal));
		var master = masterPath == null ? null : Load(masterPath);
		string? theme = masterPath == null ? null : PackageLinks(masterPath).Values.FirstOrDefault(p => p.StartsWith("ppt/theme/", StringComparison.Ordinal));
		if (theme != null && Entry(theme) != null)
		{
			var colors = Elements(Load(theme), "clrScheme").FirstOrDefault();
			foreach (var color in colors?.Elements() ?? [])
			{
				if (ColorValue(color) is Color c)
				{
					_slideColors[color.Name.LocalName] = c;
				}
			}
		}

		var drawing = new DrawingVisual();
		using (var dc = drawing.RenderOpen())
		{
			dc.PushTransform(new ScaleTransform(scale, scale));
			var canvas = new Rect(0, 0, w, h);
			var bg = Child(Child(slide.Root, "cSld"), "bg") ?? Child(Child(layout?.Root, "cSld"), "bg") ?? Child(Child(master?.Root, "cSld"), "bg");
			Color paper = ColorValue(bg) ?? Colors.White;
			dc.DrawRectangle(new SolidColorBrush(paper), null, canvas);
			Brush ink = paper.R * 0.21 + paper.G * 0.72 + paper.B * 0.07 < 130 ? Brushes.White : Brushes.Black;
			var tree = Child(Child(slide.Root, "cSld"), "spTree");
			if (tree != null)
			{
				if (master != null && masterPath != null && slide.Root?.Attribute("showMasterSp")?.Value != "0")
				{
					DrawTree(dc, Child(Child(master.Root, "cSld"), "spTree"), null, null, PackageLinks(masterPath), ink, canvas, true);
				}
				if (layout != null && layoutPath != null)
				{
					DrawTree(dc, Child(Child(layout.Root, "cSld"), "spTree"), null, null, PackageLinks(layoutPath), ink, canvas, true);
				}
				DrawTree(dc, tree, layout, master, links, ink, canvas, false);
			}
			if (tree == null || _shapes == 0)
			{
				_partial = true;
				DrawText(dc, _text.ToString(), new Rect(w * 0.07, h * 0.1, w * 0.86, h * 0.8), ink, 22, false, TextAlignment.Left);
			}
			dc.Pop();
		}
		return RenderSlide(drawing, width, height, parts.Length);
	}

	PreviewResult RenderSlide(DrawingVisual drawing, int width, int height, int count)
	{
		var bitmap = new RenderTargetBitmap(width, height, 96, 96, PixelFormats.Pbgra32);
		bitmap.Render(drawing);
		var pixels = new byte[width * height * 4];
		bitmap.CopyPixels(pixels, width * 4, 0);
		return Finish(PreviewKind.Slides) with { Width = width, Height = height, Pages = count, Pixels = pixels };
	}

	// 只在归档内部解析相对路径，不向文件系统或外部 URI 发起请求。
	Dictionary<string, string> PackageLinks(string path)
	{
		var links = new Dictionary<string, string>(StringComparer.Ordinal);
		int slash = path.LastIndexOf('/');
		string rels = path[..(slash + 1)] + "_rels/" + path[(slash + 1)..] + ".rels";
		if (Entry(rels) == null)
		{
			return links;
		}
		foreach (var rel in Elements(Load(rels), "Relationship"))
		{
			if (rel.Attribute("Id")?.Value is not string id || rel.Attribute("Target")?.Value is not string target ||
					rel.Attribute("TargetMode")?.Value == "External" || target.Contains(':') || target.Contains('\\'))
			{
				continue;
			}
			string link = target.StartsWith('/') ? target[1..] : path[..(slash + 1)] + target;
			var steps = new List<string>();
			foreach (string step in link.Split('/'))
			{
				if (step == ".." && steps.Count > 0)
				{
					steps.RemoveAt(steps.Count - 1);
				}
				else if (step is not ("" or "."))
				{
					steps.Add(step);
				}
			}
			if (steps.Count > 1 && steps[0] is "ppt" or "word")
			{
				links[id] = string.Join('/', steps);
			}
		}
		return links;
	}

	static XElement? Child(XContainer? parent, string name) => parent?.Elements().FirstOrDefault(x => x.Name.LocalName == name);

	static double Number(XElement? node, string field, double fallback = 0) =>
			long.TryParse(node?.Attribute(field)?.Value, out long value) ? Math.Clamp(value, -100000000, 100000000) : fallback;

	Color? ColorValue(XElement? element)
	{
		if (element == null)
		{
			return null;
		}
		var color = element.Descendants().FirstOrDefault(n => n.Name.LocalName is "srgbClr" or "schemeClr" or "sysClr");
		var value = color?.Attribute("lastClr")?.Value ?? color?.Attribute("val")?.Value;
		if (value is not string name)
		{
			return null;
		}
		if (name.Length == 6 && uint.TryParse(name, NumberStyles.HexNumber, CultureInfo.InvariantCulture, out uint rgb))
		{
			return Color.FromRgb((byte)(rgb >> 16), (byte)(rgb >> 8), (byte)rgb);
		}
		name = name switch { "tx1" => "dk1", "tx2" => "dk2", "bg1" => "lt1", "bg2" => "lt2", _ => name };
		return _slideColors.TryGetValue(name, out Color known) ? known : null;
	}

	static XElement? Placeholder(XDocument? doc, XElement? marker)
	{
		if (doc == null || marker == null)
		{
			return null;
		}
		var id = marker.Attribute("idx")?.Value;
		var type = marker.Attribute("type")?.Value ?? "body";
		return Elements(doc, "sp").FirstOrDefault(s => Elements(s, "ph").FirstOrDefault() is { } ph &&
				(id != null ? ph.Attribute("idx")?.Value == id : ph.Attribute("type")?.Value == type));
	}

	void DrawTree(DrawingContext dc, XElement? tree, XDocument? layout, XDocument? master, Dictionary<string, string> links, Brush ink, Rect page, bool template, int depth = 0)
	{
		if (tree == null || depth > 8)
		{
			return;
		}
		foreach (var shape in tree.Elements())
		{
			string kind = shape.Name.LocalName;
			if (kind is "nvGrpSpPr" or "grpSpPr" or "extLst")
			{
				continue;
			}
			if (kind is not ("sp" or "pic" or "grpSp" or "cxnSp" or "graphicFrame"))
			{
				_partial = true;
				continue;
			}
			var ph = Elements(shape, "ph").FirstOrDefault();
			if (template && ph != null)
			{
				continue;
			}
			if (++_shapes > 400)
			{
				_partial = true;
				return;
			}
			var props = Child(shape, kind == "grpSp" ? "grpSpPr" : "spPr");
			var placement = Child(props, "xfrm") ?? Child(shape, "xfrm") ?? Child(Child(Placeholder(layout, ph), "spPr"), "xfrm")
					?? Child(Child(Placeholder(master, ph), "spPr"), "xfrm");
			var origin = Child(placement, "off");
			var size = Child(placement, "ext");
			bool title = ph?.Attribute("type")?.Value is "title" or "ctrTitle";
			var box = new Rect(Number(origin, "x") / 12700, Number(origin, "y") / 12700,
					Math.Max(1, Number(size, "cx") / 12700), Math.Max(1, Number(size, "cy") / 12700));
			if (placement == null)
			{
				box = new Rect(page.Width * 0.06, page.Height * (title ? 0.05 : 0.26), page.Width * 0.88, page.Height * (title ? 0.2 : 0.68));
			}
			if (kind == "grpSp")
			{
				var from = Child(placement, "chOff");
				var extent = Child(placement, "chExt");
				double sx = Math.Clamp(box.Width / Math.Max(1, Number(extent, "cx") / 12700), 0.01, 100);
				double sy = Math.Clamp(box.Height / Math.Max(1, Number(extent, "cy") / 12700), 0.01, 100);
				dc.PushTransform(new MatrixTransform(sx, 0, 0, sy, box.X - Number(from, "x") / 12700 * sx, box.Y - Number(from, "y") / 12700 * sy));
				DrawTree(dc, shape, layout, master, links, ink, page, template, depth + 1);
				dc.Pop();
				continue;
			}
			dc.PushTransform(new RotateTransform(Number(placement, "rot") / 60000, box.X + box.Width / 2, box.Y + box.Height / 2));
			dc.PushClip(new RectangleGeometry(box));
			if (kind == "pic")
			{
				DrawPicture(dc, shape, links, box);
			}
			else
			{
				var fill = ColorValue(Child(props, "solidFill"));
				var stroke = ColorValue(Child(Child(props, "ln"), "solidFill"));
				var brush = fill is Color c ? new SolidColorBrush(c) : null;
				var pen = stroke is Color color ? new Pen(new SolidColorBrush(color), 1) : null;
				switch (Child(props, "prstGeom")?.Attribute("prst")?.Value)
				{
					case "ellipse": dc.DrawEllipse(brush, pen, new Point(box.X + box.Width / 2, box.Y + box.Height / 2), box.Width / 2, box.Height / 2); break;
					case "line": dc.DrawLine(pen ?? new Pen(ink, 1), box.TopLeft, box.BottomRight); break;
					case "roundRect": dc.DrawRoundedRectangle(brush, pen, box, 8, 8); break;
					default: dc.DrawRectangle(brush, pen, box); break;
				}
				if (kind == "graphicFrame")
				{
					_partial = true;
				}
				DrawParagraphs(dc, shape, box, ink, title);
			}
			dc.Pop();
			dc.Pop();
		}
	}

	void DrawPicture(DrawingContext dc, XElement shape, Dictionary<string, string> links, Rect box)
	{
		string? id = Elements(shape, "blip").FirstOrDefault()?.Attributes().FirstOrDefault(a => a.Name.LocalName == "embed")?.Value;
		int edge = Math.Min(_slideEdge, (int)Math.Clamp(Math.Max(box.Width, box.Height) * 2, 64, PreviewProtocol.MaxEdge));
		if (id == null || !links.TryGetValue(id, out var path) || ReadPicture(path, edge) is not { } image)
		{
			_partial = true;
			return;
		}
		var crop = Elements(shape, "srcRect").FirstOrDefault();
		var left = Number(crop, "l") / 100000;
		var top = Number(crop, "t") / 100000;
		double w = box.Width / Math.Max(0.05, 1 - left - Number(crop, "r") / 100000);
		double h = box.Height / Math.Max(0.05, 1 - top - Number(crop, "b") / 100000);
		dc.DrawImage(image, new Rect(box.X - w * left, box.Y - h * top, w, h));
	}

	void DrawParagraphs(DrawingContext dc, XElement shape, Rect box, Brush ink, bool title)
	{
		var props = Elements(shape, "bodyPr").FirstOrDefault();
		double x = box.X + Number(props, "lIns", 91440) / 12700;
		double y = box.Y + Number(props, "tIns", 45720) / 12700;
		double width = box.Right - x - Number(props, "rIns", 91440) / 12700;
		if (width <= 1)
		{
			return;
		}
		foreach (var p in Elements(shape, "p").Take(160))
		{
			var para = Child(p, "pPr");
			var style = Elements(p, "rPr").FirstOrDefault() ?? Child(para, "defRPr");
			string text = Content(p);
			double size = Math.Clamp(Number(style, "sz", title ? 3400 : 1800) / 100, 5, 190);
			if (text.Length == 0)
			{
				y += size;
				continue;
			}
			if (y >= box.Bottom)
			{
				_partial = true;
				break;
			}
			if (Child(para, "buChar")?.Attribute("char")?.Value is string bullet)
			{
				text = bullet + "  " + text;
			}
			bool bold = title || style?.Attribute("b")?.Value is "1" or "true";
			var color = ColorValue(Child(style, "solidFill"));
			var brush = color is Color c ? new SolidColorBrush(c) : ink;
			var align = para?.Attribute("algn")?.Value switch { "ctr" => TextAlignment.Center, "r" => TextAlignment.Right, _ => TextAlignment.Left };
			y += DrawText(dc, text, new Rect(x, y, width, box.Bottom - y), brush, size, bold, align);
		}
	}

	static double DrawText(DrawingContext dc, string text, Rect rect, Brush brush, double size, bool bold, TextAlignment alignment)
	{
		var family = new FontFamily("Segoe UI, Microsoft YaHei UI");
		var face = new Typeface(family, FontStyles.Normal, bold ? FontWeights.Bold : FontWeights.Normal, FontStretches.Normal);
		var formatted = new FormattedText(text[..Math.Min(text.Length, 4096)], CultureInfo.CurrentCulture, FlowDirection.LeftToRight, face, size, brush, 1)
		{
			MaxTextWidth = rect.Width,
			MaxTextHeight = Math.Max(rect.Height, size * 1.55),
			TextAlignment = alignment,
			Trimming = TextTrimming.CharacterEllipsis,
		};
		dc.DrawText(formatted, rect.TopLeft);
		return formatted.Height;
	}
}
