using System.ComponentModel;
using System.Windows;
using System.Windows.Interop;
using System.Windows.Threading;
using Microsoft.Win32;
using MyDesktop.Core;
using MyDesktop.Models;
using MyDesktop.Views;
using static MyDesktop.Native.NativeMethods;

namespace MyDesktop.Services;

internal sealed record PreviewSource(Window Owner, FenceItem[] Items, FenceItem[] Selection, int Index,
		Func<FenceItem, bool> Contains, Action<FenceItem> Open)
{
	public static bool Eligible(FenceItem item) => !item.IsVirtual && !item.IsInFlight && !item.IsRenaming && Path.IsPathFullyQualified(item.FullPath);

	public static bool Allowed(PrivacyArea area) => Privacy.Current.For(area) is { Icons: false, Names: false };

	public static PreviewSource? Create(Window owner, IEnumerable<FenceItem> order, List<FenceItem> selected, FenceItem? current,
			Func<FenceItem, bool> contains, Action<FenceItem> open)
	{
		var selectedSet = selected.Where(Eligible).ToHashSet();
		if (selectedSet.Count == 0)
		{
			return null;
		}
		var items = order.Where(i => Eligible(i) && (selected.Count == 1 || selectedSet.Contains(i))).ToArray();
		int index = Array.FindIndex(items, i => i == current);
		if (index < 0)
		{
			index = Array.FindIndex(items, selectedSet.Contains);
		}
		return index < 0 ? null : new(owner, items, selected.Where(Eligible).ToArray(), index, contains, open);
	}

	public bool Valid(FenceItem item) => Owner.IsVisible && Eligible(item) && Contains(item);

	/// <summary>
	/// 打开文件夹视图里的文件，默认像资源管理器里双击一样用默认程序打开；测试替换成记录路径，不启动外部程序。
	/// </summary>
	public Action<string> OpenFile { get; init; } = OpenWithShell;

	static void OpenWithShell(string path)
	{
		// 打开由资源管理器执行，把前台权限转让出去，被打开的程序才能到前台。
		AllowSetForegroundWindow(ASFW_ANY);
		try
		{
			ExplorerShell.Open(path, Path.GetDirectoryName(path)!);
		}
		catch (Exception ex) when (ex is Win32Exception { NativeErrorCode: 1223 } || ex.HResult == unchecked((int)0x800704C7))
		{
			// 用户在 UAC 等提示中取消（ERROR_CANCELLED）
		}
		catch (Exception ex)
		{
			Log.Warn($"预览中打开文件失败：{path}", ex);
			MessageDialog.Show(L.OpenFailedTitle, L.OpenFailed(Path.GetFileName(path), ex.Message), L.Ok);
		}
	}
}

internal sealed class PreviewController(FenceManager? manager = null)
{
	public void RefreshAppearance() => _window?.ApplyAppearance();

	public void SyncCapture() => _window?.SyncCapture();
	internal PreviewDevicePool Devices { get; } = new();

	public void StopCapture()
	{
		Devices.Clear();
		_window?.StopCapture();
		if (_window?.Backdrop is GlassBackdrop && manager?.Settings is { PrivacyMode: true } or { HardwareAcceleration: false })
		{
			_window.ApplyAppearance();
		}
	}

	PreviewSource? _source;
	FilePreviewWindow? _window;
	CancellationTokenSource? _pending;
	PreviewProvider _provider;
	IntPtr _previous;
	int _index;

	public bool IsFrom(Window owner) => _source?.Owner == owner;

	public bool IsPreviewWindow(Window source, IntPtr hit, IntPtr owner)
	{
		if (!IsFrom(source) || _window == null)
		{
			return false;
		}
		var handle = new WindowInteropHelper(_window).Handle;
		return handle != IntPtr.Zero && (hit == handle || owner == handle);
	}

	public void CloseFor(Window owner)
	{
		if (IsFrom(owner))
		{
			Close();
		}
	}

	// 第三方检测尚未返回时用户已换了选区，不再派发旧请求。
	public void SelectionChanged()
	{
		if (_window == null && _source != null)
		{
			Close();
		}
	}

	public void SettingsChanged(AppSettings settings)
	{
		if (!settings.UsesPreviewCapture() || settings.PrivacyMode)
		{
			StopCapture();
		}
		if (_source != null && _provider != settings.PreviewTool)
		{
			Close();
		}
	}

	public bool ToggleOff()
	{
		if (_source == null)
		{
			return false;
		}
		Close(true);
		return true;
	}

	public bool Start(AppSettings settings, PreviewSource? source)
	{
		if (source == null || !source.Valid(source.Items[source.Index]) || settings.PreviewTool == PreviewProvider.None)
		{
			return false;
		}
		_source = source;
		_index = source.Index;
		_previous = GetForegroundWindow();
		_provider = settings.PreviewTool;
		source.Owner.IsVisibleChanged += OwnerVisibilityChanged;
		source.Owner.Closed += OwnerClosed;
		Privacy.Changed += CheckPrivacy;
		SystemEvents.SessionSwitch += SessionChanged;
		_pending = new CancellationTokenSource();
		_ = ChooseAsync(settings, source, _pending.Token);
		return true;
	}

	async Task ChooseAsync(AppSettings settings, PreviewSource source, CancellationToken token)
	{
		try
		{
			var provider = settings.PreviewTool;
			DetectedPreviewTool? tool = null;
			if (provider is not (PreviewProvider.BuiltIn or PreviewProvider.Custom))
			{
				var detection = Task.Run(() => FilePreview.ResolveForPreview(provider), token);
				tool = await detection.WaitAsync(TimeSpan.FromMilliseconds(1500), token);
			}
			token.ThrowIfCancellationRequested();
			if (GetForegroundWindow() != _previous || !source.Valid(source.Items[_index]) || provider != settings.PreviewTool)
			{
				Close();
				return;
			}
			if (provider != PreviewProvider.BuiltIn)
			{
				Close();
				if (provider == PreviewProvider.Custom || tool != null)
				{
					_ = FilePreview.DispatchExternal(settings, tool, source.Selection);
				}
				return;
			}
			var window = new FilePreviewWindow(settings, source.Owner, manager);
			_window = window;
			window.Navigate += Navigate;
			window.OpenCurrent += OpenCurrent;
			window.OpenEntry += OpenEntry;
			window.Dismiss += Close;
			window.Closed += PreviewClosed;
			ShowItem();
			window.ShowAt(new WindowInteropHelper(source.Owner).Handle);
		}
		catch (OperationCanceledException) when (token.IsCancellationRequested)
		{
		}
		catch (Exception ex)
		{
			if (!token.IsCancellationRequested)
			{
				Log.Warn($"文件预览启动失败：{ex.GetType().Name}");
				Close();
			}
		}
	}

	void ShowItem()
	{
		var source = _source!;
		_window!.Display(source.Items[_index], _index, source.Items.Length, source.Valid);
	}

	void Navigate(int direction)
	{
		if (_source == null)
		{
			return;
		}
		for (int i = _index + direction; i >= 0 && i < _source.Items.Length; i += direction)
		{
			if (_source.Valid(_source.Items[i]))
			{
				_index = i;
				ShowItem();
				return;
			}
		}
	}

	void OpenCurrent()
	{
		if (_source is { } source && source.Items[_index] is { } current && source.Valid(current))
		{
			Close();
			if (source.Valid(current))
			{
				source.Open(current);
			}
		}
	}

	/// <summary>
	/// 文件夹视图里的文件：只接受当前预览的文件夹之下的路径，先关闭预览，再像资源管理器里双击一样用默认程序打开。
	/// </summary>
	void OpenEntry(string path)
	{
		if (_source is not { } source || source.Items[_index] is not { } current || !source.Valid(current))
		{
			return;
		}
		string root = Path.TrimEndingDirectorySeparator(current.FullPath) + Path.DirectorySeparatorChar;
		if (!path.StartsWith(root, StringComparison.OrdinalIgnoreCase))
		{
			return;
		}
		Close();
		source.OpenFile(path);
	}

	void CheckPrivacy()
	{
		if (_source is { } source && !source.Valid(source.Items[_index]))
		{
			Close();
		}
	}

	void SessionChanged(object sender, SessionSwitchEventArgs e)
	{
		if (e.Reason is SessionSwitchReason.SessionLock or SessionSwitchReason.RemoteDisconnect or SessionSwitchReason.ConsoleDisconnect)
		{
			var pending = _pending;
			_source?.Owner.Dispatcher.BeginInvoke(DispatcherPriority.Send, () =>
			{
				if (pending == null || pending != _pending)
				{
					return;
				}
				StopCapture();
				Close();
			});
		}
	}

	void OwnerVisibilityChanged(object sender, DependencyPropertyChangedEventArgs e) => CheckPrivacy();
	void OwnerClosed(object? sender, EventArgs e) => Close();

	void PreviewClosed(object? sender, EventArgs e)
	{
		_window = null;
		Close();
	}

	public void Close(bool restore = false)
	{
		if (_source is not { } source)
		{
			return;
		}
		_source = null;
		_pending?.Cancel();
		_pending?.Dispose();
		_pending = null;
		source.Owner.IsVisibleChanged -= OwnerVisibilityChanged;
		source.Owner.Closed -= OwnerClosed;
		Privacy.Changed -= CheckPrivacy;
		SystemEvents.SessionSwitch -= SessionChanged;
		if (_window is { } window)
		{
			_window = null;
			window.Closed -= PreviewClosed;
			window.Navigate -= Navigate;
			window.OpenCurrent -= OpenCurrent;
			window.OpenEntry -= OpenEntry;
			window.Dismiss -= Close;
			bool hadFocus = GetForegroundWindow() == new WindowInteropHelper(window).Handle;
			if (restore && hadFocus && source.Owner.IsVisible && _previous != IntPtr.Zero && IsWindow(_previous))
			{
				SetForegroundWindow(_previous);
			}
			window.Close();
		}
	}
}
