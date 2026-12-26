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

	[DllImport("shell32.dll")]
	static extern int SHOpenFolderAndSelectItems(nint folder, uint count, nint children, uint flags);

	// count 为零时传入文件自身的完整 PIDL，由资源管理器打开父目录并选中它。
	public static void Locate(string path)
	{
		int result = NativeMethods.SHParseDisplayName(path, 0, out var pidl, 0, out _);
		try
		{
			if (result != 0 || pidl == 0 || SHOpenFolderAndSelectItems(pidl, 0, 0, 0) != 0)
			{
				throw new IOException();
			}
		}
		finally
		{
			Marshal.FreeCoTaskMem(pidl);
		}
	}

	public static void Open(string path, string workingDirectory) => Open(path, null, workingDirectory);

	/// <param name="arguments">命令行参数，为 null 时不带参数。</param>
	public static void Open(string path, string? arguments, string workingDirectory)
	{
		UseApplication(application => Execute(application, path, arguments, workingDirectory, null));
	}

	// 右键的 open、runas 要保留原动词，双击省略动词，使用文件类型的默认命令。
	internal static void Execute(object application, string path, string? arguments, string workingDirectory, string? verb)
			=> ((dynamic)application).ShellExecute(path, arguments ?? Type.Missing, workingDirectory, verb ?? Type.Missing, 1);

	/// <summary>
	/// 右键明确选择的命令。dispatching 只在取得对象、即将发出命令时调用，之后即使 COM 断开也不能再执行一次。
	/// </summary>
	public static void InvokeMenuCommand(string verb, string path, string workingDirectory, Action dispatching)
	{
		UseApplication(application =>
		{
			if (verb == "properties")
			{
				WithFile(application, path, item =>
				{
					dispatching();
					item.InvokeVerb("properties");
				});
				return;
			}
			dispatching();
			Execute(application, path, null, workingDirectory, verb);
		});
	}

	/// <summary>
	/// 按磁盘上的完整文件名解析，避免同名目录或隐藏扩展名的快捷方式指向错误对象。属性始终作用于快捷方式本身。
	/// </summary>
	internal static void WithFile(object application, string path, Action<dynamic> action)
	{
		var trimmed = Path.TrimEndingDirectorySeparator(path);
		var parent = Path.GetDirectoryName(trimmed) ?? throw new ArgumentException($"没有上级文件夹：{path}", nameof(path));
		object? folder = null;
		object? item = null;
		try
		{
			folder = ((dynamic)application).NameSpace(parent) ?? throw new IOException($"资源管理器打不开文件夹：{parent}");
			item = ((dynamic)folder).ParseName(Path.GetFileName(trimmed));
			if (item == null || !string.Equals((string?)((dynamic)item).Path, trimmed, StringComparison.Ordinal))
			{
				throw new IOException($"资源管理器未能定位原项目：{path}");
			}
			action(item);
		}
		finally
		{
			if (item != null)
			{
				Marshal.ReleaseComObject(item);
			}
			if (folder != null)
			{
				Marshal.ReleaseComObject(folder);
			}
		}
	}

	// 使用桌面视图所在进程的自动化对象，直接创建 Shell.Application 会在本进程加载 Shell。
	static void UseApplication(Action<object> action)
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
			document = ((dynamic)desktop).Document ?? throw new InvalidOperationException(L.DesktopNotReadyRetry);
			application = ((dynamic)document).Application ?? throw new InvalidOperationException(L.DesktopNotReadyRetry);
			action(application);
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
