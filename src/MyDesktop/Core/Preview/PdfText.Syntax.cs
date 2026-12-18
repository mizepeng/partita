using System.Text;

namespace MyDesktop.Core;

/// <summary>
/// PDF 对象模型，只保留抽取文字所需的部分。
/// 数字一律存成 double，名字去掉斜杠后按字节转成字符串，字符串保留原始字节，关键字和内容流操作符是 string。
/// </summary>
internal sealed record PdfName(string Value);

internal sealed class PdfString(byte[] bytes)
{
	public byte[] Bytes { get; set; } = bytes;
}

internal sealed class PdfArray : List<object?>;

internal sealed class PdfDict : Dictionary<string, object?>
{
	public PdfDict() : base(StringComparer.Ordinal)
	{
	}

	public object? Get(string key) => TryGetValue(key, out var value) ? value : null;
}

internal readonly record struct PdfRef(int Number, int Generation);

/// <summary>
/// 流对象只记下原始数据在文件里的位置，用到时再解密、解压。
/// 对象流里的对象不再单独解密，Owner 为空。
/// </summary>
internal sealed class PdfStream(PdfDict dict, byte[] source, int start, int length)
{
	public PdfDict Dict { get; } = dict;
	public byte[] Source { get; } = source;
	public int Start { get; } = start;
	public int Length { get; } = length;
	public PdfRef? Owner { get; init; }
}

/// <summary>
/// 词法分析，同时用于文件结构和内容流。
/// 对损坏的数据尽量宽容：多余的括号和尖括号跳过，嵌套超过 64 层视为无效。
/// </summary>
internal sealed class PdfLexer(byte[] data, int start, int end)
{
	public static readonly object ArrayStart = new();
	public static readonly object ArrayEnd = new();
	public static readonly object DictStart = new();
	public static readonly object DictEnd = new();
	public static readonly object End = new();
	// 内容流里的操作符大多不超过三个字节，按字节组合缓存，避免每个操作符都分配一个新字符串。
	static readonly Dictionary<int, string> Short = [];
	readonly byte[] _data = data;
	readonly int _end = Math.Min(end, data.Length);

	public int Position { get; set; } = start;

	public bool AtEnd => Position >= _end;

	public static bool IsWhite(byte b) => b is 0 or 9 or 10 or 12 or 13 or 32;

	public static bool IsDelimiter(byte b) => b is (byte)'(' or (byte)')' or (byte)'<' or (byte)'>' or (byte)'[' or (byte)']'
			or (byte)'{' or (byte)'}' or (byte)'/' or (byte)'%';

	static bool IsRegular(byte b) => !IsWhite(b) && !IsDelimiter(b);

	public void SkipWhite()
	{
		while (Position < _end)
		{
			byte b = _data[Position];
			if (IsWhite(b))
			{
				Position++;
			}
			else if (b == '%')
			{
				while (Position < _end && _data[Position] is not (10 or 13))
				{
					Position++;
				}
			}
			else
			{
				return;
			}
		}
	}

	public object ReadToken()
	{
		while (true)
		{
			SkipWhite();
			if (Position >= _end)
			{
				return End;
			}
			byte b = _data[Position];
			switch (b)
			{
				case (byte)'[':
					Position++;
					return ArrayStart;
				case (byte)']':
					Position++;
					return ArrayEnd;
				case (byte)'(':
					return ReadLiteral();
				case (byte)'/':
					return ReadName();
				case (byte)'<':
					if (Position + 1 < _end && _data[Position + 1] == '<')
					{
						Position += 2;
						return DictStart;
					}
					return ReadHex();
				case (byte)'>':
					if (Position + 1 < _end && _data[Position + 1] == '>')
					{
						Position += 2;
						return DictEnd;
					}
					Position++;
					continue;
				case (byte)')' or (byte)'{' or (byte)'}':
					Position++;
					continue;
			}
			int start = Position;
			while (Position < _end && IsRegular(_data[Position]))
			{
				Position++;
			}
			var word = _data.AsSpan(start, Position - start);
			return word[0] is (byte)'+' or (byte)'-' or (byte)'.' or (>= (byte)'0' and <= (byte)'9') ? Number(word) : Keyword(word);
		}
	}

	static double Number(ReadOnlySpan<byte> word)
	{
		bool negative = false;
		int i = 0;
		while (i < word.Length && word[i] is (byte)'+' or (byte)'-')
		{
			negative ^= word[i] == '-';
			i++;
		}
		double value = 0;
		while (i < word.Length && word[i] is >= (byte)'0' and <= (byte)'9')
		{
			value = value * 10 + (word[i] - '0');
			i++;
		}
		if (i < word.Length && word[i] == '.')
		{
			double scale = 0.1;
			for (i++; i < word.Length && word[i] is >= (byte)'0' and <= (byte)'9'; i++)
			{
				value += (word[i] - '0') * scale;
				scale *= 0.1;
			}
		}
		return negative ? -value : value;
	}

	static string Keyword(ReadOnlySpan<byte> word)
	{
		if (word.Length > 3)
		{
			return Encoding.Latin1.GetString(word);
		}
		int key = word.Length;
		for (int i = 0; i < word.Length; i++)
		{
			key |= word[i] << (8 * (i + 1));
		}
		lock (Short)
		{
			if (!Short.TryGetValue(key, out var text))
			{
				Short[key] = text = Encoding.Latin1.GetString(word);
			}
			return text;
		}
	}

	PdfName ReadName()
	{
		Position++;
		var bytes = new List<byte>();
		while (Position < _end && IsRegular(_data[Position]))
		{
			byte b = _data[Position++];
			if (b == '#' && Position + 1 < _end && Hex(_data[Position]) is >= 0 and var high && Hex(_data[Position + 1]) is >= 0 and var low)
			{
				bytes.Add((byte)(high << 4 | low));
				Position += 2;
			}
			else
			{
				bytes.Add(b);
			}
		}
		return new PdfName(Encoding.Latin1.GetString(bytes.ToArray()));
	}

	static int Hex(byte b) => b switch
	{
		>= (byte)'0' and <= (byte)'9' => b - '0',
		>= (byte)'a' and <= (byte)'f' => b - 'a' + 10,
		>= (byte)'A' and <= (byte)'F' => b - 'A' + 10,
		_ => -1,
	};

	PdfString ReadHex()
	{
		Position++;
		var bytes = new List<byte>();
		int high = -1;
		while (Position < _end)
		{
			byte b = _data[Position++];
			if (b == '>')
			{
				break;
			}
			int digit = Hex(b);
			if (digit < 0)
			{
				continue;
			}
			if (high < 0)
			{
				high = digit;
			}
			else
			{
				bytes.Add((byte)(high << 4 | digit));
				high = -1;
			}
		}
		if (high >= 0)
		{
			bytes.Add((byte)(high << 4));
		}
		return new PdfString(bytes.ToArray());
	}

	PdfString ReadLiteral()
	{
		Position++;
		var bytes = new List<byte>();
		int depth = 1;
		while (Position < _end)
		{
			byte b = _data[Position++];
			if (b == '(')
			{
				depth++;
			}
			else if (b == ')' && --depth == 0)
			{
				break;
			}
			else if (b == '\r')
			{
				// 字符串里的原始换行一律当作 LF。
				if (Position < _end && _data[Position] == '\n')
				{
					Position++;
				}
				b = (byte)'\n';
			}
			else if (b == '\\' && Position < _end)
			{
				byte next = _data[Position++];
				switch (next)
				{
					case (byte)'n':
						b = (byte)'\n';
						break;
					case (byte)'r':
						b = (byte)'\r';
						break;
					case (byte)'t':
						b = (byte)'\t';
						break;
					case (byte)'b':
						b = 8;
						break;
					case (byte)'f':
						b = 12;
						break;
					case (byte)'\r':
						if (Position < _end && _data[Position] == '\n')
						{
							Position++;
						}
						continue;
					case (byte)'\n':
						continue;
					case >= (byte)'0' and <= (byte)'7':
						int value = next - '0';
						for (int i = 0; i < 2 && Position < _end && _data[Position] is >= (byte)'0' and <= (byte)'7'; i++)
						{
							value = value * 8 + (_data[Position++] - '0');
						}
						b = (byte)value;
						break;
					default:
						b = next;
						break;
				}
			}
			bytes.Add(b);
		}
		return new PdfString(bytes.ToArray());
	}

	/// <summary>
	/// 读一个完整对象。references 为真时识别「编号 代数 R」间接引用，内容流里没有引用，不用往后多看两个记号。
	/// </summary>
	public object? ReadObject(bool references = true) => Complete(ReadToken(), references, 0);

	public object? Complete(object token, bool references, int depth)
	{
		if (depth > 64)
		{
			throw new InvalidDataException();
		}
		if (token == ArrayStart)
		{
			var array = new PdfArray();
			while (true)
			{
				var next = ReadToken();
				if (next == ArrayEnd || next == End)
				{
					return array;
				}
				if (next != DictEnd)
				{
					array.Add(Complete(next, references, depth + 1));
				}
			}
		}
		if (token == DictStart)
		{
			var dict = new PdfDict();
			while (true)
			{
				var key = ReadToken();
				if (key == DictEnd || key == End)
				{
					return dict;
				}
				if (key is not PdfName name)
				{
					continue;
				}
				var value = ReadToken();
				if (value == DictEnd)
				{
					return dict;
				}
				dict[name.Value] = Complete(value, references, depth + 1);
			}
		}
		if (token is double number && references && number >= 0 && number == Math.Floor(number) && number < int.MaxValue)
		{
			int save = Position;
			if (ReadToken() is double generation && generation >= 0 && generation == Math.Floor(generation) && generation < int.MaxValue && ReadToken() is "R")
			{
				return new PdfRef((int)number, (int)generation);
			}
			Position = save;
			return number;
		}
		return token switch
		{
			"true" => true,
			"false" => false,
			"null" => null,
			_ when token == ArrayEnd || token == DictEnd || token == End => null,
			_ => token,
		};
	}
}
