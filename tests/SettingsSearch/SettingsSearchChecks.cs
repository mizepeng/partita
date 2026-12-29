using System.Runtime.InteropServices;
using System.Windows;
using System.Windows.Controls;
using System.Windows.Documents;
using System.Windows.Input;
using System.Windows.Media;
using System.Windows.Media.Imaging;
using System.Windows.Threading;
using MyDesktop.Core;
using MyDesktop.Models;
using MyDesktop.Services;
using MyDesktop.Views;

namespace MyDesktop.Tests
{
	internal static class SettingsSearchChecks
	{
		[DllImport("user32", CharSet = CharSet.Unicode, SetLastError = true)]
		static extern IntPtr CreateDesktop(string name, IntPtr device, IntPtr mode, int flags, uint access, IntPtr security);

		[DllImport("user32", SetLastError = true)]
		static extern bool SetThreadDesktop(IntPtr desktop);

		[DllImport("user32")]
		static extern bool CloseDesktop(IntPtr desktop);

		[STAThread]
		static int Main(string[] args)
		{
			if (args is not [var lang, var output] || lang is not ("zh" or "en"))
			{
				return 2;
			}
			string id = $"SettingsSearch-{Guid.NewGuid():N}";
			string report = Path.Combine(output, $"result-{lang}.log");
			int result = 1;
			var desktop = CreateDesktop(id, 0, 0, 0, 0x01ff, 0);
			var thread = new Thread(() =>
			{
				try
				{
					if (desktop == 0 || !SetThreadDesktop(desktop))
					{
						throw new System.ComponentModel.Win32Exception(Marshal.GetLastWin32Error());
					}
					AppPaths.UseDataDir(Directory.CreateDirectory(Path.Combine(output, id)).FullName);
					Log.Init(AppPaths.DataDir);
					L.Init(L.ParseArgument(lang));
					var app = new Application { ShutdownMode = ShutdownMode.OnExplicitShutdown };
					app.Resources.MergedDictionaries.Add(new ResourceDictionary { Source = new Uri("/MyDesktop;component/Themes/FenceStyles.xaml", UriKind.Relative) });
					app.Startup += async (_, _) =>
					{
						try
						{
							var window = new SettingsWindow { ShowActivated = false, ShowInTaskbar = false };
							window.Show();
							string summary = await window.CheckSettingsSearch(output, lang);
							window.Close();
							// 外观专项用新窗口验证首次打开的状态，避免沿用搜索测试切换过的选项。
							var appearanceWindow = new SettingsWindow { ShowActivated = false, ShowInTaskbar = false };
							appearanceWindow.Show();
							string appearance = await appearanceWindow.CheckSettingsAppearance(output, lang);
							appearanceWindow.Close();
							File.WriteAllText(report, $"PASS {lang} {summary}, {appearance}");
							result = 0;
						}
						catch (Exception ex)
						{
							File.WriteAllText(report, ex.ToString());
						}
						finally
						{
							app.Shutdown();
						}
					};
					app.Run();
				}
				catch (Exception ex)
				{
					File.WriteAllText(report, ex.ToString());
				}
			});
			thread.SetApartmentState(ApartmentState.STA);
			thread.Start();
			thread.Join();
			CloseDesktop(desktop);
			return result;
		}
	}
}

namespace MyDesktop.Views
{
	internal partial class SettingsWindow
	{
		[DllImport("user32", SetLastError = true)]
		static extern bool SetKeyboardState(byte[] state);

		// 只加载真实 XAML 和搜索依赖。不读开机任务，不接入托盘、外部工具、更新、取景和桌面接管。
		internal SettingsWindow(AppSettings? sample = null)
		{
			_manager = new FenceManager(sample ?? new AppSettings { HardwareAcceleration = false, GlassAutoCapture = false, DefaultEffect = BackgroundEffect.Translucent });
			_rules = [];
			_restartReasons = _manager.RestartReasons();
			InitializeComponent();
			_manager.SettingsAppearance.Attach(this);
			LoadSettingsAppearance();
			LoadIconLayout();
			RadiusChoicePanel.Visibility = Visibility.Collapsed;
			RadiusSlider.Value = Settings.CornerRadius;
			RadiusText.Text = Settings.CornerRadius.ToString();
			BlockComboBoxWheel();
			InitSettingsSearch();
			foreach (var page in Enum.GetValues<SettingsPage>())
			{
				((ListBoxItem)NavList.Items[(int)page]).Content = L.SettingsPageName(page);
			}
			OverlaySettings.Bind(_manager);
			OverlaySettings.LoadValues();
			HelpList.ItemsSource = Help;
			LoadThanks();
			LanguageBox.ItemsSource = Enum.GetValues<LanguagePreference>().Select(L.LanguageName).ToList();
			LanguageBox.SelectedIndex = 0;
			HotkeyBox.Text = HotkeyText();
			PrivacyHotkeyBox.Text = PrivacyHotkeyText();
			DoubleClickBox.IsChecked = false;
			PeekSearchBox.IsChecked = false;
			SearchOptionsButton.IsEnabled = false;
			PreviewFollowBox.Visibility = Visibility.Collapsed;
			PreviewCustomPanel.Visibility = Visibility.Collapsed;
			PreviewQuickLookRadio.IsEnabled = false;
			TabsFillBox.IsChecked = true;
			TabAlignmentCard.IsEnabled = false;
			SnapBox.IsChecked = false;
			BlurRadiusCard.IsEnabled = false;
			GlassCard.Visibility = Visibility.Collapsed;
			AutoHideBox.IsEnabled = false;
			ClearFenceLockPasswordButton.IsEnabled = false;
			ActivateCard.Visibility = SupportAuthorButton.Visibility = Visibility.Visible;
			DataDirText.Text = "test-data";
			VersionText.Text = L.VersionLabel("1.0");
			ActivateCodeBox.Text = "PrivateDraftForChecks";
			CustomPreviewPathBox.Text = "PrivatePreviewForChecks";
			ThumbnailExtensionsBox.Text = Settings.ThumbnailExtensions;
			_loading = false;
		}

		internal async Task<string> CheckSettingsSearch(string output, string lang)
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

			bool Press(UIElement source, Key key, bool control = false)
			{
				// 只给测试线程的输入队列设置修饰键，按键只在测试窗口里路由。
				var state = new byte[256];
				if (control)
				{
					state[0x11] = state[0xA2] = 0x80;
				}
				Check(SetKeyboardState(state), "keyboard state");
				var e = new KeyEventArgs(Keyboard.PrimaryDevice, PresentationSource.FromVisual(source), Environment.TickCount, key)
				{
					RoutedEvent = Keyboard.PreviewKeyDownEvent,
				};
				source.RaiseEvent(e);
				SetKeyboardState(new byte[256]);
				return e.Handled;
			}

			void Snapshot(string name, double scale = 1)
			{
				UpdateLayout();
				var root = (FrameworkElement)VisualTreeHelper.GetChild(this, 0);
				var image = new RenderTargetBitmap((int)Math.Ceiling(root.ActualWidth * scale), (int)Math.Ceiling(root.ActualHeight * scale),
						96 * scale, 96 * scale, PixelFormats.Pbgra32);
				image.Render(root);
				var png = new PngBitmapEncoder();
				png.Frames.Add(BitmapFrame.Create(image));
				using var file = File.Create(Path.Combine(output, $"{lang}-{name}.png"));
				png.Save(file);
			}

			SettingEntry Search(string query)
			{
				SettingsSearchBox.Text = query;
				UpdateLayout();
				Check(SettingsResults.SelectedItem != null, $"no matches for {query}");
				return (SettingEntry)SettingsResults.SelectedItem!;
			}

			void CheckTarget(string query, FrameworkElement expected, bool guidance = false)
			{
				JumpToSetting(Search(query));
				UpdateLayout();
				Check(_highlight?.AdornedElement == expected, $"target for {query}");
				Check(SearchGuidance.IsVisible == guidance, $"guidance for {query}");
				Check(!guidance || SearchGuidance.Text.Length > 0, $"empty guidance for {query}");
				var nav = (ListBoxItem)NavList.SelectedItem;
				double navTop = nav.TranslatePoint(new Point(), NavList).Y;
				Check(navTop >= -1 && navTop + nav.ActualHeight <= NavList.ActualHeight + 1, $"navigation {query} y={navTop} h={nav.ActualHeight}/{NavList.ActualHeight}");
			}

			string ReadSettings()
			{
				string file = Path.Combine(AppPaths.DataDir, "snapshot.json");
				SettingsStore.SaveTo(Settings, file);
				return File.ReadAllText(file);
			}

			Width = MinWidth;
			Height = MinHeight;
			await Dispatcher.Yield(DispatcherPriority.ApplicationIdle);
			string[] backgroundTerms = ["设置窗口背景", "设置背景", "settings background", "system default", "szckbj"];
			string initial = ReadSettings();
			foreach (string term in backgroundTerms)
			{
				CheckTarget(term, SettingsBackgroundBox);
			}
			Check(SettingsFollowBox.IsChecked == false && !Settings.SettingsFollowsAppearance && Settings.SettingsEffect() == null, "default independent background");
			Check(SettingsBackgroundBox.SelectedItem is ComboBoxItem { Content: string defaultLabel } && defaultLabel == L.SettingsSystemDefault,
					"system default label");
			Check(initial == ReadSettings(), "default background search changed settings");
			Snapshot("appearance-default");

			// 后续深浅色和前置提示检查通过真实开关开启跟随，复用已经构建的搜索目录。
			Settings.DefaultColor = "#F5F5F5";
			SettingsFollowBox.IsChecked = true;
			SettingsFollowBox.RaiseEvent(new RoutedEventArgs(CheckBox.ClickEvent));
			UpdateLayout();
			Check(Settings.SettingsFollowsAppearance && !SettingsBackgroundBox.IsVisible, "follow hides independent background");
			ShowPage(SettingsPage.General);
			await Dispatcher.Yield(DispatcherPriority.ApplicationIdle);
			Snapshot("minimum");
			ShowPage(SettingsPage.Appearance);
			UpdateLayout();
			ThumbnailExtensionsBox.Focus();
			var editing = new TextComposition(InputManager.Current, ThumbnailExtensionsBox, "");
			void EditComposition(RoutedEvent stage) => ThumbnailExtensionsBox.RaiseEvent(new TextCompositionEventArgs(Keyboard.PrimaryDevice, editing) { RoutedEvent = stage });
			EditComposition(TextCompositionManager.PreviewTextInputStartEvent);
			Press(ThumbnailExtensionsBox, Key.F, true);
			Check(ThumbnailExtensionsBox.IsKeyboardFocused, "Ctrl+F while composing in a page");
			EditComposition(TextCompositionManager.PreviewTextInputEvent);
			string edited = ThumbnailExtensionsBox.Text + "  ";
			ThumbnailExtensionsBox.Text = edited;
			Check(Press(ThumbnailExtensionsBox, Key.F, true) && SettingsSearchBox.IsKeyboardFocused, "Ctrl+F");
			Check(Settings.ThumbnailExtensions == edited && ThumbnailExtensionsBox.Text == edited, "retain edits on focus loss");
			string before = ReadSettings();
			foreach (string query in new[] { "透明度", "不透明度", "背景透明度", "TRANSPARENCY", "Background opacITY", "toumingdu", "tmd", "bjbtmd", "透md" })
			{
				Check(Search(query).Title == L.SectionOpacity, $"ranking for {query}");
			}
			Check(Search("自启").Title == L.AutoStartLabel && Search("AUTOSTART").Title == L.AutoStartLabel, "aliases");
			Check(Search("外观 模糊").Title == L.BlurLabel, "path and title");
			Check(Search("Windows Hello").Title == L.LockMethodLabel, "Hello");
			Check(Search("desktop icons only").Title == L.SearchDoubleClickTarget, "English choice");
			Check(Search("鼠标指着时露出").Title == L.PrivacyRevealLabel, "Chinese choice");
			Check(L.Current == L.ParseArgument(lang) && L.ProductName == L.ProductNameFor(L.Current), "language isolation");
			Check(Search("热键").Path.Contains(L.SectionSearch), "section path");
			Check(Press(SettingsSearchBox, Key.Down) && SettingsResults.SelectedIndex == 1, "down");
			Check(Press(SettingsSearchBox, Key.Up) && SettingsResults.SelectedIndex == 0, "up");
			Check(Press(SettingsSearchBox, Key.F, true) && SettingsSearchBox.SelectedText == "热键", "select query");
			Check(Press(SettingsSearchBox, Key.Enter) && _highlight?.AdornedElement == HotkeyBox && !_capturingHotkey, "hotkey jump");
			Check(SettingsSearchBox.Text.Length == 0 && NavList.IsVisible, "navigation restored");

			Search("分区");
			await Dispatcher.Yield(DispatcherPriority.ApplicationIdle);
			Snapshot("results", 1.5);
			Check(Press(SettingsSearchBox, Key.Escape) && NavList.IsVisible && !SettingsResults.IsVisible, "escape");
			SettingsSearchBox.Text = "PrivateDraftForChecks";
			Check(SettingsNoResults.IsVisible && SettingsResults.Items.Count == 0, "private text excluded");
			SettingsSearchBox.Text = "   ";
			Check(NavList.IsVisible && !SettingsNoResults.IsVisible, "whitespace");

			Search("透明度");
			var composition = new TextComposition(InputManager.Current, SettingsSearchBox, "");
			void Compose(RoutedEvent stage) => SettingsSearchBox.RaiseEvent(new TextCompositionEventArgs(Keyboard.PrimaryDevice, composition) { RoutedEvent = stage });
			Compose(TextCompositionManager.PreviewTextInputStartEvent);
			SettingsSearchBox.Text = "字体";
			Compose(TextCompositionManager.PreviewTextInputUpdateEvent);
			Check(_searchComposing && ((SettingEntry)SettingsResults.SelectedItem).Title == L.SectionOpacity, "composition");
			Press(SettingsSearchBox, Key.Enter);
			Press(SettingsSearchBox, Key.Escape);
			Press(SettingsSearchBox, Key.Down);
			Check(SettingsSearchBox.Text == "字体" && SettingsResults.SelectedIndex == 0, "IME keys");
			Compose(TextCompositionManager.PreviewTextInputEvent);
			await Dispatcher.Yield(DispatcherPriority.ApplicationIdle);
			Check(!_searchComposing && ((SettingEntry)SettingsResults.SelectedItem).Title == L.FenceFontLabel, "composition commit");
			var result = (ListBoxItem)SettingsResults.ItemContainerGenerator.ContainerFromIndex(0);
			result.RaiseEvent(new MouseButtonEventArgs(Mouse.PrimaryDevice, Environment.TickCount, MouseButton.Left) { RoutedEvent = Mouse.PreviewMouseUpEvent });
			UpdateLayout();
			Check(_highlight?.AdornedElement == FenceFontBox && PageScroll.VerticalOffset > 0, "single click");
			Snapshot("jump");
			Search("热键");
			var second = (ListBoxItem)SettingsResults.ItemContainerGenerator.ContainerFromIndex(1);
			second.RaiseEvent(new MouseButtonEventArgs(Mouse.PrimaryDevice, Environment.TickCount, MouseButton.Left) { RoutedEvent = Mouse.MouseDownEvent });
			second.RaiseEvent(new MouseButtonEventArgs(Mouse.PrimaryDevice, Environment.TickCount, MouseButton.Left) { RoutedEvent = Mouse.PreviewMouseUpEvent });
			UpdateLayout();
			Check(_highlight?.AdornedElement == PrivacyHotkeyBox && !_capturingHotkey, "click a different result");

			foreach (string term in new[] { "设置界面外观", "设置主题", "settings theme", "Settings appearance", "shezhijiemianwaiguan", "szjmwg" })
			{
				CheckTarget(term, SettingsFollowBox);
			}
			foreach (string term in backgroundTerms)
			{
				CheckTarget(term, SettingsFollowBox, true);
				Check(SearchGuidance.Text == L.SearchDisable(L.SettingsFollow), "manual background prerequisite");
			}
			Snapshot("appearance-hint");

			CheckTarget("标签对齐", TabsFillBox, true);
			Snapshot("prerequisite");
			TabAlignmentCard.IsEnabled = true;
			CheckTarget("标签对齐", TabAlignmentBox);
			CheckTarget("启动时隐藏哪些内容", DoubleClickBox, true);
			DoubleClickBox.IsChecked = true;
			StartupHideTargetBox.IsEnabled = false;
			CheckTarget("启动时隐藏哪些内容", StartupVisibilityBox, true);
			CheckTarget("Everything options", PeekSearchBox, true);
			// 只切换测试窗口中的选中状态，不触发 Click 或接入真实索引。测试目录已缓存，前置条件仍要随状态更新。
			if (FindName("ExternalSearchRadio") is RadioButton external)
			{
				var bundled = (RadioButton)FindName("BundledSearchRadio");
				var refresh = (Button)FindName("ExternalSearchRefreshButton");
				bundled.IsChecked = true;
				CheckTarget("使用已安装的 Everything", PeekSearchBox, true);
				CheckTarget("重新检测 Everything", PeekSearchBox, true);
				PeekSearchBox.IsChecked = true;
				CheckTarget("内置 Everything", bundled);
				CheckTarget("bundled Everything", bundled);
				CheckTarget("外部 Everything", external);
				CheckTarget("installed Everything", external);
				CheckTarget("重新检测 Everything", external, true);
				Check(SearchGuidance.Text == L.SearchChoose(L.SearchInstalledEverything), "external source prerequisite");
				Check(bundled.IsChecked == true && FileSearchBox.IsChecked != true, "source preselection changed options");
				external.IsChecked = true;
				SearchOptionsButton.Visibility = Visibility.Collapsed;
				refresh.Visibility = Visibility.Visible;
				CheckTarget("重新检测 Everything", refresh);
				CheckTarget("redetect Everything", refresh);
				CheckTarget("Everything 设置", bundled, true);
				CheckTarget("索引服务", bundled, true);
				Check(SearchGuidance.Text == L.SearchChoose(L.BuiltInSearch), "bundled source prerequisite");
				PrivacyModeBox.IsChecked = true;
				refresh.IsEnabled = false;
				CheckTarget("重新检测 Everything", external, true);
				Check(SearchGuidance.Text == L.SearchPrivacyPaused, "privacy prerequisite");
				Check(external.IsChecked == true && FileSearchBox.IsChecked != true && PrivacyModeBox.IsChecked == true, "source or privacy changed");
				PrivacyModeBox.IsChecked = false;
				refresh.IsEnabled = true;
				refresh.Visibility = Visibility.Collapsed;
				SearchOptionsButton.Visibility = Visibility.Visible;
				bundled.IsChecked = true;
				PeekSearchBox.IsChecked = false;
			}
			else
			{
				Check(!_settingsCatalog!.Any(entry => entry.Title == L.SearchInstalledEverything || entry.Title == L.SearchDetectEverything), "absent Everything controls");
			}
			if (FindName("AdjustIconLayoutButton") is Button adjust)
			{
				foreach (string query in new[] { "图标大小", "图标间距", "水平间距", "垂直间距", "spjj", "horizontal spacing", "vertical spacing", "icon size" })
				{
					CheckTarget(query, adjust);
				}
				CheckTarget("默认图标大小", IconSizeBox);
			}
			else
			{
				CheckTarget("图标大小", IconSizeBox);
				Check(!_settingsCatalog!.Any(entry => entry.Title == L.SearchIconLayout), "absent layout dialog");
			}
			CheckTarget("自定义预览程序路径", PreviewCustomRadio, true);
			CheckTarget("Preview appearance", PreviewBuiltInRadio, true);
			CheckTarget("liquid glass", BackgroundBox, true);
			CheckTarget("自定义顺序", OverlaySettings.ModeBox, true);
			CheckTarget("分区间距", SnapBox, true);
			if (FindName("SnapGuidesBox") is CheckBox guides)
			{
				CheckTarget("对齐辅助线", SnapBox, true);
				Check(SearchGuidance.Text == L.SearchEnable(L.SnapLabel) && SnapBox.IsChecked == false && !guides.IsEnabled, "alignment guides prerequisite");
				SnapBox.IsChecked = true;
				foreach (string query in new[] { "对齐辅助线", "fzx", "智能对齐", "等间距", "snap guides", "alignment guides" })
				{
					CheckTarget(query, guides);
				}
				SnapBox.IsChecked = false;
				CheckTarget("alignment guides", SnapBox, true);
			}
			else
			{
				Check(!_settingsCatalog!.Any(entry => entry.Title == L.SearchSnapGuides), "absent alignment guides");
			}
			if (FindName("ScreenMarginSlider") is Slider margin)
			{
				CheckTarget("屏幕边缘留白", SnapBox, true);
				Check(SearchGuidance.Text == L.SearchEnable(L.SnapLabel) && SnapBox.IsChecked == false, "screen margin prerequisite");
				SnapBox.IsChecked = true;
				foreach (string query in new[] { "留白", "屏幕边距", "屏幕边缘间距", "pmlb", "screen margin", "screen edge margin" })
				{
					CheckTarget(query, margin);
				}
				CheckTarget("分区间距", SnapGapSlider);
				CheckTarget("zone spacing", SnapGapSlider);
				SnapBox.IsChecked = false;
				CheckTarget("屏幕留白", SnapBox, true);
			}
			else
			{
				Check(!_settingsCatalog!.Any(entry => entry.Title == L.SearchScreenMargin), "absent screen margin");
			}
			CheckTarget("快捷方式箭头", OverlaySettings.ShortcutArrowBox);
			CheckTarget("配置文件", DataDirText);
			CheckTarget("release notes", UpdateCard, true);
			Snapshot("last-page");
			CheckTarget("角标顺序", OverlaySettings.ModeBox);
			OverlaySettings.ShortcutArrowCard.Visibility = Visibility.Collapsed;
			OverlaySettings.OverlayListCard.Visibility = Visibility.Visible;
			CheckTarget("快捷方式箭头", OverlaySettings.CustomOrderTitle, true);
			OverlaySettings.ShortcutArrowCard.Visibility = Visibility.Visible;
			OverlaySettings.OverlayListCard.Visibility = Visibility.Collapsed;
			PreviewFollowBox.Visibility = Visibility.Visible;
			CheckTarget("Preview appearance", PreviewFollowBox, true);
			PreviewBackgroundPanel.Visibility = Visibility.Visible;
			CheckTarget("Preview appearance", PreviewBackgroundBox);
			RadiusChoicePanel.Visibility = Visibility.Visible;
			RadiusSliderPanel.Visibility = Visibility.Collapsed;
			CheckTarget("Corner radius", RadiusChoiceBox);
			RadiusSliderPanel.Visibility = Visibility.Visible;
			RadiusChoicePanel.Visibility = Visibility.Collapsed;
			CheckTarget("缩略图", ThumbnailExtensionsBox);
			var old = _highlight!;
			CheckTarget("透明度", OpacitySlider);
			Check(AdornerLayer.GetAdornerLayer(ThumbnailExtensionsBox).GetAdorners(ThumbnailExtensionsBox)?.Contains(old) != true, "old highlight removed");

			var catalog = _settingsCatalog!;
			Check(catalog.Select(item => item.Page).Distinct().SequenceEqual(Enum.GetValues<SettingsPage>()), "page coverage");
			foreach (var entry in catalog)
			{
				JumpToSetting(entry);
				UpdateLayout();
				var (target, hint) = entry.Locate();
				string label = $"{entry.Path} / {entry.Title}";
				Check(entry.Rank(PinyinMatcher.NormalizeQuery(entry.Title)) == 0, $"title {label}");
				Check(NavList.SelectedIndex == (int)entry.Page && entry.Path.StartsWith(L.SettingsPageName(entry.Page)), $"page {label}");
				Check(_highlight?.AdornedElement == target && !_highlight.IsHitTestVisible && !_capturingHotkey, $"highlight {label}");
				double y = target.TranslatePoint(new Point(), PageScroll).Y;
				Check(y >= -1 && y + Math.Min(target.ActualHeight, PageScroll.ViewportHeight) <= PageScroll.ViewportHeight + 1, $"scroll {label} {y} {target.ActualHeight}");
				Check((hint != null) == SearchGuidance.IsVisible, $"availability {label}");
			}
			Check(before == ReadSettings() && ThumbnailExtensionsBox.Text == edited, "jump changed settings");
			Check(ActivateCodeBox.Text == "PrivateDraftForChecks" && CustomPreviewPathBox.Text == "PrivatePreviewForChecks", "drafts preserved");

			Settings.DefaultColor = "#1E1E1E";
			_manager.RefreshAllAppearance();
			Width = 840;
			Height = 620;
			Search("图标");
			await Dispatcher.Yield(DispatcherPriority.ApplicationIdle);
			Snapshot("dark");
			CheckTarget("隐私模式的快捷键", PrivacyHotkeyBox);
			Snapshot("dark-jump");
			await Task.Delay(2200);
			Check(_highlight == null && !_highlightTimer.IsEnabled, "highlight expired");
			foreach (var (page, box) in new[] { (SettingsPage.General, HotkeyBox), (SettingsPage.Privacy, PrivacyHotkeyBox) })
			{
				ShowPage(page);
				UpdateLayout();
				Search("热键");
				box.Focus();
				Check(NavList.IsVisible && SettingsSearchBox.Text.Length == 0, $"restore navigation for capture {page}");
				Check(_capturingHotkey && Press(box, Key.F, true), $"capture {page}");
				Check(!_capturingHotkey && !SettingsSearchBox.IsKeyboardFocused && box.Text == "Ctrl+F", $"Ctrl+F recorded {page} {box.Text}");
			}
			return $"{count} checks, {catalog.Count} entries, {Enum.GetValues<SettingsPage>().Length} pages";
		}
	}
}
