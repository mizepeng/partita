using System.Runtime.InteropServices;
using System.Security.Principal;
using System.Text;
using Microsoft.Win32;
using Microsoft.Win32.SafeHandles;
using MyDesktop.Core;

namespace MyDesktop.Tests;

// 仅在测试构建中编入。先把本进程的「当前用户」注册表换成临时文件里的一份，真的注册表只读来比对前后。
// 检查自己清理和读取一律用临时那份的句柄 Hive，不经过 Registry.CurrentUser：用空路径打开它会绕过换掉的那一层，读到真的。
internal static class DesktopMenuChecks
{
	const string MenuPath = @"Software\Classes\DesktopBackground\Shell\MyDesktop";
	const int AllAccess = 0xF003F;
	static readonly nint CurrentUser = unchecked((int)0x80000001);

	/// <summary>
	/// 真的注册表里格律可能写到的地方，检查前后要一样。
	/// </summary>
	static readonly string[] RealPaths =
	[
		MenuPath,
		@"Software\Classes\Directory\shell\MyDesktop",
		@"Software\Classes\Directory\Background\shell\MyDesktop",
	];

	static readonly List<string> Lines = [];
	static RegistryKey Hive = null!;
	static int _passed;
	static int _failed;

	[DllImport("advapi32", CharSet = CharSet.Unicode)]
	static extern int RegLoadAppKey(string file, out nint key, int access, int options, int reserved);

	[DllImport("advapi32")]
	static extern int RegOverridePredefKey(nint key, nint replacement);

	/// <summary>
	/// 参数：语言、临时文件夹、结果文件。
	/// </summary>
	[STAThread]
	static int Main(string[] args)
	{
		var (language, work, report) = (args[0], args[1], args[2]);
		try
		{
			L.Init(language == "en" ? UiLanguage.English : UiLanguage.Chinese);
			var before = ReadReal();
			UsePrivateRegistry(Path.Combine(work, $"registry-{language}.dat"));
			Run(language == "en", Path.Combine(work, "另一份 数据"));
			Check("真的注册表前后一样", ReadReal() == before);
		}
		catch (Exception ex)
		{
			_failed++;
			Lines.Add($"出错：{ex}");
		}
		Lines.Add($"{language}：通过 {_passed} 项，没通过 {_failed} 项");
		File.WriteAllLines(report, Lines, new UTF8Encoding(false));
		return _failed == 0 ? 0 : 1;
	}

	static void UsePrivateRegistry(string file)
	{
		int result = RegLoadAppKey(file, out var key, AllAccess, 0, 0);
		if (result == 0)
		{
			result = RegOverridePredefKey(CurrentUser, key);
		}
		if (result != 0)
		{
			throw new InvalidOperationException($"换不成临时的注册表（{result}）");
		}
		Hive = RegistryKey.FromHandle(new SafeRegistryHandle(key, false));
	}

	/// <summary>
	/// 每次调用前都在临时那份里放一个新名字的键，从「当前用户」看得到才往下走；看不到就是写到真的里去了，整个停下。
	/// </summary>
	static void Update(bool enabled, bool windows10)
	{
		var mark = "Mark" + Guid.NewGuid().ToString("N");
		Hive.CreateSubKey(mark).Dispose();
		using (var seen = Registry.CurrentUser.OpenSubKey(mark))
		{
			if (seen == null)
			{
				throw new InvalidOperationException("当前用户的注册表不是临时的那一份，不往下做");
			}
		}
		Hive.DeleteSubKey(mark);
		DesktopMenu.Update(enabled, windows10);
	}

	/// <summary>
	/// 临时那份里 Software 下面的全部内容，多写到别处也看得出来。
	/// </summary>
	static string Written() => Read(Hive, "Software");

	static void Run(bool english, string dataDir)
	{
		Start("Windows 10 第一次安装", registered: false, canRegister: true);
		Update(true, windows10: true);
		Check("扩展包照常登记", DesktopMenuPackage.Registered);
		CheckMenu(english, null);
		var written = Written();
		Update(true, windows10: true);
		Check("再启动一次，内容不变、不多出来", Written() == written);

		Start("Windows 10 老用户更新，扩展包早就登记着", registered: true, canRegister: true);
		Update(true, windows10: true);
		Check("桌面的菜单自己补上", Exists(MenuPath) && Written() == written);
		Check("扩展包还登记着", DesktopMenuPackage.Registered);

		Start("Windows 10 上另一版写过的，多出一项也清掉", registered: true, canRegister: true);
		using (var old = Hive.CreateSubKey(MenuPath + @"\shell\9Old\command"))
		{
			old.SetValue("", "\"D:\\old\\MyDesktop.exe\" --command settings");
		}
		Update(true, windows10: true);
		Check("换成自己的，只有一份", Written() == written);

		Start("Windows 10 关掉设置，再打开", registered: true, canRegister: true);
		Update(true, windows10: true);
		Update(false, windows10: true);
		Check("桌面的菜单删掉", !Exists(MenuPath));
		Check("扩展包注销", !DesktopMenuPackage.Registered);
		Update(true, windows10: true);
		Check("再打开，两样都回来", Exists(MenuPath) && Written() == written && DesktopMenuPackage.Registered);

		Start("Windows 10 上扩展包登记不上", registered: false, canRegister: false);
		Update(true, windows10: true);
		Check("桌面的菜单照样有", Written() == written);

		Start("Windows 11 第一次安装", registered: false, canRegister: true);
		Update(true, windows10: false);
		Check("扩展包登记", DesktopMenuPackage.Registered);
		Check("注册表里不写", !Exists(MenuPath));

		Start("Windows 10 升级到 Windows 11", registered: true, canRegister: true);
		Update(true, windows10: true);
		Check("升级前有注册表那份", Exists(MenuPath));
		Update(true, windows10: false);
		Check("升级后删掉，只剩扩展包", !Exists(MenuPath) && DesktopMenuPackage.Registered);

		Start("Windows 11 上扩展包登记不上", registered: false, canRegister: false);
		Update(true, windows10: false);
		Check("和以前一样退回注册表那份", Written() == written);
		Update(false, windows10: false);
		Check("关掉设置，删干净", !Exists(MenuPath));

		Start("Windows 10 上用另一个数据目录", registered: true, canRegister: true);
		AppPaths.UseDataDir(dataDir);
		Update(true, windows10: true);
		CheckMenu(english, dataDir);
	}

	static void Start(string title, bool registered, bool canRegister)
	{
		Lines.Add($"【{title}】");
		Hive.DeleteSubKeyTree("Software", false);
		DesktopMenuPackage.Registered = registered;
		DesktopMenuPackage.CanRegister = canRegister;
	}

	static void CheckMenu(bool english, string? dataDir)
	{
		var exe = Environment.ProcessPath!;
		using (var classes = Hive.OpenSubKey(@"Software\Classes"))
		{
			Check("只写了桌面空白处，没有写文件夹", classes != null && classes.GetSubKeyNames() is ["DesktopBackground"]);
		}
		using var menu = Hive.OpenSubKey(MenuPath);
		if (menu == null)
		{
			Check("桌面空白处有格律", false);
			return;
		}
		Check("名字", (string?)menu.GetValue("MUIVerb") == (english ? "Partita" : "格律"));
		Check("图标是程序自己的", (string?)menu.GetValue("Icon") == $"\"{exe}\",0");
		Check("子菜单写在下面的 shell 里", (string?)menu.GetValue("SubCommands") == "");
		(string Text, string Argument, bool Separator)[] wanted =
		[
			(english ? "New zone" : "新建分区", "new-fence", false),
			(english ? "New folder zone…" : "新建文件夹映射分区…", "new-portal-fence", false),
			(english ? "New smart zone…" : "新建智能分区…", "new-smart-fence", false),
			(english ? "Tidy up desktop…" : "一键整理桌面…", "organize", false),
			(english ? "Toggle privacy mode" : "开关隐私模式", "toggle-privacy", true),
			(english ? "Settings…" : "设置…", "settings", false),
		];
		using var shell = menu.OpenSubKey("shell")!;
		var names = shell.GetSubKeyNames().Order(StringComparer.OrdinalIgnoreCase).ToArray();
		Check("一共六项", names.Length == wanted.Length);
		foreach (var (name, want) in names.Zip(wanted))
		{
			using var item = shell.OpenSubKey(name)!;
			using var command = item.OpenSubKey("command");
			var line = $"\"{exe}\" --command {want.Argument}" + (dataDir == null ? "" : $" --data \"{dataDir}\"");
			Check($"{want.Text}：文字、分隔线、命令都对", (string?)item.GetValue("MUIVerb") == want.Text
					&& (item.GetValue("CommandFlags") is 0x20) == want.Separator && (string?)command?.GetValue("") == line);
		}
	}

	static bool Exists(string path)
	{
		using var key = Hive.OpenSubKey(path);
		return key != null;
	}

	/// <summary>
	/// 直接按用户的标识打开，不经过换掉的「当前用户」。
	/// </summary>
	static string ReadReal()
	{
		using var identity = WindowsIdentity.GetCurrent();
		using var user = Registry.Users.OpenSubKey(identity.User!.Value) ?? throw new InvalidOperationException("打不开真的注册表来比对");
		return string.Join("\n", RealPaths.Select(path => Read(user, path)));
	}

	/// <summary>
	/// 一个键连同下面所有内容写成文字，没有这个键时写「没有」。
	/// </summary>
	static string Read(RegistryKey root, string path)
	{
		using var key = root.OpenSubKey(path);
		if (key == null)
		{
			return $"{path}：没有";
		}
		var values = key.GetValueNames().Order(StringComparer.Ordinal).Select(name => $"{path}|{name}={key.GetValue(name)}");
		var children = key.GetSubKeyNames().Order(StringComparer.Ordinal).Select(name => Read(root, $@"{path}\{name}"));
		return string.Join("\n", [path, .. values, .. children]);
	}

	static void Check(string name, bool passed)
	{
		if (passed)
		{
			_passed++;
		}
		else
		{
			_failed++;
		}
		Lines.Add($"　{(passed ? "通过" : "没通过")}　{name}");
	}
}
