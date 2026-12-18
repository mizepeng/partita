using System.Text.Json;
using System.Text.Json.Serialization;

namespace MyDesktop.Core;

internal enum PreviewKind
{
	Information, Text, Image, Pdf, Folder, Archive, Document, Spreadsheet, Slides, Audio, Video,
}

internal enum PreviewStatus
{
	Complete, Partial, Unsupported, Unavailable, NotLocal, TooLarge, Invalid, UnknownEncoding, Timeout, WorkerFailed, Protected,
}

/// <summary>
/// Layout 为真时，PDF 结果另附 Page 所在分段（每段 PreviewProtocol.LayoutSpan 页）各页的尺寸，供连续阅读排版。
/// TextPages 大于 0 时不渲染，改为读取 PDF 文字层：为 1 时返回 Page 这一页的文字和每个字的位置，
/// 大于 1 时从 Page 起最多这么多页的纯文字（供复制），工作进程按时间预算可能少给几页。
/// </summary>
internal sealed record PreviewRequest(long Id, string Path, bool ShowHidden, int Edge, int Page = 0, bool Layout = false, int TextPages = 0);
internal sealed record PreviewPicture(int Line, int Y, int Width, int Height);
internal sealed record PreviewEntry(string Name, bool Folder, long? Size);
internal sealed record PreviewResult(PreviewKind Kind, PreviewStatus Status = PreviewStatus.Complete, string? Text = null, string? Encoding = null)
{
	public long Id { get; init; }
	public int Width { get; init; }
	public int Height { get; init; }
	public int SourceWidth { get; init; }
	public int SourceHeight { get; init; }
	public int Pages { get; init; }
	public string[]? SheetNames { get; init; }
	public PreviewPicture[]? Illustrations { get; init; }
	public PreviewEntry[]? Entries { get; init; }
	public long Length { get; init; }
	public long ModifiedUtc { get; init; }
	// 分段内各页的宽、高交替排列，单位 DIP，已计入页面旋转。
	public float[]? PageSizes { get; init; }
	// PDF 文字层：实际返回的页数、字符数，以及是否附带每个字的位置。
	// 数据跟在 Pixels 里：先是 UTF-16 文字，有位置时再跟每字四个 ushort（左、上、右、下，按 65535 归一化）。多页之间用换页符分隔。
	public int TextPages { get; init; }
	public int TextLength { get; init; }
	public bool TextBoxes { get; init; }

	[JsonIgnore]
	public byte[]? Pixels { get; set; }

	public static PreviewResult Info(PreviewStatus status) => new(PreviewKind.Information, status);

	public int Validate(long requestId)
	{
		if (Id != requestId || !Enum.IsDefined(Kind) || !Enum.IsDefined(Status) || Pages < 0 || Length < 0 ||
				SheetNames?.Length > 128 || SheetNames?.Any(n => n == null || n.Length > 64) == true ||
				Text?.Length > PreviewProtocol.MaxText || Encoding?.Length > 64 || Entries?.Length > PreviewProtocol.MaxRows ||
				Entries?.Any(e => e?.Name == null || e.Name.Length > 512 || e.Size < 0) == true)
		{
			throw new InvalidDataException();
		}
		if (Kind is PreviewKind.Pdf or PreviewKind.Slides or PreviewKind.Spreadsheet &&
				(Pages is < 1 or > 100000 || Kind == PreviewKind.Spreadsheet && SheetNames?.Length != Pages))
		{
			throw new InvalidDataException();
		}
		if (PageSizes is { } sizes && (Kind != PreviewKind.Pdf || sizes.Length is 0 or > 2 * PreviewProtocol.LayoutSpan || sizes.Length % 2 != 0 ||
				sizes.Any(s => !float.IsFinite(s) || s is <= 0 or > 1_000_000)))
		{
			throw new InvalidDataException();
		}
		if (TextPages != 0 || TextLength != 0 || TextBoxes)
		{
			if (Kind != PreviewKind.Pdf || TextPages < 1 || TextLength is < 0 or > PreviewProtocol.MaxPdfText || TextBoxes && TextPages != 1
					|| Width != 0 || Height != 0 || PageSizes != null)
			{
				throw new InvalidDataException();
			}
			return TextLength * (TextBoxes ? 10 : 2);
		}
		if (Kind == PreviewKind.Document && Illustrations is { Length: > 0 } images)
		{
			if (images.Length > 10 || images.Any(i => i == null || i.Line < 0 || i.Y < 0 || i.Width < 1 || i.Width > Width || i.Height < 1 || (long)i.Y + i.Height > Height))
			{
				throw new InvalidDataException();
			}
		}
		else if (Kind is not (PreviewKind.Image or PreviewKind.Pdf or PreviewKind.Slides))
		{
			return 0;
		}
		if (Width is < 1 or > PreviewProtocol.MaxEdge || Height is < 1 or > PreviewProtocol.MaxEdge)
		{
			throw new InvalidDataException();
		}
		return checked(Width * Height * 4);
	}
}

internal static class PreviewProtocol
{
	public const int MaxEdge = 2048;
	public const int MaxText = 32000;
	public const int MaxRows = 200;
	// 一次返回的 PDF 文字上限（字符）。单页带位置时远小于这个数，见 PdfText.MaxPageText。
	public const int MaxPdfText = 2_000_000;
	// PDF 连续阅读和页面目录按这么多页分段，极长文档不会一次排版或分配全部页面。
	public const int LayoutSpan = 1000;

	// 仅用扩展名预估窗口布局和选择解码器。文件内容仍由工作进程核验。
	public static PreviewKind KindForExtension(string ext) => ext switch
	{
		".lnk" or ".url" or ".exe" or ".dll" or ".sys" or ".msi" or ".com" or ".scr" or ".pif" or ".iso" => PreviewKind.Information,
		".mp4" or ".m4v" or ".mov" or ".wmv" or ".avi" or ".mkv" or ".webm" => PreviewKind.Video,
		".mp3" or ".wav" or ".wma" or ".m4a" or ".flac" or ".ogg" or ".aac" => PreviewKind.Audio,
		".jpg" or ".jpeg" or ".jpe" or ".png" or ".bmp" or ".gif" or ".tiff" or ".tif" or ".webp" or ".heic" or ".heif" or ".avif" or ".ico" => PreviewKind.Image,
		".pdf" => PreviewKind.Pdf,
		".7z" or ".rar" or ".tar" or ".tgz" or ".gz" or ".bz2" or ".xz" or ".cbr" or ".cb7" or ".zip" or ".jar" or ".apk" or ".cbz" => PreviewKind.Archive,
		".docx" or ".docm" or ".odt" => PreviewKind.Document,
		".xlsx" or ".xlsm" or ".ods" => PreviewKind.Spreadsheet,
		".pptx" or ".pptm" or ".odp" => PreviewKind.Slides,
		_ => PreviewKind.Text,
	};

	const int Magic = 0x31565047;
	const int MaxHeader = 256 * 1024;

	public static async Task SendAsync<T>(Stream stream, T value, CancellationToken token)
	{
		var header = JsonSerializer.SerializeToUtf8Bytes(value);
		if (header.Length > MaxHeader)
		{
			throw new InvalidDataException();
		}
		var prefix = new byte[8];
		BitConverter.TryWriteBytes(prefix.AsSpan(), Magic);
		BitConverter.TryWriteBytes(prefix.AsSpan(4), header.Length);
		await stream.WriteAsync(prefix, token);
		await stream.WriteAsync(header, token);
	}

	public static async Task<T> ReceiveAsync<T>(Stream stream, CancellationToken token) where T : class
	{
		var prefix = new byte[8];
		await stream.ReadExactlyAsync(prefix, token);
		int count = BitConverter.ToInt32(prefix, 4);
		if (BitConverter.ToInt32(prefix) != Magic || count is <= 0 or > MaxHeader)
		{
			throw new InvalidDataException();
		}
		var header = new byte[count];
		await stream.ReadExactlyAsync(header, token);
		return JsonSerializer.Deserialize<T>(header) ?? throw new InvalidDataException();
	}
}
