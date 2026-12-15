using System.Diagnostics;
using System.Windows;
using System.Windows.Interop;
using System.Windows.Media;
using MyDesktop.Native;
using static MyDesktop.Native.NativeMethods;

namespace MyDesktop.Views;

internal partial class FilePreviewWindow
{
	GlassRipples _clicks;
	GlassSource? _appliedSource;

	void GlassClick(Point point)
	{
		if (!_closed && UsesGlass && IsVisible && SystemParameters.ClientAreaAnimation && _backdrop is GlassBackdrop glass)
		{
			float scale = (float)VisualTreeHelper.GetDpi(this).DpiScaleX;
			_clicks = _clicks.Press(new((float)point.X * scale, (float)point.Y * scale), Stopwatch.GetTimestamp(), Material, Quality.Motion, scale);
			SubmitGlass(glass, GetWindowRect(new WindowInteropHelper(this).Handle));
		}
	}

	// 只使用外观中已允许无边框采集的同一显示器。壁纸窗口、未授权和跨出范围均只显示系统背景。
	internal static bool CanUseDisplay(GlassSource? source, RECT rect) =>
			source is { Monitor: true, Borderless: true } &&
			rect.IntersectsWith(new RECT(source.Left, source.Top, source.Left + source.Width, source.Top + source.Height));

	internal void SyncCapture()
	{
		if (_closed)
		{
			return;
		}
		if (_manager == null || _manager.Glass.Pending || _manager.Glass.Source is not { } source || !IsVisible || !IsActive
				|| WindowState == WindowState.Minimized || _backdrop is not GlassBackdrop
				|| _underlay == null || _settings.PrivacyMode || _highContrast || !_settings.HardwareAcceleration
				|| _manager.GlassSuppressed || _manager.Windows.Any(w => w.IsVisible && w.IsLockedAway)
				|| !CanUseDisplay(source, GetWindowRect(new WindowInteropHelper(this).Handle)))
		{
			StopCapture();
			return;
		}
		if (!ReferenceEquals(_appliedSource, source))
		{
			// 预览只排除自己的三层窗口，需要独立的采集会话。复用 HDR 和无边框许可，每个会话另行核实边框已关闭。
			_appliedSource = source;
			_previewGlass.Select(source with { RequireBorderless = true });
		}
	}

	internal void StopCapture()
	{
		_appliedSource = null;
		_previewGlass.Stop();
	}
}
