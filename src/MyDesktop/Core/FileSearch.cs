using System.Diagnostics;
using System.Security.Cryptography.X509Certificates;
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
	IndexDamaged,
}

internal sealed record ToolState(string Status, SearchEndpoint? Endpoint = null, string? Executable = null, SearchEndpoint? Control = null,
		ToolIssue Issue = ToolIssue.None)
{
	// 本程序的组件在运行，没有回应或者索引还没加载好。用户自己装的 Everything 没有 Control，不算。
	public bool Unready => Endpoint == null && Control != null && Issue is ToolIssue.Loading or ToolIssue.NoResponse;
}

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
		ToolIssue.IndexDamaged => "索引重建以后还是坏的",
	};

	public static bool CanQuery(string query) => query.Length is >= 2 and <= 255
			&& query.EnumerateRunes().Count(r => !System.Text.Rune.IsWhiteSpace(r)) >= 2
			&& query.IndexOfAny(Path.GetInvalidFileNameChars()) < 0 && !query.Any(char.IsControl) && !query.Contains('$');

	// 内置实例的控制路径只识别格律自己的窗口类，不能通过外部发现路径启动或退出客户端。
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
			return Inspect(window, token, external: false);
		}
		catch (Exception) when (!token.IsCancellationRequested)
		{
			return new(L.SearchRestricted, Issue: ToolIssue.DetectFailed);
		}
	}

	// 只认个人版默认实例和早期 1.5a 的固定名称，不枚举其他应用的命名实例。
	public static ToolState DetectExternal(CancellationToken token)
	{
		try
		{
			token.ThrowIfCancellationRequested();
			nint window = FindWindowEx(0, 0, "EVERYTHING_TASKBAR_NOTIFICATION", null);
			if (window == 0)
			{
				window = FindWindowEx(0, 0, "EVERYTHING_TASKBAR_NOTIFICATION_(1.5a)", null);
			}
			if (window == 0)
			{
				return new(L.ExternalSearchMissing, Issue: ToolIssue.NotRunning);
			}
			return Inspect(window, token, external: true);
		}
		catch (Exception) when (!token.IsCancellationRequested)
		{
			return new(L.ExternalSearchRestricted, Issue: ToolIssue.DetectFailed);
		}
	}

	internal static bool TrustedExternal(string path)
	{
		if (!SearchProtection.Local(path) || !string.Equals(Path.GetFileName(path), "Everything.exe", StringComparison.OrdinalIgnoreCase)
				|| path.Equals(BundledEverything.Executable, StringComparison.OrdinalIgnoreCase)
				|| path.EndsWith(@"\Components\Everything\Everything.exe", StringComparison.OrdinalIgnoreCase))
		{
			return false;
		}
		using var guard = File.OpenRead(path);
		if (!string.Equals(FileVersionInfo.GetVersionInfo(path).OriginalFilename, "Everything.exe", StringComparison.OrdinalIgnoreCase)
				|| Updater.WinTrust.Verify(path) != 0)
		{
			return false;
		}
		// 系统已离线验证签名，再核对发布者。仅有窗口类名和文件名不足以确认查询目标。
#pragma warning disable SYSLIB0057
		using var signed = X509Certificate.CreateFromSignedFile(path);
#pragma warning restore SYSLIB0057
		using var certificate = X509CertificateLoader.LoadCertificate(signed.GetRawCertData());
		return certificate.GetNameInfo(X509NameType.SimpleName, false) is "voidtools PTY LTD" or "voidtools" or "David Carpenter";
	}

	static ToolState Inspect(nint window, CancellationToken token, bool external)
	{
		string restricted = external ? L.ExternalSearchRestricted : L.SearchRestricted;
		GetWindowThreadProcessId(window, out uint pid);
		using var process = Process.GetProcessById(checked((int)pid));
		using var current = Process.GetCurrentProcess();
		if (process.SessionId != current.SessionId)
		{
			return new(restricted, Issue: ToolIssue.OtherSession);
		}
		using var handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, (uint)process.Id);
		if (handle.IsInvalid || !OpenProcessToken(handle, TOKEN_QUERY, out var access))
		{
			return new(restricted, Issue: ToolIssue.ProcessAccess);
		}
		using (access)
		using (var identity = new WindowsIdentity(access.DangerousGetHandle()))
		using (var self = WindowsIdentity.GetCurrent())
		{
			if (identity.User is not { } owner || self.User is not { } user || !owner.Equals(user))
			{
				return new(restricted, Issue: ToolIssue.OtherUser);
			}
		}
		var path = new System.Text.StringBuilder(32768);
		int length = path.Capacity;
		if (!QueryFullProcessImageName(handle, 0, path, ref length)
				|| !external && !string.Equals(path.ToString(), BundledEverything.Executable, StringComparison.OrdinalIgnoreCase))
		{
			return new(restricted, Issue: ToolIssue.PathMismatch);
		}
		if (!(external ? TrustedExternal(path.ToString()) : BundledEverything.Available()))
		{
			return new(restricted, Issue: ToolIssue.ComponentInvalid);
		}
		var endpoint = new SearchEndpoint(process.Id, process.StartTime.ToFileTimeUtc(), window);
		if (!endpoint.Alive())
		{
			return new(restricted, Issue: ToolIssue.EndpointChanged);
		}
		var issue = EverythingSearch.Readiness(window, token);
		if (external)
		{
			return issue == ToolIssue.None ? new(L.ExternalSearchReady, endpoint)
					: new(issue == ToolIssue.Version ? restricted : L.SearchEverythingUnavailable, Issue: issue);
		}
		return issue == ToolIssue.None ? new(L.PreviewToolRunning, endpoint, Control: endpoint)
				: new(L.SearchEverythingUnavailable, Control: endpoint, Issue: issue);
	}
}
