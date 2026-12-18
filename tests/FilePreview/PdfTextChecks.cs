using System.Diagnostics;
using System.IO.Compression;
using System.Security.Cryptography;
using System.Text;
using System.Windows;
using System.Windows.Controls;
using System.Windows.Input;
using System.Windows.Media;
using System.Windows.Media.Imaging;
using MyDesktop.Core;
using MyDesktop.Models;
using MyDesktop.Services;
using MyDesktop.Views;

namespace MyDesktop.Tests;

internal static partial class PreviewTests
{
	/// <summary>
	/// 测试用的最小 PDF 写入器：对象按添加顺序编号。
	/// 可以把非流对象装进对象流并用带预测器的交叉引用流索引，
	/// 也可以按标准安全处理器加密各个流（RC4 或 AES-128，空的打开密码）。
	/// </summary>
	sealed class PdfFixture
	{
		readonly List<(string Dict, byte[]? Stream)> _objects = [];

		public int Add(string dict, byte[]? stream = null)
		{
			_objects.Add((dict, stream));
			return _objects.Count;
		}

		public int Add(string dict, string stream) => Add(dict, Encoding.Latin1.GetBytes(stream));

		public void Set(int number, string dict) => _objects[number - 1] = (dict, null);

		static byte[] Deflate(byte[] data)
		{
			var output = new MemoryStream();
			using (var zlib = new ZLibStream(output, CompressionLevel.Optimal, true))
			{
				zlib.Write(data);
			}
			return output.ToArray();
		}

		static string WithLength(string dict, int length, bool flate) => dict[..dict.LastIndexOf(">>", StringComparison.Ordinal)]
				+ (flate ? "/Filter /FlateDecode " : "") + $"/Length {length} >>";

		public byte[] Build(int root, bool compact = false, bool aes = false, bool encrypt = false, bool wrongPassword = false, bool brokenXref = false)
		{
			var file = new MemoryStream();
			void Write(string text) => file.Write(Encoding.Latin1.GetBytes(text));
			Write("%PDF-1.7\n%\u00e2\u00e3\u00cf\u00d3\n");
			byte[] id = MD5.HashData(Encoding.ASCII.GetBytes("partita fixture"));
			byte[]? key = null;
			string trailerExtra = "";
			int count = _objects.Count;
			var offsets = new long[count + 3];
			var packed = new Dictionary<int, (int Container, int Index)>();
			if (encrypt)
			{
				var owner = Enumerable.Range(0, 32).Select(i => (byte)(i * 7 + 3)).ToArray();
				int permissions = -4;
				var input = new List<byte>(Padding);
				input.AddRange(owner);
				input.AddRange(BitConverter.GetBytes(permissions));
				input.AddRange(id);
				byte[] digest = MD5.HashData(input.ToArray());
				for (int i = 0; i < 50; i++)
				{
					digest = MD5.HashData(digest);
				}
				key = digest;
				var check = Rc4(key, MD5.HashData([.. Padding, .. id]));
				for (byte round = 1; round <= 19; round++)
				{
					check = Rc4(key.Select(k => (byte)(k ^ round)).ToArray(), check);
				}
				byte[] user = [.. check, .. new byte[16]];
				if (wrongPassword)
				{
					user[0] ^= 0xFF;
				}
				string filters = aes ? "/V 4 /R 4 /Length 128 /CF << /StdCF << /CFM /AESV2 /Length 16 >> >> /StmF /StdCF /StrF /StdCF"
						: "/V 2 /R 3 /Length 128";
				count++;
				_objects.Add(($"<< /Filter /Standard {filters} /O <{Convert.ToHexString(owner)}> /U <{Convert.ToHexString(user)}> /P {permissions} >>", null));
				offsets = new long[count + 3];
				trailerExtra = $"/Encrypt {count} 0 R ";
			}
			trailerExtra += $"/ID [<{Convert.ToHexString(id)}> <{Convert.ToHexString(id)}>] ";
			byte[] Seal(int number, byte[] data)
			{
				if (key == null || number == count)
				{
					return data;
				}
				byte[] salted = [.. key, (byte)number, (byte)(number >> 8), (byte)(number >> 16), 0, 0, .. (aes ? "sAlT"u8.ToArray() : [])];
				var objectKey = MD5.HashData(salted).AsSpan(0, 16).ToArray();
				if (!aes)
				{
					return Rc4(objectKey, data);
				}
				using var cipher = Aes.Create();
				cipher.Key = objectKey;
				var iv = RandomNumberGenerator.GetBytes(16);
				return [.. iv, .. cipher.EncryptCbc(data, iv, PaddingMode.PKCS7)];
			}
			void Direct(int number, string dict, byte[]? stream)
			{
				offsets[number] = file.Position;
				if (stream == null)
				{
					Write($"{number} 0 obj\n{dict}\nendobj\n");
					return;
				}
				var data = compact ? Deflate(stream) : stream;
				data = Seal(number, data);
				Write($"{number} 0 obj\n{WithLength(dict, data.Length, compact)}\nstream\n");
				file.Write(data);
				Write("\nendstream\nendobj\n");
			}
			if (!compact)
			{
				for (int i = 0; i < count; i++)
				{
					Direct(i + 1, _objects[i].Dict, _objects[i].Stream);
				}
				long xref = file.Position;
				Write($"xref\n0 {count + 1}\n0000000000 65535 f \n");
				for (int i = 1; i <= count; i++)
				{
					Write($"{offsets[i]:D10} 00000 n \n");
				}
				Write($"trailer\n<< /Size {count + 1} /Root {root} 0 R {trailerExtra}>>\nstartxref\n{(brokenXref ? xref + 37 : xref)}\n%%EOF\n");
				return file.ToArray();
			}
			// 非流对象装进一个对象流，交叉引用流按 W [1 4 2] 记录，用 PNG Up 预测器压缩。
			int container = count + 1;
			int xrefNumber = count + 2;
			var header = new StringBuilder();
			var body = new StringBuilder();
			int index = 0;
			for (int i = 0; i < count; i++)
			{
				if (_objects[i].Stream == null)
				{
					header.Append($"{i + 1} {body.Length} ");
					body.Append(_objects[i].Dict).Append('\n');
					packed[i + 1] = (container, index++);
				}
			}
			for (int i = 0; i < count; i++)
			{
				if (_objects[i].Stream != null)
				{
					Direct(i + 1, _objects[i].Dict, _objects[i].Stream);
				}
			}
			string first = header.ToString();
			Direct(container, $"<< /Type /ObjStm /N {index} /First {Encoding.Latin1.GetByteCount(first)} >>", Encoding.Latin1.GetBytes(first + body));
			offsets[xrefNumber] = file.Position;
			var rows = new List<byte[]>();
			for (int number = 0; number <= xrefNumber; number++)
			{
				var row = new byte[7];
				if (packed.TryGetValue(number, out var slot))
				{
					row[0] = 2;
					BitConverter.TryWriteBytes(row.AsSpan(1, 4), System.Buffers.Binary.BinaryPrimitives.ReverseEndianness(slot.Container));
					row[5] = (byte)(slot.Index >> 8);
					row[6] = (byte)slot.Index;
				}
				else if (number > 0)
				{
					row[0] = 1;
					BitConverter.TryWriteBytes(row.AsSpan(1, 4), System.Buffers.Binary.BinaryPrimitives.ReverseEndianness((int)offsets[number]));
				}
				rows.Add(row);
			}
			var predicted = new List<byte>();
			var previous = new byte[7];
			foreach (var row in rows)
			{
				predicted.Add(2);
				predicted.AddRange(row.Select((b, i) => (byte)(b - previous[i])));
				previous = row;
			}
			var compressed = Deflate(predicted.ToArray());
			Write($"{xrefNumber} 0 obj\n<< /Type /XRef /Size {xrefNumber + 1} /W [1 4 2] /Root {root} 0 R {trailerExtra}"
					+ $"/Filter /FlateDecode /DecodeParms << /Predictor 12 /Columns 7 >> /Length {compressed.Length} >>\nstream\n");
			file.Write(compressed);
			Write($"\nendstream\nendobj\nstartxref\n{offsets[xrefNumber]}\n%%EOF\n");
			return file.ToArray();
		}

		static readonly byte[] Padding =
		[
			0x28, 0xBF, 0x4E, 0x5E, 0x4E, 0x75, 0x8A, 0x41, 0x64, 0x00, 0x4E, 0x56, 0xFF, 0xFA, 0x01, 0x08,
			0x2E, 0x2E, 0x00, 0xB6, 0xD0, 0x68, 0x3E, 0x80, 0x2F, 0x0C, 0xA9, 0xFE, 0x64, 0x53, 0x69, 0x7A,
		];

		static byte[] Rc4(byte[] key, byte[] data)
		{
			var state = Enumerable.Range(0, 256).Select(i => (byte)i).ToArray();
			for (int i = 0, j = 0; i < 256; i++)
			{
				j = (j + state[i] + key[i % key.Length]) & 255;
				(state[i], state[j]) = (state[j], state[i]);
			}
			var output = new byte[data.Length];
			for (int n = 0, i = 0, j = 0; n < data.Length; n++)
			{
				i = (i + 1) & 255;
				j = (j + state[i]) & 255;
				(state[i], state[j]) = (state[j], state[i]);
				output[n] = (byte)(data[n] ^ state[(state[i] + state[j]) & 255]);
			}
			return output;
		}
	}

	const string Helvetica = "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /WinAnsiEncoding >>";

	// 各页 240 × 340，每页两行 Helvetica 文字：「Page n alpha beta」和「gamma delta」。
	static byte[] TextPdf(int pages, bool compact = false, bool aes = false, bool encrypt = false, bool wrongPassword = false, bool brokenXref = false)
	{
		var pdf = new PdfFixture();
		int catalog = pdf.Add("<< /Type /Catalog /Pages 2 0 R >>");
		pdf.Add("");
		int font = pdf.Add(Helvetica);
		var kids = new List<int>();
		for (int i = 0; i < pages; i++)
		{
			int content = pdf.Add("<< >>", $"BT /F1 20 Tf 20 300 Td (Page {i + 1} alpha beta) Tj 0 -30 Td (gamma delta) Tj ET");
			kids.Add(pdf.Add($"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 240 340] /Contents {content} 0 R /Resources << /Font << /F1 {font} 0 R >> >> >>"));
		}
		pdf.Set(2, $"<< /Type /Pages /Count {pages} /Kids [{string.Join(' ', kids.Select(k => $"{k} 0 R"))}] >>");
		return pdf.Build(catalog, compact, aes, encrypt, wrongPassword, brokenXref);
	}

	// 一页里放各种写法：TJ 字距、显式和推断的空格、换行、ActualText、表单 XObject、Type0 中文字体和旋转页。
	static byte[] MixedPdf()
	{
		var pdf = new PdfFixture();
		int catalog = pdf.Add("<< /Type /Catalog /Pages 2 0 R >>");
		pdf.Add("");
		int font = pdf.Add(Helvetica);
		const string cmap = """
				/CIDInit /ProcSet findresource begin 12 dict begin begincmap
				/CMapName /Fixture def
				1 begincodespacerange <0000> <FFFF> endcodespacerange
				2 beginbfchar <0001> <706F> <0002> <5854> endbfchar
				2 beginbfrange <0003> <0004> [<89C2> <6D4B>] <0010> <0012> <0041> endbfrange
				endcmap CMapName currentdict /CMap defineresource pop end end
				""";
		int unicode = pdf.Add("<< >>", Encoding.ASCII.GetBytes(cmap));
		int descendant = pdf.Add("<< /Type /Font /Subtype /CIDFontType0 /BaseFont /STSong-Light /CIDSystemInfo << /Registry (Adobe) /Ordering (GB1) /Supplement 2 >> /DW 1000 >>");
		int song = pdf.Add($"<< /Type /Font /Subtype /Type0 /BaseFont /STSong-Light /Encoding /Identity-H /DescendantFonts [{descendant} 0 R] /ToUnicode {unicode} 0 R >>");
		int form = pdf.Add($"<< /Type /XObject /Subtype /Form /BBox [0 0 240 340] /Matrix [1 0 0 1 0 -200] /Resources << /Font << /F1 {font} 0 R >> >> >>",
				"BT /F1 12 Tf 20 230 Td (inside form) Tj ET");
		string text = """
				BT /F1 20 Tf 20 300 Td [(Hello) -600 (world)] TJ
				0 -24 Td [(Ke) 40 (rning) ( ok)] TJ
				0 -24 Td /Span << /ActualText <FEFF0066> >> BDC (X) Tj EMC (ine) Tj ET
				BT /F2 24 Tf 20 200 Td <0001000200030004> Tj 0 -30 Td <001000110012> Tj ET
				q /Fm1 Do Q
				""";
		int content = pdf.Add("<< >>", Encoding.ASCII.GetBytes(text));
		int page = pdf.Add($"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 240 340] /Contents {content} 0 R "
				+ $"/Resources << /Font << /F1 {font} 0 R /F2 {song} 0 R >> /XObject << /Fm1 {form} 0 R >> >> >>");
		int turned = pdf.Add("<< >>", "BT /F1 20 Tf 20 300 Td (Rotated) Tj ET");
		int rotated = pdf.Add($"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 240 340] /Rotate 90 /Contents {turned} 0 R /Resources << /Font << /F1 {font} 0 R >> >> >>");
		pdf.Set(2, $"<< /Type /Pages /Count 2 /Kids [{page} 0 R {rotated} 0 R] >>");
		return pdf.Build(catalog);
	}

	static PdfPageText PageText(byte[] data, int page)
	{
		var file = new PdfFile(data);
		return PdfText.Read(file, page, Stopwatch.GetTimestamp() + Stopwatch.Frequency * 5);
	}

	static void PdfParserChecks()
	{
		var plain = PageText(TextPdf(1), 0);
		Check(plain.Text == "Page 1 alpha beta\ngamma delta" && plain.Complete, "PDF text lines");
		Check(plain.Boxes.Length == plain.Text.Length * 4 && Math.Abs(plain.Boxes[0] - 20 / 240f) < 0.01 && Math.Abs(plain.Boxes[1] - 24 / 340f) < 0.01
				&& plain.Boxes[2] > plain.Boxes[0] && plain.Boxes[3] > plain.Boxes[1], "PDF glyph boxes");
		Check(PageText(TextPdf(3, compact: true), 2).Text == "Page 3 alpha beta\ngamma delta", "PDF object and xref streams");
		Check(PageText(TextPdf(2, brokenXref: true), 1).Text == "Page 2 alpha beta\ngamma delta", "PDF rebuilds a broken xref");
		Check(PageText(TextPdf(1, encrypt: true), 0).Text == "Page 1 alpha beta\ngamma delta", "PDF RC4 encryption");
		Check(PageText(TextPdf(1, encrypt: true, aes: true), 0).Text == "Page 1 alpha beta\ngamma delta", "PDF AES encryption");
		var locked = new PdfFile(TextPdf(1, encrypt: true, wrongPassword: true));
		Check(locked.Locked && PdfText.Read(locked, 0, long.MaxValue).Text.Length == 0, "PDF with an open password gives no text");
		var mixed = PageText(MixedPdf(), 0);
		Check(mixed.Text == "Hello world\nKerning ok\nfine\n灯塔观测\nABC\ninside form", "PDF mixed text: " + mixed.Text.Replace("\n", "|"));
		var rotated = PageText(MixedPdf(), 1);
		Check(rotated.Text == "Rotated" && rotated.Boxes[0] > 0.8 && rotated.Boxes[1] < 0.15 && rotated.Boxes[5] > rotated.Boxes[1], "PDF rotated page boxes");
		Check(PageText(Encoding.ASCII.GetBytes("%PDF-1.4\nnot really a pdf"), 0).Text.Length == 0, "PDF garbage has no pages");
	}

	static async Task PdfWorkerChecks(PreviewWorkerClient worker, Func<int> next)
	{
		File.WriteAllBytes(Local("text.pdf"), TextPdf(3));
		var page = await worker.ReadAsync(new(next(), Local("text.pdf"), false, 1, 1, TextPages: 1), CancellationToken.None);
		var sheet = PdfSheetText.From(page);
		Check(page is { Kind: PreviewKind.Pdf, Pages: 3, TextPages: 1, TextBoxes: true } && sheet?.Text == "Page 2 alpha beta\ngamma delta"
				&& sheet.Box(0).X > 0.05 && sheet.Box(0).Width > 0, "worker PDF page text");
		var all = await worker.ReadAsync(new(next(), Local("text.pdf"), false, 1, 0, TextPages: 5), CancellationToken.None);
		string joined = all.Pixels is { } data ? Encoding.Unicode.GetString(data) : "";
		Check(all is { TextPages: 3, TextBoxes: false } && joined.Split('\f').Length == 3 && joined.StartsWith("Page 1 alpha beta\ngamma delta\fPage 2", StringComparison.Ordinal),
				"worker PDF plain text range");
		var image = await worker.ReadAsync(new(next(), Local("text.pdf"), false, 300, 0, Layout: true), CancellationToken.None);
		Check(image is { Kind: PreviewKind.Pdf, Pages: 3, TextPages: 0 } && image.Pixels?.Length == image.Width * image.Height * 4, "PDF render still works next to text");
	}

	// 连续阅读的 PDF：可见页的文字自动读入，字上命中，选区跨页，全选和复制拼出整份文字。测试不碰系统剪贴板。
	static async Task PdfSelectionChecks(FilePreviewWindow window, ScrollViewer canvas, Canvas sheets, Func<Func<bool>, string, Task> until, Func<Key, ModifierKeys, bool> press)
	{
		await until(() => window.TextOf(0) != null, "PDF text arrives for the first page");
		var text = window.TextOf(0)!;
		Check(text.Text == "Page 1 alpha beta\ngamma delta", "first page text in the window");
		var first = sheets.Children.OfType<Border>().OrderBy(Canvas.GetTop).First();
		Point Center(int index)
		{
			var box = text.Box(index);
			return first.TranslatePoint(new Point((box.X + box.Width / 2) * first.ActualWidth, (box.Y + box.Height / 2) * first.ActualHeight), canvas);
		}
		var hit = window.HitText(Center(7), false);
		Check(hit is ({ Page: 0, Index: 7 or 8 }, true), "hit test lands on the glyph");
		var gap = first.TranslatePoint(new Point(first.ActualWidth * 0.5, first.ActualHeight * 0.9), canvas);
		Check(window.HitText(gap, false) is null && window.HitText(gap, true) is (_, false), "blank page area is not text");
		// 拖到第二行（较短）行尾右边的空白处：落在这一行的末尾，不跳到上面较长的第一行。
		var tail = text.Box(28);
		var right = first.TranslatePoint(new Point(first.ActualWidth * 0.95, (tail.Y + tail.Height / 2) * first.ActualHeight), canvas);
		Check(window.HitText(right, true) is ({ Page: 0, Index: 29 }, false), "past the line end selects to that line's end");
		var left = first.TranslatePoint(new Point(first.ActualWidth * 0.01, (tail.Y + tail.Height / 2) * first.ActualHeight), canvas);
		Check(window.HitText(left, true) is ({ Page: 0, Index: 18 }, false), "left of the line start selects from that line's start");
		// 取「a」字框上部（没有笔画的升部区域）的像素：选中前是白纸，选中后带上选区颜色。
		// 整窗截图，免得子元素截图带上它在画布里的偏移。
		byte[] Probe()
		{
			window.UpdateLayout();
			var bitmap = new RenderTargetBitmap((int)window.ActualWidth, (int)window.ActualHeight, 96, 96, PixelFormats.Pbgra32);
			bitmap.Render(window);
			var box = text.Box(7);
			var at = first.TranslatePoint(new Point((box.X + box.Width / 2) * first.ActualWidth, (box.Y + 0.1 * box.Height) * first.ActualHeight), window);
			var pixel = new byte[4];
			bitmap.CopyPixels(new Int32Rect((int)at.X, (int)at.Y, 1, 1), pixel, 4, 0);
			return pixel;
		}
		var paper = Probe();
		window.SelectSheetText(new(0, 7), new(0, 12));
		Check(await window.SheetSelectionTextAsync(CancellationToken.None) == "alpha", "select one word");
		var tinted = Probe();
		Check(paper.Take(3).All(b => b > 245) && tinted.Take(3).Any(b => b < 235),
				$"selection is drawn over the page {Convert.ToHexString(paper)} {Convert.ToHexString(tinted)}");
		window.SelectSheetText(new(0, 13), new(1, 6));
		Check(await window.SheetSelectionTextAsync(CancellationToken.None) == "beta\r\ngamma delta\r\nPage 2", "selection spans pages");
		window.SelectSheetText(new(1, 6), new(0, 13));
		Check(await window.SheetSelectionTextAsync(CancellationToken.None) == "beta\r\ngamma delta\r\nPage 2", "backward selection");
		Check(press(Key.A, ModifierKeys.Control), "ctrl A in PDF");
		string? everything = await window.SheetSelectionTextAsync(CancellationToken.None);
		Check(everything == string.Join("\r\n", Enumerable.Range(1, 3).Select(i => $"Page {i} alpha beta\r\ngamma delta")), "select all pages");
	}
}
