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
	static int Main(string[] args)
	{
		if (args.Contains("--launched"))
		{
			RunLaunchedApp();
			return 0;
		}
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
				File.WriteAllText(report, $"PASS {id} 128 handoffs, 128 leave cycles, reentrant release, renewal and replacement, disable and close; "
						+ "hover yield on open, app switch, menu, setting off; 32 peek handoffs; launched window lookup; shell shortcuts, menu routing and item identity; "
						+ "namespace, folder background, exact multi-selection, extension messages and commands");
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
		CheckLaunch(id, (ok, message) =>
		{
			if (!ok)
			{
				throw new InvalidOperationException(message);
			}
		});
		CheckShellCommands();
		CheckExtensionCommands();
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
		// 多选只走原菜单。这里停在调用原菜单之前，检查同一个入口能解除置顶，其他命令则保留当前交互。
		var first = FenceItem.Create(new DesktopEntry("unknown1", "one", false, false, default));
		var second = FenceItem.Create(new DesktopEntry("unknown2", "two", false, false, default));
		ItemOps.Opening += OnItemOpening;
		try
		{
			foreach (var verb in new[] { "open", "RunAs", "PROPERTIES" })
			{
				RaiseOnClick(a);
				Check(!ItemOps.TryMenuCommand([first], "rename", 0) && IsClickRaised(a), "rename preserves the current interaction");
				Check(!ItemOps.TryMenuCommand([first, second], verb, 0), $"keep multi-selection: {verb}");
				CheckIdle();
			}
		}
		finally
		{
			ItemOps.Opening -= OnItemOpening;
		}
		CheckHoverYieldLifecycle(CreateZone(900), raised, Check);
		CheckIdle();
		CheckPeekLayers(a, b, Check);
		CheckIdle();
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

	/// <summary>
	/// 卷起的分区悬停展开后打开项目或切换程序。真实指针不动，把分区挪到指针下面来模拟鼠标停在分区里。
	/// </summary>
	void CheckHoverYieldLifecycle(FenceWindow zone, HashSet<IntPtr> raised, Action<bool, string> check)
	{
		const BindingFlags flags = BindingFlags.NonPublic | BindingFlags.Instance;
		object? Call(string name, params object?[] args) => typeof(FenceWindow).GetMethod(name, flags)!.Invoke(zone, args);
		var menuOpen = typeof(FenceWindow).GetField("_menuOpen", flags)!;
		var expanded = typeof(FenceWindow).GetField("_tempExpanded", flags)!;
		bool IsRaised() => raised.Contains(zone.Handle);
		bool IsExpanded() => (bool)expanded.GetValue(zone)!;

		void Aim()
		{
			var cursor = NativeMethods.GetCursorPos();
			zone.Model.X = cursor.X - 300;
			zone.Model.Y = cursor.Y - 300;
			zone.ApplyBounds();
			check(zone.GetBounds().Contains(NativeMethods.GetCursorPos()), "pointer must be inside zone");
		}

		void Tick()
		{
			Aim();
			Call("CollapseTimer_Tick", null, EventArgs.Empty);
		}

		void Expand()
		{
			Call("HoverExpand");
			Aim();
			check(IsExpanded() && zone.HoverRaised && IsRaised(), "hover expand must raise");
		}

		// 非激活桌面上 WindowFromPoint 总是返回空，命中的窗口由测试给出
		bool Covered(IntPtr hit) => (bool)Call("IsCoveredBy", hit)!;

		void Leave()
		{
			var cursor = NativeMethods.GetCursorPos();
			zone.Model.X = cursor.X + 2000;
			zone.ApplyBounds();
			Call("CollapseTimer_Tick", null, EventArgs.Empty);
		}

		zone.Model.Width = zone.Model.Height = 600;
		zone.Model.RolledUp = true;
		zone.ApplyBounds();
		check(!IsRaised(), "rolled up zone must stay on desktop");

		// 打开项目：立即让位，鼠标还在分区上就保持展开，被新窗口盖住才收起
		Expand();
		OnItemOpening();
		check(!IsRaised() && IsExpanded(), "open must lower and keep expanded");
		zone.SyncExpandedZOrder();
		check(!IsRaised(), "later sync must not raise again");
		Tick();
		check(!IsRaised() && IsExpanded(), "uncovered zone stays expanded under pointer");
		RaiseOnClick(zone);
		check(IsRaised(), "click must still raise");
		ReleaseClickRaise();
		check(!IsRaised(), "click release must lower");
		var other = new Window { ShowActivated = false, Width = 100, Height = 100 };
		var popup = new Window { ShowActivated = false, Width = 100, Height = 100 };
		new WindowInteropHelper(popup).Owner = zone.Handle;
		other.Show();
		popup.Show();
		check(Covered(new WindowInteropHelper(other).Handle), "another window covers the zone");
		check(!Covered(IntPtr.Zero) && !Covered(zone.Handle) && !Covered(zone.BackdropHandle) && !Covered(new WindowInteropHelper(popup).Handle),
				"own surfaces must not count as covering");
		popup.Close();
		other.Close();
		Leave();
		check(!IsExpanded() && !IsRaised(), "zone must roll up after pointer leaves");

		// 切到别的程序同样让位，重新移进来再浮起
		Expand();
		OnAppForeground(IntPtr.Zero);
		check(!IsRaised(), "app switch must lower");
		Expand();

		// 右键菜单还开着时先等，回到桌面就不再让位
		menuOpen.SetValue(zone, true);
		OnAppForeground(IntPtr.Zero);
		check(IsRaised() && _hoverYieldPending == zone && _hoverYieldTimer.IsEnabled, "menu must defer");
		menuOpen.SetValue(zone, false);
		check(IsPrivacyDesktop(GetForegroundWindow()) || GetForegroundWindow() == IntPtr.Zero, "private desktop has no foreground app");
		CheckHoverYield(null, EventArgs.Empty);
		check(IsRaised() && _hoverYieldPending == null && !_hoverYieldTimer.IsEnabled, "pending yield must be cancelled");

		// 开关关闭：保持以前的行为，鼠标移开前一直盖在上面
		Settings.YieldAfterOpen = false;
		OnItemOpening();
		OnAppForeground(IntPtr.Zero);
		Tick();
		check(IsRaised() && IsExpanded(), "setting off must keep raised");
		Settings.YieldAfterOpen = true;
		zone.CloseForReal();
	}
}
