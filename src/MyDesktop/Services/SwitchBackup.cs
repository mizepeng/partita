using System.ComponentModel;
using System.Globalization;
using System.Security.Cryptography;
using System.Text.Json;
using MyDesktop.Core;
using MyDesktop.Models;

namespace MyDesktop.Services;

/// <summary>
/// 换版本前的整套备份：backups 里的一个文件夹，有分区和设置、快捷方式分类表、激活码、两份打开次数，switch.json 记着从哪一版换到哪一版和每个文件的摘要。
/// 两个版本都写、都认，格式见 docs/dev/requirements/20270101-rust-release/contract.md 第 5 节，两边要一起改。
/// 和平时的备份（SettingsBackup）互不影响：它只看 backups 里的 .json 文件。
/// </summary>
internal static class SwitchBackup
{
	const int Format = 1;
	const int MaxCount = 5;
	const long MaxManifestBytes = 64 * 1024;
	const string TimeFormat = "yyyyMMdd-HHmmss-fff";
	const string Suffix = "-Switch";
	/// <summary>
	/// 没写完的文件夹，不算备份。
	/// </summary>
	const string PartialSuffix = ".partial";
	const string ManifestName = "switch.json";
	const string CategoriesName = "shortcut-categories.json";

	/// <summary>
	/// 原来没有的不放。恢复时只在现在没有时才放回去，不改掉换版本以后新激活的、新记下的次数。
	/// </summary>
	static readonly string[] KeptFiles = [SponsorLicense.FileName, "usage.json", "file-search.json"];

	static readonly JsonSerializerOptions Options = new() { WriteIndented = true, PropertyNamingPolicy = JsonNamingPolicy.CamelCase };

	static string Root => Path.Combine(AppPaths.DataDir, "backups");

	/// <summary>
	/// 备份里的一个文件。
	/// </summary>
	public sealed record Item(string Name, long Size, string Sha256);

	/// <summary>
	/// 一份备份。
	/// </summary>
	public sealed record Entry(string Folder, DateTime Time, Edition From, string FromVersion, Edition To, string ToVersion, IReadOnlyList<Item> Files)
	{
		public string TimeText => Time.ToString("yyyy-MM-dd HH:mm:ss");

		public string Text => L.SwitchBackupText(From, FromVersion, To, ToVersion);
	}

	/// <summary>
	/// 核对过、读进内存的备份：接下来的自动备份和退出都不会影响它。
	/// </summary>
	public sealed record Content(AppSettings Settings, IReadOnlyDictionary<string, byte[]> Files);

	/// <summary>
	/// switch.json 的内容。
	/// </summary>
	sealed record Manifest(int Format, string? From, string? FromVersion, string? To, string? ToVersion, DateTimeOffset Time, List<Item>? Files);

	/// <summary>
	/// 写一份备份，settings 是 settings.json 的内容。返回的是改好名以后又整个核对过的；写不成时抛出异常，不留下写了一半的。
	/// </summary>
	/// <param name="written">测试用：每写好一个文件、改好名以后都叫一次，用来弄坏它，看是不是都会停下。</param>
	/// <param name="clock">测试用：现在的时间。</param>
	public static Entry Create(byte[] settings, Edition from, string fromVersion, Edition to, string toVersion, Action<string>? written = null, Func<DateTimeOffset>? clock = null)
	{
		var (now, folder) = Claim(clock ?? (() => DateTimeOffset.Now));
		var partial = folder + PartialSuffix;
		try
		{
			List<Item> files = [Write(partial, AppPaths.SettingsFileName, settings, written)];
			foreach (var name in KeptFiles.Prepend(CategoriesName))
			{
				if (ReadKept(name) is { } content)
				{
					files.Add(Write(partial, name, content, written));
				}
			}
			var manifest = new Manifest(Format, Editions.Code(from), fromVersion, Editions.Code(to), toVersion, now, files);
			Write(partial, ManifestName, JsonSerializer.SerializeToUtf8Bytes(manifest, Options), written);
			// 里面有文件被别的程序开着时，整个文件夹都改不了名，不管它怎么开的
			FileReplace.Patiently(() => Directory.Move(partial, folder));
		}
		catch (Exception ex)
		{
			Log.Warn($"换版本备份没有写成，不留下：{partial}", ex);
			TryDelete(partial);
			throw;
		}
		written?.Invoke(folder);
		var backup = Check(folder, now.DateTime);
		Log.Info($"换版本前的备份写好了：{folder}（{string.Join("、", backup.Files.Select(file => file.Name))}）");
		Trim(folder);
		return backup;
	}

	/// <summary>
	/// 占下一个时间和它的 .partial 文件夹。同一毫秒里已经有一份，不管写没写完，都不去动它，等下一毫秒。
	/// </summary>
	static (DateTimeOffset Time, string Folder) Claim(Func<DateTimeOffset> clock)
	{
		const int ERROR_ALREADY_EXISTS = 183;
		Directory.CreateDirectory(Root);
		for (int i = 0; i < 100; i++)
		{
			var time = clock();
			var folder = Path.Combine(Root, time.ToString(TimeFormat, CultureInfo.InvariantCulture) + Suffix);
			if (!Path.Exists(folder) && !Path.Exists(folder + PartialSuffix))
			{
				Directory.CreateDirectory(folder + PartialSuffix);
				return (time, folder);
			}
			Thread.Sleep(1);
		}
		throw new Win32Exception(ERROR_ALREADY_EXISTS);
	}

	/// <summary>
	/// 数据目录里的一个文件，确实没有才返回 null。打不开、查不到属性的不能当作没有，那样会少放一份还不知道。
	/// </summary>
	static byte[]? ReadKept(string name)
	{
		try
		{
			return FileReplace.Patiently(() => File.ReadAllBytes(Path.Combine(AppPaths.DataDir, name)));
		}
		catch (Exception ex) when (ex is FileNotFoundException or DirectoryNotFoundException)
		{
			return null;
		}
	}

	/// <summary>
	/// 改好名以后再把整份核对一次，不对就删掉并抛出异常。
	/// </summary>
	static Entry Check(string folder, DateTime time)
	{
		try
		{
			Entry entry;
			try
			{
				entry = FileReplace.Patiently(() => ReadManifest(folder, time));
			}
			catch (Exception ex) when (ex is FileNotFoundException or JsonException or InvalidDataException)
			{
				throw new IOException(L.SwitchBackupMismatch(ManifestName), ex);
			}
			ReadFiles(entry);
			return entry;
		}
		catch (Exception ex)
		{
			Log.Warn($"刚写好的换版本备份不对，不留下：{folder}", ex);
			TryDelete(folder);
			throw;
		}
	}

	/// <summary>
	/// 写完再读回来核对。
	/// </summary>
	static Item Write(string folder, string name, byte[] content, Action<string>? written)
	{
		var file = Path.Combine(folder, name);
		using (var stream = new FileStream(file, FileMode.CreateNew, FileAccess.Write, FileShare.None))
		{
			stream.Write(content);
			stream.Flush(true);
		}
		written?.Invoke(file);
		if (!FileReplace.Patiently(() => File.ReadAllBytes(file)).AsSpan().SequenceEqual(content))
		{
			throw new IOException(L.SwitchBackupMismatch(name));
		}
		return new Item(name, content.Length, Convert.ToHexStringLower(SHA256.HashData(content)));
	}

	/// <summary>
	/// 只留最近几份，清掉没写完的。清理失败只记日志：新备份已经写好了。
	/// 系统时间往回拨过时，刚写的 <paramref name="newest"/> 会排在后面，不能把它当成最旧的清掉。
	/// </summary>
	static void Trim(string newest)
	{
		foreach (var old in List().Where(entry => entry.Folder != newest).Skip(MaxCount - 1))
		{
			TryDelete(old.Folder);
		}
		foreach (var partial in Directory.GetDirectories(Root, "*" + Suffix + PartialSuffix))
		{
			TryDelete(partial);
		}
	}

	/// <summary>
	/// 用户自己装安装包换过来的，在第一次保存之前补一份，直接抄磁盘上的配置。点按钮换过来的，那边已经备份过。补不上不影响启动。
	/// </summary>
	/// <param name="lastRun">配置里上次运行的版本。</param>
	public static void KeepOnArrival(string? lastRun)
	{
		if (Editions.ParseNumber(lastRun) is not { } last || Editions.Of(last) == Editions.Mine)
		{
			return;
		}
		try
		{
			if (List().FirstOrDefault() is { To: Editions.Mine } latest && latest.FromVersion == lastRun)
			{
				return;
			}
			Log.Info($"上次运行的是 {lastRun}，没有对应的换版本备份，现在补一份");
			Create(FileReplace.Patiently(() => File.ReadAllBytes(AppPaths.SettingsFile)), Editions.Of(last), lastRun!, Editions.Mine, Updater.CurrentVersion.ToString(3));
		}
		catch (Exception ex)
		{
			Log.Warn("补换版本备份失败", ex);
		}
	}

	/// <summary>
	/// 全部换版本备份，新的在前。
	/// </summary>
	public static List<Entry> List()
	{
		return Directory.Exists(Root)
				? Directory.GetDirectories(Root, "*" + Suffix).Select(Load).OfType<Entry>().OrderByDescending(entry => entry.Time).ToList()
				: [];
	}

	/// <summary>
	/// 读出一份备份的说明，不是换版本备份、说明不完整的返回 null。
	/// </summary>
	static Entry? Load(string folder)
	{
		var name = Path.GetFileName(folder);
		if (!name.EndsWith(Suffix, StringComparison.Ordinal)
				|| !DateTime.TryParseExact(name[..^Suffix.Length], TimeFormat, CultureInfo.InvariantCulture, DateTimeStyles.None, out var time))
		{
			return null;
		}
		try
		{
			return ReadManifest(folder, time);
		}
		catch (Exception ex) when (ex is IOException or UnauthorizedAccessException or JsonException or InvalidDataException)
		{
			Log.Warn($"换版本备份读不出来，不列出：{folder}", ex);
			return null;
		}
	}

	static Entry ReadManifest(string folder, DateTime time)
	{
		var file = new FileInfo(Path.Combine(folder, ManifestName));
		if (!file.Exists || file.Length > MaxManifestBytes)
		{
			throw new InvalidDataException("没有 switch.json，或者它大得不像话");
		}
		var manifest = JsonSerializer.Deserialize<Manifest>(File.ReadAllBytes(file.FullName), Options);
		if (manifest is not { Format: Format, Files: { } files } || Editions.FromCode(manifest.From) is not { } from || Editions.FromCode(manifest.To) is not { } to
				|| Editions.ParseNumber(manifest.FromVersion) == null || Editions.ParseNumber(manifest.ToVersion) == null
				|| files.Any(item => item is not { Name.Length: > 0, Sha256.Length: 64 } || Path.GetFileName(item.Name) != item.Name)
				|| !files.Any(item => item.Name == AppPaths.SettingsFileName))
		{
			throw new InvalidDataException("switch.json 的内容不对");
		}
		return new Entry(folder, time, from, manifest.FromVersion!, to, manifest.ToVersion!, files);
	}

	public static void Delete(Entry entry) => TryDelete(entry.Folder);

	static void TryDelete(string folder)
	{
		try
		{
			if (Directory.Exists(folder))
			{
				FileReplace.Patiently(() => Directory.Delete(folder, true));
			}
		}
		catch (Exception ex) when (ex is IOException or UnauthorizedAccessException)
		{
			Log.Warn($"删除换版本备份失败：{folder}", ex);
		}
	}

	/// <summary>
	/// 按 switch.json 核对每个文件并读进内存，有一个不对就抛出异常。
	/// </summary>
	public static Content Read(Entry entry)
	{
		var files = ReadFiles(entry);
		return new Content(SettingsStore.Parse(files[AppPaths.SettingsFileName]), files);
	}

	static Dictionary<string, byte[]> ReadFiles(Entry entry)
	{
		var files = new Dictionary<string, byte[]>();
		foreach (var item in entry.Files)
		{
			var content = FileReplace.Patiently(() => File.ReadAllBytes(Path.Combine(entry.Folder, item.Name)));
			if (content.Length != item.Size || !string.Equals(Convert.ToHexString(SHA256.HashData(content)), item.Sha256, StringComparison.OrdinalIgnoreCase))
			{
				throw new InvalidDataException(L.SwitchBackupDamaged(item.Name));
			}
			files[item.Name] = content;
		}
		return files;
	}

	/// <summary>
	/// 恢复配置以外的文件，要在本程序保存好、不再写这些文件以后调用。分类表和现在的不同就换成备份里的，原来的留作 .bak。
	/// 一个文件放不回去只记日志，不影响别的。
	/// </summary>
	public static void RestoreOthers(Content content)
	{
		foreach (var (name, bytes) in content.Files)
		{
			bool replaces = name == CategoriesName;
			if (!replaces && !KeptFiles.Contains(name))
			{
				continue;
			}
			var file = Path.Combine(AppPaths.DataDir, name);
			try
			{
				if (File.Exists(file) && (!replaces || File.ReadAllBytes(file).AsSpan().SequenceEqual(bytes)))
				{
					continue;
				}
				var temp = file + ".tmp";
				File.WriteAllBytes(temp, bytes);
				FileReplace.Over(temp, file, replaces ? file + ".bak" : null);
				Log.Info($"从换版本备份放回了 {name}");
			}
			catch (Exception ex) when (ex is IOException or UnauthorizedAccessException)
			{
				Log.Warn($"从换版本备份放回 {name} 失败", ex);
			}
		}
	}
}
