// 用 WPF 版自己的代码导出对照数据。Rust 版读这些文件做单元测试，证明两边的配置格式和匹配规则一致。
// 用法（在仓库根目录，输出文件夹自己定）：
//   dotnet build src/MyDesktop -o <输出>/wpf
//   dotnet run --project prototypes/rust-desktop/fixtures/export -- <输出>/wpf/MyDesktop.dll prototypes/rust-desktop/fixtures

using System.Collections;
using System.IO;
using System.Reflection;
using System.Text.Encodings.Web;
using System.Text.Json;
using System.Text.Json.Serialization;

const BindingFlags Any = BindingFlags.Public | BindingFlags.NonPublic | BindingFlags.Static | BindingFlags.Instance;
var app = Assembly.LoadFrom(Path.GetFullPath(args[0]));
var folder = args[1];
Type T(string name) => app.GetType("MyDesktop." + name, true)!;
var language = T("Core.UiLanguage");
T("Core.L").GetMethod("Init", Any)!.Invoke(null, [Enum.Parse(language, "Chinese")]);
var store = T("Services.SettingsStore");
void Save(object settings, string name) => store.GetMethod("SaveTo", Any)!.Invoke(null, [settings, Path.Combine(folder, name)]);

if (args.Length > 2)
{
	// 反过来：读 Rust 版写的配置，再用 WPF 版写出来，用来核对它读得懂。
	Save(store.GetMethod("ReadFrom", Any)!.Invoke(null, [args[2]])!, args[3]);
	return;
}

Save(Activator.CreateInstance(T("Models.AppSettings"))!, "settings-default.json");

// 每个能写的属性都填一个和默认不同的值，漏掉任何一项都会在对照时发现。
int turn = 0;
var full = Fill(T("Models.AppSettings"), 0);
Save(full, "settings-full.json");

object Fill(Type type, int depth)
{
	var target = Activator.CreateInstance(type)!;
	foreach (var property in type.GetProperties())
	{
		var ignored = property.GetCustomAttribute<JsonIgnoreAttribute>();
		bool legacy = property.Name.StartsWith("Legacy") || ignored?.Condition == JsonIgnoreCondition.Always;
		if (!property.CanWrite || legacy || property.Name is "Version")
		{
			continue;
		}
		if (Sample(property.PropertyType, property.GetValue(target), depth) is object value)
		{
			property.SetValue(target, value);
		}
	}
	return target;
}

object? Sample(Type type, object? current, int depth)
{
	turn++;
	type = Nullable.GetUnderlyingType(type) ?? type;
	if (type == typeof(bool))
	{
		return !(current as bool? ?? false);
	}
	if (type == typeof(string))
	{
		return $"文字 {turn} \"\\/<&'";
	}
	if (type == typeof(int))
	{
		return 1000 + turn;
	}
	if (type == typeof(double))
	{
		return turn + 0.125;
	}
	if (type == typeof(Guid))
	{
		return new Guid(turn, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11);
	}
	if (type == typeof(DateTime))
	{
		return new DateTime(2026, 12, 27, 10, 20, 30, DateTimeKind.Utc).AddMinutes(turn);
	}
	if (type.IsEnum)
	{
		var values = Enum.GetValues(type);
		var value = values.GetValue(values.Length - 1)!;
		// 液态玻璃不直接保存，见 Effect。
		return value.ToString() == "LiquidGlass" ? Enum.Parse(type, "Blur") : value;
	}
	if (type.Name == "GlassStyle")
	{
		return ((Array)type.GetField("Presets", Any)!.GetValue(null)!).GetValue(1 + turn % 7);
	}
	if (type.Name == "GlassQuality")
	{
		return ((Array)type.GetField("Levels", Any)!.GetValue(null)!).GetValue(3);
	}
	if (type.IsGenericType && typeof(IDictionary).IsAssignableFrom(type))
	{
		var map = (IDictionary)Activator.CreateInstance(type)!;
		var types = type.GetGenericArguments();
		for (int i = 0; i < 2; i++)
		{
			map[Sample(types[0], null, depth + 1)!] = Sample(types[1], null, depth + 1);
		}
		return map;
	}
	if (type.IsGenericType && typeof(IList).IsAssignableFrom(type))
	{
		var list = (IList)Activator.CreateInstance(type)!;
		for (int i = 0; i < 2; i++)
		{
			list.Add(Sample(type.GetGenericArguments()[0], null, depth + 1));
		}
		return list;
	}
	// 位置记录没有无参构造函数。
	if (type.GetConstructor(Type.EmptyTypes) == null)
	{
		var constructor = type.GetConstructors().First(c => c.GetParameters().Length > 1);
		return constructor.Invoke(constructor.GetParameters().Select(p => Sample(p.ParameterType, null, depth + 1)).ToArray());
	}
	return Fill(type, depth + 1);
}

// 名称、目标和扩展名的匹配结果，写成一张表。
var rule = T("Models.OrganizeRule");
bool Match(string method, string pattern, string value) => (bool)rule.GetMethod(method, Any)!.Invoke(null, [pattern, value])!;
string[] patterns =
[
	"报告", "REPORT", "*.txt", "re?ort*", "*", "?", "a*b*c", "*.tar.gz", @"D:\Games\*", @"D:\\Games\\*", @"Games\a", "steam://*", "Code.exe", "*Code*.exe", "code", "a.b", "*.", ".git*",
	"x\\*y", "ä*", "",
];
string[] values =
[
	@"C:\桌面\年度报告.docx", @"C:\x\report.txt", @"C:\x\Reports", @"C:\x\aXbYc.txt", @"C:\x\abc", @"C:\x\backup.tar.gz", @"D:\Games\a\b.exe", @"d:\games\A.EXE", "steam://rungameid/570",
	@"C:\Program Files\Microsoft VS Code\Code.exe", @"C:\x\VSCodium.exe", @"C:\x\a.b", @"C:\x\.gitignore", @"C:\x\Ähre.txt", @"C:\Tools\", @"C:\x\x*y",
];
var matches = new List<object[]>();
foreach (var pattern in patterns.Where(p => p.Length > 0))
{
	foreach (var value in values)
	{
		matches.Add([pattern, value, Match("NameMatches", pattern, value), Match("TargetMatches", pattern, value)]);
	}
}
var lines = matches.Select(m => "\t" + JsonSerializer.Serialize(m, new JsonSerializerOptions { Encoder = JavaScriptEncoder.UnsafeRelaxedJsonEscaping }));
File.WriteAllText(Path.Combine(folder, "matches.json"), "[\n" + string.Join(",\n", lines) + "\n]\n");
