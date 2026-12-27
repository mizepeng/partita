using System.Runtime.InteropServices;
using System.Windows;
using System.Windows.Controls;
using System.Windows.Input;
using System.Windows.Interop;
using System.Windows.Media;
using System.Windows.Shell;
using System.Windows.Threading;
using MyDesktop.Core;
using MyDesktop.Models;
using MyDesktop.Native;
using MyDesktop.Services;
using static MyDesktop.Native.NativeMethods;

namespace MyDesktop.Views;

/// <summary>
/// 设置窗口共用壁纸和一个独立渲染器。只复用现有授权，设置窗口组的取景与分区、文件预览分别核验遮挡。
/// </summary>
internal sealed partial class SettingsAppearance
{
	readonly FenceManager _manager;
	readonly List<Surface> _windows = [];
	readonly GlassRenderer _glass = new();
	ControlTemplate? _frame;
	bool _refreshPending;

	public SettingsAppearance(FenceManager manager)
	{
		_manager = manager;
		_manager.Glass.StatusChanged += SyncCapture;
		_glass.StatusChanged += UpdateMaterialHint;
	}

	public bool UsesBlur { get; private set; }
	public bool UsesGlass { get; private set; }

	public void Attach(Window window)
	{
		if (_manager.ShuttingDown)
		{
			return;
		}
		_frame ??= (ControlTemplate)new ResourceDictionary
		{
			Source = new Uri("/MyDesktop;component/Themes/SettingsFrame.xaml", UriKind.Relative),
		}["SettingsFrame"];
		window.WindowStyle = WindowStyle.None;
		window.AllowsTransparency = true;
		window.Background = Brushes.Transparent;
		window.Template = _frame;
		WindowChrome.SetWindowChrome(window, new WindowChrome
		{
			CaptionHeight = 34,
			GlassFrameThickness = new Thickness(0),
			ResizeBorderThickness = new Thickness(window.ResizeMode == ResizeMode.NoResize ? 0 : 5),
			CornerRadius = new CornerRadius(0),
			UseAeroCaptionButtons = false,
		});
		// 弹层收起后，转发的系统命令有时送达却不改变窗口状态。标题栏按钮直接调用 WPF 的窗口操作。
		window.CommandBindings.Add(new CommandBinding(SystemCommands.CloseWindowCommand, (_, _) => window.Close()));
		window.CommandBindings.Add(new CommandBinding(SystemCommands.MinimizeWindowCommand, (_, _) => window.WindowState = WindowState.Minimized));
		window.CommandBindings.Add(new CommandBinding(SystemCommands.MaximizeWindowCommand, (_, _) => window.WindowState = WindowState.Maximized));
		window.CommandBindings.Add(new CommandBinding(SystemCommands.RestoreWindowCommand, (_, _) => window.WindowState = WindowState.Normal));

		window.SourceInitialized += (_, _) =>
		{
			var surface = new Surface(this, window, _manager.Wallpaper);
			_windows.Add(surface);
			window.Closed += (_, _) =>
			{
				_windows.Remove(surface);
				surface.Release();
				UpdateUsage();
			};
			Refresh();
		};
	}

	void UpdateUsage()
	{
		bool blur = _windows.Any(w => w.Visible && w.Effect == BackgroundEffect.Blur);
		bool glass = _windows.Any(w => w.Visible && w.Effect == BackgroundEffect.LiquidGlass);
		if (blur != UsesBlur || glass != UsesGlass)
		{
			UsesBlur = blur;
			UsesGlass = glass;
			_manager.UpdateWallpaperUsage();
		}
		SyncCapture();
	}

	void ThemeChanged(Window window)
	{
		if (_refreshPending)
		{
			return;
		}
		_refreshPending = true;
		window.Dispatcher.InvokeAsync(() =>
		{
			_refreshPending = false;
			Refresh();
		}, DispatcherPriority.ApplicationIdle);
	}

	public void Refresh() => Refresh(SystemParameters.HighContrast);

	internal void Refresh(bool highContrast)
	{
		if (_windows.Count == 0 || _manager.ShuttingDown)
		{
			return;
		}
		var settings = _manager.Settings;
		bool follow = settings.SettingsFollowsAppearance;
		var selected = settings.SettingsEffect();
		var tint = follow ? Appearance.ParseColor(settings.DefaultColor, Color.FromRgb(30, 30, 30))
				: SystemTheme.IsDark() ? Color.FromRgb(30, 32, 38) : Color.FromRgb(245, 246, 249);
		bool light = Appearance.Luminance(tint) > 0.6;
		double opacity = follow ? Math.Clamp(settings.DefaultOpacity, 0, 1) : !selected.HasValue ? 1 : selected.Value switch
		{
			BackgroundEffect.Translucent => 0.72,
			BackgroundEffect.Blur or BackgroundEffect.Acrylic => 0.42,
			BackgroundEffect.LiquidGlass => 0.25,
		};
		bool solid = highContrast || !_manager.TransparencyEnabled || settings.PrivacyMode;
		var effect = solid ? null : selected;
		if (effect == BackgroundEffect.LiquidGlass && !settings.HardwareAcceleration)
		{
			effect = BackgroundEffect.Translucent;
		}
		var material = !follow ? GlassStyle.Standard : _manager is { PreviewZone: null, PreviewStyle: { } draft } ? draft : settings.GlassMaterial;
		var quality = !follow ? GlassQuality.Standard : _manager is { PreviewZone: null, PreviewQuality: { } preview } ? preview : settings.GlassQuality;
		var palette = new Palette(effect, light, highContrast, tint, opacity, !follow || settings.DefaultBorder,
				follow ? Math.Clamp(settings.CornerRadius, 0, 16) : 8, material, quality);
		foreach (var surface in _windows.ToArray())
		{
			surface.Apply(palette);
			surface.DropDown?.Apply(palette);
		}
		UpdateUsage();
		UpdateMaterialHint();
	}

	void UpdateMaterialHint()
	{
		foreach (var surface in _windows)
		{
			if (surface.Window is not SettingsWindow settingsWindow)
			{
				continue;
			}
			var selected = _manager.Settings.SettingsEffect();
			string? hint = selected == null ? null : surface.Effect == null ? L.SettingsSolidHint
					: surface.Effect != selected ? L.SettingsFallbackHint
					: selected == BackgroundEffect.Blur ? L.SettingsBlurHint
					: selected != BackgroundEffect.LiquidGlass ? null
					: _appliedSources != null && surface.OnSelectedDisplay && _glass.Status is GlassFeedStatus.Running or GlassFeedStatus.Partial
							? L.SettingsGlassLive : L.SettingsGlassHint;
			settingsWindow.SettingsMaterialHint.Text = hint;
			settingsWindow.SettingsMaterialHint.Visibility = hint == null ? Visibility.Collapsed : Visibility.Visible;
		}
	}

	readonly record struct Palette(BackgroundEffect? Effect, bool Light, bool HighContrast, Color Tint, double Opacity,
			bool Border, double Radius, GlassStyle Material, GlassQuality Quality);

	sealed partial class Surface
	{
		readonly SettingsAppearance _owner;
		readonly WallpaperBlur _wallpaper;
		readonly nint _hwnd;
		NativeBackdrop? _backdrop;
		Border? _wallpaperLayer;
		Palette _palette;
		bool _failed;
		bool _refreshBrushes;
		bool _placing;
		bool _closed;
		double _radius;
		Point? _pointer;

		public Window Window { get; }
		public bool Visible => !_closed && Window.IsVisible && Window.WindowState != WindowState.Minimized && IsWindowVisible(_hwnd) && !IsIconic(_hwnd);
		public BackgroundEffect? Effect => _failed ? BackgroundEffect.Translucent : _palette.Effect;

		public Surface(SettingsAppearance owner, Window window, WallpaperBlur wallpaper)
		{
			_owner = owner;
			Window = window;
			_wallpaper = wallpaper;
			_hwnd = new WindowInteropHelper(window).Handle;
			HwndSource.FromHwnd(_hwnd)?.AddHook(WndProc);
			window.Activated += (_, _) => _owner.AlignAfterActivation(window);
			window.IsVisibleChanged += (_, _) => VisibilityChanged();
			window.StateChanged += (_, _) =>
			{
				UpdateRadius();
				VisibilityChanged();
			};
			window.Loaded += (_, _) =>
			{
				_wallpaperLayer = (Border)window.Template.FindName("Wallpaper", window);
				Position();
			};
			window.SizeChanged += (_, _) => ClipContent();
			window.DpiChanged += (_, _) => Position();
			WatchGlass();
			WatchDropDowns(window);
		}

		// 无系统边框时默认最大化范围会盖到任务栏，并向屏幕外多伸出一圈不可见的缩放边框。
		[StructLayout(LayoutKind.Sequential)]
		struct MinMaxInfo
		{
			public POINT Reserved, MaxSize, MaxPosition, MinTrackSize, MaxTrackSize;
		}

		nint WndProc(nint hwnd, int msg, nint wParam, nint lParam, ref bool handled)
		{
			const int WM_GETMINMAXINFO = 0x24;
			if (msg == WM_GETMINMAXINFO && Window.ResizeMode == ResizeMode.CanResize)
			{
				var rect = GetWindowRect(hwnd);
				var monitor = MonitorFromRect(ref rect, MONITOR_DEFAULTTONEAREST);
				var info = new MONITORINFO { cbSize = Marshal.SizeOf<MONITORINFO>() };
				if (GetMonitorInfo(monitor, ref info))
				{
					var work = info.rcWork;
					var dpi = VisualTreeHelper.GetDpi(Window);
					var sizes = Marshal.PtrToStructure<MinMaxInfo>(lParam);
					sizes.MaxPosition = new(work.Left - info.rcMonitor.Left, work.Top - info.rcMonitor.Top);
					sizes.MaxSize = new(work.Width, work.Height);
					sizes.MinTrackSize = new((int)Math.Ceiling(Window.MinWidth * dpi.DpiScaleX), (int)Math.Ceiling(Window.MinHeight * dpi.DpiScaleY));
					Marshal.StructureToPtr(sizes, lParam, false);
					handled = true;
				}
			}
			if (msg == WM_ENTERSIZEMOVE || msg == WM_EXITSIZEMOVE)
			{
				_moving = msg == WM_ENTERSIZEMOVE;
				SubmitGlass();
			}
			if (msg == WM_THEMECHANGED || msg == WM_SETTINGCHANGE)
			{
				_owner.ThemeChanged(Window);
			}
			// 原生 owner 最小化时系统也会隐藏子窗口，此时 WPF 的 IsVisible 可能仍为真。
			if (msg == WM_WINDOWPOSCHANGED)
			{
				VisibilityChanged();
				if (lParam != 0 && (Marshal.PtrToStructure<WINDOWPOS>(lParam).flags & SWP_NOZORDER) == 0)
				{
					_owner.AlignAfterActivation(Window);
				}
			}
			return 0;
		}

		void VisibilityChanged()
		{
			Position();
			_owner.UpdateUsage();
		}

		public void Apply(Palette palette)
		{
			if (_closed)
			{
				return;
			}
			if (palette.Effect != _palette.Effect)
			{
				_failed = false;
				ReleaseBackdrop();
			}
			// 拖动玻璃参数时只重新提交材质，避免重复替换 Fluent 资源和布局。
			var previous = _palette;
			_palette = palette;
			if (_panel != null)
			{
				UpdateDropDown();
				Position();
				return;
			}
			if (_refreshBrushes || (previous with { Material = palette.Material, Quality = palette.Quality }) != palette)
			{
				_refreshBrushes = false;
				SetTheme(palette.HighContrast ? ThemeMode.System : palette.Light ? ThemeMode.Light : ThemeMode.Dark);
				var paper = palette.Light ? Color.FromRgb(247, 248, 251) : Color.FromRgb(24, 26, 31);
				if (Window is PasswordDialog)
				{
					// 只有输入栏始终保留实色底，控件焦点、掩码及键盘行为仍由 PasswordBox 负责。
					Window.Resources["SettingsPasswordPaper"] = palette.HighContrast ? SystemColors.WindowBrush
							: palette.Light ? Brushes.White : new SolidColorBrush(Color.FromRgb(45, 47, 53));
				}
				// 只给背景叠色。阅读底色保证极低不透明度或高饱和度下的正文对比度，输入框和滚动条沿用该窗口的 Fluent 主题。
				Window.Background = Brushes.Transparent;
				var resources = Window.Resources;
				resources["SettingsInk"] = palette.HighContrast ? SystemColors.WindowTextBrush : palette.Light ? Brushes.Black : Brushes.White;
				// 和 Windows 11 标题栏关闭按钮的悬停颜色一致，深浅主题相同
				resources["SettingsCloseFill"] = palette.HighContrast ? SystemColors.HighlightBrush : new SolidColorBrush(Color.FromRgb(196, 43, 28));
				resources["SettingsCloseInk"] = palette.HighContrast ? SystemColors.HighlightTextBrush : Brushes.White;
				resources["SettingsTint"] = new SolidColorBrush(Appearance.Surface(palette.Tint, palette.Opacity));
				// 底色越接近对应的深浅主题，就越少遮盖原始颜色。纯色降级也保留全局色调。
				double brightness = Appearance.Luminance(palette.Tint);
				double distance = palette.Light ? 1 - brightness : brightness;
				double density = Math.Clamp((palette.Light ? 0.67 : 0.73) - (0.62 - distance) * palette.Opacity, 0.16, 0.78);
				if (Effect == null)
				{
					paper = Color.FromRgb((byte)((paper.R * 3 + palette.Tint.R) / 4), (byte)((paper.G * 3 + palette.Tint.G) / 4), (byte)((paper.B * 3 + palette.Tint.B) / 4));
					density = 1;
				}
				resources["SettingsPaper"] = palette.HighContrast ? SystemColors.WindowBrush : Effect == BackgroundEffect.LiquidGlass
						? GlassPaper(paper, density) : new SolidColorBrush(Appearance.Surface(paper, density));
				if (Effect == BackgroundEffect.LiquidGlass)
				{
					resources["SettingsPaperMask"] = GlassMask();
				}
				else
				{
					resources.Remove("SettingsPaperMask");
				}
				// 深色 Fluent 卡片仅有很淡的白色填充，密集的背景文字会透进说明区。
				if (Window is SettingsWindow)
				{
					if (Effect == BackgroundEffect.LiquidGlass && !palette.Light)
					{
						resources["CardBackgroundFillColorDefaultBrush"] = new SolidColorBrush(Color.FromArgb(150, 43, 45, 50));
					}
					else
					{
						resources.Remove("CardBackgroundFillColorDefaultBrush");
					}
				}
				resources["SettingsRim"] = palette.HighContrast ? SystemColors.WindowTextBrush :
						palette.Border ? new SolidColorBrush(Appearance.Rim(palette.Light)) : Brushes.Transparent;
				if (Window is SettingsWindow settings && (previous.Material == null || previous.Light != palette.Light || previous.HighContrast != palette.HighContrast))
				{
					settings.SponsorCard.ApplyAppearance(!palette.Light, palette.HighContrast);
				}
			}
			if (previous.Radius != palette.Radius || previous.Material?.Radius != palette.Material.Radius
					|| previous.Effect != palette.Effect || previous.HighContrast != palette.HighContrast)
			{
				UpdateRadius();
			}
			Position();
		}

		// Fluent 切换深浅色会替换 ScrollContentPresenter，使滚动位置归零。保留主页面和编辑器内可见的滚动区。
		void SetTheme(ThemeMode mode)
		{
			if (Window.ThemeMode == mode)
			{
				return;
			}
			List<(ScrollViewer Viewer, double Offset)> positions = [];
			void Remember(DependencyObject node)
			{
				if (node is UIElement { IsVisible: false })
				{
					return;
				}
				if (node is ScrollViewer { VerticalOffset: > 0 } viewer)
				{
					positions.Add((viewer, viewer.VerticalOffset));
				}
				for (int i = 0; i < VisualTreeHelper.GetChildrenCount(node); i++)
				{
					Remember(VisualTreeHelper.GetChild(node, i));
				}
			}
			Remember(Window);
			Window.ThemeMode = mode;
			if (Window is SettingsWindow { IsLoaded: true } settings)
			{
				settings.NavList.ScrollIntoView(settings.NavList.SelectedItem);
			}
			if (positions.Count > 0)
			{
				Window.UpdateLayout();
				foreach (var (viewer, offset) in positions)
				{
					viewer.ScrollToVerticalOffset(offset);
				}
			}
		}

		void UpdateRadius()
		{
			_radius = Window.WindowState == WindowState.Maximized || _palette.HighContrast ? 0 :
					Appearance.Radius(_palette.Radius, Effect == BackgroundEffect.Acrylic, Effect == BackgroundEffect.LiquidGlass ? _palette.Material.Radius : -1);
			// 分区材质允许 64 DIP 的圆角。设置窗口要给标题栏的关闭按钮留出空间。
			_radius = Math.Min(_radius, 32);
			Window.Resources["SettingsRadius"] = new CornerRadius(_radius);
			if (Window is SettingsWindow)
			{
				Window.Resources["SettingsCardRadius"] = new CornerRadius(Math.Min(8, _radius * 0.75));
			}
			ClipContent();
		}

		void ClipContent()
		{
			if (VisualTreeHelper.GetChildrenCount(Window) != 0 && Window.Template.FindName("Body", Window) is FrameworkElement body)
			{
				body.Clip = _radius == 0 ? null : new RectangleGeometry(new Rect(Window.RenderSize), _radius, _radius);
			}
		}

		void Position()
		{
			if (_closed || _placing)
			{
				return;
			}
			_placing = true;
			try
			{
				if (!Visible)
				{
					StopGlass();
					_backdrop?.Hide();
					_underlay?.Hide();
					ClearWallpaper();
					return;
				}
				var rect = GetWindowRect(_hwnd);
				if (rect.Width <= 0 || rect.Height <= 0)
				{
					return;
				}
				if (_panel != null && Effect == BackgroundEffect.Blur)
				{
					PaintDropDown(rect);
				}
				else if (Effect == BackgroundEffect.Blur && _wallpaperLayer != null && _wallpaper.Image is { } image)
				{
					// 直接挂到背景层，放进资源字典会冻结画刷，移动窗口时无法更新取样范围。
					if (_wallpaperLayer.Background is not ImageBrush brush)
					{
						_wallpaperLayer.Background = brush = new ImageBrush { ViewboxUnits = BrushMappingMode.Absolute };
					}
					brush.ImageSource = image;
					brush.Viewbox = _wallpaper.ViewboxFor(rect);
				}
				else
				{
					ClearWallpaper();
				}
				if (Effect == BackgroundEffect.Acrylic)
				{
					_backdrop ??= new AcrylicBackdrop(_hwnd);
					((AcrylicBackdrop)_backdrop).SetCorner(_radius <= 0 ? DWMWCP_DONOTROUND : _radius <= 4 ? DWMWCP_ROUNDSMALL : DWMWCP_ROUND);
				}
				if (Effect == BackgroundEffect.LiquidGlass)
				{
					_backdrop ??= new GlassBackdrop(_owner._glass, Failed, _hwnd) { LayersChanged = RefreshForeground };
				}
				if (_backdrop != null)
				{
					Place(_backdrop, rect, _hwnd);
				}
				if (_backdrop is GlassBackdrop glass)
				{
					PositionGlass(glass, rect);
				}
			}
			catch (Exception ex) when (!_failed && ex is not OutOfMemoryException)
			{
				Log.Warn("设置窗口背景不可用，改用半透明", ex);
				Failed();
			}
			finally
			{
				_placing = false;
			}
		}

		void ClearWallpaper()
		{
			if (_wallpaperLayer?.Background != null)
			{
				_wallpaperLayer.Background = null;
			}
		}

		static void Place(NativeBackdrop layer, RECT rect, nint anchor)
		{
			if (!IsWindowVisible(layer.Handle) || GetWindow(layer.Handle, GW_HWNDPREV) != anchor || !GetWindowRect(layer.Handle).Equals(rect))
			{
				layer.Show(rect, 255);
			}
		}

		void ReleaseBackdrop()
		{
			StopGlass();
			_underlay?.Dispose();
			_underlay = null;
			_backdrop?.Dispose();
			_backdrop = null;
		}

		void Failed()
		{
			_failed = true;
			_refreshBrushes = true;
			ReleaseBackdrop();
			if (_panel == null)
			{
				UpdateRadius();
			}
			_owner.Refresh();
		}

		public void Release()
		{
			_closed = true;
			CloseDropDown();
			UnwatchGlass();
			ClearWallpaper();
			ReleaseBackdrop();
		}
	}
}
