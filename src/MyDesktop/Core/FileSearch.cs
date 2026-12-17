using System.Diagnostics;
using System.Security.Cryptography.X509Certificates;
using System.Security.Principal;
using Microsoft.Win32;
using MyDesktop.Services;
using static MyDesktop.Native.NativeMethods;

namespace MyDesktop.Core;

internal sealed record SearchFile(string Path, DateTime? Modified);

internal sealed record SearchBatch(List<SearchFile> Files, bool Truncated = false);

internal sealed record SearchEndpoint(string Tool, int Pid, long Started, nint Window, int Port)
{
	public bool Alive()
	{
		try
		{
			using var process = Process.GetProcessById(Pid);
			if (process.StartTime.ToFileTimeUtc() != Started || process.HasExited)
			{
				return false;
			}
			if (Window == 0)
			{
				return ListarySearch.ListeningPort(Pid) == Port;
			}
			GetWindowThreadProcessId(Window, out uint owner);
			return owner == Pid;
		}
		catch
		{
			return false;
		}
	}
}

internal sealed record ToolState(string Status, SearchEndpoint? Endpoint = null);

/// <summary>
/// 探测只检查已运行的同用户客户端和接口。设置中的安装状态单独检测，查询路径不扫描安装目录。
/// </summary>
internal static class FileSearch
{
	public const string Auto = "Auto";
	public const string Desktop = "Desktop";
	public const string Everything = "Everything";
	public const string Listary = "Listary";
	public const int Limit = 32;
	public const int Budget = 500;
	public const int MaxBytes = 1024 * 1024;

	public static bool CanQuery(string query) => query.Length is >= 2 and <= 255
			&& query.EnumerateRunes().Count(r => !System.Text.Rune.IsWhiteSpace(r)) >= 2
			&& query.IndexOfAny(Path.GetInvalidFileNameChars()) < 0 && !query.Any(char.IsControl) && !query.Contains('$');

	public static string[] Choices(string? choice) => choice switch
	{
		Auto => [Everything, Listary],
		Everything => [Everything],
		Listary => [Listary],
		_ => [],
	};

	public static SearchEndpoint? Select(string choice, CancellationToken token)
	{
		foreach (string tool in Choices(choice))
		{
			token.ThrowIfCancellationRequested();
			if (Detect(tool, false, token).Endpoint is { } endpoint)
			{
				return endpoint;
			}
		}
		return null;
	}

	public static ToolState Detect(string tool, bool checkInstall, CancellationToken token)
	{
		try
		{
			if (tool == Everything)
			{
				foreach (var name in new[] { "EVERYTHING_TASKBAR_NOTIFICATION", "EVERYTHING_TASKBAR_NOTIFICATION_(1.5a)" })
				{
					nint window = FindWindowEx(0, 0, name, null);
					if (window != 0)
					{
						GetWindowThreadProcessId(window, out uint owner);
						using var process = Process.GetProcessById(checked((int)owner));
						return Inspect(tool, process, window, token);
					}
				}
			}
			var processes = Process.GetProcessesByName(tool);
			try
			{
				using var current = Process.GetCurrentProcess();
				foreach (var process in processes)
				{
					token.ThrowIfCancellationRequested();
					if (process.SessionId == current.SessionId)
					{
						return Inspect(tool, process, 0, token);
					}
				}
			}
			finally
			{
				foreach (var process in processes)
				{
					process.Dispose();
				}
			}
			return new(checkInstall && Installed(tool) ? L.PreviewToolInstalledNotRunning : L.PreviewToolNotFound);
		}
		catch (Exception) when (!token.IsCancellationRequested)
		{
			return new(L.SearchRestricted);
		}
	}

	static ToolState Inspect(string tool, Process process, nint window, CancellationToken token)
	{
		using var current = Process.GetCurrentProcess();
		if (process.SessionId != current.SessionId)
		{
			return new(L.SearchRestricted);
		}
		using var handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, (uint)process.Id);
		if (handle.IsInvalid || !OpenProcessToken(handle, TOKEN_QUERY, out var access))
		{
			return new(L.SearchRestricted);
		}
		using (access)
		using (var identity = new WindowsIdentity(access.DangerousGetHandle()))
		using (var self = WindowsIdentity.GetCurrent())
		{
			if (identity.User is not { } owner || self.User is not { } user || !owner.Equals(user))
			{
				return new(L.SearchRestricted);
			}
		}
		var path = new System.Text.StringBuilder(32768);
		int length = path.Capacity;
		if (!QueryFullProcessImageName(handle, 0, path, ref length) || !Trusted(path.ToString(), tool, out var version))
		{
			return new(L.SearchRestricted);
		}
		token.ThrowIfCancellationRequested();
		int port = 0;
		if (tool == Everything)
		{
			if (window == 0 || !EverythingSearch.Ready(window, token))
			{
				return new(L.SearchEverythingUnavailable);
			}
		}
		else
		{
			if (version < new Version(7, 1, 0, 43))
			{
				return new(L.SearchListaryVersion);
			}
			port = ListarySearch.ListeningPort(process.Id);
			if (port == 0)
			{
				return new(L.SearchListaryApi);
			}
		}
		var endpoint = new SearchEndpoint(tool, process.Id, process.StartTime.ToFileTimeUtc(), window, port);
		return endpoint.Alive() ? new(L.PreviewToolRunning, endpoint) : new(L.SearchRestricted);
	}

	internal static bool Trusted(string path, string tool, out Version version)
	{
		var info = FileVersionInfo.GetVersionInfo(path);
		version = new Version(info.FileMajorPart, info.FileMinorPart, info.FileBuildPart, info.FilePrivatePart);
		if (!string.Equals(info.OriginalFilename, tool + ".exe", StringComparison.OrdinalIgnoreCase) || Updater.WinTrust.Verify(path) != 0)
		{
			return false;
		}
		// 文件签名已由系统在本地验证，再检查签名者，避免把同名进程当成搜索客户端。
#pragma warning disable SYSLIB0057
		using var signed = X509Certificate.CreateFromSignedFile(path);
#pragma warning restore SYSLIB0057
		using var cert = X509CertificateLoader.LoadCertificate(signed.GetRawCertData());
		string publisher = cert.GetNameInfo(X509NameType.SimpleName, false);
		return tool == Everything ? publisher is "voidtools PTY LTD" or "voidtools" or "David Carpenter"
				: publisher == "Beijing Xiaozhuo Technology Co., Ltd.";
	}

	static bool Installed(string tool)
	{
		string exe = tool + ".exe";
		var paths = new HashSet<string>(StringComparer.OrdinalIgnoreCase);
		foreach (var dir in new[] { Environment.SpecialFolder.ProgramFiles, Environment.SpecialFolder.ProgramFilesX86, Environment.SpecialFolder.LocalApplicationData })
		{
			string root = Environment.GetFolderPath(dir);
			paths.Add(Path.Combine(root, tool, exe));
			paths.Add(Path.Combine(root, "Programs", tool, exe));
			if (tool == Everything)
			{
				paths.Add(Path.Combine(root, "Everything 1.5a", exe));
			}
		}
		foreach (var hive in new[] { Registry.CurrentUser, Registry.LocalMachine })
		{
			foreach (string root in new[] { @"Software\Microsoft\Windows\CurrentVersion\", @"Software\WOW6432Node\Microsoft\Windows\CurrentVersion\" })
			{
				using var app = hive.OpenSubKey(root + @"App Paths\" + exe);
				if (app?.GetValue(null) is string file)
				{
					paths.Add(file.Trim('"'));
				}
				using var uninstall = hive.OpenSubKey(root + "Uninstall");
				foreach (string key in uninstall?.GetSubKeyNames() ?? [])
				{
					using var item = uninstall!.OpenSubKey(key);
					if (item?.GetValue("DisplayName") is string name && name.StartsWith(tool, StringComparison.OrdinalIgnoreCase)
							&& item.GetValue("InstallLocation") is string folder)
					{
						paths.Add(Path.Combine(folder.Trim('"'), exe));
					}
				}
			}
		}
		return paths.Any(p => SearchProtection.Local(p) && File.Exists(p) && Trusted(p, tool, out _));
	}
}
