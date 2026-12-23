using System.Globalization;
using System.Windows;
using System.Windows.Automation;
using System.Windows.Controls;
using System.Windows.Documents;
using System.Windows.Input;
using System.Windows.Media;
using System.Windows.Media.Animation;
using MyDesktop.Core;

namespace MyDesktop.Views;

/// <summary>
/// 赞助版「关于」页的卡片（商店版，或用激活码激活过）：产品名、版本和链接，感谢语，赞助编号，背景是谱线纹样。
/// 每次显示出来播一遍动效，总长不到 3 秒：谱线从左往右画出、音符依次落下、最后落下心，再斜着扫过一道柔光；
/// 播完没有任何动画在跑。点图标再扫一次光。系统关闭了动画效果时直接是播完的样子。
/// </summary>
internal partial class SponsorCard : UserControl
{
	internal const double SheenStart = 1.7;
	internal const double SheenSeconds = 1.2;

	// 设计稿里扫光的 cubic-bezier(.3, .1, .2, 1)
	internal static readonly KeySpline SheenEase = new(0.3, 0.1, 0.2, 1);

	public static readonly DependencyProperty VersionProperty = DependencyProperty.Register(nameof(Version), typeof(string), typeof(SponsorCard));

	public static readonly DependencyProperty ThanksLinkProperty = DependencyProperty.Register(nameof(ThanksLink), typeof(string), typeof(SponsorCard));

	public SponsorCard()
	{
		InitializeComponent();
		SetSpaced(NumberLabel, L.SponsorNumberLabel, 1.9);
		ApplyAppearance(SystemTheme.IsDark(), SystemParameters.HighContrast);
		SizeChanged += (_, _) => PlaceScore();
		Links.SizeChanged += (_, _) => PlaceScore();
		ThanksTitle.SizeChanged += (_, _) => PlaceScore();
		IsVisibleChanged += (_, _) =>
		{
			if (IsVisible)
			{
				Play(0);
			}
			else
			{
				Stop();
			}
		};
	}

	public event RoutedEventHandler? WebsiteClick;

	public event RoutedEventHandler? ThanksClick;

	public string Version
	{
		get => (string)GetValue(VersionProperty);
		set => SetValue(VersionProperty, value);
	}

	/// <summary>
	/// 「感谢 N 位用户的帮助」链接的文字。
	/// </summary>
	public string ThanksLink
	{
		get => (string)GetValue(ThanksLinkProperty);
		set => SetValue(ThanksLinkProperty, value);
	}

	/// <summary>
	/// 显示激活码的编号；商店版没有激活码，传 null，右下角整块不显示。
	/// </summary>
	public void ShowNumber(SponsorCodeInfo? info)
	{
		NumberPanel.Visibility = info == null ? Visibility.Collapsed : Visibility.Visible;
		if (info is { } code)
		{
			var number = string.Create(CultureInfo.InvariantCulture, $"{code.Batch}-{code.Serial:D4}");
			SetSpaced(NumberText, number, 2.4);
		}
	}

	/// <summary>
	/// 刚激活时用：从原来那张普通卡片的高度长到自己的高度，卡面先淡入，内容等旧卡片的字淡出后再出现（两张卡的字错开几像素，
	/// 同时显示会有重影），长得差不多了再播动效。
	/// </summary>
	public void GrowFrom(double height)
	{
		if (!SystemParameters.ClientAreaAnimation)
		{
			return;
		}
		UpdateLayout();
		var grow = new DoubleAnimation(height, ActualHeight, TimeSpan.FromSeconds(0.4)) { EasingFunction = new CubicEase { EasingMode = EasingMode.EaseOut } };
		grow.Completed += (_, _) =>
		{
			// 撤掉动画，高度回到按内容自适应
			BeginAnimation(HeightProperty, null);
			Face.BeginAnimation(OpacityProperty, null);
			Body.BeginAnimation(OpacityProperty, null);
		};
		BeginAnimation(HeightProperty, grow);
		Face.BeginAnimation(OpacityProperty, new DoubleAnimation(0, 1, TimeSpan.FromSeconds(0.2)));
		Body.BeginAnimation(OpacityProperty, new DoubleAnimationUsingKeyFrames
		{
			KeyFrames =
			{
				new DiscreteDoubleKeyFrame(0, KeyTime.FromTimeSpan(TimeSpan.Zero)),
				new DiscreteDoubleKeyFrame(0, KeyTime.FromTimeSpan(TimeSpan.FromSeconds(0.12))),
				new LinearDoubleKeyFrame(1, KeyTime.FromTimeSpan(TimeSpan.FromSeconds(0.36))),
			},
		});
		Play(0.25);
	}

	/// <summary>
	/// 按深浅色和高对比度换配色。卡片本身一直是深色，只有投影分深浅；高对比度主题下用系统颜色，不画纹样。
	/// </summary>
	public void ApplyAppearance(bool dark, bool highContrast)
	{
		Face.SetAppearance(dark, highContrast);
		Score.Visibility = highContrast ? Visibility.Collapsed : Visibility.Visible;
		var white = Colors.White;
		var gold = Color.FromRgb(0xF0, 0xD9, 0xAC);
		SetBrush("CardText", Solid(white, 1), SystemColors.WindowTextBrush);
		SetBrush("CardTextSoft", Solid(white, 0.62), SystemColors.WindowTextBrush);
		SetBrush("CardNote", Solid(white, 0.76), SystemColors.WindowTextBrush);
		SetBrush("CardGold", Solid(gold, 1), SystemColors.HotTrackBrush);
		SetBrush("CardLabel", Solid(gold, 0.66), SystemColors.WindowTextBrush);
		SetBrush("CardBadgeFill", Solid(gold, 0.08), Brushes.Transparent);
		SetBrush("CardBadgeEdge", Solid(gold, 0.55), SystemColors.HotTrackBrush);
		// 设计稿里大字的渐变铺满整块感谢语的宽度（约 416），编号的铺满编号（约 90）
		SetBrush("CardTitle", Champagne(416, 36), SystemColors.WindowTextBrush);
		SetBrush("CardNumber", Champagne(90, 8), SystemColors.WindowTextBrush);

		void SetBrush(string key, Brush brush, Brush system) => Resources[key] = highContrast ? system : brush;
	}

	static SolidColorBrush Solid(Color color, double opacity)
	{
		var brush = new SolidColorBrush(Color.FromArgb((byte)Math.Round(opacity * 255), color.R, color.G, color.B));
		brush.Freeze();
		return brush;
	}

	/// <summary>
	/// 香槟金的文字渐变，按文字块自己的坐标铺：分段的文字用相对坐标的话，每一段会各自重新渐变一遍。
	/// </summary>
	static LinearGradientBrush Champagne(double width, double height)
	{
		var brush = new LinearGradientBrush(new GradientStopCollection
		{
			new(Color.FromRgb(0xFF, 0xF6, 0xE2), 0),
			new(Color.FromRgb(0xEC, 0xCB, 0x90), 0.55),
			new(Color.FromRgb(0xFF, 0xF0, 0xD0), 1),
		}, new Point(0, 0), new Point(width, height))
		{
			MappingMode = BrushMappingMode.Absolute,
		};
		brush.Freeze();
		return brush;
	}

	/// <summary>
	/// 把字距加宽 tracking：WPF 没有字距属性，在字之间插入小字号的不换行空格，按字体里空格的宽度算出字号。
	/// </summary>
	static void SetSpaced(TextBlock block, string text, double tracking)
	{
		var typeface = new Typeface(block.FontFamily, block.FontStyle, block.FontWeight, block.FontStretch);
		var space = new FormattedText("\u00A0", CultureInfo.InvariantCulture, FlowDirection.LeftToRight, typeface, 100, Brushes.Black, 1);
		double size = tracking * 100 / space.WidthIncludingTrailingWhitespace;
		block.Inlines.Clear();
		for (int i = 0; i < text.Length; i++)
		{
			if (i > 0)
			{
				block.Inlines.Add(new Run("\u00A0") { FontSize = size });
			}
			block.Inlines.Add(new Run(text[i].ToString()));
		}
		AutomationProperties.SetName(block, text);
	}

	/// <summary>
	/// 告诉纹样左上角的文字和感谢语占到哪里，谱线从它们中间和右边绕开。
	/// </summary>
	void PlaceScore()
	{
		Score.HeaderCorner = Links.TranslatePoint(new Point(Links.ActualWidth, Links.ActualHeight), Score);
		Score.TitleCorner = ThanksTitle.TranslatePoint(new Point(ThanksTitle.ActualWidth, 0), Score);
	}

	void Play(double delay)
	{
		Stop();
		if (!SystemParameters.ClientAreaAnimation)
		{
			return;
		}
		// 时间在 Played 里走，每一段的快慢由 SponsorCardScore 按时刻算
		Animate(SponsorCardScore.PlayedProperty, delay, SponsorCardScore.PlayedSeconds, new LinearDoubleKeyFrame(SponsorCardScore.PlayedSeconds));
		Shine(delay + SheenStart);
	}

	void Shine(double delay) => Animate(SponsorCardScore.SweepProperty, delay, SheenSeconds, new SplineDoubleKeyFrame(1) { KeySpline = SheenEase });

	/// <summary>
	/// 停在 0 等 delay 秒，再用 seconds 秒走到 last 的值。
	/// </summary>
	void Animate(DependencyProperty property, double delay, double seconds, DoubleKeyFrame last)
	{
		var animation = new DoubleAnimationUsingKeyFrames { FillBehavior = FillBehavior.Stop };
		animation.KeyFrames.Add(new DiscreteDoubleKeyFrame(0, KeyTime.FromTimeSpan(TimeSpan.Zero)));
		animation.KeyFrames.Add(new DiscreteDoubleKeyFrame(0, KeyTime.FromTimeSpan(TimeSpan.FromSeconds(delay))));
		last.KeyTime = KeyTime.FromTimeSpan(TimeSpan.FromSeconds(delay + seconds));
		animation.KeyFrames.Add(last);
		animation.Completed += (_, _) =>
		{
			// 播完撤掉。连点图标时，前一次的结束不能撤掉还在走的这一次
			if ((double)Score.GetValue(property) >= last.Value)
			{
				Score.BeginAnimation(property, null);
			}
		};
		Score.BeginAnimation(property, animation);
	}

	/// <summary>
	/// 撤掉动画，回到播完的样子。
	/// </summary>
	void Stop()
	{
		Score.BeginAnimation(SponsorCardScore.PlayedProperty, null);
		Score.BeginAnimation(SponsorCardScore.SweepProperty, null);
	}

	void Icon_MouseLeftButtonUp(object sender, MouseButtonEventArgs e)
	{
		if (SystemParameters.ClientAreaAnimation)
		{
			Shine(0);
		}
	}

	void Website_Click(object sender, RoutedEventArgs e) => WebsiteClick?.Invoke(this, e);

	void Thanks_Click(object sender, RoutedEventArgs e) => ThanksClick?.Invoke(this, e);
}
