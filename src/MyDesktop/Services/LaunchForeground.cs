using System.ComponentModel;
using System.Diagnostics;
using System.Text;
using System.Windows.Threading;
using MyDesktop.Core;
using MyDesktop.Native;
using static MyDesktop.Native.NativeMethods;

namespace MyDesktop.Services;

/// <summary>
/// 打开程序、文件后的一小段时间里，让它的窗口到最前面。
/// 打开由资源管理器执行，新窗口要靠本进程转让前台权限，而转让的权限到下一次用户输入就被系统收回，
/// 启动慢的程序弹出窗口时早已没有权限，被压在原来的窗口后面（2026-12 的日志里约四分之一的打开是这样）。
/// 所以前台还停在打开时的那个窗口上时一直续着权限；窗口已经出来却没到前面的，由本进程提一次（自己在前台，有权切换）。
/// 用户切到了别的窗口就停，不抢前台。只在界面线程上使用。
/// </summary>
internal sealed class LaunchForeground
{
	/// <summary>
	/// 慢的程序冷启动要十来秒。
	/// </summary>
	static readonly TimeSpan Limit = TimeSpan.FromSeconds(15);

	/// <summary>
	/// 已经开着的程序，窗口被点了之后迟迟没有动静才替它提上来：它可能正要另开一个窗口，提早了会先闪出旧窗口。
	/// </summary>
	static readonly TimeSpan ExistingDelay = TimeSpan.FromSeconds(2.5);

	const int MaxRaises = 3;

	/// <summary>
	/// 正在重命名、拖动或开着菜单时返回 true，这时不把别的窗口提上来打断操作。由 FenceManager 设置。
	/// </summary>
	public static Func<bool> Busy { get; set; } = () => false;

	static LaunchForeground? _current;

	readonly record struct AppWindow(IntPtr Handle, uint Process);

	/// <summary>
	/// 从打开的路径推出来的程序。
	/// </summary>
	/// <param name="Exe">程序文件，认不出来时为 null。</param>
	/// <param name="Package">商店应用的包系列名，形如 Name_publisher，不是商店应用时为 null。</param>
	/// <param name="Plain">不带参数，再次打开就是回到已经开着的窗口。</param>
	internal readonly record struct Target(string? Exe, string? Package, bool Plain)
	{
		public bool IsKnown => Exe != null || Package != null;

		/// <summary>
		/// 就是这个程序本身。
		/// </summary>
		public bool IsSame(string image) => Exe != null ? image.Equals(Exe, StringComparison.OrdinalIgnoreCase) : IsInPackage(image);

		/// <summary>
		/// 是这个程序，或者它启动的同目录下的程序（如 Update.exe 启动的主程序）。Windows 目录下的程序互不相干，只认本身。
		/// </summary>
		public bool Covers(string image)
		{
			if (IsSame(image))
			{
				return true;
			}
			var folder = Path.GetDirectoryName(Exe);
			return !string.IsNullOrEmpty(folder) && !IsUnder(folder, Environment.GetFolderPath(Environment.SpecialFolder.Windows)) && IsUnder(image, folder);
		}

		static bool IsUnder(string path, string folder)
				=> (path + Path.DirectorySeparatorChar).StartsWith(Path.TrimEndingDirectorySeparator(folder) + Path.DirectorySeparatorChar, StringComparison.OrdinalIgnoreCase);

		/// <summary>
		/// 包的安装目录名是 名称_版本_架构_资源_发布者，包系列名只有首尾两段。
		/// </summary>
		bool IsInPackage(string image)
		{
			if (Package == null)
			{
				return false;
			}
			int split = Package.LastIndexOf('_');
			var name = Package[..(split + 1)];
			var publisher = Package[split..];
			int length = Package.Length;
			return image.Split(Path.DirectorySeparatorChar).Any(part => part.Length > length
					&& part.StartsWith(name, StringComparison.OrdinalIgnoreCase) && part.EndsWith(publisher, StringComparison.OrdinalIgnoreCase));
		}
	}

	readonly string[] _paths;
	readonly long _started = Stopwatch.GetTimestamp();
	readonly DateTime _startedAt = DateTime.Now;
	readonly HashSet<IntPtr> _before;
	readonly Dictionary<uint, (bool Fresh, bool Same)> _processes = [];
	readonly DispatcherTimer _timer = new() { Interval = TimeSpan.FromMilliseconds(150) };
	Target[]? _targets;
	// 打开时在前台的窗口
	IntPtr _origin;
	// 上一轮找到、还没到前台的窗口：先留一轮让它自己到前台
	IntPtr _candidate;
	int _raises;

	internal LaunchForeground(IEnumerable<string> paths)
	{
		_paths = [.. paths];
		_origin = GetForegroundWindow();
		_before = AppWindows().Select(w => w.Handle).ToHashSet();
		_timer.Tick += (_, _) => Check();
	}

	/// <summary>
	/// 在交给资源管理器打开之前调用。再次打开时接替上一次。
	/// </summary>
	/// <param name="paths">要打开的文件、快捷方式或文件夹，用来认出是哪个程序的窗口。留空时只续权限，不替谁提窗口。</param>
	public static void Begin(params IEnumerable<string> paths)
	{
		_current?._timer.Stop();
		AllowSetForegroundWindow(ASFW_ANY);
		_current = new LaunchForeground(paths);
		_current._timer.Start();
	}

	public static void Stop()
	{
		_current?._timer.Stop();
		_current = null;
	}

	void Check()
	{
		try
		{
			var elapsed = Stopwatch.GetElapsedTime(_started);
			var foreground = GetForegroundWindow();
			switch (Decide(elapsed, foreground, _origin, foreground != IntPtr.Zero && IsOwn(foreground), IsWindowVisible(_origin)))
			{
				case Step.Stop:
					Finish($"打开后 {elapsed.TotalSeconds:0.0} 秒前台 {DesktopHost.DescribeWindow(foreground)}{(foreground == _origin ? "（与打开前相同）" : "")}");
					return;
				case Step.Wait:
					return;
				case Step.Adopt:
					_origin = foreground;
					break;
				case Step.Act:
					break;
			}
			if (Busy())
			{
				return;
			}
			AllowSetForegroundWindow(ASFW_ANY);
			RaiseIfBehind(elapsed);
		}
		catch (Exception ex)
		{
			Log.Warn("让打开的窗口到前台时出错", ex);
			Finish(null);
		}
	}

	internal enum Step
	{
		Act,
		Adopt,
		Wait,
		Stop
	}

	/// <summary>
	/// 前台还停在打开时的窗口上才继续。切换途中、系统确认提示期间前台短暂为「无」，等着就行；
	/// 打开时在前台的搜索框、遮罩随后才收起，前台会交给本程序的另一个窗口，改认那个窗口。
	/// </summary>
	internal static Step Decide(TimeSpan elapsed, IntPtr foreground, IntPtr origin, bool own, bool originVisible)
			=> elapsed > Limit ? Step.Stop
			: foreground == IntPtr.Zero ? Step.Wait
			: foreground == origin ? own ? Step.Act : Step.Wait
			: own && !originVisible ? Step.Adopt
			: Step.Stop;

	void RaiseIfBehind(TimeSpan elapsed)
	{
		var window = Find(elapsed);
		if (window == IntPtr.Zero || window != _candidate)
		{
			_candidate = window;
			return;
		}
		if (_raises >= MaxRaises)
		{
			return;
		}
		_raises++;
		bool raised = SetForegroundWindow(window);
		Log.Info($"打开的窗口没有到最前面，{(raised ? "提到前台" : "提到前台被系统拒绝")}：{DesktopHost.DescribeWindow(window)}");
	}

	/// <summary>
	/// 从上到下找打开后新出现的窗口；没有新窗口、程序又早就开着时，过一会儿退而找它原来的窗口。
	/// </summary>
	internal IntPtr Find(TimeSpan elapsed)
	{
		var existing = IntPtr.Zero;
		foreach (var window in AppWindows())
		{
			bool known = _before.Contains(window.Handle);
			if (known && elapsed < ExistingDelay)
			{
				continue;
			}
			var (fresh, same) = Match(window.Process);
			if (!known && fresh)
			{
				return window.Handle;
			}
			if (known && same && existing == IntPtr.Zero)
			{
				existing = window.Handle;
			}
		}
		return existing;
	}

	(bool Fresh, bool Same) Match(uint process)
	{
		if (!_processes.TryGetValue(process, out var match))
		{
			_targets ??= [.. _paths.Select(Resolve)];
			var image = ImagePath(process);
			// 文档、网址由哪个程序打开认不出来，只认打开之后才启动的程序，别的程序这时弹出的窗口不算
			match = (_targets.Any(t => t.IsKnown ? image != null && t.Covers(image) : StartedSince(process)),
					image != null && _targets.Any(t => t.Plain && t.IsSame(image)));
			_processes[process] = match;
		}
		return match;
	}

	void Finish(string? result)
	{
		_timer.Stop();
		if (_current == this)
		{
			_current = null;
		}
		if (result != null)
		{
			Log.Info(result);
		}
	}

	internal static Target Resolve(string path)
	{
		if (IsExe(path))
		{
			return new Target(path, null, true);
		}
		if (!Path.GetExtension(path).Equals(".lnk", StringComparison.OrdinalIgnoreCase))
		{
			return default;
		}
		try
		{
			var (file, item, arguments) = ShortcutTargets.ReadLaunch(path);
			bool plain = arguments.Length == 0;
			if (file.Length > 0)
			{
				return IsExe(file) ? new Target(file, null, plain) : default;
			}
			// 商店应用的快捷方式指向应用列表里的一项，解析名是 包系列名!应用
			int split = item.IndexOf('!');
			return split > 0 && item.IndexOf('_') is > 0 and var at && at < split ? new Target(null, item[..split], plain) : default;
		}
		catch (Exception ex)
		{
			Log.Warn("读取快捷方式指向的程序失败", ex);
			return default;
		}
	}

	static bool IsExe(string path) => Path.GetExtension(path).Equals(".exe", StringComparison.OrdinalIgnoreCase);

	/// <summary>
	/// 其他程序看得见的主窗口，从上到下。工具窗口、通知和弹出的附属窗口都不算。
	/// </summary>
	static List<AppWindow> AppWindows()
	{
		var windows = new List<AppWindow>();
		EnumWindows((hwnd, _) =>
		{
			if (IsWindowVisible(hwnd) && !IsIconic(hwnd) && GetWindow(hwnd, GW_OWNER) == IntPtr.Zero
					&& (GetWindowLongPtr(hwnd, GWL_EXSTYLE).ToInt64() & (WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE)) == 0)
			{
				GetWindowThreadProcessId(hwnd, out uint process);
				var rect = GetWindowRect(hwnd);
				if (process != (uint)Environment.ProcessId && rect.Width > 0 && rect.Height > 0 && !DesktopHost.IsCloaked(hwnd) && !DesktopHost.IsDesktopSurface(hwnd))
				{
					windows.Add(new AppWindow(hwnd, process));
				}
			}
			return true;
		}, IntPtr.Zero);
		return windows;
	}

	static bool IsOwn(IntPtr hwnd)
	{
		GetWindowThreadProcessId(hwnd, out uint process);
		return process == (uint)Environment.ProcessId;
	}

	static string? ImagePath(uint process)
	{
		using var handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, process);
		var path = new StringBuilder(32768);
		int size = path.Capacity;
		return !handle.IsInvalid && QueryFullProcessImageName(handle, 0, path, ref size) ? path.ToString() : null;
	}

	bool StartedSince(uint process)
	{
		try
		{
			using var p = Process.GetProcessById((int)process);
			return p.StartTime >= _startedAt;
		}
		catch (Exception ex) when (ex is ArgumentException or InvalidOperationException or Win32Exception)
		{
			// 已经退出，或者没有权限查询
			return false;
		}
	}
}
