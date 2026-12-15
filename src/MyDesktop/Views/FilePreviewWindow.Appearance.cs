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
		var neutral = SystemTheme.IsDark() ? Color.FromRgb(30, 32, 38) : Color.FromRgb(245, 246, 249);
		var tint = follow ? Appearance.ParseColor(_zone?.Color ?? _settings.DefaultColor, neutral) : neutral;
		double opacity = follow ? Math.Clamp(_zone?.Opacity ?? _settings.DefaultOpacity, 0, 1) : 1;
		double radius = follow ? Math.Clamp(_settings.CornerRadius, 0, 32) : 8;
		bool border = !follow || (_zone?.Border ?? _settings.DefaultBorder);
		bool light = Appearance.Luminance(tint) > 0.6 && opacity >= 0.35;
		var effect = follow ? _zone?.Effect ?? _settings.DefaultEffect : BackgroundEffect.Translucent;
		bool glass = effect == BackgroundEffect.LiquidGlass;
		bool transparency = follow && !_highContrast && (glass
				? !(_manager?.GlassSuppressed ?? (_settings.GlassQuality.FollowTransparency && !TransparencyEnabled()))
				: TransparencyEnabled());
		if (glass && Material.Radius >= 0)
		{
			radius = Math.Min(32, Material.Radius);
		}
		ConfigureBackdrop(new WindowInteropHelper(this).Handle, effect, transparency, radius);
		PositionBackdrop();
		var baseColor = light ? Color.FromRgb(248, 249, 252) : Color.FromRgb(32, 34, 40);
		var surface = Mix(baseColor, tint, 0.2 + opacity * 0.52);
		// 遇到明度居中的自选颜色时，给标题和次要文字留出对比度。
		double luminance = Appearance.Luminance(surface);
		if (light && luminance < 0.78 || !light && luminance > 0.30)
		{
			surface = Mix(surface, baseColor, ((light ? 0.78 : 0.30) - luminance) / (Appearance.Luminance(baseColor) - luminance));
		}
		// 保留可见的材质层，透明度最低时仍给文件名和快捷键提示留出对比度。
		if (transparency && (_backdrop != null || effect == BackgroundEffect.Translucent))
		{
			surface.A = Byte(255 * Math.Max(UsesGlass ? 0.24 : 0.38, opacity));
		}
		Background = Brushes.Transparent;
		SetPalette(tint, surface, light, border);
		double outer = _backdrop is AcrylicBackdrop ? radius <= 0 ? 0 : radius <= 4 ? 4 : 8 : radius;
		SurfaceLayer.CornerRadius = Frame.CornerRadius = new CornerRadius(outer);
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
		LineNumbers.LineHeight = Body.LineHeight = Math.Ceiling(Body.FontSize * 1.68);
		LineNumbers.FontSize = Body.FontSize;
		Entries.FontSize = Math.Min(26, Body.FontSize);
		Header.MinHeight = Math.Ceiling(Math.Max(72, FontSize * 3.8));
		WindowChrome.GetWindowChrome(this).CaptionHeight = Header.MinHeight;
		if (_reading is { } reading && _item != null && Article.IsVisible)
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
		var ink = light ? Color.FromRgb(18, 24, 31) : Colors.White;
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
		Resources["Rim"] = border ? BrushOf(Mix(surface, ink, 0.38)) : Brushes.Transparent;
		Resources["Stroke"] = BrushOf(Mix(stage, body, light ? 0.16 : 0.19));
		Resources["Group"] = BrushOf(Mix(surface, ink, light ? 0.06 : 0.09));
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

	// 预览有独立的合成目标，渲染分区使用的同一套液态玻璃着色器。
	// 下层实时背景交给系统合成。上层只绘制透明高光、边缘和指针，绝不采样静态壁纸或捕获其他应用。
	AcrylicBackdrop? _underlay;
	readonly GlassRenderer _previewGlass = new();
	NativeBackdrop? _backdrop;
	bool _glassFailed;
	bool _placing;
	Point? _pointer;
	double _radius;
	public bool UsesGlass => _backdrop is GlassBackdrop;
	internal NativeBackdrop? Underlay => _underlay;
	bool _frosted;
	internal NativeBackdrop? Backdrop => _backdrop;
	internal long GlassPresents => _previewGlass.Presents;

	GlassStyle Material => _zone != null ? _manager?.GlassFor(_zone) ?? _zone.GlassMaterial ?? _settings.GlassMaterial : _settings.GlassMaterial;

	void ConfigureBackdrop(nint hwnd, BackgroundEffect effect, bool enabled, double radius)
	{
		bool glass = effect == BackgroundEffect.LiquidGlass;
		if (!glass)
		{
			_glassFailed = false;
		}
		bool useGlass = glass && enabled && !_glassFailed && _settings.HardwareAcceleration;
		_frosted = effect == BackgroundEffect.Blur;
		bool acrylic = enabled && (effect == BackgroundEffect.Acrylic || _frosted || glass && !useGlass);
		_radius = radius;
		if (_backdrop is GlassBackdrop && !useGlass || _backdrop is AcrylicBackdrop && !acrylic)
		{
			ReleaseBackdrop();
		}
		if (hwnd != 0)
		{
			try
			{
				if (useGlass)
				{
					_backdrop ??= new GlassBackdrop(_previewGlass, GlassFailed, hwnd);
					_underlay ??= new AcrylicBackdrop(_backdrop.Handle);
					_underlay.SetCorner(radius <= 0 ? DWMWCP_DONOTROUND : radius <= 4 ? DWMWCP_ROUNDSMALL : DWMWCP_ROUND);
				}
				else if (acrylic)
				{
					_backdrop ??= new AcrylicBackdrop(hwnd);
					((AcrylicBackdrop)_backdrop).SetCorner(radius <= 0 ? DWMWCP_DONOTROUND : radius <= 4 ? DWMWCP_ROUNDSMALL : DWMWCP_ROUND);
				}
			}
			catch (Exception ex)
			{
				Log.Warn("无法创建文件预览背景，改用纯色", ex);
				ReleaseBackdrop();
				_glassFailed = glass;
			}
		}
	}

	void GlassFailed()
	{
		if (!_closed)
		{
			_glassFailed = true;
			ApplyAppearance();
		}
	}

	void PositionBackdrop()
	{
		if (_closed || _placing || _backdrop == null)
		{
			return;
		}
		if (!IsVisible || WindowState == WindowState.Minimized)
		{
			_underlay?.Hide();
			_backdrop.Hide();
			return;
		}
		var hwnd = new WindowInteropHelper(this).Handle;
		if (hwnd == 0)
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
			if (_backdrop is GlassBackdrop glass)
			{
				SubmitGlass(glass, rect);
			}
			_backdrop.Show(rect, _frosted ? Byte(Math.Clamp(_settings.BlurRadius / 10.0, 0.2, 1) * 255) : (byte)255);
			_underlay?.Show(rect, Byte(120 + Material.Softness * 8));
		}
		finally
		{
			_placing = false;
		}
	}

	void UpdateGlassPointer(Point? pointer)
	{
		if (!_closed && _backdrop is GlassBackdrop glass && IsVisible && _pointer != pointer)
		{
			_pointer = pointer;
			SubmitGlass(glass, GetWindowRect(new WindowInteropHelper(this).Handle));
		}
	}

	void SubmitGlass(GlassBackdrop glass, RECT rect)
	{
		var style = Material;
		float scale = (float)VisualTreeHelper.GetDpi(this).DpiScaleX;
		var point = _pointer ?? new Point(ActualWidth / 2, ActualHeight / 2);
		glass.Submit(new GlassFrame(rect.Left, rect.Top, rect.Width, rect.Height, (float)_radius * scale, scale,
				style.Refraction * 0.01f, style.Softness, style.Dispersion * 0.01f, style.Shine * 0.01f,
				(float)point.X * scale, (float)point.Y * scale, _pointer.HasValue ? 1 : 0, [])
		{
			Style = style, Quality = _manager?.PreviewQuality ?? _settings.GlassQuality,
		});
	}

	void ReleaseBackdrop()
	{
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
