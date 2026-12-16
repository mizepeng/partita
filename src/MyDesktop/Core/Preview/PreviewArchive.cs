using System.Buffers.Binary;
using System.Diagnostics;
using System.IO.Compression;
using System.Runtime.InteropServices;
using System.Text;
using System.Xml;
using System.Xml.Linq;
using Microsoft.Win32.SafeHandles;

namespace MyDesktop.Core;

internal sealed partial class PreviewArchive(ZipArchive archive)
{
	const int MaxParts = 12000;
	const int MaxListingChars = 28000;
	const int MaxXml = 8 * 1024 * 1024;
	int _remaining = MaxXml;
	bool _partial;
	readonly StringBuilder _text = new();

	public static PreviewResult Read(FileStream stream, string extension, PreviewRequest request)
	{
		// Entries 会先读整个中央目录。分卷和 ZIP64 暂不解读，不解压到磁盘。
		if (!CheckDirectory(stream))
		{
			return PreviewResult.Info(PreviewStatus.TooLarge);
		}
		stream.Position = 0;
		using var zip = new ZipArchive(stream, ZipArchiveMode.Read, true);
		var reader = new PreviewArchive(zip);
		try
		{
			return extension switch
			{
				".docx" or ".docm" => reader.Document(false),
				".pptx" or ".pptm" => reader.Slides(request),
				".xlsx" or ".xlsm" => reader.Spreadsheet(request),
				".odt" => reader.Document(true),
				".ods" => reader.OpenSheets(request),
				".odp" => reader.OpenSlides(request),
				_ => reader.List(),
			};
		}
		catch (LimitException)
		{
			return PreviewResult.Info(PreviewStatus.TooLarge);
		}
	}

	static bool CheckDirectory(Stream file)
	{
		var tail = new byte[(int)Math.Min(file.Length, 65557)];
		file.Seek(-tail.Length, SeekOrigin.End);
		file.ReadExactly(tail);
		for (int i = tail.Length - 22; i >= 0; --i)
		{
			var end = tail.AsSpan(i);
			if (BinaryPrimitives.ReadUInt32LittleEndian(end) != 0x06054b50 ||
					BinaryPrimitives.ReadUInt16LittleEndian(end[20..]) != end.Length - 22)
			{
				continue;
			}
			int count = BinaryPrimitives.ReadUInt16LittleEndian(end[10..]);
			uint size = BinaryPrimitives.ReadUInt32LittleEndian(end[12..]);
			uint offset = BinaryPrimitives.ReadUInt32LittleEndian(end[16..]);
			if (BinaryPrimitives.ReadUInt32LittleEndian(end[4..]) != 0 || count != BinaryPrimitives.ReadUInt16LittleEndian(end[8..])
					|| count > MaxParts || size > 4 * 1024 * 1024 || offset + (long)size != file.Length - end.Length)
			{
				return false;
			}
			// 不信任声明的条数，检查实际目录记录，避免畸形包绕过预算。
			file.Position = offset;
			Span<byte> header = stackalloc byte[46];
			for (int part = 0; part < count; part++)
			{
				file.ReadExactly(header);
				if (BinaryPrimitives.ReadUInt32LittleEndian(header) != 0x02014b50)
				{
					throw new InvalidDataException();
				}
				file.Position += BinaryPrimitives.ReadUInt16LittleEndian(header[28..]) + BinaryPrimitives.ReadUInt16LittleEndian(header[30..])
						+ BinaryPrimitives.ReadUInt16LittleEndian(header[32..]);
			}
			return file.Position == offset + (long)size;
		}
		throw new InvalidDataException();
	}

	[DllImport("kernel32.dll")]
	static extern IntPtr GetStdHandle(int kind);

	[DllImport("kernel32.dll")]
	static extern bool SetStdHandle(int kind, IntPtr handle);

	[DllImport("kernel32.dll")]
	static extern bool DuplicateHandle(IntPtr source, SafeFileHandle file, IntPtr target, out SafeFileHandle copy, uint access, bool inherit, uint options);

	// 路径参数可能在 tar 转换到本地代码页时丢字。7z 和 RAR 又需要可定位的磁盘输入，不能用普通管道。
	// 解码进程一次只处理一个请求。仅在同步创建子进程时提供已校验的只读句柄，不跨 await，不改主程序的标准输入。
	static Process StartTar(ProcessStartInfo start, FileStream file)
	{
		if (!PreviewWorker.IsServing || !file.CanSeek || file.CanWrite)
		{
			throw new InvalidOperationException("只有独立预览解码进程可以向系统归档工具传递只读文件");
		}
		const int input = -10;
		const uint sameAccess = 2;
		var self = new IntPtr(-1);
		file.Position = 0;
		var previous = GetStdHandle(input);
		if (previous == new IntPtr(-1) || !DuplicateHandle(self, file.SafeFileHandle, self, out var copy, 0, true, sameAccess))
		{
			throw new IOException();
		}
		using (copy)
		{
			if (!SetStdHandle(input, copy.DangerousGetHandle()))
			{
				throw new IOException();
			}
			Process? child = null;
			try
			{
				child = Process.Start(start) ?? throw new IOException();
				return child;
			}
			finally
			{
				if (!SetStdHandle(input, previous))
				{
					using (child)
					{
						if (child is { HasExited: false })
						{
							child.Kill();
						}
					}
					throw new IOException("无法恢复解码进程的标准输入");
				}
			}
		}
	}

	public static async Task<PreviewResult> SystemListAsync(FileStream file, string extension)
	{
		long deadline = Environment.TickCount64 + 2000;
		if (PreviewWorker.IsServing && extension is ".tar" or ".tgz" or ".gz" && TryTar(file, extension != ".tar", deadline) is { } listing)
		{
			return listing;
		}
		if (Environment.TickCount64 >= deadline)
		{
			return PreviewResult.Info(PreviewStatus.Timeout);
		}
		string exe = Path.Combine(Environment.SystemDirectory, "tar.exe");
		if (!File.Exists(exe))
		{
			return PreviewResult.Info(PreviewStatus.Unsupported);
		}
		var start = new ProcessStartInfo(exe)
		{
			UseShellExecute = false, CreateNoWindow = true, WorkingDirectory = Environment.SystemDirectory,
			RedirectStandardOutput = true, RedirectStandardError = true,
		};
		start.ArgumentList.Add("-tf");
		start.ArgumentList.Add("-");
		start.Environment.Remove("TAR_OPTIONS");
		using var process = StartTar(start, file);
		using var timeout = new CancellationTokenSource((int)Math.Max(0, deadline - Environment.TickCount64));
		try
		{
			var errors = process.StandardError.BaseStream.CopyToAsync(Stream.Null, timeout.Token);
			var names = new char[MaxListingChars];
			int length = await process.StandardOutput.ReadBlockAsync(names, timeout.Token);
			bool truncated = length == names.Length;
			bool failed = false;
			if (!truncated)
			{
				await process.WaitForExitAsync(timeout.Token);
				await errors;
				failed = process.ExitCode != 0;
			}
			// 系统工具可能跳过无法表示的成员后继续输出。保留所有完整行，包括末尾带换行的最后一项。
			bool partial = failed || truncated;
			if (partial)
			{
				length = names.AsSpan(0, length).LastIndexOf('\n') + 1;
			}
			var entries = new List<PreviewEntry>();
			using var lines = new StringReader(new string(names, 0, length));
			while (lines.ReadLine() is { } name)
			{
				if (entries.Count == PreviewProtocol.MaxRows)
				{
					partial = true;
					break;
				}
				if (name.Length is 0 or > 512)
				{
					partial = true;
					continue;
				}
				entries.Add(new(name, name.EndsWith('/'), null));
			}
			if (failed && entries.Count == 0)
			{
				return PreviewResult.Info(PreviewStatus.Invalid);
			}
			return new PreviewResult(PreviewKind.Archive, partial ? PreviewStatus.Partial : PreviewStatus.Complete) { Entries = entries.ToArray() };
		}
		catch (OperationCanceledException)
		{
			return PreviewResult.Info(PreviewStatus.Timeout);
		}
		finally
		{
			timeout.Cancel();
			if (!process.HasExited)
			{
				process.Kill();
				process.WaitForExit(200);
			}
		}
	}

	PreviewResult List()
	{
		var entries = new List<PreviewEntry>();
		int budget = 28500;
		foreach (var entry in archive.Entries)
		{
			var name = entry.FullName;
			if (entries.Count >= PreviewProtocol.MaxRows || (budget -= name.Length) < 0)
			{
				_partial = true;
				break;
			}
			if (name.Length > 512)
			{
				name = name[..510] + "…";
				_partial = true;
			}
			entries.Add(new(name.Replace('\r', ' ').Replace('\n', ' '), entry.Name.Length == 0, entry.Length));
		}
		return new PreviewResult(PreviewKind.Archive, _partial ? PreviewStatus.Partial : PreviewStatus.Complete) { Entries = entries.ToArray() };
	}

	sealed class LimitException : Exception;

	ZipArchiveEntry? Entry(string name) => archive.GetEntry(name);

	XDocument Load(string name)
	{
		var entry = archive.GetEntry(name) ?? throw new InvalidDataException();
		if (entry.Length > _remaining)
		{
			throw new LimitException();
		}
		_remaining -= (int)entry.Length;
		using var stream = entry.Open();
		using var xml = XmlReader.Create(stream, new XmlReaderSettings
		{
			DtdProcessing = DtdProcessing.Prohibit, XmlResolver = null, MaxCharactersInDocument = Math.Max(1, entry.Length),
			IgnoreComments = true, IgnoreProcessingInstructions = true,
		});
		return XDocument.Load(xml);
	}

	static IEnumerable<XElement> Elements(XContainer node, string name) => node.Descendants().Where(e => e.Name.LocalName == name);
	static string Content(XContainer node) => string.Concat(Elements(node, "t").Select(e => e.Value));

	bool Append(string line)
	{
		int left = PreviewProtocol.MaxText - _text.Length;
		if (line.Length >= left)
		{
			if (left > 0)
			{
				_text.Append(line, 0, left);
			}
			_partial = true;
			return false;
		}
		_text.Append(line).Append('\n');
		return true;
	}

	PreviewResult Finish(PreviewKind kind) => PreviewDecoder.Text(kind, _text.ToString(), _partial);

	// 只取同一压缩包内的部件，遵循文档中记录的顺序，绝不打开外部链接。
	IEnumerable<(string Name, string Label)> Parts(string main, string element, string folder)
	{
		string? root = Path.GetDirectoryName(main);
		var links = Elements(Load($"{root}/_rels/{Path.GetFileName(main)}.rels"), "Relationship")
				.Where(e => (string?)e.Attribute("TargetMode") != "External" && e.Attribute("Id") != null)
				.ToDictionary(e => e.Attribute("Id")!.Value, e => (string?)e.Attribute("Target") ?? "");
		foreach (var part in Elements(Load(main), element))
		{
			if ((string?)part.Attribute("state") is "hidden" or "veryHidden")
			{
				_partial = true;
				continue;
			}
			var id = part.Attributes().FirstOrDefault(a => a.Name.LocalName == "id" && a.Name.NamespaceName.Length > 0)?.Value;
			if (id == null || !links.TryGetValue(id, out string? target))
			{
				_partial = true;
				continue;
			}
			var path = target.StartsWith('/') ? target[1..] : $"{root}/{target}";
			if (!path.StartsWith($"{root}/{folder}/", StringComparison.Ordinal) || !path.EndsWith(".xml", StringComparison.Ordinal) || path.Contains(".."))
			{
				_partial = true;
				continue;
			}
			yield return (path, (string?)part.Attribute("name") ?? "");
		}
	}

	PreviewResult Spreadsheet(PreviewRequest request)
	{
		var sheets = Parts("xl/workbook.xml", "sheet", "worksheets").Take(129).ToList();
		if (sheets.Count > 128)
		{
			sheets.RemoveAt(128);
			_partial = true;
		}
		if (request.Page < 0 || request.Page >= sheets.Count)
		{
			return PreviewResult.Info(PreviewStatus.Unavailable);
		}
		var shared = archive.GetEntry("xl/sharedStrings.xml") == null ? [] : Elements(Load("xl/sharedStrings.xml"), "si").Select(Content).ToArray();
		int rows = 0;
		var part = sheets[request.Page];
		PreviewResult Sheet() => Finish(PreviewKind.Spreadsheet) with
		{
			Pages = sheets.Count, SheetNames = sheets.Select(s => s.Label.Length <= 64 ? s.Label : s.Label[..64]).ToArray(),
		};
		foreach (var row in Elements(Load(part.Name), "row"))
		{
			if ((string?)row.Attribute("hidden") is "1" or "true")
			{
				_partial = true;
				continue;
			}
			if (++rows > 300)
			{
				_partial = true;
				return Sheet();
			}
			var line = new StringBuilder();
			int previous = 0;
			foreach (var cell in row.Elements().Where(e => e.Name.LocalName == "c"))
			{
				int column = 0;
				foreach (char c in (string?)cell.Attribute("r") ?? "")
				{
					if (c is < 'A' or > 'Z')
					{
						break;
					}
					column = Math.Min(16384, column * 26 + c - 'A' + 1);
				}
				if (column == 0)
				{
					column = previous + 1;
				}
				if (column > 64 || line.Length >= 4096)
				{
					_partial = true;
					break;
				}
				line.Append('\t', Math.Max(0, column - Math.Max(1, previous)));
				previous = column;
				string value = Elements(cell, "v").FirstOrDefault()?.Value ?? "";
				string? type = (string?)cell.Attribute("t");
				if (type == "s" && int.TryParse(value, out int index) && (uint)index < shared.Length)
				{
					value = shared[index];
				}
				else if (type == "inlineStr")
				{
					value = Content(cell);
				}
				line.Append(value.Replace('\t', ' ').Replace('\r', ' ').Replace('\n', ' '));
			}
			if (!Append(line.ToString()))
			{
				return Sheet();
			}
		}
		return Sheet();
	}
}
