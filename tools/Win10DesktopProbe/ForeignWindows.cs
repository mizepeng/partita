using System.Diagnostics;
using System.Reflection;
using static MyDesktop.Native.NativeMethods;

sealed partial class Scenarios
{
	readonly List<(nint Hwnd, int Id)> received = [];
	EventWaitHandle? peerCommand, peerDrained;

	public int RunPeer(string desktop, string mode)
	{
		Register();
		using var ready = EventWaitHandle.OpenExisting(desktop + "-ready");
		using var finish = EventWaitHandle.OpenExisting(desktop + "-finish");
		using var command = EventWaitHandle.OpenExisting(desktop + "-command");
		using var drained = EventWaitHandle.OpenExisting(desktop + "-drained");
		peerCommand = command;
		peerDrained = drained;
		if (mode == "Explorer")
		{
			Create("Shell_TrayWnd");
			Create("Progman");
			mode = "WorkerW";
		}
		nint root = Create(mode);
		nint folder = mode == "SHELLDLL_DefView" ? root : Create("SHELLDLL_DefView", root);
		Create("SysListView32", folder);
		Pump();
		ready.Set();
		// 模拟另一个应用在处理长任务。查找桌面、请求隐藏和投递命令都不能同步等它。
		Thread.Sleep(500);
		var timer = Stopwatch.StartNew();
		while (!finish.WaitOne(10) && timer.ElapsedMilliseconds < 6000)
		{
			Pump();
		}
		DestroyWindow(root);
		GC.KeepAlive(callback);
		return 0;
	}

	nint Lookup() => (nint)Call(host, "FindFolderView")!;

	void PostCommands()
	{
		Type type = host.GetNestedType("ViewCommand", BindingFlags.Public)!;
		foreach (var command in Enum.GetValues(type))
		{
			Call(host, "PostViewCommand", command);
		}
	}

	void ForeignCase(string desktop, string mode)
	{
		Program.WithPeer(desktop, mode, (pid, command, drain) =>
		{
			nint root = FindWindowEx(0, 0, mode, null);
			nint folder = mode == "SHELLDLL_DefView" ? root : FindWindowEx(root, 0, "SHELLDLL_DefView", null);
			nint items = FindWindowEx(folder, 0, "SysListView32", null);
			foreach (var handle in new[] { root, folder, items })
			{
				if (handle == 0 || GetWindowThreadProcessId(handle, out var owner) == 0 || owner != pid)
				{
					throw new InvalidOperationException("模拟窗口归属不符");
				}
			}
			var timer = Stopwatch.StartNew();
			nint found = Lookup();
			Call(host, "SetIconsVisible", false);
			PostCommands();
			long elapsed = timer.ElapsedMilliseconds;
			Check(found == 0 && elapsed < 400, $"{mode} no shell: rejected={found == 0}, {elapsed}ms");
			nint tray = Create("Shell_TrayWnd");
			nint progman = Create("Progman");
			Check(Lookup() == 0, $"{mode} empty Progman rejects foreign targets");
			Check(!Surface(root) && !Surface(folder) && !Surface(items), $"{mode} not a desktop input surface");
			PostCommands();
			Call(host, "SetIconsVisible", false);
			drain(root);
			// ShowWindowAsync 的显示请求可能比普通投递消息更晚处理。
			Check(!SpinWait.SpinUntil(() => !IsWindowVisible(items), 150), $"{mode} peer list still visible");
			Check(!command.WaitOne(0), $"{mode} peer received no commands");
			nint local = Create("SHELLDLL_DefView", progman);
			nint icons = Create("SysListView32", local);
			Check(Lookup() == icons, $"{mode} correct Progman after initialization");
			DestroyWindow(progman);
			DestroyWindow(tray);
		});
		Check(Lookup() == 0, $"{mode} no stale target after process exit");
	}

	// 实际 Explorer 在另一个进程。只让私有桌面的模拟进程接收显隐请求和三种命令。
	void CheckPeerDesktop(string desktop)
	{
		Program.WithPeer(desktop, "Explorer", (pid, command, drain) =>
		{
			nint root = FindWindowEx(0, 0, "WorkerW", null);
			nint folder = FindWindowEx(root, 0, "SHELLDLL_DefView", null);
			nint items = FindWindowEx(folder, 0, "SysListView32", null);
			if (root == 0 || folder == 0 || items == 0 || GetWindowThreadProcessId(items, out var owner) == 0 || owner != pid)
			{
				throw new InvalidOperationException("辅助进程未创建模拟桌面");
			}
			var timer = Stopwatch.StartNew();
			bool correct = Lookup() == items && Lookup() == items && Surface(items);
			Call(host, "SetIconsVisible", false);
			PostCommands();
			var elapsed = timer.ElapsedMilliseconds;
			Check(correct && elapsed < 400, $"peer shell cold and cached while busy, {elapsed}ms");
			Check(command.WaitOne(2000) && SpinWait.SpinUntil(() => !IsWindowVisible(items), 1000), "peer shell receives commands and hides icons");
			Call(host, "SetIconsVisible", true);
			Check(SpinWait.SpinUntil(() => IsWindowVisible(items), 1000), "peer shell restores icons");
			// 旧进程还没退出，新进程已接手任务栏和 Progman。不能再使用仍然存活的旧 WorkerW 缓存。
			nint shell = Create("Progman");
			nint local = Create("SHELLDLL_DefView", shell);
			nint icons = Create("SysListView32", local);
			Check(Lookup() == items, "foreign Progman above peer shell ignored");
			nint tray = Create("Shell_TrayWnd");
			Check(Lookup() == icons && !Surface(items), "new shell process owns view");
			DestroyWindow(local);
			command.Reset();
			PostCommands();
			Call(host, "SetIconsVisible", false);
			drain(root);
			Check(!command.WaitOne(0), "no commands to previous shell during restart");
			Check(Lookup() == 0 && !SpinWait.SpinUntil(() => !IsWindowVisible(items), 150), "old cached WorkerW rejected during restart");
			DestroyWindow(shell);
			DestroyWindow(tray);
		});
		Check(Lookup() == 0, "peer shell shutdown");
	}

	bool Surface(nint hwnd) => (bool)Call(host, "IsDesktopSurface", hwnd)!;

	// 只调用看门狗的桌面核对步骤，避开真实接管、文件监视和设置。旧版此处只判断桌面是否存在。
	void CheckRecovery(bool win10)
	{
		var manager = host.Assembly.GetType("MyDesktop.Services.FenceManager", true)!;
		var check = manager.GetMethod("CheckDesktop", Static)?.CreateDelegate<Func<bool>>();
		bool Watchdog() => check?.Invoke() ?? (nint)Call(host, "FindDesktopWindow")! != 0;
		nint Hook() => (nint)diagnostics.GetField("_workerHook", Static)!.GetValue(null)!;
		uint Pid() => (uint)diagnostics.GetField("_hookedExplorer", Static)!.GetValue(null)!;
		int? Generation() => (int?)diagnostics.GetField("_watchGeneration", Static)?.GetValue(null);
		nint tray = Create("Shell_TrayWnd");
		var timer = Stopwatch.StartNew();
		if (win10)
		{
			Call(diagnostics, "HookExplorer");
		}
		Check(!Watchdog() && Hook() == 0 && Pid() == 0, "early TaskbarCreated without Progman");
		Thread.Sleep(100);
		nint shell = Create("Progman");
		if (GetWindowThreadProcessId(shell, out uint pid) == 0 || pid != Environment.ProcessId)
		{
			throw new InvalidOperationException("补装目标不属于测试进程");
		}
		// 复现任务栏重建后的 1.5 秒检查，Win11 不应装 Win10 的监视钩子。
		SpinWait.SpinUntil(() => timer.ElapsedMilliseconds >= 1500, 2000);
		bool ready = Watchdog();
		nint hook = Hook();
		var generation = Generation();
		Check(ready && (win10 ? hook != 0 && Pid() == pid : hook == 0 && Pid() == 0),
				$"watchdog after {timer.ElapsedMilliseconds}ms, hook={hook != 0}, version-specific check={check != null}");
		for (int i = 0; i < 100; i++)
		{
			Watchdog();
		}
		Check(Hook() == hook && Generation() == generation, "100 watchdog checks without rehook");
		if (win10 && hook != 0)
		{
			// 模拟系统拒绝首次挂钩后的状态，普通看门狗不应每 5 秒不停重试，保留布局检查的重试机会。
			if (Pid() != Environment.ProcessId || !UnhookWinEvent(hook))
			{
				throw new InvalidOperationException("无法释放测试进程的钩子");
			}
			diagnostics.GetField("_workerHook", Static)!.SetValue(null, (nint)0);
			Watchdog();
			Check(Hook() == 0 && Generation() == generation, "failed hook waits for periodic layout retry");
			Call(diagnostics, "HookExplorer");
			Check(Hook() != 0 && Pid() == pid, "explicit retry installs missing hook");
		}
		DestroyWindow(shell);
		Check(!Watchdog() && Hook() == 0 && Pid() == 0, "disappeared Progman clears old watch");
		DestroyWindow(tray);
	}

	void CheckShell(string desktop, bool win10)
	{
		if (GetShellWindow() != 0)
		{
			throw new InvalidOperationException("私有桌面不应有真实外壳");
		}
		foreach (string mode in new[] { "CtrlNotifySink", "WorkerW", "Progman", "SHELLDLL_DefView" })
		{
			ForeignCase(desktop, mode);
		}
		CheckPeerDesktop(desktop);
		CheckRecovery(win10);
		nint tray = Create("Shell_TrayWnd");
		nint shell = Create("Progman");
		nint root = Create("WorkerW");
		nint folder = Create("SHELLDLL_DefView", root);
		nint icons = Create("SysListView32", folder);
		Pump();
		Check(Lookup() == icons && Lookup() == icons, "same-process WorkerW and cache hit");
		Check(Surface(root) && Surface(folder) && Surface(icons), "recognized desktop input targets");
		received.Clear();
		PostCommands();
		Pump();
		Check(received.SequenceEqual([(folder, 0x701A), (folder, 0x701B), (folder, 0x7020)]), "three commands reach current view");
		// 相同宿主和视图下只换掉列表，之前看到的目标也必须失效。
		var snapshot = host.GetMethod("LocateDesktopWindow", Static)!.Invoke(null, null);
		var current = host.GetMethod("IsCurrent", Static);
		DestroyWindow(icons);
		received.Clear();
		PostCommands();
		Pump();
		Check(received.Count == 0, "no commands to a view awaiting its list");
		nint replacement = Create("SysListView32", folder);
		if (current != null)
		{
			Check(!(bool)current.Invoke(null, [snapshot, icons])! && (bool)current.Invoke(null, [snapshot, replacement])!, "list replacement invalidates old target");
		}
		icons = replacement;
		nint other = Create("CtrlNotifySink");
		SetParent(root, other);
		Pump();
		received.Clear();
		PostCommands();
		Call(host, "SetIconsVisible", false);
		Pump();
		Check(GetAncestor(root, GA_PARENT) == other && Lookup() == 0 && IsWindowVisible(icons) && received.Count == 0, "nested cached WorkerW rejected");
		Check(!Surface(root) && !Surface(folder) && !Surface(icons), "nested WorkerW is not a desktop input surface");
		nint next = Create("SHELLDLL_DefView", shell);
		nint nextIcons = Create("SysListView32", next);
		received.Clear();
		PostCommands();
		Pump();
		Check(Lookup() == nextIcons && received.Count == 3 && received.All(x => x.Hwnd == next), "commands follow recreated desktop");
		if (current != null)
		{
			Check(!(bool)current.Invoke(null, [snapshot, icons])!, "previous host and view invalid after reparent");
		}
		DestroyWindow(other);
		DestroyWindow(shell);
		DestroyWindow(tray);
		Pump();
	}
}
