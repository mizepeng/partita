using System.Reflection;
using System.Text.Encodings.Web;
using System.Text.Json;
using System.Text.Json.Nodes;
using System.Text.Json.Serialization.Metadata;
using MyDesktop.Core;
using MyDesktop.Models;
using MyDesktop.Services;

namespace MyDesktop.Tests;

/// <summary>
/// 经典版和 Rust 版来回读写 settings.json 的后台测试，约定见 docs/dev/requirements/20270101-rust-release/contract.md 第 7 节。
/// 只读写参数指定的临时目录，不建窗口，不接管桌面。由 Test-SettingsRoundTrip.ps1 编译运行，分两步：
/// classic 单独核对经典版，并准备好给 Rust 版读的文件；both 核对 Rust 版写回来的。
/// </summary>
internal static class SettingsRoundTripChecks
{
	const string LaterField = "另一版加的设置";
	const string LaterOption = "以后才有的选项";

	/// <summary>
	/// 约定里每一层都要保留不认识的字段。加了新的一层就在这里补上，免得漏查。
	/// </summary>
	static readonly string[] Layers =
	[
		"", "CustomOverlayHandlers[]", "Fences[]", "Fences[].BoundsByDpi{}", "Fences[].FreeCells[]", "Fences[].GlassMaterial", "Fences[].LayoutByDisplay{}", "Fences[].Smart",
		"GlassLibrary{}", "GlassMaterial", "GlassQuality", "Groups[]", "PrivacyAreas", "PrivacyAreas.DesktopFences", "PrivacyAreas.DesktopIcons", "PrivacyAreas.PortalFences",
		"PrivacyAreas.SmartFences", "Rules[]",
	];

	static readonly JsonSerializerOptions Options = (JsonSerializerOptions)typeof(SettingsStore).GetField("Options", BindingFlags.Static | BindingFlags.NonPublic)!.GetValue(null)!;
	static readonly JsonSerializerOptions Readable = new() { WriteIndented = true, Encoder = JavaScriptEncoder.UnsafeRelaxedJsonEscaping };
	static readonly List<string> Lines = [];
	static int _failed;
	static int _waiting;
	static string _work = "";

	static string Cases => Path.Combine(_work, "cases");

	static string Classic => Path.Combine(_work, "classic");

	static string Rust => Path.Combine(_work, "rust");

	static int Main(string[] args)
	{
		if (args is not [var mode, var work, var fixture, var report] || !Directory.Exists(work))
		{
			return 2;
		}
		_work = work;
		Log.Init(work);
		L.Init(UiLanguage.Chinese);
		try
		{
			if (mode == "classic")
			{
				Prepare(JsonNode.Parse(File.ReadAllText(fixture))!.AsObject());
			}
			else
			{
				CompareBoth();
			}
		}
		catch (Exception ex)
		{
			Check(false, $"意外的异常：{ex}");
		}
		Lines.Add((_failed == 0 ? "没有不符的" : $"不符 {_failed} 项") + (_waiting == 0 ? string.Empty : $"，等 Rust 一侧补上 {_waiting} 项"));
		File.WriteAllLines(report, Lines);
		return _failed > 0 ? 1 : _waiting > 0 ? 3 : 0;
	}

	static void Check(bool passed, string what)
	{
		Lines.Add($"{(passed ? "通过" : "不符")}：{what}");
		if (!passed)
		{
			_failed++;
		}
	}

	#region 经典版单独核对

	static void Prepare(JsonObject full)
	{
		foreach (var folder in new[] { Cases, Classic, Rust })
		{
			Directory.CreateDirectory(folder);
		}
		Lines.Add("== 经典版读进来再写出去");
		Rewrites("full", full, "每一项都和默认不同的配置");
		Rewrites("defaults", Parse(Write(new AppSettings())), "默认配置");
		Rewrites("paired", Paired(), "旧选项配新字段");

		var decorated = full.DeepClone().AsObject();
		var layers = Nodes(decorated, typeof(AppSettings), "").ToList();
		var paths = layers.Select(n => n.Path).Distinct().Order(StringComparer.Ordinal).ToList();
		Check(paths.SequenceEqual(Layers.Order(StringComparer.Ordinal)), $"查到的层和约定一致：{string.Join('、', paths.Except(Layers).Concat(Layers.Except(paths)))}");
		foreach (var (node, _, _) in layers)
		{
			node[LaterField] = new JsonObject { ["数字"] = new JsonArray(1, 2.5, null), ["文字"] = "\"引号\"、换行\n" };
		}
		Rewrites("unknown-fields", decorated, "每一层都有不认识的字段");

		var options = new List<string>();
		foreach (var (what, value) in new (string, JsonNode)[] { ("名称", LaterOption), ("编号", 4321), ("空值", null!), ("别的类型", new JsonObject { ["A"] = 1 }) })
		{
			var odd = full.DeepClone().AsObject();
			options.Clear();
			foreach (var (node, type, path) in Nodes(odd, typeof(AppSettings), "").ToList())
			{
				foreach (var property in Choices(type).Where(p => node.ContainsKey(p.Name)))
				{
					// 可以不设的选项写空值就是不设，本来就认识
					if (value is null && Nullable.GetUnderlyingType(property.PropertyType) != null)
					{
						continue;
					}
					node[property.Name] = value?.DeepClone();
					options.Add(Join(path, property.Name));
				}
			}
			Rewrites(value?.ToString() == LaterOption ? "unknown-options" : $"odd-{what}", odd, $"不认识的选项值写成{what}（{options.Distinct().Count()} 种选项）");
		}
		ReplacesChanged(full);
		KeepsCopies(decorated);
		TreatsGlass();
	}

	/// <summary>
	/// 存一份原样的给后面比较，再核对经典版写出来的和它一样。
	/// </summary>
	static void Rewrites(string name, JsonObject content, string what)
	{
		var source = Path.Combine(Cases, name + ".json");
		File.WriteAllText(source, content.ToJsonString(Readable));
		try
		{
			var written = Write(SettingsStore.ReadFrom(source));
			File.WriteAllText(Path.Combine(Classic, name + ".json"), written);
			Same(content, Parse(written), what);
		}
		catch (Exception ex) when (ex is InvalidDataException or InvalidOperationException)
		{
			Check(false, $"{what}，读不了：{ex.Message}{ex.InnerException?.Message}");
		}
	}

	/// <summary>
	/// 现有的「旧选项写一个旧版认识的值，新字段记真正的选择」。
	/// </summary>
	static JsonObject Paired()
	{
		var settings = new AppSettings { DefaultEffect = BackgroundEffect.LiquidGlass, PreviewTool = PreviewProvider.BuiltIn, DefaultIconSizeDip = 41 };
		settings.Fences.Add(new FenceSettings { Effect = BackgroundEffect.LiquidGlass, GlassMaterial = GlassStyle.Presets[3], IconSizeDip = 27 });
		settings.Fences.Add(new FenceSettings { Effect = BackgroundEffect.Blur });
		var content = Parse(Write(settings));
		Check((string?)content["DefaultBackground"] == "Blur" && (bool?)content["DefaultGlass"] == true && (string?)content["PreviewTool"] == "None"
				&& (bool?)content["UseBuiltInPreview"] == true && (string?)content["Fences"]![0]!["Background"] == "Blur", "新选项存成旧版认识的值加新字段");
		return content;
	}

	/// <summary>
	/// 用户在这一版里改过的选项，写这一版的值，原来不认识的值不再留。
	/// </summary>
	static void ReplacesChanged(JsonObject full)
	{
		Lines.Add("== 改过的选项");
		var odd = full.DeepClone().AsObject();
		foreach (var name in new[] { "DefaultBackground", "DefaultIconSize", "PreviewTool", "TabAlignment", "PrivacyReveal" })
		{
			odd[name] = LaterOption;
		}
		// 这两个字段只在 PreviewTool 写着 None 时有效，样本里都打开了
		odd.Remove("UseBuiltInPreview");
		odd.Remove("UsePulsePreview");
		var fence = odd["Fences"]![0]!.AsObject();
		foreach (var name in new[] { "Background", "IconSize", "SortBy", "View", "RollEdge" })
		{
			fence[name] = LaterOption;
		}
		var settings = Read(odd);
		Check(settings.DefaultBackground == BackgroundEffect.Blur && settings.PreviewTool == PreviewProvider.None && settings.TabAlignment == TabAlignment.Left
				&& settings.Fences[0].Background == null && settings.Fences[0].SortBy == SortField.Name, "不认识的值按没有写处理");
		settings.DefaultEffect = BackgroundEffect.LiquidGlass;
		settings.PreviewTool = PreviewProvider.BuiltIn;
		settings.TabAlignment = TabAlignment.Right;
		settings.Fences[0].Effect = BackgroundEffect.LiquidGlass;
		settings.Fences[0].SortBy = SortField.Size;
		var text = Write(settings);
		var written = Parse(text);
		var first = written["Fences"]![0]!;
		Check((string?)written["DefaultBackground"] == "Blur" && (bool?)written["DefaultGlass"] == true && (string?)written["PreviewTool"] == "None"
				&& (string?)written["TabAlignment"] == "Right" && (string?)first["Background"] == "Blur" && (string?)first["SortBy"] == "Size", "改过的写这一版的值");
		Check(new[] { "DefaultIconSize", "PrivacyReveal" }.All(n => (string?)written[n] == LaterOption)
				&& new[] { "IconSize", "View", "RollEdge" }.All(n => (string?)first[n] == LaterOption), "没改过的照旧留着原来的值");
		settings.TabAlignment = TabAlignment.Left;
		Check((string?)Parse(Write(settings))["TabAlignment"] == "Left", "改过以后再改回来，也不会变成原来不认识的值");
	}

	/// <summary>
	/// 程序里复制、重建一层的地方都要带上不认识的字段。
	/// </summary>
	static void KeepsCopies(JsonObject decorated)
	{
		Lines.Add("== 复制一份");
		var settings = Read(decorated);
		Check(settings.PrivacyAreas.Clone() is { Unknown.Count: 1, DesktopFences.Unknown.Count: 1, SmartFences.Unknown.Count: 1 }, "隐私区域");
		Check(settings.Fences[0].Smart!.Clone().Unknown?.Count == 1, "智能分区的条件");
		Check((settings.GlassQuality with { Fps = 30 }).Unknown?.Count == 1 && settings.GlassQuality.Validated().Unknown?.Count == 1, "画质");
		Check(GlassStyle.Parameters[0].Change(settings.GlassMaterial, 40).Unknown?.Count == 1, "材质");
	}

	static void TreatsGlass()
	{
		Lines.Add("== 材质和画质");
		var preset = GlassStyle.Presets[5];
		var text = JsonSerializer.Serialize(preset, Options);
		var later = Parse(text);
		later[LaterField] = 1;
		var style = later.Deserialize<GlassStyle>(Options)!;
		Check(style == preset && style.GetHashCode() == preset.GetHashCode() && GlassStyle.Match(style) == 5, "多了不认识的参数，照样认得出是哪个预设");
		var quality = JsonNode.Parse(JsonSerializer.Serialize(GlassQuality.Levels[2], Options))!.AsObject();
		quality[LaterField] = 1;
		Check(quality.Deserialize<GlassQuality>(Options) == GlassQuality.Levels[2], "画质也一样");
		Check(!Throws(() => GlassStyleConverter.Parse(JsonDocument.Parse(text).RootElement, true)), "预设文件能导入");
		Check(Throws(() => GlassStyleConverter.Parse(JsonDocument.Parse(later.ToJsonString()).RootElement, true)), "预设文件里有不认识的参数照旧不导入");
		later["Refraction"] = 9000;
		var wide = later.Deserialize<GlassStyle>(Options)!;
		Check(wide.Refraction == GlassStyle.Standard.Refraction && (int?)Parse(JsonSerializer.Serialize(wide, Options))["Refraction"] == 9000, "超出范围的参数用默认值，原来的留着");
		Check((int?)Parse(JsonSerializer.Serialize(wide with { Refraction = 20 }, Options))["Refraction"] == 20, "改过就写新的");
	}

	static bool Throws(Action action)
	{
		try
		{
			action();
			return false;
		}
		catch (InvalidDataException)
		{
			return true;
		}
	}

	#endregion

	#region 和 Rust 版来回

	/// <summary>
	/// Rust 版读经典版写的，写回来，再由经典版读一遍。Rust 一侧做没做到单独记，不算经典版的错。
	/// </summary>
	static void CompareBoth()
	{
		foreach (var source in Directory.GetFiles(Cases, "*.json").Order(StringComparer.Ordinal))
		{
			var name = Path.GetFileNameWithoutExtension(source);
			Lines.Add($"== {name}");
			var written = Path.Combine(Rust, name + ".json");
			if (!File.Exists(written))
			{
				var reason = Path.ChangeExtension(written, ".error");
				Wait($"Rust 版读不了整份配置：{(File.Exists(reason) ? File.ReadAllText(reason) : "没有写出文件")}");
				continue;
			}
			var original = Parse(File.ReadAllText(source));
			var theirs = Parse(File.ReadAllText(written));
			var lost = Differences(original, theirs, "").ToList();
			// 没有不认识的内容时，现在就该完全一样
			if (name is "full" or "defaults" or "paired")
			{
				Check(lost.Count == 0, $"经典版写的，Rust 版写回来一样{Describe(lost)}");
			}
			else
			{
				foreach (var layer in lost.Select(Generic).Distinct().Order(StringComparer.Ordinal))
				{
					Wait($"Rust 版写回来时不一样：{layer}");
				}
				if (lost.Count == 0)
				{
					Check(true, "Rust 版写回来一样");
				}
			}
			Same(theirs, Parse(Write(SettingsStore.ReadFrom(written))), "Rust 版写的，经典版写回来一样");
		}
	}

	static void Wait(string what)
	{
		Lines.Add($"待补：{what}");
		_waiting++;
	}

	#endregion

	#region 比较

	static JsonObject Parse(string text) => JsonNode.Parse(text)!.AsObject();

	static string Write(AppSettings settings)
	{
		var file = Path.Combine(_work, "written.json");
		SettingsStore.SaveTo(settings, file);
		return File.ReadAllText(file);
	}

	static AppSettings Read(JsonObject content)
	{
		var file = Path.Combine(_work, "read.json");
		File.WriteAllText(file, content.ToJsonString());
		return SettingsStore.ReadFrom(file);
	}

	static string Join(string path, string name) => path.Length == 0 ? name : $"{path}.{name}";

	/// <summary>
	/// 按模型走一遍，找出配置里的每一层。List 的路径写 []，字典写 {}。
	/// </summary>
	static IEnumerable<(JsonObject Node, Type Type, string Path)> Nodes(JsonNode? node, Type type, string path)
	{
		if (node is JsonArray array && type.IsGenericType)
		{
			foreach (var found in array.SelectMany(item => Nodes(item, type.GetGenericArguments()[0], path + "[]")))
			{
				yield return found;
			}
		}
		else if (node is JsonObject map && type.IsGenericType && type.GetGenericTypeDefinition() == typeof(Dictionary<,>))
		{
			foreach (var found in map.SelectMany(pair => Nodes(pair.Value, type.GetGenericArguments()[1], path + "{}")))
			{
				yield return found;
			}
		}
		else if (node is JsonObject layer && (type.IsAssignableTo(typeof(SettingsNode)) || type.IsAssignableTo(typeof(SettingsRecord))))
		{
			yield return (layer, type, path);
			foreach (var found in Options.GetTypeInfo(type).Properties.Where(p => !p.IsExtensionData && layer.ContainsKey(p.Name))
					.SelectMany(p => Nodes(layer[p.Name], p.PropertyType, Join(path, p.Name))))
			{
				yield return found;
			}
		}
	}

	static IEnumerable<JsonPropertyInfo> Choices(Type type) => Options.GetTypeInfo(type).Properties
			.Where(p => (Nullable.GetUnderlyingType(p.PropertyType) ?? p.PropertyType).IsEnum);

	static void Same(JsonObject expected, JsonObject actual, string what)
	{
		var different = Differences(expected, actual, "").ToList();
		Check(different.Count == 0, what + Describe(different));
	}

	static string Describe(List<string> different) => different.Count == 0 ? string.Empty : $"，不同的有 {different.Count} 处：{string.Join('、', different.Take(12))}";

	/// <summary>
	/// 去掉路径里的序号和键，同一层只说一次。
	/// </summary>
	static string Generic(string path) => System.Text.RegularExpressions.Regex.Replace(
			System.Text.RegularExpressions.Regex.Replace(path, @"\[[^\]]*\]", "[]"), @"\b(BoundsByDpi|LayoutByDisplay|GlassLibrary)\..+\.", "$1{}.");

	/// <summary>
	/// 数字按大小比，6 和 6.0 一样；两边各自少了的都算。
	/// </summary>
	static IEnumerable<string> Differences(JsonNode? expected, JsonNode? actual, string path)
	{
		switch (expected, actual)
		{
			case (JsonObject left, JsonObject right):
				return left.Select(p => p.Key).Union(right.Select(p => p.Key))
						.SelectMany(key => left.ContainsKey(key) && right.ContainsKey(key) ? Differences(left[key], right[key], Join(path, key)) : [Join(path, key)]);
			case (JsonArray left, JsonArray right) when left.Count == right.Count:
				return Enumerable.Range(0, left.Count).SelectMany(i => Differences(left[i], right[i], $"{path}[{i}]"));
			case (JsonValue left, JsonValue right) when left.GetValueKind() == JsonValueKind.Number && right.GetValueKind() == JsonValueKind.Number:
				return left.Deserialize<double>() == right.Deserialize<double>() ? [] : [path];
			default:
				return JsonNode.DeepEquals(expected, actual) ? [] : [path];
		}
	}

	#endregion
}
