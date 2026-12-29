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

	// 只限制跨进程枚举和逐项校验的开销，超出时原菜单仍可以对整组执行。
	const int MaxSelectionCount = 64;
	const int MaxDirectoryCount = 512;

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
		if (verb == "properties")
		{
			InvokeProperties(path, SupportsSystemProperties(path), dispatching);
			return;
		}
		UseApplication(application =>
		{
			dispatching();
			Execute(application, path, null, workingDirectory, verb);
		});
	}

	// 此电脑和回收站的 Self 对应图标本身。其他系统图标可能把真实目录作为解析名，或带额外的命名空间层级。
	internal static bool SupportsSystemProperties(string path) =>
			path.Equals("::{20D04FE0-3AEA-1069-A2D8-08002B30309D}", StringComparison.OrdinalIgnoreCase)
			|| path.Equals("::{645FF040-5081-101B-9F08-00AA002F954E}", StringComparison.OrdinalIgnoreCase);

	public static void InvokeFolderProperties(string folder, Action dispatching) => InvokeProperties(folder, true, dispatching);

	static void InvokeProperties(string path, bool self, Action dispatching)
	{
		UseApplication(application => WithPropertyItem(application, path, self, item =>
		{
			dispatching();
			item.InvokeVerb("properties");
		}));
	}

	/// <summary>
	/// 背景菜单和系统图标取目录对象自身。文件和快捷方式按完整文件名解析，防止隐藏扩展名或同名目录改变目标。
	/// </summary>
	internal static void WithPropertyItem(object application, string path, bool self, Action<dynamic> action)
	{
		var trimmed = Path.TrimEndingDirectorySeparator(path);
		var name = self ? trimmed : Path.GetDirectoryName(trimmed);
		bool system = SupportsSystemProperties(trimmed);
		if (string.IsNullOrEmpty(name) || (system ? !self : !Path.IsPathFullyQualified(trimmed)))
		{
			return;
		}
		WithFolder(application, name, folder =>
		{
			object? item = self ? folder.Self : folder.ParseName(Path.GetFileName(trimmed));
			if (item == null)
			{
				return;
			}
			try
			{
				var actual = (string?)((dynamic)item).Path;
				if (string.Equals(actual, trimmed, system ? StringComparison.OrdinalIgnoreCase : StringComparison.Ordinal)
						&& (!self || (bool)((dynamic)item).IsFileSystem != system))
				{
					action(item);
				}
			}
			finally
			{
				Marshal.ReleaseComObject(item);
			}
		});
	}

	/// <summary>
	/// 用独立的自动化集合一次打开合并属性页。不改变任何现有视图的选择，也不逐个打开。
	/// </summary>
	public static void InvokeSelectionProperties(string[] paths, Action dispatching)
	{
		if (SelectionDirectory(paths) is not string directory)
		{
			return;
		}
		UseApplication(application => WithSelection(application, directory, paths, items =>
		{
			dispatching();
			items.InvokeVerbEx("properties", Type.Missing);
		}));
	}

	// Shell 的集合会枚举目录，逐项核实还要跨进程。网络目录、过大的集合或目录直接沿用当前菜单的 PIDL。
	internal static string? SelectionDirectory(string[] paths)
	{
		if (paths.Length is < 2 or > MaxSelectionCount || Path.GetDirectoryName(paths[0]) is not string directory || directory.Length < 3
				|| !char.IsAsciiLetter(directory[0]) || directory[1] != ':' || directory[2] != '\\'
				|| Path.GetFullPath(directory) != directory || paths.Any(p => Path.GetDirectoryName(p) != directory)
				|| paths.Distinct(StringComparer.OrdinalIgnoreCase).Count() != paths.Length || new DriveInfo(directory[..3]).DriveType != DriveType.Fixed)
		{
			return null;
		}
		// 逐层检查，避免通过父级的目录联接进入网络路径，或为枚举而召回云端内容。
		const FileAttributes skip = FileAttributes.ReparsePoint | FileAttributes.Offline | FileAttributes.Device | (FileAttributes)0x40000 | (FileAttributes)0x400000;
		for (int start = 3; ; )
		{
			int end = directory.IndexOf('\\', start);
			var prefix = end < 0 ? directory : directory[..end];
			if (((FileAttributes)NativeMethods.GetFileAttributes(prefix) & skip) != 0)
			{
				return null;
			}
			if (end < 0)
			{
				break;
			}
			start = end + 1;
		}
		var selected = new HashSet<string>(paths, StringComparer.Ordinal);
		int count = 0;
		foreach (var entry in new DirectoryInfo(directory).EnumerateFileSystemInfos())
		{
			if (++count > MaxDirectoryCount || (selected.Remove(entry.FullName) && (entry.Attributes & skip) != 0))
			{
				return null;
			}
		}
		return selected.Count == 0 ? directory : null;
	}

	/// <summary>
	/// Filter 只缩小候选范围，不能作为选区依据。例如 Shell 可能额外匹配指向同一文件的快捷方式。
	/// 对同一个快照按原始完整路径逐项消去，出现多项、漏项、重复或替换一律放弃转交。
	/// </summary>
	internal static void WithSelection(object application, string directory, string[] paths, Action<dynamic> action)
	{
		WithFolder(application, directory, folder =>
		{
			object? collection = folder.Items();
			if (collection == null)
			{
				return;
			}
			try
			{
				// 全选可见项时直接使用原集合，避免名称筛选漏掉其中的目录。只在最终核对通过后执行一次。
				if (MatchesSelection(collection, paths) || FilterSelection(collection, paths))
				{
					action(collection);
				}
			}
			finally
			{
				Marshal.ReleaseComObject(collection);
			}
		});
	}

	static bool FilterSelection(dynamic items, string[] paths)
	{
		const int flags = (int)(NativeMethods.SHCONTF_FOLDERS | NativeMethods.SHCONTF_NONFOLDERS | NativeMethods.SHCONTF_INCLUDEHIDDEN);
		var names = paths.Select(p => Path.GetFileName(p)).ToArray();
		// 分号是筛选分隔符，快捷方式可能按目标名称匹配，这两类仍只尝试完整目录快照。
		if (names.Any(n => n.Length == 0 || n.AsSpan().ContainsAny(';', '*', '?') || n.EndsWith(".lnk", StringComparison.OrdinalIgnoreCase)))
		{
			return false;
		}
		// 末字落单的名称 Shell 认不出来，末字换成问号再给一份。这只是补取候选，绝不放宽完整路径的逐项核对。
		items.Filter(flags, string.Join(';', names.Concat(names.Where(EndsUnpaired).Select(n => n[..^1] + "?"))));
		return MatchesSelection(items, paths);
	}

	/// <summary>
	/// Shell 按名称筛选时，拿每个字编码的低 8 位去问是不是双字节字符的前半，是就连同后一个字一起比。
	/// 这样两两配下来，末字还想配后面的字时，整个名称就匹配不上。只在简体中文、日文等双字节代码页的系统上出现。
	/// 2026-12-29 用 400 个随机名称验证过，推算和实际全部一致。
	/// </summary>
	static bool EndsUnpaired(string name)
	{
		int i = 0;
		while (i < name.Length)
		{
			i += NativeMethods.IsDBCSLeadByte((byte)name[i]) ? 2 : 1;
		}
		return i > name.Length;
	}

	static bool MatchesSelection(dynamic items, string[] paths)
	{
		if ((int)items.Count != paths.Length)
		{
			return false;
		}
		var missing = new HashSet<string>(paths, StringComparer.Ordinal);
		for (int i = 0; i < paths.Length; i++)
		{
			object? item = items.Item(i);
			if (item == null)
			{
				return false;
			}
			try
			{
				if ((string?)((dynamic)item).Path is not string path || !missing.Remove(path))
				{
					return false;
				}
			}
			finally
			{
				Marshal.ReleaseComObject(item);
			}
		}
		return missing.Count == 0 && (int)items.Count == paths.Length;
	}

	static void WithFolder(object application, string name, Action<dynamic> action)
	{
		object? folder = ((dynamic)application).NameSpace(name);
		if (folder != null)
		{
			try
			{
				action(folder);
			}
			finally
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
