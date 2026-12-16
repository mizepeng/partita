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
		if (_clickRaised != window)
		{
			ReleaseClickRaise();
			_clickRaised = window;
			window.SyncExpandedZOrder();
		}
		_releaseAfterInteraction = false;
		ClickPointerChanged(window, true);
		if (_mouse != null)
		{
			_mouse.ExternalPress = OnClickRaiseInterrupted;
		}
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
			_mouse.ExternalPress = null;
		}
		window.SyncExpandedZOrder();
	}
}
