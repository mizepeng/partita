using System.Windows;
using System.Windows.Media;
using System.Windows.Threading;
using MyDesktop.Native;
using static MyDesktop.Native.NativeMethods;

namespace MyDesktop.Views;

internal sealed partial class SettingsAppearance
{
	bool _alignmentPending;

	// 激活 owner 时，Windows 会把它和所属的对话框一起前移。原生背板没有 owner，
	// 对话框本身也可能收不到位置通知。等这次重排结束再校正整组，只移动错开的背板。
	void AlignAfterActivation(Window window)
	{
		if (_alignmentPending || _manager.ShuttingDown)
		{
			return;
		}
		_alignmentPending = true;
		window.Dispatcher.InvokeAsync(() =>
		{
			try
			{
				foreach (var surface in _windows.ToArray())
				{
					surface.AlignBackdrop();
					surface.DropDown?.AlignBackdrop();
				}
			}
			finally
			{
				_alignmentPending = false;
			}
		}, DispatcherPriority.Render);
	}

	sealed partial class Surface
	{
		public void AlignBackdrop()
		{
			if (_backdrop != null && Visible && (GetWindow(_backdrop.Handle, GW_HWNDPREV) != _hwnd
					|| _underlay != null && GetWindow(_underlay.Handle, GW_HWNDPREV) != _backdrop.Handle))
			{
				Position();
			}
		}

		GlassForeground? _painter;
		GlassOverlay? _foreground;
		DispatcherTimer? _foregroundTimer;

		void ClearForeground()
		{
			_foregroundTimer?.Stop();
			_painter = null;
			_foreground = null;
		}

		// 交集由渲染线程根据实际 Z 序公布。只有重叠期间才需要定时检查滚动、滑块和其它控件变化。
		void RefreshForeground()
		{
			var previous = _foreground;
			if (_owner._appliedSources == null || !CanCapture || _backdrop is not GlassBackdrop { Layers: { } layers }
					|| layers.Fence != _hwnd || !_owner._glass.Sources.Contains(layers.Source, ReferenceEqualityComparer.Instance)
					|| _owner._manager.Settings.PrivacyMode || _owner._manager.ShuttingDown)
			{
				ClearForeground();
			}
			else
			{
				_foreground = (_painter ??= new GlassForeground(FindGlassContent)).Paint(layers);
				if (_foregroundTimer == null)
				{
					_foregroundTimer = new DispatcherTimer(DispatcherPriority.Background) { Interval = TimeSpan.FromMilliseconds(170) };
					_foregroundTimer.Tick += (_, _) => RefreshForeground();
				}
				_foregroundTimer.Start();
			}
			if (!ReferenceEquals(previous, _foreground))
			{
				SubmitGlass();
			}
		}

		GlassContent? FindGlassContent(nint hwnd)
		{
			foreach (var parent in _owner._windows)
			{
				var lower = parent._hwnd == hwnd ? parent : parent.DropDown;
				if (lower == null || lower._hwnd != hwnd || lower == this || !lower.CanCapture)
				{
					continue;
				}
				var bounds = GetWindowRect(hwnd);
				// 只访问同组已注册的本地 WPF 前景。密码表单不构建 VisualBrush，也不生成前景像素。
				if (lower.Window is PasswordDialog)
				{
					return new GlassContent(null, bounds, bounds, 1, 0);
				}
				var root = lower.InputRoot;
				var visual = lower._panel == null ? VisualTreeHelper.GetChild(root, 0) as Visual : PresentationSource.FromVisual(root)?.RootVisual;
				if (visual == null)
				{
					return null;
				}
				return new GlassContent(visual, bounds, bounds, VisualTreeHelper.GetDpi(root).DpiScaleX, root.Opacity);
			}
			return null;
		}
	}
}
