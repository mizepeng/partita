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
	GlassSource[]? _appliedSources;

	void GlassClick(Point point)
	{
		if (!_closed && UsesGlass && IsVisible && SystemParameters.ClientAreaAnimation && _backdrop is GlassBackdrop glass)
		{
			float scale = (float)VisualTreeHelper.GetDpi(this).DpiScaleX;
			_clicks = _clicks.Press(new((float)point.X * scale, (float)point.Y * scale), Stopwatch.GetTimestamp(), Material, Quality.Motion, scale);
			SubmitGlass(glass, GetWindowRect(new WindowInteropHelper(this).Handle));
		}
	}

	// 只使用外观中已允许无边框采集的显示器。壁纸窗口、未授权和跨出范围均只显示系统背景。
	internal static bool CanUseDisplay(GlassSource? source, RECT? rect = null) =>
			source is { Monitor: true, Borderless: true } && (rect == null || rect.Value.IntersectsWith(source.Bounds));

	internal void SyncCapture()
	{
		if (_closed)
		{
			return;
		}
		if (_manager == null || !IsVisible || !IsActive || WindowState == WindowState.Minimized || _backdrop is not GlassBackdrop
				|| _underlay == null || _settings.PrivacyMode || _highContrast || !_settings.HardwareAcceleration
				|| _manager.GlassSuppressed || _manager.Windows.Any(w => w.IsVisible && w.IsLockedAway))
		{
			StopCapture();
			return;
		}
		_manager.GlassCapture.RequestPreview();
		var sources = _manager.Glass.Sources;
		if (sources.Length == 0 || _manager.Glass.Pending)
		{
			StopCapture();
			return;
		}
		if (!ReferenceEquals(_appliedSources, sources))
		{
			// 预览只排除自身三层窗口。复用已允许的范围和各屏 HDR，独立核实无边框能力。
			_appliedSources = sources;
			_previewGlass.SelectDisplays(sources.Where(s => CanUseDisplay(s))
					.Select(s => s with { RequireBorderless = true }).ToArray());
		}
	}

	internal void StopCapture()
	{
		_appliedSources = null;
		_previewGlass.Stop();
	}
}
