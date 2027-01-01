using System.Collections.ObjectModel;
using System.ComponentModel;
using System.Diagnostics;
using System.Windows;
using System.Windows.Controls;
using System.Windows.Data;
using System.Windows.Input;
using System.Windows.Interop;
using System.Windows.Markup;
using System.Windows.Media;
using Microsoft.Win32;
using MyDesktop.Core;
using MyDesktop.Models;
using MyDesktop.Native;
using MyDesktop.Services;

namespace MyDesktop.Views;

internal partial class SettingsWindow : Window
{
	/// <summary>
	/// GitHub 上新建 Issue 的页面，先选「问题反馈」或「功能建议」模板。
	/// </summary>
	const string IssuesPage = "https://github.com/mizepeng/partita/issues/new/choose";

	/// <summary>
	/// 官网：中文界面打开中文首页，其他界面语言打开英文首页。
	/// </summary>
	static string WebsitePage => L.Current == UiLanguage.Chinese ? "https://mizepeng.github.io/partita/" : "https://mizepeng.github.io/partita/en/";

	/// <summary>
	/// 「使用说明」页的一组说明，界面按 Title、Items 绑定。
	/// </summary>
	internal sealed record HelpSection(string Title, string[] Items);

	static HelpSection[]? _help;

	/// <summary>
	/// 「使用说明」页的内容，按界面语言，第一次用到时生成。
	/// </summary>
	static HelpSection[] Help => _help ??= L.HelpSections().Select(s => new HelpSection(s.Title, s.Items)).ToArray();

	static readonly BackgroundEffect[] BackgroundChoices = Enum.GetValues<BackgroundEffect>();

	readonly FenceManager _manager;
	readonly ObservableCollection<OrganizeRule> _rules;
	bool _loading = true;
	// 打开设置窗口时已经存在的、要重启才完全生效的改动；关闭时只为这次新增的提示重启
	readonly List<string> _restartReasons;
	// 关闭时用户选了现在重启
	bool _restart;
	// 正在录入速览快捷键：这期间 Alt+空格等组合键不能弹出窗口的系统菜单
	bool _capturingHotkey;

	public SettingsWindow(FenceManager manager)
	{
		_manager = manager;
		InitializeComponent();
		manager.SettingsAppearance.Attach(this);
		InitSettingsSearch();
		var navItems = NavList.Items.OfType<ListBoxItem>().ToList();
		foreach (var page in Enum.GetValues<SettingsPage>())
		{
			navItems[(int)page].Content = L.SettingsPageName(page);
		}
		_rules = new ObservableCollection<OrganizeRule>(manager.Settings.Rules);
		RulesList.ItemsSource = _rules;
		_rules.CollectionChanged += (_, _) => UpdateAddFallbackButton();
		UpdateAddFallbackButton();
		// 在记事本里改完分类表切回来时，按新的表重新判断各条规则的类别提示
		Activated += (_, _) =>
		{
			if (IsLoaded && _fileAction == null)
			{
				RefreshFileSearch();
			}
			RefreshCategoryHints();
			// 打开设置后仍能通过分区菜单单独启用液态玻璃。
			UpdateBlurControls();
		};
		OverlaySettings.Bind(manager);
		manager.Glass.StatusChanged += UpdateGlassStatus;
		manager.Wallpaper.Changed += UpdateBlurControls;
		BackgroundBox.DropDownOpened += (_, _) => UpdateBlurControls();
		SettingsBackgroundBox.DropDownOpened += (_, _) => UpdateBlurControls();
		PreviewBackgroundBox.DropDownOpened += (_, _) => UpdateBlurControls();
		PreviewBackgroundBox.IsVisibleChanged += (_, _) => { if (PreviewBackgroundBox.IsVisible) UpdateBlurControls(); };
		BackgroundBox.IsVisibleChanged += (_, _) => { if (BackgroundBox.IsVisible) UpdateBlurControls(); };
		Closed += (_, _) =>
		{
			manager.Glass.StatusChanged -= UpdateGlassStatus;
			manager.Wallpaper.Changed -= UpdateBlurControls;
		};
		UpdateGlassStatus();
		LoadValues();
		BlockComboBoxWheel();
		_restartReasons = manager.RestartReasons();
		Loaded += (_, _) => _ = RefreshPreviewToolsAsync();
		Loaded += (_, _) => RefreshFileSearch();
		Closed += (_, _) =>
		{
			_fileScan?.Cancel();
			_fileAction?.Cancel();
		};
		InitSponsor();
		if (StoreEdition.IsStore)
		{
			UpdateCard.Visibility = Visibility.Collapsed;
			RustCard.Visibility = Visibility.Collapsed;
			StoreUpdateCard.Visibility = Visibility.Visible;
			return;
		}
		// 关掉设置窗口只退订，下载照常进行
		manager.Updater.StateChanged += RenderUpdate;
		Closed += (_, _) => manager.Updater.StateChanged -= RenderUpdate;
		RenderUpdate();
		InitRust();
	}

	/// <summary>
	/// 换成 Rust 版和试用它在同一张卡片里。自动更新、换版本、试用同时只能进行一个，任何一个的状态变了都要重画按钮。
	/// </summary>
	void InitRust()
	{
		_manager.EditionSwitch.StateChanged += RenderRust;
		_manager.RustTrial.StateChanged += RenderRust;
		_manager.Updater.StateChanged += RenderRust;
		Closed += (_, _) =>
		{
			_manager.EditionSwitch.StateChanged -= RenderRust;
			_manager.RustTrial.StateChanged -= RenderRust;
			_manager.Updater.StateChanged -= RenderRust;
		};
		RenderRust();
	}

	/// <summary>
	/// 下拉框没展开时滚轮不改选项（鼠标停在下拉框上滚动页面，很容易误改设置），交给页面滚动；展开后照常滚动选项列表。
	/// </summary>
	void BlockComboBoxWheel()
	{
		foreach (var box in new[] { LanguageBox, DoubleClickTargetBox, StartupVisibilityBox, StartupHideTargetBox, TabAlignmentBox,
				BackgroundBox, PreviewBackgroundBox, SettingsBackgroundBox, RadiusChoiceBox, IconSizeBox, FenceFontBox, DesktopFontBox, PrivacyRevealBox, OverlaySettings.ModeBox })
		{
			box.PreviewMouseWheel += ComboBox_PreviewMouseWheel;
		}
	}

	AppSettings Settings => _manager.Settings;

	void ComboBox_PreviewMouseWheel(object sender, MouseWheelEventArgs e)
	{
		if (sender is ComboBox { IsDropDownOpen: false } box)
		{
			e.Handled = true;
			// 阻止下拉框改选项，把滚轮交给父级，让设置页面照常滚动
			if (VisualTreeHelper.GetParent(box) is UIElement parent)
			{
				parent.RaiseEvent(new MouseWheelEventArgs(e.MouseDevice, e.Timestamp, e.Delta)
				{
					RoutedEvent = MouseWheelEvent,
					Source = box,
				});
			}
		}
	}

	/// <summary>
	/// 「关于」页的更新内容限高滚动：ScrollViewer 不论能不能滚都会吃掉滚轮，鼠标停在更新内容上时页面滚不动。
	/// 内容没超出限高、或已经滚到头时，把滚轮交给父级，让设置页面照常滚动。
	/// </summary>
	void UpdateNotesScroll_PreviewMouseWheel(object sender, MouseWheelEventArgs e)
	{
		var scroll = UpdateNotesScroll;
		bool atEdge = e.Delta > 0 ? scroll.VerticalOffset <= 0 : scroll.VerticalOffset >= scroll.ScrollableHeight;
		if (!atEdge)
		{
			return;
		}
		e.Handled = true;
		if (VisualTreeHelper.GetParent(scroll) is UIElement parent)
		{
			parent.RaiseEvent(new MouseWheelEventArgs(e.MouseDevice, e.Timestamp, e.Delta)
			{
				RoutedEvent = MouseWheelEvent,
				Source = scroll,
			});
		}
	}

	void LoadValues()
	{
		_loading = true;
		LanguageBox.ItemsSource = Enum.GetValues<LanguagePreference>().Select(L.LanguageName).ToList();
		LanguageBox.SelectedIndex = (int)Settings.Language;
		AutoStartBox.IsChecked = AutoStart.IsEnabled();
		HotkeyBox.Text = HotkeyText();
		PeekSearchBox.IsChecked = Settings.PeekShowSearch;
		PeekSearchLockedBox.IsChecked = Settings.PeekSearchLockedZones;
		LoadFileSearch();
		LoadPrivacy();
		DoubleClickBox.IsChecked = Settings.DoubleClickToHide;
		DoubleClickTargetBox.ItemsSource = Enum.GetValues<HideTarget>().Select(t => t.DisplayName()).ToList();
		DoubleClickTargetBox.SelectedIndex = (int)Settings.DoubleClickTarget;
		StartupVisibilityBox.ItemsSource = Enum.GetValues<StartupVisibility>().Select(v => v.DisplayName()).ToList();
		StartupVisibilityBox.SelectedIndex = (int)Settings.StartupVisibility;
		StartupHideTargetBox.ItemsSource = Enum.GetValues<HideTarget>().Select(t => t.DisplayName()).ToList();
		StartupHideTargetBox.SelectedIndex = (int)Settings.StartupHideTarget;
		UpdateStartupHideTargetBox();
		TabsFillBox.IsChecked = Settings.TabsFillWidth;
		TabAlignmentBox.ItemsSource = Enum.GetValues<TabAlignment>().Select(a => a.DisplayName()).ToList();
		TabAlignmentBox.SelectedIndex = (int)Settings.TabAlignment;
		TabAlignmentCard.IsEnabled = !Settings.TabsFillWidth;
		SwitchTabOnHoverBox.IsChecked = Settings.SwitchTabOnHover;
		TabHoverDelaySlider.Value = Settings.TabHoverDelay;
		CollapseDelaySlider.Value = Settings.CollapseDelay;
		ShowTitleBarsBox.IsChecked = Settings.ShowTitleBars;
		AutoHideBox.IsChecked = Settings.AutoHide;
		// 标题栏总开关关着时卷起后本来就藏起来，这一项不起作用
		AutoHideBox.IsEnabled = Settings.ShowTitleBars;
		AutoHideLineBox.IsChecked = Settings.AutoHideShowLine;
		UpdateAutoHideLineColor();
		AutoHideRevealDelaySlider.Value = Settings.AutoHideRevealDelay;
		DrawToCreateBox.IsChecked = Settings.DrawToCreate;
		DesktopMenuBox.IsChecked = Settings.DesktopContextMenu;
		ExpandOnHoverBox.IsChecked = Settings.ExpandOnHover;
		YieldAfterOpenBox.IsChecked = Settings.YieldAfterOpen;
		RaiseFenceOnClickBox.IsChecked = Settings.RaiseFenceOnClick;
		FenceSingleClickOpenBox.IsChecked = Settings.FenceSingleClickOpen;
		DesktopSingleClickOpenBox.IsChecked = Settings.DesktopSingleClickOpen;
		SnapBox.IsChecked = Settings.SnapToEdges;
		SnapGuidesBox.IsChecked = Settings.ShowSnapGuides;
		SnapGridBox.IsChecked = Settings.SnapToGrid;
		ShowHiddenBox.IsChecked = Settings.ShowHiddenFiles;
		PortalExplorerBox.IsChecked = Settings.OpenPortalFoldersInExplorer;
		AutoOrganizeBox.IsChecked = Settings.AutoOrganize;
		TextShadowBox.IsChecked = Settings.TextShadow;
		ContentOpacityBox.IsChecked = Settings.ContentFollowsOpacity;
		StaffInTitleBarBox.IsChecked = Settings.StaffInTitleBar;
		BarLinesBetweenTabsBox.IsChecked = Settings.BarLinesBetweenTabs;
		StaffBehindIconsBox.IsChecked = Settings.StaffBehindIcons;
		BackgroundBox.ItemsSource = BackgroundChoices.Select(b => new ComboBoxItem { Content = b.DisplayName() }).ToList();
		BackgroundBox.SelectedIndex = Array.IndexOf(BackgroundChoices, Settings.DefaultEffect);
		LoadSettingsAppearance();
		BorderBox.IsChecked = Settings.DefaultBorder;
		LoadFonts();
		FenceFontSizeSlider.Value = Settings.FenceFontSize;
		DesktopFontSizeSlider.Value = Settings.DesktopFontSize;
		OverlaySettings.LoadValues();
		ShowIconNamesBox.IsChecked = Settings.ShowIconNames;
		FollowTextScaleBox.IsChecked = Settings.FollowTextScale;
		ThumbnailExtensionsBox.Text = Settings.ThumbnailExtensions;
		HardwareAccelerationBox.IsChecked = Settings.HardwareAcceleration;
		FlightAnimationBox.IsChecked = Settings.FlightAnimation;
		AutoUpdateBox.IsChecked = Settings.AutoCheckUpdates;
		OpacitySlider.Value = Math.Round(Settings.DefaultOpacity * 100);
		RadiusSlider.Value = Settings.CornerRadius;
		RadiusChoiceBox.ItemsSource = RadiusChoices.Select(c => c.Name).ToList();
		LoadGlassMaterial();
		BlurRadiusSlider.Value = Settings.BlurRadius;
		UpdateBlurControls();
		SnapGapSlider.Value = Settings.SnapGap;
		ScreenMarginSlider.Value = Settings.SnapScreenMargin;
		LoadIconLayout();
		BuildColorSwatches();
		UpdateColorPreview();
		var version = typeof(App).Assembly.GetName().Version;
		VersionText.Text = L.VersionLabel(version?.ToString(3) ?? string.Empty);
		DataDirText.Text = AppPaths.DataDir;
		HelpList.ItemsSource = Help;
		LoadThanks();
		UpdateSliderTexts();
		// 快捷键被其他程序占用时，打开设置就能看到提示
		ApplyHotkey();
		ApplyPrivacyHotkey();
		LoadPreviewSettings();
		_loading = false;
	}

	int _previewScan;

	async Task RefreshPreviewToolsAsync()
	{
		int scan = ++_previewScan;
		try
		{
			var detected = await Task.Run(() => FilePreview.DetectAll(refresh: true));
			if (scan == _previewScan && IsLoaded)
			{
				ApplyPreviewToolStates(detected);
				_manager.ApplyMouseHookSettings();
			}
		}
		catch (Exception ex)
		{
			Log.Warn("重新检测预览工具失败", ex);
		}
	}

	void LoadPreviewSettings()
	{
		if (IsLoaded)
		{
			_ = RefreshPreviewToolsAsync();
		}
		else
		{
			PreviewQuickLookRadio.IsEnabled = PreviewPeekRadio.IsEnabled = PreviewSeerRadio.IsEnabled = PreviewPulseRadio.IsEnabled = false;
		}
		bool prevLoading = _loading;
		_loading = true;
		PreviewNoneRadio.IsChecked = Settings.PreviewTool == PreviewProvider.None;
		PreviewFollowBox.IsChecked = Settings.PreviewFollowsAppearance;
		LoadPreviewBackgrounds(PreviewBackgroundBox, Settings.PreviewBackground);
		UpdatePreviewOptions();
		PreviewBuiltInRadio.IsChecked = Settings.PreviewTool == PreviewProvider.BuiltIn;
		PreviewQuickLookRadio.IsChecked = Settings.PreviewTool == PreviewProvider.QuickLook;
		PreviewPeekRadio.IsChecked = Settings.PreviewTool == PreviewProvider.PowerToysPeek;
		PreviewSeerRadio.IsChecked = Settings.PreviewTool == PreviewProvider.Seer;
		PreviewPulseRadio.IsChecked = Settings.PreviewTool == PreviewProvider.Pulse;
		PreviewCustomRadio.IsChecked = Settings.PreviewTool == PreviewProvider.Custom;
		CustomPreviewPathBox.Text = Settings.CustomPreviewPath ?? string.Empty;
		CustomPreviewArgsBox.Text = Settings.CustomPreviewArgs;
		PreviewCustomPanel.Visibility = Settings.PreviewTool == PreviewProvider.Custom ? Visibility.Visible : Visibility.Collapsed;
		UpdatePulseHint();
		_loading = prevLoading;
	}

	void ApplyPreviewToolStates(IReadOnlyList<DetectedPreviewTool> detected)
	{
		ApplyToolRadioState(PreviewQuickLookRadio, PreviewQuickLookStatus, detected.First(t => t.Provider == PreviewProvider.QuickLook), PreviewProvider.QuickLook);
		ApplyToolRadioState(PreviewPeekRadio, PreviewPeekStatus, detected.First(t => t.Provider == PreviewProvider.PowerToysPeek), PreviewProvider.PowerToysPeek);
		ApplyToolRadioState(PreviewSeerRadio, PreviewSeerStatus, detected.First(t => t.Provider == PreviewProvider.Seer), PreviewProvider.Seer);
		var pulse = detected.First(t => t.Provider == PreviewProvider.Pulse);
		ApplyToolRadioState(PreviewPulseRadio, PreviewPulseStatus, pulse, PreviewProvider.Pulse);
		_pulseTool = pulse;
		PreviewPulseHint.Text = pulse.SetupHint ?? string.Empty;
		UpdatePulseHint();
	}

	DetectedPreviewTool? _pulseTool;

	void UpdatePulseHint()
	{
		bool show = Settings.PreviewTool == PreviewProvider.Pulse && PreviewPulseHint.Text.Length > 0;
		PreviewPulsePanel.Visibility = show ? Visibility.Visible : Visibility.Collapsed;
		InstallPulse.Visibility = _pulseTool?.Extension == PulseExtensionState.Installable ? Visibility.Visible : Visibility.Collapsed;
		ExportPulse.Visibility = PulseExtension.Available && _pulseTool?.Extension is PulseExtensionState.Installable or PulseExtensionState.Manual
				? Visibility.Visible : Visibility.Collapsed;
	}

	async void InstallPulse_Click(object sender, RoutedEventArgs e)
	{
		if (Settings.PreviewTool != PreviewProvider.Pulse || _pulseTool is not { Extension: PulseExtensionState.Installable, ExePath: string exe }
				|| MessageDialog.Show(_manager, L.PreviewPulse, L.PulseConsent, L.PulseInstall, L.Cancel) != 0)
		{
			return;
		}
		InstallPulse.IsEnabled = false;
		try
		{
			await Task.Run(() => PulseExtension.Install(exe));
		}
		catch (Exception ex)
		{
			Log.Warn("Pulse 插件安装失败", ex);
			if (IsLoaded)
			{
				MessageDialog.Show(_manager, L.PreviewPulse, L.PulseFailed, L.Ok);
			}
		}
		finally
		{
			if (IsLoaded)
			{
				InstallPulse.IsEnabled = true;
				await RefreshPreviewToolsAsync();
			}
		}
	}

	void ExportPulse_Click(object sender, RoutedEventArgs e)
	{
		var dialog = new SaveFileDialog { FileName = PulseExtension.FileName, DefaultExt = ".pulse-ext", Title = L.PulseExport };
		if (dialog.ShowDialog(this) == true)
		{
			try
			{
				PulseExtension.Export(dialog.FileName);
				MessageDialog.Show(_manager, L.PreviewPulse, L.PulseExported, L.Ok);
			}
			catch (Exception ex)
			{
				Log.Warn("Pulse 插件导出失败", ex);
				MessageDialog.Show(_manager, L.PreviewPulse, L.PulseFailed, L.Ok);
			}
		}
	}

	void ApplyToolRadioState(RadioButton radio, TextBlock status, DetectedPreviewTool tool, PreviewProvider provider)
	{
		status.Text = tool.StatusText;
		bool enabled = tool.Installed || Settings.PreviewTool == provider;
		radio.IsEnabled = enabled;
		radio.Opacity = enabled ? 1 : 0.5;
	}

	void PreviewFollow_Click(object sender, RoutedEventArgs e)
	{
		Settings.PreviewFollowsAppearance = PreviewFollowBox.IsChecked == true;
		ApplyPreviewOptions();
	}

	static int BackgroundIndex(BackgroundEffect? effect) => effect.HasValue ? Array.IndexOf(BackgroundChoices, effect.Value) + 1 : 0;

	void LoadSettingsAppearance()
	{
		SettingsFollowBox.IsChecked = Settings.SettingsFollowsAppearance;
		SettingsBackgroundPanel.Visibility = Settings.SettingsFollowsAppearance ? Visibility.Collapsed : Visibility.Visible;
		LoadPreviewBackgrounds(SettingsBackgroundBox, Settings.SettingsBackground, L.SettingsSystemDefault);
	}

	void SettingsFollow_Click(object sender, RoutedEventArgs e)
	{
		ClearSearchHighlight();
		Settings.SettingsFollowsAppearance = SettingsFollowBox.IsChecked == true;
		SettingsBackgroundPanel.Visibility = Settings.SettingsFollowsAppearance ? Visibility.Collapsed : Visibility.Visible;
		_manager.SettingsAppearance.Refresh();
		_manager.SaveSoon();
	}

	void SettingsBackground_SelectionChanged(object sender, SelectionChangedEventArgs e)
	{
		if (Settings.SettingsFollowsAppearance || !TrySelectBackground(SettingsBackgroundBox, Settings.SettingsBackground, out var effect))
		{
			return;
		}
		Settings.SettingsBackground = effect;
		_manager.SettingsAppearance.Refresh();
		_manager.SaveSoon();
	}

	internal static void LoadPreviewBackgrounds(ComboBox box, BackgroundEffect? selected, string? defaultLabel = null)
	{
		box.ItemsSource = new[] { new ComboBoxItem { Content = defaultLabel ?? L.PreviewDefault } }
				.Concat(BackgroundChoices.Select(b => new ComboBoxItem { Content = b.DisplayName(), Tag = b })).ToList();
		box.SelectedIndex = BackgroundIndex(selected);
	}

	void PreviewBackground_SelectionChanged(object sender, SelectionChangedEventArgs e)
	{
		if (Settings.PreviewFollowsAppearance || !TrySelectBackground(PreviewBackgroundBox, Settings.PreviewBackground, out var effect))
		{
			return;
		}
		Settings.PreviewBackground = effect;
		ApplyPreviewOptions();
	}

	// 下拉框展开期间也可能切换壁纸。两个独立偏好都只拒绝新的毛玻璃选择，保留已有的值。
	bool TrySelectBackground(ComboBox box, BackgroundEffect? previous, out BackgroundEffect? effect)
	{
		effect = null;
		if (_loading || box.SelectedItem is not ComboBoxItem item)
		{
			return false;
		}
		effect = item.Tag as BackgroundEffect?;
		if (effect == BackgroundEffect.Blur && WallpaperBlur.HasLiveWallpaper())
		{
			_loading = true;
			box.SelectedIndex = BackgroundIndex(previous);
			_loading = false;
			UpdateBlurControls();
			return false;
		}
		return true;
	}

	void UpdatePreviewOptions()
	{
		bool builtin = Settings.PreviewTool == PreviewProvider.BuiltIn;
		PreviewFollowBox.Visibility = builtin ? Visibility.Visible : Visibility.Collapsed;
		PreviewBackgroundPanel.Visibility = builtin && !Settings.PreviewFollowsAppearance ? Visibility.Visible : Visibility.Collapsed;
		PreviewBackgroundHint.Visibility = Settings.UsesPreviewCapture() ? Visibility.Visible : Visibility.Collapsed;
	}

	void ApplyPreviewOptions()
	{
		UpdatePreviewOptions();
		_manager.Preview.SettingsChanged(Settings);
		_manager.Preview.RefreshAppearance();
		UpdateGlassStatus();
		_manager.SaveSoon();
	}

	void PreviewTool_Click(object sender, RoutedEventArgs e)
	{
		if (_loading)
		{
			return;
		}
		Settings.PreviewTool = sender switch
		{
			_ when ReferenceEquals(sender, PreviewNoneRadio) => PreviewProvider.None,
			_ when ReferenceEquals(sender, PreviewBuiltInRadio) => PreviewProvider.BuiltIn,
			_ when ReferenceEquals(sender, PreviewQuickLookRadio) => PreviewProvider.QuickLook,
			_ when ReferenceEquals(sender, PreviewPeekRadio) => PreviewProvider.PowerToysPeek,
			_ when ReferenceEquals(sender, PreviewSeerRadio) => PreviewProvider.Seer,
			_ when ReferenceEquals(sender, PreviewPulseRadio) => PreviewProvider.Pulse,
			_ when ReferenceEquals(sender, PreviewCustomRadio) => PreviewProvider.Custom,
			_ => Settings.PreviewTool,
		};
		PreviewCustomPanel.Visibility = Settings.PreviewTool == PreviewProvider.Custom ? Visibility.Visible : Visibility.Collapsed;
		UpdatePreviewOptions();
		UpdatePulseHint();
		_manager.ApplyMouseHookSettings();
		UpdateGlassStatus();
		_manager.SaveSoon();
	}

	async void RefreshPreviewTools_Click(object sender, RoutedEventArgs e)
	{
		await RefreshPreviewToolsAsync();
	}

	void BrowseCustomPreview_Click(object sender, RoutedEventArgs e)
	{
		var dialog = new OpenFileDialog
		{
			Title = L.PickPreviewProgram,
			Filter = L.ExeFilter,
		};
		if (dialog.ShowDialog(this) != true)
		{
			return;
		}
		CustomPreviewPathBox.Text = dialog.FileName;
		Settings.CustomPreviewPath = dialog.FileName;
		_manager.ApplyMouseHookSettings();
		_manager.SaveSoon();
	}

	void CustomPreview_LostFocus(object sender, RoutedEventArgs e)
	{
		if (_loading)
		{
			return;
		}
		Settings.CustomPreviewPath = string.IsNullOrWhiteSpace(CustomPreviewPathBox.Text) ? null : CustomPreviewPathBox.Text.Trim();
		Settings.CustomPreviewArgs = string.IsNullOrWhiteSpace(CustomPreviewArgsBox.Text) ? "\"{path}\"" : CustomPreviewArgsBox.Text;
		_manager.ApplyMouseHookSettings();
		_manager.SaveSoon();
	}

	protected override void OnSourceInitialized(EventArgs e)
	{
		base.OnSourceInitialized(e);
		HwndSource.FromHwnd(new WindowInteropHelper(this).Handle)?.AddHook(WndProc);
	}

	protected override void OnClosing(CancelEventArgs e)
	{
		base.OnClosing(e);
		// 程序退出时也会关闭设置窗口，这时不问
		if (e.Cancel || _manager.ShuttingDown)
		{
			return;
		}
		var reasons = _manager.RestartReasons().Except(_restartReasons).ToList();
		if (reasons.Count > 0)
		{
			_restart = MessageDialog.Show(_manager, L.RestartAppTitle, L.RestartAppMessage(reasons), L.RestartAppNow, L.Later) == 0;
		}
	}

	protected override void OnClosed(EventArgs e)
	{
		_previewScan++;
		SaveRules();
		base.OnClosed(e);
		if (_restart)
		{
			Dispatcher.BeginInvoke(App.Current.Restart);
		}
	}

	IntPtr WndProc(IntPtr hwnd, int msg, IntPtr wParam, IntPtr lParam, ref bool handled)
	{
		// 录入快捷键时按下 Alt+某键，系统会接着发 WM_SYSCHAR 弹出窗口菜单或发出提示音，这里吞掉
		if (_capturingHotkey && msg == NativeMethods.WM_SYSCHAR)
		{
			handled = true;
		}
		return IntPtr.Zero;
	}

	void NavList_SelectionChanged(object sender, SelectionChangedEventArgs e)
	{
		// InitializeComponent 期间导航先于页面创建，此时页面还是 null
		if (GeneralPage == null)
		{
			return;
		}
		ClearSearchHighlight();
		var pages = new[] { GeneralPage, DesktopPage, FencesPage, AppearancePage, PrivacyPage, OverlaysPage, RulesPage, BackupPage, ResetDefaultsPage, HelpPage, ThanksPage, AboutPage };
		for (int i = 0; i < pages.Length; i++)
		{
			pages[i].Visibility = i == NavList.SelectedIndex ? Visibility.Visible : Visibility.Collapsed;
		}
		// 设置窗口开着时也可能自动备份（如删除分区），每次切过来都重新列出
		if (BackupPage.Visibility == Visibility.Visible)
		{
			LoadBackups();
		}
	}

	#region 常规

	void AutoStartBox_Click(object sender, RoutedEventArgs e)
	{
		if (!_manager.SetAutoStart(AutoStartBox.IsChecked == true))
		{
			AutoStartBox.IsChecked = AutoStart.IsEnabled();
		}
	}

	string HotkeyText() => string.IsNullOrEmpty(Settings.PeekHotkey) ? L.HotkeyNotSet : Settings.PeekHotkey;

	void HotkeyBox_GotKeyboardFocus(object sender, KeyboardFocusChangedEventArgs e)
	{
		_capturingHotkey = true;
		_manager.SuspendPeekHotkey();
		HotkeyBox.Text = L.HotkeyPress;
	}

	/// <summary>
	/// 录完（或点了别处）重新注册快捷键，被其他程序占用时在下面提示。
	/// </summary>
	void HotkeyBox_LostKeyboardFocus(object sender, KeyboardFocusChangedEventArgs e)
	{
		_capturingHotkey = false;
		HotkeyBox.Text = HotkeyText();
		ApplyHotkey();
	}

	void HotkeyBox_PreviewKeyDown(object sender, KeyEventArgs e)
	{
		var key = e.Key == Key.System ? e.SystemKey : e.Key;
		// 单按 Tab 照常切换焦点，免得困在录入框里
		if (key == Key.Tab && Keyboard.Modifiers == ModifierKeys.None)
		{
			return;
		}
		e.Handled = true;
		if (key == Key.Escape)
		{
			EndHotkeyCapture();
			return;
		}
		var hotkey = new Hotkey(Keyboard.Modifiers, key);
		if (!hotkey.IsValid)
		{
			// 只按了修饰键，或少了 Ctrl、Alt、Win：先显示已按下的修饰键，等用户按全
			HotkeyBox.Text = Keyboard.Modifiers == ModifierKeys.None ? L.HotkeyPress : Hotkey.ModifiersText(Keyboard.Modifiers);
			return;
		}
		Settings.PeekHotkey = hotkey.ToString();
		_manager.SaveSoon();
		EndHotkeyCapture();
	}

	void ClearHotkey_Click(object sender, RoutedEventArgs e)
	{
		Settings.PeekHotkey = string.Empty;
		_manager.SaveSoon();
		HotkeyBox.Text = HotkeyText();
		ApplyHotkey();
	}

	/// <summary>
	/// 把焦点从录入框移开，触发重新注册。
	/// </summary>
	void EndHotkeyCapture() => Keyboard.Focus(NavList);

	void ApplyHotkey()
	{
		bool ok = _manager.ApplyPeekHotkey();
		HotkeyStatus.Text = L.HotkeyInUse(Settings.PeekHotkey);
		HotkeyStatus.Visibility = ok ? Visibility.Collapsed : Visibility.Visible;
	}

	void LoadPrivacy()
	{
		PrivacyModeBox.IsChecked = Settings.PrivacyMode;
		foreach (var area in Enum.GetValues<PrivacyArea>())
		{
			var content = Settings.PrivacyAreas.For(area);
			var (icons, names, titles) = PrivacyBoxes(area);
			icons.IsChecked = content.Icons;
			names.IsChecked = content.Names;
			if (titles != null)
			{
				titles.IsChecked = content.Titles;
			}
		}
		UpdatePrivacyNothingHint();
		PrivacyRevealBox.ItemsSource = Enum.GetValues<PrivacyReveal>().Select(r => r.DisplayName()).ToList();
		PrivacyRevealBox.SelectedIndex = (int)Settings.PrivacyReveal;
		PrivacyHotkeyBox.Text = PrivacyHotkeyText();
		PrivacyBlurLevelSlider.Value = Settings.PrivacyBlurLevel;
		PrivacyBlurLevelText.Text = $"{Settings.PrivacyBlurLevel}";
		LoadFenceLock();
	}

	// 正在按设置摆解锁方式的下拉框，这时的选择变化不当成用户操作
	bool _fenceLockLoading;

	void LoadFenceLock()
	{
		bool hasPassword = Settings.FenceLockPassword != null;
		bool hello = Settings.FenceLockMethod == FenceLockMethod.WindowsHello;
		FenceLockPasswordButton.Content = L.FenceLockPasswordButton(hasPassword, hello);
		ClearFenceLockPasswordButton.IsEnabled = hasPassword;
		int locked = Settings.Fences.Count(f => f.PasswordLocked);
		FenceLockStatus.Text = L.FenceLockStatus(hello, hasPassword, locked);
		_fenceLockLoading = true;
		FenceLockMethodBox.SelectedIndex = (int)Settings.FenceLockMethod;
		// 配置里手动改成了列表里没有的秒数时，按原值加一项显示
		var delays = RelockDelays.ToList();
		if (!delays.Contains(Settings.FenceRelockSeconds))
		{
			delays.Add(Settings.FenceRelockSeconds);
			delays.Sort();
		}
		FenceRelockBox.ItemsSource = delays.Select(RelockDelayText).ToList();
		FenceRelockBox.Tag = delays;
		FenceRelockBox.SelectedIndex = delays.IndexOf(Settings.FenceRelockSeconds);
		_fenceLockLoading = false;
		CheckWindowsHello();
	}

	/// <summary>
	/// 看这台电脑上 Windows Hello 能不能用：没设置（很多用户没开）、没有设备、被策略禁用时选项灰掉并写出原因；
	/// 已经选了 Hello 却用不了时提示会改用备用密码（或者没法解锁）。
	/// </summary>
	async void CheckWindowsHello()
	{
		WindowsHello.Availability availability;
		try
		{
			availability = await WindowsHello.CheckAvailabilityAsync();
		}
		catch (Exception ex)
		{
			Log.Warn("检查 Windows Hello 是否可用失败", ex);
			FenceLockHelloItem.IsEnabled = Settings.FenceLockMethod == FenceLockMethod.WindowsHello;
			ShowHelloStatus(L.HelloCheckFailed(ex.Message));
			return;
		}
		bool available = availability == WindowsHello.Availability.Available;
		// 已经选着 Hello 的不灰掉，免得下拉框里当前选项变成不可选
		FenceLockHelloItem.IsEnabled = available || Settings.FenceLockMethod == FenceLockMethod.WindowsHello;
		if (available)
		{
			ShowHelloStatus(null);
		}
		else if (Settings.FenceLockMethod == FenceLockMethod.WindowsHello)
		{
			ShowHelloStatus(Settings.FenceLockPassword != null
					? L.HelloUnavailableUseBackup(WindowsHello.Describe(availability))
					: L.HelloUnavailableNoBackup(WindowsHello.Describe(availability)));
		}
		else
		{
			ShowHelloStatus(L.HelloNotSelectable(WindowsHello.Describe(availability)));
		}
	}

	void ShowHelloStatus(string? text)
	{
		FenceLockHelloStatus.Text = text ?? string.Empty;
		FenceLockHelloStatus.Visibility = text == null ? Visibility.Collapsed : Visibility.Visible;
	}

	// 「鼠标离开后多久重新锁上」的选项（秒）
	static readonly double[] RelockDelays = [0, 1, 3, 5, 10, 30, 60, 300];

	static string RelockDelayText(double seconds) => seconds switch
	{
		0 => L.RelockImmediately,
		>= 60 when seconds % 60 == 0 => L.Minutes(seconds / 60),
		_ => L.Seconds(seconds),
	};

	void FenceRelockBox_SelectionChanged(object sender, SelectionChangedEventArgs e)
	{
		if (_fenceLockLoading || FenceRelockBox.SelectedIndex < 0 || FenceRelockBox.Tag is not List<double> delays)
		{
			return;
		}
		Settings.FenceRelockSeconds = delays[FenceRelockBox.SelectedIndex];
		Log.Info($"分区密码锁：鼠标离开后 {Settings.FenceRelockSeconds} 秒重新锁上");
		_manager.SaveSoon();
	}

	async void FenceLockMethodBox_SelectionChanged(object sender, SelectionChangedEventArgs e)
	{
		if (_fenceLockLoading || FenceLockMethodBox.SelectedIndex < 0)
		{
			return;
		}
		try
		{
			await _manager.SetFenceLockMethodAsync((FenceLockMethod)FenceLockMethodBox.SelectedIndex, new WindowInteropHelper(this).Handle);
		}
		catch (Exception ex)
		{
			Log.Error("更换分区密码锁的解锁方式失败", ex);
			MessageDialog.Show(_manager, L.LockMethodTitle, L.LockMethodChangeFailed(ex.Message), L.Ok);
		}
		// 没换成（取消、验证没通过、Hello 用不了）时下拉框回到原来的选项
		LoadFenceLock();
	}

	void FenceLockPasswordButton_Click(object sender, RoutedEventArgs e)
	{
		if (_manager.ChangeFenceLockPassword())
		{
			LoadFenceLock();
		}
	}

	void ClearFenceLockPasswordButton_Click(object sender, RoutedEventArgs e)
	{
		if (_manager.ClearFenceLockPassword())
		{
			LoadFenceLock();
		}
	}

	void PrivacyBlurLevelSlider_ValueChanged(object sender, RoutedPropertyChangedEventArgs<double> e)
	{
		if (_loading || PrivacyBlurLevelText == null)
		{
			return;
		}
		Settings.PrivacyBlurLevel = (int)PrivacyBlurLevelSlider.Value;
		PrivacyBlurLevelText.Text = $"{Settings.PrivacyBlurLevel}";
		_manager.SaveSoon();
		_manager.ApplyPrivacy();
	}

	/// <summary>
	/// 在托盘菜单、快捷键或桌面右键菜单里开关了隐私模式时同步勾选框。
	/// </summary>
	public void RefreshPrivacyMode()
	{
		RefreshFileSearch();
		_loading = true;
		PrivacyModeBox.IsChecked = Settings.PrivacyMode;
		_loading = false;
	}

	void PrivacyModeBox_Click(object sender, RoutedEventArgs e) => _manager.SetPrivacyMode(PrivacyModeBox.IsChecked == true);

	void PrivacyOption_Changed(object sender, RoutedEventArgs e)
	{
		if (_loading || PrivacyRevealBox.SelectedIndex < 0)
		{
			return;
		}
		foreach (var area in Enum.GetValues<PrivacyArea>())
		{
			var content = Settings.PrivacyAreas.For(area);
			var (icons, names, titles) = PrivacyBoxes(area);
			content.Icons = icons.IsChecked == true;
			content.Names = names.IsChecked == true;
			content.Titles = titles?.IsChecked == true;
		}
		UpdatePrivacyNothingHint();
		Settings.PrivacyReveal = (PrivacyReveal)PrivacyRevealBox.SelectedIndex;
		_manager.SaveSoon();
		_manager.ApplyPrivacy();
	}

	/// <summary>
	/// 隐私模式页上一个区域那张卡片的勾选框；桌面图标没有分区标题，Titles 为 null。
	/// </summary>
	(CheckBox Icons, CheckBox Names, CheckBox? Titles) PrivacyBoxes(PrivacyArea area)
	{
		return area switch
		{
			PrivacyArea.DesktopIcons => (PrivacyDesktopIconsIconsBox, PrivacyDesktopIconsNamesBox, null),
			PrivacyArea.DesktopFences => (PrivacyDesktopFencesIconsBox, PrivacyDesktopFencesNamesBox, PrivacyDesktopFencesTitlesBox),
			PrivacyArea.PortalFences => (PrivacyPortalFencesIconsBox, PrivacyPortalFencesNamesBox, PrivacyPortalFencesTitlesBox),
			PrivacyArea.SmartFences => (PrivacySmartFencesIconsBox, PrivacySmartFencesNamesBox, PrivacySmartFencesTitlesBox),
		};
	}

	/// <summary>
	/// 四个区域一项都没勾时提示打开隐私模式也不会打码。
	/// </summary>
	void UpdatePrivacyNothingHint()
	{
		bool any = Enum.GetValues<PrivacyArea>().Any(area => Settings.PrivacyAreas.For(area) is { } content && (content.Icons || content.Names || content.Titles));
		PrivacyNothingHint.Visibility = any ? Visibility.Collapsed : Visibility.Visible;
	}

	string PrivacyHotkeyText() => string.IsNullOrEmpty(Settings.PrivacyHotkey) ? L.HotkeyNotSet : Settings.PrivacyHotkey;

	void PrivacyHotkeyBox_GotKeyboardFocus(object sender, KeyboardFocusChangedEventArgs e)
	{
		_capturingHotkey = true;
		_manager.SuspendPrivacyHotkey();
		PrivacyHotkeyBox.Text = L.HotkeyPress;
	}

	/// <summary>
	/// 录完（或点了别处）重新注册快捷键，被其他程序占用时在下面提示。
	/// </summary>
	void PrivacyHotkeyBox_LostKeyboardFocus(object sender, KeyboardFocusChangedEventArgs e)
	{
		_capturingHotkey = false;
		PrivacyHotkeyBox.Text = PrivacyHotkeyText();
		ApplyPrivacyHotkey();
	}

	void PrivacyHotkeyBox_PreviewKeyDown(object sender, KeyEventArgs e)
	{
		var key = e.Key == Key.System ? e.SystemKey : e.Key;
		// 单按 Tab 照常切换焦点，免得困在录入框里
		if (key == Key.Tab && Keyboard.Modifiers == ModifierKeys.None)
		{
			return;
		}
		e.Handled = true;
		if (key == Key.Escape)
		{
			EndHotkeyCapture();
			return;
		}
		var hotkey = new Hotkey(Keyboard.Modifiers, key);
		if (!hotkey.IsValid)
		{
			// 只按了修饰键，或少了 Ctrl、Alt、Win：先显示已按下的修饰键，等用户按全
			PrivacyHotkeyBox.Text = Keyboard.Modifiers == ModifierKeys.None ? L.HotkeyPress : Hotkey.ModifiersText(Keyboard.Modifiers);
			return;
		}
		Settings.PrivacyHotkey = hotkey.ToString();
		_manager.SaveSoon();
		EndHotkeyCapture();
	}

	void ClearPrivacyHotkey_Click(object sender, RoutedEventArgs e)
	{
		Settings.PrivacyHotkey = string.Empty;
		_manager.SaveSoon();
		PrivacyHotkeyBox.Text = PrivacyHotkeyText();
		ApplyPrivacyHotkey();
	}

	void ApplyPrivacyHotkey()
	{
		bool ok = _manager.ApplyPrivacyHotkey();
		PrivacyHotkeyStatus.Text = L.HotkeyInUse(Settings.PrivacyHotkey);
		PrivacyHotkeyStatus.Visibility = ok ? Visibility.Collapsed : Visibility.Visible;
	}

	async void PeekSearchLockedBox_Click(object sender, RoutedEventArgs e)
	{
		bool enabled = PeekSearchLockedBox.IsChecked == true;
		if (enabled && Settings.Fences.Any(f => !f.IsPortal && f.PasswordLocked))
		{
			// 验证通过前保持关闭，避免只要能打开设置就能绕过已有密码锁。
			PeekSearchLockedBox.IsChecked = false;
			PeekSearchLockedBox.IsEnabled = false;
			try
			{
				if (!await _manager.VerifyFenceLockAsync(null, L.PeekSearchLockedLabel, L.PeekSearchLockedVerify) || !IsLoaded)
				{
					return;
				}
				PeekSearchLockedBox.IsChecked = true;
			}
			catch (Exception ex)
			{
				Log.Error("验证加锁分区搜索权限失败", ex);
				MessageDialog.Show(_manager, L.PasswordLockTitle, L.VerifyFailed(ex.Message), L.Ok);
				return;
			}
			finally
			{
				PeekSearchLockedBox.IsEnabled = true;
			}
		}
		_manager.SetPeekSearchLockedZones(enabled);
		_manager.SaveSoon();
	}

	void Setting_Changed(object sender, RoutedEventArgs e)
	{
		if (_loading)
		{
			return;
		}
		bool showHidden = ShowHiddenBox.IsChecked == true;
		bool textShadow = TextShadowBox.IsChecked == true;
		bool hiddenChanged = Settings.ShowHiddenFiles != showHidden;
		bool shadowChanged = Settings.TextShadow != textShadow;
		bool border = BorderBox.IsChecked == true;
		bool borderChanged = Settings.DefaultBorder != border;
		bool contentOpacity = ContentOpacityBox.IsChecked == true;
		bool contentOpacityChanged = Settings.ContentFollowsOpacity != contentOpacity;
		Settings.ContentFollowsOpacity = contentOpacity;
		bool staffTitle = StaffInTitleBarBox.IsChecked == true;
		bool staffBars = BarLinesBetweenTabsBox.IsChecked == true;
		bool staffIcons = StaffBehindIconsBox.IsChecked == true;
		bool staffChanged = Settings.StaffInTitleBar != staffTitle || Settings.BarLinesBetweenTabs != staffBars || Settings.StaffBehindIcons != staffIcons;
		Settings.StaffInTitleBar = staffTitle;
		Settings.BarLinesBetweenTabs = staffBars;
		Settings.StaffBehindIcons = staffIcons;
		bool desktopMenu = DesktopMenuBox.IsChecked == true;
		bool desktopMenuChanged = Settings.DesktopContextMenu != desktopMenu;
		bool names = ShowIconNamesBox.IsChecked == true;
		bool namesChanged = Settings.ShowIconNames != names;
		bool followScale = FollowTextScaleBox.IsChecked == true;
		bool followScaleChanged = Settings.FollowTextScale != followScale;
		Settings.FollowTextScale = followScale;
		bool hardware = HardwareAccelerationBox.IsChecked == true;
		bool hardwareChanged = Settings.HardwareAcceleration != hardware;
		Settings.FlightAnimation = FlightAnimationBox.IsChecked == true;
		Settings.PeekShowSearch = PeekSearchBox.IsChecked == true;
		if (sender == PeekSearchBox)
		{
			if (!Settings.PeekShowSearch && !Settings.UseExternalEverything)
			{
				_stopBundled();
			}
			_manager.RefreshPeekSearch();
			RefreshFileSearch();
		}
		Settings.DoubleClickToHide = DoubleClickBox.IsChecked == true;
		Settings.DrawToCreate = DrawToCreateBox.IsChecked == true;
		Settings.ExpandOnHover = ExpandOnHoverBox.IsChecked == true;
		Settings.YieldAfterOpen = YieldAfterOpenBox.IsChecked == true;
		Settings.RaiseFenceOnClick = RaiseFenceOnClickBox.IsChecked == true;
		Settings.FenceSingleClickOpen = FenceSingleClickOpenBox.IsChecked == true;
		Settings.DesktopSingleClickOpen = DesktopSingleClickOpenBox.IsChecked == true;
		Settings.SnapToEdges = SnapBox.IsChecked == true;
		Settings.ShowSnapGuides = SnapGuidesBox.IsChecked == true;
		Settings.SnapToGrid = SnapGridBox.IsChecked == true;
		Settings.AutoOrganize = AutoOrganizeBox.IsChecked == true;
		Settings.ShowHiddenFiles = showHidden;
		Settings.OpenPortalFoldersInExplorer = PortalExplorerBox.IsChecked == true;
		Settings.TextShadow = textShadow;
		Settings.DefaultBorder = border;
		Settings.DesktopContextMenu = desktopMenu;
		Settings.ShowIconNames = names;
		Settings.HardwareAcceleration = hardware;
		Settings.AutoCheckUpdates = AutoUpdateBox.IsChecked == true;
		_manager.ApplyMouseHookSettings();
		_manager.Organizer.ApplyWatchSetting();
		if (desktopMenuChanged)
		{
			DesktopMenu.Apply(desktopMenu);
		}
		if (hiddenChanged)
		{
			_manager.RefreshAllItems();
		}
		if (shadowChanged || borderChanged || contentOpacityChanged || staffChanged)
		{
			_manager.RefreshAllAppearance();
		}
		if (namesChanged)
		{
			_manager.RefreshAllViewMode();
		}
		if (followScaleChanged)
		{
			_manager.ApplyFonts();
		}
		if (hardwareChanged)
		{
			if (!hardware)
			{
				_manager.GlassEditor?.Close();
			}
			FenceManager.ApplyRenderMode(hardware);
			_manager.RefreshAllAppearance();
			UpdateBlurControls();
		}
		_manager.SaveSoon();
	}

	void ThumbnailExtensionsBox_KeyDown(object sender, KeyEventArgs e)
	{
		if (e.Key == Key.Enter)
		{
			ApplyThumbnailExtensions(ThumbnailExtensionsBox.Text);
		}
	}

	void ThumbnailExtensionsBox_LostFocus(object sender, RoutedEventArgs e) => ApplyThumbnailExtensions(ThumbnailExtensionsBox.Text);

	void ResetThumbnailExtensions_Click(object sender, RoutedEventArgs e)
	{
		ThumbnailExtensionsBox.Text = AppSettings.DefaultThumbnailExtensions;
		ApplyThumbnailExtensions(AppSettings.DefaultThumbnailExtensions);
	}

	/// <summary>
	/// 扩展名集合变了才重新加载图标；只改了分隔符、大小写或点时只保存文字。
	/// </summary>
	void ApplyThumbnailExtensions(string text)
	{
		if (_loading || text == Settings.ThumbnailExtensions)
		{
			return;
		}
		bool changed = !OrganizeRule.ParseExtensions(text).SetEquals(OrganizeRule.ParseExtensions(Settings.ThumbnailExtensions));
		Settings.ThumbnailExtensions = text;
		if (changed)
		{
			_manager.ApplyThumbnails();
		}
		_manager.SaveSoon();
	}

	/// <summary>
	/// 改界面语言：保存后，生效语言真的变了才问要不要重启（如中文 Windows 上从简体中文改成跟随系统就不用）；
	/// 选「稍后」的话，关闭设置窗口时还会和其他要重启的改动一起再问一次（见 FenceManager.RestartReasons）。
	/// </summary>
	void LanguageBox_SelectionChanged(object sender, SelectionChangedEventArgs e)
	{
		if (_loading || LanguageBox.SelectedIndex < 0)
		{
			return;
		}
		Settings.Language = (LanguagePreference)LanguageBox.SelectedIndex;
		_manager.SaveSoon();
		var target = L.Resolve(Settings.Language, App.LanguageArgument);
		if (target != L.Current
				&& MessageDialog.Show(_manager, L.LanguageRestartTitle(target), L.LanguageRestartMessage(target),
						L.LanguageRestartNow(target), L.LanguageRestartLater(target)) == 0)
		{
			Dispatcher.BeginInvoke(App.Current.Restart);
		}
	}

	void DoubleClickTargetBox_SelectionChanged(object sender, SelectionChangedEventArgs e)
	{
		if (_loading || DoubleClickTargetBox.SelectedIndex < 0)
		{
			return;
		}
		_manager.SetDoubleClickTarget((HideTarget)DoubleClickTargetBox.SelectedIndex);
	}

	/// <summary>
	/// 在托盘菜单或桌面右键菜单里改了「双击桌面隐藏」时同步下拉框。
	/// </summary>
	public void RefreshDoubleClickTarget()
	{
		_loading = true;
		DoubleClickTargetBox.SelectedIndex = (int)Settings.DoubleClickTarget;
		_loading = false;
	}

	void StartupBox_SelectionChanged(object sender, SelectionChangedEventArgs e)
	{
		if (_loading || StartupVisibilityBox.SelectedIndex < 0 || StartupHideTargetBox.SelectedIndex < 0)
		{
			return;
		}
		Settings.StartupVisibility = (StartupVisibility)StartupVisibilityBox.SelectedIndex;
		Settings.StartupHideTarget = (HideTarget)StartupHideTargetBox.SelectedIndex;
		UpdateStartupHideTargetBox();
		_manager.SaveSoon();
	}

	/// <summary>
	/// 隐藏哪些只在启动时「隐藏」时可选；「和上次退出时一样」按上次实际隐藏着的来。
	/// </summary>
	void UpdateStartupHideTargetBox() => StartupHideTargetBox.IsEnabled = Settings.StartupVisibility == StartupVisibility.Hide;

	void TabSetting_Changed(object sender, RoutedEventArgs e)
	{
		if (_loading)
		{
			return;
		}
		Settings.TabsFillWidth = TabsFillBox.IsChecked == true;
		Settings.SwitchTabOnHover = SwitchTabOnHoverBox.IsChecked == true;
		TabAlignmentCard.IsEnabled = !Settings.TabsFillWidth;
		_manager.RefreshAllTabs();
		_manager.SaveSoon();
	}

	void TabAlignmentBox_SelectionChanged(object sender, SelectionChangedEventArgs e)
	{
		if (_loading || TabAlignmentBox.SelectedIndex < 0)
		{
			return;
		}
		Settings.TabAlignment = (TabAlignment)TabAlignmentBox.SelectedIndex;
		_manager.RefreshAllTabs();
		_manager.SaveSoon();
	}

	void CollapseDelaySlider_ValueChanged(object sender, RoutedPropertyChangedEventArgs<double> e)
	{
		if (_loading || CollapseDelayText == null)
		{
			return;
		}
		UpdateSliderTexts();
		Settings.CollapseDelay = (int)CollapseDelaySlider.Value;
		_manager.ApplyCollapseDelay();
		_manager.SaveSoon();
	}

	void AutoHide_Changed(object sender, RoutedEventArgs e)
	{
		if (_loading)
		{
			return;
		}
		Settings.ShowTitleBars = ShowTitleBarsBox.IsChecked == true;
		Settings.AutoHide = AutoHideBox.IsChecked == true;
		AutoHideBox.IsEnabled = Settings.ShowTitleBars;
		Settings.AutoHideShowLine = AutoHideLineBox.IsChecked == true;
		_manager.ApplyAutoHide();
		_manager.SaveSoon();
	}

	void UpdateAutoHideLineColor()
	{
		var color = Appearance.ParseColor(Settings.AutoHideLineColor, Colors.White);
		AutoHideLineColorPreview.Background = new SolidColorBrush(color);
		AutoHideLineColorBox.Text = Appearance.ToHex(color);
	}

	void SetAutoHideLineColor(Color color)
	{
		Settings.AutoHideLineColor = Appearance.ToHex(color);
		UpdateAutoHideLineColor();
		_manager.ApplyAutoHide();
		_manager.SaveSoon();
	}

	void AutoHideLineColor_Click(object sender, RoutedEventArgs e)
	{
		var current = Appearance.ParseColor(Settings.AutoHideLineColor, Colors.White);
		if (ColorDialog.Pick(new WindowInteropHelper(this).Handle, current) is Color picked)
		{
			SetAutoHideLineColor(picked);
		}
	}

	void AutoHideLineColorBox_KeyDown(object sender, KeyEventArgs e)
	{
		if (e.Key == Key.Enter)
		{
			ApplyAutoHideLineColorText();
		}
	}

	void AutoHideLineColorBox_LostFocus(object sender, RoutedEventArgs e) => ApplyAutoHideLineColorText();

	void ApplyAutoHideLineColorText()
	{
		var text = AutoHideLineColorBox.Text.Trim();
		if (!text.StartsWith('#'))
		{
			text = "#" + text;
		}
		if (Appearance.TryParseColor(text, out var color))
		{
			SetAutoHideLineColor(color);
		}
		else
		{
			UpdateAutoHideLineColor();
		}
	}

	void AutoHideRevealDelaySlider_ValueChanged(object sender, RoutedPropertyChangedEventArgs<double> e)
	{
		if (_loading || AutoHideRevealDelayText == null)
		{
			return;
		}
		UpdateSliderTexts();
		Settings.AutoHideRevealDelay = (int)AutoHideRevealDelaySlider.Value;
		_manager.SaveSoon();
	}

	void TabHoverDelaySlider_ValueChanged(object sender, RoutedPropertyChangedEventArgs<double> e)
	{
		if (_loading || TabHoverDelayText == null)
		{
			return;
		}
		UpdateSliderTexts();
		Settings.TabHoverDelay = (int)TabHoverDelaySlider.Value;
		_manager.SaveSoon();
	}

	void NewFence_Click(object sender, RoutedEventArgs e) => _manager.CreateFence(editTitle: true);

	void NewPortal_Click(object sender, RoutedEventArgs e) => _manager.CreatePortalFence();

	void Organize_Click(object sender, RoutedEventArgs e)
	{
		SaveRules();
		_manager.Organizer.OrganizeInteractive();
	}

	#endregion

	#region 外观

	void BuildColorSwatches()
	{
		ColorPanel.Children.Clear();
		foreach (var (name, hex) in Appearance.ColorPresets)
		{
			var swatch = new Border
			{
				Width = 26,
				Height = 26,
				CornerRadius = new CornerRadius(4),
				BorderThickness = new Thickness(1),
				BorderBrush = new SolidColorBrush(Color.FromArgb(0x40, 0x80, 0x80, 0x80)),
				Background = new SolidColorBrush(Appearance.ParseColor(hex, Colors.Black)),
			};
			var button = new Button
			{
				Content = swatch,
				Padding = new Thickness(4),
				Margin = new Thickness(0, 0, 8, 8),
				ToolTip = name,
			};
			button.Click += (_, _) => SetDefaultColor(hex);
			ColorPanel.Children.Add(button);
		}
	}

	void SetDefaultColor(string hex)
	{
		Settings.DefaultColor = hex;
		UpdateColorPreview();
		_manager.RefreshAllAppearance();
		_manager.SaveSoon();
	}

	void UpdateColorPreview()
	{
		var color = Appearance.ParseColor(Settings.DefaultColor, Colors.Black);
		ColorPreview.Background = new SolidColorBrush(color);
		ColorBox.Text = Appearance.ToHex(color);
	}

	void ColorPick_Click(object sender, RoutedEventArgs e)
	{
		// 点按钮时色号框已失去焦点、先按原逻辑校验写回，这里的设置值就是框里当前的颜色
		var current = Appearance.ParseColor(Settings.DefaultColor, Colors.Black);
		if (ColorDialog.Pick(new WindowInteropHelper(this).Handle, current) is Color picked)
		{
			SetDefaultColor(Appearance.ToHex(picked));
		}
	}

	void ColorBox_KeyDown(object sender, KeyEventArgs e)
	{
		if (e.Key == Key.Enter)
		{
			ApplyColorText();
		}
	}

	void ColorBox_LostFocus(object sender, RoutedEventArgs e) => ApplyColorText();

	void ApplyColorText()
	{
		var text = ColorBox.Text.Trim();
		if (!text.StartsWith('#'))
		{
			text = "#" + text;
		}
		if (Appearance.TryParseColor(text, out var color))
		{
			SetDefaultColor(Appearance.ToHex(color));
		}
		else
		{
			UpdateColorPreview();
		}
	}

	void OpacitySlider_ValueChanged(object sender, RoutedPropertyChangedEventArgs<double> e)
	{
		// 构造过程中控件可能尚未全部创建
		if (_loading || OpacityText == null)
		{
			return;
		}
		UpdateSliderTexts();
		Settings.DefaultOpacity = OpacitySlider.Value / 100.0;
		_manager.RefreshAllAppearance();
		_manager.SaveSoon();
	}

	void RadiusSlider_ValueChanged(object sender, RoutedPropertyChangedEventArgs<double> e)
	{
		if (_loading || RadiusText == null)
		{
			return;
		}
		UpdateSliderTexts();
		Settings.CornerRadius = RadiusSlider.Value;
		_manager.RefreshAllAppearance();
		_manager.SaveSoon();
	}

	/// <summary>
	/// 系统亚克力的三档圆角（DWM 窗口圆角）：名称和对应的圆角大小。
	/// </summary>
	static (string Name, double Radius)[] RadiusChoices => _radiusChoices ??= [(L.RadiusSquare, 0), (L.RadiusSmall, 4), (L.RadiusRound, 8)];

	static (string Name, double Radius)[]? _radiusChoices;

	void RadiusChoiceBox_SelectionChanged(object sender, SelectionChangedEventArgs e)
	{
		if (_loading || RadiusChoiceBox.SelectedIndex < 0)
		{
			return;
		}
		Settings.CornerRadius = RadiusChoices[RadiusChoiceBox.SelectedIndex].Radius;
		_loading = true;
		RadiusSlider.Value = Settings.CornerRadius;
		_loading = false;
		UpdateSliderTexts();
		_manager.RefreshAllAppearance();
		_manager.SaveSoon();
	}

	void BlurRadiusSlider_ValueChanged(object sender, RoutedPropertyChangedEventArgs<double> e)
	{
		if (_loading || BlurRadiusText == null)
		{
			return;
		}
		UpdateSliderTexts();
		Settings.BlurRadius = BlurRadiusSlider.Value;
		_manager.Wallpaper.BlurRadius = Settings.BlurRadius;
		_manager.Wallpaper.Refresh();
		_manager.SaveSoon();
	}

	void UpdateGlassStatus()
	{
		var status = _manager.Glass.Status;
		bool available = GlassCard.Visibility == Visibility.Visible;
		bool preview = Settings.UsesPreviewCapture();
		bool pending = _manager.Glass.Pending;
		bool connected = pending || _manager.Glass.Source != null;
		bool previewOnly = preview && _manager.Glass.VisibleAreas().Length == 0;
		bool enabled = connected || Settings.GlassAutoCapture;
		GlassStatusCard.Visibility = connected || preview || available
				? Visibility.Visible : Visibility.Collapsed;
		GlassStopButton.Visibility = enabled ? Visibility.Visible : Visibility.Collapsed;
		GlassConnectButton.Visibility = enabled && _manager.Glass.CaptureFailure == null ? Visibility.Collapsed : Visibility.Visible;
		GlassConnectButton.IsEnabled = Settings.HardwareAcceleration && !_manager.GlassSuppressed;
		GlassConnectButton.Content = L.GlassConnect;
		GlassFeedText.Text = _manager.GlassSuppressed ? L.GlassSystemOff
				: pending ? L.GlassConsentPending
				: _manager.Glass.CaptureFailure is { } failure ? L.GlassProblem(failure)
				: preview && !connected && status == GlassFeedStatus.Unavailable ? L.GlassPreviewUnavailable
				: previewOnly && !connected && Settings.GlassAutoCapture ? L.GlassPreviewSource
				: L.GlassCaptureStatus(_manager.Glass, Settings.GlassAutoCapture);
		if (preview && !pending && _manager.Glass.Source is { } source && (!source.Monitor || !source.Borderless))
		{
			GlassFeedText.Text += Environment.NewLine + L.GlassPreviewUnavailable;
		}
	}

	void ConnectGlass(object sender, RoutedEventArgs e)
	{
		_manager.GlassCapture.SetAutomatic(true);
		UpdateGlassStatus();
	}

	void StopGlass(object sender, RoutedEventArgs e)
	{
		_manager.GlassCapture.SetAutomatic(false);
		UpdateGlassStatus();
	}

	void EditGlass(object sender, RoutedEventArgs e)
	{
		if (GlassStudio.Open(_manager, null, this) is not { } studio)
		{
			return;
		}
		// 快捷项直接写回同一份全局材质。调节期间只暂停这几项，其余设置仍可操作。
		void EnableQuickSettings(bool enabled)
		{
			GlassRefractionSlider.IsEnabled = GlassSoftnessSlider.IsEnabled = GlassDispersionSlider.IsEnabled = enabled;
			GlassShineSlider.IsEnabled = GlassPointerBox.IsEnabled = enabled;
		}
		EnableQuickSettings(false);
		studio.Closed += (_, _) =>
		{
			EnableQuickSettings(true);
			LoadGlassMaterial();
		};
	}

	void LoadGlassMaterial()
	{
		bool loading = _loading;
		_loading = true;
		GlassRefractionSlider.Value = Settings.GlassMaterial.Refraction;
		GlassSoftnessSlider.Value = Settings.GlassMaterial.Softness;
		GlassDispersionSlider.Value = Settings.GlassMaterial.Dispersion;
		GlassShineSlider.Value = Settings.GlassMaterial.Shine;
		GlassPointerBox.IsChecked = Settings.GlassMaterial.Pointer > 0;
		_loading = loading;
	}

	void GlassChanged(object sender, RoutedEventArgs e)
	{
		if (_loading || GlassPointerBox == null)
		{
			return;
		}
		var material = Settings.GlassMaterial;
		// 快捷项只更新本次操作的字段，避免滑块吸附改变预设中其他参数的精确值。
		Settings.GlassMaterial = sender switch
		{
			Slider slider when slider == GlassRefractionSlider => material with { Refraction = (int)slider.Value },
			Slider slider when slider == GlassSoftnessSlider => material with { Softness = (int)slider.Value },
			Slider slider when slider == GlassDispersionSlider => material with { Dispersion = (int)slider.Value },
			Slider slider when slider == GlassShineSlider => material with { Shine = (int)slider.Value },
			CheckBox => material with { Pointer = GlassPointerBox.IsChecked == true ? 80 : 0 },
			_ => material,
		};
		_manager.RefreshGlass();
		_manager.SaveSoon();
	}

	void BackgroundBox_SelectionChanged(object sender, SelectionChangedEventArgs e)
	{
		if (_loading || BackgroundBox.SelectedIndex < 0)
		{
			return;
		}
		var effect = BackgroundChoices[BackgroundBox.SelectedIndex];
		if (effect == BackgroundEffect.Blur && WallpaperBlur.HasLiveWallpaper())
		{
			_loading = true;
			BackgroundBox.SelectedIndex = Array.IndexOf(BackgroundChoices, Settings.DefaultEffect);
			_loading = false;
			UpdateBlurControls();
			return;
		}
		if (effect != BackgroundEffect.LiquidGlass && _manager.GlassEditor?.EditingZone is { Model.Effect: null })
		{
			// 跟随全局的分区已离开玻璃模式，旧编辑器不能再将它改回液态玻璃。
			_manager.GlassEditor.Close();
		}
		Settings.DefaultEffect = effect;
		UpdateBlurControls();
		_manager.RefreshAllAppearance();
		_manager.SaveSoon();
	}

	/// <summary>
	/// 背景效果的说明跟着选项换；系统亚克力时圆角改成三选一；不是毛玻璃时模糊程度拉条变灰。
	/// </summary>
	void UpdateBlurControls()
	{
		GlassCard.Visibility = Settings.DefaultEffect == BackgroundEffect.LiquidGlass || Settings.Fences.Any(f => f.Effect == BackgroundEffect.LiquidGlass)
				? Visibility.Visible : Visibility.Collapsed;
		GlassCard.IsEnabled = Settings.HardwareAcceleration;
		UpdateGlassStatus();
		bool live = WallpaperBlur.HasLiveWallpaper();
		UpdatePreviewOptions();
		UpdateBlurChoice(BackgroundBox, false, live);
		UpdateBlurChoice(PreviewBackgroundBox, true, live);
		UpdateBlurChoice(SettingsBackgroundBox, true, live);
		string hint = L.BackgroundEffectHint(Settings.DefaultEffect);
		BackgroundHint.Text = !live ? hint : Settings.DefaultEffect == BackgroundEffect.Blur ? L.BlurUnavailable : hint + "\n" + L.BlurUnavailable;
		bool acrylic = Settings.DefaultEffect == BackgroundEffect.Acrylic;
		RadiusSliderPanel.Visibility = acrylic ? Visibility.Collapsed : Visibility.Visible;
		RadiusChoicePanel.Visibility = acrylic ? Visibility.Visible : Visibility.Collapsed;
		bool loading = _loading;
		_loading = true;
		RadiusChoiceBox.SelectedIndex = Settings.CornerRadius <= 0 ? 0 : Settings.CornerRadius <= 4 ? 1 : 2;
		_loading = loading;
		BlurRadiusCard.IsEnabled = !live && Settings.DefaultEffect == BackgroundEffect.Blur;
		BlurRadiusHint.Visibility = acrylic ? Visibility.Visible : Visibility.Collapsed;
	}

	internal static void UpdateBlurChoice(ComboBox box, bool preview, bool live)
	{
		int blur = Array.IndexOf(BackgroundChoices, BackgroundEffect.Blur) + (preview ? 1 : 0);
		if (box.Items.Count > blur && box.Items[blur] is ComboBoxItem choice)
		{
			choice.Content = L.BackgroundEffectName(BackgroundEffect.Blur, live);
			choice.IsEnabled = WallpaperBlur.CanSelect(BackgroundEffect.Blur, live);
			choice.ToolTip = live ? L.BlurUnavailable : null;
			ToolTipService.SetShowOnDisabled(choice, true);
		}
	}

	void ScreenMarginSlider_ValueChanged(object sender, RoutedPropertyChangedEventArgs<double> e)
	{
		if (_loading || ScreenMarginText == null)
		{
			return;
		}
		UpdateSliderTexts();
		Settings.SnapScreenMargin = ScreenMarginSlider.Value;
		_manager.SaveSoon();
	}

	void SnapGapSlider_ValueChanged(object sender, RoutedPropertyChangedEventArgs<double> e)
	{
		if (_loading || SnapGapText == null)
		{
			return;
		}
		UpdateSliderTexts();
		Settings.SnapGap = SnapGapSlider.Value;
		_manager.SaveSoon();
	}

	// 字体下拉框各项对应的字体族名称，第一项「系统默认」为 null
	List<string?> _fontSources = [];

	/// <summary>
	/// 列出本机已安装的字体，按界面语言的名称排序：中文界面先取中文名、英文界面先取英文名，没有时用另一种，都没有用字体源名。
	/// </summary>
	void LoadFonts()
	{
		var zh = XmlLanguage.GetLanguage("zh-cn");
		var en = XmlLanguage.GetLanguage("en-us");
		var (first, second) = L.Current == UiLanguage.Chinese ? (zh, en) : (en, zh);
		var fonts = Fonts.SystemFontFamilies
				.Select(f => (Source: f.Source, Name: f.FamilyNames.TryGetValue(first, out var name) || f.FamilyNames.TryGetValue(second, out name) ? name : f.Source))
				.DistinctBy(f => f.Source, StringComparer.OrdinalIgnoreCase)
				.OrderBy(f => f.Name, StringComparer.CurrentCulture)
				.ToList();
		_fontSources = [null, .. fonts.Select(f => (string?)f.Source)];
		var names = new[] { L.SystemDefaultFont }.Concat(fonts.Select(f => f.Name)).ToList();
		FenceFontBox.ItemsSource = names;
		DesktopFontBox.ItemsSource = names;
		FenceFontBox.SelectedIndex = FontIndex(Settings.FenceFontFamily);
		DesktopFontBox.SelectedIndex = FontIndex(Settings.DesktopFontFamily);
	}

	int FontIndex(string? family) => Math.Max(0, _fontSources.FindIndex(s => string.Equals(s, family, StringComparison.OrdinalIgnoreCase)));

	void FontBox_SelectionChanged(object sender, SelectionChangedEventArgs e)
	{
		if (_loading || FenceFontBox.SelectedIndex < 0 || DesktopFontBox.SelectedIndex < 0)
		{
			return;
		}
		Settings.FenceFontFamily = _fontSources[FenceFontBox.SelectedIndex];
		Settings.DesktopFontFamily = _fontSources[DesktopFontBox.SelectedIndex];
		_manager.ApplyFonts();
		_manager.SaveSoon();
	}

	void FontSizeSlider_ValueChanged(object sender, RoutedPropertyChangedEventArgs<double> e)
	{
		if (_loading || FenceFontSizeText == null || DesktopFontSizeText == null)
		{
			return;
		}
		UpdateSliderTexts();
		Settings.FenceFontSize = FenceFontSizeSlider.Value;
		Settings.DesktopFontSize = DesktopFontSizeSlider.Value;
		_manager.ApplyFonts();
		_manager.SaveSoon();
	}

	void UpdateSliderTexts()
	{
		FenceFontSizeText.Text = $"{FenceFontSizeSlider.Value:0}";
		DesktopFontSizeText.Text = $"{DesktopFontSizeSlider.Value:0}";
		OpacityText.Text = $"{OpacitySlider.Value:0}%";
		RadiusText.Text = $"{RadiusSlider.Value:0}";
		BlurRadiusText.Text = $"{BlurRadiusSlider.Value:0}";
		ScreenMarginText.Text = ScreenMarginSlider.Value == 0 ? L.SnapGapTouching : $"{ScreenMarginSlider.Value:0}";
		SnapGapText.Text = SnapGapSlider.Value == 0 ? L.SnapGapTouching : $"{SnapGapSlider.Value:0}";
		TabHoverDelayText.Text = TabHoverDelaySlider.Value == 0 ? L.Immediately : L.Milliseconds(TabHoverDelaySlider.Value);
		CollapseDelayText.Text = L.Milliseconds(CollapseDelaySlider.Value);
		AutoHideRevealDelayText.Text = AutoHideRevealDelaySlider.Value == 0 ? L.Immediately : L.Milliseconds(AutoHideRevealDelaySlider.Value);
	}

	void ResetAppearance_Click(object sender, RoutedEventArgs e)
	{
		if (MessageDialog.Show(_manager, L.ResetAppearanceTitle, L.ResetAppearanceConfirm, L.ResetAllAppearance, L.Cancel) == 0)
		{
			_manager.ResetAllAppearance();
		}
	}

	/// <summary>
	/// 「常规」「桌面」「分区」「外观」各页底部的「恢复默认」：这一页的设置改回新装时的默认值（取自新建的 AppSettings），
	/// 照各项改动时的做法生效，再重新载入界面。「外观」页只恢复默认外观，不动各分区单独的设置（那是「全部重置」）。
	/// </summary>
	void ResetPage_Click(object sender, RoutedEventArgs e)
	{
		if (sender is not FrameworkElement { Tag: SettingsPage page }
				|| MessageDialog.Show(_manager, L.ResetPageTitle, L.ResetPageConfirm(page), L.ResetPageButton, L.Cancel) != 0)
		{
			return;
		}
		ResetPage(page, new AppSettings());
		_manager.SaveSoon();
		LoadValues();
	}

	/// <summary>
	/// 「恢复默认」页的「恢复全部默认设置」：各页的设置和整理规则都恢复成默认值，先自动备份一份，恢复错了可以从「备份」页找回。
	/// 分区本身（位置、成员）和各分区单独设置的外观不动，那是数据而不是设置；后者另有「外观」页的「全部重置」。
	/// </summary>
	void ResetAll_Click(object sender, RoutedEventArgs e)
	{
		if (MessageDialog.Show(_manager, L.ResetAllTitle, L.ResetAllConfirm, L.ResetAllButtonShort, L.Cancel) != 0)
		{
			return;
		}
		// 先算好默认规则：分类表读不出来时什么都不改
		if (DefaultRules() is not { } rules)
		{
			return;
		}
		SaveRules();
		if (!SettingsBackup.CreateBefore(_manager, BackupReason.ResetAll, L.ResetAllTitle, false))
		{
			return;
		}
		var defaults = new AppSettings();
		foreach (var page in new[] { SettingsPage.General, SettingsPage.Desktop, SettingsPage.Fences, SettingsPage.Appearance, SettingsPage.Privacy, SettingsPage.Overlays })
		{
			ResetPage(page, defaults);
		}
		ReplaceRules(rules);
		_manager.SaveSoon();
		LoadValues();
		LoadBackups();
	}

	/// <summary>
	/// 把一页的设置改回默认值，并照各项改动时的做法生效；只有带「恢复默认」按钮的几页，其他页没有可恢复的设置。
	/// </summary>
	void ResetPage(SettingsPage page, AppSettings defaults)
	{
		switch (page)
		{
			case SettingsPage.General:
				// 界面语言恢复成跟随系统；生效语言变了的话，关闭设置窗口时提示重启
				Settings.Language = defaults.Language;
				_manager.SetAutoStart(true);
				Settings.PeekHotkey = defaults.PeekHotkey;
				Settings.PeekShowSearch = defaults.PeekShowSearch;
				_manager.SetPeekSearchLockedZones(defaults.PeekSearchLockedZones);
				_fileAction?.Cancel();
				Settings.FileSearchEnabled = defaults.FileSearchEnabled;
				if (!Settings.UseExternalEverything)
				{
					_stopBundled();
				}
				Settings.UseExternalEverything = defaults.UseExternalEverything;
				Settings.ResumeBundledFolderSearch = defaults.ResumeBundledFolderSearch;
				_manager.RefreshPeekSearch();
				Settings.PreviewTool = defaults.PreviewTool;
				Settings.PreviewFollowsAppearance = defaults.PreviewFollowsAppearance;
				Settings.PreviewBackground = defaults.PreviewBackground;
				Settings.CustomPreviewPath = defaults.CustomPreviewPath;
				Settings.CustomPreviewArgs = defaults.CustomPreviewArgs;
				_manager.ApplyMouseHookSettings();
				if (Settings.HardwareAcceleration != defaults.HardwareAcceleration)
				{
					Settings.HardwareAcceleration = defaults.HardwareAcceleration;
					FenceManager.ApplyRenderMode(defaults.HardwareAcceleration);
					_manager.RefreshAllAppearance();
				}
				break;
			case SettingsPage.Privacy:
				// 还原成新装的默认值（桌面图标不打码、三种分区全打码），不是升级前的旧设置
				Settings.PrivacyAreas = defaults.PrivacyAreas;
				Settings.PrivacyBlurLevel = defaults.PrivacyBlurLevel;
				Settings.PrivacyReveal = defaults.PrivacyReveal;
				Settings.PrivacyHotkey = defaults.PrivacyHotkey;
				Settings.FenceRelockSeconds = defaults.FenceRelockSeconds;
				_manager.SetPrivacyMode(defaults.PrivacyMode);
				_manager.ApplyPrivacy();
				break;
			case SettingsPage.Desktop:
				Settings.DoubleClickToHide = defaults.DoubleClickToHide;
				Settings.StartupVisibility = defaults.StartupVisibility;
				Settings.StartupHideTarget = defaults.StartupHideTarget;
				Settings.DrawToCreate = defaults.DrawToCreate;
				Settings.DesktopSingleClickOpen = defaults.DesktopSingleClickOpen;
				if (Settings.DesktopContextMenu != defaults.DesktopContextMenu)
				{
					Settings.DesktopContextMenu = defaults.DesktopContextMenu;
					DesktopMenu.Apply(defaults.DesktopContextMenu);
				}
				_manager.SetDoubleClickTarget(defaults.DoubleClickTarget);
				_manager.ApplyMouseHookSettings();
				break;
			case SettingsPage.Fences:
				bool hiddenChanged = Settings.ShowHiddenFiles != defaults.ShowHiddenFiles;
				Settings.ExpandOnHover = defaults.ExpandOnHover;
				Settings.YieldAfterOpen = defaults.YieldAfterOpen;
				Settings.RaiseFenceOnClick = defaults.RaiseFenceOnClick;
				Settings.FenceSingleClickOpen = defaults.FenceSingleClickOpen;
				Settings.CollapseDelay = defaults.CollapseDelay;
				Settings.ShowTitleBars = defaults.ShowTitleBars;
				Settings.AutoHide = defaults.AutoHide;
				Settings.AutoHideShowLine = defaults.AutoHideShowLine;
				Settings.AutoHideLineColor = defaults.AutoHideLineColor;
				Settings.AutoHideRevealDelay = defaults.AutoHideRevealDelay;
				Settings.TabsFillWidth = defaults.TabsFillWidth;
				Settings.TabAlignment = defaults.TabAlignment;
				Settings.SwitchTabOnHover = defaults.SwitchTabOnHover;
				Settings.TabHoverDelay = defaults.TabHoverDelay;
				Settings.SnapToEdges = defaults.SnapToEdges;
				Settings.SnapToGrid = defaults.SnapToGrid;
				Settings.SnapGap = defaults.SnapGap;
				Settings.SnapScreenMargin = defaults.SnapScreenMargin;
				Settings.ShowSnapGuides = defaults.ShowSnapGuides;
				Settings.ShowHiddenFiles = defaults.ShowHiddenFiles;
				Settings.OpenPortalFoldersInExplorer = defaults.OpenPortalFoldersInExplorer;
				_manager.ApplyMouseHookSettings();
				_manager.ApplyCollapseDelay();
				_manager.ApplyAutoHide();
				_manager.RefreshAllTabs();
				if (hiddenChanged)
				{
					_manager.RefreshAllItems();
				}
				break;
			case SettingsPage.Appearance:
				_manager.GlassEditor?.Close();
				Settings.SettingsFollowsAppearance = defaults.SettingsFollowsAppearance;
				Settings.SettingsBackground = defaults.SettingsBackground;
				Settings.DefaultColor = defaults.DefaultColor;
				Settings.DefaultOpacity = defaults.DefaultOpacity;
				Settings.ContentFollowsOpacity = defaults.ContentFollowsOpacity;
				Settings.StaffInTitleBar = defaults.StaffInTitleBar;
				Settings.BarLinesBetweenTabs = defaults.BarLinesBetweenTabs;
				Settings.StaffBehindIcons = defaults.StaffBehindIcons;
				Settings.DefaultEffect = defaults.DefaultEffect;
				Settings.GlassMaterial = defaults.GlassMaterial;
				Settings.GlassQuality = defaults.GlassQuality;
				_manager.GlassCapture.SetAutomatic(defaults.GlassAutoCapture);
				Settings.BlurRadius = defaults.BlurRadius;
				_manager.Wallpaper.BlurRadius = defaults.BlurRadius;
				_manager.Wallpaper.Refresh();
				Settings.DefaultBorder = defaults.DefaultBorder;
				Settings.CornerRadius = defaults.CornerRadius;
				Settings.DefaultIconLayout = defaults.DefaultIconLayout;
				Settings.FenceFontFamily = defaults.FenceFontFamily;
				Settings.FenceFontSize = defaults.FenceFontSize;
				Settings.DesktopFontFamily = defaults.DesktopFontFamily;
				Settings.DesktopFontSize = defaults.DesktopFontSize;
				Settings.ShowIconNames = defaults.ShowIconNames;
				Settings.FollowTextScale = defaults.FollowTextScale;
				Settings.TextShadow = defaults.TextShadow;
				Settings.FlightAnimation = defaults.FlightAnimation;
				bool thumbnailsReset = !OrganizeRule.ParseExtensions(Settings.ThumbnailExtensions).SetEquals(OrganizeRule.ParseExtensions(defaults.ThumbnailExtensions));
				Settings.ThumbnailExtensions = defaults.ThumbnailExtensions;
				_manager.ApplyFonts();
				_manager.RefreshAllAppearance();
				_manager.RefreshAllViewMode();
				if (thumbnailsReset)
				{
					_manager.ApplyThumbnails();
				}
				break;
			case SettingsPage.Overlays:
				Settings.OverlayMode = defaults.OverlayMode;
				Settings.ShowShortcutArrows = defaults.ShowShortcutArrows;
				Settings.ShowShareOverlay = defaults.ShowShareOverlay;
				Settings.ShowOtherSystemOverlays = defaults.ShowOtherSystemOverlays;
				Settings.CustomOverlayHandlers = defaults.CustomOverlayHandlers;
				_manager.ApplyShortcutArrows();
				break;
		}
	}

	#endregion

	#region 整理规则

	void Rule_LostFocus(object sender, RoutedEventArgs e) => SaveRules();

	/// <summary>
	/// 别处（图标右键菜单「以后把这类文件都放到这里…」）改了规则列表，设置窗口开着时重新载入，免得下次保存时用旧列表把它盖掉。
	/// </summary>
	public void ReloadRules()
	{
		_rules.Clear();
		foreach (var rule in Settings.Rules)
		{
			_rules.Add(rule);
		}
	}

	void SaveRules()
	{
		Settings.Rules = _rules.ToList();
		_manager.SaveSoon();
	}

	void AddRule_Click(object sender, RoutedEventArgs e)
	{
		// 扩展名留空，由输入框里的提示文字说明格式；预填示例会被当成能匹配所有文件
		var rule = new OrganizeRule { Name = L.NewRuleName };
		// 新规则放在兜底规则之前，否则永远匹配不到
		int fallbackIndex = _rules.ToList().FindIndex(r => r.IsFallback);
		if (fallbackIndex >= 0)
		{
			_rules.Insert(fallbackIndex, rule);
		}
		else
		{
			_rules.Add(rule);
		}
		SaveRules();
	}

	/// <summary>
	/// 兜底规则删掉后单独补回来，放在最后：它收纳其他规则都没匹配到的项目，排在前面会挡住后面的规则。
	/// </summary>
	void AddFallbackRule_Click(object sender, RoutedEventArgs e)
	{
		if (_rules.Any(r => r.IsFallback))
		{
			return;
		}
		var fallback = OrganizeRule.CreateDefaults([]).Single(r => r.IsFallback);
		_rules.Add(fallback);
		SaveRules();
	}

	/// <summary>
	/// 列表里没有兜底规则时才显示「添加兜底规则」。
	/// </summary>
	void UpdateAddFallbackButton()
	{
		AddFallbackRuleButton.Visibility = _rules.Any(r => r.IsFallback) ? Visibility.Collapsed : Visibility.Visible;
	}

	void DeleteRule_Click(object sender, RoutedEventArgs e)
	{
		if ((sender as FrameworkElement)?.DataContext is OrganizeRule rule)
		{
			_rules.Remove(rule);
			SaveRules();
		}
	}

	/// <summary>
	/// 给分类表里还没有规则的类别各建一条规则，排在第一条按快捷方式扩展名归类的规则前面（没有就排在兜底规则前面）：
	/// 排在后面的话快捷方式先被「快捷方式」规则收走，类别规则永远匹配不到。旧配置升级上来不会自动加，由用户在这里决定。
	/// </summary>
	void AddCategoryRules_Click(object sender, RoutedEventArgs e)
	{
		var names = ShortcutCategories.Names(_rules);
		if (ShortcutCategories.LastError is string error)
		{
			MessageDialog.Show(_manager, L.AddCategoryRules, L.CategoryTableUnreadable(ShortcutCategories.FilePath, error), L.Ok);
			return;
		}
		var existing = _rules.Select(r => r.ShortcutCategory.Trim()).ToHashSet(StringComparer.OrdinalIgnoreCase);
		var added = OrganizeRule.CreateCategoryRules(names.Where(n => !existing.Contains(n)));
		if (added.Count == 0)
		{
			MessageDialog.Show(_manager, L.AddCategoryRules, L.AllCategoriesHaveRules, L.Ok);
			return;
		}
		var list = _rules.ToList();
		int index = list.FindIndex(r => !r.IsFallback && OrganizeRule.ParseExtensions(r.Extensions).Contains(".lnk"));
		if (index < 0)
		{
			index = list.FindIndex(r => r.IsFallback);
		}
		if (index < 0)
		{
			index = list.Count;
		}
		foreach (var rule in added)
		{
			_rules.Insert(index++, rule);
		}
		SaveRules();
		Log.Info($"添加分类规则：{string.Join("、", added.Select(r => r.Name))}");
	}

	/// <summary>
	/// 重新判断每条规则下的「分类表里没有这个类别」提示；只刷新提示的绑定，不重建列表，输入框的焦点和光标不受影响。
	/// </summary>
	void RefreshCategoryHints()
	{
		foreach (var rule in _rules)
		{
			if (RulesList.ItemContainerGenerator.ContainerFromItem(rule) is ContentPresenter presenter
					&& presenter.ContentTemplate?.FindName("CategoryMissing", presenter) is TextBlock hint)
			{
				BindingOperations.GetBindingExpression(hint, VisibilityProperty)?.UpdateTarget();
			}
		}
	}

	void EditCategories_Click(object sender, RoutedEventArgs e)
	{
		try
		{
			var file = ShortcutCategories.EnsureFile(_rules);
			ExplorerShell.Open("notepad.exe", $"\"{file}\"", Path.GetDirectoryName(file)!);
		}
		catch (Exception ex)
		{
			Log.Warn("打开快捷方式分类表失败", ex);
			MessageDialog.Show(_manager, L.EditCategoriesTitle, L.EditCategoriesFailed(ex.Message), L.Ok);
		}
	}

	void ResetRules_Click(object sender, RoutedEventArgs e)
	{
		if (MessageDialog.Show(_manager, L.ResetRules, L.ResetRulesConfirm, L.ResetPageButton, L.Cancel) != 0)
		{
			return;
		}
		if (DefaultRules() is { } rules)
		{
			ReplaceRules(rules);
		}
	}

	/// <summary>
	/// 算出整份默认规则（按快捷方式类别的规则用分类表里实际有的类别名，见 ShortcutCategories.DefaultRuleCategories）。
	/// 分类表读不出来时提示用户并返回 null，调用方不要动原有规则。
	/// </summary>
	List<OrganizeRule>? DefaultRules()
	{
		try
		{
			return OrganizeRule.CreateDefaults(ShortcutCategories.DefaultRuleCategories(L.Current));
		}
		catch (InvalidDataException ex)
		{
			Log.Warn("恢复默认规则：快捷方式分类表读不出来，不替换规则", ex);
			MessageDialog.Show(_manager, L.ResetRules, ex.Message, L.Ok);
			return null;
		}
	}

	void ReplaceRules(List<OrganizeRule> rules)
	{
		_rules.Clear();
		foreach (var rule in rules)
		{
			_rules.Add(rule);
		}
		SaveRules();
	}

	#endregion

	#region 备份

	void LoadBackups()
	{
		var switches = SwitchBackup.List();
		SwitchBackupList.ItemsSource = switches;
		SwitchBackupPanel.Visibility = switches.Count == 0 ? Visibility.Collapsed : Visibility.Visible;
		var backups = SettingsBackup.List();
		BackupList.ItemsSource = backups;
		NoBackupText.Visibility = backups.Count == 0 ? Visibility.Visible : Visibility.Collapsed;
	}

	void BackupNow_Click(object sender, RoutedEventArgs e)
	{
		SaveRules();
		if (SettingsBackup.Create(_manager, BackupReason.Manual))
		{
			LoadBackups();
		}
	}

	void ExportSettings_Click(object sender, RoutedEventArgs e)
	{
		SaveRules();
		var dialog = new SaveFileDialog
		{
			Title = L.ExportSettingsTitle,
			FileName = L.ExportFileName(DateTime.Now),
			Filter = L.SettingsFileFilter,
		};
		if (dialog.ShowDialog(this) != true)
		{
			return;
		}
		try
		{
			SettingsStore.SaveTo(Settings, dialog.FileName);
		}
		catch (Exception ex)
		{
			Log.Warn($"导出配置失败：{dialog.FileName}", ex);
			MessageDialog.Show(_manager, L.ExportSettingsTitle, L.ExportFailed(ex.Message), L.Ok);
		}
	}

	void ImportSettings_Click(object sender, RoutedEventArgs e)
	{
		var dialog = new OpenFileDialog
		{
			Title = L.ImportSettingsTitle,
			Filter = L.SettingsFileFilter,
		};
		if (dialog.ShowDialog(this) == true)
		{
			_manager.RestoreSettings(dialog.FileName);
		}
	}

	void RestoreBackup_Click(object sender, RoutedEventArgs e)
	{
		if ((sender as FrameworkElement)?.DataContext is BackupEntry entry)
		{
			_manager.RestoreSettings(entry.File);
		}
	}

	void RestoreSwitchBackup_Click(object sender, RoutedEventArgs e)
	{
		if ((sender as FrameworkElement)?.DataContext is SwitchBackup.Entry entry)
		{
			_manager.RestoreSwitchBackup(entry);
		}
	}

	void DeleteSwitchBackup_Click(object sender, RoutedEventArgs e)
	{
		if ((sender as FrameworkElement)?.DataContext is SwitchBackup.Entry entry)
		{
			SwitchBackup.Delete(entry);
			LoadBackups();
		}
	}

	void DeleteBackup_Click(object sender, RoutedEventArgs e)
	{
		if ((sender as FrameworkElement)?.DataContext is BackupEntry entry)
		{
			SettingsBackup.Delete(entry);
			LoadBackups();
		}
	}

	#endregion

	void OpenDataDir_Click(object sender, RoutedEventArgs e) => OpenInExplorer(AppPaths.DataDir);

	void CheckUpdate_Click(object sender, RoutedEventArgs e) => _ = _manager.Updater.CheckAsync(true);

	void InstallUpdate_Click(object sender, RoutedEventArgs e) => _ = _manager.Updater.InstallAsync();

	void SkipUpdate_Click(object sender, RoutedEventArgs e) => _manager.Updater.Skip();

	void CancelUpdate_Click(object sender, RoutedEventArgs e) => _manager.Updater.CancelDownload();

	void OpenReleasesPage_Click(object sender, RoutedEventArgs e) => Updater.OpenReleasesPage();

	void OpenReleaseNotes_Click(object sender, RoutedEventArgs e)
	{
		if (_manager.Updater.Latest is { } release)
		{
			Updater.OpenPage(release);
		}
	}

	void RustTrial_Click(object sender, RoutedEventArgs e)
	{
		_ = _manager.RustTrial.BeginAsync(ConfirmTrial, App.Current.StartTrial);
	}

	/// <summary>
	/// 取到版本和大小以后先说清楚会发生什么，同意了再下载。
	/// </summary>
	bool ConfirmTrial(RustTrial.Package package) => MessageDialog.Show(_manager, L.RustTrialConsentTitle(package.Version.ToString(3)),
			L.RustTrialConsent((package.Size / 1048576.0).ToString("0.0")), L.RustTrialStart, L.Cancel) == 0;

	void CancelRustTrial_Click(object sender, RoutedEventArgs e) => _manager.RustTrial.Cancel();

	void Switch_Click(object sender, RoutedEventArgs e) => _ = _manager.EditionSwitch.BeginAsync(ConfirmSwitch);

	/// <summary>
	/// 取到版本以后先说清楚会发生什么，同意了再下载。
	/// </summary>
	bool ConfirmSwitch(EditionSwitch.Package package)
	{
		if (MessageDialog.Show(_manager, L.SwitchConsentTitle(package.Version.ToString(3)),
				L.SwitchConsent((package.Size / 1048576.0).ToString("0.0"), Updater.CurrentVersion.ToString(3)), L.SwitchStart, L.Cancel) != 0)
		{
			return false;
		}
		// 正在改、还没存下来的规则也要进备份，带到 Rust 版
		SaveRules();
		return true;
	}

	void CancelSwitch_Click(object sender, RoutedEventArgs e) => _manager.EditionSwitch.Cancel();

	/// <summary>
	/// 刷新「换成 Rust 版」卡片，时机和 RenderUpdate 一样。
	/// </summary>
	void RenderRust()
	{
		var (change, trial, updater) = (_manager.EditionSwitch, _manager.RustTrial, _manager.Updater);
		bool idle = !change.IsBusy && !trial.IsBusy && !updater.IsInstalling;
		SwitchButton.IsEnabled = idle;
		RustTrialButton.IsEnabled = idle;
		InstallUpdateButton.IsEnabled = !change.IsBusy && !trial.IsBusy;
		RenderSwitch();
		RenderTrial();
	}

	void RenderSwitch()
	{
		var change = _manager.EditionSwitch;
		var status = change.Status;
		bool downloading = status == EditionSwitchStatus.Downloading;
		var text = status switch
		{
			EditionSwitchStatus.Idle => change.Message,
			EditionSwitchStatus.Checking => L.SwitchChecking,
			EditionSwitchStatus.Downloading => L.SwitchDownloading(change.Current?.Version.ToString(3)),
			EditionSwitchStatus.Verifying => L.SwitchVerifying,
			EditionSwitchStatus.KeepingClassic => L.SwitchKeepingClassic(Updater.CurrentVersion.ToString(3)),
			EditionSwitchStatus.BackingUp => L.SwitchBackingUp,
			EditionSwitchStatus.Installing => L.SwitchInstalling,
			EditionSwitchStatus.Failed => change.Message,
		};
		SwitchText.Text = downloading && change.Current is { } package
				? $"{text}  {package.Size * change.Progress / 1048576.0:0.0} / {package.Size / 1048576.0:0.0} MB" : text;
		// 正在试用时不再留着上次换版本的结果，反过来也一样，免得两句话混在一起
		SwitchPanel.Visibility = text == null || _manager.RustTrial.IsBusy ? Visibility.Collapsed : Visibility.Visible;
		SwitchBar.Visibility = change.IsBusy ? Visibility.Visible : Visibility.Collapsed;
		SwitchBar.IsIndeterminate = change.IsBusy && !downloading;
		SwitchBar.Value = change.Progress;
		CancelSwitchButton.Visibility = change.CanCancel ? Visibility.Visible : Visibility.Collapsed;
	}

	void RenderTrial()
	{
		var trial = _manager.RustTrial;
		var status = trial.Status;
		var version = trial.Current?.Version.ToString(3);
		bool downloading = status == RustTrialStatus.Downloading;
		var text = status switch
		{
			RustTrialStatus.Idle => trial.Message,
			RustTrialStatus.Checking => L.RustTrialChecking,
			RustTrialStatus.Downloading => L.RustTrialDownloading(version),
			RustTrialStatus.Verifying => L.RustTrialVerifying,
			RustTrialStatus.Starting => L.RustTrialStarting,
			RustTrialStatus.Failed => trial.Message,
		};
		RustTrialText.Text = downloading && trial.Current is { } package
				? $"{text}  {package.Size * trial.Progress / 1048576.0:0.0} / {package.Size / 1048576.0:0.0} MB" : text;
		RustTrialPanel.Visibility = text == null || _manager.EditionSwitch.IsBusy ? Visibility.Collapsed : Visibility.Visible;
		RustTrialBar.Visibility = trial.IsBusy ? Visibility.Visible : Visibility.Collapsed;
		RustTrialBar.IsIndeterminate = trial.IsBusy && !downloading;
		RustTrialBar.Value = trial.Progress;
		CancelRustTrialButton.Visibility = trial.IsBusy && status != RustTrialStatus.Starting ? Visibility.Visible : Visibility.Collapsed;
	}

	/// <summary>
	/// 切到指定的页（托盘「检查更新…」、更新通知打开「关于」页）。
	/// </summary>
	public void ShowPage(SettingsPage page)
	{
		ClearSearchHighlight();
		SettingsSearchBox.Clear();
		var item = (ListBoxItem)NavList.Items[(int)page];
		item.IsSelected = true;
		item.BringIntoView();
	}

	// 「关于」页更新内容区当前显示的是哪个版本的说明，没变就不重排
	Updater.Release? _shownNotes;

	/// <summary>
	/// 按 Updater 的状态刷新「关于」页的更新区域；设置窗口开着时每次状态变化都调用，重新打开时按当前状态显示（下载照常在后台进行）。
	/// </summary>
	void RenderUpdate()
	{
		var updater = _manager.Updater;
		var status = updater.Status;
		bool checking = status == UpdateStatus.Checking;
		UpdateCheckingBar.IsIndeterminate = checking;
		UpdateCheckingBar.Visibility = checking ? Visibility.Visible : Visibility.Collapsed;
		CheckUpdateButton.IsEnabled = status is not (UpdateStatus.Checking or UpdateStatus.Downloading or UpdateStatus.Verifying or UpdateStatus.Installing);
		UpdateStatusRun.Text = status switch
		{
			UpdateStatus.Idle => updater.Message ?? LastCheckText(),
			UpdateStatus.Checking => L.UpdateChecking,
			UpdateStatus.UpToDate => L.UpdateUpToDate(Updater.CurrentVersion.ToString(3)),
			UpdateStatus.Available => updater.Message ?? L.UpdateFound(updater.Latest?.Version.ToString(3)),
			UpdateStatus.Downloading => L.UpdateDownloading(updater.Latest?.Version.ToString(3)),
			UpdateStatus.Verifying => L.UpdateVerifying,
			UpdateStatus.Installing => updater.Message ?? L.UpdateStartingInstaller,
			UpdateStatus.Failed => $"{updater.Message} ",
		};
		UpdateReleasesLink.Inlines.Clear();
		if (status == UpdateStatus.Failed)
		{
			UpdateReleasesLink.Inlines.Add(L.OpenReleasesPage);
		}
		var release = updater.Latest;
		UpdateAvailableCard.Visibility = release != null ? Visibility.Visible : Visibility.Collapsed;
		if (release == null)
		{
			_shownNotes = null;
			return;
		}
		UpdateVersionText.Text = L.UpdateVersionTitle(release.Version.ToString(3), Updater.CurrentVersion.ToString(3));
		if (release != _shownNotes)
		{
			_shownNotes = release;
			MessageDialog.FillMessage(UpdateNotesPanel, release.Notes ?? string.Empty);
			UpdateNotesScroll.ScrollToTop();
		}
		bool showsNotes = Updater.ShowsNotes;
		UpdateNotesScroll.Visibility = showsNotes && !string.IsNullOrEmpty(release.Notes) ? Visibility.Visible : Visibility.Collapsed;
		UpdateNotesMissing.Visibility = showsNotes && release.Notes == null ? Visibility.Visible : Visibility.Collapsed;
		UpdateNotesButton.Visibility = showsNotes ? Visibility.Collapsed : Visibility.Visible;
		bool waiting = status is UpdateStatus.Available or UpdateStatus.Failed;
		UpdateActions.Visibility = waiting ? Visibility.Visible : Visibility.Collapsed;
		UpdateProgressPanel.Visibility = waiting ? Visibility.Collapsed : Visibility.Visible;
		bool downloading = status == UpdateStatus.Downloading;
		CancelUpdateButton.Visibility = downloading ? Visibility.Visible : Visibility.Collapsed;
		// 校验、启动安装只要一会儿，进度条停在满格
		UpdateProgressBar.Value = downloading ? updater.Progress : 1;
		double total = release.AssetSize / 1048576.0;
		UpdateProgressText.Text = downloading ? $"{total * updater.Progress:0.0} / {total:0.0} MB" : status == UpdateStatus.Verifying ? L.UpdateDownloaded : string.Empty;
	}

	/// <summary>
	/// 空闲时显示上次检查的时间：今天、昨天只写时刻，更早的写日期。
	/// </summary>
	string LastCheckText()
	{
		if (Settings.LastUpdateCheck is not DateTime last)
		{
			return L.UpdateNeverChecked;
		}
		return L.UpdateLastChecked(last);
	}

	/// <summary>
	/// 填充「致谢」页和关于页的「感谢 N 位用户」链接；名单读不出来时记日志，两处都显示读取失败，不显示空名单。
	/// </summary>
	void LoadThanks()
	{
		try
		{
			var people = ThanksList.Load();
			ThanksItems.ItemsSource = people;
			ThanksLinkText.Text = L.ThanksLink(people.Count);
		}
		catch (Exception ex)
		{
			Log.Error("读取致谢名单失败", ex);
			ThanksError.Text = L.ThanksLoadFailed(ex.Message);
			ThanksError.Visibility = Visibility.Visible;
			ThanksLinkText.Text = L.ThanksLoadFailedLink;
		}
	}

	void ThanksLink_Click(object sender, RoutedEventArgs e) => ThanksNavItem.IsSelected = true;

	void Website_Click(object sender, RoutedEventArgs e)
	{
		try
		{
			Process.Start(new ProcessStartInfo(WebsitePage) { UseShellExecute = true })?.Dispose();
		}
		catch (Exception ex)
		{
			Log.Warn("打开官网失败", ex);
		}
	}

	void Feedback_Click(object sender, RoutedEventArgs e)
	{
		try
		{
			Process.Start(new ProcessStartInfo(IssuesPage) { UseShellExecute = true })?.Dispose();
		}
		catch (Exception ex)
		{
			Log.Warn("打开反馈页面失败", ex);
		}
	}

	static void OpenInExplorer(string folder)
	{
		try
		{
			// 经资源管理器打开，遵守用户设置的文件夹默认打开方式（如 Files），也不继承 MyDesktop 的 Job 限制；
			// 末尾补上分隔符，明确是目录
			ExplorerShell.Open(Path.EndsInDirectorySeparator(folder) ? folder : folder + Path.DirectorySeparatorChar, folder);
		}
		catch (Exception ex)
		{
			Log.Warn($"打开文件夹失败：{folder}", ex);
		}
	}
}
