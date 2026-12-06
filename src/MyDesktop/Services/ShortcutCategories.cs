using System.Text;
using System.Text.Encodings.Web;
using System.Text.Json;
using MyDesktop.Core;
using MyDesktop.Models;

namespace MyDesktop.Services;

/// <summary>
/// 快捷方式分类表：数据目录的 shortcut-categories.json，类别 → 目标程序列表，用户可以直接编辑。
/// 文件不存在时写入内置的分类表（OrganizeRule.BuiltInShortcutCategories）；按修改时间缓存，改完保存后下次整理就生效。
/// 中英两种写法「生成时对齐，匹配时精确」：整理时只按规则里的类别名精确查表，不做别名；
/// 生成分类表时各内置类别用规则引用到的写法，新建默认规则时用表里实际有的写法，两边对得上。
/// </summary>
internal static class ShortcutCategories
{
	static readonly JsonSerializerOptions ReadOptions = new()
	{
		ReadCommentHandling = JsonCommentHandling.Skip,
		AllowTrailingCommas = true,
	};

	static readonly JsonSerializerOptions WriteOptions = new()
	{
		WriteIndented = true,
		Encoder = JavaScriptEncoder.UnsafeRelaxedJsonEscaping,
	};

	static Dictionary<string, List<string>> _table = new(StringComparer.OrdinalIgnoreCase);

	static DateTime? _loadedTime;

	public static string FilePath => Path.Combine(AppPaths.DataDir, "shortcut-categories.json");

	/// <summary>
	/// 上次读分类表出的错（文件格式不对等），读成功后清空；出错时按类别的规则都匹配不到，一键整理前据此提示用户。
	/// </summary>
	public static string? LastError { get; private set; }

	/// <summary>
	/// 某个类别的程序列表，没有这个类别（或分类表读不出来）时为空。只查已经读进来的表，整理前先调用 Load。
	/// </summary>
	public static IReadOnlyList<string> Patterns(string category)
	{
		return _table.TryGetValue(category, out var list) ? list : [];
	}

	/// <summary>
	/// 按规则整理之前调用：文件不存在就按这些规则生成（见 EnsureFile），再读进来（没改过就用缓存）。
	/// </summary>
	public static void Load(IReadOnlyCollection<OrganizeRule> rules)
	{
		EnsureFile(rules);
		Refresh();
	}

	/// <summary>
	/// 分类表里的类别名，按文件里的顺序；文件不存在时先按这些规则生成。
	/// </summary>
	public static IReadOnlyList<string> Names(IReadOnlyCollection<OrganizeRule> rules)
	{
		Load(rules);
		return _table.Keys.ToList();
	}

	/// <summary>
	/// 规则用到、分类表里却没有的类别（恢复了旧备份、改过分类表等），按规则顺序去重；分类表读不出来时不算（另有 LastError 提示）。
	/// </summary>
	public static List<string> MissingCategories(IReadOnlyCollection<OrganizeRule> rules)
	{
		Load(rules);
		if (LastError != null)
		{
			return [];
		}
		return rules.Select(r => r.ShortcutCategory.Trim())
				.Where(c => c.Length > 0 && !_table.ContainsKey(c))
				.Distinct(StringComparer.OrdinalIgnoreCase)
				.ToList();
	}

	/// <summary>
	/// 类别名填了、分类表存在且读得出来、表里却没有这个类别时为 true，给整理规则页逐条提示用。
	/// 分类表不存在时不建表、不算缺：第一次整理时按规则生成，写法自然对得上；读不出来时也不算（整理前另有提示）。
	/// </summary>
	public static bool IsMissing(string category)
	{
		var name = category.Trim();
		if (name.Length == 0 || !File.Exists(FilePath))
		{
			return false;
		}
		Refresh();
		return LastError == null && !_table.ContainsKey(name);
	}

	/// <summary>
	/// 规则同时用到同一个内置类别中英两种写法的那些类别，写成「游戏 / Games」：分类表丢了重建时没法确定用哪种写法。
	/// </summary>
	public static List<string> AmbiguousCategories(IReadOnlyCollection<OrganizeRule> rules)
	{
		var used = UsedCategories(rules);
		return OrganizeRule.BuiltInShortcutCategories
				.Where(c => used.Contains(c.Chinese) && used.Contains(c.English))
				.Select(c => $"{c.Chinese} / {c.English}")
				.ToList();
	}

	/// <summary>
	/// 新建默认规则（新装第一次启动、恢复默认规则、升级补规则）时用哪些类别名：
	/// 分类表存在就用表里实际有的内置类别，同一类两种写法都在就各一条，按表里的顺序，两种都没有就不建；
	/// 分类表不存在就用 whenMissing 这种语言的写法（这里不建表，第一次整理时再按规则生成，写法自然对得上）。
	/// 分类表读不出来时抛 InvalidDataException（消息可以直接给用户看），调用方不要替换原有规则。
	/// </summary>
	public static List<string> DefaultRuleCategories(UiLanguage whenMissing)
	{
		if (!File.Exists(FilePath))
		{
			return OrganizeRule.BuiltInShortcutCategories.Select(c => c.NameFor(whenMissing)).ToList();
		}
		Refresh();
		if (LastError is string error)
		{
			throw new InvalidDataException(L.CategoryTableUnreadable(FilePath, error));
		}
		return _table.Keys.Where(name => OrganizeRule.BuiltInShortcutCategories.Any(c => c.HasName(name))).ToList();
	}

	/// <summary>
	/// 文件不存在就写入内置的分类表，返回文件路径；给「编辑分类表」和整理前读表用。
	/// </summary>
	/// <param name="rules">现有的整理规则：内置类别按它们引用到的写法写。</param>
	public static string EnsureFile(IReadOnlyCollection<OrganizeRule> rules)
	{
		var file = FilePath;
		if (!File.Exists(file))
		{
			WriteDefaults(file, rules);
		}
		return file;
	}

	static HashSet<string> UsedCategories(IReadOnlyCollection<OrganizeRule> rules)
	{
		return rules.Select(r => r.ShortcutCategory.Trim()).Where(c => c.Length > 0).ToHashSet(StringComparer.OrdinalIgnoreCase);
	}

	static void Refresh()
	{
		var file = FilePath;
		var modified = File.GetLastWriteTimeUtc(file);
		if (_loadedTime == modified)
		{
			return;
		}
		_loadedTime = modified;
		try
		{
			var parsed = JsonSerializer.Deserialize<Dictionary<string, List<string>>>(File.ReadAllText(file), ReadOptions)
					?? throw new JsonException(L.CategoryTableEmpty);
			_table = new Dictionary<string, List<string>>(StringComparer.OrdinalIgnoreCase);
			foreach (var (name, patterns) in parsed)
			{
				_table[name.Trim()] = patterns.Select(p => p.Trim()).Where(p => p.Length > 0).ToList();
			}
			LastError = null;
			Log.Info($"已读取快捷方式分类表：{_table.Count} 个类别，{_table.Values.Sum(l => l.Count)} 个程序");
		}
		catch (Exception ex)
		{
			_table = new Dictionary<string, List<string>>(StringComparer.OrdinalIgnoreCase);
			LastError = ex.Message;
			Log.Warn($"快捷方式分类表格式有误，按类别的整理规则不生效：{file}", ex);
		}
	}

	/// <summary>
	/// 写入内置的分类表：各内置类别用规则引用到的写法（规则里是「游戏」就写「游戏」，是「Games」就写「Games」），都没引用就用当前界面语言；
	/// 规则两种写法都用了的类别不写，不猜丢掉的是哪一份程序列表，一键整理前会提示用户自己加回去。文件开头的说明用当前界面语言。
	/// </summary>
	static void WriteDefaults(string file, IReadOnlyCollection<OrganizeRule> rules)
	{
		var used = UsedCategories(rules);
		var table = new Dictionary<string, string[]>();
		foreach (var category in OrganizeRule.BuiltInShortcutCategories)
		{
			bool chinese = used.Contains(category.Chinese);
			bool english = used.Contains(category.English);
			if (chinese && english)
			{
				Log.Warn($"生成快捷方式分类表：规则同时用了「{category.Chinese}」和「{category.English}」，不写这个类别，等用户自己加");
				continue;
			}
			var name = chinese ? category.Chinese : english ? category.English : category.NameFor(L.Current);
			table[name] = category.Patterns;
		}
		var builder = new StringBuilder();
		foreach (var line in L.CategoryFileHeader)
		{
			builder.AppendLine(line);
		}
		builder.Append(JsonSerializer.Serialize(table, WriteOptions));
		builder.AppendLine();
		Directory.CreateDirectory(Path.GetDirectoryName(file)!);
		File.WriteAllText(file, builder.ToString().Replace("\r\n", "\n"), new UTF8Encoding(false));
		Log.Info($"已写入内置的快捷方式分类表：{file}，类别 {string.Join("、", table.Keys)}");
	}
}
