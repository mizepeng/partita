using System.ComponentModel;
using System.Diagnostics;
using System.Text;
using Microsoft.Win32;

namespace MyDesktop.Core;

/// <summary>
/// 快速索引只操作 Everything 1.4 为 PartitaSearch 创建的服务。不要用默认服务名或更改其他实例。
/// </summary>
internal static class EverythingIndexService
{
	internal enum State
	{
		Absent,
		Installed,
		Restricted,
	}

	public static State Inspect()
	{
		try
		{
			if (AppPaths.IsCustomDataDir)
			{
				return State.Restricted;
			}
			using var service = Registry.LocalMachine.OpenSubKey(@"SYSTEM\CurrentControlSet\Services\Everything (PartitaSearch)");
			if (service == null)
			{
				return State.Absent;
			}
			return service.GetValue("ImagePath") is string command && IsOurs(command) ? State.Installed : State.Restricted;
		}
		catch
		{
			return State.Restricted;
		}
	}

	internal static bool IsOurs(string command)
	{
		string quoted = "\"" + BundledEverything.Executable + "\" ";
		return command.StartsWith(quoted, StringComparison.OrdinalIgnoreCase)
				&& command[quoted.Length..].Split(' ', StringSplitOptions.RemoveEmptyEntries).Contains("-svc", StringComparer.OrdinalIgnoreCase);
	}

	internal static ProcessStartInfo Command(bool install) => new(BundledEverything.Executable)
	{
		WorkingDirectory = Path.GetDirectoryName(BundledEverything.Executable)!,
		UseShellExecute = true,
		Verb = "runas",
		WindowStyle = ProcessWindowStyle.Hidden,
		ArgumentList = { "-instance", "PartitaSearch", install ? "-install-service" : "-uninstall-service" },
	};

	// 只有在设置页确认操作后才进入此方法，绝不因普通查询、更新安装或恢复默认设置而请求提权。
	public static async Task<bool> ChangeAsync(bool install, CancellationToken token)
	{
		if (AppPaths.IsCustomDataDir || Inspect() != (install ? State.Absent : State.Installed) || !BundledEverything.Available())
		{
			throw new InvalidOperationException();
		}
		using var program = File.OpenRead(BundledEverything.Executable);
		if (!BundledEverything.Available() || !BundledEverything.Stop())
		{
			throw new IOException();
		}
		token.ThrowIfCancellationRequested();
		try
		{
			using var helper = Process.Start(Command(install)) ?? throw new IOException();
			await helper.WaitForExitAsync().WaitAsync(TimeSpan.FromSeconds(60));
			if (helper.ExitCode != 0 || Inspect() != (install ? State.Installed : State.Absent))
			{
				throw new IOException();
			}
		}
		catch (Win32Exception ex) when (ex.NativeErrorCode == 1223)
		{
			return false;
		}
		if (!File.Exists(BundledEverything.Config))
		{
			if (install)
			{
				BundledEverything.Initialize([], true);
			}
			return true;
		}
		// 只改切换索引模式需要的字段，保留用户在原生选项中设置的文件夹、排除规则等内容。
		var lines = File.ReadAllLines(BundledEverything.Config, new UTF8Encoding(false, true)).ToList();
		ApplyMode(lines, install);
		BundledEverything.WriteConfig(lines, true);
		return true;
	}

	internal static void ApplyMode(List<string> lines, bool fast)
	{
		int header = lines.FindIndex(line => line.Equals("[Everything]", StringComparison.OrdinalIgnoreCase));
		if (header < 0)
		{
			throw new InvalidDataException();
		}
		bool found = false;
		for (int i = header + 1; i < lines.Count && !lines[i].StartsWith('['); i++)
		{
			if (lines[i].StartsWith("auto_include_fixed_volumes=", StringComparison.OrdinalIgnoreCase))
			{
				lines[i] = "auto_include_fixed_volumes=" + (fast ? "1" : "0");
				found = true;
			}
			if (!fast && lines[i].StartsWith("ntfs_volume_includes=", StringComparison.OrdinalIgnoreCase))
			{
				lines[i] = lines[i].Replace('1', '0');
			}
		}
		if (!found)
		{
			lines.Insert(header + 1, "auto_include_fixed_volumes=" + (fast ? "1" : "0"));
		}
	}
}
