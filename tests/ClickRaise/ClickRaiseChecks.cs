using System.Diagnostics;
using System.Reflection;
using System.Runtime.InteropServices;
using System.Windows;
using System.Windows.Interop;
using System.Windows.Threading;
using MyDesktop.Core;
using MyDesktop.Models;
using MyDesktop.Native;
using MyDesktop.Views;
using static MyDesktop.Native.NativeMethods;

namespace MyDesktop.Services;

// 仅在测试构建中编入，使用实际分区和原生窗口消息，不启动桌面接管或全局钩子。
internal sealed partial class FenceManager
{
	[DllImport("user32", CharSet = CharSet.Unicode, SetLastError = true)]
	static extern IntPtr CreateDesktop(string name, IntPtr device, IntPtr mode, uint flags, uint access, IntPtr security);

	[DllImport("user32", SetLastError = true)]
	static extern bool SetThreadDesktop(IntPtr desktop);

	[DllImport("user32")]
	static extern bool CloseDesktop(IntPtr desktop);

	[STAThread]
	static int Main()
	{
		string id = $"ClickRaise-{Guid.NewGuid():N}";
		var desktop = CreateDesktop(id, 0, 0, 0, 0x01ff, 0);
		string report = Path.Combine(AppContext.BaseDirectory, "result.log");
		int result = 1;
		var thread = new Thread(() =>
		{
			try
			{
				if (desktop == 0 || !SetThreadDesktop(desktop))
				{
					throw new System.ComponentModel.Win32Exception(Marshal.GetLastWin32Error());
				}
				RunPrivateChecks(id);
				File.WriteAllText(report, $"PASS {id} 128 handoffs, 128 leave cycles, reentrant release, renewal and replacement, disable and close");
				result = 0;
			}
			catch (Exception ex)
			{
				File.WriteAllText(report, ex.ToString());
			}
		});
		thread.SetApartmentState(ApartmentState.STA);
		thread.Start();
		thread.Join();
		CloseDesktop(desktop);
		return result;
	}

	static void RunPrivateChecks(string id)
	{
		AppPaths.UseDataDir(Directory.CreateDirectory(Path.Combine(AppContext.BaseDirectory, id)).FullName);
		L.Init(UiLanguage.Chinese);
		var app = new Application { ShutdownMode = ShutdownMode.OnExplicitShutdown };
		app.Resources.MergedDictionaries.Add(new ResourceDictionary { Source = new Uri("/MyDesktop;component/Themes/FenceStyles.xaml", UriKind.Relative) });
		var settings = new AppSettings { HardwareAcceleration = false, DoubleClickToHide = false, DrawToCreate = false };
		typeof(AppSettings).GetProperty("GlassAutoCapture")?.SetValue(settings, false);
		new FenceManager(settings).CheckClickRaiseLifecycle();
	}

	void CheckClickRaiseLifecycle()
	{
		static void Check(bool ok, string message)
		{
			if (!ok)
			{
				throw new InvalidOperationException(message);
			}
		}

		FenceWindow CreateZone(int x)
		{
			var model = new FenceSettings { X = x, Y = 200, Width = 220, Height = 160, Background = BackgroundEffect.Acrylic };
			Settings.Fences.Add(model);
			var zone = new FenceWindow(this, model) { Left = x, Top = 200, Width = 220, Height = 160, ShowActivated = false };
			_windows.Add(zone);
			zone.Show();
			return zone;
		}

		using var watcher = new DesktopMouseWatcher(_dispatcher, () => false);
		_mouse = watcher;
		var a = CreateZone(150);
		var b = CreateZone(450);
		// 同时检查登记表和计时器。单看管理器的点击目标，会漏掉原生分区和亚克力残留。
		const BindingFlags flags = BindingFlags.NonPublic | BindingFlags.Static;
		var raised = (HashSet<IntPtr>)typeof(DesktopHost).GetField("_expanded", flags)!.GetValue(null)!;
		var pairs = (Dictionary<IntPtr, IntPtr>)typeof(DesktopHost).GetField("_expandedBackdrop", flags)!.GetValue(null)!;
		void CheckIdle()
		{
			Check(_clickRaised == null && !_clickRaiseTimer.IsEnabled && watcher.PressObserved == null && raised.Count == 0 && pairs.Count == 0,
					$"idle: owner={_clickRaised != null} timer={_clickRaiseTimer.IsEnabled} observer={watcher.PressObserved != null} zones={raised.Count} pairs={pairs.Count}");
		}

		void DuringRaise(Action action)
		{
			bool fired = false;
			IntPtr Interrupt(IntPtr hwnd, int msg, IntPtr wp, IntPtr lp, ref bool handled)
			{
				if (!fired && msg == WM_WINDOWPOSCHANGING && DesktopHost.IsAdjustingZOrder)
				{
					fired = true;
					action();
				}
				return 0;
			}
			var source = HwndSource.FromHwnd(a.Handle)!;
			source.AddHook(Interrupt);
			try
			{
				RaiseOnClick(a);
			}
			finally
			{
				source.RemoveHook(Interrupt);
			}
			Check(fired, "missing WM_WINDOWPOSCHANGING");
			_dispatcher.Invoke(() => { }, DispatcherPriority.Background);
		}

		Check(a.BackdropHandle != 0 && b.BackdropHandle != 0, "no acrylic");
		DuringRaise(OnClickRaiseInterrupted);
		CheckIdle();
		DuringRaise(() =>
		{
			OnClickRaiseInterrupted();
			RaiseOnClick(a);
		});
		Check(IsClickRaised(a) && raised.SetEquals([a.Handle]) && pairs[a.Handle] == a.BackdropHandle, "old cleanup must not lower a new click");
		ReleaseClickRaise();
		CheckIdle();
		DuringRaise(() => RaiseOnClick(b));
		Check(IsClickRaised(b) && raised.SetEquals([b.Handle]) && pairs.Count == 1 && pairs[b.Handle] == b.BackdropHandle, "reentrant handoff");
		ReleaseClickRaise();
		CheckIdle();
		for (int i = 0; i < 128; i++)
		{
			RaiseOnClick(a);
			ClickPointerChanged(a, false);
			RaiseOnClick(b);
			ClickPointerChanged(a, true);
			Check(IsClickRaised(b) && raised.SetEquals([b.Handle]) && pairs.Count == 1 && pairs[b.Handle] == b.BackdropHandle, $"handoff {i}");
			ClickPointerChanged(b, false);
			_clickLeftAt = Stopwatch.GetTimestamp() - Stopwatch.Frequency;
			ClickPointerChanged(b, true);
			ClickPointerChanged(b, false);
			Check(_clickRaiseTimer.Interval == TimeSpan.FromMilliseconds(300) && _clickLeftAt.HasValue, $"leave timer {i}");
			CheckClickRaise(null, EventArgs.Empty);
			Check(IsClickRaised(b) && _clickRaiseTimer.IsEnabled, $"old deadline {i}");
			Check(!b.GetBounds().Contains(NativeMethods.GetCursorPos()), "test needs pointer outside");
			_clickLeftAt = Stopwatch.GetTimestamp() - Stopwatch.Frequency;
			CheckClickRaise(null, EventArgs.Empty);
			CheckIdle();
		}
		RaiseOnClick(a);
		Settings.RaiseFenceOnClick = false;
		ApplyMouseHookSettings();
		RaiseOnClick(b);
		CheckIdle();
		Settings.RaiseFenceOnClick = true;
		RaiseOnClick(b);
		b.CloseForReal();
		a.CloseForReal();
		CheckIdle();
	}
}
