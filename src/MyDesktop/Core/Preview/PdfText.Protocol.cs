using System.Diagnostics;
using System.Runtime.InteropServices;

namespace MyDesktop.Core;

/// <summary>
/// 界面持有的一页文字：字符和每个字在页面上的归一化位置（每字四个 ushort，按 65535 归一化）。
/// </summary>
internal sealed class PdfSheetText(string text, ushort[] boxes)
{
	public string Text { get; } = text;
	public ushort[] Boxes { get; } = boxes;

	public Rect Box(int index) => new(Boxes[4 * index] / 65535.0, Boxes[4 * index + 1] / 65535.0,
			Math.Max(0, Boxes[4 * index + 2] - Boxes[4 * index]) / 65535.0, Math.Max(0, Boxes[4 * index + 3] - Boxes[4 * index + 1]) / 65535.0);

	public static PdfSheetText? From(PreviewResult result)
	{
		if (!result.TextBoxes || result.Pixels is not { } data || data.Length != result.TextLength * 10)
		{
			return result.TextBoxes && result.TextLength == 0 ? new PdfSheetText("", []) : null;
		}
		int chars = result.TextLength * 2;
		string text = System.Text.Encoding.Unicode.GetString(data, 0, chars);
		var boxes = MemoryMarshal.Cast<byte, ushort>(data.AsSpan(chars)).ToArray();
		return new PdfSheetText(text, boxes);
	}

	public readonly record struct Rect(double X, double Y, double Width, double Height);
}

internal sealed partial class PdfText
{
	// 文字请求自己的时间预算，留足余量，不让客户端 4 秒超时把工作进程连同渲染一起重启。
	const int Budget = 1800;
	// 超过这个大小的文件每次请求重新读取，不常驻工作进程，免得和系统渲染器一起撑满内存预算。
	const int CacheLimit = 32 * 1024 * 1024;

	static (string Path, long Length, long Modified, PdfFile File)? _cache;

	/// <summary>
	/// 工作进程里处理文字请求。文件结构按路径、长度和修改时间缓存，连续请求同一份文档的各页时不必反复解析。
	/// </summary>
	public static PreviewResult Respond(FileStream file, PreviewRequest request)
	{
		long deadline = Stopwatch.GetTimestamp() + Stopwatch.Frequency * Budget / 1000;
		long modified = File.GetLastWriteTimeUtc(file.SafeFileHandle).Ticks;
		PdfFile pdf;
		if (_cache is { } cached && cached.Path == request.Path && cached.Length == file.Length && cached.Modified == modified)
		{
			pdf = cached.File;
		}
		else
		{
			_cache = null;
			var data = new byte[file.Length];
			file.Position = 0;
			file.ReadExactly(data);
			pdf = new PdfFile(data);
			if (data.Length <= CacheLimit)
			{
				_cache = (request.Path, data.Length, modified, pdf);
			}
		}
		pdf.ResetBudget();
		int pages = pdf.Pages.Count;
		if (pages < 1 || request.Page >= pages)
		{
			return PreviewResult.Info(PreviewStatus.Invalid);
		}
		if (request.TextPages == 1)
		{
			var page = Read(pdf, request.Page, deadline);
			var payload = new byte[page.Text.Length * 10];
			MemoryMarshal.AsBytes(page.Text.AsSpan()).CopyTo(payload);
			var boxes = MemoryMarshal.Cast<byte, ushort>(payload.AsSpan(page.Text.Length * 2));
			for (int i = 0; i < page.Boxes.Length; i++)
			{
				boxes[i] = (ushort)Math.Round(page.Boxes[i] * 65535);
			}
			return new PreviewResult(PreviewKind.Pdf, page.Complete ? PreviewStatus.Complete : PreviewStatus.Partial)
			{
				Pages = pages, TextPages = 1, TextLength = page.Text.Length, TextBoxes = true, Pixels = payload,
			};
		}
		// 复制用的纯文字：至少给一页，之后到时间或字数上限就停，客户端从下一页接着要。
		var text = new System.Text.StringBuilder();
		int count = 0;
		bool complete = true;
		int last = (int)Math.Min(pages, (long)request.Page + request.TextPages);
		for (int index = request.Page; index < last; index++)
		{
			if (count > 0 && (Stopwatch.GetTimestamp() > deadline || text.Length > PreviewProtocol.MaxPdfText - MaxPageText - 1))
			{
				break;
			}
			var page = Read(pdf, index, deadline);
			// 后面的页没读完就不要了，下次请求把它排在第一页，拿到完整的时间预算。
			if (count > 0 && !page.Complete)
			{
				break;
			}
			if (count > 0)
			{
				text.Append('\f');
			}
			text.Append(page.Text);
			complete &= page.Complete;
			count++;
			if (!page.Complete)
			{
				break;
			}
		}
		var plain = text.ToString();
		return new PreviewResult(PreviewKind.Pdf, complete ? PreviewStatus.Complete : PreviewStatus.Partial)
		{
			Pages = pages, TextPages = count, TextLength = plain.Length, Pixels = MemoryMarshal.AsBytes(plain.AsSpan()).ToArray(),
		};
	}
}
