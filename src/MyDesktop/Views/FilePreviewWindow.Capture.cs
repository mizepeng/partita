using System.Diagnostics;
using System.Windows;
using System.Windows.Interop;
using System.Windows.Media;
using MyDesktop.Core;
using MyDesktop.Native;
using MyDesktop.Services;
using static MyDesktop.Native.NativeMethods;

namespace MyDesktop.Views;

internal partial class FilePreviewWindow
{
	readonly PreviewController _controller;
	GlassSource? _proposed;
	GlassRipples _clicks;
	string? _captureError;

	void InitializeCapture()
	{
		_previewGlass.StatusChanged += CaptureStatusChanged;
		CaptureButton.Click += (_, _) =>
		{
			if (_controller.PreviewDisplay != null)
			{
				_controller.StopCapture();
			}
			else
			{
				RequestCapture();
			}
		};
		CancelCapture.Click += (_, _) => CancelConsent();
		AllowCapture.Click += (_, _) => ConfirmCapture();
	}

	void GlassClick(Point point)
	{
		if (!_closed && UsesGlass && IsVisible && SystemParameters.ClientAreaAnimation && !ConsentPanel.IsVisible && _backdrop is GlassBackdrop glass)
		{
			float scale = (float)VisualTreeHelper.GetDpi(this).DpiScaleX;
			_clicks = _clicks.Press(new((float)point.X * scale, (float)point.Y * scale), Stopwatch.GetTimestamp(), Material, Quality.Motion, scale);
			SubmitGlass(glass, GetWindowRect(new WindowInteropHelper(this).Handle));
		}
	}

	bool EligibleForCapture => !_closed && _settings.PreviewFollowsAppearance && _settings.HardwareAcceleration && !_settings.PrivacyMode
			&& !_highContrast && _backdrop is GlassBackdrop && _underlay != null && _manager?.Windows.Any(w => w.IsVisible && w.IsLockedAway) != true;

	// 点击时才列出本窗口所在的显示器，不能把壁纸、分区或其他显示器的授权当作预览授权。
	GlassSource? CurrentDisplay(out int index)
	{
		var rect = GetWindowRect(new WindowInteropHelper(this).Handle);
		var monitor = MonitorFromRect(ref rect, MONITOR_DEFAULTTONULL);
		var screens = GlassLive.Choices().Where(item => item.Monitor).ToList();
		index = screens.FindIndex(item => item.Handle == monitor) + 1;
		return index == 0 ? null : screens[index - 1];
	}

	void RequestCapture()
	{
		if (!EligibleForCapture || CurrentDisplay(out int index) is not { } screen)
		{
			CaptureError(L.GlassSourceChanged);
			return;
		}
		_proposed = screen;
		CaptureDisplay.Text = GlassStudio.SourceName(screen, index);
		Frame.IsHitTestVisible = false;
		ConsentPanel.Visibility = Visibility.Visible;
		CancelCapture.Focus();
	}

	void CancelConsent()
	{
		_proposed = null;
		if (!_closed && ConsentPanel.Visibility == Visibility.Visible)
		{
			ConsentPanel.Visibility = Visibility.Collapsed;
			Frame.IsHitTestVisible = true;
			ContentArea.Focus();
		}
	}

	void ConfirmCapture()
	{
		var source = _proposed;
		CancelConsent();
		if (source == null)
		{
			return;
		}
		if (!EligibleForCapture || !IsActive || !IsVisible || !SessionState.Query().IsActiveAndUnlocked
				|| source != CurrentDisplay(out _))
		{
			CaptureError(L.GlassSourceChanged);
			return;
		}
		_captureError = null;
		_controller.PreviewDisplay = source;
		SyncCapture();
		UpdateCaptureButton();
	}

	internal static bool IntersectsDisplay(GlassSource source, RECT rect) => source.Monitor &&
			rect.IntersectsWith(new RECT(source.Left, source.Top, source.Left + source.Width, source.Top + source.Height));

	void SyncCapture()
	{
		if (_controller.PreviewDisplay is not { } source || _backdrop is not GlassBackdrop || !IsVisible || !IsActive || WindowState == WindowState.Minimized)
		{
			return;
		}
		if (!EligibleForCapture || !IntersectsDisplay(source, GetWindowRect(new WindowInteropHelper(this).Handle)))
		{
			_controller.StopCapture();
			return;
		}
		if (_previewGlass.Source == null && _previewGlass.CaptureFailure == null)
		{
			// PositionBackdrop 已提交带有三层 HWND 的画面。渲染线程会再次验证来源、会话、排除名单和可见范围。
			_previewGlass.Select(source);
		}
	}

	internal void StopCapture()
	{
		CancelConsent();
		_previewGlass.Select(null);
		UpdateCaptureButton();
	}

	void CaptureError(string reason)
	{
		_captureError = L.PreviewCaptureFallback + " " + reason;
		_controller.StopCapture();
	}

	void CaptureStatusChanged()
	{
		if (_closed)
		{
			return;
		}
		if (_previewGlass.CaptureFailure is { } failure)
		{
			CaptureError(L.GlassProblem(failure));
			return;
		}
		UpdateCaptureButton();
	}

	void UpdateCaptureButton()
	{
		if (_closed)
		{
			return;
		}
		CaptureButton.Visibility = EligibleForCapture ? Visibility.Visible : Visibility.Collapsed;
		bool active = _controller.PreviewDisplay != null;
		CaptureLabel.Text = active ? L.GlassStop : L.GlassSourceTitle;
		CaptureGlyph.Text = active ? "\uE71A" : _captureError == null ? "\uE7F4" : "\uE7BA";
		string status = _previewGlass.Status == GlassFeedStatus.Partial ? L.PreviewPartial : L.GlassCaptureStatus(_previewGlass);
		CaptureButton.ToolTip = active ? L.StopPreviewCapture + " · " + status : _captureError ?? L.PreviewCaptureHint;
	}
}
