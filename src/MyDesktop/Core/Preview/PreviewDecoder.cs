using System.Diagnostics;
using System.Runtime.InteropServices;
using System.Text;
using Microsoft.Win32.SafeHandles;
using MyDesktop.Native;
using Windows.Data.Pdf;
using Windows.Graphics.Imaging;
using Windows.Storage.Streams;

namespace MyDesktop.Core;

internal static class PreviewDecoder
{
	const FileAttributes UnsafeAttributes = FileAttributes.Offline | FileAttributes.ReparsePoint | FileAttributes.Device
			| (FileAttributes)0x40000 | (FileAttributes)0x400000;
	const int MaxFileSize = 64 * 1024 * 1024;

	[DllImport("kernel32.dll", CharSet = CharSet.Unicode, SetLastError = true)]
	static extern SafeFileHandle CreateFile(string path, uint access, FileShare share, IntPtr security, FileMode disposition, uint flags, IntPtr template);

	public static async Task<PreviewResult> ReadAsync(PreviewRequest request)
	{
		try
		{
			if (!IsLocal(request.Path, out bool folder))
			{
				return PreviewResult.Info(PreviewStatus.NotLocal);
			}
			if (folder)
			{
				return Folder(request);
			}
			// 仅打开普通磁盘文件，不跟随文件链接、不主动召回离线数据。
			const uint openReparsePoint = 0x00200000;
			const uint openNoRecall = 0x00100000;
			using var handle = CreateFile(request.Path, 0x80000000, FileShare.ReadWrite | FileShare.Delete,
					IntPtr.Zero, FileMode.Open, openReparsePoint | openNoRecall, IntPtr.Zero);
			if (handle.IsInvalid)
			{
				return PreviewResult.Info(PreviewStatus.Unavailable);
			}
			if ((File.GetAttributes(handle) & UnsafeAttributes) != 0)
			{
				return PreviewResult.Info(PreviewStatus.NotLocal);
			}
			// WinRT 流关闭时会一并关闭托管流，原句柄仍用于解码后的版本检查。
			using var file = new FileStream(new SafeFileHandle(handle.DangerousGetHandle(), false), FileAccess.Read);
			long length = file.Length;
			long modified = File.GetLastWriteTimeUtc(handle).Ticks;
			var result = await DecodeAsync(file, request);
			if (RandomAccess.GetLength(handle) != length || File.GetLastWriteTimeUtc(handle).Ticks != modified)
			{
				return PreviewResult.Info(PreviewStatus.Unavailable);
			}
			return result with { Length = length, ModifiedUtc = modified };
		}
		catch (Exception ex) when (ex is UnauthorizedAccessException or FileNotFoundException or DirectoryNotFoundException)
		{
			return PreviewResult.Info(PreviewStatus.Unavailable);
		}
		catch (Exception ex) when (ex.HResult == unchecked((int)0x8007052B))
		{
			return PreviewResult.Info(PreviewStatus.Protected);
		}
		catch (Exception)
		{
			return PreviewResult.Info(PreviewStatus.Invalid);
		}
	}

	static bool IsLocal(string path, out bool folder)
	{
		folder = false;
		if (path.Length < 3 || !char.IsAsciiLetter(path[0]) || path[1] != ':' || path[2] != '\\' || path.AsSpan(2).Contains(':')
				|| !string.Equals(path, Path.GetFullPath(path), StringComparison.OrdinalIgnoreCase)
				|| new DriveInfo(path[..3]).DriveType is not (DriveType.Fixed or DriveType.Removable or DriveType.Ram))
		{
			return false;
		}
		for (int start = 3; ; )
		{
			int end = path.IndexOf('\\', start);
			var attributes = File.GetAttributes(end < 0 ? path : path[..end]);
			if ((attributes & UnsafeAttributes) != 0)
			{
				return false;
			}
			if (end < 0)
			{
				folder = (attributes & FileAttributes.Directory) != 0;
				return true;
			}
			start = end + 1;
		}
	}

	static PreviewResult Folder(PreviewRequest request)
	{
		var watch = Stopwatch.StartNew();
		var rows = new List<PreviewEntry>();
		int scanned = 0;
		int budget = 28500;
		bool partial = false;
		foreach (var entry in new DirectoryInfo(request.Path).EnumerateFileSystemInfos())
		{
			if (watch.ElapsedMilliseconds >= 300 || ++scanned > 1000 || rows.Count == PreviewProtocol.MaxRows)
			{
				partial = true;
				break;
			}
			if (!request.ShowHidden && (entry.Attributes & (FileAttributes.Hidden | FileAttributes.System)) != 0)
			{
				continue;
			}
			if ((budget -= entry.Name.Length) < 0)
			{
				partial = true;
				break;
			}
			rows.Add(new(entry.Name, entry is DirectoryInfo, entry is FileInfo f ? f.Length : 0));
		}
		return new PreviewResult(PreviewKind.Folder, partial ? PreviewStatus.Partial : PreviewStatus.Complete)
		{
			Entries = rows.OrderByDescending(e => e.Folder).ThenBy(e => e.Name, StringComparer.CurrentCultureIgnoreCase).ToArray(),
		};
	}

	static async Task<PreviewResult> DecodeAsync(FileStream file, PreviewRequest request)
	{
		string ext = Path.GetExtension(request.Path).ToLowerInvariant();
		var kind = PreviewProtocol.KindForExtension(ext);
		return kind switch
		{
			PreviewKind.Information or PreviewKind.Folder => PreviewResult.Info(PreviewStatus.Unsupported),
			PreviewKind.Video or PreviewKind.Audio => Media(file, ext, kind),
			PreviewKind.Image when ext == ".ico" => Icon(file),
			PreviewKind.Image => file.Length > MaxFileSize ? PreviewResult.Info(PreviewStatus.TooLarge) : await ImageAsync(file, request),
			PreviewKind.Pdf when request.TextPages > 0 => file.Length > MaxFileSize ? PreviewResult.Info(PreviewStatus.TooLarge) : PdfText.Respond(file, request),
			PreviewKind.Pdf => file.Length > MaxFileSize ? PreviewResult.Info(PreviewStatus.TooLarge) : await PdfAsync(file, request),
			PreviewKind.Archive when ext is not (".zip" or ".jar" or ".apk" or ".cbz") => await PreviewArchive.SystemListAsync(file, ext),
			PreviewKind.Archive or PreviewKind.Document or PreviewKind.Spreadsheet or PreviewKind.Slides => PreviewArchive.Read(file, ext, request),
			PreviewKind.Text => PlainText(file, ext),
		};
	}

	static PreviewResult PlainText(FileStream file, string ext)
	{
		bool known = ext is ".txt" or ".csv" or ".tsv" or ".md" or ".markdown" or ".mdown" or ".log" or ".ini" or ".srt" or ".json" or ".xml"
				or ".htm" or ".html" or ".css" or ".svg"
				or ".js" or ".jsx" or ".ts" or ".tsx" or ".vue" or ".cs" or ".c" or ".h" or ".cpp" or ".java" or ".py" or ".rs" or ".go" or ".sh" or ".ps1"
				or ".bat" or ".cmd" or ".sql" or ".conf" or ".toml" or ".yaml" or ".yml" or ".xaml" or ".rb" or ".php" or ".lua" or ".tex" or ".vtt";
		int count = (int)Math.Min(65536, file.Length);
		if (count == 0 && !known && ext.Length > 0)
		{
			return PreviewResult.Info(PreviewStatus.Unsupported);
		}
		var bytes = new byte[count];
		file.ReadExactly(bytes);
		bool partial = file.Length > count;
		Encoding encoding = new UTF8Encoding(false, true);
		int skip = 0;
		if (bytes.AsSpan().StartsWith(Encoding.UTF8.Preamble))
		{
			skip = 3;
		}
		else if (bytes.AsSpan().StartsWith(Encoding.Unicode.Preamble) || bytes.AsSpan().StartsWith(Encoding.BigEndianUnicode.Preamble))
		{
			encoding = new System.Text.UnicodeEncoding(bytes[0] == 0xfe, false, true);
			skip = 2;
		}
		else if (bytes.Contains((byte)0))
		{
			return PreviewResult.Info(PreviewStatus.Unsupported);
		}
		string Decode()
		{
			var buffer = new char[encoding.GetMaxCharCount(count)];
			int length = encoding.GetDecoder().GetChars(bytes, skip, count - skip, buffer, 0, !partial);
			return new string(buffer, 0, length);
		}
		string text;
		try
		{
			text = Decode();
		}
		catch (DecoderFallbackException)
		{
			if (!known || skip != 0)
			{
				return PreviewResult.Info(known ? PreviewStatus.UnknownEncoding : PreviewStatus.Unsupported);
			}
			try
			{
				encoding = CodePagesEncodingProvider.Instance.GetEncoding(54936, EncoderFallback.ExceptionFallback, DecoderFallback.ExceptionFallback)!;
				text = Decode();
			}
			catch (DecoderFallbackException)
			{
				return PreviewResult.Info(PreviewStatus.UnknownEncoding);
			}
		}
		if (text.Any(c => char.IsControl(c) && c is not ('\r' or '\n' or '\t' or '\f')))
		{
			return PreviewResult.Info(PreviewStatus.Unsupported);
		}
		return Text(PreviewKind.Text, text, partial, encoding.WebName);
	}

	public static PreviewResult Text(PreviewKind kind, string source, bool partial, string? encoding = null)
	{
		var output = new StringBuilder();
		using var lines = new StringReader(source);
		while (lines.ReadLine() is { } line)
		{
			int remaining = PreviewProtocol.MaxText - output.Length;
			if (remaining <= 1)
			{
				partial = true;
				break;
			}
			int take = Math.Min(line.Length, Math.Min(4096, remaining - 1));
			if (take > 0 && char.IsHighSurrogate(line[take - 1]))
			{
				take--;
			}
			partial |= take < line.Length;
			output.Append(line, 0, take).Append('\n');
		}
		return new(kind, partial ? PreviewStatus.Partial : PreviewStatus.Complete, output.ToString(), encoding);
	}

	static PreviewResult Media(FileStream file, string ext, PreviewKind kind)
	{
		Span<byte> h = stackalloc byte[16];
		if (file.Read(h) != h.Length)
		{
			return PreviewResult.Info(PreviewStatus.Invalid);
		}
		bool valid = ext switch
		{
			".m4a" or ".mp4" or ".m4v" or ".mov" => h[4..].StartsWith("ftyp"u8),
			".avi" or ".wav" => h.StartsWith("RIFF"u8) && (h[8..].StartsWith("WAVE"u8) || h[8..].StartsWith("AVI "u8)),
			".mp3" or ".aac" => h.StartsWith("ID3"u8) || h[0] == 0xff && (h[1] & 0xe0) == 0xe0,
			".flac" => h.StartsWith("fLaC"u8),
			".ogg" => h.StartsWith("OggS"u8),
			".webm" or ".mkv" => h.StartsWith(new byte[] {0x1a, (byte)0x45, 0xdf, 0xa3 }),
			_ => h.StartsWith(new byte[] {0x30, (byte)0x26, 0xb2, 0x75 }),
		};
		return valid ? new(kind) : PreviewResult.Info(PreviewStatus.Invalid);
	}

	static PreviewResult Icon(FileStream file)
	{
		if (file.Length > 4 * 1024 * 1024)
		{
			return PreviewResult.Info(PreviewStatus.TooLarge);
		}
		var decoder = new System.Windows.Media.Imaging.IconBitmapDecoder(file, System.Windows.Media.Imaging.BitmapCreateOptions.DelayCreation,
				System.Windows.Media.Imaging.BitmapCacheOption.OnDemand);
		var frame = decoder.Frames.Where(f => f.PixelWidth is > 0 and <= 256 && f.PixelHeight is > 0 and <= 256)
				.MaxBy(f => (f.PixelWidth * f.PixelHeight, f.Format.BitsPerPixel));
		if (frame == null)
		{
			return PreviewResult.Info(PreviewStatus.Invalid);
		}
		var image = new System.Windows.Media.Imaging.FormatConvertedBitmap(frame, System.Windows.Media.PixelFormats.Pbgra32, null, 0);
		var pixels = new byte[image.PixelWidth * image.PixelHeight * 4];
		image.CopyPixels(pixels, image.PixelWidth * 4, 0);
		return new PreviewResult(PreviewKind.Image)
		{
			Width = image.PixelWidth, Height = image.PixelHeight, SourceWidth = image.PixelWidth, SourceHeight = image.PixelHeight, Pixels = pixels,
		};
	}

	static async Task<PreviewResult> ImageAsync(FileStream file, PreviewRequest request)
	{
		using var stream = file.AsRandomAccessStream();
		var decoder = await BitmapDecoder.CreateAsync(stream);
		uint width = decoder.OrientedPixelWidth;
		uint height = decoder.OrientedPixelHeight;
		if (width is 0 or > 32768 || height is 0 or > 32768 || (long)width * height > 40000000)
		{
			return PreviewResult.Info(PreviewStatus.TooLarge);
		}
		double scale = Math.Min(1, (double)request.Edge / Math.Max(width, height));
		var transform = new BitmapTransform
		{
			ScaledWidth = Math.Max(1, (uint)Math.Round(decoder.PixelWidth * scale)),
			ScaledHeight = Math.Max(1, (uint)Math.Round(decoder.PixelHeight * scale)),
		};
		var data = await decoder.GetPixelDataAsync(BitmapPixelFormat.Bgra8, BitmapAlphaMode.Premultiplied, transform,
				ExifOrientationMode.RespectExifOrientation, ColorManagementMode.ColorManageToSRgb);
		bool rotated = decoder.PixelWidth != width;
		return new PreviewResult(PreviewKind.Image, decoder.FrameCount > 1 ? PreviewStatus.Partial : PreviewStatus.Complete)
		{
			SourceWidth = (int)width, SourceHeight = (int)height,
			Width = (int)(rotated ? transform.ScaledHeight : transform.ScaledWidth),
			Height = (int)(rotated ? transform.ScaledWidth : transform.ScaledHeight),
			Pixels = data.DetachPixelData(),
		};
	}

	static async Task<PreviewResult> PdfAsync(FileStream file, PreviewRequest request)
	{
		using var input = file.AsRandomAccessStream();
		var pdf = await PdfDocument.LoadFromStreamAsync(input);
		if ((uint)request.Page >= pdf.PageCount)
		{
			return PreviewResult.Info(PreviewStatus.Invalid);
		}
		using var page = pdf.GetPage((uint)request.Page);
		// 系统 PDF 渲染器可能按主屏 DPI 放大目标尺寸，先预留倍率，再按实际输出复核。
		var primary = NativeMethods.MonitorFromPoint(new POINT(0, 0), NativeMethods.MONITOR_DEFAULTTOPRIMARY);
		double dpi = Math.Max(1, NativeMethods.GetMonitorWorkArea(primary).Scale);
		double ratio = request.Edge / dpi / Math.Max(page.Size.Width, page.Size.Height);
		uint width = (uint)Math.Max(1, Math.Round(page.Size.Width * ratio));
		uint height = (uint)Math.Max(1, Math.Round(page.Size.Height * ratio));
		if (width is 0 or > PreviewProtocol.MaxEdge || height is 0 or > PreviewProtocol.MaxEdge)
		{
			return PreviewResult.Info(PreviewStatus.TooLarge);
		}
		using var output = new InMemoryRandomAccessStream();
		await page.RenderToStreamAsync(output, new PdfPageRenderOptions { DestinationWidth = width, DestinationHeight = height });
		output.Seek(0);
		var image = await BitmapDecoder.CreateAsync(output);
		double shrink = Math.Min(1, (double)request.Edge / Math.Max(image.PixelWidth, image.PixelHeight));
		var target = new BitmapTransform
		{
			ScaledWidth = Math.Max(1, (uint)Math.Round(image.PixelWidth * shrink)),
			ScaledHeight = Math.Max(1, (uint)Math.Round(image.PixelHeight * shrink)),
		};
		var data = await image.GetPixelDataAsync(BitmapPixelFormat.Bgra8, BitmapAlphaMode.Premultiplied, target,
				ExifOrientationMode.IgnoreExifOrientation, ColorManagementMode.DoNotColorManage);
		float[]? sizes = null;
		if (request.Layout)
		{
			int start = request.Page / PreviewProtocol.LayoutSpan * PreviewProtocol.LayoutSpan;
			int count = (int)Math.Min(PreviewProtocol.LayoutSpan, pdf.PageCount - start);
			sizes = new float[count * 2];
			for (int i = 0; i < count; i++)
			{
				using var each = pdf.GetPage((uint)(start + i));
				sizes[2 * i] = (float)each.Size.Width;
				sizes[2 * i + 1] = (float)each.Size.Height;
			}
		}
		return new PreviewResult(PreviewKind.Pdf)
		{
			Pages = checked((int)pdf.PageCount), Width = (int)target.ScaledWidth, Height = (int)target.ScaledHeight, Pixels = data.DetachPixelData(), PageSizes = sizes,
		};
	}
}
