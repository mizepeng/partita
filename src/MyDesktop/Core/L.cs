using System.Globalization;
using MyDesktop.Models;

namespace MyDesktop.Core;

/// <summary>
/// 界面实际显示的语言（由设置、系统语言和 --lang 定下，见 L.Resolve）。
/// </summary>
internal enum UiLanguage
{
	Chinese,
	English,
	/// <summary>
	/// 伪本地化（--lang pseudo）：英文加长约 35% 并加方括号，用来查截断和漏改的中文，只供开发测试。
	/// </summary>
	Pseudo,
}

/// <summary>
/// 界面文字的中英双语表：每条文字写成 T(中文, 英文)，按启动时定下的语言取一种；XAML 用 {x:Static core:L.Xxx} 引用。
/// 带参数的文字写成方法，每种语言各写整句（语序、标点、单复数各管各的）。
/// 语言在启动时定一次（主程序 App.OnStartup、右键菜单服务 Program.Main），之后不变，改语言要重启；
/// 定下之前取文字直接抛异常，暴露初始化顺序的问题，不悄悄显示成某一种语言。
/// 英文术语：分区 = zone（避开 Stardock 的 Fences 商标），一键整理 = tidy up，速览 = Peek，隐私模式 = privacy mode。
/// </summary>
internal static partial class L
{
	static UiLanguage? _current;

	// Windows 显示语言对应的界面语言，Init 改线程界面文化之前记下（之后 CurrentUICulture 已是本程序的语言）
	static UiLanguage? _system;

	/// <summary>
	/// 当前界面语言；还没初始化时抛异常。
	/// </summary>
	public static UiLanguage Current => _current ?? throw new InvalidOperationException("界面语言还没有初始化（L.Init）");

	/// <summary>
	/// 定下界面语言，并让 WPF 自带的文字（文本框右键菜单等）跟着用同一种语言；只在启动时调用一次。
	/// 不动 CurrentCulture：数字、日期的格式仍跟随系统区域设置。
	/// </summary>
	public static void Init(UiLanguage language)
	{
		if (_current != null)
		{
			throw new InvalidOperationException($"界面语言已经初始化为 {_current}，不能再改成 {language}");
		}
		_system = SystemLanguage();
		_current = language;
		var culture = CultureInfo.GetCultureInfo(language switch
		{
			UiLanguage.Chinese => "zh-CN",
			UiLanguage.English => "en-US",
			UiLanguage.Pseudo => "en-US",
		});
		CultureInfo.DefaultThreadCurrentUICulture = culture;
		CultureInfo.CurrentUICulture = culture;
	}

	/// <summary>
	/// 由设置和命令行定界面语言：命令行 --lang 优先（开发测试用，不保存）；其次是设置里选的语言。
	/// </summary>
	/// <param name="preference">设置里的语言（只读解析，见 SettingsStore.ReadLanguage）。</param>
	/// <param name="argument">--lang 的值（en、zh、pseudo），没给时为 null。</param>
	public static UiLanguage Resolve(LanguagePreference preference, string? argument)
	{
		if (argument != null)
		{
			return ParseArgument(argument);
		}
		return preference switch
		{
			LanguagePreference.FollowSystem => SystemLanguage(),
			LanguagePreference.Chinese => UiLanguage.Chinese,
			LanguagePreference.English => UiLanguage.English,
		};
	}

	/// <summary>
	/// Windows 显示语言是中文（含繁体）时用简体中文，其他语言用英文。
	/// </summary>
	static UiLanguage SystemLanguage()
	{
		return _system ?? (CultureInfo.CurrentUICulture.TwoLetterISOLanguageName == "zh" ? UiLanguage.Chinese : UiLanguage.English);
	}

	/// <summary>
	/// 解析 --lang 的值；不认识的值直接抛异常（开发测试参数，写错了要当场看到）。
	/// </summary>
	public static UiLanguage ParseArgument(string argument)
	{
		return argument.ToLowerInvariant() switch
		{
			"zh" => UiLanguage.Chinese,
			"en" => UiLanguage.English,
			"pseudo" => UiLanguage.Pseudo,
			_ => throw new ArgumentException($"--lang 只能是 zh、en 或 pseudo，实际是「{argument}」", nameof(argument)),
		};
	}

	/// <summary>
	/// 按当前界面语言取一种文字。
	/// </summary>
	static string T(string zh, string en) => Pick(TextLanguage, zh, en);

	// 只在当前线程同步取索引文字，不改变 Current、区域设置或其他线程正在显示的语言。
	[ThreadStatic]
	static UiLanguage? _lookupLanguage;

	static UiLanguage TextLanguage => _lookupLanguage ?? Current;

	internal static string ReadText(UiLanguage language, Func<string> read)
	{
		var previous = _lookupLanguage;
		try
		{
			_lookupLanguage = language;
			return read();
		}
		finally
		{
			_lookupLanguage = previous;
		}
	}

	/// <summary>
	/// 按指定语言取一种文字：右键菜单服务进程按主程序当时的语言显示菜单，不用本进程的语言。
	/// </summary>
	static string Pick(UiLanguage language, string zh, string en)
	{
		return language switch
		{
			UiLanguage.Chinese => zh,
			UiLanguage.English => en,
			UiLanguage.Pseudo => Pseudo(en),
		};
	}

	/// <summary>
	/// 伪本地化：英文加长约 35%（按 Windows 本地化的经验，译文常比英文长三四成）并加方括号，截断时能看出来缺了尾巴。
	/// </summary>
	static string Pseudo(string en) => $"[{en}{new string('~', (en.Length * 35 + 99) / 100)}]";

	/// <summary>
	/// 产品显示名：中文「格律」、英文「Partita」（2026-12-06 定）。
	/// 只改显示名：MyDesktop.exe、数据目录 %APPDATA%\MyDesktop、安装包 AppId 和文件名、计划任务名、右键菜单类 ID、商店包标识都不变。
	/// </summary>
	public static string ProductName => ProductNameFor(TextLanguage);

	/// <summary>
	/// 按指定语言取产品显示名：右键菜单服务进程按主程序当时的语言显示子菜单名。
	/// </summary>
	public static string ProductNameFor(UiLanguage language) => Pick(language, "格律", "Partita");

	/// <summary>
	/// 带说明的产品全名（托盘提示、关于页）。
	/// </summary>
	public static string ProductFullName => T("格律 · 桌面分区", "Partita");
}
