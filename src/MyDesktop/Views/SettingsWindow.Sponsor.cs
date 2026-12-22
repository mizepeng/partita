using System.Runtime.InteropServices;
using System.Windows;
using System.Windows.Controls;
using System.Windows.Input;
using System.Windows.Media;
using System.Windows.Media.Animation;
using System.Windows.Media.Effects;
using System.Windows.Media.Imaging;
using System.Windows.Threading;
using MyDesktop.Core;

namespace MyDesktop.Views;

/// <summary>
/// 赞助版（商店版，或用激活码激活过）「关于」页的感谢特效，照定稿的演示页（sponsor-thanks-demo.html）做：
/// 「♥ 赞助版」徽章、图标下的柔光、彩虹字「♥ 感谢你的赞助」和感谢语（不署名）、卡片的彩虹描边。
/// 每次打开「关于」页播一次约 3 秒的动画，之后描边约 8 秒一圈慢慢转，只在「关于」页显示时转（切走、最小化、关闭都停）；
/// 点图标再放一次光点；系统关闭了动画效果时只显示停住后的样子。
/// 设置窗口是普通窗口，不涉及透明窗口的内存问题；播完时记一次内存，排查占用时对照。
/// </summary>
internal partial class SettingsWindow
{
	// CSS 的 ease-out、ease-in-out 和演示页里的两条自定义曲线，每段关键帧各用一次（同 CSS 关键帧动画）
	static readonly KeySpline EaseOut = FrozenSpline(0, 0, 0.58, 1);
	static readonly KeySpline EaseInOut = FrozenSpline(0.42, 0, 0.58, 1);
	static readonly KeySpline RingIn = FrozenSpline(0.3, 0.6, 0.3, 1);
	static readonly KeySpline DrawLine = FrozenSpline(0.3, 0.7, 0.2, 1);

	/// <summary>
	/// 彩虹描边的圆锥渐变（WPF 没有圆锥渐变，预先画成位图）：从正上方起顺时针一圈。
	/// </summary>
	static readonly Lazy<BitmapSource> ConicGradient = new(CreateConicGradient);

	/// <summary>
	/// 图标四周留给柔光的宽度，同 XAML 里 SponsorGlow 的负边距。
	/// </summary>
	const double GlowPad = 20;

	/// <summary>
	/// 图标下的柔光，深浅色共用一张，浓淡由 SponsorGlow 的不透明度控制。
	/// </summary>
	static readonly Lazy<BitmapSource> IconGlow = new(CreateIconGlow);

	RotateTransform? _ringRotation;
	ImageBrush? _ringBrush;
	// 描边平时的不透明度：深色 0.6、浅色 0.85
	double _ringOpacity;
	// 柔光平时的不透明度
	double _glowOpacity;
	bool _ringFlowing;
	// 开场动画里排着的光点、星点、收尾
	readonly List<DispatcherTimer> _thanksTimers = [];
	// 开场动画加在哪些属性上，播完或中断时一并撤掉，露出和最后一帧一样的基础值
	readonly List<(IAnimatable Target, DependencyProperty Property)> _thanksAnimations = [];
	// 感谢特效已经接好（只接一次）：之后系统切换深浅色时跟着换配色
	bool _sponsorThanksReady;

	/// <summary>
	/// 已是赞助版时打开感谢特效、收起「支持作者」；否则显示「支持作者」和「关于」页的激活卡片，等用户激活。
	/// </summary>
	void InitSponsor()
	{
		if (Sponsor.IsActive)
		{
			ActivateCard.Visibility = Visibility.Collapsed;
			ShowSponsorActive();
			return;
		}
		SupportAuthorButton.Visibility = Visibility.Visible;
		ActivateCard.Visibility = Visibility.Visible;
		SponsorLicense.Changed += OnSponsorLicenseChanged;
		Closed += (_, _) => SponsorLicense.Changed -= OnSponsorLicenseChanged;
	}

	void ShowSponsorActive()
	{
		SupportAuthorButton.Visibility = Visibility.Collapsed;
		if (SponsorLicense.Current is { } info)
		{
			SponsorActivatedText.Text = L.SponsorActivatedLabel(info.Batch, info.Serial);
			SponsorActivatedText.Visibility = Visibility.Visible;
		}
		if (!_sponsorThanksReady)
		{
			_sponsorThanksReady = true;
			InitSponsorThanks();
		}
	}

	/// <summary>
	/// 刚激活：「支持作者」收起，感谢特效接上并马上播一遍。激活卡片留到窗口关闭，只收起输入框、显示激活成功，下次打开就不再显示。
	/// </summary>
	void OnSponsorLicenseChanged()
	{
		if (SponsorLicense.Current == null)
		{
			return;
		}
		SponsorLicense.Changed -= OnSponsorLicenseChanged;
		ActivateInputPanel.Visibility = Visibility.Collapsed;
		ShowActivateStatus(L.SponsorActivated, error: false);
		ShowSponsorActive();
		if (AboutPage.IsVisible)
		{
			PlayThanks();
		}
	}

	void Activate_Click(object sender, RoutedEventArgs e) => TryActivate();

	/// <summary>
	/// 回车直接激活；Shift+回车照常换行。
	/// </summary>
	void ActivateCodeBox_PreviewKeyDown(object sender, KeyEventArgs e)
	{
		if (e.Key == Key.Enter && (Keyboard.Modifiers & ModifierKeys.Shift) == 0)
		{
			e.Handled = true;
			TryActivate();
		}
	}

	void ActivateCodeBox_TextChanged(object sender, TextChangedEventArgs e)
	{
		bool empty = string.IsNullOrWhiteSpace(ActivateCodeBox.Text);
		ActivateCodePlaceholder.Visibility = ActivateCodeBox.Text.Length == 0 ? Visibility.Visible : Visibility.Collapsed;
		ActivateButton.IsEnabled = !empty;
		// 改了输入就收起上一次的提示，免得对着新内容显示旧的错误
		ActivateStatusText.Visibility = Visibility.Collapsed;
	}

	void TryActivate()
	{
		var text = ActivateCodeBox.Text;
		if (string.IsNullOrWhiteSpace(text))
		{
			return;
		}
		var result = SponsorLicense.Activate(text);
		if (result.Status == SponsorCodeStatus.Valid && result.SaveError == null)
		{
			// 成功时由 SponsorLicense.Changed 收起输入框、播放感谢特效
			return;
		}
		var message = result.SaveError is { } reason ? L.SponsorSaveFailed(reason) : result.Status switch
		{
			SponsorCodeStatus.Valid => L.SponsorActivated,
			SponsorCodeStatus.Empty => L.SponsorCodeIncomplete,
			SponsorCodeStatus.Incomplete => L.SponsorCodeIncomplete,
			SponsorCodeStatus.TooLong => L.SponsorCodeTooLong,
			SponsorCodeStatus.InvalidCharacters => L.SponsorCodeInvalidCharacters,
			SponsorCodeStatus.Invalid => L.SponsorCodeInvalid,
			SponsorCodeStatus.Revoked => L.SponsorCodeRevoked,
		};
		ShowActivateStatus(message, error: true);
	}

	void ShowActivateStatus(string message, bool error)
	{
		ActivateStatusText.Text = message;
		if (error)
		{
			ActivateStatusText.SetResourceReference(TextBlock.ForegroundProperty, "SystemFillColorCriticalBrush");
		}
		else
		{
			ActivateStatusText.ClearValue(TextBlock.ForegroundProperty);
		}
		ActivateStatusText.Visibility = Visibility.Visible;
	}

	void BuySponsor_Click(object sender, RoutedEventArgs e) => Sponsor.OpenPage();

	void SupportAuthor_Click(object sender, RoutedEventArgs e) => Sponsor.OpenPage();

	void InitSponsorThanks()
	{
		foreach (var element in new UIElement[] { SponsorGlow, SponsorBadge, SponsorThanksPanel, SponsorRing, SponsorSparkles })
		{
			element.Visibility = Visibility.Visible;
		}
		SponsorGlow.Source = IconGlow.Value;
		_ringRotation = new RotateTransform();
		_ringBrush = new ImageBrush(ConicGradient.Value)
		{
			Stretch = Stretch.Fill,
			ViewportUnits = BrushMappingMode.Absolute,
			Transform = _ringRotation,
		};
		SponsorRing.BorderBrush = _ringBrush;
		SponsorRing.SizeChanged += (_, e) => PlaceRingBrush(e.NewSize);
		ApplySponsorTheme(SystemTheme.IsDark());
		AboutIcon.Cursor = Cursors.Hand;
		AboutIcon.MouseLeftButtonUp += AboutIcon_MouseLeftButtonUp;
		AboutPage.IsVisibleChanged += (_, _) =>
		{
			if (AboutPage.IsVisible)
			{
				PlayThanks();
			}
			else
			{
				StopThanks();
			}
		};
		// 最小化时停下描边，还原后接着转，不重播开场
		StateChanged += (_, _) =>
		{
			if (WindowState == WindowState.Minimized)
			{
				StopThanks();
			}
			else if (AboutPage.IsVisible && !_ringFlowing && SystemParameters.ClientAreaAnimation)
			{
				StartRingFlow();
			}
		};
		// 一直重复的描边动画不随窗口关闭而停，不撤掉的话动画时钟会一直空转
		Closed += (_, _) => StopThanks();
	}

	/// <summary>
	/// 按系统深浅色设置柔光、彩虹字、描边和光点的配色（彩虹字、描边和光点同演示页）。
	/// </summary>
	void ApplySponsorTheme(bool dark)
	{
		_glowOpacity = dark ? 0.5 : 0.35;
		SponsorGlow.Opacity = _glowOpacity;
		uint[] rainbow = dark
				? [0xFF8AB8, 0xFFC27A, 0xFFE98A, 0x8AFFC8, 0x8AD4FF, 0xC79AFF, 0xFF8AB8]
				: [0xE2407E, 0xE57A12, 0xC49A00, 0x14A86A, 0x1A8AD8, 0x8A4FE0, 0xE2407E];
		SponsorRainbowText.GradientStops = new GradientStopCollection(rainbow.Select((rgb, i) =>
				new GradientStop(Color.FromRgb((byte)(rgb >> 16), (byte)(rgb >> 8), (byte)rgb), i / (rainbow.Length - 1.0))));
		_ringOpacity = dark ? 0.6 : 0.85;
		SponsorRing.Opacity = _ringOpacity;
		SponsorSparkles.Dark = dark;
	}

	/// <summary>
	/// 系统切换深浅色时（WM_SETTINGCHANGE 的 ImmersiveColorSet）跟着换配色。
	/// </summary>
	void OnSponsorSettingChange(IntPtr lParam)
	{
		if (lParam != IntPtr.Zero && Marshal.PtrToStringUni(lParam) == "ImmersiveColorSet")
		{
			ApplySponsorTheme(SystemTheme.IsDark());
		}
	}

	/// <summary>
	/// 圆锥渐变位图铺成以卡片中心为圆心、半对角线为半径的正方形，转到任何角度都盖满描边。
	/// </summary>
	void PlaceRingBrush(Size size)
	{
		double cx = size.Width / 2;
		double cy = size.Height / 2;
		double r = Math.Sqrt(size.Width * size.Width + size.Height * size.Height) / 2;
		_ringBrush!.Viewport = new Rect(cx - r, cy - r, r * 2, r * 2);
		_ringRotation!.CenterX = cx;
		_ringRotation.CenterY = cy;
	}

	/// <summary>
	/// 打开「关于」页：从头播一遍开场动画（时间、曲线同演示页）。
	/// </summary>
	void PlayThanks()
	{
		StopThanks();
		if (!SystemParameters.ClientAreaAnimation)
		{
			return;
		}
		// 0～1.4 秒：图标一弹，柔光跟着亮一下再慢慢落回平时的浓淡，光点从图标处散开。放大到 1.1 倍也碰不到卡片描边
		Animate(SponsorGlow, OpacityProperty, 0.1, 1.3, EaseInOut, (0, 0), (0.3, 0.8), (1, _glowOpacity));
		AnimateScale((ScaleTransform)SponsorGlow.RenderTransform, 0.1, 1.3, EaseInOut, (0, 0.85), (0.3, 1.1), (1, 1));
		AnimateScale((ScaleTransform)AboutIconImage.RenderTransform, 0.08, 0.7, EaseOut, (0, 1), (0.22, 0.86), (0.55, 1.14), (0.78, 0.97), (1, 1));
		After(0.12, () => SponsorSparkles.Burst(IconCenter()));
		// 0.25～2.85 秒：描边亮起、快速转一圈后放慢，之后一直慢慢转；徽章弹出
		Animate(SponsorRing, OpacityProperty, 0.25, 2.6, RingIn, (0, 0), (0.18, 1), (1, _ringOpacity));
		// 转角不记进开场动画：2.85 秒时由慢转接替，收尾撤开场动画时不能把慢转一起撤掉
		var ringIn = Keyframes(0.25, 2.6, RingIn, (0, 0), (1, 360));
		ringIn.Freeze();
		_ringRotation!.BeginAnimation(RotateTransform.AngleProperty, ringIn);
		After(2.85, StartRingFlow);
		Animate(SponsorBadge, OpacityProperty, 0.55, 0.5, EaseOut, (0, 0), (0.6, 1), (1, 1));
		AnimateScale((ScaleTransform)SponsorBadge.RenderTransform, 0.55, 0.5, EaseOut, (0, 0.4), (0.6, 1.15), (1, 1));
		// 0.8～3.45 秒：分隔线划出，标题浮现、彩虹字扫过一道光、爱心跳两下，感谢语浮现
		Animate((ScaleTransform)SponsorDivider.RenderTransform, ScaleTransform.ScaleXProperty, 0.8, 0.7, DrawLine, (0, 0), (1, 1));
		FadeUp(SponsorTitle, 1, 0.5);
		Animate((TranslateTransform)SponsorRainbowText.RelativeTransform, TranslateTransform.XProperty, 1.05, 2.4, EaseInOut, (0, 0), (1, 2));
		AnimateScale((ScaleTransform)SponsorHeart.RenderTransform, 1.2, 1.1, EaseInOut, (0, 1), (0.2, 1.35), (0.4, 1), (0.6, 1.35), (1, 1));
		FadeUp(SponsorNote, 1.45, 0.6);
		// 1.6～3.6 秒：卡片四周再闪几颗星点
		foreach (double at in new[] { 1.6, 2.1, 2.6 })
		{
			After(at, () => SponsorSparkles.Twinkle(CardBounds(), 5));
		}
		After(3.7, FinishThanks);
	}

	/// <summary>
	/// 开场播完：撤掉开场动画（基础值就是最后一帧的样子），只留描边慢转；记一次内存。
	/// </summary>
	void FinishThanks()
	{
		StopTimers();
		ClearThanksAnimations();
		_manager.LogMemory("赞助版感谢特效播完");
	}

	/// <summary>
	/// 离开「关于」页、最小化、关闭：停掉所有动画和光点，描边停在当前角度，还原后从这里接着转。
	/// </summary>
	void StopThanks()
	{
		StopTimers();
		ClearThanksAnimations();
		SponsorSparkles.Clear();
		double angle = _ringRotation!.Angle % 360;
		_ringRotation.BeginAnimation(RotateTransform.AngleProperty, null);
		_ringRotation.Angle = angle;
		_ringFlowing = false;
	}

	/// <summary>
	/// 描边约 8 秒一圈一直转。转得很慢，30 帧就够顺，关了硬件加速时也少画一半。
	/// </summary>
	void StartRingFlow()
	{
		double from = _ringRotation!.Angle % 360;
		var flow = new DoubleAnimation(from, from + 360, TimeSpan.FromSeconds(8)) { RepeatBehavior = RepeatBehavior.Forever };
		Timeline.SetDesiredFrameRate(flow, 30);
		flow.Freeze();
		_ringRotation.BeginAnimation(RotateTransform.AngleProperty, flow);
		_ringFlowing = true;
	}

	/// <summary>
	/// 点图标：图标再弹一下、再放一次光点。
	/// </summary>
	void AboutIcon_MouseLeftButtonUp(object sender, MouseButtonEventArgs e)
	{
		if (!SystemParameters.ClientAreaAnimation)
		{
			return;
		}
		// 播完回到基础值 1，不用停在最后一帧
		var pop = Keyframes(0, 0.6, EaseOut, (0, 1), (0.22, 0.86), (0.55, 1.14), (1, 1));
		pop.FillBehavior = FillBehavior.Stop;
		pop.Freeze();
		var icon = (ScaleTransform)AboutIconImage.RenderTransform;
		icon.BeginAnimation(ScaleTransform.ScaleXProperty, pop);
		icon.BeginAnimation(ScaleTransform.ScaleYProperty, pop);
		SponsorSparkles.Burst(IconCenter());
	}

	Point IconCenter() => AboutIcon.TranslatePoint(new Point(AboutIcon.ActualWidth / 2, AboutIcon.ActualHeight / 2), SponsorSparkles);

	Rect CardBounds() => AboutCard.TransformToVisual(SponsorSparkles).TransformBounds(new Rect(AboutCard.RenderSize));

	void FadeUp(UIElement element, double delay, double duration)
	{
		Animate(element, OpacityProperty, delay, duration, EaseOut, (0, 0), (1, 1));
		Animate((TranslateTransform)element.RenderTransform, TranslateTransform.YProperty, delay, duration, EaseOut, (0, 8), (1, 0));
	}

	void AnimateScale(ScaleTransform target, double delay, double duration, KeySpline spline, params (double At, double Value)[] frames)
	{
		var animation = Keyframes(delay, duration, spline, frames);
		Begin(target, ScaleTransform.ScaleXProperty, animation);
		Begin(target, ScaleTransform.ScaleYProperty, animation);
	}

	void Animate(IAnimatable target, DependencyProperty property, double delay, double duration, KeySpline spline, params (double At, double Value)[] frames)
			=> Begin(target, property, Keyframes(delay, duration, spline, frames));

	void Begin(IAnimatable target, DependencyProperty property, AnimationTimeline animation)
	{
		animation.Freeze();
		target.BeginAnimation(property, animation);
		_thanksAnimations.Add((target, property));
	}

	void ClearThanksAnimations()
	{
		foreach (var (target, property) in _thanksAnimations)
		{
			target.BeginAnimation(property, null);
		}
		_thanksAnimations.Clear();
	}

	void After(double seconds, Action action)
	{
		var timer = new DispatcherTimer(DispatcherPriority.Normal) { Interval = TimeSpan.FromSeconds(seconds) };
		timer.Tick += (_, _) =>
		{
			timer.Stop();
			_thanksTimers.Remove(timer);
			action();
		};
		_thanksTimers.Add(timer);
		timer.Start();
	}

	void StopTimers()
	{
		foreach (var timer in _thanksTimers)
		{
			timer.Stop();
		}
		_thanksTimers.Clear();
	}

	/// <summary>
	/// 照 CSS 关键帧动画生成：延迟期间停在第一帧（animation-fill-mode: both），之后每段按同一条曲线缓动，播完停在最后一帧。
	/// frames 的时刻是占 duration 的比例。
	/// </summary>
	static DoubleAnimationUsingKeyFrames Keyframes(double delay, double duration, KeySpline spline, params (double At, double Value)[] frames)
	{
		var animation = new DoubleAnimationUsingKeyFrames { Duration = TimeSpan.FromSeconds(delay + duration) };
		animation.KeyFrames.Add(new DiscreteDoubleKeyFrame(frames[0].Value, KeyTime.FromTimeSpan(TimeSpan.Zero)));
		animation.KeyFrames.Add(new LinearDoubleKeyFrame(frames[0].Value, KeyTime.FromTimeSpan(TimeSpan.FromSeconds(delay))));
		foreach (var (at, value) in frames.Skip(1))
		{
			animation.KeyFrames.Add(new SplineDoubleKeyFrame(value, KeyTime.FromTimeSpan(TimeSpan.FromSeconds(delay + at * duration)), spline));
		}
		return animation;
	}

	/// <summary>
	/// 图标下的柔光：和图标同样大小、同样圆角的方块，取图标左上到右下的蓝紫色，模糊后画成位图。
	/// 描边一直在转，卡片跟着每秒重画 30 次，把 BlurEffect 直接加在元素上就要每帧重算模糊，所以只在这里算一次。
	/// 按两倍大小画，画面本来就是糊的，更高的缩放比例下放大也看不出来。
	/// </summary>
	static BitmapSource CreateIconGlow()
	{
		const int scale = 2;
		// app.png 是 256 的画布，图形占中间 232，圆角约 52；这里换算到「关于」页的 56
		const double icon = 56;
		const double shape = icon * 232 / 256;
		const double side = icon + GlowPad * 2;
		var glow = new Border
		{
			Width = shape,
			Height = shape,
			CornerRadius = new CornerRadius(icon * 52 / 256),
			Background = Frozen(new LinearGradientBrush(Color.FromRgb(0x6D, 0x93, 0xFF), Color.FromRgb(0x92, 0x61, 0xFF), new Point(0, 0), new Point(1, 1))),
			Effect = new BlurEffect { Radius = 16, KernelType = KernelType.Gaussian },
		};
		var host = new Grid { Width = side, Height = side, Children = { glow } };
		host.Measure(new Size(side, side));
		host.Arrange(new Rect(0, 0, side, side));
		var bitmap = new RenderTargetBitmap((int)side * scale, (int)side * scale, 96 * scale, 96 * scale, PixelFormats.Pbgra32);
		bitmap.Render(host);
		bitmap.Freeze();
		return bitmap;
	}

	static BitmapSource CreateConicGradient()
	{
		const int size = 256;
		uint[] stops = [0xFF6B9D, 0xFFB86B, 0xFFE66B, 0x6BFFB8, 0x6BC8FF, 0xB86BFF, 0xFF6B9D];
		var pixels = new int[size * size];
		for (int y = 0; y < size; y++)
		{
			for (int x = 0; x < size; x++)
			{
				// 从正上方起顺时针转过的圈数（屏幕坐标 y 向下）
				double turn = Math.Atan2(x + 0.5 - size / 2.0, size / 2.0 - y - 0.5) / (Math.PI * 2);
				if (turn < 0)
				{
					turn += 1;
				}
				double position = turn * (stops.Length - 1);
				int i = Math.Min((int)position, stops.Length - 2);
				double f = position - i;
				pixels[y * size + x] = (int)(0xFF000000 | Lerp(stops[i], stops[i + 1], f, 16) | Lerp(stops[i], stops[i + 1], f, 8) | Lerp(stops[i], stops[i + 1], f, 0));
			}
		}
		var bitmap = BitmapSource.Create(size, size, 96, 96, PixelFormats.Bgr32, null, pixels, size * 4);
		bitmap.Freeze();
		return bitmap;
	}

	/// <summary>
	/// 两个 0xRRGGBB 颜色在某个通道（按位移区分）上按 f 插值，结果放回原来的位置。
	/// </summary>
	static uint Lerp(uint a, uint b, double f, int shift)
	{
		double from = (a >> shift) & 0xFF;
		double to = (b >> shift) & 0xFF;
		return (uint)Math.Round(from + (to - from) * f) << shift;
	}

	static KeySpline FrozenSpline(double x1, double y1, double x2, double y2)
	{
		var spline = new KeySpline(x1, y1, x2, y2);
		spline.Freeze();
		return spline;
	}

	static T Frozen<T>(T freezable) where T : Freezable
	{
		freezable.Freeze();
		return freezable;
	}
}
