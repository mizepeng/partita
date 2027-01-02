using System.ComponentModel;
using System.Diagnostics;
using System.Globalization;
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
	// 已经扔掉坏的索引，还没有启动组件。
	const long Pending = -1;
	static int _launchedPid;

	// 以下几项跟着格律这次启动，不跟着速览。坏的索引最多重建一次，再坏就不再启动组件，下次打开格律可以再试。
	static bool _rebuilt;
	static bool _abandoned;
	// 坏的索引删不掉，下次启动组件时叫它不要读。
	static bool _reindex;
	// 重建的索引还没建好时，是从什么时候开始建的，最近一次看它是什么时候。
	static long _rebuilding;
	static long _watched;

	// 刚才启动组件时没有索引，正从头建。
	public static bool Fresh { get; private set; }

	// 索引重建以后还是坏的，格律这次启动里不再启动组件。
	public static bool Abandoned => _abandoned;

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

	// 仅在首次开启时写入初始配置，自动包含所有固定 NTFS 卷。之后由原生选项管理，不在启动时重写。
	public static void Initialize()
	{
		lock (Lifecycle)
		{
			if (File.Exists(Config))
			{
				return;
			}
			Directory.CreateDirectory(Data);
			var lines = new[]
			{
				"[Everything]", "app_data=0", "run_as_admin=0", "show_tray_icon=0", "check_for_updates_on_startup=0",
				"search_history_enabled=0", "run_history_enabled=0", "http_server_enabled=0", "etp_server_enabled=0",
				"auto_include_fixed_volumes=1", "auto_include_removable_volumes=0",
				"auto_include_fixed_refs_volumes=0", "auto_include_removable_refs_volumes=0",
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
			if (executable != Executable || _abandoned || FindWindowEx(0, 0, WindowClass, null) != 0)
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
			if (!_reindex && SearchIndex.Damage(Database) is { } damage && !Discard(damage))
			{
				return false;
			}
			var command = Command();
			if (_reindex)
			{
				// 官方的参数，不读旧的索引，从头建。坏的文件会一直留到组件退出，所以能删就先删。
				command.ArgumentList.Add("-reindex");
			}
			Fresh = _reindex || !File.Exists(Database);
			using var process = Process.Start(command);
			_reindex = false;
			_launchedPid = process?.Id ?? 0;
			if (_rebuilding == Pending)
			{
				_rebuilding = _watched = Environment.TickCount64;
			}
			return process != null;
		}
	}

	// 索引坏了，扔掉它，组件启动时会从头建。只有这一个文件，配置和索引服务不动。返回假是这次已经重建过，不再启动组件。
	static bool Discard(string damage)
	{
		if (_rebuilt)
		{
			_abandoned = true;
			Log.Warn("搜索索引重建以后还是坏的，这次不再启动搜索组件：" + damage);
			return false;
		}
		_rebuilt = true;
		_rebuilding = Pending;
		try
		{
			FileReplace.Patiently(() => File.Delete(Database));
		}
		catch (Exception ex) when (ex is IOException or UnauthorizedAccessException)
		{
			_reindex = true;
			Log.Warn($"坏的搜索索引删不掉（{SearchIndex.Reason(ex)}），改用 -reindex 重建");
		}
		Log.Warn($"搜索索引坏了：{damage}。{(_reindex ? "不读它" : "已删掉")}，重新建立");
		return true;
	}

	/// <summary>
	/// 组件卡在「索引坏了」的错误框上时结束它，扔掉坏的索引，再启动就会重建。没有卡住返回假。
	/// 只认核对过路径、签名、用户和会话的那一个进程，用户自己装的 Everything 没有 Control，走不到这里。
	/// </summary>
	public static bool Unjam(ToolState state)
	{
		if (!state.Unready || state.Control is not { } target || !SearchIndex.Reported(target.Pid))
		{
			return false;
		}
		lock (Lifecycle)
		{
			if (!End(target))
			{
				return false;
			}
			Discard("搜索组件报告数据库损坏，已结束它");
			return true;
		}
	}

	static bool End(SearchEndpoint target)
	{
		try
		{
			using var process = Process.GetProcessById(target.Pid);
			// 开着句柄时进程编号不会给别人用，再核对启动时刻，结束的就一定是原来那一个。
			_ = process.SafeHandle;
			if (process.StartTime.ToFileTimeUtc() != target.Started)
			{
				return FindWindowEx(0, 0, WindowClass, null) == 0;
			}
			process.Kill();
			_launchedPid = 0;
			return process.WaitForExit(2000);
		}
		catch (Exception ex) when (ex is Win32Exception or InvalidOperationException or ArgumentException)
		{
			// 刚好自己退出了
			return FindWindowEx(0, 0, WindowClass, null) == 0;
		}
	}

	// 每次看过组件以后调用。重建的索引建好了，说一声。中间关过速览、没有一直看着时，不知道是什么时候好的，就不说用了多久。
	public static void Watch(bool ready)
	{
		long now = Environment.TickCount64;
		long started = Interlocked.Read(ref _rebuilding);
		if (started is 0 or Pending)
		{
			return;
		}
		long gap = now - Interlocked.Exchange(ref _watched, now);
		if (ready && Interlocked.CompareExchange(ref _rebuilding, 0, started) == started)
		{
			Log.Info("搜索索引重建好了" + (gap <= 1000 ? string.Create(CultureInfo.InvariantCulture, $"，用了 {(now - started) / 1000.0:0.0} 秒") : ""));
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
				if (SearchIndex.Reported(target.Pid))
				{
					// 它收不到退出的请求，不结束它，更新时会一直占着程序文件。索引它自己已经删了，没删的下次启动前会查出来。
					Log.Warn("搜索组件卡在索引损坏的错误框上，结束它");
					return End(target);
				}
				using var process = Process.GetProcessById(target.Pid);
				if (!PostMessage(target.Window, 0x400, IpcExit, 0))
				{
					return false;
				}
				_launchedPid = 0;
				if (!process.WaitForExit(2000))
				{
					return false;
				}
				// 这时内容还在系统的缓存里，断电会丢掉后面一段。
				SearchIndex.Flush(Database);
				SearchIndex.Flush(Config);
				return true;
			}
			catch
			{
				return false;
			}
		}
	}
}
