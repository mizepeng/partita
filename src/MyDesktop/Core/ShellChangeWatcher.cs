using System.Runtime.InteropServices;
using System.Text;
using System.Windows.Interop;
using System.Windows.Threading;
using static MyDesktop.Native.NativeMethods;

namespace MyDesktop.Core;

/// <summary>
/// 一批 Shell 变更通知合并后的结果：All 为真时图标全部重新加载，否则只重新加载 Items 里的项目和 Folders 里各目录下的项目。
/// </summary>
internal sealed record IconChanges(bool All, IReadOnlySet<string> Items, IReadOnlySet<string> Folders);

/// <summary>
/// 在隐藏的消息窗口上接收 Shell 变更通知（SHChangeNotifyRegister），资源管理器就是靠它刷新角标的：
/// 角标软件状态变了（git 提交、网盘同步完成）时调 SHChangeNotify 发 SHCNE_UPDATEITEM / SHCNE_UPDATEDIR，文件本身不变。
/// 通知常一次来一大批（git checkout、批量同步），合并后统一触发 Changed。
/// 资源管理器转发时，一处登记里攒到约 20 条就不再逐个说，只说登记的那个文件夹变了。只登记整个桌面的话，
/// 别处一忙，映射分区里的变化就被并成「桌面变了」，所以正在显示的文件夹要逐个登记，各算各的。
/// </summary>
internal sealed class ShellChangeWatcher : IDisposable
{
	const int WM_SHELLCHANGE = WM_APP + 1;
	const int Events = SHCNE_UPDATEITEM | SHCNE_UPDATEDIR | SHCNE_UPDATEIMAGE | SHCNE_ASSOCCHANGED;

	readonly HwndSource _window;
	readonly DispatcherTimer _timer;
	// 登记在哪个资源管理器进程里；0 为还没有登记过
	uint _server;
	// 整个桌面那一份的登记编号，0 为没登记上
	uint _everywhere;
	// 各文件夹的登记编号，键是规范化的路径；没登记上的是 0，不再试
	readonly Dictionary<string, uint> _registrations = new(StringComparer.OrdinalIgnoreCase);
	bool _all;
	HashSet<string> _items = new(StringComparer.OrdinalIgnoreCase);
	HashSet<string> _folders = new(StringComparer.OrdinalIgnoreCase);

	public event Action<IconChanges>? Changed;

	public ShellChangeWatcher()
	{
		var parameters = new HwndSourceParameters("MyDesktopShellChange")
		{
			Width = 0,
			Height = 0,
			WindowStyle = 0,
			// 只收消息的窗口
			ParentWindow = new IntPtr(-3),
		};
		_window = new HwndSource(parameters);
		_window.AddHook(WndProc);
		// 以管理员身份运行时，放行资源管理器（普通权限）投递的通知
		ChangeWindowMessageFilterEx(_window.Handle, WM_SHELLCHANGE, MSGFLT_ALLOW, IntPtr.Zero);
		// 首条通知后等一会儿再统一处理，不顺延：通知持续不断时也能定时跟上
		_timer = new DispatcherTimer { Interval = TimeSpan.FromMilliseconds(500) };
		_timer.Tick += (_, _) => Flush();
	}

	/// <summary>
	/// 收整个桌面的通知，和 folders 里各个文件夹的（只含直接放在里面的）。正在显示的文件夹变了、资源管理器可能换了进程时都要再调用，没有变化时什么也不做。
	/// 注册失败只是角标不能及时更新，图标照常显示，所以记日志后继续。
	/// </summary>
	public void Follow(IEnumerable<string> folders)
	{
		// 资源管理器正在重启：登记跟着旧进程没了，等新的出来
		if (DesktopHost.FindProgman(out uint server) == IntPtr.Zero)
		{
			return;
		}
		if (server != _server)
		{
			// 旧编号可能已经给了别的程序，不能拿去注销
			_registrations.Clear();
			if (_server != 0)
			{
				// 中间这一段的通知没有人转发，全部重新加载
				_all = true;
				_timer.Start();
			}
			_server = server;
			_everywhere = RegisterEverywhere();
		}
		var wanted = new HashSet<string>(folders.Select(PathUtil.Normalize).Where(f => f.Length > 0), StringComparer.OrdinalIgnoreCase);
		foreach (var (folder, registration) in _registrations.Where(r => !wanted.Contains(r.Key)).ToList())
		{
			Deregister(registration);
			_registrations.Remove(folder);
		}
		foreach (var folder in wanted.Where(f => !_registrations.ContainsKey(f)))
		{
			_registrations[folder] = RegisterFolder(folder);
		}
	}

	/// <summary>
	/// 以命名空间的根（桌面）递归注册，收到所有位置的通知。角标软件可能用另一种地址来说「下载」「文档」这些系统文件夹，按路径登记的收不到，要靠这一份。
	/// </summary>
	uint RegisterEverywhere()
	{
		if (SHGetSpecialFolderLocation(IntPtr.Zero, CSIDL_DESKTOP, out var desktop) != 0)
		{
			Log.Warn("取不到桌面的 PIDL，无法注册 Shell 变更通知，角标不会随状态变化及时更新");
			return 0;
		}
		return Register(desktop, true, Events, "桌面");
	}

	uint RegisterFolder(string folder)
	{
		// 最后一级会被当成文件。这样登记以后，资源管理器不再认它下面的子文件夹，本程序和别的程序再登记子文件夹都收不到通知（实测），
		// 所以先拼里面的一个文件，再去掉最后一级
		var pidl = SHSimpleIDListFromPath(folder + @"\_");
		if (pidl == IntPtr.Zero || !ILRemoveLastID(pidl))
		{
			Log.Warn($"取不到文件夹的 PIDL，里面的角标可能不会及时更新：{folder}");
			return 0;
		}
		return Register(pidl, false, SHCNE_UPDATEITEM | SHCNE_UPDATEDIR, folder);
	}

	/// <summary>
	/// 登记一处并释放 pidl，返回登记编号。
	/// </summary>
	uint Register(IntPtr pidl, bool recursive, int events, string place)
	{
		var entry = new SHChangeNotifyEntry { pidl = pidl, fRecursive = recursive };
		uint registration = SHChangeNotifyRegister(_window.Handle, SHCNRF_ShellLevel | SHCNRF_NewDelivery, events, WM_SHELLCHANGE, 1, ref entry);
		ILFree(pidl);
		if (registration == 0)
		{
			Log.Warn($"注册 Shell 变更通知失败，角标可能不会及时更新：{place}");
		}
		return registration;
	}

	static void Deregister(uint registration)
	{
		if (registration != 0)
		{
			SHChangeNotifyDeregister(registration);
		}
	}

	IntPtr WndProc(IntPtr hwnd, int msg, IntPtr wParam, IntPtr lParam, ref bool handled)
	{
		if (msg != WM_SHELLCHANGE)
		{
			return IntPtr.Zero;
		}
		handled = true;
		var lockHandle = SHChangeNotification_Lock(wParam, (uint)lParam.ToInt64(), out var pidls, out int eventId);
		if (lockHandle == IntPtr.Zero)
		{
			return IntPtr.Zero;
		}
		try
		{
			if ((eventId & (SHCNE_UPDATEIMAGE | SHCNE_ASSOCCHANGED)) != 0)
			{
				_all = true;
			}
			else if ((eventId & (SHCNE_UPDATEITEM | SHCNE_UPDATEDIR)) != 0 && PathOf(Marshal.ReadIntPtr(pidls)) is string path)
			{
				((eventId & SHCNE_UPDATEDIR) != 0 ? _folders : _items).Add(path);
			}
			else
			{
				return IntPtr.Zero;
			}
		}
		finally
		{
			SHChangeNotification_Unlock(lockHandle);
		}
		if (!_timer.IsEnabled)
		{
			_timer.Start();
		}
		return IntPtr.Zero;
	}

	/// <summary>
	/// 文件系统项目的路径；不在文件系统里的（控制面板等）返回 null。
	/// </summary>
	static string? PathOf(IntPtr pidl)
	{
		if (pidl == IntPtr.Zero)
		{
			return null;
		}
		var path = new StringBuilder(260);
		return SHGetPathFromIDList(pidl, path) && path.Length > 0 ? path.ToString().TrimEnd('\\') : null;
	}

	void Flush()
	{
		_timer.Stop();
		var changes = new IconChanges(_all, _items, _folders);
		_all = false;
		_items = new(StringComparer.OrdinalIgnoreCase);
		_folders = new(StringComparer.OrdinalIgnoreCase);
		Changed?.Invoke(changes);
	}

	public void Dispose()
	{
		_timer.Stop();
		// 资源管理器已经不是登记时的那个进程，登记早就没了，编号不能再用
		if (DesktopHost.FindProgman(out uint server) != IntPtr.Zero && server == _server)
		{
			Deregister(_everywhere);
			foreach (uint registration in _registrations.Values)
			{
				Deregister(registration);
			}
		}
		_registrations.Clear();
		_window.Dispose();
	}
}
