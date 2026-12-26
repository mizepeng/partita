using System.Runtime.InteropServices;
using System.Windows;
using System.Windows.Controls;
using System.Windows.Media;
using System.Windows.Media.Imaging;
using System.Windows.Threading;
using MyDesktop.Core;
using MyDesktop.Models;
using MyDesktop.Views;

namespace MyDesktop.Services;

internal sealed partial class FenceManager
{
	[DllImport("user32", CharSet = CharSet.Unicode, SetLastError = true)]
	static extern IntPtr CreateDesktop(string name, IntPtr device, IntPtr mode, uint flags, uint access, IntPtr security);

	[DllImport("user32", SetLastError = true)]
	static extern bool SetThreadDesktop(IntPtr desktop);

	[DllImport("user32")]
	static extern bool CloseDesktop(IntPtr desktop);

	static int _checks;

	internal static void Check(bool ok, string message)
	{
		_checks++;
		if (!ok)
		{
			throw new InvalidOperationException(message);
		}
	}

	// 只渲染测试控件，便于检查中英文排版，绝不抓取系统屏幕。
	internal static void CaptureLayout(FrameworkElement element, string name)
	{
		element.UpdateLayout();
		var scale = VisualTreeHelper.GetDpi(element).DpiScaleX;
		int width = (int)Math.Ceiling(element.ActualWidth * scale);
		int height = (int)Math.Ceiling(element.ActualHeight * scale);
		var visual = new DrawingVisual();
		using (var dc = visual.RenderOpen())
		{
			var rect = new Rect(0, 0, element.ActualWidth, element.ActualHeight);
			dc.DrawRectangle(new SolidColorBrush(Color.FromRgb(60, 60, 60)), null, rect);
			var area = new Rect((Point)VisualTreeHelper.GetOffset(element), rect.Size);
			dc.DrawRectangle(new VisualBrush(element) { ViewboxUnits = BrushMappingMode.Absolute, Viewbox = area }, null, rect);
		}
		var bitmap = new RenderTargetBitmap(width, height, scale * 96, scale * 96, PixelFormats.Pbgra32);
		bitmap.Render(visual);
		var encoder = new PngBitmapEncoder();
		encoder.Frames.Add(BitmapFrame.Create(bitmap));
		using var file = File.Create(Path.Combine(AppContext.BaseDirectory, $"{name}-{L.Current}.png"));
		encoder.Save(file);
	}

	[STAThread]
	static int Main(string[] args)
	{
		string id = $"IconLayout-{Guid.NewGuid():N}";
		string report = Path.Combine(AppContext.BaseDirectory, args.Single() + ".log");
		var desktop = CreateDesktop(id, 0, 0, 0, 0x01ff, 0);
		int result = 1;
		var thread = new Thread(() =>
		{
			try
			{
				if (desktop == 0 || !SetThreadDesktop(desktop))
				{
					throw new System.ComponentModel.Win32Exception(Marshal.GetLastWin32Error());
				}
				AppPaths.UseDataDir(Directory.CreateDirectory(Path.Combine(AppContext.BaseDirectory, id)).FullName);
				L.Init(Enum.Parse<UiLanguage>(args.Single()));
				var app = new Application { ShutdownMode = ShutdownMode.OnExplicitShutdown };
				app.Resources.MergedDictionaries.Add(new ResourceDictionary { Source = new Uri("/MyDesktop;component/Themes/FenceStyles.xaml", UriKind.Relative) });
				CheckStorage();
				var settings = new AppSettings { HardwareAcceleration = false, GlassAutoCapture = false, DefaultEffect = BackgroundEffect.Translucent };
				new FenceManager(settings).CheckLayouts();
				File.WriteAllText(report, $"PASS {L.Current} {_checks} assertions");
				result = 0;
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

	static void CheckStorage()
	{
		var file = Path.Combine(AppPaths.DataDir, "export.json");
		foreach (var size in Enum.GetValues<IconSizeMode>())
		{
			File.WriteAllText(file, $$"""{"DefaultIconSize":"{{size}}","Fences":[{},{"IconSize":"Small"}]}""");
			var old = SettingsStore.ReadFrom(file);
			int dip = size.ToDip();
			Check(old.DefaultIconLayout == new IconLayout(dip, 100, 100), "旧版预设");
			Check(old.Fences[0].IconOptions == default && old.Fences[1].IconOptions == new IconLayoutOptions(32, null, null), "旧版单独设置");
			Check(old.DefaultIconLayout.ContentWidth(true, 12) == dip + 44 && old.DefaultIconLayout.ContentWidth(false, 12) == dip + 16, "默认宽度");
			Check(old.DefaultIconLayout.Padding == new Thickness(3, 5, 3, 4) && old.DefaultIconLayout.ImageMargin(false).Bottom == 4, "默认高度");
		}
		var settings = new AppSettings { DefaultIconLayout = new(27, 0, 300), Fences = [new() { IconOptions = new(null, 68, null) }, new() { IconOptions = new(51, null, 0) }] };
		SettingsStore.SaveTo(settings, file);
		var restored = SettingsStore.ReadFrom(file);
		Check(restored.DefaultIconSize == IconSizeMode.Small && restored.DefaultIconLayout == settings.DefaultIconLayout, "自定义大小及旧版本回退");
		Check(restored.Fences[0].IconOptions.Resolve(restored.DefaultIconLayout) == new IconLayout(27, 68, 300), "部分跟随全局");
		Check(restored.Fences[1].IconOptions.Resolve(restored.DefaultIconLayout) == new IconLayout(51, 0, 0), "部分覆盖");
		Check(new IconLayoutOptions(1, -1, 999).Resolve(IconLayout.Default) == new IconLayout(24, 0, 300), "越界值");
	}

	void CheckLayouts()
	{
		FenceWindow Create(bool portal)
		{
			var model = new FenceSettings { IsPortal = portal, FolderPath = portal ? AppPaths.DataDir : "", Width = 430, Height = 260 };
			var window = new FenceWindow(this, model) { Width = 430, Height = 260, ShowActivated = false };
			Settings.Fences.Add(model);
			_windows.Add(window);
			window.LoadLayoutItems();
			window.Show();
			window.UpdateLayout();
			return window;
		}
		var first = Create(false);
		var second = Create(true);
		first.CheckLayoutGrid();
		second.CheckLayoutGrid();
		first.CheckLayoutDpi();
		Settings.Groups.Add(new FenceGroup { Active = first.Model.Id, Members = [first.Model.Id, second.Model.Id] });
		RefreshAllTabs();
		Check(IsHiddenTab(second) && !IsHiddenTab(first), "同组独立分区");
		second.Hide();
		CheckDialogs(first, second);
		first.CloseForReal();
		second.CloseForReal();
		var sample = new FenceWindow(this, new FenceSettings { Title = "测试分区" }) { Width = 150, Height = 218, ShowActivated = false };
		sample.CheckIconNameExtent();
		sample.CloseForReal();
	}

	void CheckDialogs(FenceWindow first, FenceWindow second)
	{
		var page = new SettingsWindow(this, SettingsPage.Appearance);
		page.CheckIconPresets();
		Settings.DefaultIconLayout = IconLayout.Default;
		first.Model.IconOptions = default;
		second.Model.IconOptions = new(39, null, 154);
		RefreshAllViewMode();
		var viewer = ItemOps.FindDescendant<ScrollViewer>(first.ItemsList)!;
		first.UpdateLayout();
		viewer.ScrollToBottom();
		first.UpdateLayout();
		double offset = viewer.VerticalOffset;
		Check(offset > 0, "滚动预置");
		var before = Path.Combine(AppPaths.DataDir, "saved.json");
		var during = Path.Combine(AppPaths.DataDir, "preview.json");
		SettingsStore.SaveTo(Settings, before);

		void Edit(FenceWindow? zone, Action<IconLayoutDialog> action)
		{
			Exception? failure = null;
			_dispatcher.InvokeAsync(() =>
			{
				var dialog = Application.Current.Windows.OfType<IconLayoutDialog>().Single();
				try
				{
					action(dialog);
				}
				catch (Exception ex)
				{
					failure = ex;
					dialog.Close();
				}
			}, DispatcherPriority.ApplicationIdle);
			IconLayoutDialog.Edit(this, zone);
			if (failure != null)
			{
				throw failure;
			}
			first.UpdateLayout();
			second.UpdateLayout();
		}

		Edit(null, dialog =>
		{
			CaptureLayout((FrameworkElement)dialog.Content, "defaults");
			dialog.IconSizeSlider.Value = 24;
			dialog.HorizontalSpacingSlider.Value = 0;
			dialog.VerticalSpacingSlider.Value = 0;
			first.UpdateLayout();
			second.UpdateLayout();
			CaptureLayout((FrameworkElement)first.Content, "compact");
			Check((double)first.Resources["IconSize"] == 24 && (double)second.Resources["IconSize"] == 39, "实时预览按项覆盖");
			Check((double)second.Resources["CellWidth"] == 39, "映射分区跟随水平间距");
			SettingsStore.SaveTo(Settings, during);
			Check(File.ReadAllText(before) == File.ReadAllText(during), "预览不进入导出配置");
			dialog.Close();
		});
		Check((double)first.Resources["IconSize"] == 48 && (double)second.Resources["CellWidth"] == 83, "关闭还原");
		Check(Math.Abs(viewer.VerticalOffset - offset) < 0.1, $"取消后还原滚动位置 {viewer.VerticalOffset}/{offset}");
		second.Show();
		Edit(second, dialog =>
		{
			CaptureLayout((FrameworkElement)dialog.Content, "local");
			dialog.UseGlobalSize.IsChecked = true;
			dialog.UseGlobalSize.RaiseEvent(new RoutedEventArgs(CheckBox.ClickEvent));
			Check(dialog.IconSizeSlider.Value == 48 && dialog.VerticalSpacingSlider.Value == 154, "只恢复图标大小跟随全局");
			dialog.HorizontalSpacingSlider.Value = 12;
			dialog.DialogResult = false;
		});
		Check(second.Model.IconOptions == new IconLayoutOptions(39, null, 154) && (double)second.Resources["IconSize"] == 39, "取消局部调整");
		Edit(second, dialog =>
		{
			dialog.ResetLayoutButton.RaiseEvent(new RoutedEventArgs(Button.ClickEvent));
			Check(dialog.UseGlobalSize.IsChecked == true && dialog.UseGlobalVertical.IsChecked == true, "恢复跟随全局");
			dialog.VerticalSpacingSlider.Value = 67;
			dialog.AcceptLayoutButton.RaiseEvent(new RoutedEventArgs(Button.ClickEvent));
		});
		Check(second.Model.IconOptions == new IconLayoutOptions(null, null, 67), "仅覆盖一项");
		Edit(null, dialog =>
		{
			dialog.IconSizeSlider.Value = 31;
			dialog.AcceptLayoutButton.RaiseEvent(new RoutedEventArgs(Button.ClickEvent));
		});
		Check(Settings.DefaultIconLayout.Size == 31 && (double)second.Resources["IconSize"] == 31, "确认后跟随全局");
		second.Model.IconOptions = new(37, null, 67);
		second.ApplyViewMode();
		_dispatcher.InvokeAsync(() =>
		{
			var message = Application.Current.Windows.OfType<MessageDialog>().Single();
			((Button)message.ButtonPanel.Children[0]).RaiseEvent(new RoutedEventArgs(Button.ClickEvent));
		}, DispatcherPriority.ApplicationIdle);
		ApplyAppearanceToAll(second);
		Check(first.Model.IconOptions == second.Model.IconOptions && (double)first.Resources["IconSize"] == 37, "套用外观和继承");
		Check(SettingsStore.ReadFrom(SettingsBackup.List().Single().File).Fences[0].IconOptions == default, "应用前备份");
		ResetAllAppearance();
		Check(second.Model.IconOptions == default && Settings.DefaultIconLayout.Size == 31, "重置全部分区不重置全局");
		Edit(null, dialog =>
		{
			dialog.HorizontalSpacingSlider.Value = 200;
			dialog.VerticalSpacingSlider.Value = 300;
			dialog.ResetLayoutButton.RaiseEvent(new RoutedEventArgs(Button.ClickEvent));
			dialog.AcceptLayoutButton.RaiseEvent(new RoutedEventArgs(Button.ClickEvent));
		});
		Check(Settings.DefaultIconLayout == IconLayout.Default && Settings.DefaultIconSizeDip == null, "恢复全局预设和原有间距");
	}
}
