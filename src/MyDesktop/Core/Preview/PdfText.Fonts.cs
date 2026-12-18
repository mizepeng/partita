using System.Text;

namespace MyDesktop.Core;

/// <summary>
/// CMap：codespacerange 决定多字节编码怎么切分，bfchar、bfrange 给出 Unicode（ToUnicode），cidchar、cidrange 给出 CID（编码 CMap）。
/// 连续区间不展开，按起点二分查找，整段恒等映射也只占一条。
/// </summary>
internal sealed class PdfCMap
{
	const int MaxEntries = 400000;
	readonly List<(byte[] Low, byte[] High)> _space = [];
	readonly Dictionary<uint, string> _chars = [];
	readonly List<(uint Low, uint High, string Start)> _ranges = [];
	readonly List<(uint Low, uint High, string[] Each)> _lists = [];
	readonly Dictionary<uint, int> _cids = [];
	readonly List<(uint Low, uint High, int Start)> _cidRanges = [];
	bool _sorted;

	public bool Vertical { get; private set; }

	public string? Uses { get; private set; }

	public bool HasSpace => _space.Count > 0;

	public static PdfCMap Parse(byte[] data)
	{
		var map = new PdfCMap();
		var lexer = new PdfLexer(data, 0, data.Length);
		var operands = new List<object?>();
		int entries = 0;
		while (entries < MaxEntries)
		{
			var token = lexer.ReadToken();
			if (token == PdfLexer.End)
			{
				break;
			}
			if (token is not string keyword)
			{
				operands.Add(lexer.Complete(token, false, 0));
				if (operands.Count > 4096)
				{
					operands.RemoveRange(0, 2048);
				}
				continue;
			}
			switch (keyword)
			{
				case "endcodespacerange":
					for (int i = 0; i + 1 < operands.Count; i += 2)
					{
						if (operands[i] is PdfString low && operands[i + 1] is PdfString high && low.Bytes.Length is > 0 and <= 4 && high.Bytes.Length == low.Bytes.Length)
						{
							map._space.Add((low.Bytes, high.Bytes));
						}
					}
					break;
				case "endbfchar":
					for (int i = 0; i + 1 < operands.Count; i += 2, entries++)
					{
						if (operands[i] is PdfString source && Target(operands[i + 1]) is { } target)
						{
							map._chars[Code(source.Bytes)] = target;
						}
					}
					break;
				case "endbfrange":
					for (int i = 0; i + 2 < operands.Count; i += 3, entries++)
					{
						if (operands[i] is not PdfString low || operands[i + 1] is not PdfString high || Code(high.Bytes) < Code(low.Bytes))
						{
							continue;
						}
						if (operands[i + 2] is PdfArray each)
						{
							map._lists.Add((Code(low.Bytes), Code(high.Bytes), each.Select(Target).Select(t => t ?? "").ToArray()));
						}
						else if (Target(operands[i + 2]) is { Length: > 0 } start)
						{
							map._ranges.Add((Code(low.Bytes), Code(high.Bytes), start));
						}
					}
					break;
				case "endcidchar":
					for (int i = 0; i + 1 < operands.Count; i += 2, entries++)
					{
						if (operands[i] is PdfString source && operands[i + 1] is double cid)
						{
							map._cids[Code(source.Bytes)] = (int)cid;
						}
					}
					break;
				case "endcidrange":
					for (int i = 0; i + 2 < operands.Count; i += 3, entries++)
					{
						if (operands[i] is PdfString low && operands[i + 1] is PdfString high && operands[i + 2] is double cid && Code(high.Bytes) >= Code(low.Bytes))
						{
							map._cidRanges.Add((Code(low.Bytes), Code(high.Bytes), (int)cid));
						}
					}
					break;
				case "usecmap":
					if (operands.Count > 0 && operands[^1] is PdfName used)
					{
						map.Uses = used.Value;
					}
					break;
				case "def":
					if (operands.Count >= 2 && operands[^2] is PdfName { Value: "WMode" } && operands[^1] is double mode)
					{
						map.Vertical = mode == 1;
					}
					break;
			}
			operands.Clear();
		}
		return map;
	}

	static uint Code(byte[] bytes)
	{
		uint code = 0;
		foreach (byte b in bytes.AsSpan(0, Math.Min(4, bytes.Length)))
		{
			code = code << 8 | b;
		}
		return code;
	}

	// 目标是 UTF-16BE 字节串，偶尔是字形名。
	static string? Target(object? value) => value switch
	{
		PdfString text when text.Bytes.Length >= 2 => Encoding.BigEndianUnicode.GetString(text.Bytes, 0, text.Bytes.Length / 2 * 2),
		PdfString text when text.Bytes.Length == 1 => ((char)text.Bytes[0]).ToString(),
		PdfName name => PdfTables.Glyph(name.Value),
		_ => null,
	};

	void Sort()
	{
		if (!_sorted)
		{
			_ranges.Sort((a, b) => a.Low.CompareTo(b.Low));
			_cidRanges.Sort((a, b) => a.Low.CompareTo(b.Low));
			_sorted = true;
		}
	}

	/// <summary>
	/// 按 codespacerange 从 text[start] 起取一个编码的字节数；没有对上的范围时按最短的编码长度跳过。
	/// </summary>
	public int Length(ReadOnlySpan<byte> text)
	{
		int shortest = 4;
		foreach (var (low, high) in _space)
		{
			shortest = Math.Min(shortest, low.Length);
		}
		for (int length = 1; length <= 4 && length <= text.Length; length++)
		{
			foreach (var (low, high) in _space)
			{
				if (low.Length != length)
				{
					continue;
				}
				bool inside = true;
				for (int i = 0; i < length && inside; i++)
				{
					inside = text[i] >= low[i] && text[i] <= high[i];
				}
				if (inside)
				{
					return length;
				}
			}
		}
		return Math.Min(shortest, text.Length);
	}

	public string? Text(uint code)
	{
		if (_chars.TryGetValue(code, out var text))
		{
			return text;
		}
		Sort();
		int at = Find(_ranges, code);
		if (at >= 0)
		{
			var (low, _, start) = _ranges[at];
			// 区间按最后一个 UTF-16 码元递增。
			return start[..^1] + (char)(start[^1] + (code - low));
		}
		foreach (var (low, high, each) in _lists)
		{
			if (code >= low && code <= high && code - low < each.Length)
			{
				return each[code - low];
			}
		}
		return null;
	}

	public int? Cid(uint code)
	{
		if (_cids.TryGetValue(code, out int cid))
		{
			return cid;
		}
		Sort();
		int low = 0, high = _cidRanges.Count - 1;
		while (low <= high)
		{
			int middle = (low + high) / 2;
			var range = _cidRanges[middle];
			if (code < range.Low)
			{
				high = middle - 1;
			}
			else if (code > range.High)
			{
				low = middle + 1;
			}
			else
			{
				return range.Start + (int)(code - range.Low);
			}
		}
		return null;
	}

	static int Find(List<(uint Low, uint High, string Start)> ranges, uint code)
	{
		int low = 0, high = ranges.Count - 1;
		while (low <= high)
		{
			int middle = (low + high) / 2;
			if (code < ranges[middle].Low)
			{
				high = middle - 1;
			}
			else if (code > ranges[middle].High)
			{
				low = middle + 1;
			}
			else
			{
				return middle;
			}
		}
		return -1;
	}
}

/// <summary>
/// 抽取文字所需的字体信息：编码怎么切分、每个编码对应的 Unicode 和前进宽度，以及字形的上下伸展。
/// 宽度和伸展都以字号为单位（Type3 已按 FontMatrix 换算）。
/// </summary>
internal sealed class PdfFont
{
	readonly string?[] _simple = new string?[256];
	readonly double[] _widths = new double[256];
	readonly bool[] _hasWidth = new bool[256];
	readonly Dictionary<int, double> _cidWidths = [];
	PdfCMap? _toUnicode;
	PdfCMap? _encoding;
	Encoding? _legacy;
	bool _unicodeCodes;
	bool _identity;
	double _defaultWidth = 1;
	double _verticalAdvance = -1;
	string? _baseFont;

	public bool Composite { get; private set; }

	public bool Vertical { get; private set; }

	public double Ascent { get; private set; } = 0.8;

	public double Descent { get; private set; } = -0.2;

	public double VerticalAdvance => _verticalAdvance;

	public static PdfFont Load(PdfFile file, PdfDict dict)
	{
		var font = new PdfFont();
		string? subtype = file.Name(dict.Get("Subtype"));
		font._baseFont = file.Name(dict.Get("BaseFont"));
		if (file.Resolve(dict.Get("ToUnicode")) is PdfStream unicode)
		{
			font._toUnicode = PdfCMap.Parse(file.Decode(unicode));
		}
		if (subtype == "Type0")
		{
			font.Composite = true;
			font.LoadComposite(file, dict);
		}
		else
		{
			font.LoadSimple(file, dict, subtype);
		}
		return font;
	}

	void LoadSimple(PdfFile file, PdfDict dict, string? subtype)
	{
		var descriptor = file.Dict(dict.Get("FontDescriptor"));
		double scale = 0.001;
		if (subtype == "Type3" && file.Array(dict.Get("FontMatrix")) is { Count: 6 } matrix)
		{
			scale = Math.Abs(file.Number(matrix[0]) ?? 0.001);
			if (file.Array(dict.Get("FontBBox")) is { Count: 4 } bbox && file.Number(bbox[1]) is { } bottom && file.Number(bbox[3]) is { } top && top > bottom)
			{
				SetExtent(top * Math.Abs(file.Number(matrix[3]) ?? 0.001), bottom * Math.Abs(file.Number(matrix[3]) ?? 0.001));
			}
		}
		else
		{
			Extent(file, descriptor);
		}
		// 符号字体（字体描述符 Flags 第 3 位）没有编码时用 Symbol 表，否则 Type1 用标准编码、TrueType 用 WinAnsi。
		bool symbolic = ((int)(file.Number(descriptor?.Get("Flags")) ?? 0) & 4) != 0;
		bool symbolFont = _baseFont?.Contains("Symbol", StringComparison.Ordinal) == true;
		var encoding = file.Resolve(dict.Get("Encoding"));
		string? baseName = encoding switch
		{
			PdfName name => name.Value,
			PdfDict map => file.Name(map.Get("BaseEncoding")),
			_ => null,
		};
		if (baseName == null && subtype == "TrueType" && !symbolic)
		{
			baseName = "WinAnsiEncoding";
		}
		var table = PdfTables.Base(baseName, symbolFont || (symbolic && baseName == null && subtype != "TrueType" && subtype != "Type3"));
		if (file.Dict(encoding) is { } dictionary && file.Array(dictionary.Get("Differences")) is { } differences)
		{
			int code = 0;
			foreach (var item in differences)
			{
				switch (file.Resolve(item))
				{
					case double number:
						code = (int)number;
						break;
					case PdfName name when (uint)code < 256:
						table[code++] = PdfTables.Glyph(name.Value);
						break;
				}
			}
		}
		table.CopyTo(_simple, 0);
		int first = (int)(file.Number(dict.Get("FirstChar")) ?? 0);
		double missing = (file.Number(descriptor?.Get("MissingWidth")) ?? 0) * scale;
		var widths = file.Array(dict.Get("Widths"));
		for (int code = 0; code < 256; code++)
		{
			int index = code - first;
			if (widths != null && index >= 0 && index < widths.Count && file.Number(widths[index]) is { } width)
			{
				_widths[code] = width * scale;
				_hasWidth[code] = true;
			}
			else if (missing > 0)
			{
				_widths[code] = missing;
				_hasWidth[code] = true;
			}
		}
	}

	void LoadComposite(PdfFile file, PdfDict dict)
	{
		var descendant = file.Array(dict.Get("DescendantFonts")) is { Count: > 0 } list ? file.Dict(list[0]) : null;
		Extent(file, file.Dict(descendant?.Get("FontDescriptor")));
		_defaultWidth = (file.Number(descendant?.Get("DW")) ?? 1000) / 1000;
		if (file.Array(descendant?.Get("W")) is { } widths)
		{
			for (int i = 0; i + 1 < widths.Count && _cidWidths.Count < 200000;)
			{
				if (file.Number(widths[i]) is not { } first)
				{
					break;
				}
				if (file.Array(widths[i + 1]) is { } each)
				{
					for (int k = 0; k < each.Count; k++)
					{
						if (file.Number(each[k]) is { } width)
						{
							_cidWidths[(int)first + k] = width / 1000;
						}
					}
					i += 2;
				}
				else if (i + 2 < widths.Count && file.Number(widths[i + 1]) is { } last && file.Number(widths[i + 2]) is { } width)
				{
					for (long cid = (long)first; cid <= last && _cidWidths.Count < 200000; cid++)
					{
						_cidWidths[(int)cid] = width / 1000;
					}
					i += 3;
				}
				else
				{
					break;
				}
			}
		}
		if (file.Array(descendant?.Get("DW2")) is { Count: 2 } vertical && file.Number(vertical[1]) is { } advance)
		{
			_verticalAdvance = advance / 1000;
		}
		switch (file.Resolve(dict.Get("Encoding")))
		{
			case PdfName name:
				Predefined(name.Value);
				break;
			case PdfStream stream:
				_encoding = PdfCMap.Parse(file.Decode(stream));
				Vertical = _encoding.Vertical;
				if (_encoding.Uses != null)
				{
					Predefined(_encoding.Uses);
				}
				break;
			default:
				Predefined("Identity-H");
				break;
		}
	}

	// 预定义 CMap 只按名字判断：Identity 两字节，UCS2、UTF16 的编码本身就是 Unicode，GBK、Shift-JIS、Big5、韩文 EUC 借系统代码页解码。
	void Predefined(string name)
	{
		Vertical |= name.EndsWith("-V", StringComparison.Ordinal);
		if (name.StartsWith("Identity", StringComparison.Ordinal))
		{
			_identity = true;
			return;
		}
		if (name.Contains("UCS2", StringComparison.Ordinal) || name.Contains("UTF16", StringComparison.Ordinal))
		{
			_unicodeCodes = true;
			return;
		}
		int page = name switch
		{
			_ when name.StartsWith("GBK2K", StringComparison.Ordinal) => 54936,
			_ when name.StartsWith("GB", StringComparison.Ordinal) => 936,
			_ when name.Contains("RKSJ", StringComparison.Ordinal) => 932,
			_ when name.Contains("B5", StringComparison.Ordinal) || name.StartsWith("ETen", StringComparison.Ordinal) => 950,
			_ when name.StartsWith("KSC", StringComparison.Ordinal) => 949,
			_ => 0,
		};
		if (page != 0)
		{
			_legacy = CodePagesEncodingProvider.Instance.GetEncoding(page);
		}
		else
		{
			_identity = true;
		}
	}

	void Extent(PdfFile file, PdfDict? descriptor)
	{
		if (descriptor == null)
		{
			return;
		}
		double ascent = file.Number(descriptor.Get("Ascent")) ?? 0;
		double descent = file.Number(descriptor.Get("Descent")) ?? 0;
		if (ascent <= 0 && file.Array(descriptor.Get("FontBBox")) is { Count: 4 } bbox)
		{
			ascent = file.Number(bbox[3]) ?? 0;
			descent = file.Number(bbox[1]) ?? 0;
		}
		if (ascent > 0)
		{
			SetExtent(ascent / 1000, descent / 1000);
		}
	}

	// 字体描述符里的上下伸展常有离谱的值，限制在合理范围内，选区高度和整行差不多即可。
	void SetExtent(double ascent, double descent)
	{
		Ascent = Math.Clamp(ascent, 0.5, 1.2);
		Descent = Math.Clamp(descent > 0 ? -descent : descent, -0.5, 0);
	}

	/// <summary>
	/// 把一段字符串切成编码，返回编码值、起始位置和字节数。
	/// </summary>
	public IEnumerable<(uint Code, int Start, int Length)> Split(byte[] text)
	{
		for (int i = 0; i < text.Length;)
		{
			int length = 1;
			if (Composite)
			{
				var rest = text.AsSpan(i);
				// 内嵌编码 CMap 的 codespacerange 最可靠；Identity 固定两字节，不信 ToUnicode 里写错的单字节范围。
				if (_encoding is { HasSpace: true })
				{
					length = _encoding.Length(rest);
				}
				else if (_identity)
				{
					length = 2;
				}
				else if (_unicodeCodes)
				{
					length = rest.Length >= 4 && rest[0] is >= 0xD8 and <= 0xDB ? 4 : 2;
				}
				else if (_legacy != null)
				{
					length = LegacyLength(rest);
				}
				else if (_toUnicode is { HasSpace: true })
				{
					length = _toUnicode.Length(rest);
				}
				else
				{
					length = 2;
				}
				length = Math.Clamp(length, 1, Math.Min(4, rest.Length));
			}
			uint code = 0;
			for (int k = 0; k < length; k++)
			{
				code = code << 8 | text[i + k];
			}
			yield return (code, i, length);
			i += length;
		}
	}

	int LegacyLength(ReadOnlySpan<byte> rest)
	{
		byte lead = rest[0];
		return _legacy!.CodePage switch
		{
			54936 when lead >= 0x81 && rest.Length >= 4 && rest[1] is >= 0x30 and <= 0x39 => 4,
			932 => lead is >= 0x81 and <= 0x9F or >= 0xE0 and <= 0xFC ? 2 : 1,
			_ => lead >= 0x81 ? 2 : 1,
		};
	}

	public string? Text(uint code, ReadOnlySpan<byte> raw)
	{
		if (_toUnicode?.Text(code) is { } mapped)
		{
			return mapped;
		}
		if (!Composite)
		{
			return code < 256 ? _simple[code] : null;
		}
		if (_unicodeCodes)
		{
			return Encoding.BigEndianUnicode.GetString(raw);
		}
		if (_legacy != null)
		{
			string decoded = _legacy.GetString(raw);
			return decoded.Contains('\uFFFD') ? null : decoded;
		}
		return null;
	}

	/// <summary>
	/// 前进宽度（字号为单位）。复合字体按 CID 查宽度表；预定义的 Unicode 和旧代码页 CMap 拿不到 CID，按半角、全角估算。
	/// </summary>
	public double Width(uint code, string? text)
	{
		if (!Composite)
		{
			return code < 256 && _hasWidth[code] ? _widths[code] : PdfTables.Width(_baseFont, text);
		}
		int? cid = _encoding?.Cid(code) ?? (_identity || _encoding != null ? (int)code : null);
		if (cid is { } known && _cidWidths.TryGetValue(known, out double width))
		{
			return width;
		}
		if (cid == null && text is { Length: > 0 } && (text[0] < 0x2E80 || text[0] is >= '\uFF61' and <= '\uFFDC'))
		{
			return 0.5;
		}
		return _defaultWidth;
	}
}
