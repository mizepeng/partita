using System.Buffers.Binary;
using System.Diagnostics;
using System.IO.Compression;
using System.Text;
using System.Xml;
using System.Xml.Linq;

namespace MyDesktop.Core;

internal sealed class PreviewArchive(ZipArchive archive)
{
	const int MaxParts = 12000;
	const int MaxXml = 8 * 1024 * 1024;
	int _remaining = MaxXml;
	bool _partial;
	readonly StringBuilder _text = new();

	public static PreviewResult Read(FileStream stream, string extension)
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
				".docx" or ".docm" => reader.Word(),
				".pptx" or ".pptm" => reader.Slides(),
				".xlsx" or ".xlsm" => reader.Spreadsheet(),
				".odt" or ".odp" or ".ods" => reader.OpenDocument(),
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

	// Windows 自带的 tar 通过标准输入读取 RAR 时可能成功返回空目录。只对已检查的本地路径执行列目录操作。
	public static async Task<PreviewResult> SystemListAsync(string path)
	{
		string exe = Path.Combine(Environment.SystemDirectory, "tar.exe");
		if (!File.Exists(exe))
		{
			return PreviewResult.Info(PreviewStatus.Unsupported);
		}
		var start = new ProcessStartInfo(exe)
		{
			UseShellExecute = false, CreateNoWindow = true, WorkingDirectory = Environment.SystemDirectory,
			RedirectStandardInput = true, RedirectStandardOutput = true, RedirectStandardError = true,
		};
		start.ArgumentList.Add("-tf");
		start.ArgumentList.Add(path);
		start.Environment.Remove("TAR_OPTIONS");
		using var process = Process.Start(start) ?? throw new IOException();
		using var timeout = new CancellationTokenSource(TimeSpan.FromSeconds(2));
		try
		{
			process.StandardInput.Close();
			var errors = process.StandardError.BaseStream.CopyToAsync(Stream.Null, timeout.Token);
			var names = new char[28000];
			int length = await process.StandardOutput.ReadBlockAsync(names, timeout.Token);
			bool partial = length == names.Length;
			if (!partial)
			{
				await process.WaitForExitAsync(timeout.Token);
				await errors;
				if (process.ExitCode != 0)
				{
					return PreviewResult.Info(PreviewStatus.Invalid);
				}
			}
			var entries = new List<PreviewEntry>();
			using var lines = new StringReader(new string(names, 0, length));
			while (lines.ReadLine() is { } name)
			{
				if (entries.Count == PreviewProtocol.MaxRows || name.Length > 512 || partial && lines.Peek() < 0)
				{
					partial = true;
					break;
				}
				entries.Add(new(name, name.EndsWith('/'), null));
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

	PreviewResult Word()
	{
		foreach (var paragraph in Elements(Load("word/document.xml"), "p"))
		{
			if (!Append(Content(paragraph)))
			{
				break;
			}
		}
		return Finish(PreviewKind.Document);
	}

	PreviewResult OpenDocument()
	{
		foreach (var paragraph in Load("content.xml").Descendants().Where(e => e.Name.LocalName is "p" or "h"))
		{
			if (!Append(paragraph.Value))
			{
				break;
			}
		}
		return Finish(PreviewKind.Document);
	}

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

	PreviewResult Slides()
	{
		int index = 0;
		foreach (var part in Parts("ppt/presentation.xml", "sldId", "slides"))
		{
			if (++index > 50 || _partial && _text.Length >= PreviewProtocol.MaxText)
			{
				_partial = true;
				break;
			}
			Append($"── {index} ──");
			foreach (var p in Elements(Load(part.Name), "p"))
			{
				if (!Append(Content(p)))
				{
					return Finish(PreviewKind.Slides);
				}
			}
		}
		return Finish(PreviewKind.Slides);
	}

	PreviewResult Spreadsheet()
	{
		var shared = archive.GetEntry("xl/sharedStrings.xml") == null ? [] : Elements(Load("xl/sharedStrings.xml"), "si").Select(Content).ToArray();
		int rows = 0;
		foreach (var part in Parts("xl/workbook.xml", "sheet", "worksheets"))
		{
			Append($"── {part.Label} ──");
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
					return Finish(PreviewKind.Spreadsheet);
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
					line.Append(value);
				}
				if (!Append(line.ToString()))
				{
					return Finish(PreviewKind.Spreadsheet);
				}
			}
		}
		return Finish(PreviewKind.Spreadsheet);
	}
}
