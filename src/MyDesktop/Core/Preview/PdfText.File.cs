using System.IO.Compression;

namespace MyDesktop.Core;

/// <summary>
/// 页面在默认用户空间里的可见区域（裁剪框与媒体框的交集）和顺时针旋转角度。
/// </summary>
internal sealed record PdfPage(PdfDict Dict, PdfDict? Resources, double[] Box, int Rotate);

/// <summary>
/// 只读的 PDF 文件结构：交叉引用表、对象流、加密和页面树。
/// 交叉引用损坏时退回逐字节扫描「编号 代数 obj」重建；所有对象按编号缓存，流数据用到时才解压。
/// </summary>
internal sealed class PdfFile
{
	const int MaxPages = 100000;
	// 单个流解压后的上限。整份请求还有总量预算，防止压缩炸弹撑满工作进程。
	const int MaxStream = 64 * 1024 * 1024;
	readonly byte[] _data;
	readonly Dictionary<int, (byte Type, long Value, int Index)> _xref = [];
	readonly Dictionary<int, object?> _objects = [];
	readonly Dictionary<int, (byte[] Data, int[] Numbers, int[] Offsets)?> _objectStreams = [];
	readonly HashSet<int> _loading = [];
	Dictionary<int, int>? _scanned;
	PdfDict _trailer = new();
	PdfCrypt? _crypt;
	List<PdfPage>? _pages;
	long _budget;

	public PdfFile(byte[] data)
	{
		_data = data;
		// 交叉引用流也要解压，预算得在读交叉引用之前给。
		ResetBudget();
		try
		{
			ReadXref();
		}
		catch (Exception e) when (e is InvalidDataException or IndexOutOfRangeException or ArgumentException or OverflowException)
		{
		}
		ResetBudget();
		// 加密字典要在读其他对象之前处理：对象流整体加密，先读到的对象会是乱码。
		SetUpCrypt();
		if (Dict(_trailer.Get("Root")) == null)
		{
			Rebuild();
			SetUpCrypt();
		}
	}

	void SetUpCrypt()
	{
		if (_crypt == null && !Locked && Dict(_trailer.Get("Encrypt")) is { } encrypt)
		{
			_crypt = PdfCrypt.Create(encrypt, Array(_trailer.Get("ID")), this);
			Locked = _crypt == null;
			_objects.Clear();
			_objectStreams.Clear();
		}
	}

	public IReadOnlyList<PdfPage> Pages => _pages ??= CollectPages();

	// 需要密码或加密方式不认识：结构能读，内容解不开，不提供文字。
	public bool Locked { get; private set; }

	public Dictionary<PdfDict, PdfFont> Fonts { get; } = new(ReferenceEqualityComparer.Instance);

	// 每次请求重新给一份解压预算。缓存的文件跨请求复用，预算不能跟着累计。
	public void ResetBudget() => _budget = 192L * 1024 * 1024;

	public object? Resolve(object? value)
	{
		for (int hops = 0; value is PdfRef reference; hops++)
		{
			if (hops == 32)
			{
				return null;
			}
			value = Load(reference.Number);
		}
		return value;
	}

	public PdfDict? Dict(object? value) => Resolve(value) switch
	{
		PdfDict dict => dict,
		PdfStream stream => stream.Dict,
		_ => null,
	};

	public PdfArray? Array(object? value) => Resolve(value) as PdfArray;

	public double? Number(object? value) => Resolve(value) is double number && double.IsFinite(number) ? number : null;

	public string? Name(object? value) => (Resolve(value) as PdfName)?.Value;

	// 加密文件里对象内的字符串按所属对象解密。对象流里的对象随流一起解密过，不用再解。
	object? Load(int number)
	{
		if (_objects.TryGetValue(number, out var cached))
		{
			return cached;
		}
		if (!_loading.Add(number))
		{
			return null;
		}
		try
		{
			object? value = null;
			bool known = _xref.TryGetValue(number, out var entry);
			if (known && entry.Type != 0)
			{
				value = entry.Type == 1 ? Direct(number, entry.Value) : Packed(number, (int)entry.Value, entry.Index);
			}
			// 偏移写错或缺项时按扫描结果再找一次。已声明空闲的对象和对象流里的对象不扫描。
			if (value == null && (!known || entry.Type == 1) && Scanned().TryGetValue(number, out int offset) && (!known || entry.Value != offset))
			{
				value = Direct(number, offset);
			}
			_objects[number] = value;
			return value;
		}
		finally
		{
			_loading.Remove(number);
		}
	}

	object? Direct(int number, long offset)
	{
		if (ReadIndirect(offset) is not { } found || found.Number != number)
		{
			return null;
		}
		if (_crypt != null && found.Value is not PdfStream)
		{
			_crypt.DecryptStrings(found.Value, new PdfRef(number, found.Generation), 0);
		}
		else if (_crypt != null && found.Value is PdfStream stream)
		{
			_crypt.DecryptStrings(stream.Dict, new PdfRef(number, found.Generation), 0);
		}
		return found.Value;
	}

	object? Packed(int number, int container, int index)
	{
		if (!_objectStreams.TryGetValue(container, out var packed))
		{
			packed = null;
			if (Resolve(new PdfRef(container, 0)) is PdfStream stream && Name(stream.Dict.Get("Type")) == "ObjStm")
			{
				var data = Decode(stream);
				int count = (int)Math.Clamp(Number(stream.Dict.Get("N")) ?? 0, 0, 1000000);
				int first = (int)Math.Max(0, Number(stream.Dict.Get("First")) ?? 0);
				var lexer = new PdfLexer(data, 0, Math.Min(first, data.Length));
				var numbers = new List<int>();
				var offsets = new List<int>();
				for (int i = 0; i < count && lexer.ReadToken() is double objectNumber && lexer.ReadToken() is double objectOffset; i++)
				{
					numbers.Add((int)objectNumber);
					offsets.Add(first + (int)objectOffset);
				}
				packed = (data, numbers.ToArray(), offsets.ToArray());
			}
			_objectStreams[container] = packed;
		}
		if (packed is not { } found)
		{
			return null;
		}
		// 索引对不上时按编号找，有的生成器写的索引不可靠。
		int slot = (uint)index < found.Numbers.Length && found.Numbers[index] == number ? index : System.Array.IndexOf(found.Numbers, number);
		if (slot < 0 || (uint)found.Offsets[slot] >= found.Data.Length)
		{
			return null;
		}
		return new PdfLexer(found.Data, found.Offsets[slot], found.Data.Length).ReadObject();
	}

	(int Number, int Generation, object? Value)? ReadIndirect(long offset)
	{
		if (offset < 0 || offset >= _data.Length)
		{
			return null;
		}
		var lexer = new PdfLexer(_data, (int)offset, _data.Length);
		if (lexer.ReadToken() is not double number || lexer.ReadToken() is not double generation || lexer.ReadToken() is not "obj")
		{
			return null;
		}
		var value = lexer.ReadObject();
		if (value is PdfDict dict)
		{
			int save = lexer.Position;
			if (lexer.ReadToken() is "stream")
			{
				int start = lexer.Position;
				if (start < _data.Length && _data[start] == '\r')
				{
					start++;
				}
				if (start < _data.Length && _data[start] == '\n')
				{
					start++;
				}
				var owner = new PdfRef((int)number, (int)generation);
				value = new PdfStream(dict, _data, start, StreamLength(dict, start)) { Owner = owner };
			}
			else
			{
				lexer.Position = save;
			}
		}
		return ((int)number, (int)generation, value);
	}

	// 先信声明的长度，后面紧跟 endstream 才算数；否则往后找 endstream。
	int StreamLength(PdfDict dict, int start)
	{
		var declared = dict.Get("Length");
		double? length = declared is PdfRef reference && _loading.Contains(reference.Number) ? null : Number(declared);
		if (length is >= 0 and var value && start + value <= _data.Length)
		{
			int end = start + (int)value;
			int probe = end;
			while (probe < _data.Length && PdfLexer.IsWhite(_data[probe]) && probe - end < 4)
			{
				probe++;
			}
			if (_data.AsSpan(probe).StartsWith("endstream"u8))
			{
				return (int)value;
			}
		}
		int found = _data.AsSpan(start).IndexOf("endstream"u8);
		if (found < 0)
		{
			return _data.Length - start;
		}
		if (found > 0 && _data[start + found - 1] == '\n')
		{
			found--;
		}
		if (found > 0 && _data[start + found - 1] == '\r')
		{
			found--;
		}
		return found;
	}

	void ReadXref()
	{
		int tail = Math.Max(0, _data.Length - 4096);
		int mark = _data.AsSpan(tail).LastIndexOf("startxref"u8);
		if (mark < 0)
		{
			return;
		}
		var lexer = new PdfLexer(_data, tail + mark + 9, _data.Length);
		long offset = lexer.ReadToken() is double value ? (long)value : -1;
		var visited = new HashSet<long>();
		while (offset >= 0 && offset < _data.Length && visited.Add(offset) && visited.Count < 512)
		{
			var section = new PdfLexer(_data, (int)offset, _data.Length);
			section.SkipWhite();
			PdfDict? trailer = _data.AsSpan(section.Position).StartsWith("xref"u8) ? ReadTable(section) : ReadXrefStream(offset);
			if (trailer == null)
			{
				break;
			}
			foreach (var (key, item) in trailer)
			{
				_trailer.TryAdd(key, item);
			}
			// 混合文件：传统表之外另有交叉引用流，补上压缩对象。
			if (trailer.Get("XRefStm") is double hybrid)
			{
				ReadXrefStream((long)hybrid);
			}
			offset = trailer.Get("Prev") is double previous ? (long)previous : -1;
		}
	}

	PdfDict? ReadTable(PdfLexer lexer)
	{
		lexer.Position += 4;
		while (true)
		{
			var token = lexer.ReadToken();
			if (token is "trailer")
			{
				return lexer.ReadObject() as PdfDict;
			}
			if (token is not double first || lexer.ReadToken() is not double count || count < 0 || count > 10000000)
			{
				return null;
			}
			for (int i = 0; i < count; i++)
			{
				if (lexer.ReadToken() is not double offset || lexer.ReadToken() is not double generation || lexer.ReadToken() is not string kind)
				{
					return null;
				}
				int number = (int)first + i;
				if (kind == "n" && offset > 0)
				{
					_xref.TryAdd(number, (1, (long)offset, (int)generation));
				}
				else if (kind == "f")
				{
					_xref.TryAdd(number, (0, 0, 0));
				}
			}
		}
	}

	PdfDict? ReadXrefStream(long offset)
	{
		if (ReadIndirect(offset) is not { Value: PdfStream stream } || stream.Dict.Get("Type") is not PdfName { Value: "XRef" })
		{
			return null;
		}
		var widths = stream.Dict.Get("W") as PdfArray;
		if (widths is not { Count: 3 } || widths.Any(w => w is not double value || value is < 0 or > 8))
		{
			return null;
		}
		int[] w = widths.Select(value => (int)(double)value!).ToArray();
		int size = (int)Math.Clamp(stream.Dict.Get("Size") as double? ?? 0, 0, 10000000);
		var index = stream.Dict.Get("Index") as PdfArray ?? [0.0, (double)size];
		var data = Decode(stream);
		int row = w[0] + w[1] + w[2];
		int position = 0;
		for (int pair = 0; pair + 1 < index.Count && row > 0; pair += 2)
		{
			if (index[pair] is not double first || index[pair + 1] is not double count)
			{
				break;
			}
			for (int i = 0; i < count && position + row <= data.Length; i++, position += row)
			{
				long type = w[0] == 0 ? 1 : Field(data, position, w[0]);
				long field2 = Field(data, position + w[0], w[1]);
				long field3 = Field(data, position + w[0] + w[1], w[2]);
				int number = (int)first + i;
				if (type == 1)
				{
					_xref.TryAdd(number, (1, field2, (int)field3));
				}
				else if (type == 2)
				{
					_xref.TryAdd(number, (2, field2, (int)field3));
				}
				else if (type == 0)
				{
					_xref.TryAdd(number, (0, 0, 0));
				}
			}
		}
		return stream.Dict;
	}

	static long Field(byte[] data, int start, int width)
	{
		long value = 0;
		for (int i = 0; i < width; i++)
		{
			value = value << 8 | data[start + i];
		}
		return value;
	}

	// 交叉引用失效时扫描全文件：后出现的同号对象覆盖先出现的，和增量更新的语义一致。
	Dictionary<int, int> Scanned()
	{
		if (_scanned != null)
		{
			return _scanned;
		}
		_scanned = [];
		var span = _data.AsSpan();
		for (int at = 0; at < span.Length;)
		{
			int found = span[at..].IndexOf("obj"u8);
			if (found < 0)
			{
				break;
			}
			int mark = at + found;
			at = mark + 3;
			if (at < span.Length && !PdfLexer.IsWhite(span[at]) && !PdfLexer.IsDelimiter(span[at]))
			{
				continue;
			}
			int i = mark - 1;
			int gap = i;
			while (i >= 0 && PdfLexer.IsWhite(span[i]))
			{
				i--;
			}
			if (i == gap)
			{
				continue;
			}
			int genEnd = i;
			while (i >= 0 && span[i] is >= (byte)'0' and <= (byte)'9')
			{
				i--;
			}
			if (i == genEnd)
			{
				continue;
			}
			int space = i;
			while (i >= 0 && PdfLexer.IsWhite(span[i]))
			{
				i--;
			}
			if (i == space)
			{
				continue;
			}
			int numberEnd = i;
			while (i >= 0 && span[i] is >= (byte)'0' and <= (byte)'9')
			{
				i--;
			}
			if (i == numberEnd || numberEnd - i > 9 || (i >= 0 && !PdfLexer.IsWhite(span[i]) && !PdfLexer.IsDelimiter(span[i])))
			{
				continue;
			}
			int number = 0;
			for (int digit = i + 1; digit <= numberEnd; digit++)
			{
				number = number * 10 + (span[digit] - '0');
			}
			_scanned[number] = i + 1;
		}
		return _scanned;
	}

	void Rebuild()
	{
		var scanned = Scanned();
		// 末尾的 trailer 优先；没有就找交叉引用流或目录对象。
		int trailer = _data.AsSpan().LastIndexOf("trailer"u8);
		if (trailer >= 0 && new PdfLexer(_data, trailer + 7, _data.Length).ReadObject() is PdfDict dict)
		{
			foreach (var (key, value) in dict)
			{
				_trailer.TryAdd(key, value);
			}
		}
		foreach (var (number, offset) in scanned)
		{
			if (!_xref.TryGetValue(number, out var entry) || entry.Type != 1 || ReadIndirect(entry.Value) is not { } found || found.Number != number)
			{
				_xref[number] = (1, offset, 0);
				_objects.Remove(number);
			}
		}
		if (Dict(_trailer.Get("Root")) != null)
		{
			return;
		}
		foreach (var number in scanned.Keys.Order())
		{
			var value = Resolve(new PdfRef(number, 0));
			var dict2 = value is PdfStream stream ? stream.Dict : value as PdfDict;
			if (dict2?.Get("Type") is PdfName { Value: "XRef" } && dict2.Get("Root") is PdfRef root && Dict(root) != null)
			{
				_trailer["Root"] = root;
				_trailer.TryAdd("Encrypt", dict2.Get("Encrypt"));
				_trailer.TryAdd("ID", dict2.Get("ID"));
				return;
			}
			if (dict2?.Get("Type") is PdfName { Value: "Catalog" })
			{
				_trailer["Root"] = new PdfRef(number, 0);
				return;
			}
		}
	}

	List<PdfPage> CollectPages()
	{
		var pages = new List<PdfPage>();
		var visited = new HashSet<PdfDict>(ReferenceEqualityComparer.Instance);
		void Walk(PdfDict node, PdfDict? resources, double[]? media, double[]? crop, int rotate, int depth)
		{
			if (depth > 64 || pages.Count >= MaxPages || !visited.Add(node))
			{
				return;
			}
			resources = Dict(node.Get("Resources")) ?? resources;
			media = Box(node.Get("MediaBox")) ?? media;
			crop = Box(node.Get("CropBox")) ?? crop;
			rotate = Number(node.Get("Rotate")) is { } turn ? (int)turn : rotate;
			if (Array(node.Get("Kids")) is { } kids && Name(node.Get("Type")) != "Page")
			{
				foreach (var kid in kids)
				{
					if (Dict(kid) is { } child)
					{
						Walk(child, resources, media, crop, rotate, depth + 1);
					}
				}
				return;
			}
			media ??= [0, 0, 612, 792];
			var box = crop == null ? media : new[] { Math.Max(media[0], crop[0]), Math.Max(media[1], crop[1]), Math.Min(media[2], crop[2]), Math.Min(media[3], crop[3]) };
			if (box[2] - box[0] < 1 || box[3] - box[1] < 1)
			{
				box = media;
			}
			pages.Add(new PdfPage(node, resources, box, ((rotate % 360) + 360) % 360 / 90 * 90));
		}
		if (Dict(Dict(_trailer.Get("Root"))?.Get("Pages")) is { } root)
		{
			Walk(root, null, null, null, 0, 0);
		}
		return pages;
	}

	double[]? Box(object? value)
	{
		if (Array(value) is not { Count: 4 } array)
		{
			return null;
		}
		var numbers = array.Select(Number).ToArray();
		if (numbers.Any(n => n == null))
		{
			return null;
		}
		double x0 = numbers[0]!.Value, y0 = numbers[1]!.Value, x1 = numbers[2]!.Value, y1 = numbers[3]!.Value;
		return [Math.Min(x0, x1), Math.Min(y0, y1), Math.Max(x0, x1), Math.Max(y0, y1)];
	}

	/// <summary>
	/// 解密并按 Filter 依次解码。只实现文字相关的通用过滤器，图像专用的（DCT、JPX、CCITT、JBIG2）遇到就停下。
	/// 数据损坏时保留已经解出的部分。
	/// </summary>
	public byte[] Decode(PdfStream stream)
	{
		var data = stream.Source.AsSpan(stream.Start, Math.Clamp(stream.Length, 0, stream.Source.Length - stream.Start)).ToArray();
		var filters = Resolve(stream.Dict.Get("Filter")) switch
		{
			PdfName name => [name],
			PdfArray array => array.Select(Resolve).ToList(),
			_ => [],
		};
		var parameters = Resolve(stream.Dict.Get("DecodeParms") ?? stream.Dict.Get("DP"));
		if (_crypt != null && stream.Owner is { } owner && Name(stream.Dict.Get("Type")) != "XRef")
		{
			data = _crypt.Decrypt(data, owner, filters.Any(f => f is PdfName { Value: "Crypt" }));
		}
		for (int i = 0; i < filters.Count; i++)
		{
			var options = parameters is PdfArray list ? Dict(i < list.Count ? list[i] : null) : Dict(parameters);
			data = (filters[i] as PdfName)?.Value switch
			{
				"FlateDecode" or "Fl" => Predict(Inflate(data), options),
				"LZWDecode" or "LZW" => Predict(Lzw(data, (int)(Number(options?.Get("EarlyChange")) ?? 1)), options),
				"ASCIIHexDecode" or "AHx" => AsciiHex(data),
				"ASCII85Decode" or "A85" => Ascii85(data),
				"RunLengthDecode" or "RL" => RunLength(data),
				"Crypt" => data,
				_ => [],
			};
			if (data.Length == 0)
			{
				break;
			}
		}
		return data;
	}

	void Spend(long bytes)
	{
		_budget -= bytes;
		if (_budget < 0)
		{
			throw new InvalidDataException();
		}
	}

	byte[] Inflate(byte[] input)
	{
		var output = new MemoryStream();
		void Copy(Stream source)
		{
			var buffer = new byte[65536];
			try
			{
				int read;
				while ((read = source.Read(buffer)) > 0)
				{
					Spend(read);
					output.Write(buffer, 0, read);
					if (output.Length > MaxStream)
					{
						throw new InvalidDataException();
					}
				}
			}
			catch (InvalidDataException) when (_budget >= 0 && output.Length <= MaxStream)
			{
			}
		}
		using (var zlib = new ZLibStream(new MemoryStream(input), CompressionMode.Decompress))
		{
			Copy(zlib);
		}
		// 少数生成器省掉了 zlib 头，按裸 deflate 再试一次。
		if (output.Length == 0 && input.Length > 2)
		{
			using var raw = new DeflateStream(new MemoryStream(input, 2, input.Length - 2), CompressionMode.Decompress);
			Copy(raw);
		}
		return output.ToArray();
	}

	byte[] Predict(byte[] data, PdfDict? options)
	{
		int predictor = (int)(Number(options?.Get("Predictor")) ?? 1);
		if (predictor < 2 || data.Length == 0)
		{
			return data;
		}
		int colors = (int)Math.Clamp(Number(options?.Get("Colors")) ?? 1, 1, 32);
		int bits = (int)Math.Clamp(Number(options?.Get("BitsPerComponent")) ?? 8, 1, 16);
		int columns = (int)Math.Clamp(Number(options?.Get("Columns")) ?? 1, 1, 1 << 20);
		int stride = (colors * bits * columns + 7) / 8;
		int pixel = Math.Max(1, colors * bits / 8);
		if (predictor == 2)
		{
			if (bits == 8)
			{
				for (int row = 0; row + stride <= data.Length; row += stride)
				{
					for (int i = pixel; i < stride; i++)
					{
						data[row + i] += data[row + i - pixel];
					}
				}
			}
			return data;
		}
		var output = new byte[data.Length / (stride + 1) * stride];
		var previous = new byte[stride];
		for (int row = 0, at = 0; at + stride + 1 <= data.Length; row++, at += stride + 1)
		{
			byte type = data[at];
			var line = output.AsSpan(row * stride, stride);
			data.AsSpan(at + 1, stride).CopyTo(line);
			for (int i = 0; i < stride; i++)
			{
				int left = i >= pixel ? line[i - pixel] : 0;
				int up = previous[i];
				int corner = i >= pixel ? previous[i - pixel] : 0;
				line[i] += type switch
				{
					1 => (byte)left,
					2 => (byte)up,
					3 => (byte)((left + up) / 2),
					4 => (byte)Paeth(left, up, corner),
					_ => 0,
				};
			}
			line.CopyTo(previous);
		}
		return output;
	}

	static int Paeth(int a, int b, int c)
	{
		int p = a + b - c;
		int pa = Math.Abs(p - a), pb = Math.Abs(p - b), pc = Math.Abs(p - c);
		return pa <= pb && pa <= pc ? a : pb <= pc ? b : c;
	}

	byte[] Lzw(byte[] input, int early)
	{
		var output = new List<byte>();
		var table = new List<byte[]>(4096);
		void Reset()
		{
			table.Clear();
			for (int i = 0; i < 256; i++)
			{
				table.Add([(byte)i]);
			}
			table.Add([]);
			table.Add([]);
		}
		Reset();
		int width = 9;
		int bitBuffer = 0;
		int bitCount = 0;
		byte[]? previous = null;
		foreach (byte b in input)
		{
			bitBuffer = bitBuffer << 8 | b;
			bitCount += 8;
			while (bitCount >= width)
			{
				int code = bitBuffer >> (bitCount - width) & ((1 << width) - 1);
				bitCount -= width;
				if (code == 256)
				{
					Reset();
					width = 9;
					previous = null;
					continue;
				}
				if (code == 257)
				{
					return output.ToArray();
				}
				byte[] entry;
				if (code < table.Count)
				{
					entry = table[code];
				}
				else if (previous != null && code == table.Count)
				{
					entry = [.. previous, previous[0]];
				}
				else
				{
					return output.ToArray();
				}
				output.AddRange(entry);
				Spend(entry.Length);
				if (output.Count > MaxStream)
				{
					throw new InvalidDataException();
				}
				if (previous != null && table.Count < 4096)
				{
					table.Add([.. previous, entry[0]]);
				}
				previous = entry;
				if (table.Count + early >= 1 << width && width < 12)
				{
					width++;
				}
			}
		}
		return output.ToArray();
	}

	static byte[] AsciiHex(byte[] input)
	{
		var text = new List<byte>(input.Length + 2) { (byte)'<' };
		text.AddRange(input.TakeWhile(b => b != '>'));
		text.Add((byte)'>');
		return new PdfLexer(text.ToArray(), 0, text.Count).ReadToken() is PdfString value ? value.Bytes : [];
	}

	static byte[] Ascii85(byte[] input)
	{
		var output = new List<byte>(input.Length);
		uint tuple = 0;
		int count = 0;
		foreach (byte b in input)
		{
			if (b == '~')
			{
				break;
			}
			if (b == 'z' && count == 0)
			{
				output.AddRange([0, 0, 0, 0]);
				continue;
			}
			if (b is < (byte)'!' or > (byte)'u')
			{
				continue;
			}
			tuple = tuple * 85 + (uint)(b - '!');
			if (++count == 5)
			{
				output.AddRange([(byte)(tuple >> 24), (byte)(tuple >> 16), (byte)(tuple >> 8), (byte)tuple]);
				tuple = 0;
				count = 0;
			}
		}
		if (count > 1)
		{
			for (int i = count; i < 5; i++)
			{
				tuple = tuple * 85 + 84;
			}
			for (int i = 0; i < count - 1; i++)
			{
				output.Add((byte)(tuple >> (24 - 8 * i)));
			}
		}
		return output.ToArray();
	}

	static byte[] RunLength(byte[] input)
	{
		var output = new List<byte>(input.Length * 2);
		for (int i = 0; i < input.Length;)
		{
			int length = input[i++];
			if (length == 128)
			{
				break;
			}
			if (length < 128)
			{
				int count = Math.Min(length + 1, input.Length - i);
				output.AddRange(input.AsSpan(i, count));
				i += count;
			}
			else if (i < input.Length)
			{
				output.AddRange(Enumerable.Repeat(input[i++], 257 - length));
			}
		}
		return output.ToArray();
	}
}
