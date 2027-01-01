using System.Windows;
using System.Windows.Controls;
using MyDesktop.Core;
using Alias = MyDesktop.Core.L.SettingAliases;

namespace MyDesktop.Views;

internal partial class SettingsWindow
{
	readonly record struct SearchLocation(FrameworkElement Target, string? Hint = null);

	/// <summary>
	/// 按设置页的顺序登记。新增选项只需给出实际控件和标题资源。不可用时的替代位置在切页排版后求值。
	/// 不遍历控件文本，避免把用户路径、规则内容或激活码收进索引。
	/// </summary>
	List<SettingEntry> BuildSettingsCatalog()
	{
		List<SettingEntry> entries = [];
		SettingsPage page = SettingsPage.General;
		SettingText pageName = new(() => L.SettingsPageName(page));
		SettingText? section = null;

		void Page(SettingsPage next)
		{
			page = next;
			pageName = new(() => L.SettingsPageName(next));
			section = null;
		}

		void Section(Func<string>? name) => section = name == null ? null : new(name);

		void Add(FrameworkElement target, Func<string> title, string aliases = "", Func<SearchLocation>? fallback = null)
		{
			entries.Add(new(page, new(title), pageName, section, aliases, () =>
					(target.IsVisible && target.IsEnabled) || fallback == null ? new(target) : fallback()));
		}

		void Reset(Button button)
		{
			Section(null);
			Add(button, () => L.ResetPageTitle, Alias.Reset);
		}

		Section(() => L.LanguageSection);
		Add(LanguageBox, () => L.LanguageTitle, Alias.Language);
		Section(() => L.SectionStartup);
		Add(AutoStartBox, () => L.AutoStartLabel, Alias.AutoStart);
		Section(() => L.SectionSearch);
		Add(HotkeyBox, () => L.PeekHotkeyLabel, Alias.Hotkey);
		Add(PeekSearchBox, () => L.PeekSearchLabel);
		Add(PeekSearchLockedBox, () => L.PeekSearchLockedLabel, fallback: () =>
				PeekSearchBox.IsChecked == true ? new(PeekSearchLockedBox, L.SearchBusy) : SearchPrerequisite());
		Add(FileSearchBox, () => L.FileSearchTitle, Alias.Files, SearchPrerequisite);
		// 不同需求可独立发布。仅在当前窗口存在对应控件时登记，不要求用户先开启文件搜索。
		var bundled = FindName("BundledSearchRadio") as RadioButton;
		var external = FindName("ExternalSearchRadio") as RadioButton;
		if (bundled != null && external != null && FindName("ExternalSearchRefreshButton") is Button refresh)
		{
			Add(bundled, () => L.BuiltInSearch, Alias.BundledSource, SearchPrerequisite);
			Add(external, () => L.SearchInstalledEverything, Alias.InstalledSource, SearchPrerequisite);
			Add(refresh, () => L.SearchDetectEverything, Alias.DetectSource, () =>
					!external.IsEnabled ? SearchPrerequisite()
					: external.IsChecked != true ? new(external, L.SearchChoose(L.SearchInstalledEverything))
					: new(external, PrivacyModeBox.IsChecked == true ? L.SearchPrivacyPaused : L.SearchBusy));
		}
		Add(SearchOptionsButton, () => L.SearchOptions, fallback: FileSearchPrerequisite);
		Add(SearchServiceButton, () => L.SearchService, Alias.Index, FileSearchPrerequisite);
		Add(ClearFileUsageButton, () => L.ClearFileUsage);

		Section(() => L.SectionPreview);
		Add(SpacePreviewTitle, () => L.SpacePreviewLabel, Alias.Preview);
		Add(PreviewNoneRadio, () => L.SearchPreviewOff, Alias.PreviewOff);
		Add(RedetectButton, () => L.Redetect);
		Add(PreviewBuiltInRadio, () => L.BuiltInPreview);
		Add(PreviewQuickLookRadio, () => L.PreviewQuickLook, fallback: DetectPreview);
		Add(PreviewPeekRadio, () => L.PreviewPowerToys, fallback: DetectPreview);
		Add(PreviewSeerRadio, () => L.PreviewSeer, fallback: DetectPreview);
		Add(PreviewPulseRadio, () => L.PreviewPulse, fallback: DetectPreview);
		Add(InstallPulse, () => L.PulseInstall, fallback: PulsePrerequisite);
		Add(ExportPulse, () => L.PulseExport, fallback: PulsePrerequisite);
		Add(PreviewCustomRadio, () => L.PreviewCustom);
		Add(PreviewFollowBox, () => L.PreviewFollow, fallback: BuiltInPreview);
		Add(PreviewBackgroundBox, () => L.PreviewBackground, fallback: () =>
				PreviewFollowBox.IsVisible ? new(PreviewFollowBox, L.SearchDisable(L.PreviewFollow)) : BuiltInPreview());
		Add(CustomPreviewPathBox, () => L.SearchPreviewPath, fallback: CustomPreview);
		Add(CustomPreviewArgsBox, () => L.SearchPreviewArgs, fallback: CustomPreview);
		Section(() => L.SectionPerformance);
		Add(HardwareAccelerationBox, () => L.HardwareAccelerationLabel, "GPU");
		Reset(ResetGeneralButton);

		Page(SettingsPage.Desktop);
		Section(() => L.SectionMouse);
		Add(DoubleClickBox, () => L.DoubleClickHideLabel, Alias.Mouse);
		Add(DoubleClickTargetBox, () => L.SearchDoubleClickTarget, Alias.HideTargets, DoubleClick);
		Add(StartupVisibilityBox, () => L.StartupVisibilityLabel, Alias.Startup, DoubleClick);
		Add(StartupHideTargetBox, () => L.SearchStartupTarget, Alias.HideTargets, () =>
				StartupVisibilityBox.IsEnabled ? new(StartupVisibilityBox, L.SearchStartupHide) : DoubleClick());
		Add(DrawToCreateBox, () => L.DrawToCreateLabel);
		Add(DesktopSingleClickOpenBox, () => L.SingleClickDesktopLabel);
		Section(() => L.SectionContextMenu);
		Add(DesktopMenuBox, () => L.ShowInDesktopMenuLabel);
		Reset(ResetDesktopButton);

		Page(SettingsPage.Fences);
		Add(RaiseFenceOnClickBox, () => L.RaiseFenceOnClickLabel);
		Section(() => L.SectionIcons);
		Add(FenceSingleClickOpenBox, () => L.SingleClickFenceLabel);
		Section(() => L.SectionRollUp);
		Add(ExpandOnHoverBox, () => L.HoverExpandLabel, Alias.Roll);
		Add(YieldAfterOpenBox, () => L.YieldAfterOpenLabel);
		Add(CollapseDelaySlider, () => L.CollapseDelayLabel);
		Add(ShowTitleBarsBox, () => L.ShowTitleBarsLabel);
		Add(AutoHideBox, () => L.AutoHideLabel, fallback: () => new(ShowTitleBarsBox, L.SearchEnable(L.ShowTitleBarsLabel)));
		Add(AutoHideLineBox, () => L.AutoHideLineLabel);
		Add(AutoHideLineColorBox, () => L.AutoHideLineColorLabel, fallback: () => new(AutoHideLineBox, L.SearchEnable(L.AutoHideLineLabel)));
		Add(AutoHideRevealDelaySlider, () => L.AutoHideRevealDelayLabel);
		Section(() => L.SectionTabs);
		Add(TabsFillBox, () => L.TabsFillLabel);
		Add(TabAlignmentBox, () => L.TabAlignmentLabel, Alias.Align, () => new(TabsFillBox, L.SearchDisable(L.TabsFillLabel)));
		Add(SwitchTabOnHoverBox, () => L.TabHoverLabel);
		Add(TabHoverDelaySlider, () => L.TabHoverDelayLabel, fallback: () => new(SwitchTabOnHoverBox, L.SearchEnable(L.TabHoverLabel)));
		Section(() => L.SectionMoveResize);
		Add(SnapBox, () => L.SnapLabel);
		Add(SnapGridBox, () => L.SnapGridLabel);
		Add(SnapGapSlider, () => L.SnapGapLabel, Alias.Gap, () => new(SnapBox, L.SearchEnable(L.SnapLabel)));
		if (FindName("ScreenMarginSlider") is Slider screenMargin)
		{
			Add(screenMargin, () => L.SearchScreenMargin, Alias.ScreenMargin, () => new(SnapBox, L.SearchEnable(L.SnapLabel)));
		}
		if (FindName("SnapGuidesBox") is CheckBox snapGuides)
		{
			Add(snapGuides, () => L.SearchSnapGuides, Alias.SnapGuides, () => new(SnapBox, L.SearchEnable(L.SnapLabel)));
		}
		Section(() => L.FolderZones);
		Add(ShowHiddenBox, () => L.ShowHiddenLabel);
		Add(PortalExplorerBox, () => L.OpenFoldersInExplorerLabel);
		Section(() => L.SectionManageZones);
		Add(NewFenceTitleButton, () => L.NewFenceTitle);
		Add(NewPortalFenceButton, () => L.NewPortalFenceButton);
		Add(TidyUpButton, () => L.TidyUpButton);
		Reset(ResetFencesButton);

		Page(SettingsPage.Appearance);
		Add(ColorBox, () => L.MenuBackgroundColor, Alias.Color);
		Add(OpacitySlider, () => L.SectionOpacity, Alias.Opacity);
		Section(() => L.SectionOpacity);
		Add(ContentOpacityBox, () => L.FadeContentLabel);
		Section(() => L.MenuBackgroundEffect);
		Add(BackgroundBox, () => L.MenuBackgroundEffect, Alias.Effect);
		entries.Add(new(page, new(() => L.SearchCapture), pageName, section, Alias.Capture, () =>
				!GlassStatusCard.IsVisible ? GlassPrerequisite()
				: GlassConnectButton.IsVisible && !GlassConnectButton.IsEnabled ? new(GlassConnectButton, !GlassCard.IsEnabled ? L.SearchGlassHardware : L.SearchBusy)
				: new(GlassStatusCard)));
		Add(GlassEditButton, () => L.GlassEdit, Alias.Glass, GlassPrerequisite);
		Add(BlurRadiusSlider, () => L.BlurLabel, fallback: () => new(BackgroundBox, L.SearchBlurEffect));
		Add(BorderBox, () => L.ShowBorderLabel);
		Section(() => L.GlassSettings);
		Add(GlassRefractionSlider, () => L.GlassRefraction, fallback: GlassPrerequisite);
		Add(GlassSoftnessSlider, () => L.GlassSoftness, fallback: GlassPrerequisite);
		Add(GlassDispersionSlider, () => L.GlassDispersion, fallback: GlassPrerequisite);
		Add(GlassShineSlider, () => L.GlassShine, fallback: GlassPrerequisite);
		Add(GlassPointerBox, () => L.GlassPointer, fallback: GlassPrerequisite);
		Section(null);
		Add(RadiusSlider, () => L.SectionCornerRadius, fallback: () => new(RadiusChoiceBox));
		Section(() => L.SettingsAppearanceTitle);
		Add(SettingsFollowBox, () => L.SettingsFollow, Alias.SettingsAppearance);
		Add(SettingsBackgroundBox, () => L.SettingsBackground, Alias.SettingsBackground, () => new(SettingsFollowBox, L.SearchDisable(L.SettingsFollow)));
		Section(() => L.SectionIconsAndText);
		if (FindName("AdjustIconLayoutButton") is Button adjust)
		{
			Add(adjust, () => L.SearchIconLayout, Alias.IconLayout);
		}
		Add(IconSizeBox, () => L.DefaultIconSizeLabel, Alias.Icons);
		Add(FenceFontBox, () => L.FenceFontLabel, Alias.Font);
		Add(FenceFontSizeSlider, () => L.SearchFenceFontSize, Alias.FontSize);
		Add(DesktopFontBox, () => L.DesktopFontLabel, Alias.Font);
		Add(DesktopFontSizeSlider, () => L.SearchDesktopFontSize, Alias.FontSize);
		Add(FollowTextScaleBox, () => L.FollowTextScaleLabel);
		Add(ShowIconNamesBox, () => L.ShowIconNamesLabel);
		Add(ThumbnailExtensionsBox, () => L.ThumbnailExtensionsLabel);
		Add(TextShadowBox, () => L.TextShadowLabel);
		Section(() => L.SectionStaff);
		Add(StaffInTitleBarBox, () => L.StaffInTitleBarLabel);
		Add(BarLinesBetweenTabsBox, () => L.BarLinesBetweenTabsLabel);
		Add(StaffBehindIconsBox, () => L.StaffBehindIconsLabel);
		Section(() => L.SectionAnimation);
		Add(FlightAnimationBox, () => L.FlightAnimationLabel);
		Section(null);
		Add(ResetAllAppearanceButton, () => L.ResetAppearanceLabel);
		Reset(ResetAppearanceButton);

		Page(SettingsPage.Privacy);
		Add(PrivacyModeBox, () => L.MenuPrivacyModeLabel, Alias.Mask);
		PrivacyArea(() => L.PrivacyDesktopIcons, PrivacyDesktopIconsIconsBox, PrivacyDesktopIconsNamesBox);
		PrivacyArea(() => L.PrivacyDesktopFences, PrivacyDesktopFencesIconsBox, PrivacyDesktopFencesNamesBox, PrivacyDesktopFencesTitlesBox);
		PrivacyArea(() => L.FolderZones, PrivacyPortalFencesIconsBox, PrivacyPortalFencesNamesBox, PrivacyPortalFencesTitlesBox);
		PrivacyArea(() => L.PrivacySmartFences, PrivacySmartFencesIconsBox, PrivacySmartFencesNamesBox, PrivacySmartFencesTitlesBox);
		Section(() => L.SectionOther);
		Add(PrivacyBlurLevelSlider, () => L.BlurLabel);
		Add(PrivacyRevealBox, () => L.PrivacyRevealLabel, Alias.Reveal);
		Add(PrivacyHotkeyBox, () => L.PrivacyHotkeyLabel, Alias.Hotkey);
		Add(FenceLockMethodBox, () => L.LockMethodLabel, "Windows Hello");
		Add(FenceLockPasswordButton, () => L.PasswordLockLabel, Alias.Password);
		Add(ClearFenceLockPasswordButton, () => L.ClearPassword, fallback: () => new(FenceLockPasswordButton, L.SearchNoPassword));
		Add(FenceRelockBox, () => L.RelockDelayLabel);
		Reset(ResetPrivacyButton);

		Page(SettingsPage.Overlays);
		Add(OverlaySettings.ModeBox, () => L.OverlayOrderLabel);
		Add(OverlaySettings.ShortcutArrowBox, () => L.ShowShortcutArrowsLabel, Alias.Arrows, () => CustomOverlay(OverlaySettings.ArrowOption));
		Section(() => L.OverlayOrderLabel);
		Add(OverlaySettings.CustomOrderTitle, () => L.OverlayCustomOrderLabel, fallback: () => CustomOverlay(null));
		Add(OverlaySettings.OverlaySelectAllButton, () => L.SelectAll, fallback: () => CustomOverlay(null, L.SearchOverlayAll));
		Add(OverlaySettings.OverlaySelectNoneButton, () => L.SelectNone, fallback: () => CustomOverlay(null, L.SearchOverlayNone));
		OverlayItem(() => L.SystemOverlays, () => OverlaySettings.SystemOption);
		OverlayItem(() => L.OverlayShare, () => OverlaySettings.ShareOption);
		OverlayItem(() => L.OverlayOtherSystem, () => OverlaySettings.OtherOption);
		Reset(ResetOverlaysButton);

		Page(SettingsPage.Rules);
		Add(AutoOrganizeBox, () => L.AutoOrganizeLabel);
		Add(SectionRuleListHeading, () => L.SectionRuleList, Alias.Rules);
		Section(() => L.SectionRuleList);
		Add(AddRuleButton, () => L.AddRuleButton);
		Add(AddFallbackRuleButton, () => L.AddFallbackRule, fallback: () => new(AddRuleButton, L.SearchFallbackExists));
		Add(ResetRulesButton, () => L.ResetRules);
		Add(TidyUpNowButton, () => L.TidyUpNow);
		Section(() => L.SectionCategories);
		Add(AddCategoryRulesButton, () => L.AddCategoryRules);
		Add(EditCategoriesButton, () => L.EditCategories);

		Page(SettingsPage.Backup);
		Add(BackupNowButton, () => L.BackupNow);
		Add(ExportSettingsButton, () => L.ExportSettingsButton);
		Add(ImportSettingsButton, () => L.ImportSettingsButton, Alias.Import);
		Add(SwitchBackupsHeading, () => L.RestoreSwitchBackupTitle, Alias.SwitchBackup, () => new(SectionBackupsHeading, L.SearchNoSwitchBackup));
		Add(SectionBackupsHeading, () => L.SectionBackups, Alias.Backup);

		Page(SettingsPage.ResetDefaults);
		Add(ResetAllButton, () => L.ResetAllTitle, Alias.Reset);
		Page(SettingsPage.Help);
		Add(PageHelpHeading, () => L.PageHelp);
		foreach (int i in Enumerable.Range(0, Help.Length))
		{
			entries.Add(new(page, new(() => L.HelpSections()[i].Title), pageName, null, "",
					() => new(HelpList.ItemContainerGenerator.ContainerFromIndex(i) as FrameworkElement ?? PageHelpHeading)));
		}
		Page(SettingsPage.Thanks);
		Add(PageCreditsHeading, () => L.PageCredits);

		Page(SettingsPage.About);
		Add(PageAboutHeading, () => L.PageAbout);
		Add(VersionText, () => L.SearchVersion, fallback: () => new(SponsorCard));
		Add(AboutCard, () => L.WebsiteLink, fallback: () => new(SponsorCard));
		Add(ActivateCodeBox, () => L.ActivateSponsorTitle, Alias.Sponsor, () => new(SponsorCard, L.SearchAlreadyActive));
		Section(() => L.SectionUpdates);
		Add(AutoUpdateBox, () => L.AutoUpdateLabel, fallback: () => new(StoreUpdateCard, L.StoreUpdatesLabel));
		Add(CheckUpdateButton, () => L.CheckUpdate, fallback: UpdatePrerequisite);
		Add(UpdateVersionText, () => L.SearchUpdateNotes, fallback: UpdatePrerequisite);
		Add(InstallUpdateButton, () => L.InstallUpdate, fallback: UpdatePrerequisite);
		Add(SkipUpdateButton, () => L.SkipUpdate, fallback: UpdatePrerequisite);
		Add(SwitchButton, () => L.SwitchLabel, Alias.Switch, RustPrerequisite);
		Add(RustTrialButton, () => L.RustTrialLabel, Alias.RustTrial, RustPrerequisite);
		Section(() => L.SectionData);
		Add(DataDirText, () => L.DataDirLabel, Alias.Data);
		Section(() => L.SectionFeedback);
		Add(FeedbackButton, () => L.FeedbackButton, Alias.Feedback);
		return entries;

		void PrivacyArea(Func<string> area, CheckBox icons, CheckBox names, CheckBox? titles = null)
		{
			Section(() => $"{L.SectionPrivacyWhat} › {area()}");
			Add(icons, () => L.PrivacyIcons);
			Add(names, () => L.MenuIconNames);
			if (titles != null)
			{
				Add(titles, () => L.PrivacyTitles);
			}
		}

		void OverlayItem(Func<string> title, Func<CheckBox?> option)
		{
			entries.Add(new(page, new(title), pageName, section, "", () => CustomOverlay(option())));
		}

		SearchLocation CustomOverlay(CheckBox? box, string? hint = null) => !OverlaySettings.OverlayListCard.IsVisible
				? new(OverlaySettings.ModeBox, L.SearchChoose(L.OverlayCustomOrderLabel))
				: box is { IsVisible: true } ? new(box) : new(OverlaySettings.CustomOrderTitle, OverlaySettings.SystemOption == null ? L.OverlayChecking : hint);

		SearchLocation SearchPrerequisite() => PeekSearchBox.IsChecked != true
				? new(PeekSearchBox, L.SearchEnable(L.PeekSearchLabel)) : new(FileSearchPanel, L.SearchBusy);

		SearchLocation FileSearchPrerequisite() => PeekSearchBox.IsChecked != true || !FileSearchPanel.IsEnabled ? SearchPrerequisite()
				: bundled != null && external?.IsChecked == true ? new(bundled, L.SearchChoose(L.BuiltInSearch))
				: FileSearchBox.IsChecked != true ? new(FileSearchBox, L.SearchEnable(L.FileSearchTitle))
				: new(FileSearchPanel, PrivacyModeBox.IsChecked == true ? L.SearchPrivacyPaused : L.SearchBusy);

		SearchLocation DetectPreview() => new(RedetectButton, L.SearchPreviewTool);
		SearchLocation PulsePrerequisite() => PreviewPulseRadio.IsEnabled ? new(PreviewPulseRadio, L.SearchPulseSetup) : DetectPreview();
		SearchLocation BuiltInPreview() => new(PreviewBuiltInRadio, L.SearchChoose(L.BuiltInPreview));
		SearchLocation CustomPreview() => new(PreviewCustomRadio, L.SearchChoose(L.PreviewCustom));
		SearchLocation DoubleClick() => new(DoubleClickBox, L.SearchEnable(L.DoubleClickHideLabel));

		SearchLocation GlassPrerequisite() => !GlassCard.IsEnabled ? new(BackgroundBox, L.SearchGlassHardware)
				: !GlassCard.IsVisible ? new(BackgroundBox, L.SearchGlassEffect) : new(GlassEditButton, L.SearchGlassEditing);

		SearchLocation RustPrerequisite() => StoreUpdateCard.IsVisible ? new(StoreUpdateCard, L.StoreUpdatesLabel) : new(RustCard, L.SearchBusy);

		SearchLocation UpdatePrerequisite() => StoreUpdateCard.IsVisible ? new(StoreUpdateCard, L.StoreUpdatesLabel)
				: UpdateAvailableCard.IsVisible ? new(UpdateVersionText, L.SearchBusy)
				: new(UpdateCard, CheckUpdateButton.IsEnabled ? L.SearchNoUpdate : L.SearchBusy);
	}
}
