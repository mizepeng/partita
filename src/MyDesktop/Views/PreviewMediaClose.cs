using System.ComponentModel;
using System.Runtime.InteropServices;
using System.Windows;
using System.Windows.Input;
using System.Windows.Threading;
using MyDesktop.Native;
using Microsoft.Win32.SafeHandles;

namespace MyDesktop.Views;

/// <summary>
/// 正在打开的播放器需要界面线程分发就绪或失败通知。此时对同一文件同步调用 Shell 可能拖住双方。
/// 只让相关命令异步等待原播放器清理，确认窗口、选区及文件未变后仍由原界面线程执行。
/// </summary>
internal sealed class PreviewMediaClose : IDisposable
{
	[ThreadStatic]
	static List<PreviewMediaClose>? _pending;
	[ThreadStatic]
	static Dictionary<string, Command>? _commands;

	sealed class Command
	{
		public readonly nint Foreground = NativeMethods.GetForegroundWindow();
		public bool Superseded;
	}

	[ThreadStatic]
	static int _interruption;
	readonly TaskCompletionSource<bool> _done = new(TaskCreationOptions.RunContinuationsAsynchronously);
	readonly string _path;
	readonly FileInfoByHandle? _original;

	internal PreviewMediaClose(string path)
	{
		_path = path;
		// 命令到达之前同一路径也可能已换了文件。登记时只读取元数据，不保留文件句柄。
		_original = Identify(path);
		if (_commands?.TryGetValue(path, out var old) == true)
		{
			old.Superseded = true;
		}
		(_pending ??= []).Add(this);
	}

	internal void Complete() => _done.TrySetResult(true);

	// 改选后再选回、切换标签、锁屏或进入隐私都作废旧命令，播放器仍独立完成清理。
	internal static void Interrupt() => _interruption++;

	// 桌面转发的按键可能来自 Explorer，原图标层不会收到失焦事件。复用现有前台通知，不另外装钩子。
	internal static void ForegroundChanged(nint hwnd)
	{
		if (_commands is { Count: > 0 })
		{
			foreach (var command in _commands.Values)
			{
				command.Superseded |= hwnd != command.Foreground;
			}
		}
	}

	public void Dispose()
	{
		_pending?.Remove(this);
		_done.TrySetResult(false);
	}

	// BY_HANDLE_FILE_INFORMATION。文件序号与卷共同标识对象，另核对创建时间、修改时间和大小。
	[StructLayout(LayoutKind.Sequential)]
	struct FileInfoByHandle
	{
		public uint Attributes;
		public System.Runtime.InteropServices.ComTypes.FILETIME Created, Accessed, Written;
		public uint Volume, SizeHigh, SizeLow, Links, IndexHigh, IndexLow;
	}

	[DllImport("kernel32.dll", CharSet = CharSet.Unicode)]
	static extern SafeFileHandle CreateFile(string path, uint access, FileShare share, nint security, FileMode mode, uint flags, nint template);

	[DllImport("kernel32.dll")]
	static extern bool GetFileInformationByHandle(SafeFileHandle handle, out FileInfoByHandle info);

	static FileInfoByHandle? Identify(string path)
	{
		// 只查身份，不请求读写数据，不跟随重解析点，不触发云文件下载。支持多选中夹带目录。
		const uint flags = 0x02000000 | 0x00200000 | 0x00100000;
		using var handle = CreateFile(path, 0, FileShare.ReadWrite | FileShare.Delete, 0, FileMode.Open, flags, 0);
		if (handle.IsInvalid || !GetFileInformationByHandle(handle, out var info) || (info.IndexHigh | info.IndexLow) == 0)
		{
			return null;
		}
		info.Accessed = default;
		return info;
	}

	internal static async Task<bool> RunAsync(Window owner, IReadOnlyList<FenceItem> items, Func<bool> stillCurrent, Action? execute = null)
	{
		// 完成通知和命令派发之间仍可收到重复按键。保留整组选区的占用，直到原命令真正返回。
		if (_commands is { Count: > 0 } && items.Any(i => _commands.ContainsKey(i.FullPath)))
		{
			return false;
		}
		var closing = _pending is { Count: > 0 }
				? _pending.Where(p => items.Any(i => StringComparer.OrdinalIgnoreCase.Equals(i.FullPath, p._path))).ToArray()
				: [];
		if (closing.Length == 0)
		{
			execute?.Invoke();
			return true;
		}
		if (!owner.IsVisible)
		{
			return false;
		}
		var originals = new Dictionary<string, FileInfoByHandle>(StringComparer.OrdinalIgnoreCase);
		foreach (var item in items)
		{
			if (!item.IsVirtual)
			{
				if (Identify(item.FullPath) is not { } info)
				{
					return false;
				}
				originals[item.FullPath] = info;
			}
		}
		if (closing.Any(p => p._original == null || !originals.TryGetValue(p._path, out var current) || !p._original.Value.Equals(current)))
		{
			return false;
		}
		var command = new Command();
		_commands ??= new(StringComparer.OrdinalIgnoreCase);
		foreach (var item in items)
		{
			_commands[item.FullPath] = command;
		}
		int interruption = _interruption;
		bool cancelled = false;
		void Cancel(object? sender, EventArgs e) => cancelled = true;
		void OnKey(object sender, KeyEventArgs e) => cancelled |= e.Key == Key.Escape;
		void OnVisible(object sender, DependencyPropertyChangedEventArgs e) => cancelled |= !owner.IsVisible;
		void OnItemChanged(object? sender, PropertyChangedEventArgs e)
		{
			cancelled |= e.PropertyName is nameof(FenceItem.RenameText) or nameof(FenceItem.IsRenaming) or nameof(FenceItem.IsInFlight)
					or nameof(FenceItem.Modified) or nameof(FenceItem.Size) or nameof(FenceItem.DisplayName);
		}
		foreach (var item in items)
		{
			item.PropertyChanged += OnItemChanged;
		}
		owner.Closed += Cancel;
		owner.Deactivated += Cancel;
		owner.IsVisibleChanged += OnVisible;
		owner.AddHandler(Keyboard.PreviewKeyDownEvent, (KeyEventHandler)OnKey, true);
		try
		{
			var results = await Task.WhenAll(closing.Select(p => p._done.Task));
			if (results.Contains(false) || owner.Dispatcher.HasShutdownStarted)
			{
				return false;
			}
			// 播放器的就绪回调可能比已经排队的输入优先。让改选、取消及重复按键先在占用期间处理。
			await Dispatcher.Yield(DispatcherPriority.Background);
			if (cancelled || interruption != _interruption || !owner.IsVisible || owner.Dispatcher.HasShutdownStarted || !stillCurrent()
					|| command.Superseded || NativeMethods.GetForegroundWindow() != command.Foreground)
			{
				return false;
			}
			foreach (var (path, original) in originals)
			{
				if (Identify(path) is not { } current || !original.Equals(current))
				{
					return false;
				}
			}
			execute?.Invoke();
			return true;
		}
		finally
		{
			foreach (var item in items)
			{
				item.PropertyChanged -= OnItemChanged;
				_commands.Remove(item.FullPath);
			}
			owner.Closed -= Cancel;
			owner.Deactivated -= Cancel;
			owner.IsVisibleChanged -= OnVisible;
			owner.RemoveHandler(Keyboard.PreviewKeyDownEvent, (KeyEventHandler)OnKey);
		}
	}
}
