using System.Diagnostics;
using System.Security.Cryptography;
using System.Security.Principal;
using System.Text;
using MyDesktop.Services;
using static MyDesktop.Native.NativeMethods;

namespace MyDesktop.Core;

/// <summary>
/// 只管理由格律分发的便携版。命名窗口、配置、索引和服务均与用户的 Everything 默认实例分开。
/// </summary>
internal static class BundledEverything
{
	// 与 installer/EverythingBundle.ps1 固定在同一批官方文件。
	const string ProgramHash = "F191F756996A14A11E5445FA7103D302EFD510CF2FBF920E6C0C8ED51D512E36";
	const string LanguageHash = "84E0AE09A9E268424CE85A85135C704C534FF60F92E150413B9DF05A88979BE7";
	const int TrayOptions = 40005;
	const int IpcExit = 4;
	static readonly Lock Lifecycle = new();
	static readonly string DirectoryPath = Path.Combine(AppContext.BaseDirectory, "Components", "Everything");
	public static readonly string Executable = Path.Combine(DirectoryPath, "Everything.exe");

	public static readonly string Data = Path.Combine(AppPaths.IsCustomDataDir ? AppPaths.DataDir
			: Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.LocalApplicationData), "MyDesktop"), "Everything");

	public static readonly string Instance = AppPaths.IsCustomDataDir
			? "PartitaTest" + Convert.ToHexString(SHA256.HashData(Encoding.UTF8.GetBytes(Data)))[..16] : "PartitaSearch";

	public static string WindowClass => $"EVERYTHING_TASKBAR_NOTIFICATION_({Instance})";
	public static string Config => Path.Combine(Data, "Everything-" + Instance + ".ini");
	static string Database => Path.Combine(Data, "Everything-" + Instance + ".db");
	static int _launchedPid;

	static bool Matches(string file, string hash)
	{
		using var source = File.OpenRead(file);
		return Convert.ToHexString(SHA256.HashData(source)) == hash;
	}

	public static bool Available()
	{
		try
		{
			return File.Exists(Executable) && Matches(Executable, ProgramHash)
					&& Matches(Path.Combine(DirectoryPath, "Everything.lng"), LanguageHash) && Updater.WinTrust.Verify(Executable) == 0;
		}
		catch
		{
			return false;
		}
	}

	// 仅在首次选择目录时写入初始配置。之后由原生选项管理，不在启动时重写。
	public static void Initialize(string[] folders, bool fast)
	{
		lock (Lifecycle)
		{
			if (File.Exists(Config))
			{
				return;
			}
			if (!fast && folders.Length == 0 || folders.Any(p => !SearchProtection.Local(p) || !Directory.Exists(p) || p.Contains('"')))
			{
				throw new InvalidDataException();
			}
			Directory.CreateDirectory(Data);
			// 原生 INI 的列表使用双引号包住每个路径；引号内的反斜杠必须再转义一次。
			string list = string.Join(",", folders.Select(p => "\"" + p.Replace("\\", "\\\\") + "\""));
			var lines = new[]
			{
				"[Everything]", "app_data=0", "run_as_admin=0", "show_tray_icon=0", "check_for_updates_on_startup=0",
				"search_history_enabled=0", "run_history_enabled=0", "http_server_enabled=0", "etp_server_enabled=0",
				"auto_include_fixed_volumes=" + (fast ? "1" : "0"), "auto_include_removable_volumes=0",
				"auto_include_fixed_refs_volumes=0", "auto_include_removable_refs_volumes=0",
				"folders=" + list, "folder_monitor_changes=" + string.Join(",", folders.Select(_ => "1")),
				"folder_update_types=" + string.Join(",", folders.Select(_ => "0")),
			};
			WriteConfig(lines, false);
		}
	}

	internal static void WriteConfig(IEnumerable<string> lines, bool replace)
	{
		string temp = Config + "." + Guid.NewGuid().ToString("N") + ".tmp";
		try
		{
			File.WriteAllLines(temp, lines, new UTF8Encoding(true));
			File.Move(temp, Config, replace);
		}
		finally
		{
			File.Delete(temp);
		}
	}

	internal static ProcessStartInfo Command() => new(Executable)
	{
		WorkingDirectory = Data,
		UseShellExecute = false,
		CreateNoWindow = true,
		WindowStyle = ProcessWindowStyle.Hidden,
		ArgumentList = { "-instance", Instance, "-config", Config, "-db", Database, "-startup", "-first-instance" },
	};

	public static bool Start(string executable, CancellationToken token)
	{
		lock (Lifecycle)
		{
			if (executable != Executable || FindWindowEx(0, 0, WindowClass, null) != 0)
			{
				return false;
			}
			if (!File.Exists(Config))
			{
				Log.Warn("内置搜索组件没有配置文件，未启动");
				return false;
			}
			using var identity = WindowsIdentity.GetCurrent();
			if (new WindowsPrincipal(identity).IsInRole(WindowsBuiltInRole.Administrator))
			{
				Log.Warn("格律以管理员身份运行，未启动内置搜索组件");
				return false;
			}
			using var guard = File.OpenRead(Executable);
			if (!Available())
			{
				Log.Warn("内置搜索组件校验失败，未启动");
				return false;
			}
			token.ThrowIfCancellationRequested();
			using var process = Process.Start(Command());
			_launchedPid = process?.Id ?? 0;
			return process != null;
		}
	}

	// 只在用户单击设置按钮后发送原生托盘的“选项”命令，不模拟键鼠、不编辑另一实例的配置。
	public static async Task<bool> OpenOptionsAsync(CancellationToken token)
	{
		for (int i = 0; i < 30; i++)
		{
			token.ThrowIfCancellationRequested();
			var state = FileSearch.Detect(i == 0, token);
			if (state.Control is { } endpoint && endpoint.Alive())
			{
				AllowSetForegroundWindow(endpoint.Pid);
				return PostMessage(endpoint.Window, WM_COMMAND, TrayOptions, 0);
			}
			if (i == 0 && state.Executable != null)
			{
				Start(state.Executable, token);
			}
			await Task.Delay(100, token);
		}
		return false;
	}

	// 退出前复核窗口、签名、路径和进程。只请求正常退出，让组件保存选项和数据库。
	public static bool Stop()
	{
		lock (Lifecycle)
		{
			try
			{
				var target = FileSearch.Detect(false, CancellationToken.None).Control;
				if (target == null && _launchedPid > 0)
				{
					// 刚发起启动时，通知窗口可能还未创建。
					for (int i = 0; i < 20 && target == null; i++)
					{
						Thread.Sleep(40);
						target = FileSearch.Detect(false, CancellationToken.None).Control;
					}
				}
				if (target == null || !target.Alive())
				{
					return FindWindowEx(0, 0, WindowClass, null) == 0;
				}
				using var process = Process.GetProcessById(target.Pid);
				if (!PostMessage(target.Window, 0x400, IpcExit, 0))
				{
					return false;
				}
				_launchedPid = 0;
				return process.WaitForExit(2000);
			}
			catch
			{
				return false;
			}
		}
	}
}
