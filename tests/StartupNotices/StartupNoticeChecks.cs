using System.Diagnostics;
using System.Runtime.InteropServices;
using System.Windows;
using System.Windows.Threading;
using MyDesktop.Core;
using MyDesktop.Models;
using MyDesktop.Native;
using static MyDesktop.Native.NativeMethods;

namespace MyDesktop.Services;

/// <summary>
/// 启动动画播放时系统不弹通知，启动时的几条要等它播完再发，而且各发一次。
/// 由 Test-StartupNotices.ps1 编译运行，参数是临时目录、结果日志和语言。
/// </summary>
internal sealed partial class FenceManager
{
	// SHQueryUserNotificationState 的几种结果：忙（有全屏窗口）、全屏独占的游戏、可以通知
	const int Busy = 2;
	const int Game = 3;
	const int Ready = 5;

	static readonly Stopwatch Clock = Stopwatch.StartNew();
	static readonly List<(string Title, string Text, double At)> Shown = [];
	static string _report = string.Empty;
	static int _failed;
	static int _state = Ready;
	static bool _removed;

	[STAThread]
	static int Main(string[] args)
	{
		if (args.Length == 3)
		{
			return RunOnOwnDesktop(args);
		}
		if (args is not [_, var work, var report, var language])
		{
			return 2;
		}
		_report = report;
		try
		{
			AppPaths.UseDataDir(Directory.CreateDirectory(Path.Combine(work, "data")).FullName);
			Log.Init(AppPaths.DataDir);
			L.Init(language == "en" ? UiLanguage.English : UiLanguage.Chinese);
			_ = new Application { ShutdownMode = ShutdownMode.OnExplicitShutdown };
			SynchronizationContext.SetSynchronizationContext(new DispatcherSynchronizationContext());
			StartTaskbar();
			RunAll();
		}
		catch (Exception ex)
		{
			Check(false, $"意外的异常：{ex}");
		}
		Write(_failed == 0 ? "全部通过" : $"不符 {_failed} 项");
		return _failed == 0 ? 0 : 1;
	}

	static void RunAll()
	{
		var current = Updater.CurrentVersion.ToString(3);
		(string, string) updated = (L.UpdatedTitle(current), L.UpdatedText), back = (L.SwitchedBackTitle(current), L.SwitchedBackText),
				failed = (L.InstallFailedTitle, L.InstallFailedText(current));

		Write("== 播放启动动画");
		foreach (var (what, last, install, expected) in new (string, string, bool, (string, string)[])[]
		{
			("已更新到新版本", "1.0.0", false, [updated]),
			("已换回经典版", "2.0.0", false, [back]),
			("没有装成", current, true, [failed]),
			("更新后又赶上没有装成", "1.0.0", true, [updated, failed]),
		})
		{
			var manager = Launch(last, flying: true, install);
			Pump(1);
			Check(Shown.Count == 0, $"{what}：还在等着接管桌面时没有发{Describe()}");
			_state = Busy;
			Pump(1.5);
			Check(Shown.Count == 0, $"{what}：动画播放时没有发{Describe()}");
			manager.OnDesktopTakenOver();
			Pump(1);
			Check(Shown.Count == 0, $"{what}：动画播完、系统还没缓过来时没有发{Describe()}");
			_state = Ready;
			var ready = Clock.Elapsed.TotalSeconds;
			Wait(() => Shown.Count == expected.Length, 5);
			Check(Same(expected) && Shown[0].At - ready < 2, $"{what}：系统可以通知以后很快发出{Describe()}");
			manager.EndStartupFlight();
			Pump(1.5);
			Check(Same(expected), $"{what}：只发一次{Describe()}");
			Leave(manager);
			Check(Same(expected), $"{what}：退出时不再发一次{Describe()}");
		}

		Write("== 不播启动动画");
		foreach (var state in new[] { Ready, Busy, Game })
		{
			var manager = Launch("2.0.0", flying: false, install: true);
			_state = state;
			manager.EndStartupFlight();
			Pump(0.3);
			Check(Same(back, failed), $"系统状态 {state}：照旧马上发{Describe()}");
			manager.ShowNotification("后来的", "内容", () => { });
			Check(Shown.Count == 3, "以后的通知不用等");
			Leave(manager);
		}

		Write("== 系统状态来回跳");
		{
			var manager = Launch("2.0.0", flying: true, install: false);
			_state = Busy;
			manager.OnDesktopTakenOver();
			Pump(0.6);
			_state = Ready;
			Pump(0.3);
			_state = Busy;
			Pump(1);
			Check(Shown.Count == 0, $"刚说可以通知又忙起来，接着等{Describe()}");
			_state = Ready;
			Wait(() => Shown.Count > 0, 5);
			Check(Same(back), $"真的可以了再发{Describe()}");
			Leave(manager);
		}

		Write("== 用户在全屏用别的程序");
		foreach (var (state, limit) in new[] { (Busy, 7.0), (Game, 1.5) })
		{
			var manager = Launch("2.0.0", flying: true, install: true);
			_state = state;
			manager.OnDesktopTakenOver();
			var ended = Clock.Elapsed.TotalSeconds;
			Wait(() => Shown.Count == 2, 12);
			Check(Same(back, failed) && Shown[0].At - ended < limit, $"状态一直是 {state}：{limit} 秒以内照常发，由系统收进通知中心{Describe()}，动画在 {ended:0.0} 秒结束");
			Pump(1);
			Check(Same(back, failed), "只发一次");
			manager.ShowNotification("后来的", "内容", () => { });
			Check(Shown.Count == 3, "以后的通知不用等");
			Leave(manager);
		}

		Write("== 动画播放中退出");
		foreach (var ended in new[] { false, true })
		{
			var manager = Launch("2.0.0", flying: true, install: true);
			_state = Busy;
			if (ended)
			{
				manager.OnDesktopTakenOver();
			}
			Pump(0.5);
			Check(Shown.Count == 0, $"退出前没有发{Describe()}");
			Leave(manager);
			Check(Same(back, failed) && _removed, $"{(ended ? "播完还在等系统" : "还在播")}时退出：先发出去，再去掉托盘图标{Describe()}");
			_state = Ready;
			manager.EndStartupFlight();
			Pump(1);
			Check(Same(back, failed), $"退出以后不再发{Describe()}");
		}

		Write("== 桌面还没有就绪，程序还没有真正启动");
		{
			var manager = Launch("2.0.0", flying: false, install: true, late: true);
			Pump(1);
			Check(Shown.Count == 0, "还没有托盘图标");
			manager.Arrive("2.0.0");
			manager.EndStartupFlight();
			Pump(0.5);
			Check(Same(failed, back) || Same(back, failed), $"启动以后都发出来{Describe()}");
			Leave(manager);
		}

		Write("== 点通知");
		{
			int clicked = 0;
			var manager = Launch(current, flying: true, install: false);
			manager.ShowNotification("标题", "内容", () => clicked++);
			_state = Ready;
			manager.OnDesktopTakenOver();
			Wait(() => Shown.Count > 0, 5);
			SendMessage(manager._tray!.Handle, WM_APP + 1, 1, 0x0405);
			Check(Same(("标题", "内容")) && clicked == 1, $"点了以后做对应的事，{clicked} 次");
			Leave(manager);
		}

		Write("== 动画一直没有结束的消息");
		{
			Shown.Clear();
			_state = Busy;
			var queue = new NoticeQueue(n => Shown.Add((n.Title, n.Text, Clock.Elapsed.TotalSeconds)), () => _state, TimeSpan.FromSeconds(1.5));
			queue.Hold();
			queue.Post(new Notice("甲", "一", null));
			Pump(1);
			Check(Shown.Count == 0, "先等着");
			_state = Ready;
			Wait(() => Shown.Count > 0, 5);
			queue.Post(new Notice("乙", "二", null));
			Check(Same(("甲", "一"), ("乙", "二")), $"等得太久就不等了，后面的也不用等{Describe()}");
		}
	}

	/// <summary>
	/// 照 Start 的顺序准备到打开分区以前：托盘图标、启动时的几条通知。不调用 Start，它会接管真的桌面图标。
	/// </summary>
	static FenceManager Launch(string last, bool flying, bool install, bool late = false)
	{
		Shown.Clear();
		_removed = false;
		_state = Ready;
		var settings = new AppSettings
		{
			HardwareAcceleration = false,
			GlassAutoCapture = false,
			LastRunVersion = last,
			RuntimeNoticeDate = DateTime.Today,
			ElevatedNoticeShown = true,
		};
		var manager = new FenceManager(settings) { _flyInAtStartup = flying };
		manager._notices = new NoticeQueue(manager.ShowBalloon, () => _state);
		if (!late)
		{
			manager.Arrive(last);
			if (flying)
			{
				manager._notices.Hold();
			}
		}
		// App 在启动之后才说没有装成
		if (install)
		{
			manager.ReportInstallFailed();
		}
		return manager;
	}

	void Arrive(string last)
	{
		Settings.LastRunVersion = last;
		_tray = new TrayIcon("测试", "StartupNoticesCommand", "StartupNoticesState");
		NotifyIfUpgraded(false);
		NotifyIfElevated();
		NotifyIfRuntimeOutdated();
	}

	static void Leave(FenceManager manager)
	{
		manager.Shutdown();
		Pump(0.3);
	}

	static bool Same(params (string, string)[] expected) => Shown.Select(s => (s.Title, s.Text)).SequenceEqual(expected);

	static string Describe() => $"，发出的是 [{string.Join("、", Shown.Select(s => $"{s.Title}（{s.At:0.0} 秒）"))}]";

	#region 任务栏的替身

	static WindowProc? _taskbar;

	[DllImport("user32", CharSet = CharSet.Unicode)]
	static extern IntPtr SendMessage(IntPtr window, int message, IntPtr wParam, IntPtr lParam);

	/// <summary>
	/// 程序调用 Shell_NotifyIcon 时，系统找到这个桌面上的任务栏窗口，把内容用 WM_COPYDATA 发给它。
	/// </summary>
	static void StartTaskbar()
	{
		_taskbar = Receive;
		var type = new WNDCLASS { lpfnWndProc = _taskbar, lpszClassName = "Shell_TrayWnd" };
		Check(RegisterClass(ref type) != 0 && CreateWindowEx((uint)WS_EX_TOOLWINDOW, "Shell_TrayWnd", null, (uint)WS_POPUP, 0, 0, 0, 0, 0, 0, 0, 0) != 0, "任务栏的替身在运行");
	}

	static IntPtr Receive(IntPtr window, uint message, IntPtr wParam, IntPtr lParam)
	{
		// 系统发来的内容：标志、动作，后面是 32 位写法的 NOTIFYICONDATA
		const int signature = 0x34753423;
		const int flagsAt = 20, textAt = 296, titleAt = 812;
		if (message == WM_COPYDATA)
		{
			var data = Marshal.PtrToStructure<COPYDATASTRUCT>(lParam);
			if (data.dwData == 1 && data.cbData > titleAt + 128 && Marshal.ReadInt32(data.lpData) == signature)
			{
				var action = (uint)Marshal.ReadInt32(data.lpData, 4);
				_removed |= action == NIM_DELETE;
				if (action == NIM_MODIFY && ((uint)Marshal.ReadInt32(data.lpData, flagsAt) & NIF_INFO) != 0)
				{
					Shown.Add((Marshal.PtrToStringUni(data.lpData + titleAt)!, Marshal.PtrToStringUni(data.lpData + textAt)!, Clock.Elapsed.TotalSeconds));
				}
				return 1;
			}
		}
		return DefWindowProc(window, message, wParam, lParam);
	}

	#endregion

	static void Pump(double seconds)
	{
		var until = Clock.Elapsed.TotalSeconds + seconds;
		Wait(() => Clock.Elapsed.TotalSeconds >= until, seconds + 5);
	}

	/// <summary>
	/// 照常处理消息，满足条件或者到时间为止。
	/// </summary>
	static void Wait(Func<bool> done, double most)
	{
		var clock = Stopwatch.StartNew();
		var frame = new DispatcherFrame();
		var timer = new DispatcherTimer(DispatcherPriority.Background) { Interval = TimeSpan.FromMilliseconds(20) };
		timer.Tick += (_, _) => frame.Continue = !done() && clock.Elapsed.TotalSeconds < most;
		timer.Start();
		Dispatcher.PushFrame(frame);
		timer.Stop();
	}

	/// <summary>
	/// 边跑边写，中途卡住也看得到停在哪里。
	/// </summary>
	static void Write(string line) => File.AppendAllText(_report, $"{Clock.Elapsed.TotalSeconds,6:0.0}  {line}\n");

	static void Check(bool passed, string what)
	{
		Write($"{(passed ? "通过" : "不符")}：{what}");
		if (!passed)
		{
			_failed++;
		}
	}
}
