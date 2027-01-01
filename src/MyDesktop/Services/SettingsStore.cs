using System.Text.Encodings.Web;
using System.Text.Json;
using System.Text.Json.Serialization.Metadata;
using MyDesktop.Core;
using MyDesktop.Models;

namespace MyDesktop.Services;

internal static class SettingsStore
{
	static readonly JsonSerializerOptions Options = new()
	{
		WriteIndented = true,
		// 中文按原样写出，便于直接查看配置文件
		Encoder = JavaScriptEncoder.UnsafeRelaxedJsonEscaping,
		Converters = { new OptionConverterFactory() },
		TypeInfoResolver = new DefaultJsonTypeInfoResolver { Modifiers = { UnknownOption.KeepIn } },
	};

	/// <summary>
	/// 每次保存时替换下来的上一版配置，配置文件读不出来时用它恢复。
	/// </summary>
	static string PreviousFile => AppPaths.SettingsFile + ".bak";

	public static AppSettings Load(out bool isFirstRun)
	{
		var file = AppPaths.SettingsFile;
		// 只剩上一版（.bak）也算首次运行，不拿它恢复：保存时配置文件不会不在，这种情况是用户自己删了配置文件来重置
		isFirstRun = !File.Exists(file);
		if (isFirstRun)
		{
			return new AppSettings();
		}
		try
		{
			// 别的程序刚好占着、暂时打不开的不算坏，等一会儿再读
			return FileReplace.Patiently(() => Read(file));
		}
		catch (Exception ex)
		{
			Log.Error("配置文件读取失败，已另存原文件", ex);
			try
			{
				File.Copy(file, $"{file}.broken-{DateTime.Now:yyyyMMddHHmmss}", true);
			}
			catch (IOException)
			{
				// 另存失败不影响启动
			}
		}
		// 用上次保存时留下的上一版恢复，并写回配置文件，免得下次保存把坏文件换成上一版；上一版也读不出来才用默认设置
		if (File.Exists(PreviousFile))
		{
			AppSettings settings;
			try
			{
				settings = FileReplace.Patiently(() => Read(PreviousFile));
			}
			catch (Exception ex)
			{
				Log.Error("上一版配置也读取失败，使用默认设置", ex);
				return new AppSettings();
			}
			try
			{
				File.Copy(PreviousFile, file, true);
				Log.Warn("已从上一版配置（settings.json.bak）恢复");
			}
			catch (Exception ex) when (ex is IOException or UnauthorizedAccessException)
			{
				Log.Warn("已用上一版配置恢复，但没能写回配置文件", ex);
			}
			return settings;
		}
		return new AppSettings();
	}

	/// <summary>
	/// 启动时、读入整份配置之前先只读出界面语言（早期提示要用；右键菜单服务进程不加载整份配置）。
	/// 和 Load 的规则一致：没有配置文件是新装，按默认（跟随系统）；配置文件读不出来就看上一版（.bak），也读不出来按默认；
	/// 配置里没有 Language 的是旧配置，按简体中文，值不认识时也一样。只读不写，不另存坏文件：那由随后的 Load 负责。
	/// </summary>
	public static LanguagePreference ReadLanguage()
	{
		var file = AppPaths.SettingsFile;
		// 新装的默认值同 AppSettings.Language；不新建 AppSettings：右键菜单服务进程不该为此跑整份配置的初始化
		if (!File.Exists(file))
		{
			return LanguagePreference.FollowSystem;
		}
		if (TryReadLanguage(file, out var language))
		{
			return language;
		}
		if (File.Exists(PreviousFile) && TryReadLanguage(PreviousFile, out language))
		{
			return language;
		}
		return LanguagePreference.FollowSystem;
	}

	static bool TryReadLanguage(string file, out LanguagePreference language)
	{
		language = LanguagePreference.Chinese;
		try
		{
			using var document = JsonDocument.Parse(File.ReadAllText(file));
			if (document.RootElement.ValueKind != JsonValueKind.Object)
			{
				Log.Warn($"读界面语言：配置文件的内容不是对象：{file}");
				return false;
			}
			if (!document.RootElement.TryGetProperty(nameof(AppSettings.Language), out var value))
			{
				return true;
			}
			var read = value.Deserialize<LanguagePreference>(Options);
			if (UnknownOption.Take() == null)
			{
				language = read;
			}
			return true;
		}
		catch (Exception ex) when (ex is IOException or UnauthorizedAccessException or JsonException)
		{
			Log.Warn($"读界面语言失败：{file}", ex);
			return false;
		}
	}

	static AppSettings Read(string file)
	{
		return JsonSerializer.Deserialize<AppSettings>(File.ReadAllText(file), Options) ?? throw new InvalidDataException(L.SettingsFileEmpty(file));
	}

	/// <summary>
	/// 先写临时文件并确保写进磁盘，再替换配置文件、把上一版留作 .bak：写到一半断电不会留下坏掉的配置，
	/// 万一配置文件还是坏了，启动时用上一版恢复。替换时配置文件一直都在，不然这时断电，下次启动会当成首次运行，分区像是全没了。
	/// </summary>
	public static void Save(AppSettings settings)
	{
		Directory.CreateDirectory(AppPaths.DataDir);
		var file = AppPaths.SettingsFile;
		var temp = file + ".tmp";
		using (var stream = new FileStream(temp, FileMode.Create, FileAccess.Write, FileShare.None))
		{
			JsonSerializer.Serialize(stream, settings, Options);
			stream.Flush(true);
		}
		FileReplace.Over(temp, file, PreviousFile);
	}

	/// <summary>
	/// 把配置写到指定文件（备份、导出用）。
	/// </summary>
	public static void SaveTo(AppSettings settings, string file)
	{
		File.WriteAllText(file, JsonSerializer.Serialize(settings, Options));
	}

	/// <summary>
	/// 配置文件的内容（换版本前的备份用，写进去的和保存的一样）。
	/// </summary>
	public static byte[] ToBytes(AppSettings settings) => JsonSerializer.SerializeToUtf8Bytes(settings, Options);

	/// <summary>
	/// 读取备份或导出的配置文件；不是 MyDesktop 的配置文件时抛出异常，免得误选的文件把配置清空。
	/// </summary>
	public static AppSettings ReadFrom(string file) => Parse(File.ReadAllBytes(file));

	/// <summary>
	/// 同 ReadFrom，内容已经读进内存。
	/// </summary>
	public static AppSettings Parse(byte[] content)
	{
		using var reader = new StreamReader(new MemoryStream(content));
		var text = reader.ReadToEnd();
		try
		{
			using (var document = JsonDocument.Parse(text))
			{
				if (document.RootElement.ValueKind != JsonValueKind.Object || !document.RootElement.TryGetProperty(nameof(AppSettings.Fences), out _))
				{
					throw new InvalidDataException(L.NotSettingsFile);
				}
			}
			return JsonSerializer.Deserialize<AppSettings>(text, Options) ?? throw new InvalidDataException(L.NotSettingsFile);
		}
		catch (JsonException ex)
		{
			throw new InvalidDataException(L.NotSettingsFileOrDamaged, ex);
		}
	}
}
