using System.Globalization;
using System.Text.Json;

namespace MyDesktop.Core;

/// <summary>
/// 激活的结果；码有效但写文件失败时 SaveError 为原因。
/// </summary>
internal sealed record SponsorActivation(SponsorCodeStatus Status, SponsorCodeInfo? Info, string? SaveError);

/// <summary>
/// 已激活的赞助版激活码，存在数据目录的 sponsor-license.json，不放进 settings.json：
/// 恢复备份、从文件恢复配置、导出配置给别人、settings.json 损坏时都不影响它。
/// 文件里存的就是码本身，每次启动第一次用到时重新解码、验签、查拉黑名单，不缓存「已激活」标记，改文件伪造不了。
/// 文件名和字段名（format、code、activatedAt）是持久格式，定下后不改；以后的格式只增加 format 版本，仍要认 format 1。
/// </summary>
internal static class SponsorLicense
{
	public const string FileName = "sponsor-license.json";

	const int CurrentFormat = 1;

	static bool _loaded;
	static SponsorCodeInfo? _current;
	static SponsorCodeVerifier? _verifier;

	/// <summary>
	/// 验证用的公钥和拉黑名单，平时是程序内置的；测试换成测试公钥后调 Reload。
	/// </summary>
	internal static SponsorCodeVerifier Verifier
	{
		get => _verifier ??= SponsorCodeVerifier.Default;
		set => _verifier = value;
	}

	/// <summary>
	/// 激活状态变了（刚激活）：设置窗口收起激活卡片、换上赞助版卡片，「支持作者」入口隐藏。在界面线程触发。
	/// </summary>
	public static event Action? Changed;

	public static string FilePath => Path.Combine(AppPaths.DataDir, FileName);

	/// <summary>
	/// 有效的激活码；没激活、文件损坏、码无效或被拉黑时为 null。
	/// </summary>
	public static SponsorCodeInfo? Current
	{
		get
		{
			if (!_loaded)
			{
				_current = Load(Verifier);
				_loaded = true;
			}
			return _current;
		}
	}

	/// <summary>
	/// 检查用户粘贴的码，有效就写入文件。码无效时不动已有的文件。
	/// </summary>
	public static SponsorActivation Activate(string input)
	{
		var result = Verifier.Check(input);
		if (result.Status != SponsorCodeStatus.Valid)
		{
			Log.Info($"赞助版：激活码没有通过（{result.Status}）");
			return new SponsorActivation(result.Status, result.Info, null);
		}
		var info = result.Info!.Value;
		try
		{
			Save(result.Symbols!);
		}
		catch (Exception ex) when (ex is IOException or UnauthorizedAccessException)
		{
			Log.Error("赞助版：激活码有效，但保存失败", ex);
			return new SponsorActivation(SponsorCodeStatus.Valid, info, ex.Message);
		}
		_current = info;
		_loaded = true;
		Log.Info($"赞助版：已激活（密钥 {info.KeyId}，批次 {info.Batch}，第 {info.Serial} 号）");
		Changed?.Invoke();
		return new SponsorActivation(SponsorCodeStatus.Valid, info, null);
	}

	/// <summary>
	/// 按当前数据目录和 Verifier 重新读一遍（测试切换数据目录、换公钥后用）。
	/// </summary>
	internal static void Reload()
	{
		_current = Load(Verifier);
		_loaded = true;
	}

	/// <summary>
	/// 读文件并重新验证。验不过时视为未激活、记日志，文件保留不删：便于排查，用户再激活一次就会覆盖它。
	/// </summary>
	static SponsorCodeInfo? Load(SponsorCodeVerifier verifier)
	{
		var file = FilePath;
		if (!File.Exists(file))
		{
			return null;
		}
		try
		{
			using var json = JsonDocument.Parse(File.ReadAllBytes(file));
			var root = json.RootElement;
			if (root.ValueKind != JsonValueKind.Object || !root.TryGetProperty("format", out var format) || format.ValueKind != JsonValueKind.Number
					|| !format.TryGetInt32(out int version) || version != CurrentFormat
					|| !root.TryGetProperty("code", out var code) || code.ValueKind != JsonValueKind.String)
			{
				Log.Warn($"赞助版：{FileName} 的格式不认识，按未激活处理");
				return null;
			}
			var result = verifier.Check(code.GetString()!);
			if (result.Status != SponsorCodeStatus.Valid)
			{
				Log.Warn($"赞助版：{FileName} 里的激活码没有通过（{result.Status}），按未激活处理");
				return null;
			}
			return result.Info;
		}
		catch (Exception ex) when (ex is IOException or UnauthorizedAccessException or JsonException)
		{
			Log.Warn($"赞助版：读取 {FileName} 失败，按未激活处理", ex);
			return null;
		}
	}

	/// <summary>
	/// 先写临时文件并刷盘，再替换，写到一半断电不会留下坏文件（同 SettingsStore.Save）。
	/// </summary>
	static void Save(string symbols)
	{
		Directory.CreateDirectory(AppPaths.DataDir);
		var file = FilePath;
		var temp = file + ".tmp";
		using (var stream = new FileStream(temp, FileMode.Create, FileAccess.Write, FileShare.None))
		{
			using (var writer = new Utf8JsonWriter(stream, new JsonWriterOptions { Indented = true }))
			{
				writer.WriteStartObject();
				writer.WriteNumber("format", CurrentFormat);
				writer.WriteString("code", symbols);
				writer.WriteString("activatedAt", DateTime.UtcNow.ToString("yyyy-MM-ddTHH:mm:ssZ", CultureInfo.InvariantCulture));
				writer.WriteEndObject();
			}
			stream.Flush(true);
		}
		try
		{
			if (File.Exists(file))
			{
				// 不合并元数据：商店版装在别的盘时数据目录是联接，合并会报「参数错误」（见 SettingsStore.Save）
				File.Replace(temp, file, null, ignoreMetadataErrors: true);
			}
			else
			{
				File.Move(temp, file);
			}
		}
		catch (Exception ex) when (ex is IOException or UnauthorizedAccessException)
		{
			// 替换失败时不留下临时文件
			try
			{
				File.Delete(temp);
			}
			catch (Exception cleanup) when (cleanup is IOException or UnauthorizedAccessException)
			{
				Log.Warn($"赞助版：删除临时文件 {temp} 失败", cleanup);
			}
			throw;
		}
	}
}
