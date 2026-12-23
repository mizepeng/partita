using System.Windows.Threading;
using MyDesktop.Core;
using MyDesktop.Native;
using MyDesktop.Views;
using static MyDesktop.Native.NativeMethods;

namespace MyDesktop.Services;

/// <summary>
/// 速览中分区和搜索框谁在上面：鼠标移进分区时分区在上，移开、移到搜索框上或接着打字时搜索框在上。键盘焦点一直在搜索框里。
/// </summary>
internal sealed partial class FenceManager
{
	const int PeekPointerTolerance = 4;

	// 盖在搜索框上面的那个分区
	FenceWindow? _peekRaised;
	// 搜索框弹出或打字时鼠标停的位置。鼠标没有真的移动就不让分区盖住搜索框：
	// 弹出时鼠标往往就在某个分区上，层级一变系统会补发一次移动消息
	POINT _peekPointer;
	// 从一个分区移到相邻分区要经过中间的缝，稍等一下再让搜索框回到上面，免得闪
	readonly DispatcherTimer _peekLeaveTimer = new() { Interval = TimeSpan.FromMilliseconds(150) };

	public void PeekPointerMoved(FenceWindow window)
	{
		if (!_peeking || _searchWindow is not { IsVisible: true })
		{
			return;
		}
		if (_peekRaised == window)
		{
			_peekLeaveTimer.Stop();
			return;
		}
		var pointer = NativeMethods.GetCursorPos();
		if (DesktopHost.IsAdjustingZOrder
				|| (Math.Abs(pointer.X - _peekPointer.X) < PeekPointerTolerance && Math.Abs(pointer.Y - _peekPointer.Y) < PeekPointerTolerance))
		{
			return;
		}
		_peekLeaveTimer.Stop();
		_peekRaised = window;
		DesktopHost.RaiseLifted(window.Handle, window.BackdropHandle, _windows.Select(w => w.Handle));
	}

	public void PeekPointerLeft(FenceWindow window)
	{
		if (_peekRaised == window)
		{
			_peekLeaveTimer.Stop();
			_peekLeaveTimer.Start();
		}
	}

	void CheckPeekLeave(object? sender, EventArgs e)
	{
		// 鼠标还在分区弹出的提示之类的附属窗口上，不算移开
		if (_peekRaised is { } window && IsClickRaiseSurface(window, GetAncestor(WindowFromPoint(NativeMethods.GetCursorPos()), GA_ROOT)))
		{
			return;
		}
		RaisePeekSearch();
	}

	/// <summary>
	/// 搜索框回到分区上面。
	/// </summary>
	public void RaisePeekSearch()
	{
		_peekLeaveTimer.Stop();
		if (!_peeking)
		{
			return;
		}
		_peekPointer = NativeMethods.GetCursorPos();
		if (_peekRaised == null)
		{
			return;
		}
		_peekRaised = null;
		DesktopHost.SettleLifted(_windows.Select(w => w.Handle));
		if (_searchWindow is { IsVisible: true } search)
		{
			search.BringToTop();
		}
	}
}
