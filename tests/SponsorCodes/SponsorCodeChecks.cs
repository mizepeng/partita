using System.Reflection;
using System.Runtime.InteropServices;
using System.Security.Cryptography;
using System.Text;
using System.Text.Json;
using System.Windows;
using System.Windows.Controls;
using System.Windows.Controls.Primitives;
using System.Windows.Input;
using System.Windows.Media;
using System.Windows.Media.Imaging;
using MyDesktop.Core;
using MyDesktop.Models;
using MyDesktop.Services;
using MyDesktop.Views;

namespace MyDesktop.Tests;

/// <summary>
/// 赞助版激活码的离线测试：用 tools/New-SponsorCodes.ps1 在临时目录生成的测试密钥和测试码，
/// 检查验签、容错读码、拉黑名单、激活文件和「关于」页的激活卡片。窗口只建在测试自己的非输入桌面上，不接管桌面。
/// 由 Test-SponsorCodes.ps1 编译运行，参数是临时目录、界面语言（zh/en）和输出目录。
/// </summary>
internal static class SponsorCodeChecks
{
	[DllImport("user32", CharSet = CharSet.Unicode, SetLastError = true)]
	static extern IntPtr CreateDesktop(string name, IntPtr device, IntPtr mode, int flags, uint access, IntPtr security);

	[DllImport("user32", SetLastError = true)]
	static extern bool SetThreadDesktop(IntPtr desktop);

	[DllImport("user32")]
	static extern bool CloseDesktop(IntPtr desktop);

	[DllImport("user32", SetLastError = true)]
	static extern bool SetKeyboardState(byte[] state);

	const string Alphabet = "0123456789ABCDEFGHJKMNPQRSTVWXYZ";

	const string ZhReply = "感谢支持格律！你的激活码在下面单独的私信里，以 PARTITA- 开头，买几份就有几个。\n\n激活方法：\n"
			+ "1. 打开格律，在任务栏右下角的通知区右键格律图标（可能收在「^」里），点「设置…」，再点左侧的「关于」。\n"
			+ "2. 把激活码完整复制、粘贴到「激活赞助版」，点「激活」。\n\n"
			+ "激活不需要联网，也不限电脑台数。重装或换电脑时，用同一个激活码再激活一次即可，请保留激活码那条私信。\n"
			+ "请不要公开分享激活码，公开传播的激活码会在之后的版本中停用。\n需要格律 1.30.0 或更高版本，旧版本请先在「关于」页检查更新。遇到问题可以私信我。";

	const string EnReply = "Thank you for supporting Partita! Your activation code is in a separate message below. It starts with PARTITA-, and you get one code for each copy you buy.\n\n"
			+ "To activate:\n1. Open Partita, right-click its icon in the notification area at the bottom right of the taskbar "
			+ "(it may be hidden under \"^\"), click \"Settings…\", then \"About\" on the left.\n"
			+ "2. Copy the whole code, paste it into \"Activate supporter edition\", and click \"Activate\".\n\n"
			+ "Activation works offline and on as many PCs as you like. Keep the message with your code so you can activate again after reinstalling or on a new PC.\n"
			+ "Please don't share your code publicly. Codes that are shared publicly will be disabled in later versions.\n"
			+ "Requires Partita 1.30.0 or later. If you're on an older version, check for updates on the About page first. If anything goes wrong, send me a message.";

	static int _count;
	static string _output = "";
	static string _language = "";

	[STAThread]
	static int Main(string[] args)
	{
		if (args is not [var work, var language, var output] || !Directory.Exists(work))
		{
			return 2;
		}
		_language = language;
		_output = Directory.CreateDirectory(output).FullName;
		var data = Directory.CreateDirectory(Path.Combine(work, $"data-{language}")).FullName;
		AppPaths.UseDataDir(data);
		Log.Init(data);
		string report = Path.Combine(_output, $"result-{language}.log");
		File.WriteAllText(report, "");
		int result = 1;
		var desktop = CreateDesktop($"SponsorCodes-{Guid.NewGuid():N}", IntPtr.Zero, IntPtr.Zero, 0, 0x01ff, IntPtr.Zero);
		var thread = new Thread(() =>
		{
			try
			{
				if (desktop == IntPtr.Zero || !SetThreadDesktop(desktop))
				{
					throw new System.ComponentModel.Win32Exception(Marshal.GetLastWin32Error());
				}
				L.Init(language == "en" ? UiLanguage.English : UiLanguage.Chinese);
				Run(work, report, code => result = code);
			}
			catch (Exception ex)
			{
				File.AppendAllText(report, ex.ToString());
			}
		});
		thread.SetApartmentState(ApartmentState.STA);
		thread.Start();
		thread.Join();
		CloseDesktop(desktop);
		return result;
	}

	static void Run(string work, string report, Action<int> finish)
	{
		var app = new Application { ShutdownMode = ShutdownMode.OnExplicitShutdown };
		app.Resources.MergedDictionaries.Add(new ResourceDictionary { Source = new Uri("/MyDesktop;component/Themes/FenceStyles.xaml", UriKind.Relative) });
		app.Startup += async (_, _) =>
		{
			try
			{
				var keys = SponsorKeys.Parse(File.ReadAllText(Path.Combine(work, "keys", "public-keys.txt")), "public-keys.txt");
				Check(keys.Count == 2 && keys.ContainsKey(1) && keys.ContainsKey(2), $"test keys {keys.Count}");
				var verifier = new SponsorCodeVerifier(keys, SponsorRevocations.Empty);
				var sales = File.ReadAllLines(Path.Combine(work, "codes", "b0001-k1.txt"));
				var manual = File.ReadAllLines(Path.Combine(work, "codes", "b9000-k2.txt"));
				CodeChecks(report, keys, verifier, sales, manual);
				ToleranceChecks(report, verifier, sales);
				RevocationChecks(report, keys, verifier, sales, manual);
				RepositoryChecks(report, sales);
				LicenseChecks(report, keys, verifier, sales);
				await WindowChecks(report, keys, verifier, sales);
				File.AppendAllText(report, $"PASS {_count}\n");
				finish(0);
			}
			catch (Exception ex)
			{
				File.AppendAllText(report, ex.ToString());
			}
			finally
			{
				app.Shutdown();
			}
		};
		app.Run();
	}

	static void Check(bool ok, string name)
	{
		if (!ok)
		{
			throw new InvalidDataException(name);
		}
		_count++;
	}

	static void Expect(SponsorCodeVerifier verifier, string input, SponsorCodeStatus status, SponsorCodeInfo? info, string name)
	{
		var result = verifier.Check(input);
		Check(result.Status == status && result.Info == info, $"{name}: {result.Status} {result.Info}，应为 {status} {info}");
	}

	/// <summary>
	/// 在进程内签一个码（测试伪造、未知密钥和边界值用）；用同一套编码，签名用的是测试里临时生成的密钥。
	/// </summary>
	static string Sign(ECDsa key, int format, int keyId, int batch, int serial)
	{
		var data = new byte[70];
		data[0] = (byte)format;
		data[1] = (byte)keyId;
		data[2] = (byte)(batch >> 8);
		data[3] = (byte)batch;
		data[4] = (byte)(serial >> 8);
		data[5] = (byte)serial;
		key.SignData(SponsorCodeVerifier.SignedMessage(data), HashAlgorithmName.SHA256).CopyTo(data, 6);
		return SponsorCodeVerifier.Format(SponsorCodeVerifier.Encode(data));
	}

	static string SymbolsOf(string code) => code[(SponsorCodeVerifier.Prefix.Length + 1)..].Replace("-", "");

	static string Replace(string text, int index, char c) => text[..index] + c + text[(index + 1)..];

	static string OtherSymbol(char c) => Alphabet[(Alphabet.IndexOf(c) + 1) % Alphabet.Length].ToString();

	static void CodeChecks(string report, Dictionary<int, byte[]> keys, SponsorCodeVerifier verifier, string[] sales, string[] manual)
	{
		Check(sales.Length == 1000 && manual.Length == 3, $"code files {sales.Length} {manual.Length}");
		Check(sales.Concat(manual).All(c => c.Length == 133 && c.StartsWith("PARTITA-04", StringComparison.Ordinal)), "display length 133 and prefix");
		Check(sales.Concat(manual).Distinct().Count() == 1003, "codes unique");
		int failures = 0;
		for (int i = 0; i < sales.Length; i++)
		{
			var result = verifier.Check(sales[i]);
			if (result.Status != SponsorCodeStatus.Valid || result.Info != new SponsorCodeInfo(1, 1, i + 1) || SponsorCodeVerifier.Format(result.Symbols!) != sales[i]
					|| SponsorCodeVerifier.Encode(SponsorCodeVerifier.Decode(result.Symbols!)) != result.Symbols)
			{
				failures++;
			}
		}
		Check(failures == 0, $"script codes verify in app: {failures} failed");
		for (int i = 0; i < manual.Length; i++)
		{
			Expect(verifier, manual[i], SponsorCodeStatus.Valid, new SponsorCodeInfo(2, 9000, i + 1), "manual batch k2");
		}

		var symbols = SymbolsOf(sales[0]);
		failures = 0;
		for (int i = 0; i < symbols.Length; i++)
		{
			if (verifier.Check(Replace(symbols, i, OtherSymbol(symbols[i])[0])).Status != SponsorCodeStatus.Invalid)
			{
				failures++;
			}
		}
		Check(failures == 0, $"every single-symbol change rejected: {failures} accepted");

		var first = SponsorCodeVerifier.Decode(symbols);
		var second = SponsorCodeVerifier.Decode(SymbolsOf(sales[1]));
		var swapped = first[..6].Concat(second[6..]).ToArray();
		Expect(verifier, SponsorCodeVerifier.Encode(swapped), SponsorCodeStatus.Invalid, null, "signature from another code");
		var otherKey = SponsorCodeVerifier.Decode(SymbolsOf(manual[0]));
		otherKey[1] = 1;
		Expect(verifier, SponsorCodeVerifier.Encode(otherKey), SponsorCodeStatus.Invalid, null, "k2 code relabelled as k1");

		var random = new Random(20261221);
		failures = 0;
		for (int i = 0; i < 300; i++)
		{
			var data = new byte[70];
			random.NextBytes(data);
			data[0] = 1;
			data[1] = (byte)(1 + i % 2);
			if (verifier.Check(SponsorCodeVerifier.Encode(data)).Status != SponsorCodeStatus.Invalid)
			{
				failures++;
			}
		}
		Check(failures == 0, $"random signatures rejected: {failures} accepted");

		using var forger = ECDsa.Create(ECCurve.NamedCurves.nistP256);
		Expect(verifier, Sign(forger, 1, 1, 1, 5), SponsorCodeStatus.Invalid, null, "forged with another key as k1");
		Expect(verifier, Sign(forger, 1, 3, 1, 5), SponsorCodeStatus.Invalid, null, "unknown key 3");
		var withThird = new SponsorCodeVerifier(new Dictionary<int, byte[]>(keys) { [3] = forger.ExportSubjectPublicKeyInfo() }, SponsorRevocations.Empty);
		Expect(withThird, Sign(forger, 1, 3, 1, 5), SponsorCodeStatus.Valid, new SponsorCodeInfo(3, 1, 5), "in-process signer matches format");
		Expect(withThird, Sign(forger, 1, 3, 65535, 65535), SponsorCodeStatus.Valid, new SponsorCodeInfo(3, 65535, 65535), "max batch and serial");
		Expect(withThird, Sign(forger, 1, 3, 256, 256), SponsorCodeStatus.Valid, new SponsorCodeInfo(3, 256, 256), "byte boundary");
		Expect(withThird, Sign(forger, 0, 3, 1, 5), SponsorCodeStatus.Invalid, null, "format 0");
		Expect(withThird, Sign(forger, 2, 3, 1, 5), SponsorCodeStatus.Invalid, null, "format 2");
		Expect(withThird, Sign(forger, 1, 3, 0, 5), SponsorCodeStatus.Invalid, null, "batch 0");
		Expect(withThird, Sign(forger, 1, 3, 1, 0), SponsorCodeStatus.Invalid, null, "serial 0");
		Expect(new SponsorCodeVerifier(new Dictionary<int, byte[]>(), SponsorRevocations.Empty), sales[0], SponsorCodeStatus.Invalid, null, "no keys");

		using var rsa = RSA.Create(2048);
		using var p384 = ECDsa.Create(ECCurve.NamedCurves.nistP384);
		var good = Convert.ToBase64String(keys[1]);
		var parsed = SponsorKeys.Parse(string.Join('\n',
				"# comment",
				$"1 {good}  # k1",
				$"1 {Convert.ToBase64String(keys[2])}",
				$"0 {good}",
				$"256 {good}",
				"4 not-base64!",
				$"5 {Convert.ToBase64String(rsa.ExportSubjectPublicKeyInfo())}",
				$"6 {Convert.ToBase64String(p384.ExportSubjectPublicKeyInfo())}",
				$"7 {good} extra",
				$"\t8   {Convert.ToBase64String(keys[2])}\r"), "test");
		Check(parsed.Count == 2 && parsed[1].SequenceEqual(keys[1]) && parsed[8].SequenceEqual(keys[2]), $"key list skips bad lines: {string.Join(',', parsed.Keys)}");
		File.AppendAllText(report, $"codes OK {_count}\n");
	}

	static string FullWidth(string text) => new(text.Select(c => c is >= '!' and <= '~' ? (char)(c + 0xFEE0) : c).ToArray());

	static void ToleranceChecks(string report, SponsorCodeVerifier verifier, string[] sales)
	{
		var code = sales[0];
		var next = sales[1];
		var symbols = SymbolsOf(code);
		var info = new SponsorCodeInfo(1, 1, 1);
		Check(symbols.Contains('0') && symbols.Contains('1'), "sample has 0 and 1");
		var groups = code["PARTITA-".Length..];
		var valid = new (string Input, string Name)[]
		{
			(code, "display format"),
			(symbols, "bare symbols"),
			(groups, "groups without prefix"),
			(code.ToLowerInvariant(), "lower case"),
			(code.Replace('-', ' '), "spaces"),
			(code.Replace("-", "\r\n"), "CRLF between groups"),
			(code.Replace('-', '\t'), "tabs"),
			(code.Replace('-', '\u3000'), "ideographic spaces"),
			(string.Join(' ', symbols.ToCharArray()), "space between every symbol"),
			(code.Replace('-', '_'), "underscores"),
			(code.Replace('-', '.'), "dots"),
			("  \n" + code + "  \n", "surrounding blank lines"),
			(FullWidth(code), "full width"),
			("\uFEFF" + code.Replace("-", "-\u200B") + "\u2060", "zero width"),
			("PARTITA:" + symbols, "prefix and colon"),
			("partita： " + groups, "full width colon"),
			("PARTITA - " + groups, "spaced prefix"),
			(code.Replace('0', 'O'), "O for 0"),
			(code[..8] + code[8..].Replace('1', 'I'), "I for 1"),
			(code[..8] + code[8..].Replace('1', 'l'), "l for 1"),
			("激活码：" + code + "。", "Chinese punctuation around"),
			(code + "激活方法见上", "Chinese right after"),
			(ZhReply + "\n\n" + code, "after Chinese auto-reply"),
			(code + "\n\n" + ZhReply, "before Chinese auto-reply"),
			(EnReply + "\n" + code, "after English auto-reply"),
			(code + "\n" + EnReply, "before English auto-reply"),
			("Thanks for buying Partita Supporter edition! Your code: " + code, "Partita Supporter prose"),
			(code + "\nPaste this code on the About page.", "English after newline"),
			(code + "\n" + next, "two codes on two lines"),
			(code + " " + next, "two codes with a space"),
		};
		foreach (var (input, name) in valid)
		{
			var result = verifier.Check(input);
			Check(result.Status == SponsorCodeStatus.Valid && result.Info == info && result.Symbols == symbols, $"{name}: {result.Status} {result.Info}");
		}
		Expect(verifier, groups + "\nPaste it on the About page.", SponsorCodeStatus.TooLong, null, "bare code takes no trailing text");

		Expect(verifier, "", SponsorCodeStatus.Empty, null, "empty");
		Expect(verifier, " \r\n\t\u200B", SponsorCodeStatus.Empty, null, "only blanks");
		Expect(verifier, code[..^1], SponsorCodeStatus.Incomplete, null, "one symbol short");
		Expect(verifier, code[..^9], SponsorCodeStatus.Incomplete, null, "one group short");
		Expect(verifier, symbols[..^1], SponsorCodeStatus.Incomplete, null, "bare one short");
		Expect(verifier, "PARTITA-", SponsorCodeStatus.Incomplete, null, "prefix only");
		Expect(verifier, "PARTITA-1234", SponsorCodeStatus.Incomplete, null, "short code");
		Expect(verifier, ZhReply, SponsorCodeStatus.Incomplete, null, "Chinese auto-reply without code");
		Expect(verifier, code + "Z", SponsorCodeStatus.TooLong, null, "extra symbol");
		Expect(verifier, code + "U", SponsorCodeStatus.TooLong, null, "extra letter");
		Expect(verifier, symbols + "0", SponsorCodeStatus.TooLong, null, "bare extra symbol");
		Expect(verifier, code + next, SponsorCodeStatus.TooLong, null, "two codes glued");
		Expect(verifier, code[..37] + "U" + code[38..], SponsorCodeStatus.InvalidCharacters, null, "U in the middle");
		Expect(verifier, symbols[..50] + "U" + symbols[51..], SponsorCodeStatus.InvalidCharacters, null, "bare U");
		Expect(verifier, "PARTITA-0" + "U" + groups[2..], SponsorCodeStatus.Incomplete, null, "U right after prefix reads as prose");
		Expect(verifier, "你好", SponsorCodeStatus.InvalidCharacters, null, "Chinese only");
		Expect(verifier, Replace(code, 40, OtherSymbol(code[40])[0]), SponsorCodeStatus.Invalid, null, "typo in symbol");
		File.AppendAllText(report, $"tolerance OK {_count}\n");
	}

	static void RevocationChecks(string report, Dictionary<int, byte[]> keys, SponsorCodeVerifier verifier, string[] sales, string[] manual)
	{
		var list = SponsorRevocations.Parse("# 2026-12-21 测试\n1/5  # leaked\n1/10-20\n9000/*\n", "test");
		Check(list.Errors.Count == 0 && list.Count == 3, $"revocation list {list.Count} {string.Join(';', list.Errors)}");
		var revoked = new SponsorCodeVerifier(keys, list);
		Expect(revoked, sales[4], SponsorCodeStatus.Revoked, new SponsorCodeInfo(1, 1, 5), "single code");
		Expect(revoked, sales[3], SponsorCodeStatus.Valid, new SponsorCodeInfo(1, 1, 4), "neighbour before");
		Expect(revoked, sales[5], SponsorCodeStatus.Valid, new SponsorCodeInfo(1, 1, 6), "neighbour after");
		Expect(revoked, sales[9], SponsorCodeStatus.Revoked, new SponsorCodeInfo(1, 1, 10), "range start");
		Expect(revoked, sales[19], SponsorCodeStatus.Revoked, new SponsorCodeInfo(1, 1, 20), "range end");
		Expect(revoked, sales[8], SponsorCodeStatus.Valid, new SponsorCodeInfo(1, 1, 9), "before range");
		Expect(revoked, sales[20], SponsorCodeStatus.Valid, new SponsorCodeInfo(1, 1, 21), "after range");
		Expect(revoked, manual[2], SponsorCodeStatus.Revoked, new SponsorCodeInfo(2, 9000, 3), "whole batch");
		Expect(revoked, Replace(sales[4], 40, OtherSymbol(sales[4][40])[0]), SponsorCodeStatus.Invalid, null, "tampered revoked code is invalid");
		var keyList = SponsorRevocations.Parse("key 2", "test");
		var withoutK2 = new SponsorCodeVerifier(keys, keyList);
		Expect(withoutK2, manual[0], SponsorCodeStatus.Revoked, new SponsorCodeInfo(2, 9000, 1), "whole key");
		Expect(withoutK2, sales[0], SponsorCodeStatus.Valid, new SponsorCodeInfo(1, 1, 1), "other key still valid");
		var bad = SponsorRevocations.Parse("bad line\n1/0\n1/20-10\nkey x\n65536/1\n0/1\n1/\n/5\n1/a\nkey 256\n1/*/2\n1/5 extra\n1/*\n1/*", "test");
		Check(bad.Errors.Count == 13 && bad.Count == 1, $"bad revocation lines skipped: {bad.Errors.Count} errors, {bad.Count} kept");
		Expect(verifier, sales[4], SponsorCodeStatus.Valid, new SponsorCodeInfo(1, 1, 5), "empty list revokes nothing");
		File.AppendAllText(report, $"revocations OK {_count}\n");
	}

	static string Resource(string name)
	{
		using var stream = typeof(SponsorCodeVerifier).Assembly.GetManifestResourceStream(name)!;
		using var reader = new StreamReader(stream, Encoding.UTF8);
		return reader.ReadToEnd();
	}

	/// <summary>
	/// 仓库里的公钥表和拉黑名单：每一行都要有效，否则发版后某个码或某次停用会悄悄失效。
	/// 正式公钥 k1、k2 的指纹固定写在这里：已发出的码依赖它们，被改动时测试要失败。
	/// </summary>
	static void RepositoryChecks(string report, string[] sales)
	{
		var keys = Resource("MyDesktop.sponsor-keys.txt");
		int keyLines = SponsorKeys.Lines(keys).Count();
		Check(SponsorCodeVerifier.Default.KeyCount == keyLines, $"repository keys: {SponsorCodeVerifier.Default.KeyCount} of {keyLines} lines parsed");
		var fingerprints = SponsorKeys.Parse(keys, "sponsor-keys.txt").ToDictionary(k => k.Key, k => Convert.ToHexStringLower(SHA256.HashData(k.Value))[..16]);
		Check(fingerprints.GetValueOrDefault(1) == "60be98b58139dfdf" && fingerprints.GetValueOrDefault(2) == "41fc4cc86b92f429",
				$"release keys: {string.Join(' ', fingerprints)}");
		Expect(SponsorCodeVerifier.Default, sales[0], SponsorCodeStatus.Invalid, null, "test code rejected by release keys");
		var revoked = SponsorRevocations.Parse(Resource("MyDesktop.sponsor-revoked.txt"), "sponsor-revoked.txt");
		Check(revoked.Errors.Count == 0, $"repository revocations: {string.Join(';', revoked.Errors)}");
		Check(Sponsor.PageUrl == "https://ifdian.net/item/30ebd84afd5711f1a25552540083324c" && L.SponsorPageOpenFailed(Sponsor.PageUrl).Contains(Sponsor.PageUrl), $"sponsor page: {Sponsor.PageUrl}");
		File.AppendAllText(report, $"repository OK keys={string.Join(' ', fingerprints)} revocations={revoked.Count}\n");
	}

	static void LicenseChecks(string report, Dictionary<int, byte[]> keys, SponsorCodeVerifier verifier, string[] sales)
	{
		var file = SponsorLicense.FilePath;
		Check(Path.GetDirectoryName(file) == AppPaths.DataDir && !File.Exists(file), "license file starts absent in test data dir");
		SponsorLicense.Verifier = verifier;
		SponsorLicense.Reload();
		Check(SponsorLicense.Current == null && !Sponsor.IsActive && !StoreEdition.IsStore, "not activated");
		int changed = 0;
		void OnChanged() => changed++;
		SponsorLicense.Changed += OnChanged;

		var result = SponsorLicense.Activate("garbage");
		Check(result.Status == SponsorCodeStatus.Incomplete && !File.Exists(file) && changed == 0, $"bad input writes nothing: {result.Status}");
		result = SponsorLicense.Activate(Replace(sales[41], 50, OtherSymbol(sales[41][50])[0]));
		Check(result.Status == SponsorCodeStatus.Invalid && !File.Exists(file) && changed == 0, "invalid code writes nothing");

		var info = new SponsorCodeInfo(1, 1, 42);
		result = SponsorLicense.Activate(ZhReply + "\n" + sales[41]);
		Check(result is { Status: SponsorCodeStatus.Valid, SaveError: null } && result.Info == info && File.Exists(file) && changed == 1, "activate");
		Check(SponsorLicense.Current == info && Sponsor.IsActive, "active after activation");
		using (var json = JsonDocument.Parse(File.ReadAllBytes(file)))
		{
			var root = json.RootElement;
			var names = root.EnumerateObject().Select(p => p.Name).ToArray();
			Check(names.SequenceEqual(["format", "code", "activatedAt"]) && root.GetProperty("format").GetInt32() == 1
					&& root.GetProperty("code").GetString() == SymbolsOf(sales[41]), $"license json fields {string.Join(',', names)}");
			var at = DateTime.Parse(root.GetProperty("activatedAt").GetString()!, null, System.Globalization.DateTimeStyles.RoundtripKind);
			Check(at.Kind == DateTimeKind.Utc && Math.Abs((DateTime.UtcNow - at).TotalMinutes) < 2, $"activatedAt {at:o}");
		}
		Check(!File.ReadAllBytes(file).AsSpan().StartsWith(new byte[] { 0xEF, 0xBB, 0xBF }), "license json without BOM");

		SponsorLicense.Reload();
		Check(SponsorLicense.Current == info, "reload keeps activation");
		SponsorLicense.Verifier = new SponsorCodeVerifier(new Dictionary<int, byte[]>(), SponsorRevocations.Empty);
		SponsorLicense.Reload();
		Check(SponsorLicense.Current == null && !Sponsor.IsActive, "reverified on load: key gone");
		SponsorLicense.Verifier = new SponsorCodeVerifier(keys, SponsorRevocations.Parse("1/40-45", "test"));
		SponsorLicense.Reload();
		Check(SponsorLicense.Current == null, "reverified on load: revoked in a later version");
		SponsorLicense.Verifier = verifier;
		SponsorLicense.Reload();
		Check(SponsorLicense.Current == info, "valid again with original keys");

		var original = File.ReadAllText(file);
		var symbols = SymbolsOf(sales[41]);
		File.WriteAllText(file, original.Replace(symbols, Replace(symbols, 60, OtherSymbol(symbols[60])[0])));
		SponsorLicense.Reload();
		Check(SponsorLicense.Current == null && File.Exists(file), "tampered file ignored and kept");
		var brokenFiles = new[] { "{", "[]", "{\"format\":2,\"code\":\"" + symbols + "\"}", "{\"format\":1,\"code\":42}", "{\"format\":\"1\",\"code\":\"" + symbols + "\"}", "" };
		for (int i = 0; i < brokenFiles.Length; i++)
		{
			File.WriteAllText(file, brokenFiles[i]);
			SponsorLicense.Reload();
			// 失败信息只写编号：测试码只留在临时目录，不进输出目录的日志
			Check(SponsorLicense.Current == null, $"broken license {i} ignored");
		}
		File.WriteAllText(file, original);
		SponsorLicense.Reload();
		Check(SponsorLicense.Current == info, "restored file valid");

		var replaced = new SponsorCodeInfo(1, 1, 100);
		result = SponsorLicense.Activate(sales[99]);
		Check(result.Info == replaced && SponsorLicense.Current == replaced && changed == 2, "activate again replaces file");
		SponsorLicense.Reload();
		Check(SponsorLicense.Current == replaced, "replaced file reloads");
		result = SponsorLicense.Activate("PARTITA-1234");
		Check(result.Status == SponsorCodeStatus.Incomplete && SponsorLicense.Current == replaced && changed == 2, "invalid input keeps activation");
		Check(Directory.GetFiles(AppPaths.DataDir, "*.tmp").Length == 0, "no temp files");

		File.Delete(file);
		Directory.CreateDirectory(file);
		result = SponsorLicense.Activate(sales[5]);
		Check(result.Status == SponsorCodeStatus.Valid && result.SaveError != null && changed == 2, $"save failure reported: {result.SaveError}");
		Check(Directory.GetFiles(AppPaths.DataDir, "*.tmp").Length == 0, "no temp file after failure");
		Directory.Delete(file);
		SponsorLicense.Reload();
		Check(SponsorLicense.Current == null && !Sponsor.IsActive, "nothing saved after failure");
		SponsorLicense.Changed -= OnChanged;
		File.AppendAllText(report, $"license OK {_count}\n");
	}

	static T Find<T>(Window window, string name) where T : class => (T)window.FindName(name);

	static bool Shown(Window window, string name) => Find<UIElement>(window, name).Visibility == Visibility.Visible;

	static async Task Capture(Window window, string name)
	{
		await Task.Delay(200);
		window.UpdateLayout();
		int width = (int)window.ActualWidth;
		int height = (int)window.ActualHeight;
		var content = new RenderTargetBitmap(width, height, 96, 96, PixelFormats.Pbgra32);
		content.Render(window);
		// 窗口背景是系统材质，截出来是透明的：垫一层跟系统深浅色一致的底色，文字才看得清
		var visual = new DrawingVisual();
		using (var dc = visual.RenderOpen())
		{
			var rect = new Rect(0, 0, width, height);
			dc.DrawRectangle(SystemTheme.IsDark() ? new SolidColorBrush(Color.FromRgb(0x20, 0x20, 0x20)) : Brushes.White, null, rect);
			dc.DrawImage(content, rect);
		}
		var bitmap = new RenderTargetBitmap(width, height, 96, 96, PixelFormats.Pbgra32);
		bitmap.Render(visual);
		var encoder = new PngBitmapEncoder();
		encoder.Frames.Add(BitmapFrame.Create(bitmap));
		using var output = File.Create(Path.Combine(_output, $"{name}-{_language}.png"));
		encoder.Save(output);
	}

	static void Click(Window window, string name) => Find<ButtonBase>(window, name).RaiseEvent(new RoutedEventArgs(ButtonBase.ClickEvent));

	static bool PressEnter(TextBox box)
	{
		if (Keyboard.Modifiers != ModifierKeys.None && !SetKeyboardState(new byte[256]))
		{
			throw new System.ComponentModel.Win32Exception(Marshal.GetLastWin32Error());
		}
		var key = new KeyEventArgs(Keyboard.PrimaryDevice, PresentationSource.FromVisual(box), Environment.TickCount, Key.Enter)
		{
			RoutedEvent = Keyboard.PreviewKeyDownEvent,
		};
		box.RaiseEvent(key);
		return key.Handled;
	}

	static Delegate? ChangedHandlers() => (Delegate?)typeof(SponsorLicense).GetField(nameof(SponsorLicense.Changed), BindingFlags.NonPublic | BindingFlags.Static)!.GetValue(null);

	/// <summary>
	/// 图标柔光：开场亮一下，落回平时的浓淡，最亮时也碰不到卡片描边。另存 A（没有柔光）、B（有柔光）和开场几帧的对比图。
	/// </summary>
	static async Task GlowChecks(string report, SettingsWindow window)
	{
		var glow = Find<Image>(window, "SponsorGlow");
		var scaling = (ScaleTransform)glow.RenderTransform;
		foreach (bool dark in new[] { true, false })
		{
			string theme = dark ? "dark" : "light";
			// 切换主题会重播开场
			window.UseTheme(dark);
			double rest = (double)glow.GetAnimationBaseValue(UIElement.OpacityProperty);
			var clock = System.Diagnostics.Stopwatch.StartNew();
			double peak = 0;
			for (int i = 1; i <= 8; i++)
			{
				await Task.Delay(Math.Max(1, i * 200 - (int)clock.ElapsedMilliseconds));
				peak = Math.Max(peak, glow.Opacity);
				File.AppendAllText(report, $"glow {theme} {clock.ElapsedMilliseconds} ms opacity={glow.Opacity:F3} scale={scaling.ScaleX:F3}\n");
				Save(RenderCard(window, dark, 2), $"glow-opening-{theme}-{i}");
			}
			await Task.Delay(Math.Max(1, 4200 - (int)clock.ElapsedMilliseconds));
			Check(!glow.HasAnimatedProperties && glow.Opacity == rest && scaling.ScaleX == 1, $"glow {theme} settles: {glow.Opacity} {scaling.ScaleX}");
			Check(!SystemParameters.ClientAreaAnimation || peak > rest, $"glow {theme} flashes: {peak} over {rest}");

			// 描边一直在转，比较像素前先停住
			window.StopThanksForTest();
			foreach (int scale in new[] { 1, 2 })
			{
				glow.Opacity = rest;
				var b = RenderCard(window, dark, scale);
				Save(b, $"glow-B-{theme}-{scale}00");
				glow.Opacity = 0;
				var a = RenderCard(window, dark, scale);
				Save(a, $"glow-A-{theme}-{scale}00");
				Check(Difference(a, b, 12 * scale, 80 * scale) > 0, $"glow {theme} visible at rest");
				glow.Opacity = 1;
				scaling.ScaleX = scaling.ScaleY = 1.1;
				int edge = Difference(a, RenderCard(window, dark, scale), 0, 14 * scale);
				Check(edge <= 1, $"glow {theme} reaches the card border: {edge}");
				scaling.ScaleX = scaling.ScaleY = 1;
			}
			glow.Opacity = rest;
		}
		File.AppendAllText(report, $"glow OK {_count}\n");
	}

	/// <summary>
	/// 两张同样大小的图在 left 到 right 几列之间，以及上边同样宽的几行（right 不超过描边时）里，单个通道的最大差别。
	/// </summary>
	static int Difference(BitmapSource a, BitmapSource b, int left, int right)
	{
		int width = a.PixelWidth;
		int height = a.PixelHeight;
		var first = new byte[width * height * 4];
		var second = new byte[width * height * 4];
		a.CopyPixels(first, width * 4, 0);
		b.CopyPixels(second, width * 4, 0);
		int max = 0;
		for (int i = 0; i < first.Length; i++)
		{
			int x = i / 4 % width;
			int y = i / 4 / width;
			if ((x >= left && x < right) || (y >= left && y < right))
			{
				max = Math.Max(max, Math.Abs(first[i] - second[i]));
			}
		}
		return max;
	}

	/// <summary>
	/// 整张卡片（连同彩虹描边和四周 12 的空白），按倍数渲染，底下垫窗口的底色。
	/// </summary>
	static RenderTargetBitmap RenderCard(SettingsWindow window, bool dark, int scale)
	{
		window.UpdateLayout();
		var root = (FrameworkElement)window.Content;
		var card = Find<Border>(window, "AboutCard");
		var bounds = card.TransformToAncestor(root).TransformBounds(new Rect(card.RenderSize));
		bounds.Inflate(12, 12);
		var content = new RenderTargetBitmap((int)Math.Ceiling(root.ActualWidth * scale), (int)Math.Ceiling(root.ActualHeight * scale), 96 * scale, 96 * scale, PixelFormats.Pbgra32);
		content.Render(root);
		var visual = new DrawingVisual();
		using (var dc = visual.RenderOpen())
		{
			var rect = new Rect(0, 0, bounds.Width, bounds.Height);
			dc.DrawRectangle(new SolidColorBrush(dark ? Color.FromRgb(0x20, 0x20, 0x20) : Color.FromRgb(0xF3, 0xF3, 0xF3)), null, rect);
			dc.PushClip(new RectangleGeometry(rect));
			dc.DrawImage(content, new Rect(-Math.Round(bounds.X), -Math.Round(bounds.Y), content.Width, content.Height));
		}
		var bitmap = new RenderTargetBitmap((int)(bounds.Width * scale), (int)(bounds.Height * scale), 96 * scale, 96 * scale, PixelFormats.Pbgra32);
		bitmap.Render(visual);
		return bitmap;
	}

	static void Save(BitmapSource bitmap, string name)
	{
		var encoder = new PngBitmapEncoder();
		encoder.Frames.Add(BitmapFrame.Create(bitmap));
		using var output = File.Create(Path.Combine(_output, $"{name}-{_language}.png"));
		encoder.Save(output);
	}

	static async Task WindowChecks(string report, Dictionary<int, byte[]> keys, SponsorCodeVerifier verifier, string[] sales)
	{
		SponsorLicense.Verifier = verifier;
		SponsorLicense.Reload();
		Check(SponsorLicense.Current == null && ChangedHandlers() == null, "window checks start inactive");
		var settings = new AppSettings { GlassAutoCapture = false, HardwareAcceleration = false, DoubleClickToHide = false, DrawToCreate = false };
		var manager = new FenceManager(settings);
		SettingsWindow Open()
		{
			var window = new SettingsWindow(manager, SettingsPage.About, sponsorOnly: true) { Height = 1000, ShowActivated = false };
			window.Show();
			return window;
		}

		var window = Open();
		await Task.Delay(300);
		var box = Find<TextBox>(window, "ActivateCodeBox");
		var button = Find<Button>(window, "ActivateButton");
		var status = Find<TextBlock>(window, "ActivateStatusText");
		Check(Shown(window, "ActivateCard") && Shown(window, "ActivateInputPanel") && Shown(window, "SupportAuthorButton"), "inactive: card and support entry");
		Check(!Shown(window, "SponsorBadge") && !Shown(window, "SponsorRing") && !Shown(window, "SponsorActivatedText") && !Shown(window, "ActivateStatusText"), "inactive: no thanks");
		Check(!button.IsEnabled && Shown(window, "ActivateCodePlaceholder") && box.AcceptsReturn, "empty input: button disabled, placeholder");
		Check(ChangedHandlers() != null, "window listens for activation");
		await Capture(window, "about-inactive");

		box.Text = "PARTITA-1234";
		Check(button.IsEnabled && !Shown(window, "ActivateCodePlaceholder"), "typed: button enabled");
		Click(window, "ActivateButton");
		Check(Shown(window, "ActivateStatusText") && status.Text == L.SponsorCodeIncomplete
				&& status.Foreground == (Brush)window.FindResource("SystemFillColorCriticalBrush"), $"incomplete message: {status.Text}");
		await Capture(window, "about-error");
		box.Text += "5";
		Check(!Shown(window, "ActivateStatusText"), "editing hides the old message");
		box.Text = "  \n ";
		Check(!button.IsEnabled && !Shown(window, "ActivateCodePlaceholder"), "blank input: button disabled");
		Check(PressEnter(box) && !Shown(window, "ActivateStatusText"), "enter on blank input does nothing");

		var messages = new (string Input, string Message)[]
		{
			(sales[0] + "Z", L.SponsorCodeTooLong),
			(sales[0][..37] + "U" + sales[0][38..], L.SponsorCodeInvalidCharacters),
			(Replace(sales[0], 40, OtherSymbol(sales[0][40])[0]), L.SponsorCodeInvalid),
		};
		foreach (var (input, message) in messages)
		{
			box.Text = input;
			Click(window, "ActivateButton");
			Check(status.Text == message && Shown(window, "ActivateStatusText"), $"message for {message}");
		}
		SponsorLicense.Verifier = new SponsorCodeVerifier(keys, SponsorRevocations.Parse("1/7", "test"));
		box.Text = sales[6];
		Check(PressEnter(box) && status.Text == L.SponsorCodeRevoked && SponsorLicense.Current == null, "revoked message");
		SponsorLicense.Verifier = verifier;

		box.Text = (_language == "en" ? EnReply : ZhReply) + "\n" + sales[6];
		Check(PressEnter(box), "enter activates");
		var info = new SponsorCodeInfo(1, 1, 7);
		Check(SponsorLicense.Current == info && Sponsor.IsActive, "activated from the window");
		Check(Shown(window, "ActivateCard") && !Shown(window, "ActivateInputPanel") && Shown(window, "ActivateStatusText") && status.Text == L.SponsorActivated
				&& status.ReadLocalValue(TextBlock.ForegroundProperty) == DependencyProperty.UnsetValue, "success message, input hidden");
		Check(Shown(window, "SponsorActivatedText") && Find<TextBlock>(window, "SponsorActivatedText").Text == L.SponsorActivatedLabel(1, 7), "batch and serial shown");
		Check(Shown(window, "SponsorBadge") && Shown(window, "SponsorRing") && Shown(window, "SponsorThanksPanel") && !Shown(window, "SupportAuthorButton"), "thanks effect on, support hidden");
		Check(ChangedHandlers() == null, "window stops listening after activation");
		await Task.Delay(3600);
		await Capture(window, "about-activated");
		window.Close();

		window = Open();
		await Task.Delay(3600);
		Check(!Shown(window, "ActivateCard") && !Shown(window, "SupportAuthorButton") && Shown(window, "SponsorBadge") && Shown(window, "SponsorActivatedText"), "reopened: activated");
		Check(ChangedHandlers() == null, "activated window does not listen");
		await Capture(window, "about-active");
		await GlowChecks(report, window);
		window.Close();

		File.Delete(SponsorLicense.FilePath);
		SponsorLicense.Reload();
		window = Open();
		await Task.Delay(100);
		Check(ChangedHandlers() != null && Shown(window, "ActivateCard"), "inactive again after removing the file");
		window.Close();
		Check(ChangedHandlers() == null, "closing unsubscribes");
		File.AppendAllText(report, $"window OK {_count}\n");
	}
}
