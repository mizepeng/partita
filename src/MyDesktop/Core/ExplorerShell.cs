using System.Runtime.InteropServices;
using MyDesktop.Native;

namespace MyDesktop.Core;

/// <summary>
/// 由资源管理器执行打开操作，让外部程序不继承 MyDesktop 的 Job 限制和提权状态。
/// 每次重新获取桌面对象，资源管理器重启后不会继续使用失效的 COM 代理。
/// </summary>
internal static class ExplorerShell
{
	static readonly Guid ShellWindowsClsid = new("9BA05972-F6A8-11CF-A442-00A0C90A8F39");

	public static void Open(string path, string workingDirectory) => Open(path, null, workingDirectory);

	/// <param name="arguments">命令行参数，为 null 时不带参数。</param>
	public static void Open(string path, string? arguments, string workingDirectory)
	{
		UseApplication(application => application.ShellExecute(path, arguments ?? Type.Missing, workingDirectory, Type.Missing, 1));
	}

	/// <summary>
	/// 由资源管理器打开文件或文件夹的「属性」对话框。商店版开着注册表写入虚拟化，在本进程里打开的话，
	/// 「兼容性」页勾的「以管理员身份运行」等写进包私有的注册表，包外不生效（2026-12 实测）；资源管理器进程里打开的写到真实位置。
	/// </summary>
	/// <param name="path">完整路径。</param>
	public static void ShowProperties(string path)
	{
		var trimmed = Path.TrimEndingDirectorySeparator(path);
		var folder = Path.GetDirectoryName(trimmed) ?? throw new ArgumentException($"没有上级文件夹：{path}", nameof(path));
		var name = Path.GetFileName(trimmed);
		UseApplication(application =>
		{
			dynamic shellFolder = application.Namespace(folder) ?? throw new InvalidOperationException($"资源管理器打不开文件夹：{folder}");
			try
			{
				dynamic item = shellFolder.ParseName(name) ?? throw new InvalidOperationException($"资源管理器在 {folder} 里找不到 {name}");
				try
				{
					item.InvokeVerb("properties");
				}
				finally
				{
					Marshal.ReleaseComObject(item);
				}
			}
			finally
			{
				Marshal.ReleaseComObject(shellFolder);
			}
		});
	}

	/// <summary>
	/// 取资源管理器桌面窗口的 Shell.Application：经它执行的操作在资源管理器进程里进行。
	/// </summary>
	static void UseApplication(Action<dynamic> action)
	{
		var windows = (IShellWindows)Activator.CreateInstance(Type.GetTypeFromCLSID(ShellWindowsClsid)!)!;
		object? desktop = null;
		object? document = null;
		object? application = null;
		try
		{
			object location = 0;
			object root = null!;
			int result = windows.FindWindowSW(ref location, ref root, 8, out _, 1, out var dispatch);
			desktop = dispatch;
			Marshal.ThrowExceptionForHR(result);
			if (result != 0 || desktop == null)
			{
				throw new InvalidOperationException(L.DesktopNotReadyRetry);
			}
			document = ((dynamic)desktop).Document;
			application = ((dynamic)document).Application;
			action(application!);
		}
		finally
		{
			foreach (var value in new[] { application, document, desktop, windows })
			{
				if (value != null)
				{
					Marshal.ReleaseComObject(value);
				}
			}
		}
	}
}
