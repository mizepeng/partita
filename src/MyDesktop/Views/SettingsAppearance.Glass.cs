using System.Diagnostics;
using System.Numerics;
using System.Windows;
using System.Windows.Input;
using System.Windows.Media;
using MyDesktop.Core;
using MyDesktop.Models;
using MyDesktop.Native;
using static MyDesktop.Native.NativeMethods;

namespace MyDesktop.Views;

internal sealed partial class SettingsAppearance
{
	GlassSource[]? _appliedSources;

	// 只读已有的显示器授权。打开设置不触发授权、自动选屏或改变分区与文件预览的取景状态。
	public void SyncCapture()
	{
		var settings = _manager.Settings;
		var sources = _manager.Glass.Sources;
		if (!UsesGlass || _manager.ShuttingDown || _manager.Glass.Pending || sources.Length == 0
				|| !settings.HardwareAcceleration || settings.PrivacyMode || !_manager.TransparencyEnabled || SystemParameters.HighContrast
				|| _manager.Windows.Any(w => w.IsVisible && w.IsLockedAway)
				|| _windows.Any(w => w.Window is PasswordDialog && w.Visible && !w.CanCapture))
		{
			StopCapture();
			return;
		}

		// 焦点只决定输入去向。窗口失焦时仍按可见区域逐屏核验，隐藏与最小化由 UpdateUsage 撤下。
		if (ReferenceEquals(sources, _appliedSources))
		{
			return;
		}
		var allowed = sources.Where(s => FilePreviewWindow.CanUseDisplay(s)).ToArray();
		if (allowed.Length == 0)
		{
			StopCapture();
			return;
		}
		var previous = _appliedSources;
		_appliedSources = sources;
		if (previous == null)
		{
			SubmitGroup();
		}
		// 先发布整组窗口，再独立核实无边框能力。切换设置窗口不重选显示器。
		_glass.SelectDisplays(allowed, previousParents: previous ?? []);
	}

	void SubmitGroup()
	{
		foreach (var surface in _windows)
		{
			surface.SubmitGlass();
			surface.DropDown?.SubmitGlass();
		}
	}

	public void StopCapture()
	{
		if (_appliedSources == null)
		{
			return;
		}
		_appliedSources = null;
		_glass.Stop();
		SubmitGroup();
	}

	sealed partial class Surface
	{
		AcrylicBackdrop? _underlay;
		GlassHover _hover;
		GlassDrag _drag;
		Vector2? _lastOrigin;
		GlassRipples _clicks;
		long _sweepAt;
		bool _moving;

		public bool CanCapture => _backdrop is GlassBackdrop && _underlay != null && Visible
				&& Effect == BackgroundEffect.LiquidGlass;

		public bool OnSelectedDisplay => CanCapture && _owner._glass.Covers(GetWindowRect(_hwnd));

		bool Animate => _palette.Quality.Motion > 0 && SystemParameters.ClientAreaAnimation;

		FrameworkElement InputRoot => (FrameworkElement?)_panel ?? Window;

		void WatchGlass()
		{
			InputRoot.MouseEnter += GlassPointer;
			InputRoot.MouseMove += GlassPointer;
			InputRoot.MouseLeave += GlassLeave;
			InputRoot.PreviewMouseLeftButtonDown += GlassClick;
		}

		void UnwatchGlass()
		{
			InputRoot.MouseEnter -= GlassPointer;
			InputRoot.MouseMove -= GlassPointer;
			InputRoot.MouseLeave -= GlassLeave;
			InputRoot.PreviewMouseLeftButtonDown -= GlassClick;
		}

		void GlassPointer(object sender, MouseEventArgs e) => PointerChanged(e.GetPosition(InputRoot));

		void GlassLeave(object sender, MouseEventArgs e) => PointerChanged(null);

		void GlassClick(object sender, MouseButtonEventArgs e)
		{
			if (_backdrop is not GlassBackdrop || !Visible || !Animate)
			{
				return;
			}
			var point = e.GetPosition(InputRoot);
			float scale = (float)VisualTreeHelper.GetDpi(InputRoot).DpiScaleX;
			_clicks = _clicks.Press(new((float)point.X * scale, (float)point.Y * scale), Stopwatch.GetTimestamp(),
					_palette.Material, _palette.Quality.Motion, scale);
			SubmitGlass();
		}

		void PointerChanged(Point? point)
		{
			if (_backdrop is not GlassBackdrop || !Visible || _pointer == point)
			{
				return;
			}
			if (_pointer == null && point != null && Animate && _palette.Material.HoverSweep > 0)
			{
				_sweepAt = Stopwatch.GetTimestamp();
			}
			_pointer = point;
			SubmitGlass();
		}

		void StopGlass()
		{
			ClearForeground();
			_hover = default;
			_drag = default;
			_lastOrigin = null;
			_clicks = default;
			_sweepAt = 0;
			_pointer = null;
			_moving = false;
		}

		// 边缘留出折射和高光，中心仍有阅读底色。文字和控件本身不参与着色器处理。
		static Brush GlassPaper(Color paper, double density)
		{
			var edge = Appearance.Surface(paper, density * 0.22);
			var body = Appearance.Surface(paper, density * 0.90);
			var brush = new LinearGradientBrush(new GradientStopCollection
			{
				new(edge, 0), new(body, 0.025), new(body, 0.975), new(edge, 1),
			}, new Point(0, 0), new Point(0, 1));
			brush.Freeze();
			return brush;
		}

		static Brush GlassMask()
		{
			var edge = Color.FromArgb(50, 255, 255, 255);
			var mask = new LinearGradientBrush(new GradientStopCollection
			{
				new(edge, 0), new(Colors.White, 0.022), new(Colors.White, 0.978), new(edge, 1),
			}, new Point(0, 0), new Point(1, 0));
			mask.Freeze();
			return mask;
		}

		void PositionGlass(GlassBackdrop glass, RECT rect)
		{
			// 与文件预览相同，亚克力只在实时和静态纹理都不可用时透出，三层始终独立于桌面和预览排序。
			_underlay ??= new AcrylicBackdrop(glass.Handle);
			_underlay.SetCorner(_radius <= 0 ? DWMWCP_DONOTROUND : _radius <= 4 ? DWMWCP_ROUNDSMALL : DWMWCP_ROUND);
			// DWM 的圆角最大约 8 DIP。大圆角时将衬底内收，避免从玻璃边角露出。
			double extra = Math.Max(0, _radius - (DesktopHost.IsWindows10 ? 0 : 8));
			int inset = (int)Math.Ceiling(extra * (1 - Math.Sqrt(0.5)) * VisualTreeHelper.GetDpi(InputRoot).DpiScaleX);
			Place(_underlay, rect.Inflate(-inset), glass.Handle);
			Submit(glass, rect);
		}

		public void SubmitGlass()
		{
			if (_backdrop is GlassBackdrop glass && Effect == BackgroundEffect.LiquidGlass && Visible)
			{
				Submit(glass, GetWindowRect(_hwnd));
			}
		}

		void Submit(GlassBackdrop glass, RECT rect)
		{
			if (rect.Width <= 0 || rect.Height <= 0)
			{
				return;
			}
			float scale = (float)VisualTreeHelper.GetDpi(InputRoot).DpiScaleX;
			var pointer = _pointer ?? new Point(InputRoot.ActualWidth / 2, InputRoot.ActualHeight / 2);
			var m = _palette.Material;
			long now = Stopwatch.GetTimestamp();
			bool animate = Animate;
			bool capture = _owner._appliedSources != null && CanCapture;
			if (!capture)
			{
				ClearForeground();
			}
			var origin = new Vector2(rect.Left, rect.Top);
			if (!animate || _palette.Quality.Motion != 2 || m.Deform == 0 || m.Inertia == 0)
			{
				_drag = default;
			}
			else if (_moving && _lastOrigin is { } last && last != origin)
			{
				_drag = _drag.Move((origin - last) / scale, now, m);
			}
			_lastOrigin = _moving ? origin : null;
			_hover = animate ? _hover.Move(_pointer.HasValue, now, m) : default;
			if (!animate || !_clicks.Active(now, m))
			{
				_clicks = default;
			}
			if (!animate)
			{
				_sweepAt = 0;
			}
			glass.Submit(new GlassFrame(rect.Left, rect.Top, rect.Width, rect.Height, (float)_radius * scale, scale,
					m.Refraction * 0.01f, m.Softness, m.Dispersion * 0.01f, m.Shine * 0.01f,
					(float)pointer.X * scale, (float)pointer.Y * scale, 0, _wallpaper.GlassImages)
			{
				Style = m, Quality = _palette.Quality, Moving = _moving,
				Fence = capture ? _hwnd : 0,
				IsSettingsGlass = capture,
				Overlay = _foreground,
				Backdrop = glass.Handle,
				PreviewBase = capture ? _underlay!.Handle : 0,
				Motion = new GlassMotionFrame
				{
					Title = _panel == null ? new(0, 0, rect.Width, 34 * scale) : default,
					State = new(animate && _moving ? 1 : 0, 0, 0, m.Readability * 0.01f),
					Glow = new(0, 0, 0, _palette.Light ? -1 : 1),
					Elastic = new(0, 0, 0, m.HoverSweep * 0.01f),
				},
				Transition = new GlassTransition { Clicks = _clicks, Hover = _hover, Drag = _drag, SweepStart = _sweepAt },
			});
		}
	}
}
