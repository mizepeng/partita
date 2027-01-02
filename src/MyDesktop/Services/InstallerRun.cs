using System.ComponentModel;
using System.Diagnostics;

namespace MyDesktop.Services;

/// <summary>
/// 静默启动安装程序并等它结束，自动更新和换成 Rust 版共用。
/// 装成的话，安装程序会先让本程序退出，等不到结果。等到了就说明没有装成，本程序一直在正常运行。
/// </summary>
internal static class InstallerRun
{
	/// <summary>
	/// 管理员确认点了「否」时的退出码。安装程序以普通权限启动，再由它自己请求管理员权限，所以点「否」时启动已经成功，
	/// 它随后以 2（Inno 的 ecCancelledBeforeInstall）结束，不会报错误 1223。
	/// </summary>
	public const int Declined = 2;

	/// <summary>
	/// /autoupdate=1 表示不改开机启动，装完以原来的用户身份打开程序。
	/// </summary>
	public const string UpdateArguments = "/VERYSILENT /SUPPRESSMSGBOXES /NORESTART /autoupdate=1";

	/// <summary>
	/// 换版本时另外在 %TEMP% 留一份安装日志，没装成时查原因用。
	/// </summary>
	public const string SwitchArguments = UpdateArguments + " /LOG";

	const int ERROR_CANCELLED = 1223;

	/// <summary>
	/// 返回安装程序的退出码。started 在启动以后调用一次。启动不了时抛出异常。
	/// </summary>
	public static async Task<int> RunAsync(string file, string arguments, Action? started = null)
	{
		Process process;
		try
		{
			process = Process.Start(new ProcessStartInfo(file, arguments) { UseShellExecute = true })
					?? throw new InvalidOperationException("系统没有给出安装程序的进程");
		}
		catch (Win32Exception ex) when (ex.NativeErrorCode == ERROR_CANCELLED)
		{
			// 安装包的清单要求管理员权限时才会走到这里，现在的不会，留着以防以后改了
			return Declined;
		}
		using (process)
		{
			started?.Invoke();
			await process.WaitForExitAsync();
			return process.ExitCode;
		}
	}
}
