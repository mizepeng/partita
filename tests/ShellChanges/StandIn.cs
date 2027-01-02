using System.ComponentModel;
using System.Diagnostics;
using System.Runtime.InteropServices;
using MyDesktop.Core;
using MyDesktop.Native;
using static MyDesktop.Native.NativeMethods;

namespace MyDesktop.Services;

/// <summary>
/// 隔离桌面，和上面资源管理器的替身。替身是单独的进程，只有程序用来认资源管理器的两个窗口，换一个进程就等于资源管理器重启。
/// 这个桌面上没有真的资源管理器，角标通知由发的进程自己转发，规律一样，传不到用户的桌面。
/// </summary>
internal sealed partial class FenceManager
{
	[StructLayout(LayoutKind.Sequential, CharSet = CharSet.Unicode)]
	struct StartupInfo
	{
		public int Size;
		public string? Reserved;
		public string Desktop;
		public string? Title;
		public int X, Y, Width, Height, CharsX, CharsY, Fill, Flags;
		public short Show, Reserved2;
		public IntPtr ReservedData, Input, Output, Error;
	}

	struct ProcessInfo
	{
		public IntPtr Process, Thread;
		public int Id, ThreadId;
	}

	[DllImport("user32", CharSet = CharSet.Unicode, SetLastError = true)]
	static extern IntPtr CreateDesktop(string name, IntPtr device, IntPtr mode, uint flags, uint access, IntPtr security);

	[DllImport("user32")]
	static extern bool CloseDesktop(IntPtr desktop);

	[DllImport("kernel32")]
	static extern bool CloseHandle(IntPtr handle);

	[DllImport("kernel32", CharSet = CharSet.Unicode, SetLastError = true)]
	static extern bool CreateProcess(string? app, char[] command, IntPtr process, IntPtr thread, bool inherit, uint flags, IntPtr environment, string? folder,
			ref StartupInfo startup, out ProcessInfo info);

	[DllImport("user32")]
	static extern int GetMessage(out MSG message, IntPtr window, uint first, uint last);

	[DllImport("user32")]
	static extern IntPtr DispatchMessage(ref MSG message);

	[StructLayout(LayoutKind.Sequential)]
	struct MSG
	{
		public IntPtr Window;
		public uint Message;
		public IntPtr WParam, LParam;
		public uint Time;
		public int X, Y;
	}

	/// <summary>
	/// 整个进程都放在隔离桌面上：角标通知转给谁是按进程记的，只把一个线程挪过去，别的线程先发一条就连到真的资源管理器了。
	/// </summary>
	static Process StartOn(string desktop, params string[] arguments)
	{
		var self = Environment.ProcessPath!;
		var startup = new StartupInfo { Size = Marshal.SizeOf<StartupInfo>(), Desktop = desktop };
		var command = string.Join(' ', arguments.Prepend(self).Select(a => $"\"{a}\"")) + "\0";
		if (!CreateProcess(self, command.ToCharArray(), 0, 0, false, 0, 0, Path.GetDirectoryName(self), ref startup, out var info))
		{
			throw new Win32Exception(Marshal.GetLastWin32Error());
		}
		try
		{
			return Process.GetProcessById(info.Id);
		}
		finally
		{
			CloseHandle(info.Thread);
			CloseHandle(info.Process);
		}
	}

	/// <summary>
	/// 在新建的非输入桌面上再启动自己，返回它的退出码。
	/// </summary>
	static int RunOnOwnDesktop(string[] args)
	{
		var name = $"ShellChanges-{Guid.NewGuid():N}";
		var desktop = CreateDesktop(name, 0, 0, 0, 0x01ff, 0);
		if (desktop == 0)
		{
			throw new Win32Exception(Marshal.GetLastWin32Error());
		}
		try
		{
			using var inside = StartOn(name, [name, .. args]);
			// 先取一次句柄，结束以后才读得到退出码
			_ = inside.Handle;
			if (!inside.WaitForExit(300000))
			{
				inside.Kill(true);
				return 3;
			}
			return inside.ExitCode;
		}
		finally
		{
			CloseDesktop(desktop);
		}
	}

	const string ExplorerArgument = "--explorer";

	/// <summary>
	/// 作为资源管理器的替身运行，由测试结束；测试异常退出时也不留下进程。
	/// </summary>
	static int RunExplorer(int tester)
	{
		WindowProc procedure = DefWindowProc;
		foreach (var name in new[] { "Shell_TrayWnd", "Progman" })
		{
			var type = new WNDCLASS { lpfnWndProc = procedure, lpszClassName = name };
			if (RegisterClass(ref type) == 0 || CreateWindowEx((uint)WS_EX_TOOLWINDOW, name, null, (uint)WS_POPUP, 0, 0, 0, 0, 0, 0, 0, 0) == 0)
			{
				return Marshal.GetLastWin32Error();
			}
		}
		new Thread(() =>
		{
			using var owner = Process.GetProcessById(tester);
			owner.WaitForExit();
			Environment.Exit(0);
		}) { IsBackground = true }.Start();
		while (GetMessage(out var message, 0, 0, 0) > 0)
		{
			DispatchMessage(ref message);
		}
		GC.KeepAlive(procedure);
		return 0;
	}

	static Process? _explorer;

	static void StartExplorer(string desktop)
	{
		_explorer = StartOn(desktop, ExplorerArgument, Environment.ProcessId.ToString());
		Wait(() => DesktopHost.FindProgman(out uint id) != 0 && id == _explorer.Id, 15);
		Check(DesktopHost.FindProgman(out uint found) != 0 && found == _explorer.Id, "资源管理器的替身在运行");
	}

	static void StopExplorer()
	{
		_explorer!.Kill();
		_explorer.WaitForExit();
		_explorer.Dispose();
		_explorer = null;
		Wait(() => DesktopHost.FindProgman(out _) == 0, 5);
	}
}
