using System.ComponentModel;
using System.Reflection;
using System.Runtime.InteropServices;
using System.Security.Cryptography;
using System.Text;
using Microsoft.NET.HostModel.Bundle;
using Microsoft.Win32;
using static MyDesktop.Native.NativeMethods;

// dotnet run --project tools/Win10DesktopProbe -c Release -- <MyDesktop.exe 或 MyDesktop.dll>
// 只检查玻璃层级时，在候选文件路径前加 --glass-zorder。只核对要不要重画背景的判断时用 --samples，不用给路径，也不建窗口。
// 不运行格律入口。测试进程和线程池都绑定到新建的非输入桌面，只允许使用本探针创建的模拟窗口。
static class Program
{
	[StructLayout(LayoutKind.Sequential, CharSet = CharSet.Unicode)]
	struct StartupInfo
	{
		public int Size;
		public string? Reserved, Desktop, Title;
		public uint X, Y, Width, Height, Columns, Rows, Color, Flags;
		public ushort Show, ReservedSize;
		public nint ReservedData, Input, Output, Error;
	}

	[StructLayout(LayoutKind.Sequential)]
	struct ProcessInfo
	{
		public nint Process, Thread;
		public uint Pid, Tid;
	}

	[DllImport("user32.dll", CharSet = CharSet.Unicode, SetLastError = true)]
	static extern nint CreateDesktop(string name, nint device, nint mode, uint flags, uint access, nint attributes);
	[DllImport("user32.dll")]
	static extern bool CloseDesktop(nint desktop);
	[DllImport("user32.dll")]
	static extern nint GetThreadDesktop(uint thread);
	[DllImport("kernel32.dll")]
	static extern uint GetCurrentThreadId();
	[DllImport("user32.dll", CharSet = CharSet.Unicode)]
	static extern bool GetUserObjectInformation(nint handle, int index, StringBuilder buffer, int bytes, out int required);
	[DllImport("kernel32.dll", CharSet = CharSet.Unicode, SetLastError = true)]
	static extern bool CreateProcess(string exe, StringBuilder command, nint proc, nint thread, bool inherit, uint flags, nint env, string? dir,
			ref StartupInfo startup, out ProcessInfo info);
	[DllImport("kernel32.dll")]
	static extern bool CloseHandle(nint handle);
	[DllImport("kernel32.dll")]
	static extern uint WaitForSingleObject(nint handle, uint milliseconds);
	[DllImport("kernel32.dll")]
	static extern bool GetExitCodeProcess(nint handle, out int code);
	[DllImport("advapi32.dll")]
	static extern int RegOverridePredefKey(nint root, nint replacement);

	static int Main(string[] args)
	{
		if (args is ["--samples"])
		{
			return Samples.Run();
		}
		if (args is ["--glass-zorder", var glassCandidate])
		{
			return Run(Path.GetFullPath(glassCandidate), "glass");
		}
		if (args is [string candidate])
		{
			var file = Path.GetFullPath(candidate);
			using var stream = File.OpenRead(file);
			string hash = Convert.ToHexString(SHA256.HashData(stream));
			Console.WriteLine($"OS={Environment.OSVersion.Version} runtime={Environment.Version} {Path.GetFileName(file)} SHA256={hash}");
			int samples = Samples.Run();
			// 各用各的私有桌面，同时跑
			var runs = Array.ConvertAll(new[] { "10", "11" }, version => Task.Run(() => Run(file, version)));
			return samples | runs[0].GetAwaiter().GetResult() | runs[1].GetAwaiter().GetResult();
		}
		if (args is not [string path, string name, string version] || !name.StartsWith("Partita42-") || !Guid.TryParseExact(name[10..], "N", out _))
		{
			Console.Error.WriteLine("请提供候选 MyDesktop.exe 或 MyDesktop.dll 的路径");
			return 2;
		}
		using var deadline = new Timer(_ => Environment.Exit(3), null, 80000, Timeout.Infinite);
		VerifyDesktop(name);
		Task.Run(() => VerifyDesktop(name)).GetAwaiter().GetResult();
		if (path == "peer")
		{
			return new Scenarios(typeof(Program)).RunPeer(name, version);
		}
		using var output = new StreamWriter(Report(name), false, Encoding.UTF8) { AutoFlush = true };
		Console.SetOut(output);
		try
		{
			// 本进程中把 HKCU 映射到只读的无关子键，屏蔽实际的壁纸和图标设置，不写注册表。
			using var empty = Registry.LocalMachine.OpenSubKey(@"SOFTWARE\Microsoft\Windows NT\CurrentVersion\Fonts")!;
			if (RegOverridePredefKey(unchecked((int)0x80000001), empty.Handle.DangerousGetHandle()) != 0)
			{
				throw new InvalidOperationException("无法隔离注册表读取");
			}
			var assembly = LoadCandidate(path);
			var host = assembly.GetType("MyDesktop.Core.DesktopHost", true)!;
			if (version == "glass")
			{
				return new Scenarios(host).CheckGlassOrder();
			}
			// 只在探针子进程的 DesktopHost 静态初始化时模拟版本号，不改操作系统或候选程序集。
			var actual = Environment.OSVersion;
			bool win10 = version == "10";
			bool emulate = (actual.Version.Build < 22000) != win10;
			var field = emulate ? typeof(Environment).GetField("s_osVersion", BindingFlags.NonPublic | BindingFlags.Static) : null;
			field?.SetValue(null, new OperatingSystem(PlatformID.Win32NT, new Version(10, 0, win10 ? 19045 : 26300, 0)));
			bool selected = (bool)host.GetField("IsWindows10")!.GetValue(null)!;
			field?.SetValue(null, actual);
			if (selected != win10)
			{
				throw new InvalidOperationException("未进入指定系统分支");
			}
			Console.WriteLine($"Win{version} emulatedVersion={emulate}, private desktop, MVID={assembly.ManifestModule.ModuleVersionId}");
			return new Scenarios(host).Run(win10, name);
		}
		catch (Exception ex)
		{
			Console.WriteLine(ex);
			return 1;
		}
	}

	static string Report(string name) => Path.Combine(Path.GetTempPath(), name + ".txt");

	static void VerifyDesktop(string name)
	{
		var buffer = new StringBuilder(128);
		if (!GetUserObjectInformation(GetThreadDesktop(GetCurrentThreadId()), 2, buffer, buffer.Capacity * 2, out _) || buffer.ToString() != name
				|| FindWindowEx(0, 0, "Progman", null) != 0 || FindWindowEx(0, 0, "Shell_TrayWnd", null) != 0)
		{
			throw new InvalidOperationException("私有桌面校验失败");
		}
	}

	static ProcessInfo StartChild(string path, string name, string version)
	{
		var startup = new StartupInfo { Size = Marshal.SizeOf<StartupInfo>(), Desktop = name };
		string exe = Environment.ProcessPath!;
		var cmd = new StringBuilder($"\"{exe}\"");
		if (Path.GetFileName(exe).Equals("dotnet.exe", StringComparison.OrdinalIgnoreCase))
		{
			cmd.Append($" \"{typeof(Program).Assembly.Location}\"");
		}
		cmd.Append($" \"{path}\" {name} {version}");
		if (!CreateProcess(exe, cmd, 0, 0, false, 0x08000000, 0, null, ref startup, out var child))
		{
			throw new Win32Exception();
		}
		return child;
	}

	internal static void WithPeer(string name, string mode, Action<uint, EventWaitHandle, Action<nint>> test)
	{
		using var ready = new EventWaitHandle(false, EventResetMode.ManualReset, name + "-ready");
		using var finish = new EventWaitHandle(false, EventResetMode.ManualReset, name + "-finish");
		using var command = new EventWaitHandle(false, EventResetMode.ManualReset, name + "-command");
		using var drained = new EventWaitHandle(false, EventResetMode.AutoReset, name + "-drained");
		var peer = StartChild("peer", name, mode);
		try
		{
			if (!ready.WaitOne(4000))
			{
				throw new TimeoutException("私有桌面辅助进程未就绪");
			}
			// 用同一消息队列内的标记确认前面的命令已处理，避免固定等待造成误判。
			test(peer.Pid, command, hwnd =>
			{
				if (GetWindowThreadProcessId(hwnd, out uint owner) == 0 || owner != peer.Pid || !PostMessage(hwnd, WM_APP + 42, 0, 0) || !drained.WaitOne(3000))
				{
					throw new TimeoutException("未收到私有桌面辅助进程的队列回执");
				}
			});
		}
		finally
		{
			finish.Set();
			bool exited = WaitForSingleObject(peer.Process, 5000) == 0 && GetExitCodeProcess(peer.Process, out int code) && code == 0;
			CloseHandle(peer.Thread);
			CloseHandle(peer.Process);
			if (!exited)
			{
				throw new InvalidOperationException("私有桌面辅助进程未正常退出");
			}
		}
	}

	static int Run(string path, string version)
	{
		string name = "Partita42-" + Guid.NewGuid().ToString("N");
		var desktop = CreateDesktop(name, 0, 0, 0, 0xCF, 0);
		if (desktop == 0)
		{
			throw new Win32Exception();
		}
		ProcessInfo child = default;
		try
		{
			child = StartChild(path, name, version);
			if (WaitForSingleObject(child.Process, 90000) != 0 || !GetExitCodeProcess(child.Process, out int status))
			{
				throw new TimeoutException("隔离测试进程未按期完成");
			}
			Console.Write(File.ReadAllText(Report(name)));
			return status;
		}
		finally
		{
			if (child.Thread != 0)
			{
				CloseHandle(child.Thread);
			}
			if (child.Process != 0)
			{
				CloseHandle(child.Process);
			}
			CloseDesktop(desktop);
			File.Delete(Report(name));
		}
	}

	// 支持普通编译的 DLL 和本仓库发布脚本产出的未压缩 .NET 单文件 EXE。
	static Assembly LoadCandidate(string path)
	{
		if (Path.GetFileName(path).Equals("MyDesktop.dll", StringComparison.OrdinalIgnoreCase))
		{
			return Assembly.Load(File.ReadAllBytes(path));
		}
		if (!Bundler.IsBundle(path, out long offset))
		{
			throw new InvalidDataException("需要单文件发布的 MyDesktop.exe 或直接传 MyDesktop.dll");
		}
		using var reader = new BinaryReader(File.OpenRead(path));
		reader.BaseStream.Position = offset;
		if (reader.ReadUInt32() != 6 || reader.ReadUInt32() != 0)
		{
			throw new InvalidDataException("不支持的单文件清单版本");
		}
		int count = reader.ReadInt32();
		reader.ReadString();
		// deps.json 和 runtimeconfig.json 的位置、长度以及标志，共五个 64 位字段。
		reader.BaseStream.Position += 40;
		for (int i = 0; i < count; ++i)
		{
			long start = reader.ReadInt64();
			long size = reader.ReadInt64();
			long compressed = reader.ReadInt64();
			byte kind = reader.ReadByte();
			if (reader.ReadString() == "MyDesktop.dll" && kind == 1 && compressed == 0)
			{
				reader.BaseStream.Position = start;
				return Assembly.Load(reader.ReadBytes(checked((int)size)));
			}
		}
		throw new InvalidDataException("候选单文件未找到未压缩的 MyDesktop.dll");
	}
}
