using System.Diagnostics;
using System.Numerics;
using System.Runtime.CompilerServices;
using System.Windows;
using System.Windows.Controls;
using System.Windows.Input;
using System.Windows.Media;
using System.Windows.Media.Imaging;
using System.Windows.Threading;
using MyDesktop.Core;
using MyDesktop.Models;
using MyDesktop.Native;
using MyDesktop.Services;

namespace MyDesktop.Views;

internal partial class FenceWindow
{
	public static readonly DependencyProperty GlassAccentsProperty = DependencyProperty.Register(nameof(GlassAccents), typeof(bool), typeof(FenceWindow));
	public bool GlassAccents
	{
		get => (bool)GetValue(GlassAccentsProperty);
		private set => SetValue(GlassAccentsProperty, value);
	}

	bool _darkGlassText;
	int _glassRetries;

	async Task RetryGlassAsync(int attempt)
	{
		// 设备重置时限次恢复。已关闭或用户切换过设置的窗口不接收迟到结果。
		await Task.Delay(TimeSpan.FromSeconds(attempt * 2));
		if (!_allowClose && _glassFailed && _glassRetries == attempt && BackgroundKind == BackgroundEffect.LiquidGlass && IsLoaded)
		{
			_glassFailed = false;
			ApplyAppearance();
			_manager.UpdateWallpaperUsage();
		}
	}

	void ApplyGlassBrushes(bool darkText)
	{
		_darkGlassText = darkText;
		GlassAccents = UsesGlass && Material.Accent != 0;
		Resources["FenceTabHover"] = Resources["FenceHover"];
		if (!GlassAccents)
		{
			return;
		}
		LinearGradientBrush Sheen(byte alpha)
		{
			var brush = new LinearGradientBrush { StartPoint = new Point(0.2, 0), EndPoint = new Point(0.65, 1) };
			byte c = darkText ? (byte)0 : (byte)255;
			double strength = Material.Accent / 100.0;
			var color = Color.FromRgb(c, c, c);
			foreach (var (at, factor) in new[] { (0.0, 1.6), (0.24, 0.82), (0.74, 0.46), (1.0, 1.15) })
			{
				color.A = (byte)Math.Clamp(alpha * (0.35 + strength * factor), 0, 255);
				brush.GradientStops.Add(new GradientStop(color, at));
			}
			brush.Freeze();
			return brush;
		}
		Resources["FenceTabHover"] = Sheen(16);
		Resources["FenceHover"] = Sheen(37);
		Resources["FenceSelected"] = Sheen(60);
		Resources["FenceSelectedBorder"] = Sheen(118);
	}

	DispatcherTimer? _glassTimer;
	GlassBackdrop? _bridge;
	Vector4 _bridgeAxis;
	RECT _bridgeRect;
	long _breakAt;
	bool _previewBridge;
	GlassRipples _clicks, _landings;
	GlassFlights _flights;
	long _landAt, _sweepAt, _birthAt, _rollAt, _tabAt;
	Vector2 _landPoint, _pull, _velocity;
	Vector4 _oldTab;
	GlassStyle? _previousGlass;
	bool _deferTabGlass;
	bool _preparingTab;
	List<FenceWindow>? _glassTabs;
	nint[]? _tabWindows;

	// 界面线程发布只读的句柄快照。交换背景、改变材质或拆分标签后按实际窗口更新。
	nint[]? CaptureTabWindows()
	{
		if (_glassTabs is not { Count: > 1 } tabs)
		{
			return null;
		}
		for (int i = 0; i < tabs.Count; i++)
		{
			if (_tabWindows == null || _tabWindows[2 * i] != tabs[i].Handle || _tabWindows[2 * i + 1] != tabs[i].BackdropHandle)
			{
				var handles = new nint[tabs.Count * 2];
				for (int j = 0; j < tabs.Count; j++)
				{
					handles[2 * j] = tabs[j].Handle;
					handles[2 * j + 1] = tabs[j].BackdropHandle;
				}
				_tabWindows = handles;
				break;
			}
		}
		return _tabWindows;
	}

	bool CanShareTabGlass(FenceWindow current) =>
			_backdrop is GlassBackdrop && current._backdrop is GlassBackdrop && current.IsVisible
			&& _tempExpanded == current._tempExpanded && !_autoHidden && !current._autoHidden
			&& _rollClip == null && (current._rollClip == null || _tempExpanded && current._expansion != null)
			&& !IsLockedAway && !current.IsLockedAway && !Settings.PrivacyMode;

	void BeginTabTransition(FenceWindow current)
	{
		_sweepAt = _tabAt = 0;
		_previousGlass = null;
		_oldTab = default;
		if (!AnimateGlass || Settings.PrivacyMode || IsLockedAway || current.IsLockedAway)
		{
			return;
		}
		// 从上一块玻璃实际提交的位置接着滑，连续滚轮切换时不跳回上一个标签的终点。
		if (current._backdrop is GlassBackdrop background)
		{
			(_oldTab, _previousGlass) = background.LastPresentation();
			if (_previousGlass == Material)
			{
				_previousGlass = null;
			}
		}
		if (_oldTab == default)
		{
			_oldTab = current.ActiveTab();
		}
		_tabAt = Now;
	}

	void ApplyTabBackground()
	{
		// 避免目标处的 WPF 选中底色提前跳过去。在底色过厚或不能绘制玻璃时保留普通选中提示。
		bool animated = UsesGlass && !Settings.PrivacyMode && Material.Tab > 0 && Material.Shine > 0 && (Model.Opacity ?? Settings.DefaultOpacity) <= 0.7;
		Resources["ActiveTabBackground"] = animated ? Brushes.Transparent : Resources["FenceSelected"];
		Resources["GlassSelectionMaterial"] = UsesGlass && !Settings.PrivacyMode && !IsLockedAway ? Material : null;
	}

	// 每个分区只有一个布局监听。仅在选中冰晶图标时启用，滚动和换行只更新可见项的着色器坐标。
	HashSet<GlassSelectionLight>? _iceLights;

	internal void TrackIceLight(GlassSelectionLight light, bool add)
	{
		if (add)
		{
			_iceLights ??= [];
			if (_iceLights.Add(light) && _iceLights.Count == 1)
			{
				LayoutUpdated += PositionIceLights;
			}
		}
		else if (_iceLights?.Remove(light) == true && _iceLights.Count == 0)
		{
			LayoutUpdated -= PositionIceLights;
			_iceLights = null;
		}
	}

	void PositionIceLights(object? sender, EventArgs e)
	{
		if (_iceLights != null)
		{
			foreach (var light in _iceLights)
			{
				light.Position(this, false);
			}
		}
	}

	internal bool InIceViewport(ListBoxItem item)
	{
		_scroller ??= FindDescendant<ScrollViewer>(ItemsList);
		if (_scroller is not { ScrollableHeight: > 0 } viewer)
		{
			return true;
		}
		// 四种布局的项目均直接排在内容面板中。按 DIP 剔除视口外的行，留出布局取整余量。
		double y = VisualTreeHelper.GetOffset(item).Y - viewer.VerticalOffset;
		return y < viewer.ViewportHeight + 1 && y + item.ActualHeight > -1;
	}

	void AdoptTabGlass(FenceWindow current)
	{
		// 两个标签占用同一个矩形，复用已经在显示的合成表面。旧标签接过新标签原先隐藏的空窗口。
		var visible = (GlassBackdrop)current._backdrop!;
		var hidden = (GlassBackdrop)_backdrop!;
		visible.ExchangeFallback(hidden);
		(_backdrop, current._backdrop) = (visible, hidden);
		_hover = current._hover;
		_approach = current._approach;
		_neighbor = current._neighbor;
		_fullScreen = current._fullScreen;
		_rollAt = current._rollAt;
		if (PaddingForGlass() == current._glassPadding)
		{
			_clicks = current._clicks;
		}
		current.StopGlassClock();
		UpdateBackdrop();
	}
	GlassHover _hover;
	float _approach;
	long _lastTick, _nextEnvironment;
	POINT _pointer;
	RECT _lastGlass;
	bool _fullScreen;
	Vector4 _neighbor;
	// 同一图标在列表、标签间重复悬停时复用取色结果，不强引用已经回收的图像。
	sealed record IconTint(Color Value);
	static readonly ConditionalWeakTable<ImageSource, IconTint> IconTints = new();
	Vector4 _iconColor;
	bool _glassDrag;
	int _glassPadding;
	// 交集稳定时重复利用 WPF 画布和对照缓冲区。发给渲染线程的像素始终只读。
	sealed class OverlayCache(GlassLayers layers, int width, int height)
	{
		public readonly GlassLayers Layers = layers;
		public readonly RenderTargetBitmap Canvas = new(width, height, 96, 96, PixelFormats.Pbgra32);
		public readonly byte[] Pixels = new byte[width * height * 4];
		public long Next;
		public GlassOverlay? Image;
	}

	OverlayCache? _overlay;

	GlassStyle Material => _manager.GlassFor(Model);
	GlassQuality Quality => _manager.PreviewQuality ?? Settings.GlassQuality;
	bool AnimateGlass => UsesGlass && Quality.Motion > 0 && SystemParameters.ClientAreaAnimation;
	static long Now => Stopwatch.GetTimestamp();

	static float Age(long timestamp, float speed) =>
			timestamp == 0 ? float.MaxValue : (float)Stopwatch.GetElapsedTime(timestamp).TotalSeconds * speed;

	int PaddingForGlass()
	{
		var m = Material;
		return (int)Math.Ceiling(ScaleFactor * Math.Min(84, Math.Max(8, m.ShadowSoftness * 2 + m.Elevation + 4)));
	}

	void StartGlassClock()
	{
		if (_glassTimer != null)
		{
			return;
		}
		_lastTick = Now;
		_pointer = NativeMethods.GetCursorPos();
		_glassTimer = new DispatcherTimer(DispatcherPriority.Background) { Interval = TimeSpan.FromMilliseconds(16) };
		_glassTimer.Tick += TickGlass;
		_glassTimer.Start();
	}

	void StopGlassClock()
	{
		if (_glassTimer != null)
		{
			_glassTimer.Stop();
			_glassTimer.Tick -= TickGlass;
			_glassTimer = null;
		}
		_bridge?.Dispose();
		_bridge = null;
		_lastGlass = default;
		_iconColor = default;
		_overlay = null;
		_hover = default;
		_approach = 0;
		_velocity = _pull = default;
		_clicks = _landings = default;
		_flights = default;
		_landAt = _sweepAt = _rollAt = _birthAt = _tabAt = 0;
		_previousGlass = null;
	}

	void WakeGlass()
	{
		if (_glassTimer != null)
		{
			_glassTimer.Interval = TimeSpan.FromMilliseconds(1);
		}
	}

	public void BeginGlassBirth()
	{
		if (AnimateGlass)
		{
			_birthAt = Now;
			WakeGlass();
		}
	}

	bool ShowFlight => AnimateGlass && IsVisible && !_autoHidden && !Settings.PrivacyMode && !IsLockedAway
			&& !_preparingTab && !(_fullScreen && Quality.Fullscreen == 2);

	static Vector3 FlightTint(ImageSource icon)
	{
		var tint = IconTintFor(icon);
		var color = new Vector3(tint.R, tint.G, tint.B);
		float peak = Math.Max(color.X, Math.Max(color.Y, color.Z));
		return peak < 24 ? new Vector3(0.76f, 0.8f, 0.88f) : color / peak;
	}

	internal void BeginIconFlight(FlightPath path, ImageSource icon)
	{
		if (ShowFlight && Material.FlightLight > 0)
		{
			_flights = _flights.Add(path, FlightTint(icon));
			RefreshGlass();
		}
	}

	void LandIcon(FlightPath path, ImageSource icon, RECT rect)
	{
		if (!ShowFlight)
		{
			return;
		}
		var style = Material;
		long now = Now;
		float scale = (float)ScaleFactor;
		float impact = path.Energy(1, scale, style.VelocityResponse);
		// 落地前可能已重排或移过分区。波源用落地时的实际格子，飞行路径只决定力度。
		rect = rect.Offset(-_glassRect.Left, -_glassRect.Top);
		var local = FlightPath.Center(rect);
		_landings = _landings.Press(local, now, style, Quality.Motion, scale, impact);
		if (style.FlightLight > 0 || style.ImpactShape > 0)
		{
			_flights = _flights.Add(new FlightPath(rect, rect, now), style.FlightLight > 0 ? FlightTint(icon) : default, impact);
		}
		RefreshGlass();
	}

	void GlassPulse(POINT point, bool landing)
	{
		if (!AnimateGlass || Settings.PrivacyMode || IsLockedAway)
		{
			return;
		}
		var local = new Vector2(point.X - _glassRect.Left, point.Y - _glassRect.Top);
		if (landing)
		{
			_landAt = Now;
			_landPoint = local;
		}
		else
		{
			if (Material.Ripple == 0)
			{
				return;
			}
			var clicks = _clicks.Press(local, Now, Material, Quality.Motion, (float)ScaleFactor);
			if (clicks == _clicks)
			{
				return;
			}
			_clicks = clicks;
			// 按下时只提交一次。后续波纹由渲染线程按时钟推进，无需等待鼠标移动或布局刷新。
			RefreshGlass();
			return;
		}
		WakeGlass();
	}

	void TickGlass(object? sender, EventArgs e)
	{
		if (_glassTimer == null || _backdrop is not GlassBackdrop || !IsVisible || _autoHidden)
		{
			StopGlassClock();
			return;
		}
		long now = Now;
		float dt = Math.Clamp((float)Stopwatch.GetElapsedTime(_lastTick, now).TotalSeconds, 0.001f, 0.05f);
		_lastTick = now;
		var m = Material;
		var q = Quality;
		var rect = _glassRect.Inflate(-_glassPadding);
		if (now >= _nextEnvironment)
		{
			_nextEnvironment = now + Stopwatch.Frequency / 4;
			_fullScreen = IsFullscreenAbove(rect);
			_neighbor = Neighbor(rect);
		}
		float scale = (float)ScaleFactor;
		bool animate = AnimateGlass && !(_fullScreen && q.Fullscreen == 2);
		var pointer = NativeMethods.GetCursorPos();
		int dx = Math.Max(Math.Max(rect.Left - pointer.X, pointer.X - rect.Right), 0);
		int dy = Math.Max(Math.Max(rect.Top - pointer.Y, pointer.Y - rect.Bottom), 0);
		float range = 84 * scale;
		float proximity = animate && !IsMouseOver && (dx != 0 || dy != 0) ? Math.Max(0, 1 - MathF.Sqrt((float)dx * dx + (float)dy * dy) / range) : 0;
		_approach = proximity * m.Proximity * 0.01f;
		if (animate && (IsMouseOver || proximity > 0 || _dragInside))
		{
			_pointer = pointer;
		}
		float t = dt * m.Speed / 100;
		// 使用按时间衰减的弹簧，限制积分步长，在界面忙时依然稳定。
		while (t > 0)
		{
			float step = Math.Min(t, 1f / 120);
			_velocity += (-_pull * (190 + m.Elasticity * 3) - _velocity * (9 + m.Damping * 0.28f)) * step;
			_pull += _velocity * step;
			t -= step;
		}
		if (animate && q.Motion == 2 && _lastGlass.Width != 0)
		{
			var motion = new Vector2(rect.Left - _lastGlass.Left, rect.Top - _lastGlass.Top) / scale;
			if (motion.LengthSquared() < 90000)
			{
				_pull = Vector2.Clamp(_pull - motion * (m.Inertia / 100f), new(-22), new(22));
			}
		}
		else
		{
			_pull = _velocity = default;
		}
		_lastGlass = rect;
		if (_pull.LengthSquared() < 0.0001f && _velocity.LengthSquared() < 0.0004f)
		{
			_pull = _velocity = default;
		}
		float speed = m.Speed / 100f;
		bool active = _pull != default || _inSizeMove || _bridge != null
				|| Age(_landAt, speed) < 1.65f || Age(_rollAt, speed) < 0.61f
				|| Age(_birthAt, speed) < 0.37f;
		int fps = q.Fps == 0 ? 240 : q.Fps;
		if (_fullScreen && q.Fullscreen != 0)
		{
			fps = q.Fullscreen == 1 ? 15 : 4;
		}
		if (!active)
		{
			fps = Math.Min(fps, IsMouseOver ? 30 : 12);
		}
		_glassTimer.Interval = TimeSpan.FromMilliseconds(1000.0 / fps);
		RefreshGlass();
		UpdateBridge();
	}

	static bool IsFullscreenAbove(RECT rect)
	{
		nint hwnd = NativeMethods.GetForegroundWindow();
		if (hwnd == 0 || NativeMethods.GetWindowThreadProcessId(hwnd, out uint pid) == 0 || pid == Environment.ProcessId
				|| NativeMethods.GetClassName(hwnd) is "Progman" or "WorkerW")
		{
			return false;
		}
		var monitor = NativeMethods.MonitorFromRect(ref rect, NativeMethods.MONITOR_DEFAULTTONEAREST);
		var info = new MONITORINFO { cbSize = System.Runtime.InteropServices.Marshal.SizeOf<MONITORINFO>() };
		if (!NativeMethods.GetMonitorInfo(monitor, ref info))
		{
			return false;
		}
		var area = info.rcMonitor;
		var r = NativeMethods.GetWindowRect(hwnd);
		return r.Left <= area.Left && r.Top <= area.Top && r.Right >= area.Right && r.Bottom >= area.Bottom;
	}

	Vector4 Neighbor(RECT r)
	{
		Vector4 result = default;
		foreach (var other in _manager.Windows)
		{
			if (other == this || !other.IsVisible || other._autoHidden)
			{
				continue;
			}
			var o = other.GetBounds();
			var d = new Vector2(Math.Max(0, o.Left - r.Right) - Math.Max(0, r.Left - o.Right), Math.Max(0, o.Top - r.Bottom) - Math.Max(0, r.Top - o.Bottom));
			if (d == default)
			{
				d = new Vector2(o.Left + o.Right - r.Left - r.Right, o.Top + o.Bottom - r.Top - r.Bottom);
				if (d == default)
				{
					continue;
				}
				d = Vector2.Normalize(d);
			}
			float factor = 1 - d.Length() / (float)(48 * ScaleFactor);
			if (factor > result.Z)
			{
				result = new Vector4(Vector2.Normalize(d), factor, 0);
			}
		}
		return result;
	}

	static Vector4 ScreenArea(FrameworkElement element)
	{
		if (!element.IsVisible || !element.IsLoaded || element.ActualWidth <= 0 || element.ActualHeight <= 0)
		{
			return default;
		}
		var r = ItemOps.ScreenRect(element);
		return new(Math.Min(r.Left, r.Right), Math.Min(r.Top, r.Bottom), Math.Max(r.Left, r.Right), Math.Max(r.Top, r.Bottom));
	}

	Vector4 ActiveTab()
	{
		if (TabStrip.IsVisible)
		{
			foreach (var item in TabStrip.Items)
			{
				if (item is FenceTab { IsActive: true } && TabStrip.ItemContainerGenerator.ContainerFromItem(item) is FrameworkElement element)
				{
					return ScreenArea(ItemOps.FindChild<Border>(element, "Tab") ?? element);
				}
			}
		}
		return default;
	}

	Vector4 Wave(Vector2 point, long at, int strength)
	{
		float age = Age(at, Material.Speed * 0.01f);
		if (age > 1.6f || strength == 0 || !AnimateGlass || Settings.PrivacyMode || IsLockedAway)
		{
			return default;
		}
		return new Vector4(point, age, strength * 0.012f * MathF.Exp(-age * (1 + Material.Decay * 0.045f)));
	}

	internal static Color IconTintFor(ImageSource icon) => IconTints.GetValue(icon, static key => new(Privacy.ThemeColor(key))).Value;

	internal static Image? VisibleIcon(ListBoxItem container)
	{
		// 展开完整名称后普通内容被隐藏，图标改由展开层的另一个 Image 显示。
		if (container.DataContext is not FenceItem { IsInFlight: false })
		{
			return null;
		}
		if (ItemOps.FindChild<Image>(container, "IconImage") is { IsVisible: true, Opacity: > 0 } normal)
		{
			return normal;
		}
		string name = container.Tag as string == "List" ? "ExpandedListIcon" : "ExpandedIcon";
		return container.Template?.FindName(name, container) is Image { IsVisible: true, Opacity: > 0 } expanded ? expanded : null;
	}

	Vector4 IconSpot(RECT rect)
	{
		_iconColor = default;
		if (IsLockedAway || Settings.PrivacyMode || !IsMouseOver || Material.Glow == 0 || Mouse.DirectlyOver is not DependencyObject source
				|| ItemsControl.ContainerFromElement(ItemsList, source) is not ListBoxItem { DataContext: FenceItem { Icon: { } icon } } container
				|| VisibleIcon(container) is not { } image || Privacy.GetIconsHidden(image))
		{
			return default;
		}
		var r = ItemOps.ScreenRect(image);
		if (r.Width < 1 || !r.IntersectsWith(ItemOps.ScreenRect(ContentHost)))
		{
			return default;
		}
		var c = IconTintFor(icon);
		_iconColor = new Vector4(c.R, c.G, c.B, 255) / 255;
		float size = Math.Max(24 * (float)ScaleFactor, r.Width);
		return new Vector4((r.Left + r.Right) * 0.5f - rect.Left, (r.Top + r.Bottom) * 0.5f - rect.Top, size, Material.Glow * 0.01f);
	}

	public void RefreshGlass()
	{
		if (_deferTabGlass || _backdrop is not GlassBackdrop glass || !IsVisible || _autoHidden || _glassRect.Width <= 0)
		{
			return;
		}
		if ((Settings.PrivacyMode || IsLockedAway) && _manager.Glass.Source != null)
		{
			// 已上锁的隐藏标签重新显示时也必须终止原来的会话。
			_manager.Glass.Stop();
		}
		var r = _glassRect;
		float scale = (float)ScaleFactor;
		var m = Material;
		float speed = m.Speed / 100f;
		var origin = new Vector4(r.Left, r.Top, r.Left, r.Top);
		var title = ScreenArea(TitleBar);
		var tab = ActiveTab();
		Vector4 scroll = default;
		if (_scroller is { IsVisible: true, ScrollableHeight: > 0 } viewer && m.Scroll != 0)
		{
			var bounds = ScreenArea(viewer);
			scroll = new Vector4(bounds.Y - r.Top, bounds.W - r.Top, viewer.VerticalOffset > 0 ? m.Scroll * 0.01f : 0,
					viewer.VerticalOffset < viewer.ScrollableHeight ? m.Scroll * 0.01f : 0);
		}
		float roll = Age(_rollAt, speed);
		float birth = Age(_birthAt, speed);
		var motion = new GlassMotionFrame
		{
			Travel = new(_pull * (m.Deform / 100f), 0, birth < 0.36f ? 0.94f * MathF.Pow(1 - birth / 0.36f, 3) : 0),
			Landing = Wave(_landPoint, _landAt, m.Landing),
			State = new(_glassDrag ? 1 : 0, m.Tab * 0.01f, _fullScreen ? 1 : 0, m.Readability * 0.01f),
			Title = title == default ? default : title - origin,
			Capsule = tab == default || Settings.PrivacyMode ? default : tab - origin,
			Scroll = scroll,
			Icon = IconSpot(r),
			Glow = _iconColor with { W = _darkGlassText ? -1 : 1 },
			Near = _neighbor,
			Elastic = new(_approach, 0, roll < 0.6f ? MathF.Sin(roll * 28) * MathF.Exp(-roll * 6) * m.Elasticity * 0.025f : 0, m.HoverSweep * 0.01f),
		};
		if (!AnimateGlass || Settings.PrivacyMode || IsLockedAway)
		{
			_tabAt = _sweepAt = 0;
			_clicks = default;
		}
		else if (!_clicks.Active(Now, m))
		{
			_clicks = default;
		}
		if (Age(_tabAt, speed) >= 0.25f)
		{
			_previousGlass = null;
		}
		if (!ShowFlight || !_flights.Active(Now))
		{
			_flights = default;
		}
		if (!ShowFlight || !_landings.Active(Now, m))
		{
			_landings = default;
		}
		_hover = !AnimateGlass || Settings.PrivacyMode || IsLockedAway || _fullScreen && Quality.Fullscreen == 2
				? default : _hover.Move(IsMouseOver, Now, m);
		var from = _oldTab == default ? default : _oldTab - origin;
		bool slide = _tabAt != 0 && (tab != default && from != default && m.Tab > 0 || _previousGlass != null);
		glass.Submit(GlassFrameFor(r, motion) with
		{
			Margin = _glassPadding,
			Moving = _inSizeMove,
			// 新标签仍在遮蔽状态时只准备材质，不能和旧标签分别占用取景区。
			Fence = _preparingTab ? 0 : _hwnd,
			Backdrop = glass.Handle,
			TabWindows = CaptureTabWindows(),
			Overlay = ForegroundBelow(glass.Layers),
			Transition = new GlassTransition(slide ? _tabAt : 0, from, IsVerticalRoll, _previousGlass, _sweepAt)
			{
				Clicks = _clicks, Hover = _hover, Flights = _flights, Landings = _landings,
			},
		});
	}

	// WGC 仍排除所有玻璃窗口。只重绘与上层相交的下层可见 WPF 前景块，不读取合成窗口或桌面像素。
	GlassOverlay? ForegroundBelow(GlassLayers? layers)
	{
		if (layers == null || layers.Fence != _hwnd || !_manager.Glass.Sources.Contains(layers.Source, ReferenceEqualityComparer.Instance)
				|| _preparingTab || Settings.PrivacyMode || IsLockedAway)
		{
			_overlay = null;
			return null;
		}
		return PaintForeground(layers);
	}

	GlassOverlay? PaintForeground(GlassLayers layers)
	{
		// 下层只是移动时前景内容不变，渲染线程会按位移沿用，仍按原来的节奏重画。
		if (_overlay is { } previous && Now < previous.Next
				&& (ReferenceEquals(previous.Layers, layers) || previous.Image != null && GlassStackPlan.Moved(previous.Layers, layers)))
		{
			return previous.Image;
		}
		try
		{
			var area = layers.Slices[0].Area;
			foreach (var slice in layers.Slices)
			{
				var r = slice.Area;
				area = new RECT(Math.Min(area.Left, r.Left), Math.Min(area.Top, r.Top), Math.Max(area.Right, r.Right), Math.Max(area.Bottom, r.Bottom));
			}
			// 大块交叠限制到约一兆字节的预乘纹理，不随屏幕分辨率无界增长。
			double ratio = Math.Min(1, Math.Min(2048.0 / Math.Max(area.Width, area.Height), 512 / Math.Sqrt((double)area.Width * area.Height)));
			int width = Math.Max(1, (int)(area.Width * ratio));
			int height = Math.Max(1, (int)(area.Height * ratio));
			if (_overlay == null || !ReferenceEquals(_overlay.Layers, layers))
			{
				_overlay = new OverlayCache(layers, width, height);
			}
			var cache = _overlay;
			cache.Next = Now + Stopwatch.Frequency / 6;
			var visual = new DrawingVisual();
			using (var dc = visual.RenderOpen())
			{
				dc.PushTransform(new ScaleTransform((double)width / area.Width, (double)height / area.Height));
				for (int i = 0; i < layers.Slices.Length; i++)
				{
					var slice = layers.Slices[i];
					var other = _manager.Windows.FirstOrDefault(w => w.Handle == slice.Window);
					if (other == null || other == this || !other.IsVisible || !other.UsesGlass || other.IsLockedAway || other._autoHidden
							|| other._preparingTab || other._deferTabGlass || other.Opacity <= 0 || _glassTabs?.Contains(other) == true)
					{
						return cache.Image = null;
					}
					var bounds = other.GetBounds();
					var visible = other._glassRect.Inflate(-other._glassPadding);
					// 名单公布后下层可能又移动了。大小没变时取同一块内容，不必等它停下。
					var r = slice.Area.Offset(visible.Left - slice.Bounds.Left, visible.Top - slice.Bounds.Top);
					if (visible.Width != slice.Bounds.Width || visible.Height != slice.Bounds.Height
							|| r.Left < visible.Left || r.Right > visible.Right || r.Top < visible.Top || r.Bottom > visible.Bottom)
					{
						return cache.Image = null;
					}
					double scale = other.ScaleFactor;
					var brush = new VisualBrush((Visual)other.Content)
					{
						ViewboxUnits = BrushMappingMode.Absolute,
						Viewbox = new Rect((r.Left - bounds.Left) / scale, (r.Top - bounds.Top) / scale, r.Width / scale, r.Height / scale),
						Stretch = Stretch.Fill,
						Opacity = other.Opacity,
					};
					var target = new Rect(slice.Area.Left - area.Left, slice.Area.Top - area.Top, r.Width, r.Height);
					var covered = CoveredBy(layers.Slices, i, area);
					if (covered == null)
					{
						dc.DrawRectangle(brush, null, target);
					}
					else
					{
						dc.DrawGeometry(brush, null, Geometry.Combine(new RectangleGeometry(target), covered, GeometryCombineMode.Exclude, null));
					}
				}
				dc.Pop();
			}
			cache.Canvas.Clear();
			cache.Canvas.Render(visual);
			cache.Canvas.CopyPixels(cache.Pixels, width * 4, 0);
			if (cache.Image != null && cache.Pixels.AsSpan().SequenceEqual(cache.Image.Image.Pixels))
			{
				return cache.Image;
			}
			var image = new GlassImage(area.Left, area.Top, width, height, (byte[])cache.Pixels.Clone());
			return cache.Image = new GlassOverlay(layers, area, image);
		}
		catch (Exception ex) when (ex is InvalidOperationException or ArgumentException or System.Runtime.InteropServices.COMException)
		{
			Log.Warn("下层分区暂时无法合成，保留原取景", ex);
			if (_overlay != null)
			{
				_overlay.Image = null;
			}
			return null;
		}
	}

	// 三层以上叠放时，夹在中间的玻璃已在自己的画面里折射过更下层的图标和文字。这里按它的轮廓挖空，否则同一段文字会再直接画一遍。
	Geometry? CoveredBy(GlassSlice[] slices, int index, RECT origin)
	{
		Geometry? result = null;
		var lower = slices[index];
		for (int i = index + 1; i < slices.Length; i++)
		{
			var upper = slices[i];
			if (upper.Window == lower.Window || !upper.Area.IntersectsWith(lower.Area)
					|| _manager.Windows.FirstOrDefault(w => w.Handle == upper.Window) is not { } window)
			{
				continue;
			}
			var b = upper.Bounds.Offset(-origin.Left, -origin.Top);
			var r = upper.Area.Offset(-origin.Left, -origin.Top);
			double radius = Math.Min(window.Radius * window.ScaleFactor, Math.Min(b.Width, b.Height) / 2.0);
			var shape = Geometry.Combine(new RectangleGeometry(new Rect(b.Left, b.Top, b.Width, b.Height), radius, radius),
					new RectangleGeometry(new Rect(r.Left, r.Top, r.Width, r.Height)), GeometryCombineMode.Intersect, null);
			result = result == null ? shape : Geometry.Combine(result, shape, GeometryCombineMode.Union, null);
		}
		return result;
	}

	// 液桥只在同屏、相距较近的合法目标间出现，窗口只占两端附近，不干预拖放命中。
	void ConnectGlass(RECT other, bool preview)
	{
		if (!AnimateGlass || !IsVisible || _autoHidden || Material.Fusion == 0 || Settings.PrivacyMode || IsLockedAway)
		{
			return;
		}
		var r = GetBounds();
		if (NativeMethods.MonitorFromRect(ref r, 2) != NativeMethods.MonitorFromRect(ref other, 2))
		{
			BreakGlass();
			return;
		}
		Vector2 a = new((r.Left + r.Right) / 2f, (r.Top + r.Bottom) / 2f);
		Vector2 b = new((other.Left + other.Right) / 2f, (other.Top + other.Bottom) / 2f);
		Vector2 start = Vector2.Clamp(b, new(r.Left, r.Top), new(r.Right, r.Bottom));
		Vector2 end = Vector2.Clamp(a, new(other.Left, other.Top), new(other.Right, other.Bottom));
		float scale = (float)ScaleFactor;
		if (r.IntersectsWith(other))
		{
			var center = (start + end) * 0.5f;
			start = center - new Vector2(22, 0) * scale;
			end = center + new Vector2(22, 0) * scale;
		}
		float length = Vector2.Distance(start, end);
		if (length > 180 * scale)
		{
			BreakGlass();
			return;
		}
		var axis = length > 0.01f ? (end - start) / length : Vector2.UnitX;
		var mid = (start + end) * 0.5f;
		float half = length * 0.5f + 8 * scale;
		var extent = Vector2.Abs(axis) * half + new Vector2(36 * scale);
		_bridgeRect = new RECT((int)(mid.X - extent.X), (int)(mid.Y - extent.Y), (int)(mid.X + extent.X), (int)(mid.Y + extent.Y));
		_bridgeAxis = new Vector4(axis, half, scale * (6 + 12 * Material.Fusion * 0.01f) * (1 - 0.65f * length / (180 * scale)));
		_previewBridge = preview;
		_breakAt = preview ? 0 : Now;
		try
		{
			_bridge ??= new GlassBackdrop(_manager.Glass, ClearBridge);
			UpdateBridge();
			WakeGlass();
		}
		catch (Exception ex)
		{
			Log.Warn("液桥窗口不可用", ex);
			ClearBridge();
		}
	}

	void ClearBridge()
	{
		_bridge?.Dispose();
		_bridge = null;
		_previewBridge = false;
	}

	void BreakGlass()
	{
		if (_previewBridge)
		{
			_previewBridge = false;
			_breakAt = Now;
			WakeGlass();
		}
	}

	void UpdateBridge()
	{
		if (_bridge == null)
		{
			return;
		}
		float progress = _previewBridge ? 0 : Age(_breakAt, Material.Speed * 0.01f) * 3.5f;
		if (progress >= 1 || Settings.PrivacyMode || !AnimateGlass || IsLockedAway)
		{
			ClearBridge();
			return;
		}
		var shape = _bridgeAxis;
		shape.W *= 1 - progress * 1.85f;
		_bridge.Submit(GlassFrameFor(_bridgeRect, new GlassMotionFrame { Link = shape }));
		_bridge.Show(_bridgeRect, (byte)(255 * (1 - progress * progress)));
	}

	public void GlassDetach(RECT original)
	{
		ConnectGlass(original, false);
		BeginGlassBirth();
	}

	public void GlassDelete()
	{
		if (!AnimateGlass || !IsVisible || _autoHidden || Settings.PrivacyMode || IsLockedAway)
		{
			return;
		}
		// 删除后只保留短时的空玻璃轮廓，绝不缓存文件图像和正文。
		GlassBackdrop? ghost = null;
		var manager = _manager;
		var rect = _glassRect;
		var frame = GlassFrameFor(rect, default) with { Margin = _glassPadding };
		float speed = Material.Speed * 0.01f;
		long at = Now;
		var timer = new DispatcherTimer { Interval = TimeSpan.FromMilliseconds(12) };
		void Finish()
		{
			timer.Stop();
			ghost?.Dispose();
			ghost = null;
		}
		try
		{
			ghost = new GlassBackdrop(manager.Glass, Finish);
			timer.Tick += (_, _) =>
			{
				float t = Age(at, speed) * 3.7f;
				if (t >= 1 || manager.Settings.PrivacyMode || ghost == null || manager.FencesHidden)
				{
					Finish();
					return;
				}
				ghost.Submit(frame with { Motion = new GlassMotionFrame { Travel = new(0, 0, 0, t * t) } });
				ghost.Show(rect, (byte)(255 * (1 - t)));
			};
			timer.Start();
		}
		catch (Exception ex)
		{
			Finish();
			Log.Warn("删除时的收缩效果不可用", ex);
		}
	}

	GlassFrame GlassFrameFor(RECT r, GlassMotionFrame motion)
	{
		var m = Material;
		float scale = (float)ScaleFactor;
		return new GlassFrame(r.Left, r.Top, r.Width, r.Height, (float)Radius * scale, scale, m.Refraction * 0.01f, m.Softness, m.Dispersion * 0.01f,
				m.Shine * 0.01f, _pointer.X - r.Left, _pointer.Y - r.Top, 0, _manager.Wallpaper.GlassImages)
		{
			Style = m, Motion = motion, Quality = Quality,
		};
	}
}
