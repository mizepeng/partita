using System.Runtime.InteropServices;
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
	ImageBrush? _wallpaper;
	bool _legacyAccent;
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

	// 标题和操作区跟随分区的有效配色。阅读区始终有不透明底色，图片、视频、文字不跟随背景变淡。
	public void ApplyAppearance()
	{
		if (_closed)
		{
			return;
		}
		_highContrast = SystemParameters.HighContrast;
		var tint = Appearance.ParseColor(_zone?.Color ?? _settings.DefaultColor, SystemTheme.IsDark() ? Colors.Black : Colors.White);
		double opacity = Math.Clamp(_zone?.Opacity ?? _settings.DefaultOpacity, 0, 1);
		double radius = Math.Clamp(_settings.CornerRadius, 0, 32);
		bool border = _zone?.Border ?? _settings.DefaultBorder;
		bool light = Appearance.Luminance(tint) > 0.6 && opacity >= 0.35;
		var effect = _zone?.Background ?? _settings.DefaultBackground;
		bool transparency = !_highContrast && TransparencyEnabled();
		MaterialLight.Background = null;
#if PARTITA_LIQUID_GLASS
		effect = _zone?.Effect ?? _settings.DefaultEffect;
		if (effect == BackgroundEffect.LiquidGlass)
		{
			// 只取材质的颜色、轮廓和高光。预览窗口不注册为分区背景，也不申请或扩大实时取景。
			var glass = _zone?.GlassMaterial ?? _settings.GlassMaterial;
			if (glass.Radius >= 0)
			{
				radius = Math.Min(32, glass.Radius);
			}
			bool available = _settings.HardwareAcceleration && _manager?.GlassSuppressed != true && transparency;
			if (available)
			{
				var hue = Hue(glass.TintHue);
				tint = Mix(tint, hue, glass.Tint / 150.0);
				var glint = Mix(Colors.White, Hue(glass.LightHue), glass.LightColor / 100.0);
				var start = Color.FromArgb(Byte(glass.Shine * 0.36), glint.R, glint.G, glint.B);
				var finish = Color.FromArgb(Byte(glass.Fill * 0.35), hue.R, hue.G, hue.B);
				var wash = new LinearGradientBrush(start, finish, glass.Angle);
				wash.GradientStops.Add(new GradientStop(Color.FromArgb(0, tint.R, tint.G, tint.B), 0.48));
				wash.Freeze();
				MaterialLight.Background = wash;
			}
			effect = available ? BackgroundEffect.Acrylic : BackgroundEffect.Blur;
		}
#endif
		bool blur = transparency && effect == BackgroundEffect.Blur;
		var image = blur ? _manager?.Wallpaper.Image : null;
		_wallpaper = image == null ? null : new ImageBrush(image) { ViewboxUnits = BrushMappingMode.Absolute, Stretch = Stretch.Fill };
		WallpaperLayer.Background = _wallpaper;
		UpdateWallpaperPosition();
		var handle = new WindowInteropHelper(this).Handle;
		bool native = handle != IntPtr.Zero && ApplyBackdrop(handle, light, radius, transparency && image == null, effect);
		bool blended = native || _wallpaper != null;
		var baseColor = light ? Color.FromRgb(248, 249, 252) : Color.FromRgb(32, 34, 40);
		var surface = Mix(baseColor, tint, 0.2 + opacity * 0.52);
		// 遇到明度居中的自选颜色时，给标题和次要文字留出对比度。
		double luminance = Appearance.Luminance(surface);
		if (light && luminance < 0.78 || !light && luminance > 0.30)
		{
			surface = Mix(surface, baseColor, ((light ? 0.78 : 0.30) - luminance) / (Appearance.Luminance(baseColor) - luminance));
		}
		// 无法预知真实背景的明暗，保留足够遮罩，避免在亮壁纸上读不清白字。
		if (blended)
		{
			surface.A = Byte(255 * (0.79 + 0.21 * opacity));
		}
		Background = blended ? Brushes.Transparent : BrushOf(surface);
		SetPalette(tint, surface, light, border);
		// 原生窗口外角只有三档，内部圆角保留格律的设置。
		var outer = new CornerRadius(radius <= 0 ? 0 : radius <= 4 ? 4 : 8);
		WallpaperLayer.CornerRadius = SurfaceLayer.CornerRadius = MaterialLight.CornerRadius = Frame.CornerRadius = outer;
		_paperRadius = Math.Min(radius, 16);
		Resources["GroupRadius"] = new CornerRadius(_paperRadius);
		Resources["ButtonRadius"] = new CornerRadius(Math.Min(7, _paperRadius));
		StaffDecoration.SetTitle(Staff, _settings.StaffInTitleBar && !_highContrast);
		bool desktop = _zone == null;
		var (_, size) = TextFont.Apply(this, desktop ? _settings.DesktopFontFamily : _settings.FenceFontFamily,
				desktop ? _settings.DesktopFontSize : _settings.FenceFontSize);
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

#if PARTITA_LIQUID_GLASS
	static Color Hue(double degrees)
	{
		byte Channel(int phase) => Byte(255 * Math.Clamp(Math.Abs((phase + degrees / 60) % 6 - 3) - 1, 0, 1));
		return Color.FromRgb(Channel(0), Channel(4), Channel(2));
	}
#endif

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

	void UpdateWallpaperPosition()
	{
		if (_wallpaper != null && _manager != null && new WindowInteropHelper(this).Handle is var handle && handle != IntPtr.Zero)
		{
			_wallpaper.Viewbox = _manager.Wallpaper.ViewboxFor(GetWindowRect(handle));
		}
	}

	bool ApplyBackdrop(IntPtr handle, bool light, double radius, bool enabled, BackgroundEffect effect)
	{
		// 预览是可激活的普通窗口，直接合成边框与标题栏。绝不把它加入桌面分区的背景窗口队列。
		const int immersiveDark = 20;
		const int systemBackdrop = 38;
		int dark = light ? 0 : 1;
		int corner = radius <= 0 ? DWMWCP_DONOTROUND : radius <= 4 ? DWMWCP_ROUNDSMALL : DWMWCP_ROUND;
		int none = DWMWA_COLOR_NONE;
		DwmSetWindowAttribute(handle, immersiveDark, ref dark, sizeof(int));
		DwmSetWindowAttribute(handle, DWMWA_WINDOW_CORNER_PREFERENCE, ref corner, sizeof(int));
		DwmSetWindowAttribute(handle, DWMWA_BORDER_COLOR, ref none, sizeof(int));
		bool acrylic = enabled && effect is BackgroundEffect.Acrylic or BackgroundEffect.Blur;
		bool applied = false;
		var chrome = WindowChrome.GetWindowChrome(this);
		chrome.GlassFrameThickness = enabled ? WindowChrome.GlassFrameCompleteThickness : new Thickness(0);
		if (_legacyAccent)
		{
			SetAccent(handle, 0);
			_legacyAccent = false;
		}
		if (OperatingSystem.IsWindowsVersionAtLeast(10, 0, 22621))
		{
			// DWMSBT_TRANSIENTWINDOW 用于短时出现的窗口，DWMSBT_NONE 清除上次的系统背景。
			int backdrop = acrylic ? 3 : 1;
			applied = DwmSetWindowAttribute(handle, systemBackdrop, ref backdrop, sizeof(int)) == 0 && acrylic;
		}
		if (enabled && !applied)
		{
			const int transparentGradient = 2;
			applied = _legacyAccent = SetAccent(handle, acrylic ? ACCENT_ENABLE_ACRYLICBLURBEHIND : transparentGradient);
		}
		if (!applied)
		{
			chrome.GlassFrameThickness = new Thickness(0);
		}
		return applied;
	}

	static bool SetAccent(IntPtr handle, int state)
	{
		var policy = new ACCENT_POLICY { AccentState = state };
		int size = Marshal.SizeOf<ACCENT_POLICY>();
		var data = Marshal.AllocHGlobal(size);
		try
		{
			Marshal.StructureToPtr(policy, data, false);
			var attribute = new WINDOWCOMPOSITIONATTRIBDATA { Attribute = WCA_ACCENT_POLICY, Data = data, SizeOfData = size };
			return SetWindowCompositionAttribute(handle, ref attribute) != 0;
		}
		catch (EntryPointNotFoundException)
		{
			return false;
		}
		finally
		{
			Marshal.FreeHGlobal(data);
		}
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
		double needed = Pages.Visibility == Visibility.Visible ? 654 : Playback.Visibility == Visibility.Visible ? 545 : 500;
		needed *= Math.Max(1, FontSize / 14);
		_compact = width < needed && Tools.Visibility == Visibility.Visible;
		KeyTip.Visibility = width > needed + 175 || Tools.Visibility != Visibility.Visible && width >= 480 ? Visibility.Visible : Visibility.Collapsed;
		OpenLabel.Visibility = width < 490 ? Visibility.Collapsed : Visibility.Visible;
		Grid.SetRow(Tools, _compact ? 1 : 0);
		Grid.SetColumn(Tools, _compact ? 0 : 1);
		Grid.SetColumnSpan(Tools, _compact ? 3 : 1);
		Tools.Margin = _compact ? new Thickness(0, 5, 0, 0) : new Thickness(8, 0, 8, 0);
	}
}
