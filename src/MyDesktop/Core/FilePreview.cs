using System.Diagnostics;
using System.IO;
using System.IO.Pipes;
using System.Security.Principal;
using System.Text;
using Microsoft.Win32;
using MyDesktop.Models;
using MyDesktop.Native;
using MyDesktop.Views;

namespace MyDesktop.Core;

internal sealed record DetectedPreviewTool(PreviewProvider Provider, string Name, bool Installed, bool Running, string? ExePath, string StatusText,
		string? SetupHint = null, PulseExtensionState Extension = PulseExtensionState.Unknown);

/// <summary>
/// 检测并调用用户明确指定的第三方预览工具。
/// 使用格律的选区，不依赖资源管理器。
/// </summary>
internal static class FilePreview
{
	static readonly UTF8Encoding Utf8NoBom = new(false);
	static readonly object DetectGate = new();
	static volatile InstallPaths? _installed;
	static long _nextInstallCheck;
	static int _installCheckQueued;
	static volatile HookAvailability? _hook;

	sealed record InstallPaths(string? QuickLook, string? Peek, string? Seer, string? Pulse);

	sealed class HookAvailability(PreviewProvider provider, string? customPath)
	{
		public const int RefreshIntervalMs = 2000;
		public PreviewProvider Provider { get; } = provider;
		public string? CustomPath { get; } = customPath;
		public long AvailableUntil;
		// 0=空闲，1=后台刷新中，2=期间收到新请求需再刷一次
		public int RefreshState;
		public int InstallCheckRequested;
		public long NextRefresh;

		public void RecordResult(bool available)
		{
			long next = Environment.TickCount64 + RefreshIntervalMs;
			Volatile.Write(ref AvailableUntil, available ? next : 0);
			Volatile.Write(ref NextRefresh, next);
		}
	}

	static InstallPaths RefreshInstallPaths()
	{
		InstallPaths installed;
		lock (DetectGate)
		{
			installed = _installed = new(FindQuickLook(), FindPowerToysPeek(), FindSeer(), FindPulse());
			Volatile.Write(ref _nextInstallCheck, Environment.TickCount64 + 60000);
		}
		QueueHookRefresh(_hook, allowInstallCheck: false);
		return installed;
	}

	public static void ScheduleInstallCheck()
	{
		if (Environment.TickCount64 < Volatile.Read(ref _nextInstallCheck) || Interlocked.CompareExchange(ref _installCheckQueued, 1, 0) != 0)
		{
			return;
		}
		_ = Task.Run(() =>
		{
			try
			{
				RefreshInstallPaths();
			}
			catch (Exception ex)
			{
				Volatile.Write(ref _nextInstallCheck, Environment.TickCount64 + 60000);
				Log.Warn("扫描预览工具安装路径失败", ex);
			}
			finally
			{
				Volatile.Write(ref _installCheckQueued, 0);
			}
		});
	}

	public static IReadOnlyList<DetectedPreviewTool> DetectAll(bool refresh = false)
	{
		var installed = refresh ? RefreshInstallPaths() : _installed ?? RefreshInstallPaths();
		return [.. DetectExternalTools(installed), DetectPulse(installed.Pulse)];
	}

	static DetectedPreviewTool[] DetectExternalTools(InstallPaths? installed)
	{
		var quickLook = DetectQuickLook(installed?.QuickLook);
		var peek = installed?.Peek;
		bool hasPeek = File.Exists(peek);
		var peekTool = new DetectedPreviewTool(PreviewProvider.PowerToysPeek, "PowerToys Peek", hasPeek, false, peek, hasPeek ? L.PreviewToolInstalled : L.PreviewToolNotFound);
		return [quickLook, peekTool, DetectSeer(installed?.Seer)];
	}

	// 仅接管桌面键盘时预检。设置变化、安装扫描完成或切回桌面时异步刷新，平时不轮询。
	public static void ConfigureHook(PreviewProvider provider, string? customPath = null)
	{
		customPath = provider == PreviewProvider.Custom ? customPath?.Trim() : null;
		if (provider == PreviewProvider.None)
		{
			_hook = null;
			return;
		}
		if (_hook is { } current && current.Provider == provider && current.CustomPath == customPath)
		{
			return;
		}
		var monitor = new HookAvailability(provider, customPath);
		_hook = monitor;
		QueueHookRefresh(monitor, allowInstallCheck: false);
	}

	public static void NotifyDesktopFocused()
	{
		if (_hook is { } monitor)
		{
			QueueHookRefresh(monitor, allowInstallCheck: true);
		}
	}

	static void QueueHookRefresh(HookAvailability? monitor, bool allowInstallCheck)
	{
		if (monitor == null)
		{
			return;
		}
		if (allowInstallCheck)
		{
			Volatile.Write(ref monitor.InstallCheckRequested, 1);
		}
		while (true)
		{
			int state = Volatile.Read(ref monitor.RefreshState);
			if (state == 0)
			{
				if (Interlocked.CompareExchange(ref monitor.RefreshState, 1, 0) == 0)
				{
					break;
				}
				continue;
			}
			if (state == 1)
			{
				if (Interlocked.CompareExchange(ref monitor.RefreshState, 2, 1) == 1)
				{
					return;
				}
				continue;
			}
			return;
		}
		_ = Task.Run(() =>
		{
			bool released = false;
			try
			{
				while (true)
				{
					if (!ReferenceEquals(_hook, monitor))
					{
						return;
					}
					bool checkInstall = Interlocked.Exchange(ref monitor.InstallCheckRequested, 0) != 0;
					try
					{
						bool available = IsHookAvailable(monitor.Provider, monitor.CustomPath, _installed);
						monitor.RecordResult(available);
						if (!available && checkInstall && monitor.Provider is not (PreviewProvider.Custom or PreviewProvider.Pulse))
						{
							ScheduleInstallCheck();
						}
					}
					catch (Exception ex)
					{
						monitor.RecordResult(false);
						Log.Warn("检测桌面空格预览工具失败", ex);
					}
					if (Interlocked.CompareExchange(ref monitor.RefreshState, 0, 1) == 1)
					{
						released = true;
						return;
					}
					Interlocked.Exchange(ref monitor.RefreshState, 1);
				}
			}
			finally
			{
				if (!released)
				{
					Volatile.Write(ref monitor.RefreshState, 0);
				}
			}
		});
	}

	static bool IsHookAvailable(PreviewProvider provider, string? customPath, InstallPaths? installed) => provider switch
	{
		PreviewProvider.None => false,
		PreviewProvider.Custom => File.Exists(customPath),
		PreviewProvider.Pulse => PulsePreview.IsReady,
		PreviewProvider.PowerToysPeek => File.Exists(installed?.Peek),
		PreviewProvider.QuickLook => File.Exists(installed?.QuickLook) || DetectQuickLook(null).Running,
		PreviewProvider.Seer => File.Exists(installed?.Seer) || DetectSeer(null).Installed,
		PreviewProvider.BuiltIn => true,
	};

	public static bool CanPreviewFromHook()
	{
		if (_hook is not { } monitor)
		{
			return false;
		}
		if (monitor.Provider == PreviewProvider.BuiltIn)
		{
			return true;
		}
		long now = Environment.TickCount64;
		// Pulse 插件由宿主常驻。桌面停留超过两秒后，仍让首次空格进入后台复核，钩子线程不查询其他进程。
		long until = Volatile.Read(ref monitor.AvailableUntil);
		bool available = now < until || monitor.Provider == PreviewProvider.Pulse && until != 0;
		long next = Volatile.Read(ref monitor.NextRefresh);
		if (now >= next && Interlocked.CompareExchange(ref monitor.NextRefresh, now + HookAvailability.RefreshIntervalMs, next) == next)
		{
			QueueHookRefresh(monitor, allowInstallCheck: !available);
		}
		return available;
	}

	static void UpdateHookAvailability(PreviewProvider provider, string? customPath, bool available)
	{
		if (_hook is { } monitor && monitor.Provider == provider && monitor.CustomPath == customPath)
		{
			monitor.RecordResult(available);
		}
	}

	public static DetectedPreviewTool? ResolveForPreview(PreviewProvider provider)
	{
		if (provider == PreviewProvider.Pulse)
		{
			bool ready = PulsePreview.IsReady;
			UpdateHookAvailability(provider, null, ready);
			return ready ? new(provider, L.PreviewPulse, true, true, null, L.PreviewPulseReady) : null;
		}
		var tool = DetectExternalTools(_installed ?? RefreshInstallPaths()).FirstOrDefault(t => t.Provider == provider && t.Installed);
		if (tool == null)
		{
			ScheduleInstallCheck();
		}
		return tool;
	}

	// 格律的选区可能包含网络路径，存在性检查和启动工作均在后台执行。
	public static Task<bool> DispatchExternal(AppSettings settings, DetectedPreviewTool? tool, IReadOnlyList<FenceItem> selection)
	{
		var provider = settings.PreviewTool;
		var exePath = settings.CustomPreviewPath;
		var arguments = settings.CustomPreviewArgs;
		var files = selection.Select(item => item.FullPath).ToArray();
		return Task.Run(() =>
		{
			try
			{
				return Dispatch(provider, tool, exePath, arguments, files);
			}
			catch (Exception ex)
			{
				Log.Warn("调用预览工具失败", ex);
				return false;
			}
		});
	}

	static bool Dispatch(PreviewProvider provider, DetectedPreviewTool? tool, string? customPath, string arguments, string[] files)
	{
		var paths = ExtractValidPaths(files);
		if (paths.Count == 0)
		{
			return false;
		}
		var target = tool?.Provider ?? (provider == PreviewProvider.Custom ? PreviewProvider.Custom : PreviewProvider.None);
		switch (target)
		{
			case PreviewProvider.None:
				UpdateHookAvailability(provider, null, false);
				return false;
			case PreviewProvider.Pulse:
			{
				// 只向已连接的插件派发。绝不把文件当作 Pulse 的命令行参数。
				if (provider != PreviewProvider.Pulse || !PulsePreview.IsReady)
				{
					UpdateHookAvailability(provider, null, false);
					return false;
				}
				PulsePreview.Enqueue(paths[0]);
				return true;
			}
			case PreviewProvider.QuickLook:
			{
				UpdateHookAvailability(provider, null, true);
				var path = paths[0];
				InvokeQuickLook(path);
				return true;
			}
			case PreviewProvider.PowerToysPeek:
			{
				if (tool?.ExePath is not string exe || !File.Exists(exe))
				{
					UpdateHookAvailability(provider, null, false);
					return false;
				}
				UpdateHookAvailability(provider, null, true);
				PeekPreview.Enqueue(exe, paths);
				return true;
			}
			case PreviewProvider.Seer:
			{
				if (tool?.ExePath is not string exe || !File.Exists(exe))
				{
					UpdateHookAvailability(provider, null, false);
					return false;
				}
				UpdateHookAvailability(provider, null, true);
				var args = QuoteArg(paths[0]);
				var workDir = Path.GetDirectoryName(paths[0]) ?? Path.GetDirectoryName(exe)!;
				Launch(exe, args, workDir);
				return true;
			}
			case PreviewProvider.Custom:
			{
				var exe = customPath?.Trim();
				if (string.IsNullOrEmpty(exe) || !File.Exists(exe))
				{
					UpdateHookAvailability(PreviewProvider.Custom, exe, false);
					return false;
				}
				UpdateHookAvailability(PreviewProvider.Custom, exe, true);
				var args = BuildCustomArgs(arguments, paths[0]);
				var workDir = Path.GetDirectoryName(paths[0]) ?? Path.GetDirectoryName(exe)!;
				Launch(exe, args, workDir);
				return true;
			}
		}
		return false;
	}

	static List<string> ExtractValidPaths(IReadOnlyList<string> items)
	{
		var paths = new List<string>(items.Count);
		var seen = new HashSet<string>(StringComparer.OrdinalIgnoreCase);
		foreach (var path in items)
		{
			if (string.IsNullOrWhiteSpace(path) || path.StartsWith("::", StringComparison.Ordinal))
			{
				continue;
			}
			if ((File.Exists(path) || Directory.Exists(path)) && seen.Add(path))
			{
				paths.Add(path);
			}
		}
		return paths;
	}

	static string? FindQuickLook() => FindExistingFile(
			Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.LocalApplicationData), "Programs", "QuickLook", "QuickLook.exe"),
			Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.ProgramFiles), "QuickLook", "QuickLook.exe"),
			Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.ProgramFilesX86), "QuickLook", "QuickLook.exe"))
			?? FindAppPath("QuickLook.exe")
			?? FindInUninstall("QuickLook", "QuickLook.exe");

	static DetectedPreviewTool DetectQuickLook(string? installedPath)
	{
		var (running, processExe) = FindRunningProcess("QuickLook");
		string? exe = processExe ?? (File.Exists(installedPath) ? installedPath : null);
		bool storeApp = exe?.Contains(@"\WindowsApps\", StringComparison.OrdinalIgnoreCase) == true;
		bool installed = running || exe != null;
		string status = running
			? (storeApp ? L.PreviewToolRunningStore : L.PreviewToolRunning)
			: exe != null ? L.PreviewToolInstalledNotRunning : L.PreviewToolNotFound;
		return new DetectedPreviewTool(PreviewProvider.QuickLook, "QuickLook", installed, running, exe, status);
	}

	static string? FindPowerToysPeek() => FindExistingFile(
			Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.LocalApplicationData), "PowerToys", "WinUI3Apps", "PowerToys.Peek.UI.exe"),
			Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.ProgramFiles), "PowerToys", "WinUI3Apps", "PowerToys.Peek.UI.exe"),
			Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.ProgramFilesX86), "PowerToys", "WinUI3Apps", "PowerToys.Peek.UI.exe"))
			?? FindInUninstall("PowerToys", @"WinUI3Apps\PowerToys.Peek.UI.exe");

	static string? FindSeer() => FindExistingFile(
			Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.ProgramFiles), "Seer", "Seer.exe"),
			Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.ProgramFilesX86), "Seer", "Seer.exe"),
			Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.LocalApplicationData), "Programs", "Seer", "Seer.exe"))
			?? FindAppPath("Seer.exe")
			?? FindInUninstall("Seer", "Seer.exe");

	static DetectedPreviewTool DetectSeer(string? installedPath)
	{
		var (running, processExe) = FindRunningProcess("Seer");
		string? exe = processExe ?? (File.Exists(installedPath) ? installedPath : null);
		bool installed = exe != null;
		string status = running ? L.PreviewToolRunning : exe != null ? L.PreviewToolInstalled : L.PreviewToolNotFound;
		return new DetectedPreviewTool(PreviewProvider.Seer, "Seer", installed, running, exe, status);
	}

	static string? FindPulse()
	{
		// 安装器允许自定义目录，运行时的 pulse.exe 则在 AppRuntime 下随版本切换。
		return FindInUninstall("Pulse", "pulse.exe") ?? FindAppPath("pulse.exe") ?? FindExistingFile(
				Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.ProgramFiles), "Pulse", "pulse.exe"),
				Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.LocalApplicationData), "Programs", "Pulse", "pulse.exe"));
	}

	static DetectedPreviewTool DetectPulse(string? installedPath)
	{
		var (_, processExe) = FindRunningProcess("pulse");
		bool ready = PulsePreview.IsReady;
		bool running = ready || IsPulseFileManager(processExe);
		string? exe = IsPulseFileManager(installedPath) ? installedPath : running ? processExe : null;
		// 检测到程序即可预选。空格预览仍只发给已连接的插件，不能把程序路径当作预览入口。
		bool installed = running || exe != null;
		string status = ready ? L.PreviewPulseReady : running ? L.PreviewPulseDisconnected : installed ? L.PreviewToolInstalledNotRunning : L.PreviewToolNotFound;
		var state = installed && !ready ? PulseExtension.Inspect(exe) : PulseExtensionState.Unknown;
		string? hint = state switch
		{
			PulseExtensionState.Installable => L.PulseInstallHint,
			PulseExtensionState.Enabled => running ? L.PulseRestart : L.PulseStart,
			PulseExtensionState.Disabled => L.PulseDisabled,
			PulseExtensionState.Manual => L.PulseManual,
			PulseExtensionState.Unknown => installed && !ready ? L.PreviewPulseSetup : null,
		};
		if (state is PulseExtensionState.Enabled or PulseExtensionState.Disabled)
		{
			status = state == PulseExtensionState.Disabled ? L.PulseOff : L.PulseInstalled;
		}
		return new(PreviewProvider.Pulse, L.PreviewPulse, installed, running, exe, status, hint, state);
	}

	static bool IsPulseFileManager(string? path)
	{
		if (!File.Exists(path))
		{
			return false;
		}
		try
		{
			var version = FileVersionInfo.GetVersionInfo(path);
			return version.ProductName == "Pulse" && version.CompanyName == "Pulse Project";
		}
		catch (Exception)
		{
			// 程序正好退出或更新时可能已经读不到旧文件。
			return false;
		}
	}

	/// <summary>
	/// 窗口是不是当前选用的第三方预览工具的。内置预览在本进程里，不用查。
	/// </summary>
	public static bool IsToolWindow(AppSettings settings, IntPtr hwnd)
	{
		string? name = settings.PreviewTool switch
		{
			PreviewProvider.QuickLook => "QuickLook",
			PreviewProvider.PowerToysPeek => "PowerToys.Peek.UI",
			PreviewProvider.Seer => "Seer",
			PreviewProvider.Pulse => "pulse",
			PreviewProvider.Custom => Path.GetFileNameWithoutExtension(TrimQuotes(settings.CustomPreviewPath)),
			PreviewProvider.None or PreviewProvider.BuiltIn => null,
		};
		if (string.IsNullOrEmpty(name))
		{
			return false;
		}
		NativeMethods.GetWindowThreadProcessId(hwnd, out uint id);
		try
		{
			using var process = Process.GetProcessById((int)id);
			return string.Equals(process.ProcessName, name, StringComparison.OrdinalIgnoreCase);
		}
		catch (Exception ex) when (ex is ArgumentException or InvalidOperationException)
		{
			// 进程正好退出
			return false;
		}
	}

	static (bool Running, string? ExePath) FindRunningProcess(string processName)
	{
		var procs = Process.GetProcessesByName(processName);
		if (procs.Length == 0)
		{
			return (false, null);
		}
		string? exe = null;
		foreach (var proc in procs)
		{
			using (proc)
			{
				if (exe == null)
				{
					try
					{
						var path = proc.MainModule?.FileName;
						if (!string.IsNullOrEmpty(path) && File.Exists(path))
						{
							exe = path;
						}
					}
					catch (Exception)
					{
						// 提权或受保护进程读不到路径时忽略
					}
				}
			}
		}
		return (true, exe);
	}

	static string? FindExistingFile(params string[] candidates)
	{
		foreach (var path in candidates)
		{
			if (!string.IsNullOrWhiteSpace(path) && File.Exists(path))
			{
				return path;
			}
		}
		return null;
	}

	static string? FindAppPath(string exeName)
	{
		string subKey = $@"SOFTWARE\Microsoft\Windows\CurrentVersion\App Paths\{exeName}";
		foreach (var root in new[] { Registry.CurrentUser, Registry.LocalMachine })
		{
			try
			{
				using var key = root.OpenSubKey(subKey);
				var path = TrimQuotes(key?.GetValue(null) as string);
				if (!string.IsNullOrEmpty(path) && File.Exists(path))
				{
					return path;
				}
			}
			catch (Exception)
			{
			}
		}
		return null;
	}

	static string? FindInUninstall(string namePart, string relativeExe)
	{
		const string uninstallPath = @"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall";
		foreach (var (hive, view) in new[]
		{
			(RegistryHive.CurrentUser, RegistryView.Default),
			(RegistryHive.LocalMachine, RegistryView.Registry64),
			(RegistryHive.LocalMachine, RegistryView.Registry32),
		})
		{
			try
			{
				using var baseKey = RegistryKey.OpenBaseKey(hive, view);
				using var uninstall = baseKey.OpenSubKey(uninstallPath);
				if (uninstall == null)
				{
					continue;
				}
				foreach (var subName in uninstall.GetSubKeyNames())
				{
					using var sub = uninstall.OpenSubKey(subName);
					if (sub?.GetValue("DisplayName") is not string displayName || !displayName.Contains(namePart, StringComparison.OrdinalIgnoreCase))
					{
						continue;
					}
					var installLoc = TrimQuotes(sub.GetValue("InstallLocation") as string);
					if (!string.IsNullOrEmpty(installLoc))
					{
						var candidate = Path.Combine(installLoc, relativeExe);
						if (File.Exists(candidate))
						{
							return candidate;
						}
					}
					if (sub.GetValue("DisplayIcon") is string icon)
					{
						int comma = icon.LastIndexOf(',');
						var iconPath = TrimQuotes(comma > 0 ? icon[..comma] : icon);
						if (!string.IsNullOrEmpty(iconPath) && File.Exists(iconPath)
								&& iconPath.EndsWith(Path.GetFileName(relativeExe), StringComparison.OrdinalIgnoreCase))
						{
							return iconPath;
						}
					}
				}
			}
			catch (Exception)
			{
			}
		}
		return null;
	}

	static string? TrimQuotes(string? value) => value?.Trim().Trim('"');

	static void InvokeQuickLook(string filePath)
	{
		if (TrySendQuickLookPipe(filePath))
		{
			return;
		}
		// 管道连接失败时重新检测一次，处理选定工具后进程刚退出或安装路径已改变的情况。
		var tool = DetectQuickLook(RefreshInstallPaths().QuickLook);
		if (!tool.Running && tool.ExePath is string exePath)
		{
			Launch(exePath, string.Empty, Path.GetDirectoryName(exePath)!);
			for (int i = 0; i < 10; i++)
			{
				Thread.Sleep(150);
				if (TrySendQuickLookPipe(filePath))
				{
					return;
				}
			}
		}
		Log.Warn("连接 QuickLook 命名管道失败：QuickLook 可能未启动，或商店版受沙盒限制无法接收外部管道指令");
	}

	static bool TrySendQuickLookPipe(string filePath)
	{
		try
		{
			string? sid = WindowsIdentity.GetCurrent().User?.Value;
			if (string.IsNullOrEmpty(sid))
			{
				return false;
			}
			string pipeName = $"QuickLook.App.Pipe.{sid}";
			using var client = new NamedPipeClientStream(".", pipeName, PipeDirection.Out);
			client.Connect(250);
			using var writer = new StreamWriter(client, Utf8NoBom);
			writer.WriteLine($"QuickLook.App.PipeMessages.Toggle|{filePath}");
			writer.Flush();
			return true;
		}
		catch (Exception)
		{
			return false;
		}
	}

	internal static string BuildCustomArgs(string? template, string filePath)
	{
		var quoted = QuoteArg(filePath);
		if (string.IsNullOrWhiteSpace(template))
		{
			return quoted;
		}
		string result = template;
		bool replaced = false;
		if (result.Contains("\"{path}\"", StringComparison.OrdinalIgnoreCase))
		{
			result = result.Replace("\"{path}\"", quoted, StringComparison.OrdinalIgnoreCase);
			replaced = true;
		}
		if (result.Contains("{path}", StringComparison.OrdinalIgnoreCase))
		{
			result = result.Replace("{path}", quoted, StringComparison.OrdinalIgnoreCase);
			replaced = true;
		}
		return replaced ? result : $"{result} {quoted}";
	}

	internal static string QuoteArg(string arg)
	{
		var sb = new StringBuilder(arg.Length + 4);
		sb.Append('"');
		int backslashes = 0;
		foreach (char c in arg)
		{
			if (c == '\\')
			{
				backslashes++;
			}
			else if (c == '"')
			{
				sb.Append('\\', backslashes * 2 + 1);
				sb.Append('"');
				backslashes = 0;
			}
			else
			{
				if (backslashes > 0)
				{
					sb.Append('\\', backslashes);
					backslashes = 0;
				}
				sb.Append(c);
			}
		}
		if (backslashes > 0)
		{
			sb.Append('\\', backslashes * 2);
		}
		sb.Append('"');
		return sb.ToString();
	}

	static void Launch(string exePath, string arguments, string workingDir)
	{
		try
		{
			ExplorerShell.Open(exePath, string.IsNullOrEmpty(arguments) ? null : arguments, workingDir);
		}
		catch (Exception)
		{
			try
			{
				Process.Start(new ProcessStartInfo(exePath, arguments)
				{
					UseShellExecute = true,
					WorkingDirectory = workingDir,
				})?.Dispose();
			}
			catch (Exception ex)
			{
				Log.Warn($"启动预览工具失败：{exePath}", ex);
			}
		}
	}
}
