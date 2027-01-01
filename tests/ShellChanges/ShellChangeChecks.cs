using System.Diagnostics;
using System.Reflection;
using System.Runtime.InteropServices;
using System.Text;
using System.Windows;
using System.Windows.Controls;
using System.Windows.Controls.Primitives;
using System.Windows.Interop;
using System.Windows.Media;
using System.Windows.Media.Imaging;
using System.Windows.Threading;
using MyDesktop.Core;
using MyDesktop.Models;
using MyDesktop.Views;
using static MyDesktop.Native.NativeMethods;

namespace MyDesktop.Services;

/// <summary>
/// 别处同时来一大批角标变化时，映射分区里的角标也要更新：系统转发时攒多了会合并成「桌面变了」，是哪个文件就没了。
/// 整个进程都在新建的非输入桌面里，只发通知，通知也出不了本进程，不碰真实的桌面文件、资源管理器和正式配置。
/// 由 Test-ShellChanges.ps1 编译运行，参数是临时目录、结果日志和语言。
/// </summary>
internal sealed partial class FenceManager
{
	static readonly Stopwatch Clock = Stopwatch.StartNew();
	static string _report = string.Empty;
	static readonly BitmapSource Mark = MakeMark();
	static int _failed;

	[DllImport("shell32", CharSet = CharSet.Unicode)]
	static extern void SHChangeNotify(int eventId, uint flags, string item, IntPtr other);

	[STAThread]
	static int Main(string[] args)
	{
		if (args is [ExplorerArgument, var tester])
		{
			return RunExplorer(int.Parse(tester));
		}
		if (args.Length == 3)
		{
			return RunOnOwnDesktop(args);
		}
		if (args is not [var desktop, var work, var report, var language])
		{
			return 2;
		}
		_report = report;
		try
		{
			AppPaths.UseDataDir(Directory.CreateDirectory(Path.Combine(work, "data")).FullName);
			Log.Init(AppPaths.DataDir);
			L.Init(language == "en" ? UiLanguage.English : UiLanguage.Chinese);
			var app = new Application { ShutdownMode = ShutdownMode.OnExplicitShutdown };
			app.Resources.MergedDictionaries.Add(new ResourceDictionary { Source = new Uri("/MyDesktop;component/Themes/FenceStyles.xaml", UriKind.Relative) });
			// 没有调用 Application.Run，等待之后要自己说明回到这个线程
			SynchronizationContext.SetSynchronizationContext(new DispatcherSynchronizationContext());
			var settings = new AppSettings { HardwareAcceleration = false, GlassAutoCapture = false, DefaultEffect = BackgroundEffect.Translucent, FlightAnimation = false };
			new FenceManager(settings).RunAll(desktop, work);
		}
		catch (Exception ex)
		{
			Check(false, $"意外的异常：{ex}");
		}
		finally
		{
			_explorer?.Kill();
		}
		Write(_failed == 0 ? "全部通过" : $"不符 {_failed} 项");
		return _failed == 0 ? 0 : 1;
	}

	void RunAll(string desktop, string work)
	{
		string Folder(string name, params string[] files)
		{
			var folder = Directory.CreateDirectory(Path.Combine(work, name)).FullName;
			foreach (var file in files)
			{
				File.WriteAllText(Path.Combine(folder, file), file);
			}
			return folder;
		}
		var mapped = Folder("映射", "一.txt", "二.txt");
		var inner = Folder(@"映射\里面", "三.txt", "四.txt");
		var (next, tab, hidden, added) = (Folder("换过的", "五.txt", "六.txt"), Folder("标签甲", "七.txt", "八.txt"), Folder("标签乙", "九.txt", "十.txt"), Folder("新建的", "甲.txt", "乙.txt"));
		_elsewhere = Path.Combine(work, "别处");

		Write("== 打开分区时还没有资源管理器");
		var window = OpenWindow(Zone("映射", mapped, 40));
		var (first, second) = (Zone("标签甲", tab, 440), Zone("标签乙", hidden, 440));
		Settings.Groups.Add(new FenceGroup { Members = [first.Id, second.Id], Active = first.Id });
		var (shown, other) = (OpenWindow(first), OpenWindow(second));
		RefreshAllTabs();
		WatchShellChanges();
		StartExplorer(desktop);
		Watchdog();
		using var probe = new Probe();
		var heard = new List<IconChanges>();
		_shellChanges!.Changed += heard.Add;
		Ready(window);

		Write("== 别处安静，只说映射分区里有一个的角标变了");
		Spoil();
		Say(window.PathOf("一.txt"));
		Only(window, "一.txt", "映射的文件夹");

		Write("== 别处忙成一团，中间说映射分区里有一个的角标变了");
		Busy(probe, window, "一.txt", "映射的文件夹");
		Flood(window, mapped, "自己这个文件夹变得太多，里面的全部重新取");
		foreach (var (folder, what) in new[] { (AppPaths.Desktop, "用户桌面"), (AppPaths.CommonDesktop, "公用桌面") })
		{
			// 只说一个不存在的文件变了，不碰桌面上的东西
			var file = Path.Combine(folder, "没有的文件.lnk");
			Notify(file, probe, heard.Clear);
			Wait(() => heard.Any(c => c.Items.Contains(file)), 10);
			Check(heard.Any(c => c.Items.Contains(file)), $"{what}上的也逐个收到");
		}

		Write("== 换文件夹");
		window.Enter(inner);
		Ready(window);
		Busy(probe, window, "三.txt", "进入的子文件夹");
		window.Enter(null);
		Ready(window);
		Busy(probe, window, "二.txt", "回到映射的文件夹");
		window.Model.FolderPath = next;
		window.OnFolderChanged();
		Ready(window);
		Busy(probe, window, "五.txt", "映射的文件夹换成另一个");
		Dropped(heard, mapped, "换走的文件夹不再单独收");

		Write("== 标签页");
		Ready(shown);
		Ready(other);
		Check(!IsHiddenTab(shown) && IsHiddenTab(other), "标签甲显示着，标签乙没有显示");
		Busy(probe, other, "九.txt", "没有显示的标签");
		var switching = ActivateTabAsync(other, false);
		Wait(() => switching.IsCompleted, 15);
		Check(switching.IsCompletedSuccessfully && IsHiddenTab(shown) && !IsHiddenTab(other), $"切到标签乙 {switching.Exception?.InnerException}");
		Busy(probe, other, "十.txt", "切过去的标签");
		Busy(probe, shown, "七.txt", "切走的标签");

		Write("== 新建和删除分区");
		var created = CreateFence("新建的", added);
		Ready(created);
		Busy(probe, created, "甲.txt", "新建的映射分区");
		AnswerDialog();
		DeleteFence(created);
		Check(!_windows.Contains(created), "分区删掉了");
		Dropped(heard, added, "删掉的分区不再单独收");
		Busy(probe, window, "六.txt", "删掉别的分区以后");

		Write("== 资源管理器换了进程");
		Spoil();
		Watchdog();
		Pump(2);
		Check(_windows.All(w => w.Reloaded(Mark).Length == 0), "没有换的时候，定时检查不重新取");
		StopExplorer();
		Watchdog();
		Pump(1.5);
		Check(_windows.All(w => w.Reloaded(Mark).Length == 0), "还没有新的时候先等着");
		StartExplorer(desktop);
		OnExplorerRestarted();
		Wait(() => _windows.All(w => w.Reloaded(Mark).Length == w.Items.Count), 10);
		Check(_windows.All(w => w.Reloaded(Mark).Length == w.Items.Count),
				$"中间这一段的通知没有人转发，全部重新取：{string.Join("；", _windows.Select(w => $"{w.Model.Title} {w.Reloaded(Mark).Length}/{w.Items.Count}"))}");
		Busy(probe, window, "五.txt", "换了以后");
		Busy(probe, shown, "八.txt", "换了以后没有显示的标签");

		Write("== 特别的位置");
		Place(probe, Path.GetPathRoot(work)!, "盘符根目录");
		Place(probe, @"\\partita-none.invalid\共享\文件夹", "连不上的网络地址");

		Write("== 登记了上一级，不连累别处对子文件夹的登记");
		var upper = Folder("上一级");
		var lower = Folder(@"上一级\下一级");
		using (var watcher = new ShellChangeWatcher())
		{
			watcher.Follow([upper]);
			using var outside = new Probe(lower);
			Say(Path.Combine(lower, "没有的文件.txt"));
			Wait(() => outside.Items.Count > 0, 10);
			Check(outside.Items.Contains(Path.Combine(lower, "没有的文件.txt")), "按真实地址登记的子文件夹收得到");
		}

		Write("== 退出");
		// 窗口没了就一定收不到，看不出有没有注销。让它关一个空的，留着真的窗口。
		// 另开一个来试：换进程是假的，转发的一直是本进程，旧的那些登记不会像真的那样跟着没了
		var leaving = new ShellChangeWatcher();
		leaving.Follow([next]);
		var field = typeof(ShellChangeWatcher).GetField("_window", BindingFlags.Instance | BindingFlags.NonPublic)!;
		using (var ear = (HwndSource)field.GetValue(leaving)!)
		{
			var late = new List<IconChanges>();
			leaving.Changed += late.Add;
			Say(Path.Combine(next, "五.txt"));
			Wait(() => late.Count > 0, 10);
			Check(late.Count > 0, "退出前收得到");
			Pump(1.2);
			late.Clear();
			field.SetValue(leaving, new HwndSource(new HwndSourceParameters("ShellChangeEmpty") { WindowStyle = 0, ParentWindow = new IntPtr(-3) }));
			leaving.Dispose();
			Notify(Path.Combine(next, "五.txt"), probe, () => { });
			Pump(1.2);
			Check(late.Count == 0, "退出时都注销了");
		}
		heard.Clear();
		Shutdown();
		Notify(Path.Combine(next, "五.txt"), probe, () => { });
		Pump(1.2);
		Check(heard.Count == 0 && _shellChanges == null, "程序退出以后不再收");
	}

	static FenceSettings Zone(string title, string folder, int x)
	{
		return new FenceSettings { Title = title, IsPortal = true, FolderPath = folder, X = x, Y = 40, Width = 360, Height = 260, LayoutDpi = 96 };
	}

	#region 通知

	static string _elsewhere = string.Empty;

	const int Crowd = 60;

	static void Say(string path)
	{
		const uint SHCNF_PATHW = 0x0005;
		SHChangeNotify(SHCNE_UPDATEITEM, SHCNF_PATHW, path, 0);
	}

	/// <summary>
	/// 说这个文件的角标变了，前后各夹着别处的一大批，要挤到系统合并为止。电脑很忙时发到一半停住，系统会当作安静了先送一批，就再来一次。
	/// </summary>
	static void Notify(string path, Probe probe, Action prepare)
	{
		for (int i = 0; i < 5; i++)
		{
			prepare();
			probe.Items.Clear();
			probe.Folders.Clear();
			for (int n = 0; n < Crowd; n++)
			{
				Say(Path.Combine(_elsewhere, $"{n}.txt"));
			}
			Say(path);
			for (int n = 0; n < Crowd; n++)
			{
				Say(Path.Combine(_elsewhere, $"{n}.txt"));
			}
			Wait(() => probe.Folders.Count > 0 || probe.Items.Contains(path), 15);
			Pump(0.2);
			if (probe.Folders.Count > 0 && !probe.Items.Contains(path))
			{
				return;
			}
		}
		Check(false, $"系统没有合并，这一项测不出来：{path}");
	}

	void Busy(Probe probe, FenceWindow window, string name, string what)
	{
		Notify(window.PathOf(name), probe, Spoil);
		Only(window, name, what);
	}

	void Only(FenceWindow window, string name, string what)
	{
		Wait(() => window.Reloaded(Mark).Contains(name), 10);
		// 同一批里要是还有别的，也该取完了
		Pump(1.2);
		var reloaded = _windows.SelectMany(w => w.Reloaded(Mark)).ToArray();
		Check(reloaded is [var only] && only == name, $"{what}：{name} 重新取了，别的没有动，实际重新取的是 [{string.Join("、", reloaded)}]");
	}

	void Flood(FenceWindow window, string folder, string what)
	{
		Spoil();
		for (int n = 0; n < Crowd; n++)
		{
			Say(Path.Combine(folder, $"{n}.txt"));
		}
		Wait(() => window.Reloaded(Mark).Length == window.Items.Count, 10);
		Check(window.Reloaded(Mark).Length == window.Items.Count, $"{what}：{window.Reloaded(Mark).Length}/{window.Items.Count}");
		Pump(1.2);
	}

	/// <summary>
	/// 单独登记着的文件夹，一下变得太多时会说它变了；没有单独登记的只会说桌面变了。
	/// </summary>
	static void Dropped(List<IconChanges> heard, string folder, string what)
	{
		heard.Clear();
		for (int n = 0; n < Crowd; n++)
		{
			Say(Path.Combine(folder, $"{n}.txt"));
		}
		Wait(() => heard.Count > 0, 10);
		Pump(1.2);
		Check(heard.Count > 0 && !heard.Any(c => c.Folders.Contains(folder)), $"{what}，收到的是 [{string.Join("、", heard.SelectMany(c => c.Folders))}]");
	}

	/// <summary>
	/// 单独登记一个位置。只说里面一个不存在的文件变了，不读也不写这个位置。
	/// </summary>
	static void Place(Probe probe, string folder, string what)
	{
		using var watcher = new ShellChangeWatcher();
		var items = new HashSet<string>(StringComparer.OrdinalIgnoreCase);
		watcher.Changed += c => items.UnionWith(c.Items);
		var clock = Stopwatch.StartNew();
		watcher.Follow([folder]);
		var spent = clock.Elapsed.TotalMilliseconds;
		Check(spent < 1000, $"{what}：登记用了 {spent:0.0} 毫秒");
		var file = Path.Combine(folder, "没有的文件.txt");
		Notify(file, probe, items.Clear);
		Wait(() => items.Contains(file), 10);
		Check(items.Contains(file), $"{what}：里面的逐个收到");
	}

	/// <summary>
	/// 不经过程序的登记：只登记整个桌面，用来看系统有没有把这一批合并掉；给了文件夹就只登记它，相当于别的程序。
	/// </summary>
	sealed class Probe : IDisposable
	{
		const int Message = WM_APP + 9;
		readonly HwndSource _window = new(new HwndSourceParameters("ShellChangeProbe") { Width = 0, Height = 0, WindowStyle = 0, ParentWindow = new IntPtr(-3) });
		readonly uint _number;

		public HashSet<string> Items { get; } = new(StringComparer.OrdinalIgnoreCase);

		public HashSet<string> Folders { get; } = new(StringComparer.OrdinalIgnoreCase);

		public Probe(string? folder = null)
		{
			_window.AddHook(Receive);
			Marshal.ThrowExceptionForHR(folder == null ? SHGetSpecialFolderLocation(0, CSIDL_DESKTOP, out var place) : SHParseDisplayName(folder, 0, out place, 0, out _));
			var entry = new SHChangeNotifyEntry { pidl = place, fRecursive = folder == null };
			_number = SHChangeNotifyRegister(_window.Handle, SHCNRF_ShellLevel | SHCNRF_NewDelivery, SHCNE_UPDATEITEM | SHCNE_UPDATEDIR, Message, 1, ref entry);
			ILFree(place);
			Check(_number != 0, "对照用的登记成功");
		}

		IntPtr Receive(IntPtr window, int message, IntPtr change, IntPtr process, ref bool handled)
		{
			if (message != Message)
			{
				return 0;
			}
			handled = true;
			var locked = SHChangeNotification_Lock(change, (uint)process, out var places, out int eventId);
			if (locked != 0)
			{
				var path = new StringBuilder(1024);
				if (SHGetPathFromIDList(Marshal.ReadIntPtr(places), path))
				{
					((eventId & SHCNE_UPDATEDIR) != 0 ? Folders : Items).Add(path.ToString());
				}
				SHChangeNotification_Unlock(locked);
			}
			return 0;
		}

		public void Dispose()
		{
			SHChangeNotifyDeregister(_number);
			_window.Dispose();
		}
	}

	#endregion

	#region 分区和等待

	static BitmapSource MakeMark()
	{
		var mark = BitmapSource.Create(1, 1, 96, 96, PixelFormats.Bgra32, null, new byte[4], 4);
		mark.Freeze();
		return mark;
	}

	void Spoil()
	{
		foreach (var window in _windows)
		{
			window.MarkIcons(Mark);
		}
	}

	static void Ready(FenceWindow window)
	{
		Wait(() => window.HasAllIcons, 15);
		Check(window.HasAllIcons, $"「{window.Model.Title}」里的图标都有了");
		// 刚写的文件还会引起一两次刷新，等它们过去
		Pump(0.8);
	}

	/// <summary>
	/// 接下来弹出的对话框点主按钮。
	/// </summary>
	static void AnswerDialog()
	{
		var timer = new DispatcherTimer { Interval = TimeSpan.FromMilliseconds(50) };
		timer.Tick += (_, _) =>
		{
			if (Application.Current.Windows.OfType<MessageDialog>().FirstOrDefault(d => d.IsLoaded) is { } dialog)
			{
				timer.Stop();
				Descendants(dialog).OfType<Button>().Single(b => b.IsDefault).RaiseEvent(new RoutedEventArgs(ButtonBase.ClickEvent));
			}
		};
		timer.Start();
	}

	static IEnumerable<DependencyObject> Descendants(DependencyObject parent)
	{
		for (int i = 0; i < VisualTreeHelper.GetChildrenCount(parent); i++)
		{
			var child = VisualTreeHelper.GetChild(parent, i);
			yield return child;
			foreach (var deeper in Descendants(child))
			{
				yield return deeper;
			}
		}
	}

	static void Pump(double seconds)
	{
		var clock = Stopwatch.StartNew();
		Wait(() => clock.Elapsed.TotalSeconds >= seconds, seconds + 5);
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

	#endregion
}
