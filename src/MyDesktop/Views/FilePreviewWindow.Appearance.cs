using System.Windows;
using System.Windows.Controls;
using System.Windows.Interop;
using System.Windows.Media;
using System.Windows.Shell;
using Microsoft.Win32;
using MyDesktop.Core;
using MyDesktop.Models;
using MyDesktop.Native;
using MyDesktop.Services;
using static MyDesktop.Native.NativeMethods;

namespace MyDesktop.Views;

internal partial class FilePreviewWindow
{
	readonly AppSettings _settings;
	readonly FenceSettings? _zone;
	readonly FenceManager? _manager;
	bool _highContrast;
	bool _light;
	bool _compact;
	double _paperRadius;

	static byte Byte(double value) => (byte)Math.Clamp(Math.Round(value), 0, 255);

	static Color Mix(Color a, Color b, double t) => Color.FromRgb(Byte(a.R + (b.R - a.R) * t), Byte(a.G + (b.G - a.G) * t), Byte(a.B + (b.B - a.B) * t));

	static SolidColorBrush BrushOf(Color color)
	{
		var brush = new SolidColorBrush(color);
		brush.Freeze();
		return brush;
	}

	// 背景跟随来源分区，内容区叠加阅读底色，不让文字和图像本身变透明。
	public void ApplyAppearance()
	{
		if (_closed)
		{
			return;
		}
		_highContrast = SystemParameters.HighContrast;
		bool follow = _settings.PreviewFollowsAppearance;
		var selected = _settings.PreviewEffect(_zone);
		var effect = selected ?? BackgroundEffect.Translucent;
		var neutral = SystemTheme.IsDark() ? Color.FromRgb(30, 32, 38) : Color.FromRgb(245, 246, 249);
		var tint = follow ? Appearance.ParseColor(_zone?.Color ?? _settings.DefaultColor, Color.FromRgb(30, 30, 30)) : neutral;
		double opacity = follow ? Math.Clamp(_zone?.Opacity ?? _settings.DefaultOpacity, 0, 1) : !selected.HasValue ? 1 : effect switch
		{
			BackgroundEffect.Translucent => 0.72,
			BackgroundEffect.Blur or BackgroundEffect.Acrylic => 0.42,
			BackgroundEffect.LiquidGlass => 0.25,
		};
		bool border = !follow || (_zone?.Border ?? _settings.DefaultBorder);
		bool glass = effect == BackgroundEffect.LiquidGlass;
		bool suppressed = glass && (_manager?.GlassSuppressed ?? (_settings.GlassQuality.FollowTransparency && !TransparencyEnabled()));
		if (suppressed)
		{
			tint = SystemColors.WindowColor;
			opacity = 1;
		}
		bool light = Appearance.Luminance(tint) > 0.6 && (!follow || opacity >= 0.35);
		_light = light;
		ConfigureBackdrop(new WindowInteropHelper(this).Handle, effect, selected.HasValue && !_highContrast && !suppressed, follow ? _settings.CornerRadius : 8);
		var surface = Appearance.Surface(tint, opacity);
		Background = Brushes.Transparent;
		SetPalette(tint, surface, light, border);
		double radius = _radius;
		Frame.CornerRadius = new CornerRadius(radius);
		TitleShade.CornerRadius = new CornerRadius(radius, radius, 0, 0);
		TitleShade.Background = selected.HasValue && !_highContrast ? BrushOf(Appearance.TitleShade(light, opacity, UsesGlass)) : Brushes.Transparent;
		_paperRadius = Math.Min(radius, 16);
		Resources["GroupRadius"] = new CornerRadius(_paperRadius);
		Resources["ButtonRadius"] = new CornerRadius(Math.Min(7, _paperRadius));
		StaffDecoration.SetTitle(Staff, follow && _settings.StaffInTitleBar && !_highContrast);
		bool desktop = _zone == null;
		var (_, size) = TextFont.Apply(this, !follow ? null : desktop ? _settings.DesktopFontFamily : _settings.FenceFontFamily,
				!follow ? 13 : desktop ? _settings.DesktopFontSize : _settings.FenceFontSize);
		FontSize = Math.Clamp(size + 1, 13, 21);
		FileTitle.FontSize = Message.FontSize = FontSize + 3;
		Status.FontSize = KeyTip.FontSize = Time.FontSize = FontSize - 1;
		Body.FontSize = Math.Clamp(size + 2, 14, 38);
		LineNumbers.LineHeight = _lineHeight = Math.Ceiling(Body.FontSize * 1.68);
		LineNumbers.FontSize = Body.FontSize;
		Entries.FontSize = Math.Min(26, Body.FontSize);
		Header.MinHeight = Math.Ceiling(Math.Max(72, FontSize * 3.8));
		WindowChrome.GetWindowChrome(this).CaptionHeight = Header.MinHeight;
		PositionBackdrop();
		UpdateNoticeLayout();
		// 正文的字号、行高和代码页宽在生成时算好，外观变了要重新生成。
		if (_reading is { } reading && _item != null && Reader.Visibility == Visibility.Visible)
		{
			double position = Reader.VerticalOffset;
			ShowReading(_item, reading);
			Reader.ScrollToVerticalOffset(position);
		}
		UpdateLayoutMode();
		UpdateClip();
		UpdateZoomButtons();
	}

	void SetPalette(Color tint, Color surface, bool light, bool border)
	{
		if (_highContrast)
		{
			Background = SystemColors.WindowBrush;
			Resources["ToolFill"] = SystemColors.WindowBrush;
			Resources["PageDesk"] = Resources["Surface"] = Resources["Stage"] = Resources["SideFill"] = Resources["Group"] = Resources["BadgeFill"] = SystemColors.WindowBrush;
			Resources["Ink"] = Resources["BodyInk"] = Resources["Quiet"] = Resources["Stroke"] = Resources["Rim"] = SystemColors.WindowTextBrush;
			Resources["CommentInk"] = Resources["StringInk"] = Resources["KeywordInk"] = Resources["NumberInk"] = Resources["Quiet"];
			Resources["Accent"] = SystemColors.HighlightBrush;
			Resources["OnAccent"] = SystemColors.HighlightTextBrush;
			Resources["Selection"] = Resources["Hover"] = SystemColors.ControlBrush;
			return;
		}
		var body = light ? Color.FromRgb(29, 35, 44) : Color.FromRgb(241, 244, 248);
		var stage = Mix(light ? Colors.White : Color.FromRgb(20, 22, 27), tint, light ? 0.045 : 0.07);
		var ink = light ? Color.FromRgb(31, 31, 31) : Colors.White;
		bool neutral = Math.Max(tint.R, Math.Max(tint.B, tint.G)) - Math.Min(tint.R, Math.Min(tint.B, tint.G)) < 28;
		var accent = neutral ? Color.FromRgb(62, 142, 193) : tint;
		accent = light ? Mix(accent, Color.FromRgb(0, 43, 81), 0.65) : Mix(accent, Color.FromRgb(200, 237, 255), 0.7);
		Resources["Surface"] = BrushOf(surface);
		if (_backdrop != null)
		{
			stage.A = light ? (byte)177 : (byte)145;
		}
		Resources["Stage"] = BrushOf(stage);
		Resources["PageDesk"] = BrushOf(Mix(stage, body, light ? 0.095 : 0.02));
		Resources["SideFill"] = BrushOf(Mix(stage, body, 0.045));
		Resources["Ink"] = BrushOf(ink);
		Resources["BodyInk"] = BrushOf(body);
		Resources["CommentInk"] = BrushOf(Mix(body, stage, 0.32));
		Resources["KeywordInk"] = BrushOf(light ? Color.FromRgb(117, 49, 166) : Color.FromRgb(206, 165, 249));
		Resources["StringInk"] = BrushOf(light ? Color.FromRgb(14, 107, 83) : Color.FromRgb(142, 218, 182));
		Resources["NumberInk"] = BrushOf(light ? Color.FromRgb(162, 69, 24) : Color.FromRgb(248, 186, 114));
		Resources["Quiet"] = BrushOf(Mix(ink, surface, 0.19));
		Resources["Rim"] = BrushOf(border ? Appearance.Rim(light) : surface);
		Resources["Stroke"] = BrushOf(Mix(stage, body, light ? 0.16 : 0.19));
		Resources["Group"] = BrushOf(Mix(surface, ink, light ? 0.06 : 0.09));
		// 工具条、侧栏和标题下方保留材质，正文、表格及 PDF 的阅读底色单独绘制。
		var tool = Mix(stage, tint, 0.22);
		if (_settings.PreviewEffect(_zone).HasValue)
		{
			tool.A = light ? (byte)154 : (byte)125;
		}
		Resources["ToolFill"] = BrushOf(tool);
		Resources["BadgeFill"] = BrushOf(Mix(surface, accent, light ? 0.1 : 0.18));
		Resources["Hover"] = BrushOf(Mix(surface, ink, light ? 0.13 : 0.16));
		Resources["Selection"] = BrushOf(Mix(stage, accent, light ? 0.2 : 0.25));
		Resources["Accent"] = BrushOf(accent);
		Resources["OnAccent"] = light ? Brushes.White : BrushOf(Color.FromRgb(13, 33, 48));
	}

	static bool TransparencyEnabled()
	{
		try
		{
			using var key = Registry.CurrentUser.OpenSubKey(@"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize");
			return key?.GetValue("EnableTransparency") is not 0;
		}
		catch (Exception)
		{
			return false;
		}
	}

	// 显示器来源由外观统一授权，分区和预览按各自的窗口层级独立裁剪。
	AcrylicBackdrop? _underlay;
	readonly GlassRenderer _previewGlass;
	NativeBackdrop? _backdrop;
	long _retryGlassAt;
	int _glassRetries;
	bool _placing;
	Point? _pointer;
	double _radius;
	public bool UsesGlass => !_frosted && _backdrop is GlassBackdrop;
	internal NativeBackdrop? Underlay => _underlay;
	bool _frosted;
	internal NativeBackdrop? Backdrop => _backdrop;
	internal long GlassPresents => _previewGlass.Presents;

	GlassStyle Material => !_settings.PreviewFollowsAppearance ? GlassStyle.Standard
			: _zone != null ? _manager?.GlassFor(_zone) ?? _zone.GlassMaterial ?? _settings.GlassMaterial
			: _manager is { PreviewZone: null, PreviewStyle: { } preview } ? preview : _settings.GlassMaterial;
	GlassQuality Quality => _manager?.PreviewQuality ?? _settings.GlassQuality;

	void ConfigureBackdrop(nint hwnd, BackgroundEffect effect, bool enabled, double radius)
	{
		bool glass = effect == BackgroundEffect.LiquidGlass;
		bool frosted = effect == BackgroundEffect.Blur;
		bool requested = enabled && (glass || frosted) && _settings.HardwareAcceleration && !_settings.PrivacyMode;
		if (!requested || _frosted != frosted)
		{
			_retryGlassAt = 0;
			_glassRetries = 0;
		}
		bool sampled = requested && _retryGlassAt == 0;
		bool acrylic = enabled && (effect == BackgroundEffect.Acrylic || (glass || frosted) && !sampled);
		if (_backdrop is GlassBackdrop && !sampled || _backdrop is AcrylicBackdrop && !acrylic)
		{
			ReleaseBackdrop();
		}
		if (_frosted != frosted)
		{
			_clicks = default;
		}
		_frosted = frosted;
		_radius = Appearance.Radius(radius, acrylic, glass && sampled ? Material.Radius : -1);
		if (hwnd == 0)
		{
			return;
		}
		try
		{
			int corner = _radius <= 0 ? DWMWCP_DONOTROUND : _radius <= 4 ? DWMWCP_ROUNDSMALL : DWMWCP_ROUND;
			if (sampled)
			{
				_backdrop ??= new GlassBackdrop(_previewGlass, GlassFailed, hwnd);
				_underlay ??= new AcrylicBackdrop(_backdrop.Handle);
				_underlay.SetCorner(corner);
			}
			else if (acrylic)
			{
				_backdrop ??= new AcrylicBackdrop(hwnd);
				((AcrylicBackdrop)_backdrop).SetCorner(corner);
			}
		}
		catch (Exception ex)
		{
			Log.Warn("无法创建文件预览背景，回退到半透明", ex);
			ReleaseBackdrop();
			if (sampled)
			{
				ScheduleGlassRetry();
				ConfigureBackdrop(hwnd, effect, enabled, radius);
			}
		}
	}

	// 和分区一样，短暂设备故障后最多重试两次。复用现有窗口计时器，不在关闭后持有窗口。
	void ScheduleGlassRetry()
	{
		_retryGlassAt = _glassRetries < 2 ? Environment.TickCount64 + 2000 * ++_glassRetries : long.MaxValue;
	}

	void RetryGlassIfReady()
	{
		if (_retryGlassAt > 0 && Environment.TickCount64 >= _retryGlassAt && !_closed && IsVisible && IsActive && WindowState != WindowState.Minimized)
		{
			_retryGlassAt = 0;
			ApplyAppearance();
		}
	}

	void GlassFailed()
	{
		if (!_closed)
		{
			ScheduleGlassRetry();
			ApplyAppearance();
		}
	}

	nint _previewFloor;

	void ClearPreviewFloor()
	{
		if (DesktopHost.PreviewFloor == _previewFloor)
		{
			DesktopHost.PreviewFloor = 0;
		}
		_previewFloor = 0;
	}

	void PositionBackdrop()
	{
		if (_closed || _placing)
		{
			return;
		}
		if (!IsVisible || WindowState == WindowState.Minimized)
		{
			ClearPreviewFloor();
			StopCapture();
			_underlay?.Hide();
			_backdrop?.Hide();
			return;
		}
		var hwnd = new WindowInteropHelper(this).Handle;
		if (hwnd == 0)
		{
			return;
		}
		DesktopHost.PreviewFloor = _previewFloor = _underlay?.Handle ?? _backdrop?.Handle ?? hwnd;
		if (_backdrop == null)
		{
			return;
		}
		_placing = true;
		try
		{
			var rect = GetWindowRect(hwnd);
			if (rect.Width <= 0 || rect.Height <= 0)
			{
				return;
			}
			_backdrop.Show(rect, 255);
			_underlay?.Show(rect, 255);
			if (_backdrop is GlassBackdrop glass)
			{
				SubmitGlass(glass, rect);
				SyncCapture();
			}
		}
		finally
		{
			_placing = false;
		}
	}

	void UpdateGlassPointer(Point? pointer)
	{
		if (!_closed && !_frosted && _backdrop is GlassBackdrop glass && IsVisible && _pointer != pointer)
		{
			_pointer = pointer;
			SubmitGlass(glass, GetWindowRect(new WindowInteropHelper(this).Handle));
		}
	}

	void SubmitGlass(GlassBackdrop glass, RECT rect)
	{
		if (_underlay == null)
		{
			return;
		}
		float scale = (float)VisualTreeHelper.GetDpi(this).DpiScaleX;
		var point = _pointer ?? new Point(ActualWidth / 2, ActualHeight / 2);
		double blurRadius = _settings.PreviewFollowsAppearance ? _settings.BlurRadius : 6;
		var frame = PreviewFrame(rect, scale, (float)_radius, Material, Quality, _frosted ? blurRadius : null,
				point, _pointer.HasValue, _clicks, new WindowInteropHelper(this).Handle, glass.Handle, _underlay.Handle);
		glass.Submit(frame with
		{
			Moving = _moving,
			Motion = new GlassMotionFrame
			{
				Title = new(0, 0, rect.Width, (float)Header.MinHeight * scale),
				State = new(0, 0, 0, Material.Readability * 0.01f),
				Glow = new(0, 0, 0, _light ? -1 : 1),
			},
		});
	}

	internal static GlassFrame PreviewFrame(RECT rect, float scale, float radius, GlassStyle style, GlassQuality quality, double? blur,
			Point pointer, bool hover, GlassRipples clicks, nint window, nint layer, nint underlay)
	{
		return new GlassFrame(rect.Left, rect.Top, rect.Width, rect.Height, radius * scale, scale,
				style.Refraction * 0.01f, style.Softness, style.Dispersion * 0.01f, style.Shine * 0.01f,
				(float)pointer.X * scale, (float)pointer.Y * scale, hover ? 1 : 0, [])
		{
			Style = style, Quality = quality, Fence = window, Backdrop = layer, PreviewBase = underlay,
			FrostScale = blur.HasValue ? (float)WallpaperBlur.ScaleFor(Math.Clamp(blur.Value, 1, 12)) : 0,
			Transition = new GlassTransition { Clicks = clicks },
		};
	}
	void ReleaseBackdrop()
	{
		ClearPreviewFloor();
		StopCapture();
		_clicks = default;
		_underlay?.Dispose();
		_underlay = null;
		_backdrop?.Dispose();
		_backdrop = null;
	}

	void UpdateClip()
	{
		var size = ContentArea.RenderSize;
		if (size.Width > 0 && size.Height > 0)
		{
			double r = Math.Max(0, _paperRadius - 1);
			ContentArea.Clip = new RectangleGeometry(new Rect(size), r, r);
		}
	}

	void UpdateLayoutMode()
	{
		UpdateSidebar();
		double width = ActualWidth > 0 ? ActualWidth : Width;
		double needed = Pages.Visibility == Visibility.Visible ? 654 : Playback.Visibility == Visibility.Visible ? 640 : 500;
		needed *= Math.Max(1, FontSize / 14);
		_compact = width < needed && Tools.Visibility == Visibility.Visible;
		Volume.Width = width < 450 ? 54 : 76;
		KeyTip.Visibility = width > needed + 175 || Tools.Visibility != Visibility.Visible && width >= 480 ? Visibility.Visible : Visibility.Collapsed;
		OpenLabel.Visibility = width < 490 ? Visibility.Collapsed : Visibility.Visible;
		Grid.SetRow(Tools, _compact ? 1 : 0);
		Grid.SetColumn(Tools, _compact ? 0 : 1);
		Grid.SetColumnSpan(Tools, _compact ? 3 : 1);
		Tools.Margin = _compact ? new Thickness(0, 5, 0, 0) : new Thickness(8, 0, 8, 0);
	}
}
