using System.Diagnostics;
using System.Runtime.InteropServices;
using System.Runtime.InteropServices.ComTypes;
using System.Windows;
using System.Windows.Controls;
using System.Windows.Threading;
using MyDesktop.Core;
using MyDesktop.Models;
using MyDesktop.Native;
using MyDesktop.Views;
using static MyDesktop.Native.NativeMethods;

namespace MyDesktop.Services;

// 速览中分区和搜索框的上下，以及打开的程序怎么认、什么时候提到前台。私有桌面上没有前台窗口，真正切换前台要在实机上看。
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

	[DllImport("kernel32", CharSet = CharSet.Unicode, SetLastError = true)]
	static extern bool CreateProcess(string? app, char[] command, IntPtr process, IntPtr thread, bool inherit, uint flags, IntPtr environment, string? folder,
			ref StartupInfo startup, out ProcessInfo info);

	struct ProcessInfo
	{
		public IntPtr Process, Thread;
		public int Id, ThreadId;
	}

	/// <summary>
	/// 作为被打开的程序启动时只显示一个普通窗口，由测试结束它。
	/// </summary>
	static void RunLaunchedApp()
	{
		var app = new Application();
		// 测试异常退出时也不留下进程
		new DispatcherTimer(TimeSpan.FromSeconds(30), DispatcherPriority.Normal, (_, _) => app.Shutdown(), Dispatcher.CurrentDispatcher).Start();
		app.Run(new Window { Title = "launched", Width = 200, Height = 120, ShowActivated = false });
	}

	/// <param name="zone">亚克力分区。</param>
	/// <param name="other">另一个亚克力分区。</param>
	void CheckPeekLayers(FenceWindow zone, FenceWindow other, Action<bool, string> check)
	{
		List<IntPtr> Order(params IntPtr[] windows) => DesktopHost.TopToBottom(windows);
		void Away()
		{
			var cursor = NativeMethods.GetCursorPos();
			_peekPointer = new POINT(cursor.X - 50, cursor.Y);
		}

		_searchWindow = new SearchWindow(_ => { }, this) { ShowActivated = false };
		_searchWindow.Show();
		var search = new System.Windows.Interop.WindowInteropHelper(_searchWindow).Handle;
		var fences = new[] { zone.Handle, other.Handle };
		DesktopHost.Lift(fences);
		_searchWindow.BringToTop();
		check(Order(search, zone.Handle, other.Handle)[0] == search, "search starts on top");

		// 不在速览中，或鼠标没有真的移动过，都不动层级
		Away();
		PeekPointerMoved(zone);
		check(_peekRaised == null, "only while peeking");
		_peeking = true;
		_peekPointer = NativeMethods.GetCursorPos();
		PeekPointerMoved(zone);
		check(_peekRaised == null && Order(search, zone.Handle)[0] == search, "resting pointer must not cover search");

		for (int i = 0; i < 32; i++)
		{
			Away();
			PeekPointerMoved(zone);
			check(Order(search, zone.Handle, zone.BackdropHandle, other.Handle).SequenceEqual([zone.Handle, zone.BackdropHandle, search, other.Handle]),
					$"zone and its backdrop above search {i}");
			// 移到另一个分区：换它在上，前一个的亚克力回到所有分区下面
			PeekPointerLeft(zone);
			check(_peekLeaveTimer.IsEnabled, "leave is delayed");
			PeekPointerMoved(other);
			check(!_peekLeaveTimer.IsEnabled && _peekRaised == other, "entering another zone cancels the delay");
			check(Order(search, other.Handle, other.BackdropHandle, zone.Handle, zone.BackdropHandle)
					.SequenceEqual([other.Handle, other.BackdropHandle, zone.Handle, search, zone.BackdropHandle]), $"handoff {i}");
			// 在同一个分区里移出又移回，不闪
			PeekPointerLeft(other);
			PeekPointerMoved(other);
			check(!_peekLeaveTimer.IsEnabled && Order(search, other.Handle)[0] == other.Handle, "return keeps zone on top");
			PeekPointerLeft(other);
			CheckPeekLeave(null, EventArgs.Empty);
			check(_peekRaised == null && !_peekLeaveTimer.IsEnabled && Order(search, zone.Handle, other.Handle)[0] == search, $"leaving returns search {i}");
			check(Order(zone.Handle, other.Handle, zone.BackdropHandle, other.BackdropHandle).Skip(2).ToHashSet()
					.SetEquals([zone.BackdropHandle, other.BackdropHandle]), "backdrops settle below zones");
		}

		// 液态玻璃夹在自己的分区和下层之间，提上来和放回去都跟着分区
		DesktopHost.SetGlassFront(zone.BackdropHandle, zone.Handle, false);
		Away();
		PeekPointerMoved(zone);
		check(Order(search, zone.Handle, zone.BackdropHandle, other.Handle).SequenceEqual([zone.Handle, zone.BackdropHandle, search, other.Handle]), "glass follows its zone");
		RaisePeekSearch();
		check(Order(search, zone.Handle, zone.BackdropHandle, other.Handle).SequenceEqual([search, zone.Handle, zone.BackdropHandle, other.Handle]), "glass stays behind its zone");
		DesktopHost.SetGlassFront(zone.BackdropHandle, IntPtr.Zero, false);
		CheckPeekCapture(zone, other, search, check);

		// 打字时搜索框回来，鼠标不动就不再被盖住
		Away();
		PeekPointerMoved(zone);
		RaisePeekSearch();
		PeekPointerMoved(zone);
		check(_peekRaised == null && Order(search, zone.Handle)[0] == search, "typing brings search back");

		Away();
		PeekPointerMoved(zone);
		PeekPointerLeft(zone);
		EndPeek(false);
		check(!_peeking && _peekRaised == null && !_peekLeaveTimer.IsEnabled && !_searchWindow.IsVisible, "end clears state");
		bool Topmost(IntPtr hwnd) => (GetWindowLongPtr(hwnd, GWL_EXSTYLE).ToInt64() & WS_EX_TOPMOST) != 0;
		check(!Topmost(zone.Handle) && !Topmost(other.Handle) && !Topmost(zone.BackdropHandle) && !Topmost(other.BackdropHandle), "end lowers everything");
		_searchWindow.Close();
		_searchWindow = null;
	}

	/// <summary>
	/// 液态玻璃的取景要留着搜索框：分区盖住它时透出它，它盖住分区时也不让分区退回静态材质。只核对窗口遍历，不建立取景。
	/// </summary>
	void CheckPeekCapture(FenceWindow zone, FenceWindow other, IntPtr search, Action<bool, string> check)
	{
		var bounds = zone.GetBounds();
		SetWindowPos(search, 0, bounds.Left + 40, bounds.Top + 40, 0, 0, SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE);
		var monitor = MonitorFromRect(ref bounds, MONITOR_DEFAULTTONEAREST);
		var display = GlassLive.Choices().Single(s => s.Handle == monitor);
		var frame = new GlassFrame(bounds.Left, bounds.Top, bounds.Width, bounds.Height, 0, 1, 0, 0, 0, 0, 0, 0, 0, []) { Fence = zone.Handle, Backdrop = zone.BackdropHandle };
		var view = new GlassOcclusion();
		void Scan(string stage, bool kept)
		{
			view.Scan(display, [frame]);
			check(view.Own.Contains(zone.Handle) && view.Own.Contains(zone.BackdropHandle) && view.Own.Contains(search) != kept, $"{stage}: exclusions");
			check(view.CanCapture(false) && view.Copies(false) is [var area] && area.Equals(bounds), $"{stage}: whole zone stays live");
		}

		check(GetWindowRect(search).IntersectsWith(bounds), "search must overlap the zone");
		Scan("unregistered", false);
		view.FloatingWindow = search;
		Scan("search above", true);
		Away();
		PeekPointerMoved(zone);
		check(DesktopHost.TopToBottom([search, zone.Handle])[0] == zone.Handle, "zone above search");
		Scan("zone above", true);

		// 搜索框夹在两个重叠的分区之间：上层要补画的下层里去掉搜索框盖住的部分。搜索框在最上面时整块都补画
		var lower = frame with { Fence = other.Handle, Backdrop = other.BackdropHandle };
		var box = GetWindowRect(search).Inflate(-(int)Math.Ceiling(GlassOcclusion.FloatingMargin * GetDpiForWindow(search) / 96.0));
		long time = 0;
		GlassSlice[] Below()
		{
			view.Scan(display, [frame, lower]);
			view.Finish(false, ++time, time + 1);
			view.Finish(false, ++time, time + 1);
			return view.Layers(display, zone.Handle, ++time, null)?.Slices ?? [];
		}
		DesktopHost.SetGlassFront(zone.BackdropHandle, zone.Handle, false);
		RaisePeekSearch();
		Away();
		PeekPointerMoved(zone);
		check(DesktopHost.TopToBottom([search, zone.Handle, zone.BackdropHandle, other.Handle]).SequenceEqual([zone.Handle, zone.BackdropHandle, search, other.Handle]),
				"search between the zones");
		var slices = Below();
		check(box.IntersectsWith(bounds) && slices.Length > 1 && slices.All(s => s.Window == other.Handle && !s.Area.IntersectsWith(box)), $"lower zone hidden behind search: {slices.Length}");
		RaisePeekSearch();
		slices = Below();
		check(slices is [var whole] && whole.Area.Equals(bounds), $"lower zone whole when search is on top: {slices.Length}");
		DesktopHost.SetGlassFront(zone.BackdropHandle, IntPtr.Zero, false);

		void Away() => _peekPointer = new POINT(NativeMethods.GetCursorPos().X - 50, NativeMethods.GetCursorPos().Y);
	}

	static void CheckLaunch(string desktop, Action<bool, string> check)
	{
		var self = Environment.ProcessPath!;
		var folder = Path.GetDirectoryName(self)!;
		var windows = Environment.GetFolderPath(Environment.SpecialFolder.Windows);

		// 前台还停在打开时的窗口上才继续，用户切走就停
		var soon = TimeSpan.FromSeconds(1);
		check(LaunchForeground.Decide(soon, 1, 1, true, true) == LaunchForeground.Step.Act, "still waiting");
		check(LaunchForeground.Decide(soon, 0, 1, false, true) == LaunchForeground.Step.Wait, "no foreground during a switch or UAC");
		check(LaunchForeground.Decide(soon, 2, 1, false, true) == LaunchForeground.Step.Stop, "another app is in front");
		check(LaunchForeground.Decide(soon, 2, 1, true, true) == LaunchForeground.Step.Stop, "user moved to another own window");
		check(LaunchForeground.Decide(soon, 2, 1, true, false) == LaunchForeground.Step.Adopt, "search box closed after opening");
		check(LaunchForeground.Decide(soon, 1, 1, false, true) == LaunchForeground.Step.Wait, "never act from another app");
		check(LaunchForeground.Decide(TimeSpan.FromSeconds(16), 1, 1, true, true) == LaunchForeground.Step.Stop, "time limit");

		string Link(string name, string? target, string arguments, IntPtr pidl)
		{
			var path = Path.Combine(AppPaths.DataDir, name);
			var link = (IShellLinkW)new ShellLink();
			if (target != null)
			{
				link.SetPath(target);
			}
			else
			{
				link.SetIDList(pidl);
			}
			link.SetArguments(arguments);
			((IPersistFile)link).Save(path, true);
			Marshal.ReleaseComObject(link);
			return path;
		}

		var plain = LaunchForeground.Resolve(Link("plain.lnk", self, "", 0));
		check(self.Equals(plain.Exe, StringComparison.OrdinalIgnoreCase) && plain.Plain, "shortcut to a program");
		check(!LaunchForeground.Resolve(Link("args.lnk", self, "--open x", 0)).Plain, "arguments may open another window");
		check(!LaunchForeground.Resolve(Link("doc.lnk", Path.Combine(folder, "MyDesktop.dll"), "", 0)).IsKnown && !LaunchForeground.Resolve("a.txt").IsKnown
				&& !LaunchForeground.Resolve("::{20D04FE0-3AEA-1069-A2D8-08002B30309D}").IsKnown && !LaunchForeground.Resolve("missing.lnk").IsKnown, "unknown program");
		check(plain.Covers(self) && plain.Covers(Path.Combine(folder, "app", "main.exe")) && !plain.IsSame(Path.Combine(folder, "app", "main.exe"))
				&& !plain.Covers(folder + "x\\main.exe"), "programs beside the launcher");
		var system = new LaunchForeground.Target(Path.Combine(windows, "System32", "cmd.exe"), null, true);
		check(system.Covers(Path.Combine(windows, "system32", "CMD.EXE")) && !system.Covers(Path.Combine(windows, "System32", "mmc.exe")), "system programs are unrelated");
		var package = new LaunchForeground.Target(null, "OpenAI.Codex_2p2nqsd0c76g0", true);
		check(package.IsSame(@"C:\Program Files\WindowsApps\OpenAI.Codex_1.2.3.0_x64__2p2nqsd0c76g0\app\ChatGPT.exe")
				&& !package.Covers(@"C:\Program Files\WindowsApps\OpenAI.CodexBeta_1.2.3.0_x64__2p2nqsd0c76g0\app\ChatGPT.exe")
				&& !package.Covers(@"C:\Program Files\WindowsApps\OpenAI.Codex_1.2.3.0_x64__other\app\ChatGPT.exe"), "package folder");
		// 用系统自带的商店应用生成一个快捷方式，没装就跳过
		if (SHParseDisplayName(@"shell:AppsFolder\windows.immersivecontrolpanel_cw5n1h2txyewy!microsoft.windows.immersivecontrolpanel", 0, out var pidl, 0, out _) == 0)
		{
			var settings = LaunchForeground.Resolve(Link("store.lnk", null, "", pidl));
			ILFree(pidl);
			check(settings.Package == "windows.immersivecontrolpanel_cw5n1h2txyewy", $"store shortcut: {settings}");
		}

		// 真的启动一个程序：打开前没有，窗口出来后要认得出来
		var fresh = new LaunchForeground([self]);
		var document = new LaunchForeground(["a.txt"]);
		var unrelated = new LaunchForeground([Path.Combine(windows, "System32", "cmd.exe")]);
		var empty = new LaunchForeground([]);
		check(fresh.Find(soon) == 0, "nothing before the program starts");
		var startup = new StartupInfo { Size = Marshal.SizeOf<StartupInfo>(), Desktop = desktop };
		check(CreateProcess(self, $"\"{self}\" --launched\0".ToCharArray(), 0, 0, false, 0, 0, folder, ref startup, out var info), $"start {Marshal.GetLastWin32Error()}");
		using var child = Process.GetProcessById(info.Id);
		try
		{
			var wait = Stopwatch.StartNew();
			IntPtr window;
			while ((window = fresh.Find(soon)) == 0 && wait.Elapsed < TimeSpan.FromSeconds(15))
			{
				Thread.Sleep(50);
			}
			GetWindowThreadProcessId(window, out uint owner);
			check(window != 0 && owner == child.Id, "new window of the program");
			check(document.Find(soon) == window, "a document accepts a program started afterwards");
			check(unrelated.Find(soon) == 0 && unrelated.Find(TimeSpan.FromSeconds(3)) == 0 && empty.Find(TimeSpan.FromSeconds(3)) == 0, "other programs are left alone");
			// 窗口早就开着：先等它自己动，过一会儿才提，带参数或打开文档时不提
			var again = new LaunchForeground([self]);
			check(again.Find(soon) == 0 && again.Find(TimeSpan.FromSeconds(3)) == window, "existing window after a delay");
			check(new LaunchForeground([Path.Combine(AppPaths.DataDir, "args.lnk")]).Find(TimeSpan.FromSeconds(3)) == 0
					&& new LaunchForeground(["a.txt"]).Find(TimeSpan.FromSeconds(3)) == 0, "existing window needs a plain launch");
		}
		finally
		{
			child.Kill();
			child.WaitForExit(5000);
			CloseHandle(info.Thread);
			CloseHandle(info.Process);
		}
	}

	[DllImport("kernel32")]
	static extern bool CloseHandle(IntPtr handle);
}
