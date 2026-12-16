using System.ComponentModel;
using System.Diagnostics;
using System.Reflection;
using System.Runtime.InteropServices;
using MyDesktop.Native;
using static MyDesktop.Native.NativeMethods;

sealed partial class Scenarios(Type host)
{
	const BindingFlags Static = BindingFlags.Static | BindingFlags.Public | BindingFlags.NonPublic;
	const uint Transient = 0x080000A0;
	Type diagnostics => host.Assembly.GetType("MyDesktop.Core.DesktopDiagnostics", true)!;
	readonly int width = GetSystemMetrics(SM_CXVIRTUALSCREEN);
	readonly int height = GetSystemMetrics(SM_CYVIRTUALSCREEN);
	nint worker, view, list;
	int failures, checks, paints, erases;
	WindowProc? callback;

	[DllImport("user32.dll")]
	static extern bool UpdateWindow(nint hwnd);
	[DllImport("user32.dll")]
	static extern nint SetParent(nint child, nint parent);
	[DllImport("gdi32.dll")]
	static extern uint SetPixel(nint dc, int x, int y, uint color);
	[DllImport("gdi32.dll")]
	static extern nint CreateSolidBrush(uint color);
	[DllImport("user32.dll")]
	static extern bool GetUpdateRect(nint hwnd, nint rect, bool erase);
	[DllImport("user32.dll")]
	static extern bool PeekMessageW(nint msg, nint hwnd, uint min, uint max, uint remove);
	[DllImport("user32.dll")]
	static extern nint DispatchMessageW(nint msg);

	static object? Call(Type type, string method, params object[] args) => type.GetMethod(method, Static)!.Invoke(null, args);

	void Check(bool ok, string test)
	{
		checks++;
		if (!ok)
		{
			failures++;
		}
		Console.WriteLine($"{(ok ? "PASS" : "FAIL")} {test}");
	}

	nint Window(nint hwnd, uint message, nint wParam, nint lParam)
	{
		if (message == WM_APP + 42)
		{
			peerDrained?.Set();
			return 0;
		}
		if (message == WM_COMMAND && (int)wParam is 0x701A or 0x701B or 0x7020)
		{
			received.Add((hwnd, (int)wParam));
			peerCommand?.Set();
			return 0;
		}
		if (hwnd == view && message == 15)
		{
			paints++;
		}
		if (hwnd == view && message == 20)
		{
			erases++;
		}
		return DefWindowProc(hwnd, message, wParam, lParam);
	}

	nint Create(string name, nint parent = 0, uint exStyle = 0, int? w = null)
	{
		uint style = parent == 0 ? 0x86000000u : 0x56010000u;
		var hwnd = CreateWindowEx(exStyle, name, "", style, 0, 0, w ?? width, height, parent, 0, GetModuleHandle(null), 0);
		if (hwnd == 0)
		{
			throw new Win32Exception(Marshal.GetLastWin32Error(), name);
		}
		if (parent == 0 && !SetWindowPos(hwnd, HWND_TOP, 0, 0, 0, 0, SWP_SHOWWINDOW | SWP_NOACTIVATE | SWP_NOMOVE | SWP_NOSIZE))
		{
			throw new Win32Exception();
		}
		return hwnd;
	}

	static void Pump()
	{
		nint msg = Marshal.AllocHGlobal(128);
		try
		{
			while (PeekMessageW(msg, 0, 0, 0, 1))
			{
				DispatchMessageW(msg);
			}
		}
		finally
		{
			Marshal.FreeHGlobal(msg);
		}
	}

	string Layout()
	{
		var layout = Call(diagnostics, "ReadLayout")!;
		return layout.GetType().GetProperty("Kind")!.GetValue(layout)!.ToString()!;
	}

	bool InOrder(nint top, nint bottom)
	{
		for (int i = 0; i < 100 && top != 0; i++)
		{
			top = GetWindow(top, GW_HWNDNEXT);
			if (top == bottom)
			{
				return true;
			}
		}
		return false;
	}

	void HideList()
	{
		if ((nint)Call(host, "FindFolderView")! != list)
		{
			throw new InvalidOperationException("拒绝操作非探针图标列表");
		}
		Call(host, "SetIconsVisible", false);
		Pump();
	}

	// 只在自建子视图上读写一个测试像素，不截屏。模拟上层缓存残留黑色，验证重画消息是否真的能更新该像素。
	uint Sample(bool clear)
	{
		if (view == 0 || GetWindowThreadProcessId(view, out uint pid) == 0 || pid != Environment.ProcessId)
		{
			throw new InvalidOperationException("拒绝读取非测试窗口");
		}
		nint dc = GetDC(view);
		if (dc == 0)
		{
			throw new Win32Exception();
		}
		try
		{
			if (clear)
			{
				SetPixel(dc, 16, 16, 0);
			}
			return GetPixel(dc, 16, 16);
		}
		finally
		{
			ReleaseDC(view, dc);
		}
	}

	void Transition(string name, bool expected, uint style = Transient, int? w = null, Action? after = null, bool cooldown = false, bool transfer = false)
	{
		if (!cooldown)
		{
			host.GetField("_lastBackgroundRequest", Static)!.SetValue(null, -3000L);
		}
		nint temporary = Create("WorkerW", exStyle: style, w: w);
		Pump();
		if (transfer)
		{
			// 仅重新挂载探针同进程创建的模拟子窗口。真实格律不更改 Explorer 的父子关系。
			SetWindowPos(temporary, worker, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
			SetParent(view, worker);
			Pump();
			Check(GetParent(view) == worker && Layout() == "TwoLayer", "transfer into two-layer layout");
		}
		Thread.Sleep(40);
		DestroyWindow(temporary);
		Pump();
		after?.Invoke();
		Pump();
		uint before = Sample(true);
		var timer = Stopwatch.StartNew();
		var above = GetWindow(worker, GW_HWNDPREV);
		var below = GetWindow(worker, GW_HWNDNEXT);
		paints = erases = 0;
		bool queued = SpinWait.SpinUntil(() => GetUpdateRect(view, 0, false), expected ? 1600 : 600);
		long delay = timer.ElapsedMilliseconds;
		bool async = paints == 0 && erases == 0;
		UpdateWindow(view);
		bool delivered = paints == (expected ? 1 : 0) && erases == paints;
		bool stable = above == GetWindow(worker, GW_HWNDPREV) && below == GetWindow(worker, GW_HWNDNEXT);
		uint pixel = Sample(false);
		bool changed = before == 0 && pixel == (expected ? 0xAA5500u : 0);
		Check(queued == expected && async && delivered && stable && changed && (!queued || delay >= 200),
				$"{name} queued={queued} wait={delay}ms paint={paints} erase={erases} stable={stable} testPixel={before:X6}->{pixel:X6}");
	}

	void Stress()
	{
		var find = host.GetMethod("FindFolderView", Static)!.CreateDelegate<Func<nint>>();
		int wrong = 0;
		nint dialog = Create("CtrlNotifySink");
		nint folder = Create("SHELLDLL_DefView", dialog);
		Create("SysListView32", folder);
		Pump();
		long allocated = GC.GetAllocatedBytesForCurrentThread();
		var timer = Stopwatch.StartNew();
		for (int i = 0; i < 20000; i++)
		{
			if (find() != list)
			{
				wrong++;
			}
		}
		long bytes = GC.GetAllocatedBytesForCurrentThread() - allocated;
		Check(wrong == 0 && bytes < 2_000_000, $"cached lookup x20000 errors={wrong}, {timer.ElapsedMilliseconds}ms, {bytes} allocated bytes");
		DestroyWindow(dialog);

		// #42 日志里只剩单层 WorkerW 时的 26 组存续时间，压缩事件间隔并重复使用同一窗口。
		int[] durations = [69, 66, 44, 41, 47, 51, 45, 49, 42, 51, 49, 48, 38, 40, 42, 53, 91, 40, 102, 39, 49, 42, 40, 40, 38, 40];
		nint temporary = Create("WorkerW", exStyle: Transient);
		Pump();
		host.GetField("_lastBackgroundRequest", Static)!.SetValue(null, -3000L);
		paints = erases = 0;
		allocated = GC.GetTotalAllocatedBytes(true);
		timer.Restart();
		foreach (int duration in durations)
		{
			Thread.Sleep(duration);
			ShowWindowAsync(temporary, SW_HIDE);
			Pump();
			ShowWindowAsync(temporary, SW_SHOWNA);
			Pump();
		}
		DestroyWindow(temporary);
		Pump();
		bool repaint = SpinWait.SpinUntil(() => GetUpdateRect(view, 0, false), 1600);
		UpdateWindow(view);
		Thread.Sleep(500);
		Pump();
		long elapsed = timer.ElapsedMilliseconds;
		bytes = GC.GetTotalAllocatedBytes(true) - allocated;
		Check(repaint && paints == 1 && erases == 1, $"same HWND x{durations.Length}, {elapsed}ms, {bytes} allocated bytes, paint={paints}, erase={erases}");

		var invalidate = host.GetMethod("InvalidateWorkerBackground", Static)!.CreateDelegate<Func<nint, nint, bool>>();
		host.GetField("_lastBackgroundRequest", Static)!.SetValue(null, -3000L);
		int accepted = 0;
		Parallel.For(0, 128, i =>
		{
			if (invalidate(worker, list))
			{
				Interlocked.Increment(ref accepted);
			}
		});
		Check(accepted == 1 && GetUpdateRect(view, 0, false), $"parallel requests x128 accepted={accepted}");
		UpdateWindow(view);
	}

	void Register()
	{
		callback = Window;
		foreach (string name in new[] { "Shell_TrayWnd", "Progman", "WorkerW", "SHELLDLL_DefView", "SysListView32", "CtrlNotifySink", "Chrome_WidgetWin_1", "Qt5QWindowIcon" })
		{
			var wc = new WNDCLASS { lpszClassName = name, hInstance = GetModuleHandle(null), lpfnWndProc = callback, hbrBackground = CreateSolidBrush(0xAA5500) };
			if (RegisterClass(ref wc) == 0)
			{
				throw new Win32Exception(Marshal.GetLastWin32Error(), name);
			}
		}
	}

	public int Run(bool win10, string desktop)
	{
		// 禁用自动屏幕采样，避免访问私有桌面之外的像素。
		Array.Fill((int[])diagnostics.GetField("ProbeDelays", Static)!.GetValue(null)!, 120000);
		Register();
		CheckShell(desktop, win10);
		Create("Shell_TrayWnd");
		nint progman = Create("Progman");
		nint lower = Create("WorkerW", exStyle: Transient);
		worker = Create("WorkerW");
		view = Create("SHELLDLL_DefView", worker);
		list = Create("SysListView32", view);
		Pump();
		if (!win10)
		{
			SetParent(view, progman);
			Create("WorkerW", progman);
			Pump();
			Check((nint)Call(host, "FindDesktopWindow")! == progman, "Win11 desktop on Progman");
			HideList();
			Check(!IsWindowVisible(list) && (nint)host.GetProperty("HiddenIconList", Static)!.GetValue(null)! == 0, "Win11 no handoff tracking");
			Check(!(bool)Call(host, "InvalidateWorkerBackground", worker, list)! && !GetUpdateRect(view, 0, false), "Win11 redraw disabled");
			Call(host, "SetIconsVisible", true);
			Pump();
			Check(IsWindowVisible(list) && GetParent(view) == progman, "Win11 original list restored");
			Console.WriteLine($"checks={checks} failures={failures}");
			return failures;
		}
		nint dialog = Create("CtrlNotifySink");
		nint folder = Create("SHELLDLL_DefView", dialog);
		nint otherList = Create("SysListView32", folder);
		Pump();
		Check(Layout() == "TwoLayer", $"dialog above desktop, layout={Layout()}");
		Check((nint)Call(host, "FindFolderView")! == list, "cold lookup ignores dialog with its own list");
		DestroyWindow(dialog);
		HideList();
		Check(!IsWindowVisible(list) && IsWindowVisible(view), "only fake list hidden");
		DestroyWindow(lower);
		Pump();
		paints = erases = 0;
		InvalidateRect(worker, 0, true);
		UpdateWindow(worker);
		UpdateWindow(view);
		Check(paints == 0 && erases == 0, "clipped parent repaint alone");
		if (GetWindowThreadProcessId(progman, out uint pid) == 0 || pid != Environment.ProcessId)
		{
			throw new InvalidOperationException("挂钩目标不属于测试进程");
		}
		Call(diagnostics, "HookExplorer");
		Check((nint)diagnostics.GetField("_workerHook", Static)!.GetValue(null)! != 0, "private WinEvent hook");
		dialog = Create("CtrlNotifySink");
		folder = Create("SHELLDLL_DefView", dialog);
		otherList = Create("SysListView32", folder);
		Pump();
		Transition("dialog still open", true);
		Check(IsWindowVisible(otherList) && !GetUpdateRect(folder, 0, false), "unrelated list untouched");
		DestroyWindow(dialog);
		nint cover = Create("Qt5QWindowIcon");
		SetParent(view, progman);
		Pump();
		Check(Layout() == "Progman" && (nint)Call(host, "FindFolderView")! == list, "view moved to Progman");
		Transition("covered work area", true, transfer: true);
		Check(Layout() == "SimpleWorker" && (nint)Call(host, "FindFolderView")! == list, "single worker after transfer");
		DestroyWindow(cover);
		Transition("rate limit", false, cooldown: true);
		cover = Create("Chrome_WidgetWin_1");
		Transition("cover closed during debounce", true, after: () => DestroyWindow(cover));
		Transition("back to Progman before repaint", false, after: () => SetParent(view, progman));
		SetParent(view, worker);
		Pump();
		Transition("layered wallpaper", false, Transient | 0x80000);
		Transition("small unrelated worker", false, w: width / 2);
		Transition("restore and retake same HWND", false, after: () =>
		{
			Call(host, "SetIconsVisible", true);
			Pump();
			HideList();
		});
		void Tray(int msg, int value) => Call(diagnostics, "OnTrayMessage", msg, (nint)value, (nint)0);
		Transition("wallpaper changed", false, after: () => Tray(WM_SETTINGCHANGE, 0x14));
		Transition("session locked", false, after: () => Tray(WM_WTSSESSION_CHANGE, 7));
		Tray(WM_WTSSESSION_CHANGE, 8);
		Transition("RDP disconnect", false, after: () => Tray(WM_WTSSESSION_CHANGE, 4));
		Tray(WM_WTSSESSION_CHANGE, 3);
		Transition("display changed", false, after: () => Tray(WM_DISPLAYCHANGE, 32));
		Transition("overlapping wallpaper change", false, after: () =>
		{
			nint layer = Create("WorkerW", exStyle: Transient | 0x80000);
			Pump();
			DestroyWindow(layer);
		});
		Transition("second wallpaper layer retained", false, after: () =>
		{
			lower = Create("WorkerW", exStyle: Transient);
			SetWindowPos(lower, worker, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
		});
		DestroyWindow(lower);
		Pump();
		Transition("list replaced", false, after: () =>
		{
			DestroyWindow(list);
			list = Create("SysListView32", view);
			HideList();
		});
		Check(!IsWindowVisible(list) && GetParent(list) == view && GetParent(view) == worker && InOrder(worker, progman), "visibility, parent and z order");
		host.GetField("_lastBackgroundRequest", Static)!.SetValue(null, -3000L);
		nint temp = Create("WorkerW", exStyle: Transient);
		Pump();
		Thread.Sleep(40);
		DestroyWindow(temp);
		Pump();
		var storm = Stopwatch.StartNew();
		for (int i = 0; i < 10; i++)
		{
			Call(diagnostics, "Trigger", "连续桌面事件");
			Thread.Sleep(95);
		}
		bool during = GetUpdateRect(view, 0, false);
		long streamTime = storm.ElapsedMilliseconds;
		Thread.Sleep(500);
		Check(during, $"redraw during {streamTime}ms event stream={during}, final queued={GetUpdateRect(view, 0, false)}, elapsed={storm.ElapsedMilliseconds}ms");
		UpdateWindow(view);
		Transition("Explorer hook replaced", false, after: () =>
		{
			// 在同一个测试进程模拟 Explorer PID 已经变化，旧的延时请求不能作用到重装钩子后的视图。
			diagnostics.GetField("_hookedExplorer", Static)!.SetValue(null, uint.MaxValue);
			Call(diagnostics, "HookExplorer");
		});
		Transition("new transition after rehook", true);
		Stress();
		Transition("shutdown", false, after: () => Call(diagnostics, "Stop"));
		Console.WriteLine($"checks={checks} failures={failures}");
		GC.KeepAlive(callback);
		return failures;
	}
}
