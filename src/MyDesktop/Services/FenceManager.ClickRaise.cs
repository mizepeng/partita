using System.Diagnostics;
using System.Windows.Threading;
using MyDesktop.Core;
using MyDesktop.Native;
using MyDesktop.Views;
using static MyDesktop.Native.NativeMethods;

namespace MyDesktop.Services;

internal sealed partial class FenceManager
{
	static readonly TimeSpan ClickLeaveDelay = TimeSpan.FromMilliseconds(300);
	readonly DispatcherTimer _clickRaiseTimer = new();
	FenceWindow? _clickRaised;
	long? _clickLeftAt;
	bool _releaseAfterInteraction;
	// 切到别的程序时还在操作（右键菜单等）的临时展开分区，操作结束后再让位
	readonly DispatcherTimer _hoverYieldTimer = new() { Interval = TimeSpan.FromMilliseconds(100) };
	FenceWindow? _hoverYieldPending;

	public bool IsClickRaised(FenceWindow window) => _clickRaised == window;

	public void RaiseOnClick(FenceWindow window)
	{
		if (!Settings.RaiseFenceOnClick || _peeking || _fencesHidden || _shutdown || !window.CanRaiseOnClick)
		{
			return;
		}
		// 原生窗口排序期间会同步收到窗口消息。先完成交接和订阅，避免回调已解除后又装回观察器。
		var previous = _clickRaised;
		_clickRaised = window;
		_releaseAfterInteraction = false;
		ClickPointerChanged(window, true);
		if (_mouse != null)
		{
			_mouse.PressObserved = OnClickRaisePress;
		}
		if (previous != window)
		{
			if (previous != null)
			{
				SyncClickRaise(previous);
			}
			SyncClickRaise(window);
		}
	}

	static void SyncClickRaise(FenceWindow window)
	{
		// DesktopHost 在批量排序中不能再次排序。等当前消息返回，再按当时的点击、悬停和显隐状态同步。
		if (DesktopHost.IsAdjustingZOrder)
		{
			window.Dispatcher.InvokeAsync(() => window.SyncExpandedZOrder());
			return;
		}
		window.SyncExpandedZOrder();
	}

	// 以按下时实际命中的窗口为准，设置和普通对话框也算分区外。命中失败时再用当时的屏幕坐标。
	internal void OnClickRaisePress(IntPtr hit, POINT point)
	{
		if (_clickRaised is not { } window || IsClickRaiseSurface(window, hit)
				|| (hit == IntPtr.Zero && window.GetBounds().Contains(point)))
		{
			return;
		}
		// 拖动或验证中仍保护当前操作。明确点到外面时，不等编辑框失焦或菜单关闭后的下一次计时。
		if (window.ProtectsOutsidePress)
		{
			OnClickRaiseInterrupted();
			return;
		}
		ReleaseClickRaise();
	}

	public bool IsClickRaiseSurface(FenceWindow window, IntPtr hit)
	{
		if (hit == IntPtr.Zero)
		{
			return false;
		}
		var owner = NativeMethods.GetWindow(hit, NativeMethods.GW_OWNER);
		return hit == window.Handle || owner == window.Handle || Preview.IsPreviewWindow(window, hit, owner);
	}

	public void ClickPointerChanged(FenceWindow window, bool inside)
	{
		if (_clickRaised != window)
		{
			return;
		}
		_clickLeftAt = inside ? null : Stopwatch.GetTimestamp();
		_clickRaiseTimer.Stop();
		_clickRaiseTimer.Interval = ClickLeaveDelay;
		_clickRaiseTimer.Start();
	}

	void CheckClickRaise(object? sender, EventArgs e)
	{
		if (_clickRaised is not { } window)
		{
			return;
		}
		// 切换标签、鼠标捕获和原生菜单都可能让 WPF 收不到进出事件。仅浮起期间复核实际位置。
		if (!_releaseAfterInteraction)
		{
			if (window.GetBounds().Contains(NativeMethods.GetCursorPos()))
			{
				_clickLeftAt = null;
				_clickRaiseTimer.Interval = ClickLeaveDelay;
				return;
			}
			// 早到的回调只等剩余时间，避免多等一整个周期。
			_clickLeftAt ??= Stopwatch.GetTimestamp();
			var remaining = ClickLeaveDelay - Stopwatch.GetElapsedTime(_clickLeftAt.Value);
			if (remaining > TimeSpan.Zero)
			{
				_clickRaiseTimer.Interval = TimeSpan.FromMilliseconds(Math.Ceiling(remaining.TotalMilliseconds));
				return;
			}
		}
		if (window.HoldsClickRaise)
		{
			_clickRaiseTimer.Interval = TimeSpan.FromMilliseconds(100);
			return;
		}
		ReleaseClickRaise();
	}

	void OnClickRaiseInterrupted()
	{
		if (_clickRaised?.HoldsClickRaise == true)
		{
			_releaseAfterInteraction = true;
			_clickRaiseTimer.Interval = TimeSpan.FromMilliseconds(100);
			return;
		}
		ReleaseClickRaise();
	}

	void OnItemOpening()
	{
		ReleaseClickRaise();
		// 鼠标还停在卷起后悬停展开的分区里，不让位的话它会一直盖在刚打开的窗口上面
		if (Settings.YieldAfterOpen)
		{
			foreach (var window in _windows)
			{
				if (window.HoverRaised)
				{
					YieldHoverRaise(window);
				}
			}
		}
		EndPeek(false);
	}

	/// <summary>
	/// 切到别的程序时，临时展开的分区同样让位。正在操作的先等操作结束。
	/// 按空格弹出的第三方预览窗口也会抢前台，它是接着在分区里操作，不算切走。
	/// </summary>
	void OnAppForeground(IntPtr hwnd)
	{
		if (!Settings.YieldAfterOpen || !_windows.Any(w => w.HoverRaised) || FilePreview.IsToolWindow(Settings, hwnd))
		{
			return;
		}
		foreach (var window in _windows)
		{
			if (!window.HoverRaised)
			{
				continue;
			}
			if (window.HoldsClickRaise)
			{
				_hoverYieldPending = window;
				_hoverYieldTimer.Start();
				continue;
			}
			YieldHoverRaise(window);
		}
	}

	void CheckHoverYield(object? sender, EventArgs e)
	{
		var hwnd = GetForegroundWindow();
		// 等待期间已经收起，或又回到桌面（比如验证完身份），就不用让位了
		bool wanted = _hoverYieldPending is { HoverRaised: true } && hwnd != IntPtr.Zero && !IsPrivacyDesktop(hwnd);
		if (wanted && _hoverYieldPending!.HoldsClickRaise)
		{
			return;
		}
		var window = _hoverYieldPending;
		_hoverYieldPending = null;
		_hoverYieldTimer.Stop();
		if (wanted)
		{
			YieldHoverRaise(window!);
		}
	}

	static void YieldHoverRaise(FenceWindow window)
	{
		window.YieldHoverRaise();
		SyncClickRaise(window);
	}

	public void ReleaseClickRaise(FenceWindow window)
	{
		if (_clickRaised == window)
		{
			ReleaseClickRaise();
		}
	}

	void ReleaseClickRaise()
	{
		if (_clickRaised is not { } window)
		{
			return;
		}
		_clickRaised = null;
		_clickRaiseTimer.Stop();
		if (_mouse != null)
		{
			_mouse.PressObserved = null;
		}
		SyncClickRaise(window);
	}
}
