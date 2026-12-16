using System.Diagnostics;
using System.Windows.Threading;
using Microsoft.Win32;
using MyDesktop.Native;
using MyDesktop.Views;

namespace MyDesktop.Services;

internal sealed partial class FenceManager
{
	static readonly TimeSpan ClickLeaveDelay = TimeSpan.FromMilliseconds(300);
	readonly DispatcherTimer _clickRaiseTimer = new();
	FenceWindow? _clickRaised;
	long? _clickLeftAt;
	bool _releaseAfterInteraction;

	public bool IsClickRaised(FenceWindow window) => _clickRaised == window;

	// 单独发布时也要在锁屏、注销、断开会话和睡眠时清除置顶。不依赖背景取景的会话通知。
	void OnClickRaiseSessionSwitch(object sender, SessionSwitchEventArgs e)
	{
		if (e.Reason is SessionSwitchReason.SessionLock or SessionSwitchReason.SessionLogoff or SessionSwitchReason.ConsoleDisconnect or SessionSwitchReason.RemoteDisconnect)
		{
			_dispatcher.InvokeAsync(ReleaseClickRaise);
		}
	}

	void OnClickRaisePowerChange(object sender, PowerModeChangedEventArgs e)
	{
		if (e.Mode == PowerModes.Suspend)
		{
			_dispatcher.InvokeAsync(ReleaseClickRaise);
		}
	}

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
		if (Core.DesktopHost.IsAdjustingZOrder)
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

	bool IsClickRaiseSurface(FenceWindow window, IntPtr hit)
	{
		if (hit == IntPtr.Zero)
		{
			return false;
		}
		var owner = NativeMethods.GetWindow(hit, NativeMethods.GW_OWNER);
		if (hit == window.Handle || owner == window.Handle)
		{
			return true;
		}
#if CLICK_RAISE_WITH_PREVIEW
		// 只保护来自当前分区的预览和它的弹窗，设置等独立窗口仍按外部处理。
		if (Preview.IsFrom(window))
		{
			foreach (var preview in System.Windows.Application.Current.Windows.OfType<FilePreviewWindow>())
			{
				var handle = new System.Windows.Interop.WindowInteropHelper(preview).Handle;
				if (handle != IntPtr.Zero && (hit == handle || owner == handle))
				{
					return true;
				}
			}
		}
#endif
		return false;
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
		EndPeek(false);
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
