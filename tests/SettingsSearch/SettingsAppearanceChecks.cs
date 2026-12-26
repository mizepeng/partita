using System.Reflection;
using System.Windows;
using System.Windows.Controls;
using System.Windows.Controls.Primitives;
using System.Windows.Input;
using System.Windows.Interop;
using System.Windows.Media;
using System.Windows.Media.Imaging;
using System.Windows.Threading;
using MyDesktop.Core;
using MyDesktop.Models;
using MyDesktop.Native;
using MyDesktop.Services;
using static MyDesktop.Native.NativeMethods;

namespace MyDesktop.Views;

internal partial class PasswordDialog
{
	// 只在非输入桌面显示空表单。跳过产品中会强制切换系统前台的操作。
	internal static PasswordDialog Sample(FenceManager manager, bool current, bool askNew)
	{
		var dialog = Create(askNew ? current ? L.ChangeFencePasswordTitle : L.SetFencePasswordTitle : L.ClearFencePasswordTitle,
				askNew ? L.FencePasswordBackup : L.ClearFencePasswordMessage(true), current ? "test-only" : null, askNew);
		dialog.Loaded -= dialog.FocusPassword;
		dialog.ShowActivated = false;
		manager.SettingsAppearance.Attach(dialog);
		return dialog;
	}
}

internal partial class SettingsWindow
{
	static PasswordDialog CreateTestPassword(FenceManager manager) => PasswordDialog.Sample(manager, true, true);

	// 沿用设置搜索的私有桌面。只给测试管理器注入色块，禁止读取真实壁纸或启动取景。
	internal async Task<string> CheckSettingsAppearance(string output, string lang)
	{
		int count = 0;
		void Check(bool ok, string label)
		{
			if (!ok)
			{
				throw new InvalidOperationException(label);
			}
			count++;
		}

		static FieldInfo Field(object obj, string name) => obj.GetType().GetField(name, BindingFlags.Instance | BindingFlags.NonPublic)!;
		static nint Handle(Window window) => new WindowInteropHelper(window).Handle;
		static Color BrushColor(Window window, string key) => ((SolidColorBrush)window.Resources[key]).Color;
		static double Radius(Window window) => ((CornerRadius)window.Resources["SettingsRadius"]).TopLeft;
		static Button Caption(Window window, string name) => (Button)window.Template.FindName(name, window);

		// 非输入桌面没有真实鼠标，直接改只读的悬停属性来触发模板。
		var mouseOver = (DependencyPropertyKey)typeof(UIElement).GetField("IsMouseOverPropertyKey", BindingFlags.Static | BindingFlags.NonPublic)!.GetValue(null)!;
		void CheckClose(Window window, Color fill, Color ink, string label, string? snapshot = null)
		{
			var close = Caption(window, "Close");
			var minimize = Caption(window, "Minimize");
			var idle = close.Foreground;
			static Brush Face(Button button) => ((Border)button.Template.FindName("Face", button)).Background;
			close.SetValue(mouseOver, true);
			minimize.SetValue(mouseOver, true);
			Check(Face(close) is SolidColorBrush red && red.Color == fill && ((SolidColorBrush)close.Foreground).Color == ink, "关闭按钮悬停 " + label);
			// 固定尺寸的对话框不显示最小化，模板还没有展开
			Check(!minimize.IsVisible || Face(minimize) == window.TryFindResource("SubtleFillColorSecondaryBrush"), "其他标题栏按钮仍为淡色悬停 " + label);
			minimize.ClearValue(mouseOver);
			if (snapshot != null)
			{
				Snapshot(window, snapshot, 2);
			}
			close.ClearValue(mouseOver);
			Check(Face(close) == Brushes.Transparent && close.Foreground == idle, "关闭按钮移开后复原 " + label);
		}

		void Snapshot(Window window, string name, double scale = 1)
		{
			window.UpdateLayout();
			var bitmap = new RenderTargetBitmap((int)Math.Ceiling(window.ActualWidth * scale), (int)Math.Ceiling(window.ActualHeight * scale),
					96 * scale, 96 * scale, PixelFormats.Pbgra32);
			bitmap.Render((Visual)VisualTreeHelper.GetChild(window, 0));
			var png = new PngBitmapEncoder();
			png.Frames.Add(BitmapFrame.Create(bitmap));
			using var file = File.Create(Path.Combine(output, $"{lang}-{name}.png"));
			png.Save(file);
		}

		var wallpaper = _manager.Wallpaper;
		Field(wallpaper, "_refreshing").SetValue(wallpaper, true);
		((DispatcherTimer)Field(wallpaper, "_checkTimer").GetValue(wallpaper)!).Interval = TimeSpan.FromHours(1);
		var service = _manager.SettingsAppearance;
		var renderer = (GlassRenderer)Field(service, "_glass").GetValue(service)!;
		var json = Path.Combine(AppPaths.DataDir, "old.json");
		AppSettings Read(string fields)
		{
			File.WriteAllText(json, "{\"Fences\":[]," + fields + "}");
			return SettingsStore.ReadFrom(json);
		}
		var old = Read("\"DefaultBackground\":\"Blur\",\"DefaultGlass\":true");
		Check(!old.SettingsFollowsAppearance && old.SettingsBackground == null && old.SettingsEffect() == null, "旧配置缺少开关时使用系统默认");
		old.SettingsFollowsAppearance = true;
		Check(old.SettingsEffect() == BackgroundEffect.LiquidGlass, "开启跟随后识别旧版玻璃标记");
		var plain = Read("\"DefaultBlur\":false");
		Check(!plain.SettingsFollowsAppearance && plain.SettingsEffect() == null, "旧版半透明不影响设置窗口默认值");
		plain.SettingsFollowsAppearance = true;
		Check(plain.SettingsEffect() == BackgroundEffect.Translucent, "开启跟随后识别旧版半透明");
		foreach (var enabled in new[] { true, false })
		{
			string flag = enabled ? "true" : "false";
			var saved = Read($"\"SettingsFollowsAppearance\":{flag},\"SettingsBackground\":\"Acrylic\",\"DefaultBlur\":false");
			SettingsStore.SaveTo(saved, json);
			var loaded = SettingsStore.ReadFrom(json);
			Check(loaded.SettingsFollowsAppearance == enabled && loaded.SettingsBackground == BackgroundEffect.Acrylic, "保留已保存的开关与独立偏好");
			Check(loaded.SettingsEffect() == (enabled ? BackgroundEffect.Translucent : BackgroundEffect.Acrylic), "按已保存的开关选择正确效果");
		}
		foreach (string invalid in new[] { "99", "\"FutureMaterial\"" })
		{
			var saved = Read($"\"SettingsFollowsAppearance\":false,\"SettingsBackground\":{invalid}");
			Check(saved.SettingsEffect() == null && !saved.SettingsFollowsAppearance, "未知选项");
		}

		async Task<Border> DropDownPanel(ComboBox combo)
		{
			combo.BringIntoView();
			combo.UpdateLayout();
			combo.IsDropDownOpen = true;
			await Dispatcher.Yield(DispatcherPriority.ApplicationIdle);
			var popup = (Popup)combo.Template.FindName("PART_Popup", combo);
			Check(popup.IsOpen && popup.AllowsTransparency && popup.Child is Border { Background: DrawingBrush },
					$"展开面板跟随样式 {combo.Name} open={popup.IsOpen} bg={(popup.Child as Border)?.Background}");
			return (Border)popup.Child;
		}

		void Follow(bool follow)
		{
			SettingsFollowBox.IsChecked = follow;
			SettingsFollowBox.RaiseEvent(new RoutedEventArgs(CheckBox.ClickEvent));
			UpdateLayout();
			Check(Settings.SettingsFollowsAppearance == follow && SettingsBackgroundBox.IsVisible != follow, "开关与手动入口");
		}

		void Choose(BackgroundEffect? selected)
		{
			SettingsBackgroundBox.SelectedIndex = BackgroundIndex(selected);
			UpdateLayout();
			Check(Settings.SettingsEffect() == selected && Settings.SettingsBackground == selected, "手动选择 " + selected);
			Check(_manager.Glass.Sources.Length == 0 && !Settings.GlassAutoCapture && !renderer.Pending && renderer.Sources.Length == 0, "没有新增取景");
		}

		nint HitTest(Window window, Point local)
		{
			var screen = window.PointToScreen(local);
			int point = ((int)screen.X & 0xffff) | ((int)screen.Y << 16);
			SendMessageTimeout(Handle(window), WM_NCHITTEST, 0, point, SMTO_ABORTIFHUNG, 500, out var hit);
			return hit;
		}

		ShowPage(SettingsPage.Appearance);
		Width = MinWidth;
		Height = MinHeight;
		UpdateLayout();
		Check(!Settings.SettingsFollowsAppearance && SettingsFollowBox.IsChecked == false && SettingsBackgroundBox.IsVisible, "首次打开默认关闭跟随");
		Check(SettingsBackgroundBox.Items.Count == 5 && SettingsBackgroundBox.SelectedIndex == 0 && Settings.SettingsEffect() == null, "默认显示系统背景");
		Check(BrushColor(this, "SettingsPaper").A == 255 && !service.UsesBlur && !service.UsesGlass, "系统默认使用实色背景");
		Follow(true);
		Check(Settings.SettingsEffect() == Settings.DefaultEffect, "开启后跟随全局外观");
		var zone = new FenceSettings { Color = "#EEEEEE", Opacity = 0.99, Effect = BackgroundEffect.LiquidGlass };
		Settings.Fences.Add(zone);
		Settings.PreviewFollowsAppearance = false;
		Settings.PreviewBackground = BackgroundEffect.Blur;
		Settings.DefaultBorder = true;
		Settings.CornerRadius = 12;
		Settings.DefaultOpacity = 0.45;
		Settings.HardwareAcceleration = true;
		SetDefaultColor("#1E3A8A");
		var opacity = OpacityDialog.Open(_manager, 0.42, _ => { }, _ => { });
		var studio = new GlassStudio(_manager, null) { Owner = this, ShowActivated = false };
		studio.Show();
		studio.ProfileName.Text = "Draft";
		await Dispatcher.Yield(DispatcherPriority.ApplicationIdle);
		Window[] group = [this, opacity, studio];
		foreach (var window in group)
		{
			Check(window.ThemeMode == ThemeMode.Dark && BrushColor(window, "SettingsTint") == Color.FromArgb(115, 30, 58, 138), "深色与全局叠色");
			Check(Radius(window) == 12 && BrushColor(window, "SettingsRim").A > 0, "全局边框与圆角");
			Check(Caption(window, "Close").Foreground == Brushes.White && Caption(window, "Close").IsEnabled, "深色标题栏");
			CheckClose(window, Color.FromRgb(196, 43, 28), Colors.White, "深色 " + window.Title, window == this ? "close-dark" : null);
		}
		foreach (var window in group)
		{
			double right = window.ActualWidth;
			Check(HitTest(window, new(100, 20)) == 2 && HitTest(window, new(right - 21, 18)) == 1, $"标题栏命中 {window.Title}");
		}
		Check(HitTest(this, new(2, 110)) == 10, "调整宽度命中");
		Check(TryFindResource("SubtleFillColorSecondaryBrush") is Brush, "标题栏悬停色");
		Snapshot(opacity, "opacity");
		for (int i = 0; i < 100 && studio.Preview.Source == null; i++)
		{
			await Task.Delay(30);
		}
		Check(studio.Preview.Source != null, "合成样图");
		Snapshot(studio, "studio");
		var studioPanel = await DropDownPanel(studio.Scenes);
		Check(studioPanel.CornerRadius.TopLeft == 12, "调节器的下拉列表使用全局圆角");
		studio.Scenes.IsDropDownOpen = false;
		studio.Pages.SelectedIndex = 4;
		studio.UpdateLayout();
		var quality = studio.Device.Children.OfType<ComboBox>().First();
		var qualityPanel = await DropDownPanel(quality);
		Check(qualityPanel.CornerRadius.TopLeft == Radius(studio), "动态画质下拉面板跟随调节器");
		quality.IsDropDownOpen = false;
		SettingsFollowBox.BringIntoView();
		UpdateLayout();
		double offset = PageScroll.VerticalOffset;
		Settings.DefaultOpacity = 0;
		SetDefaultColor("#F5F5F5");
		UpdateLayout();
		Check(Math.Abs(offset - PageScroll.VerticalOffset) < 1 && studio.ProfileName.Text == "Draft",
				$"外观刷新保留滚动和草稿 {offset} -> {PageScroll.VerticalOffset}, {studio.ProfileName.Text}");
		foreach (var window in group)
		{
			Check(window.ThemeMode == ThemeMode.Light && Caption(window, "Close").Foreground == Brushes.Black, "浅色联动");
			CheckClose(window, Color.FromRgb(196, 43, 28), Colors.White, "浅色 " + window.Title, window == this ? "close-light" : null);
			Check(BrushColor(window, "SettingsPaper").A > 150 && window.Opacity == 1, "可读性底色");
		}
		studio.Close();
		Settings.HardwareAcceleration = false;
		_rules.Add(new OrganizeRule { Name = "Sample", Extensions = "txt" });
		RulesList.ItemsSource = _rules;
		ShowPage(SettingsPage.Rules);
		UpdateLayout();
		var presenter = (ContentPresenter)RulesList.ItemContainerGenerator.ContainerFromIndex(0);
		var rule = (TextBox)presenter.ContentTemplate.FindName("ExtensionsBox", presenter);
		rule.SetCurrentValue(TextBox.TextProperty, "txt md");
		rule.Select(2, 2);
		SetDefaultColor("#166534");
		UpdateLayout();
		Snapshot(this, "rules");
		Check(rule.IsVisible && rule.SelectedText == "t " && _rules[0].Extensions == "txt md", $"编辑规则保留输入和选区 {rule.IsVisible} [{rule.SelectedText}] [{_rules[0].Extensions}]");
		SetDefaultColor("#F5F5F5");
		ShowPage(SettingsPage.Appearance);
		UpdateLayout();

		void Modal<T>(Action open, string name) where T : Window
		{
			Exception? failure = null;
			var pending = Dispatcher.InvokeAsync(() =>
			{
				var dialog = Application.Current.Windows.OfType<T>().Single();
				try
				{
					Check(dialog.ThemeMode == ThemeMode.Light && Radius(dialog) == 12 && dialog.Topmost, name);
					Check(!Caption(dialog, "Maximize").IsVisible, "固定尺寸窗口不显示最大化");
					Snapshot(dialog, name);
				}
				catch (Exception ex)
				{
					failure = ex;
				}
				dialog.Close();
			}, DispatcherPriority.ApplicationIdle);
			open();
			Check(pending.Status == DispatcherOperationStatus.Completed, "对话框已返回");
			if (failure != null)
			{
				throw failure;
			}
		}
		Modal<SmartFenceDialog>(() => SmartFenceDialog.Show(_manager, "Sample", "Sample folder", new(), true), "smart");
		Modal<IconLayoutDialog>(() => IconLayoutDialog.Edit(_manager, owner: this), "layout");
		Modal<MessageDialog>(() => MessageDialog.Show(_manager, L.ResetPageTitle, L.ResetPageConfirm(SettingsPage.Appearance), L.Cancel), "message");
		(bool Current, bool New, string Name)[] forms = [(true, true, "password"), (false, true, "password-set"), (true, false, "password-verify")];
		foreach (var form in forms)
		{
			var password = PasswordDialog.Sample(_manager, form.Current, form.New);
			Modal<PasswordDialog>(() =>
			{
				password.ShowActivated = true;
				password.ShowDialog();
			}, form.Name);
			Check(password.AllowsTransparency && password.Template == Template && password.Background == Brushes.Transparent, "密码框使用统一窗体");
			Check((password.CurrentBox.Visibility == Visibility.Visible) == form.Current && (password.NewBox.Visibility == Visibility.Visible) == form.New
					&& (password.ConfirmBox.Visibility == Visibility.Visible) == form.New, "保留密码输入栏模式");
			foreach (var input in new[] { password.CurrentBox, password.NewBox, password.ConfirmBox })
			{
				Check(input.Background is SolidColorBrush { Color.A: 255 } && input.PasswordChar != '\0', "密码输入栏不透明并保留掩码");
			}
		}

		Follow(false);
		Check(BrushColor(this, "SettingsPaper").A == 255, "手动初始系统色");
		var neutral = await DropDownPanel(SettingsBackgroundBox);
		Check(neutral.CornerRadius.TopLeft == 8 && SettingsBackgroundBox.SelectedIndex == 0, "系统默认的下拉布局与选择");
		service.Refresh(highContrast: true);
		Check(neutral.Background == SystemColors.WindowBrush && neutral.CornerRadius.TopLeft == 0, "高对比度下拉回退");
		SettingsBackgroundBox.IsDropDownOpen = false;
		service.Refresh();
		Choose(BackgroundEffect.Translucent);
		var translucent = await DropDownPanel(SettingsBackgroundBox);
		Check(translucent.CornerRadius.TopLeft == Radius(this), "半透明面板跟随窗口圆角");
		SettingsBackgroundBox.IsDropDownOpen = false;
		var original = BrushColor(this, "SettingsTint");
		SetDefaultColor("#BE123C");
		Check(original == BrushColor(this, "SettingsTint") && Radius(this) == 8, "手动不跟随分区");
		SettingsSearchBox.Text = "settings background";
		JumpToSetting((SettingEntry)SettingsResults.SelectedItem);
		UpdateLayout();
		Check(_highlight?.AdornedElement == SettingsBackgroundBox && !SearchGuidance.IsVisible, "手动搜索定位");
		Snapshot(this, "appearance-manual", 1.5);
		ClearSearchHighlight();
		var wheel = new MouseWheelEventArgs(Mouse.PrimaryDevice, Environment.TickCount, -120) { RoutedEvent = PreviewMouseWheelEvent };
		SettingsBackgroundBox.RaiseEvent(wheel);
		Check(wheel.Handled && Settings.SettingsBackground == BackgroundEffect.Translucent, "收起下拉框后的滚轮");
		var pixels = new byte[512 * 320 * 4];
		for (int i = 0; i < pixels.Length; i += 4)
		{
			pixels[i] = (byte)(i / 8);
			pixels[i + 1] = (byte)(i / 2560);
			pixels[i + 2] = 158;
			pixels[i + 3] = 255;
		}
		var sample = BitmapSource.Create(512, 320, 96, 96, PixelFormats.Bgra32, null, pixels, 2048);
		typeof(WallpaperBlur).GetProperty(nameof(WallpaperBlur.Image))!.SetValue(wallpaper, sample);
		Choose(BackgroundEffect.Blur);
		var layer = (Border)Template.FindName("Wallpaper", this);
		Check(service.UsesBlur && layer.Background is ImageBrush { ImageSource: var source } && source == sample, "合成毛玻璃");
		var brush = (ImageBrush)layer.Background;
		var box = brush.Viewbox;
		Left += 24;
		Check(brush.Viewbox != box && brush.Viewbox == wallpaper.ViewboxFor(GetWindowRect(Handle(this))), "移动实时更新取样范围");
		Snapshot(this, "blur");
		var frosted = await DropDownPanel(SettingsBackgroundBox);
		Check(frosted.Background is DrawingBrush { Drawing: DrawingGroup groupBrush }
				&& groupBrush.Children[0] is GeometryDrawing { Brush: ImageBrush { ImageSource: not null } }, "毛玻璃列表使用合成壁纸");
		SettingsBackgroundBox.IsDropDownOpen = false;
		UpdateBlurChoice(SettingsBackgroundBox, true, true);
		var blur = (ComboBoxItem)SettingsBackgroundBox.SelectedItem;
		Check(!blur.IsEnabled && blur.ToolTip != null && Settings.SettingsBackground == BackgroundEffect.Blur, "动态壁纸禁选并保留偏好");
		UpdateBlurChoice(SettingsBackgroundBox, true, false);

		Choose(BackgroundEffect.Acrylic);
		await Dispatcher.Yield(DispatcherPriority.ApplicationIdle);
		nint backdrop = NativeMethods.GetWindow(Handle(this), GW_HWNDNEXT);
		var acrylic = await DropDownPanel(SettingsBackgroundBox);
		nint menu = ((HwndSource)PresentationSource.FromVisual(acrylic)).Handle;
		nint menuLayer = NativeMethods.GetWindow(menu, GW_HWNDNEXT);
		Check(GetClassName(menuLayer) == "MyDesktopAcrylicBackdrop" && GetWindowRect(menuLayer).Equals(GetWindowRect(menu)), "亚克力下拉列表独立对齐");
		SettingsBackgroundBox.IsDropDownOpen = false;
		await Dispatcher.Yield(DispatcherPriority.ApplicationIdle);
		Check(!IsWindow(menuLayer), "下拉列表收起后释放亚克力");
		Check(GetClassName(backdrop) == "MyDesktopAcrylicBackdrop" && !DesktopHost.Backdrops.Contains(backdrop), "原生背景贴合并独立于桌面排序");
		Left += 35;
		Check(GetWindowRect(backdrop).Left == GetWindowRect(Handle(this)).Left, "亚克力移动");
		SystemCommands.MinimizeWindowCommand.Execute(null, Caption(this, "Minimize"));
		Check(!IsWindowVisible(backdrop), "最小化隐藏背景");
		WindowState = WindowState.Normal;
		Check(IsWindowVisible(backdrop), "还原后显示背景");
		SystemCommands.MaximizeWindowCommand.Execute(null, Caption(this, "Maximize"));
		await Dispatcher.Yield(DispatcherPriority.ApplicationIdle);
		var bounds = GetWindowRect(Handle(this));
		var (work, _) = GetMonitorWorkArea(MonitorFromRect(ref bounds, MONITOR_DEFAULTTONEAREST));
		Check(WindowState == WindowState.Maximized && Radius(this) == 0 && Caption(this, "Restore").IsVisible, $"最大化 {WindowState} radius={Radius(this)}");
		Check(bounds.Width <= work.Width && bounds.Height <= work.Height, $"工作区 {work.Width}x{work.Height} 最大化 {bounds.Width}x{bounds.Height}");
		SystemCommands.RestoreWindowCommand.Execute(null, Caption(this, "Restore"));
		await Dispatcher.Yield(DispatcherPriority.ApplicationIdle);
		Check(WindowState == WindowState.Normal && Radius(this) == 8, "还原窗口圆角");
		Follow(true);
		Check(!IsWindow(backdrop) && Settings.SettingsBackground == BackgroundEffect.Acrylic, "切回跟随释放背景并记住手动选择");
		Follow(false);
		Check(Settings.SettingsEffect() == BackgroundEffect.Acrylic && SettingsBackgroundBox.SelectedIndex == BackgroundIndex(BackgroundEffect.Acrylic), "手动偏好恢复");
		_manager.SaveNow();
		var restored = SettingsStore.Load(out bool first);
		Check(!first && restored.SettingsEffect() == BackgroundEffect.Acrylic && !restored.SettingsFollowsAppearance, "重新加载");
		var reopened = new SettingsWindow(restored) { ShowActivated = false, ShowInTaskbar = false };
		reopened.Show();
		reopened.ShowPage(SettingsPage.Appearance);
		Check(reopened.SettingsFollowBox.IsChecked == false && reopened.SettingsBackgroundBox.SelectedIndex == BackgroundIndex(BackgroundEffect.Acrylic), "窗口重开");
		reopened.Close();

		Choose(BackgroundEffect.LiquidGlass);
		Check(!service.UsesGlass && SettingsMaterialHint.Text == L.SettingsFallbackHint, "无硬件加速时回退");
		Settings.HardwareAcceleration = true;
		var area = GetWindowRect(Handle(this));
		var synthetic = new GlassImage(area.Left, area.Top, 512, 320, pixels);
		typeof(WallpaperBlur).GetProperty(nameof(WallpaperBlur.GlassImages))!.SetValue(wallpaper, new[] { synthetic });
		var layers = new System.Collections.Concurrent.ConcurrentDictionary<nint, GlassBackdrop>();
		int waves = 0, sweeps = 0, hover = 0, movement = 0, rebounds = 0;
		Action<GlassBackdrop, GlassDevice.Surface, GlassFrame> presented = (layer, _, frame) =>
		{
			if (frame.Screens.Contains(synthetic))
			{
				layers[layer.Handle] = layer;
				if (frame.Motion.ClickTime > 0)
				{
					Interlocked.Increment(ref waves);
				}
				if (frame.Motion.Travel.Z > 0 && frame.Motion.Elastic.W > 0)
				{
					Interlocked.Increment(ref sweeps);
				}
				if (frame.Hover > 0 && frame.Motion.Elastic.Y > 0)
				{
					Interlocked.Increment(ref hover);
				}
				if (frame.Moving && frame.Motion.State.X > 0 && frame.Motion.Travel.X < 0)
				{
					Interlocked.Increment(ref movement);
				}
				if (!frame.Moving && frame.Motion.Travel.X == 0 && movement > 0)
				{
					Interlocked.Increment(ref rebounds);
				}
			}
		};
		typeof(GlassRenderer).GetProperty(nameof(GlassRenderer.Presented), BindingFlags.Instance | BindingFlags.NonPublic)!.SetValue(renderer, presented);
		service.Refresh();
		for (int i = 0; i < 100 && layers.Count < 2; i++)
		{
			await Task.Delay(30);
		}
		Check(service.UsesGlass && renderer.Presents > 0 && _manager.Glass.Presents == 0 && renderer.Sources.Length == 0, "独立着色器呈现");
		Check(DesktopHost.PreviewFloor == 0 && !Settings.GlassAutoCapture && !_manager.Glass.Pending, "分区与预览取景不变");
		Check(layers.Count == 2, "主窗口与已打开的子窗口都使用合成底图");
		Settings.DefaultEffect = BackgroundEffect.LiquidGlass;
		Settings.GlassMaterial = GlassStyle.Standard with { Radius = 18, HoverSweep = 75, Ripple = 80 };
		_manager.PreviewZone = zone;
		_manager.PreviewStyle = GlassStyle.Standard with { Radius = 24 };
		Follow(true);
		Check(Radius(this) == 18 && Radius(opacity) == 18, "忽略分区预览");
		Check(Resources["SettingsPaper"] is LinearGradientBrush veil && veil.GradientStops[0].Color.A < veil.GradientStops[1].Color.A, "边缘高光不被阅读底色遮住");
		if (SystemParameters.ClientAreaAnimation)
		{
			// 只向测试线程派发 WPF 事件，核对实际提交到交换链的中间帧。
			RaiseEvent(new MouseEventArgs(Mouse.PrimaryDevice, Environment.TickCount) { RoutedEvent = MouseLeaveEvent });
			RaiseEvent(new MouseEventArgs(Mouse.PrimaryDevice, Environment.TickCount) { RoutedEvent = MouseEnterEvent });
			RaiseEvent(new MouseButtonEventArgs(Mouse.PrimaryDevice, Environment.TickCount, MouseButton.Left) { RoutedEvent = PreviewMouseLeftButtonDownEvent });
			SendMessageTimeout(Handle(this), WM_ENTERSIZEMOVE, 0, 0, SMTO_ABORTIFHUNG, 500, out _);
			double originalLeft = Left;
			Left = originalLeft + 25;
			for (int i = 0; i < 60 && (waves < 2 || hover < 2 || sweeps < 2 || movement < 2); i++)
			{
				await Task.Delay(20);
			}
			SendMessageTimeout(Handle(this), WM_EXITSIZEMOVE, 0, 0, SMTO_ABORTIFHUNG, 500, out _);
			for (int i = 0; i < 110 && rebounds == 0; i++)
			{
				await Task.Delay(20);
			}
			Check(rebounds > 0, "松手后玻璃形变归零");
			Left = originalLeft;
			Check(waves >= 2 && hover >= 2 && sweeps >= 2 && movement >= 2, $"波纹 {waves}、悬停 {hover}、扫光 {sweeps}、拖动 {movement}");
		}
		_manager.PreviewZone = null;
		_manager.RefreshGlass();
		Check(Radius(this) == 24 && Radius(opacity) == 24, "同步全局材质草稿");
		_manager.PreviewStyle = null;
		Follow(false);
		Check(Radius(this) == 8, "独立玻璃材质");
		var failed = layers[NativeMethods.GetWindow(Handle(this), GW_HWNDNEXT)];
		failed.RenderFailed();
		await Dispatcher.Yield(DispatcherPriority.ApplicationIdle);
		Check(failed.Closed && SettingsMaterialHint.Text == L.SettingsFallbackHint && service.UsesGlass, "单个渲染器失败不影响其他窗口");
		Check(Settings.SettingsBackground == BackgroundEffect.LiquidGlass, "材质失败不覆盖偏好");
		Check(!Resources.Contains("SettingsPaperMask") && Resources["SettingsPaper"] is SolidColorBrush, "材质失败后撤下玻璃边缘");
		Choose(BackgroundEffect.Translucent);
		Choose(BackgroundEffect.LiquidGlass);
		Check(service.UsesGlass && SettingsMaterialHint.Text == L.SettingsGlassHint, "重新选择材质可恢复");
		service.Refresh(highContrast: true);
		Check(!service.UsesGlass && BrushColor(this, "SettingsPaper") == SystemColors.WindowColor && Radius(this) == 0, "高对比度实色");
		Check(BrushColor(this, "SettingsInk") == SystemColors.WindowTextColor && Settings.SettingsEffect() == BackgroundEffect.LiquidGlass, "高对比度文字与偏好");
		CheckClose(this, SystemColors.HighlightColor, SystemColors.HighlightTextColor, "高对比度");
		Settings.PrivacyMode = true;
		_manager.ApplyPrivacy();
		Check(!service.UsesGlass && BrushColor(this, "SettingsPaper").A == 255 && Settings.SettingsEffect() == BackgroundEffect.LiquidGlass, "隐私实色");
		Settings.PrivacyMode = false;
		Field(_manager, "_transparency").SetValue(_manager, false);
		service.Refresh();
		Check(!service.UsesGlass && BrushColor(this, "SettingsPaper").A == 255, "透明效果关闭");
		Choose(null);
		Field(_manager, "_transparency").SetValue(_manager, true);
		Settings.HardwareAcceleration = false;
		Settings.DefaultEffect = BackgroundEffect.Translucent;
		service.Refresh();
		Check(!service.UsesGlass && !service.UsesBlur && !DesktopHost.Backdrops.Any(), "资源释放");
		Check(zone.Color == "#EEEEEE" && zone.Effect == BackgroundEffect.LiquidGlass && zone.Opacity == 0.99
				&& Settings.PreviewBackground == BackgroundEffect.Blur && !Settings.PreviewFollowsAppearance && !Settings.GlassAutoCapture, "独立偏好隔离");
		SystemCommands.CloseWindowCommand.Execute(null, Caption(opacity, "Close"));
		await Dispatcher.Yield(DispatcherPriority.ApplicationIdle);
		Check(!opacity.IsVisible, "系统关闭命令");
		Choose(BackgroundEffect.Translucent);
		_manager.ResetAllAppearance();
		Check(Settings.SettingsEffect() == BackgroundEffect.Translucent && !Settings.SettingsFollowsAppearance, "重置单独分区外观不动设置窗口");
		Follow(true);
		ResetPage(SettingsPage.Appearance, new AppSettings { GlassAutoCapture = false });
		Check(!Settings.SettingsFollowsAppearance && Settings.SettingsBackground == null && Settings.SettingsEffect() == null, "恢复外观页默认值后关闭跟随并清除手动偏好");
		Check(BrushColor(this, "SettingsPaper").A == 255, "恢复外观页默认值后立即显示系统实色背景");
		int captureChecks = await CheckSettingsCapture(output, lang);
		return $"{count} appearance checks, {renderer.Presents} glass presents, waves={waves} hover={hover} sweep={sweeps} move={movement}, {captureChecks} capture checks";
	}
}
