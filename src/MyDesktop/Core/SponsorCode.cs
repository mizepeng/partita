using System.Security.Cryptography;
using System.Text;

namespace MyDesktop.Core;

/// <summary>
/// 检查一个激活码的结果。
/// </summary>
internal enum SponsorCodeStatus
{
	Valid,
	Empty,
	// 字符不够 112 个
	Incomplete,
	// 读满 112 个后还有码里的字符，比如粘贴了两个码
	TooLong,
	// 码里夹着字母表以外的字母或数字（只可能是 U）
	InvalidCharacters,
	// 验签不通过、密钥未知、格式版本未知
	Invalid,
	// 签名正确，但在拉黑名单里（单个码、批次或整把密钥）
	Revoked,
}

/// <summary>
/// 激活码里带的密钥编号、批次和序号。
/// </summary>
internal readonly record struct SponsorCodeInfo(int KeyId, int Batch, int Serial);

/// <summary>
/// 检查结果；Symbols 是去掉前缀和分隔符后的 112 个字符（大写、已纠正 O/I/L），读不出完整的 112 个时为 null。
/// </summary>
internal sealed record SponsorCodeResult(SponsorCodeStatus Status, string? Symbols, SponsorCodeInfo? Info);

/// <summary>
/// 赞助版激活码：由 Max 本机的 tools/New-SponsorCodes.ps1 用私钥签发，程序内置公钥离线验签，不联网。
/// 二进制共 70 字节（多字节字段为大端序）：格式版本 1、密钥编号 1、批次 2、序号 2，后接 64 字节 ECDSA P-256 + SHA-256 签名（IEEE P1363，r‖s）。
/// 签名内容是 ASCII「Partita/sponsor-code/v1」、一个 LF，再接前 6 个字节。
/// 用 Crockford Base32（不含 I、L、O、U，高位在前）编成正好 112 个字符，显示为 PARTITA- 加每 8 个一组。
/// 字母表、签名前缀和字节布局是激活码的持久格式，生成脚本和已发出的码都依赖它们，定下后不改。
/// 详见 docs/dev/requirements/20261221-爱发电解锁/README.md。
/// </summary>
internal sealed class SponsorCodeVerifier
{
	public const string Prefix = "PARTITA";

	public const int SymbolCount = 112;

	const int ByteCount = 70;
	const int HeaderLength = 6;
	const int GroupLength = 8;
	const byte CurrentFormat = 1;
	const string Alphabet = "0123456789ABCDEFGHJKMNPQRSTVWXYZ";

	static readonly byte[] SignaturePrefix = Encoding.ASCII.GetBytes("Partita/sponsor-code/v1\n");

	static readonly Lazy<SponsorCodeVerifier> DefaultVerifier = new(() =>
			new SponsorCodeVerifier(SponsorKeys.Parse(ReadResource("MyDesktop.sponsor-keys.txt"), "sponsor-keys.txt"),
					SponsorRevocations.Parse(ReadResource("MyDesktop.sponsor-revoked.txt"), "sponsor-revoked.txt")));

	readonly IReadOnlyDictionary<int, byte[]> _keys;
	readonly SponsorRevocations _revocations;

	/// <param name="keys">密钥编号到公钥（SubjectPublicKeyInfo DER）。</param>
	public SponsorCodeVerifier(IReadOnlyDictionary<int, byte[]> keys, SponsorRevocations revocations)
	{
		_keys = keys;
		_revocations = revocations;
	}

	/// <summary>
	/// 程序内置的公钥和拉黑名单（嵌入资源 Assets/sponsor-keys.txt、Assets/sponsor-revoked.txt）。
	/// </summary>
	public static SponsorCodeVerifier Default => DefaultVerifier.Value;

	/// <summary>
	/// 内置公钥的数量；为 0 说明还没填公钥，任何码都验不过。
	/// </summary>
	public int KeyCount => _keys.Count;

	/// <summary>
	/// 检查用户输入或文件里存的码：先容错地读出 112 个字符，再解码、验签、查拉黑名单。
	/// </summary>
	public SponsorCodeResult Check(string input)
	{
		var (status, symbols) = Normalize(input);
		if (status != SponsorCodeStatus.Valid)
		{
			return new SponsorCodeResult(status, null, null);
		}
		var data = Decode(symbols!);
		var info = new SponsorCodeInfo(data[1], data[2] << 8 | data[3], data[4] << 8 | data[5]);
		if (data[0] != CurrentFormat || info.Batch == 0 || info.Serial == 0 || !_keys.TryGetValue(info.KeyId, out var key) || !VerifySignature(key, data))
		{
			return new SponsorCodeResult(SponsorCodeStatus.Invalid, symbols, null);
		}
		var verdict = _revocations.IsRevoked(info) ? SponsorCodeStatus.Revoked : SponsorCodeStatus.Valid;
		return new SponsorCodeResult(verdict, symbols, info);
	}

	static bool VerifySignature(byte[] publicKey, byte[] data)
	{
		using var ecdsa = ECDsa.Create();
		ecdsa.ImportSubjectPublicKeyInfo(publicKey, out _);
		return ecdsa.VerifyData(SignedMessage(data), data.AsSpan(HeaderLength), HashAlgorithmName.SHA256);
	}

	/// <summary>
	/// 从粘贴的文字里读出码的 112 个字符：
	/// NFKC 规范化（全角转半角）、去掉零宽字符、转大写；有 PARTITA 前缀时从前缀后面读，前后可以带说明文字，
	/// 前缀出现多次（例如私信里「以 PARTITA- 开头」的说明）时取第一个能读出完整码的；
	/// 空白、换行、-、_、. 是分隔符；O 当作 0，I、L 当作 1。
	/// </summary>
	public static (SponsorCodeStatus Status, string? Symbols) Normalize(string input)
	{
		var text = RemoveInvisible(input.Normalize(NormalizationForm.FormKC)).ToUpperInvariant();
		if (string.IsNullOrWhiteSpace(text))
		{
			return (SponsorCodeStatus.Empty, null);
		}
		var best = (Status: SponsorCodeStatus.Incomplete, Symbols: (string?)null, Count: -1);
		int start = text.IndexOf(Prefix, StringComparison.Ordinal);
		if (start < 0)
		{
			var bare = Read(text, 0, prefixed: false);
			return (bare.Status, bare.Symbols);
		}
		while (start >= 0)
		{
			int i = start + Prefix.Length;
			while (i < text.Length && (IsSeparator(text[i]) || text[i] == ':'))
			{
				i++;
			}
			var attempt = Read(text, i, prefixed: true);
			if (attempt.Status is SponsorCodeStatus.Valid or SponsorCodeStatus.TooLong)
			{
				return (attempt.Status, attempt.Symbols);
			}
			// 说明文字里的「Partita Supporter…」这类：前缀后面没几个字符就碰到 U，不是码，不报「无法识别的字符」
			if (attempt.Status == SponsorCodeStatus.InvalidCharacters && attempt.Count < GroupLength)
			{
				attempt.Status = SponsorCodeStatus.Incomplete;
			}
			if (attempt.Count > best.Count)
			{
				best = attempt;
			}
			start = text.IndexOf(Prefix, start + Prefix.Length, StringComparison.Ordinal);
		}
		return (best.Status, null);
	}

	/// <summary>
	/// 从 start 起读码的字符。有前缀时，遇到中文、标点等其他字符就当作码结束，读满 112 个后隔着分隔符的内容（例如下一行的英文说明）不再算码；
	/// 没有前缀时整段只能有码的字符和分隔符。
	/// </summary>
	static (SponsorCodeStatus Status, string? Symbols, int Count) Read(string text, int start, bool prefixed)
	{
		var symbols = new StringBuilder(SymbolCount);
		bool separated = false;
		for (int i = start; i < text.Length; i++)
		{
			char c = text[i];
			if (IsSeparator(c))
			{
				separated = true;
				continue;
			}
			char symbol = ToSymbol(c);
			if (symbols.Length == SymbolCount)
			{
				if (prefixed && separated)
				{
					break;
				}
				// 读满之后紧跟着码里的字符：多粘贴或多打了内容
				if (symbol != '\0' || char.IsAsciiLetterOrDigit(c))
				{
					return (SponsorCodeStatus.TooLong, null, symbols.Length);
				}
				if (!prefixed)
				{
					return (SponsorCodeStatus.InvalidCharacters, null, symbols.Length);
				}
				break;
			}
			separated = false;
			if (symbol != '\0')
			{
				symbols.Append(symbol);
			}
			else if (char.IsAsciiLetterOrDigit(c) || !prefixed)
			{
				return (SponsorCodeStatus.InvalidCharacters, null, symbols.Length);
			}
			else
			{
				break;
			}
		}
		return symbols.Length == SymbolCount
				? (SponsorCodeStatus.Valid, symbols.ToString(), symbols.Length)
				: (SponsorCodeStatus.Incomplete, null, symbols.Length);
	}

	static bool IsSeparator(char c) => char.IsWhiteSpace(c) || c is '-' or '_' or '.';

	/// <summary>
	/// 字母表里的字符原样返回，O 当作 0，I、L 当作 1；其他字符返回 '\0'。
	/// </summary>
	static char ToSymbol(char c) => c switch
	{
		'O' => '0',
		'I' or 'L' => '1',
		_ => Alphabet.Contains(c) ? c : '\0',
	};

	static string RemoveInvisible(string text)
	{
		var builder = new StringBuilder(text.Length);
		foreach (char c in text)
		{
			if (c is not ('\u200B' or '\u200C' or '\u200D' or '\u2060' or '\uFEFF'))
			{
				builder.Append(c);
			}
		}
		return builder.ToString();
	}

	/// <summary>
	/// 112 个字符解成 70 字节：每个字符 5 位，高位在前。
	/// </summary>
	internal static byte[] Decode(string symbols)
	{
		var data = new byte[ByteCount];
		int buffer = 0;
		int bits = 0;
		int index = 0;
		foreach (char c in symbols)
		{
			buffer = buffer << 5 | Alphabet.IndexOf(c);
			bits += 5;
			if (bits >= 8)
			{
				bits -= 8;
				data[index++] = (byte)(buffer >> bits);
				buffer &= (1 << bits) - 1;
			}
		}
		return data;
	}

	/// <summary>
	/// 70 字节编成 112 个字符，与生成脚本一致（测试用）。
	/// </summary>
	internal static string Encode(byte[] data)
	{
		var builder = new StringBuilder(SymbolCount);
		int buffer = 0;
		int bits = 0;
		foreach (byte b in data)
		{
			buffer = buffer << 8 | b;
			bits += 8;
			while (bits >= 5)
			{
				bits -= 5;
				builder.Append(Alphabet[buffer >> bits & 31]);
			}
			buffer &= (1 << bits) - 1;
		}
		return builder.ToString();
	}

	/// <summary>
	/// 显示格式：PARTITA- 加每 8 个字符一组，组间用 - 连接。
	/// </summary>
	public static string Format(string symbols)
	{
		var groups = Enumerable.Range(0, symbols.Length / GroupLength).Select(i => symbols.Substring(i * GroupLength, GroupLength));
		return $"{Prefix}-{string.Join('-', groups)}";
	}

	/// <summary>
	/// 签名内容（测试和自检用）：签名前缀加 6 字节头部。
	/// </summary>
	internal static byte[] SignedMessage(ReadOnlySpan<byte> header)
	{
		var message = new byte[SignaturePrefix.Length + HeaderLength];
		SignaturePrefix.CopyTo(message, 0);
		header[..HeaderLength].CopyTo(message.AsSpan(SignaturePrefix.Length));
		return message;
	}

	static string ReadResource(string name)
	{
		using var stream = typeof(SponsorCodeVerifier).Assembly.GetManifestResourceStream(name)
				?? throw new InvalidOperationException($"程序里缺少嵌入资源 {name}");
		using var reader = new StreamReader(stream, Encoding.UTF8);
		return reader.ReadToEnd();
	}
}

/// <summary>
/// 内置公钥表（Assets/sponsor-keys.txt）：每行「编号 SubjectPublicKeyInfo 的 Base64」，# 之后是注释。
/// 由 tools/New-SponsorCodes.ps1 -PublicKeys 打印。只收 P-256 公钥，格式不对的行记日志后跳过。
/// </summary>
internal static class SponsorKeys
{
	public static Dictionary<int, byte[]> Parse(string text, string source)
	{
		var keys = new Dictionary<int, byte[]>();
		foreach (var (number, line) in Lines(text))
		{
			var parts = line.Split((char[]?)null, StringSplitOptions.RemoveEmptyEntries);
			try
			{
				if (parts is not [var id, var key] || !int.TryParse(id, out int keyId) || keyId is < 1 or > 255 || keys.ContainsKey(keyId))
				{
					throw new FormatException("应为「编号 公钥」，编号 1～255 且不重复");
				}
				var spki = Convert.FromBase64String(key);
				using var ecdsa = ECDsa.Create();
				ecdsa.ImportSubjectPublicKeyInfo(spki, out _);
				if (ecdsa.KeySize != 256)
				{
					throw new FormatException($"不是 P-256 公钥（{ecdsa.KeySize} 位）");
				}
				keys[keyId] = spki;
			}
			catch (Exception ex) when (ex is FormatException or CryptographicException)
			{
				Log.Warn($"{source} 第 {number} 行无效，已跳过：{ex.Message}");
			}
		}
		return keys;
	}

	/// <summary>
	/// 去掉注释和空行后的各行，带行号。
	/// </summary>
	internal static IEnumerable<(int Number, string Line)> Lines(string text)
	{
		var lines = text.Split('\n');
		for (int i = 0; i < lines.Length; i++)
		{
			var line = lines[i];
			int comment = line.IndexOf('#');
			if (comment >= 0)
			{
				line = line[..comment];
			}
			line = line.Trim();
			if (line.Length > 0)
			{
				yield return (i + 1, line);
			}
		}
	}
}

/// <summary>
/// 拉黑名单（Assets/sponsor-revoked.txt）：被公开传播的码在下一版里停用。每行一条，# 之后是注释：
/// 「批次/序号」单个码，「批次/起-止」一段序号（含两端），「批次/*」整个批次，「key 编号」整把密钥。
/// 格式不对的行记日志后跳过，不影响其他行。
/// </summary>
internal sealed class SponsorRevocations
{
	readonly HashSet<int> _keys = [];
	readonly HashSet<int> _batches = [];
	readonly List<(int Batch, int From, int To)> _ranges = [];

	public static SponsorRevocations Empty { get; } = new();

	/// <summary>
	/// 解析时跳过的行（行号和原因），测试据此检查仓库里的名单每一行都有效。
	/// </summary>
	public List<string> Errors { get; } = [];

	public int Count => _keys.Count + _batches.Count + _ranges.Count;

	public bool IsRevoked(SponsorCodeInfo info) => _keys.Contains(info.KeyId) || _batches.Contains(info.Batch)
			|| _ranges.Any(r => r.Batch == info.Batch && info.Serial >= r.From && info.Serial <= r.To);

	public static SponsorRevocations Parse(string text, string source)
	{
		var list = new SponsorRevocations();
		foreach (var (number, line) in SponsorKeys.Lines(text))
		{
			if (!list.TryAdd(line))
			{
				list.Errors.Add($"第 {number} 行：{line}");
				Log.Warn($"{source} 第 {number} 行无效，已跳过：{line}");
			}
		}
		return list;
	}

	bool TryAdd(string line)
	{
		var parts = line.Split((char[]?)null, StringSplitOptions.RemoveEmptyEntries);
		if (parts is ["key", var id])
		{
			return int.TryParse(id, out int keyId) && keyId is >= 1 and <= 255 && _keys.Add(keyId);
		}
		if (parts is not [var entry])
		{
			return false;
		}
		int slash = entry.IndexOf('/');
		if (slash <= 0 || !TryNumber(entry[..slash], out int batch))
		{
			return false;
		}
		var serials = entry[(slash + 1)..];
		if (serials == "*")
		{
			return _batches.Add(batch);
		}
		int dash = serials.IndexOf('-');
		var (fromText, toText) = dash < 0 ? (serials, serials) : (serials[..dash], serials[(dash + 1)..]);
		if (!TryNumber(fromText, out int from) || !TryNumber(toText, out int to) || from > to)
		{
			return false;
		}
		_ranges.Add((batch, from, to));
		return true;
	}

	static bool TryNumber(string text, out int value) => int.TryParse(text, out value) && value is >= 1 and <= ushort.MaxValue;
}
