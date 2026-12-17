using System.Diagnostics;
using System.Security.Principal;
using MyDesktop.Services;
using static MyDesktop.Native.NativeMethods;

namespace MyDesktop.Core;

internal sealed record SearchFile(string Path, DateTime? Modified);

internal sealed record SearchBatch(List<SearchFile> Files, bool Truncated = false);

internal sealed record SearchEndpoint(int Pid, long Started, nint Window)
{
	public bool Alive()
	{
		try
		{
			using var process = Process.GetProcessById(Pid);
			GetWindowThreadProcessId(Window, out uint owner);
			return owner == Pid && process.StartTime.ToFileTimeUtc() == Started && !process.HasExited;
		}
		catch
		{
			return false;
		}
	}
}

internal sealed record ToolState(string Status, SearchEndpoint? Endpoint = null, string? Executable = null, SearchEndpoint? Control = null);

internal static class FileSearch
{
	public const int Limit = 32;
	public const int Budget = 500;
	public const int MaxBytes = 1024 * 1024;

	public static bool CanQuery(string query) => query.Length is >= 2 and <= 255
			&& query.EnumerateRunes().Count(r => !System.Text.Rune.IsWhiteSpace(r)) >= 2
			&& query.IndexOfAny(Path.GetInvalidFileNameChars()) < 0 && !query.Any(char.IsControl) && !query.Contains('$');

	// 只在专属窗口类中查找，不探测外部程序、注册表安装位置或其他搜索工具。
	public static ToolState Detect(bool checkInstall, CancellationToken token)
	{
		try
		{
			token.ThrowIfCancellationRequested();
			nint window = FindWindowEx(0, 0, BundledEverything.WindowClass, null);
			if (window == 0)
			{
				if (!checkInstall || !BundledEverything.Available())
				{
					return new(L.SearchComponentMissing);
				}
				return new(L.SearchReadyToStart, Executable: BundledEverything.Executable);
			}
			GetWindowThreadProcessId(window, out uint owner);
			using var process = Process.GetProcessById(checked((int)owner));
			return Inspect(process, window, token);
		}
		catch (Exception) when (!token.IsCancellationRequested)
		{
			return new(L.SearchRestricted);
		}
	}

	static ToolState Inspect(Process process, nint window, CancellationToken token)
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
		if (!QueryFullProcessImageName(handle, 0, path, ref length)
				|| !string.Equals(path.ToString(), BundledEverything.Executable, StringComparison.OrdinalIgnoreCase)
				|| !BundledEverything.Available())
		{
			return new(L.SearchRestricted);
		}
		var endpoint = new SearchEndpoint(process.Id, process.StartTime.ToFileTimeUtc(), window);
		if (!endpoint.Alive())
		{
			return new(L.SearchRestricted);
		}
		return EverythingSearch.Ready(window, token) ? new(L.PreviewToolRunning, endpoint, Control: endpoint)
				: new(L.SearchEverythingUnavailable, Control: endpoint);
	}
}
