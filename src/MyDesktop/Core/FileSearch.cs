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

/// <summary>
/// 检测结果的内部原因，只用于诊断日志，不对应界面文字。
/// </summary>
internal enum ToolIssue
{
	None,
	NotRunning,
	ComponentMissing,
	DetectFailed,
	OtherSession,
	ProcessAccess,
	OtherUser,
	PathMismatch,
	ComponentInvalid,
	EndpointChanged,
	NoResponse,
	Version,
	Loading,
	LaunchFailed,
}

internal sealed record ToolState(string Status, SearchEndpoint? Endpoint = null, string? Executable = null, SearchEndpoint? Control = null,
		ToolIssue Issue = ToolIssue.None);

internal static class FileSearch
{
	public const int Limit = 32;
	public const int Budget = 500;
	public const int MaxBytes = 1024 * 1024;

	// 日志只写状态类别，不写搜索词、路径或窗口标题。
	public static string Describe(ToolIssue issue) => issue switch
	{
		ToolIssue.None => "已就绪",
		ToolIssue.NotRunning => "组件未运行",
		ToolIssue.ComponentMissing => "组件缺失或校验失败",
		ToolIssue.DetectFailed => "检测出错",
		ToolIssue.OtherSession => "受限：组件在其他登录会话",
		ToolIssue.ProcessAccess => "受限：无法查询组件进程",
		ToolIssue.OtherUser => "受限：组件属于其他用户",
		ToolIssue.PathMismatch => "受限：组件路径不符",
		ToolIssue.ComponentInvalid => "受限：组件文件校验失败",
		ToolIssue.EndpointChanged => "受限：组件进程已变化",
		ToolIssue.NoResponse => "未就绪：组件无响应",
		ToolIssue.Version => "未就绪：组件版本不符",
		ToolIssue.Loading => "未就绪：索引数据库未加载",
		ToolIssue.LaunchFailed => "启动组件失败",
	};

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
				if (!checkInstall)
				{
					return new(L.SearchComponentMissing, Issue: ToolIssue.NotRunning);
				}
				if (!BundledEverything.Available())
				{
					return new(L.SearchComponentMissing, Issue: ToolIssue.ComponentMissing);
				}
				return new(L.SearchReadyToStart, Executable: BundledEverything.Executable, Issue: ToolIssue.NotRunning);
			}
			GetWindowThreadProcessId(window, out uint owner);
			using var process = Process.GetProcessById(checked((int)owner));
			return Inspect(process, window, token);
		}
		catch (Exception) when (!token.IsCancellationRequested)
		{
			return new(L.SearchRestricted, Issue: ToolIssue.DetectFailed);
		}
	}

	static ToolState Inspect(Process process, nint window, CancellationToken token)
	{
		using var current = Process.GetCurrentProcess();
		if (process.SessionId != current.SessionId)
		{
			return new(L.SearchRestricted, Issue: ToolIssue.OtherSession);
		}
		using var handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, (uint)process.Id);
		if (handle.IsInvalid || !OpenProcessToken(handle, TOKEN_QUERY, out var access))
		{
			return new(L.SearchRestricted, Issue: ToolIssue.ProcessAccess);
		}
		using (access)
		using (var identity = new WindowsIdentity(access.DangerousGetHandle()))
		using (var self = WindowsIdentity.GetCurrent())
		{
			if (identity.User is not { } owner || self.User is not { } user || !owner.Equals(user))
			{
				return new(L.SearchRestricted, Issue: ToolIssue.OtherUser);
			}
		}
		var path = new System.Text.StringBuilder(32768);
		int length = path.Capacity;
		if (!QueryFullProcessImageName(handle, 0, path, ref length)
				|| !string.Equals(path.ToString(), BundledEverything.Executable, StringComparison.OrdinalIgnoreCase))
		{
			return new(L.SearchRestricted, Issue: ToolIssue.PathMismatch);
		}
		if (!BundledEverything.Available())
		{
			return new(L.SearchRestricted, Issue: ToolIssue.ComponentInvalid);
		}
		var endpoint = new SearchEndpoint(process.Id, process.StartTime.ToFileTimeUtc(), window);
		if (!endpoint.Alive())
		{
			return new(L.SearchRestricted, Issue: ToolIssue.EndpointChanged);
		}
		var issue = EverythingSearch.Readiness(window, token);
		return issue == ToolIssue.None ? new(L.PreviewToolRunning, endpoint, Control: endpoint)
				: new(L.SearchEverythingUnavailable, Control: endpoint, Issue: issue);
	}
}
