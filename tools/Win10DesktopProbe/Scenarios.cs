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

	// 1.22.0～1.27.1 的限频记在 DesktopHost，以后的记在 WallpaperHandoff，两种候选都能检查。
	void ResetLimit()
	{
		if (host.GetField("_lastBackgroundRequest", Static) is { } old)
		{
			old.SetValue(null, -3000L);
			return;
		}
		SetHandoff("_repainted", -3000L);
	}

	void SetHandoff(string field, object value)
	{
		var handoff = diagnostics.GetField("_handoff", Static)?.GetValue(null);
		handoff?.GetType().GetField(field, BindingFlags.Instance | BindingFlags.NonPublic)!.SetValue(handoff, value);
	}

	void Transition(string name, bool expected, uint style = Transient, int? w = null, Action? after = null, bool transfer = false, bool shown = false)
	{
		ResetLimit();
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
		Expect(name, expected, after, shown: shown);
	}

	// after 做完以后，看桌面视图在 [least, most] 毫秒里有没有被标脏，再让它画一次，核对只画一次、层级没变。
	void Expect(string name, bool expected, Action? after = null, int least = 50, int most = 1600, bool shown = false)
	{
		after?.Invoke();
		Pump();
		uint before = Sample(true);
		var timer = Stopwatch.StartNew();
		var above = GetWindow(worker, GW_HWNDPREV);
		var below = GetWindow(worker, GW_HWNDNEXT);
		paints = erases = 0;
		bool queued = SpinWait.SpinUntil(() => GetUpdateRect(view, 0, false), expected ? most : 600);
		long delay = timer.ElapsedMilliseconds;
		bool async = paints == 0 && erases == 0;
		UpdateWindow(view);
		bool delivered = paints == (expected ? 1 : 0) && erases == paints;
		bool stable = above == GetWindow(worker, GW_HWNDPREV) && below == GetWindow(worker, GW_HWNDNEXT) && IsWindowVisible(list) == shown;
		uint pixel = Sample(false);
		// 图标列表露出来时盖着取样点，读不到
		bool changed = shown || (before == 0 && pixel == (expected ? 0xAA5500u : 0));
		Check(queued == expected && async && delivered && stable && changed && (!queued || delay >= least),
				$"{name} queued={queued} wait={delay}ms paint={paints} erase={erases} stable={stable} testPixel={before:X6}->{pixel:X6}");
	}

	// 壁纸层都铺在图标视图的 WorkerW 下面、别的壁纸层上面，和资源管理器一样。
	nint Layer(uint style)
	{
		nint layer = Create("WorkerW", exStyle: style);
		SetWindowPos(layer, worker, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
		Pump();
		return layer;
	}

	// 虚拟机里两次变黑的窗口变化，照原来的间隔用真窗口走一遍。
	void Recorded(nint progman)
	{
		const uint fade = Transient | 0x80000;
		SetParent(view, progman);
		Pump();
		Check(Layout() == "Progman", "recorded 1 starts on Progman");
		ResetLimit();
		nint resident = Layer(Transient);
		SetParent(view, worker);
		Pump();
		Thread.Sleep(300);
		nint first = Layer(fade);
		nint second = Layer(fade);
		Tray(WM_SETTINGCHANGE, 0x14);
		Thread.Sleep(1000);
		DestroyWindow(second);
		Pump();
		Thread.Sleep(16);
		DestroyWindow(first);
		DestroyWindow(resident);
		Pump();
		Expect("recorded 1: solid colour back to picture", true);

		// 切回主题：铺了很久的常驻层先撤走，15 毫秒后换上新的。
		ResetLimit();
		resident = Layer(Transient);
		Thread.Sleep(1500);
		DestroyWindow(resident);
		Pump();
		Thread.Sleep(15);
		resident = Layer(Transient);
		Thread.Sleep(80);
		first = Layer(fade);
		second = Layer(fade);
		Thread.Sleep(1000);
		Check(!GetUpdateRect(view, 0, false), "recorded 2 leaves the desktop alone while layers change");
		DestroyWindow(second);
		Pump();
		Thread.Sleep(16);
		DestroyWindow(first);
		DestroyWindow(resident);
		Pump();
		Expect("recorded 2: back to previous theme", true);

		// 幻灯片放映换下一张：淡入的撤走了，常驻的还在，不动。停止放映时常驻的也撤走，这时重画一次。
		ResetLimit();
		resident = Layer(Transient);
		first = Layer(fade);
		Thread.Sleep(1000);
		DestroyWindow(first);
		Pump();
		Expect("slideshow layer still there", false);
		Expect("slideshow stopped", true, () => DestroyWindow(resident));
	}

	// 取点的结果是编的，不读屏幕。核对看到全黑时会请求重画，同一次变黑最多两回。
	void ScreenBlack()
	{
		void See(bool black)
		{
			var type = diagnostics.GetNestedType("Sample", BindingFlags.NonPublic)!;
			var sample = type.GetConstructors(BindingFlags.Instance | BindingFlags.Public)[0].Invoke([black, 5, 0u, 0u, "WorkerW", null, null, 0, ""]);
			diagnostics.GetMethod("Handle", Static)!.Invoke(null, ["检查", sample, false]);
		}
		ResetLimit();
		See(false);
		Expect("not black on screen", false);
		Expect("black on screen", true, () => See(true), 0);
		Expect("still black on screen", true, () => See(true), 600);
		ResetLimit();
		Expect("black on screen for the third time", false, () => See(true));
		See(false);
		nint layer = Layer(Transient);
		Expect("black on screen with wallpaper layer", false, () => See(true));
		DestroyWindow(layer);
		Expect("layer gone after black", true);
	}

	void Tray(int msg, int value) => Call(diagnostics, "OnTrayMessage", msg, (nint)value, (nint)0);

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
		ResetLimit();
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
			Check(!(bool)Call(host, "InvalidateWorkerBackground", worker)! && !GetUpdateRect(view, 0, false), "Win11 redraw disabled");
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
		// 刚重画过，1 秒里又撤走一层：推迟到 1 秒，不丢掉。
		Expect("second within one second", true, () =>
		{
			nint layer = Layer(Transient);
			Thread.Sleep(40);
			DestroyWindow(layer);
		}, 600);
		cover = Create("Chrome_WidgetWin_1");
		Transition("cover closed during debounce", true, after: () => DestroyWindow(cover));
		Transition("back to Progman before repaint", false, after: () => SetParent(view, progman));
		SetParent(view, worker);
		Pump();
		Transition("layered wallpaper", true, Transient | 0x80000);
		Transition("click-through worker not covering the screen", true, w: width / 2);
		Transition("restored by us during debounce", false, after: () => Call(host, "SetIconsVisible", true), shown: true);
		HideList();
		Transition("restore and retake same HWND", true, after: () =>
		{
			Call(host, "SetIconsVisible", true);
			Pump();
			HideList();
		});
		Transition("wallpaper changed", true, after: () => Tray(WM_SETTINGCHANGE, 0x14));
		Transition("display changed", true, after: () => Tray(WM_DISPLAYCHANGE, 32));
		// 这里没法真的锁屏，只核对解锁的消息有没有接上。锁着时怎么判断由 samples.txt 核对。
		foreach (int change in new[] { 1, 3, 5, 8 })
		{
			ResetLimit();
			SetHandoff("_locked", true);
			Expect($"layer gone while locked, session change {change}", true, () => Tray(WM_WTSSESSION_CHANGE, change));
		}
		ResetLimit();
		SetHandoff("_locked", true);
		Expect("still locked", false, () => Tray(WM_WTSSESSION_CHANGE, 7));
		SetHandoff("_locked", false);
		Expect("unlocked without any layer gone", false, () => Tray(WM_WTSSESSION_CHANGE, 8));
		Transition("overlapping wallpaper change", true, after: () =>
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
		ResetLimit();
		Expect("second wallpaper layer gone too", true, () => DestroyWindow(lower));
		ResetLimit();
		// 界面线程忙了 60 毫秒，轮到处理出现的事件时窗口已经没了。
		Expect("layer gone before its event was handled", true, () =>
		{
			nint layer = Create("WorkerW", exStyle: Transient);
			Thread.Sleep(60);
			DestroyWindow(layer);
		});
		Recorded(progman);
		ScreenBlack();
		Transition("list replaced", true, after: () =>
		{
			DestroyWindow(list);
			list = Create("SysListView32", view);
			HideList();
		});
		Check(!IsWindowVisible(list) && GetParent(list) == view && GetParent(view) == worker && InOrder(worker, progman), "visibility, parent and z order");
		ResetLimit();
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
		ResetLimit();
		lower = Layer(Transient);
		diagnostics.GetField("_hookedExplorer", Static)!.SetValue(null, uint.MaxValue);
		Call(diagnostics, "HookExplorer");
		Expect("layer older than the hook still there", false);
		Expect("layer older than the hook gone", true, () => DestroyWindow(lower));
		Stress();
		Transition("shutdown", false, after: () => Call(diagnostics, "Stop"));
		Console.WriteLine($"checks={checks} failures={failures}");
		GC.KeepAlive(callback);
		return failures;
	}
}
