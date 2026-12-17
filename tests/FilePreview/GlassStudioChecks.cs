using System.Reflection;
using System.Runtime.InteropServices;
using System.Text.Json;
using System.Windows;
using System.Windows.Controls;
using System.Windows.Input;
using System.Windows.Interop;
using System.Windows.Threading;
using MyDesktop.Core;
using MyDesktop.Models;
using MyDesktop.Services;
using MyDesktop.Views;
using static MyDesktop.Native.NativeMethods;

namespace MyDesktop.Tests;

internal static partial class PreviewTests
{
	[DllImport("user32.dll")]
	static extern bool IsWindowEnabled(nint hwnd);

	// 使用测试入口创建的非输入桌面。只创建窗口，不启动接管、全局钩子和显示器取景。
	static async Task GlassStudioChecks(string report)
	{
		int before = _count;
		var original = GlassStyle.LegacyPresets[1];
		var settings = new AppSettings { GlassAutoCapture = false, GlassMaterial = original, RaiseFenceOnClick = true, DefaultEffect = BackgroundEffect.LiquidGlass };
		var manager = new FenceManager(settings);
		var windows = (IList<FenceWindow>)manager.Windows;
		// 模拟已有清晰壁纸使用者，避免刷新分区外观时启动真实壁纸读取服务。
		typeof(WallpaperBlur).GetField("_glass", BindingFlags.NonPublic | BindingFlags.Instance)!.SetValue(manager.Wallpaper, true);
		FenceWindow Zone(string title)
		{
			var model = new FenceSettings { Title = title, X = 80, Y = 90, Width = 480, Height = 300, Effect = BackgroundEffect.LiquidGlass };
			settings.Fences.Add(model);
			var window = new FenceWindow(manager, model);
			windows.Add(window);
			new WindowInteropHelper(window).EnsureHandle();
			window.UpdateTitle();
			window.ApplyFonts();
			window.ApplyAppearance();
			window.ApplyViewMode();
			window.ApplyBounds();
			return window;
		}
		var fence = Zone("A");
		var other = Zone("B");
		settings.Groups.Add(new FenceGroup { Active = fence.Model.Id, Members = [fence.Model.Id, other.Model.Id] });
		manager.RefreshAllTabs();
		var item = FenceItem.Create(new FileInfo(Local("中文 and English.txt")));
		((IList<FenceItem>)fence.Items).Add(item);
		fence.Show();
		var owner = new SettingsWindow(manager, SettingsPage.Appearance);
		owner.Show();
		var edit = ItemOps.FindDescendant<Button>(owner.GlassCard)!;
		Check(edit.IsVisible && edit.IsEnabled, "settings glass edit button");

		GlassStudio Open(FenceWindow? target = null)
		{
			// 若误用了 ShowDialog，嵌套消息循环会先执行这个回调，主动收尾后令本项失败。
			var guard = owner.Dispatcher.InvokeAsync(() => Application.Current.Windows.OfType<GlassStudio>().Single().Close(), DispatcherPriority.Background);
			if (target == null)
			{
				edit.RaiseEvent(new RoutedEventArgs(Button.ClickEvent));
			}
			else
			{
				GlassStudio.Open(manager, target, null);
			}
			Check(guard.Abort(), "editor returns without entering a modal loop");
			var editor = Application.Current.Windows.OfType<GlassStudio>().Single();
			Check(!ComponentDispatcher.IsThreadModal && IsWindowEnabled(windows[0].Handle) && IsWindowEnabled(new WindowInteropHelper(owner).Handle), "native zone and settings enabled");
			Check(editor.IsVisible && IsWindowEnabled(new WindowInteropHelper(editor).Handle), "editor enabled");
			return editor;
		}

		static void Toggle(CheckBox box)
		{
			box.IsChecked = box.IsChecked != true;
			box.RaiseEvent(new RoutedEventArgs(CheckBox.ClickEvent));
		}

		static void Finish(GlassStudio editor, bool apply)
		{
			var footer = ((Grid)editor.Content).Children.OfType<DockPanel>().Last();
			var button = footer.Children.OfType<Button>().Single(b => b.IsCancel != apply);
			button.RaiseEvent(new RoutedEventArgs(Button.ClickEvent));
		}

		void Cleared() => Check(manager.GlassEditor == null && manager.PreviewStyle == null && manager.PreviewZone == null && manager.PreviewQuality == null,
				"editor and temporary overrides cleared");

		var studio = Open();
		Check(!owner.GlassRefractionSlider.IsEnabled && edit.IsEnabled && owner.BackgroundBox.IsEnabled, "only quick settings are disabled");
		Check(studio.Owner == owner && studio.LivePreview.IsChecked != true && manager.PreviewStyle == null, "global opening does not preview");
		Check(studio.Profiles.SelectedIndex == 8 && studio.Profiles.SelectedItem.Equals(L.GlassLegacyPreset(L.GlassPresets[1])), "preserve legacy values");
		studio.Profiles.SelectedIndex = 1;
		Check(studio.Profiles.Items[8].Equals(L.GlassPresets[8]) && settings.GlassMaterial == original, "new preset remains a draft");
		studio.WindowState = WindowState.Minimized;
		Check(Open() == studio && studio.WindowState == WindowState.Normal && studio.Profiles.SelectedIndex == 1, "restore the same draft");
		owner.WindowState = WindowState.Minimized;
		Check(Open(fence) == studio && owner.WindowState == WindowState.Normal
				&& studio.Scope.Text.Contains(L.GlassDraftPending), "opening another scope preserves unsaved changes");

		PreparePlainKey();
		fence.Activate();
		var list = (ListBox)fence.FindName("ItemsList");
		var box = (ListBoxItem)list.ItemContainerGenerator.ContainerFromIndex(0);
		void Press(RoutedEvent route) => box.RaiseEvent(new MouseButtonEventArgs(Mouse.PrimaryDevice, Environment.TickCount, MouseButton.Left) { RoutedEvent = route });
		Press(Mouse.PreviewMouseDownEvent);
		Press(Mouse.MouseDownEvent);
		Press(Mouse.PreviewMouseUpEvent);
		Press(Mouse.MouseUpEvent);
		var handle = new WindowInteropHelper(studio).Handle;
		Check(list.SelectedItem == item && fence.IsKeyboardFocusWithin, "zone icon selected and focused");
		Check(manager.IsClickRaised(fence) && DesktopHost.TopToBottom([handle, fence.Handle]).First() == fence.Handle, "zone click raises above editor");

		// 在这一对窗口上合成拖动开始、位移和松手，不移动系统鼠标。
		var start = fence.GetBounds();
		SendMessageTimeout(fence.Handle, WM_ENTERSIZEMOVE, 0, 0, SMTO_ABORTIFHUNG, 500, out _);
		SetWindowPos(fence.Handle, 0, start.Left + 20, start.Top + 20, 0, 0, SWP_NOSIZE | SWP_NOACTIVATE | SWP_NOZORDER);
		SendMessageTimeout(fence.Handle, WM_EXITSIZEMOVE, 0, 0, SMTO_ABORTIFHUNG, 500, out _);
		await Dispatcher.Yield(DispatcherPriority.Background);
		Check(fence.Model.X == start.Left + 20 && fence.Model.Y == start.Top + 20, "zone move committed");
		await manager.ActivateTabAsync(other, true);
		Check(!fence.IsVisible && other.IsVisible && IsWindowEnabled(other.Handle) && manager.IsClickRaised(other), "tab switch keeps interaction");
		manager.OnClickRaisePress(handle, default);
		studio.Activate();
		studio.ProfileName.Focus();
		Check(!manager.IsClickRaised(other) && studio.ProfileName.IsKeyboardFocused, "focus returns to editor");
		await manager.ActivateTabAsync(fence, false);

		Toggle(studio.LivePreview);
		Check(manager.GlassFor(fence.Model) == GlassStyle.Presets[1] && settings.GlassMaterial == original && IsWindowEnabled(fence.Handle), "live draft and interaction");
		Toggle(studio.Compare);
		Check(manager.GlassFor(fence.Model) == original, "compare with original");
		Toggle(studio.Compare);
		Toggle(studio.LivePreview);
		Check(manager.PreviewStyle == null && manager.PreviewQuality == null, "disable preview");
		studio.Profiles.SelectedIndex = 7;
		Toggle(studio.LivePreview);
		var controls = studio.Device.Children.OfType<ComboBox>().ToArray();
		Check(manager.PreviewQuality == GlassQuality.Standard && controls[0].SelectedIndex == 1, "optical glass leaves quality alone");
		controls[0].SelectedIndex = 3;
		Check(manager.PreviewQuality == GlassQuality.Levels[3] && settings.GlassQuality == GlassQuality.Standard, "explicit Ultra selection remains temporary");
		Toggle(studio.Compare);
		Check(manager.PreviewQuality == GlassQuality.Standard && manager.PreviewStyle == original, "compare includes original quality");
		Toggle(studio.Compare);
		Check(manager.PreviewQuality == GlassQuality.Levels[3] && manager.PreviewStyle == GlassStyle.Presets[7], "return to draft quality");
		controls[1].SelectedIndex = Array.IndexOf(GlassQuality.Sizes, 200);
		controls[2].SelectedIndex = Array.IndexOf(GlassQuality.Rates, 90);
		var manual = GlassQuality.Levels[3] with { Percent = 200, Fps = 90 };
		Check(manager.PreviewQuality == manual && controls[0].SelectedIndex == 4, "custom quality before switching presets");
		GlassSliderChecks(studio, manager, manual, report);
		Finish(studio, false);
		Cleared();
		Check(settings.GlassMaterial == original && settings.GlassQuality == GlassQuality.Standard, "cancel retains original");
		Check(owner.GlassRefractionSlider.IsEnabled && owner.GlassRefractionSlider.Value == original.Refraction, "cancel restores quick settings");

		studio = Open();
		studio.ProfileName.Focus();
		InputManager.Current.ProcessInput(new KeyEventArgs(Keyboard.PrimaryDevice, PresentationSource.FromVisual(studio), Environment.TickCount, Key.Escape)
		{
			RoutedEvent = Keyboard.PreviewKeyDownEvent,
		});
		Check(!studio.IsVisible, "Escape cancels editor");
		Cleared();

		studio = Open();
		Finish(studio, true);
		Check(settings.GlassMaterial == original, "apply without changes retains legacy preset");
		studio = Open();
		studio.Profiles.SelectedIndex = 1;
		Finish(studio, true);
		Cleared();
		Check(settings.GlassMaterial == GlassStyle.Presets[1], "explicit global change");
		Check(owner.GlassRefractionSlider.IsEnabled && owner.GlassRefractionSlider.Value == settings.GlassMaterial.Refraction, "apply refreshes quick settings");

		studio = Open();
		var local = Open(fence);
		Check(!studio.IsVisible && local.Owner == null && local.ShowInTaskbar && local.EditingZone == fence, "clean change of target");
		local.Profiles.SelectedIndex = 2;
		Toggle(local.LivePreview);
		Check(manager.GlassFor(fence.Model) == GlassStyle.Presets[2] && manager.GlassFor(other.Model) == settings.GlassMaterial, "local override");
		var setBackground = typeof(FenceWindow).GetMethod("SetBackground", BindingFlags.NonPublic | BindingFlags.Instance)!;
		setBackground.Invoke(fence, [BackgroundEffect.LiquidGlass]);
		Check(local.IsVisible && manager.PreviewStyle == GlassStyle.Presets[2], "reselecting the current background keeps the draft");
		manager.SetPrivacyMode(true);
		Check(!local.LivePreview.IsEnabled && manager.PreviewStyle == null && manager.PreviewQuality == null, "privacy clears override");
		manager.SetPrivacyMode(false);
		Check(local.LivePreview.IsEnabled && local.LivePreview.IsChecked == false && local.Profiles.SelectedIndex == 2, "privacy preserves draft only");
		Toggle(local.LivePreview);
		fence.Model.PasswordLocked = true;
		typeof(FenceWindow).GetMethod("ApplyPasswordLock", BindingFlags.NonPublic | BindingFlags.Instance)!.Invoke(fence, null);
		Check(!local.LivePreview.IsEnabled && manager.PreviewStyle == null && manager.PreviewQuality == null, "locking a target clears preview");
		fence.RemovePasswordLock();
		Check(local.LivePreview.IsEnabled && local.LivePreview.IsChecked == false, "unlock does not resume preview");
		Toggle(local.LivePreview);
		local.SuspendPreview();
		Check(local.LivePreview.IsChecked == false && manager.PreviewStyle == null, "session interruption");
		Finish(local, true);
		Cleared();
		Check(fence.Model.GlassMaterial == GlassStyle.Presets[2] && settings.GlassMaterial == GlassStyle.Presets[1], "apply to one zone only");

		// 旧配方不因改名重写。现有同名用户配方仍可单独选中和导出。
		string optical = L.GlassPresets[7];
		bool english = L.Current == UiLanguage.English;
		Check(optical == (english ? "Optical glass" : "光学玻璃") && L.GlassQualityOptions[3] == (english ? "Ultra" : "极致"), "material and quality names");
		settings.GlassMaterial = GlassStyle.LegacyPresets[7];
		studio = Open();
		Check(studio.Profiles.SelectedItem.Equals(L.GlassLegacyPreset(optical)), "legacy optical label");
		Finish(studio, true);
		Check(settings.GlassMaterial == GlassStyle.LegacyPresets[7] && settings.GlassQuality == GlassQuality.Standard, "legacy optical retained on apply");
		var personal = GlassStyle.Presets[7] with { Continuity = 13 };
		string previousName = english ? "Ultra" : "极致画质";
		settings.GlassLibrary[optical] = personal;
		settings.GlassLibrary[previousName] = GlassStyle.LegacyPresets[7];
		studio = Open();
		Toggle(studio.LivePreview);
		Check(studio.ProfileName.Text == previousName && manager.PreviewStyle == GlassStyle.LegacyPresets[7], "user preset using former name");
		studio.Profiles.SelectedIndex = GlassStyle.Presets.Length;
		Check(studio.Profiles.SelectedItem.Equals(L.GlassCustomPreset(optical)) && studio.ProfileName.Text == optical && manager.PreviewStyle == personal,
				"user preset with same name");
		controls = studio.Device.Children.OfType<ComboBox>().ToArray();
		controls[0].SelectedIndex = 3;
		controls[1].SelectedIndex = Array.IndexOf(GlassQuality.Sizes, 200);
		controls[2].SelectedIndex = Array.IndexOf(GlassQuality.Rates, 90);
		studio.Profiles.SelectedIndex = 7;
		Check(manager.PreviewStyle == GlassStyle.Presets[7] && manager.PreviewQuality == manual, "optical glass with custom quality");
		Finish(studio, true);
		var saved = JsonSerializer.Deserialize<AppSettings>(JsonSerializer.Serialize(settings))!;
		Check(saved.GlassMaterial == GlassStyle.Presets[7] && saved.GlassQuality == manual && saved.GlassLibrary[optical] == personal
				&& saved.GlassLibrary[previousName] == GlassStyle.LegacyPresets[7], "settings round trip with both user names");
		using var exported = JsonDocument.Parse(JsonSerializer.Serialize(saved.GlassLibrary[optical]));
		Check(GlassStyleConverter.Parse(exported.RootElement, true) == personal && !exported.RootElement.TryGetProperty(nameof(AppSettings.GlassQuality), out _),
				"material export contains no quality setting");
		local = Open(fence);
		local.Profiles.SelectedIndex = 7;
		Finish(local, true);
		Check(fence.Model.GlassMaterial == GlassStyle.Presets[7] && settings.GlassQuality == manual, "local optical apply preserves custom quality");

		fence.Model.Effect = null;
		local = Open(fence);
		local.Profiles.SelectedIndex = 7;
		Toggle(local.LivePreview);
		owner.BackgroundBox.SelectedIndex = Array.IndexOf(Enum.GetValues<BackgroundEffect>(), BackgroundEffect.Translucent);
		Check(!local.IsVisible && fence.Model.Effect == null && settings.DefaultEffect == BackgroundEffect.Translucent, "change of inherited material closes stale editor");
		Cleared();
		owner.BackgroundBox.SelectedIndex = Array.IndexOf(Enum.GetValues<BackgroundEffect>(), BackgroundEffect.LiquidGlass);

		local = Open(fence);
		local.Profiles.SelectedIndex = 7;
		Toggle(local.LivePreview);
		windows.Remove(fence);
		settings.Fences.Remove(fence.Model);
		fence.CloseForReal();
		Cleared();
		Check(!local.IsVisible && settings.GlassQuality == manual, "deleting target cancels editor");
		studio = Open();
		Toggle(studio.LivePreview);
		owner.Close();
		Cleared();
		Check(!studio.IsVisible && manager.Glass.Sources.Length == 0 && manager.Wallpaper.GlassImages.Length == 0, "owner closed and no real capture");
		GlassStudio.Open(manager, other, null);
		manager.Shutdown();
		Cleared();
		File.AppendAllText(report, $"glass studio {_count - before} checks passed\n");
	}

	// 通过控件命令触发吸附和 ValueChanged，直接给 Value 赋值能绕过刻度限制。
	static void GlassSliderChecks(GlassStudio studio, FenceManager manager, GlassQuality manual, string report)
	{
		var sliders = new[] { studio.Lens, studio.Surface, studio.Light, studio.Motion }
				.SelectMany(group => group.Children.OfType<Grid>()).Select(row => row.Children.OfType<Slider>().Single()).ToArray();
		Check(sliders.Length == GlassStyle.Parameters.Length, "all glass parameters have sliders");
		var restore = ((DockPanel)studio.Profiles.Parent).Children.OfType<Button>().Single();
		var failures = new List<string>();
		int count = 0;
		for (int index = 0; index < GlassStyle.Presets.Length; index++)
		{
			if (index == 8)
			{
				continue;
			}
			studio.Profiles.SelectedIndex = index;
			var preset = GlassStyle.Presets[index];
			Check(manager.PreviewQuality == manual && manager.PreviewStyle == preset, $"preset {index} only changes material");
			foreach (var (parameter, slider) in GlassStyle.Parameters.Zip(sliders))
			{
				int value = parameter.Read(preset);
				bool onTick = slider.IsSnapToTickEnabled && slider.Value == value && (value - slider.Minimum) % slider.TickFrequency == 0;
				bool increase = value < slider.Maximum;
				(increase ? Slider.IncreaseSmall : Slider.DecreaseSmall).Execute(null, slider);
				double changed = slider.Value;
				bool updated = changed != value && manager.PreviewStyle == parameter.Change(preset, (int)changed);
				(increase ? Slider.DecreaseSmall : Slider.IncreaseSmall).Execute(null, slider);
				if (!onTick || !updated || slider.Value != value || manager.PreviewStyle != preset)
				{
					failures.Add($"{index}/{parameter.Name} step={slider.TickFrequency} {value} -> {changed} -> {slider.Value}");
					studio.Profiles.SelectedIndex = index;
				}
				count++;
			}
			Slider.IncreaseSmall.Execute(null, sliders[0]);
			restore.RaiseEvent(new RoutedEventArgs(Button.ClickEvent));
			Check(manager.PreviewStyle == preset && manager.PreviewQuality == manual, $"restore preset {index} keeps manual quality");
		}
		File.AppendAllText(report, $"glass sliders {count} round trips, {failures.Count} failed\n");
		Check(failures.Count == 0, string.Join(Environment.NewLine, failures));
	}
}
