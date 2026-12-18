using System.Diagnostics;
using System.Runtime.InteropServices;
using System.Windows;
using System.Windows.Automation.Peers;
using System.Windows.Automation.Provider;
using System.Windows.Controls;
using System.Windows.Input;
using System.Windows.Interop;
using System.Windows.Media;
using System.Windows.Media.Imaging;
using MyDesktop.Core;
using MyDesktop.Models;
using MyDesktop.Native;
using MyDesktop.Services;
using MyDesktop.Views;
using static MyDesktop.Native.NativeMethods;

namespace MyDesktop.Tests;

internal static partial class PreviewTests
{
	// 读取 WPF 已提交的实际画笔和像素，不主动令控件重画，否则会掩盖首次选择的布局时序问题。
	static async Task SelectionLightTest(string report)
	{
		var settings = new AppSettings { GlassAutoCapture = false, GlassQuality = GlassQuality.Standard with { FollowTransparency = false } };
		var manager = new FenceManager(settings);
		var pixels = Enumerable.Repeat(unchecked((int)0xff32cfec), 32 * 32).ToArray();
		var image = BitmapSource.Create(32, 32, 96, 96, PixelFormats.Pbgra32, null, pixels, 128);
		image.Freeze();
		static int Painted(GlassSelectionLight light)
		{
			if (!light.IsVisible || VisualTreeHelper.GetDrawing(light) is not { } drawing)
			{
				return 0;
			}
			var visual = new DrawingVisual();
			using (var context = visual.RenderOpen())
			{
				context.DrawDrawing(drawing);
			}
			int width = (int)Math.Ceiling(light.ActualWidth);
			int height = (int)Math.Ceiling(light.ActualHeight);
			var bitmap = new RenderTargetBitmap(width, height, 96, 96, PixelFormats.Pbgra32);
			bitmap.Render(visual);
			var samples = new int[width * height];
			bitmap.CopyPixels(samples, width * 4, 0);
			return samples.Count(pixel => pixel >>> 24 > 0 && (pixel & 255) > (pixel >> 16 & 255));
		}

		foreach (var (view, names) in new[] { (FenceView.Icons, true), (FenceView.Icons, false), (FenceView.List, true) })
		{
			settings.ShowIconNames = names;
			var model = new FenceSettings { Title = "Light", X = 240, Y = 200, Width = 640, Height = 470, Effect = BackgroundEffect.LiquidGlass, View = view };
			var window = new FenceWindow(manager, model) { ShowActivated = false };
			try
			{
				new WindowInteropHelper(window).EnsureHandle();
				window.UpdateTitle();
				window.ApplyFonts();
				window.ApplyAppearance();
				window.ApplyViewMode();
				window.ApplyBounds();
				var list = (ListBox)window.FindName("ItemsList");
				for (int index = 0; index < 4; index++)
				{
					string path = Local($"light-{index}.txt");
					File.WriteAllText(path, "fixture");
					var item = FenceItem.Create(new FileInfo(path));
					item.Icon = image;
					((IList<FenceItem>)window.Items).Add(item);
				}
				window.Show();
				await Task.Delay(160);
				if (SystemParameters.HighContrast)
				{
					Check(!window.UsesGlass, "high contrast suppresses glass");
					continue;
				}
				Check(window.UsesGlass && manager.Glass.Sources.Length == 0, "isolated selection light without real capture");
				GlassSelectionLight? last = null;
				for (int pass = 1; pass <= 2; pass++)
				{
					var counts = new List<int>();
					for (int index = 0; index < 4; index++)
					{
						list.SelectedIndex = index;
						await Task.Delay(100);
						var box = (ListBoxItem)list.ItemContainerGenerator.ContainerFromIndex(index);
						var lamp = (GlassSelectionLight)box.Template.FindName("SelectionLight", box);
						Check(box.IsSelected && FenceWindow.VisibleIcon(box) is { ActualWidth: > 0 } && lamp.Strength > 0, "visible selected image");
						Check(last == null || Painted(last) == 0, "unselected light off");
						counts.Add(Painted(lamp));
						last = lamp;
					}
					File.AppendAllText(report, $"selection view={view} names={names} pass={pass} colored={string.Join(',', counts)}\n");
					Check(counts.All(count => count > 10), "first selection must paint a colored glow");
				}
				if (view == FenceView.Icons && names)
				{
					Check(last!.Effect == null, "ordinary selection uses no ice shader");
					settings.GlassMaterial = GlassStyle.Presets[10];
					window.ApplyAppearance();
					await Task.Delay(70);
					Check(last.Effect is GlassSelectionEffect, "selected ice uses the crystal shader");
					window.Hide();
					await Task.Delay(40);
					window.Show();
					await Task.Delay(70);
					Check(last.Effect is GlassSelectionEffect, "selected ice survives hiding the zone");
					list.Visibility = Visibility.Collapsed;
					await Task.Delay(40);
					list.Visibility = Visibility.Visible;
					await Task.Delay(70);
					Check(last.Effect is GlassSelectionEffect, "selected ice survives hiding the list");
					list.SelectAll();
					await Task.Delay(70);
					for (int index = 0; index < 4; index++)
					{
						var box = (ListBoxItem)list.ItemContainerGenerator.ContainerFromIndex(index);
						var light = (GlassSelectionLight)box.Template.FindName("SelectionLight", box);
						Check(light.Effect is GlassSelectionEffect && !light.IsHitTestVisible, "each selected ice light is independent of hit testing");
					}
					list.SelectedIndex = 3;
					settings.GlassMaterial = GlassStyle.Standard;
					window.ApplyAppearance();
					await Task.Delay(70);
					Check(last.Effect == null, "ordinary glass restores the regular gradient");
				}
				var selected = (FenceItem)list.SelectedItem;
				selected.IsInFlight = true;
				await Task.Delay(70);
				Check(Painted(last!) == 0, "in-flight light off");
				selected.IsInFlight = false;
				await Task.Delay(70);
				Check(Painted(last!) > 0, "light restored after landing");
				settings.PrivacyMode = true;
				manager.ApplyPrivacy();
				await Task.Delay(70);
				Check(Painted(last!) == 0, "private selection light off");
			}
			finally
			{
				settings.PrivacyMode = false;
				manager.ApplyPrivacy();
				window.CloseForReal();
			}
		}
	}

	static void SizingChecks()
	{
		var work = new RECT(-2560, -80, 0, 1320);
		foreach (double scale in new[] { 1.0, 1.25, 1.5, 2.0 })
		{
			RECT Size(PreviewKind kind, int w = 0, int h = 0) => new PreviewSizing(kind, w, h).Bounds(work, scale, 14, work);
			var pdf = Size(PreviewKind.Pdf);
			var photo = Size(PreviewKind.Image, 1000, 700);
			Check(photo.Width >= 1000 && photo.Height >= 700 && photo.Height < pdf.Height, "original pixels at each DPI");
			Check(pdf.Height > Size(PreviewKind.Folder).Height && Size(PreviewKind.Document).Height == pdf.Height, "taller reading window");
			Check(Size(PreviewKind.Spreadsheet).Width >= pdf.Width && Size(PreviewKind.Slides).Width >= pdf.Width, "wide content");
			Check(Size(PreviewKind.Audio).Height < Size(PreviewKind.Video).Height, "compact player");
			var portrait = Size(PreviewKind.Image, 540, 2048);
			var landscape = Size(PreviewKind.Image, 2048, 540);
			Check(portrait.Height > landscape.Height && portrait.Width < landscape.Width, "photo orientation");
			var corner = new RECT(-300, 900, 80, 1370);
			foreach (var kind in Enum.GetValues<PreviewKind>())
			{
				var rect = new PreviewSizing(kind, 2048, 2048).Bounds(work, scale, 16, corner);
				Check(rect.Left >= work.Left && rect.Top >= work.Top && rect.Right <= work.Right && rect.Bottom <= work.Bottom
						&& rect.Width <= work.Width * 0.90 && rect.Height <= work.Height * 0.90, "clamp to current work area");
			}
		}
	}

	static RECT WindowRect(FilePreviewWindow window) => GetWindowRect(new WindowInteropHelper(window).Handle);

	// 仅向测试桌面中的预览窗口发送尺寸消息。让 WPF 实际调整窗口，不操作系统鼠标。
	static void ManualSize(FilePreviewWindow window)
	{
		var handle = new WindowInteropHelper(window).Handle;
		void Send(int msg, nint w = 0, nint l = 0) => SendMessageTimeout(handle, msg, w, l, SMTO_ABORTIFHUNG, 500, out _);
		var ptr = Marshal.AllocHGlobal(Marshal.SizeOf<RECT>());
		try
		{
			Send(WM_ENTERSIZEMOVE);
			var target = WindowRect(window);
			target.Right = target.Left + (int)(target.Width * 0.82);
			target.Bottom = target.Top + (int)(target.Height * 0.82);
			Marshal.StructureToPtr(target, ptr, false);
			Send(WM_SIZING, 8, ptr);
			SetWindowPos(handle, 0, 0, 0, target.Width, target.Height, SWP_NOMOVE | SWP_NOACTIVATE | SWP_NOZORDER);
			Send(WM_EXITSIZEMOVE);
		}
		finally
		{
			Marshal.FreeHGlobal(ptr);
		}
	}

	static async Task CheckPreviewOrder(FenceManager manager, FenceWindow fence, FilePreviewWindow preview, string report)
	{
		var handle = new WindowInteropHelper(preview).Handle;
		static bool Top(nint hwnd) => (GetWindowLongPtr(hwnd, GWL_EXSTYLE).ToInt64() & WS_EX_TOPMOST) != 0;
		var original = fence.Model.Effect;
		var failures = new List<string>();
		void Inspect(string step, bool raised)
		{
			var layers = new[] { handle, preview.Backdrop?.Handle ?? 0, preview.Underlay?.Handle ?? 0 }.Where(h => h != 0).ToArray();
			var zone = new[] { fence.Handle, fence.BackdropHandle }.Where(h => h != 0).ToArray();
			var order = DesktopHost.TopToBottom([.. layers, .. zone]);
			if (!preview.IsActive || !layers.All(Top) || DesktopHost.PreviewFloor != layers[^1] || !order.Take(layers.Length).SequenceEqual(layers)
					|| raised && (!zone.All(Top) || DesktopHost.InsertAfterAbove(zone, []) != layers[^1]))
			{
				failures.Add($"{step} top={string.Join(",", layers.Concat(zone).Select(Top))} order={string.Join(",", order.Select(h => Array.IndexOf(layers, h)))}");
			}
		}
		try
		{
			Check(manager.Preview.IsPreviewWindow(fence, handle, 0), "preview belongs to the source zone");
			Check(manager.Preview.IsPreviewWindow(fence, 0, handle), "popup owned by the preview");
			Check(!manager.Preview.IsPreviewWindow(preview, handle, 0), "a different source does not own this preview");
			Check(!manager.Preview.IsPreviewWindow(fence, fence.Handle, 0), "the source handle is not the preview");
#if PARTITA_CLICK_RAISE
			Check(manager.IsClickRaised(fence), "preview opened from a click-raised zone");
			Inspect("initial click", true);
			// 旧版点击置顶只有手动释放入口。组合了外部按下检测时，只传入隔离窗口的句柄，不发送真实鼠标事件。
			var press = typeof(FenceManager).GetMethod("OnClickRaisePress", System.Reflection.BindingFlags.Instance | System.Reflection.BindingFlags.NonPublic);
			if (press != null)
			{
				var onPress = press.CreateDelegate<Action<IntPtr, POINT>>(manager);
				onPress(handle, default);
				Check(manager.IsClickRaised(fence), "linked preview keeps its source raised");
				var other = new Window();
				try
				{
					onPress(new WindowInteropHelper(other).EnsureHandle(), default);
					Check(!manager.IsClickRaised(fence), "another window in the same process releases the zone immediately");
				}
				finally
				{
					other.Close();
				}
			}
			else
			{
				manager.ReleaseClickRaise(fence);
			}
#else
			Inspect("initial hover", true);
			DesktopHost.LowerExpanded(fence.Handle);
#endif
			foreach (var effect in new[] { BackgroundEffect.Translucent, BackgroundEffect.Acrylic, BackgroundEffect.Blur, BackgroundEffect.LiquidGlass })
			{
				fence.Model.Effect = effect;
				fence.ApplyAppearance();
				manager.Preview.RefreshAppearance();
				await Task.Delay(60);
				Inspect($"{effect} shown", false);
				// 还原取景时的背板配对，仅调用层级接口，不请求显示器权限。
				bool paired = fence.UsesGlass && fence.BackdropHandle != 0;
				if (paired)
				{
					DesktopHost.SetGlassFront(fence.BackdropHandle, fence.Handle, hiding: false);
				}
#if PARTITA_CLICK_RAISE
				manager.RaiseOnClick(fence);
				Inspect($"{effect} click", true);
				manager.ReleaseClickRaise(fence);
#else
				DesktopHost.RaiseExpanded(fence.Handle, fence.BackdropHandle);
				Inspect($"{effect} paired", true);
				DesktopHost.LowerExpanded(fence.Handle);
#endif
				if (paired)
				{
					DesktopHost.SetGlassFront(fence.BackdropHandle, 0, hiding: true);
				}
				DesktopHost.RaiseExpanded(fence.Handle, fence.BackdropHandle);
				Inspect($"{effect} expanded", true);
				for (int i = 0; i < 8; i++)
				{
					preview.Left += i < 4 ? 6 : -6;
					await Task.Delay(16);
					Inspect($"{effect} move {i}", true);
				}
				if (effect == BackgroundEffect.LiquidGlass)
				{
					await CheckPreviewPopup(manager, fence, preview, report);
					Inspect($"{effect} popup", true);
				}
				DesktopHost.Lift([fence.Handle]);
				Inspect($"{effect} lifted", true);
				DesktopHost.Unlift([fence.Handle]);
				Inspect($"{effect} restored", true);
				DesktopHost.LowerExpanded(fence.Handle);
				Inspect($"{effect} lowered", false);
			}
		}
		finally
		{
#if PARTITA_CLICK_RAISE
			manager.ReleaseClickRaise(fence);
#endif
			DesktopHost.Unlift([fence.Handle]);
			DesktopHost.LowerExpanded(fence.Handle);
			fence.Model.Effect = original;
			fence.ApplyAppearance();
			manager.Preview.RefreshAppearance();
		}
		File.AppendAllText(report, $"preview order failures={failures.Count}\n{string.Join("\n", failures)}\n");
		Check(failures.Count == 0, "preview keeps all layers above raised zones");
	}

	// 在独立桌面打开真实提示窗，仅枚举窗口和几何范围，不启动实时捕获。
	static async Task CheckPreviewPopup(FenceManager manager, FenceWindow fence, FilePreviewWindow preview, string report)
	{
		var bounds = GetWindowRect(fence.Handle);
		var monitor = MonitorFromRect(ref bounds, MONITOR_DEFAULTTONEAREST);
		var display = GlassLive.Choices().Single(s => s.Handle == monitor);
		var scene = FilePreviewWindow.PreviewFrame(bounds, 1, 4, manager.Settings.GlassMaterial, manager.Settings.GlassQuality, null,
				default, false, default, fence.Handle, fence.BackdropHandle, 0);
		var geometry = new GlassOcclusion();
		geometry.Scan(display, [scene]);
		Check(geometry.Finish(true, 1, 1).Active == 1, "visible zone under preview");
		var previous = scene with { LiveAreas = geometry.Regions(fence.Handle) };
		var before = geometry.Own.ToArray();
		var launch = (Button)preview.FindName("Launch");
		var tip = new ToolTip { PlacementTarget = launch, Content = launch.ToolTip, Placement = System.Windows.Controls.Primitives.PlacementMode.Bottom };
		nint popup = 0;
		try
		{
			tip.IsOpen = true;
			await Task.Delay(100);
			popup = ((HwndSource)PresentationSource.FromVisual(tip)).Handle;
			geometry.Scan(display, [scene]);
			Check(popup != 0 && !before.Contains(popup) && geometry.Own.Contains(popup), "tooltip changes exclusion list");
			Check(geometry.Finish(true, 2, 0).Waiting == 1 && geometry.CanKeepPresentation(display, previous, scene, 1, 20), "keep visible zone on popup");
			File.AppendAllText(report, $"preview popup exclusions={before.Length},{geometry.Own.Count}");
		}
		finally
		{
			tip.IsOpen = false;
		}
		await Task.Delay(250);
		geometry.Scan(display, [scene]);
		File.AppendAllText(report, $",{geometry.Own.Count}\n");
		Check(!geometry.Own.Contains(popup) && geometry.Finish(true, 3, 0).Waiting == 1
				&& geometry.CanKeepPresentation(display, previous, scene, 1, 48), "keep visible zone when popup closes");
	}

	// 通过窗口命中测试找到文字或图片，走 WPF 的鼠标路由，不向系统桌面发送输入。
	static void MouseClick(FrameworkElement control)
	{
		var window = Window.GetWindow(control);
		var point = control.TranslatePoint(new Point(control.ActualWidth / 2, control.ActualHeight / 2), window);
		var target = window.InputHitTest(point) as UIElement;
		Check(target != null && (target == control || control.IsAncestorOf(target)), "hit test " + control.GetType().Name);
		foreach (var action in new[] { Mouse.MouseDownEvent, Mouse.MouseUpEvent })
		{
			target!.RaiseEvent(new MouseButtonEventArgs(Mouse.PrimaryDevice, Environment.TickCount, MouseButton.Left) { RoutedEvent = action });
		}
	}

	static void ClickCell(DataGrid table)
	{
		var item = table.Items[0];
		var column = table.Columns[0];
		table.ScrollIntoView(item, column);
		table.UpdateLayout();
		MouseClick(column.GetCellContent(item));
		Check(table.SelectedCells.Contains(new DataGridCellInfo(item, column)), "select cell with mouse");
	}

	static void ClickRow(ListBox list, int index)
	{
		list.ScrollIntoView(list.Items[index]);
		list.UpdateLayout();
		var row = (ListBoxItem)list.ItemContainerGenerator.ContainerFromIndex(index);
		MouseClick(row);
		Check(list.SelectedIndex == index, $"select {list.Name} with mouse {index} actual={list.SelectedIndex}, focusable={row.Focusable}");
	}

	// 加载中关闭、换项及静音播放后关闭。使用独立副本，避免下一次成功掩盖前一次仍未释放的句柄。
	static async Task MediaReleaseChecks(string report)
	{
		await PendingCommandChecks(report);
		var owner = new Window { Width = 400, Height = 300, ShowInTaskbar = false };
		owner.Show();
		var settings = new AppSettings { PreviewTool = PreviewProvider.BuiltIn, GlassAutoCapture = false };
		var controller = new PreviewController();
		var text = FenceItem.Create(new FileInfo(Local("empty.txt")));
		var audio = Environment.GetEnvironmentVariable("PARTITA_PREVIEW_SAMPLES") is string folder
				? Directory.EnumerateFiles(folder, "*.mp3").Single() : Local("silent.wav");
		var files = new List<string>();
		int waiting = 0;
		try
		{
			for (int i = 0; i < 8; i++)
			{
				string original = i % 2 == 0 ? audio : Local("clip.mp4");
				string path = Local($"media-{i}" + Path.GetExtension(original));
				File.Copy(original, path);
				files.Add(path);
				var item = FenceItem.Create(new FileInfo(path));
				owner.Activate();
				Check(controller.Start(settings, PreviewSource.Create(owner, [item, text], [item], item, _ => true, _ => { })), "media release start");
				var window = Application.Current.Windows.OfType<FilePreviewWindow>().Single();
				var launch = (Button)window.FindName("Launch");
				var play = (Button)window.FindName("Play");
				var player = (Grid)window.FindName("PlayerHost");
				var clock = Stopwatch.StartNew();
				while (!launch.IsEnabled && clock.ElapsedMilliseconds < 5000)
				{
					await Task.Delay(5);
				}
				var media = player.Children.OfType<MediaElement>().Single();
				if (i >= 4)
				{
					media.IsMuted = true;
					while (!play.IsEnabled && clock.ElapsedMilliseconds < 6000)
					{
						await Task.Delay(20);
					}
					Check(play.IsEnabled, "muted playback ready");
					play.RaiseEvent(new RoutedEventArgs(Button.ClickEvent));
					await Task.Delay(180);
				}
				else if (!play.IsEnabled)
				{
					waiting++;
				}
				if (i % 4 < 2)
				{
					controller.Close();
				}
				else
				{
					((Button)window.FindName("Next")).RaiseEvent(new RoutedEventArgs(Button.ClickEvent));
				}
				Check(player.Children.Count == 0 && media.IsMuted, "stop silences and detaches player synchronously");
				if (i < 2)
				{
					var ready = await PreviewMediaClose.RunAsync(owner, [item], () => true).WaitAsync(TimeSpan.FromSeconds(4));
					Check(ready && media.Source == null, "原播放器释放后才允许同一文件执行 Shell 命令");
				}
				await Task.Delay(120);
				controller.Close();
			}
			// 文件探测不能占用负责分发 MediaOpened 的界面线程。
			await Task.Delay(400);
			await Task.Run(async () =>
			{
				var elapsed = Stopwatch.StartNew();
				foreach (var path in files)
				{
					while (true)
					{
						try
						{
							using var probe = File.Open(path, FileMode.Open, FileAccess.ReadWrite, FileShare.None);
							break;
						}
						catch (IOException) when (elapsed.ElapsedMilliseconds < 3000)
						{
							await Task.Delay(50);
						}
					}
				}
			});
			// 未挂到视觉树且卸载时关闭，不会有就绪或失败事件。模拟多个后端都不回调。
			var silent = Enumerable.Range(0, 8).Select(_ => new MediaElement
			{
				LoadedBehavior = MediaState.Manual, UnloadedBehavior = MediaState.Close, IsMuted = true, Source = new Uri(Local("silent.wav")),
			}).ToArray();
			var timer = Stopwatch.StartNew();
			await Task.WhenAll(silent.Select(FilePreviewWindow.CloseOpeningMediaAsync)).WaitAsync(TimeSpan.FromSeconds(5));
			Check(silent.All(m => m.Source == null) && timer.ElapsedMilliseconds >= 1900, "bounded cleanup without media events");
			Check(!Application.Current.Windows.OfType<FilePreviewWindow>().Any(), "no delayed reopening");
			File.AppendAllText(report, $"media release files={files.Count} pending={waiting} exclusive=OK silent={silent.Length} timeout={timer.ElapsedMilliseconds}ms\n");
		}
		finally
		{
			controller.Close();
			owner.Close();
		}
	}

	static async Task VisualTest(string report)
	{
		File.WriteAllText(Local("guide.md"), "# Coastal journal\n\n## Sunrise\n> 06:00\n" + string.Concat(Enumerable.Repeat("Morning walk\n\n", 20))
				+ "## Noon\n\n- [x] Checked\n\n| X | Y |\n| --- | --- |\n| A | B |\n\n~~~js\nlet n = 2;\n~~~\n" + string.Concat(Enumerable.Repeat("Sunset\n\n", 30)));
		// 文末跳转需要有足够的滚动距离，即使在大屏阅读尺寸下也应保留超过一屏的内容。
		File.WriteAllText(Local("tail.md"), "Welcome\n====\n" + string.Concat(Enumerable.Repeat("Hello\n\n", 70)) + "End\n---\nEnd content\n");
		File.WriteAllText(Local("readings.csv"), "Place,Value,Note\nBay,26,\"wind, low\"\nPier,18,\"two\nlines\"\n");
		await MediaReleaseChecks(report);
		var owner = new Window { ShowInTaskbar = false, Width = 540, Height = 320 };
		owner.Show();
		var settings = new AppSettings
		{
			PreviewTool = PreviewProvider.BuiltIn, DefaultColor = "#1A3548", DefaultBackground = BackgroundEffect.Acrylic,
			DefaultOpacity = 0.55, DefaultBorder = true, StaffInTitleBar = true, CornerRadius = 14,
		};
		var controller = new PreviewController();
		FilePreviewWindow window = null!;
		T Get<T>(string name) => (T)window.FindName(name);
		void Click(string name) => Get<Button>(name).RaiseEvent(new RoutedEventArgs(Button.ClickEvent));
		async Task Until(Func<bool> ready, string tag)
		{
			var watch = Stopwatch.StartNew();
			while (!ready() && watch.ElapsedMilliseconds < 6000)
			{
				await Task.Delay(35);
			}
			if (!ready())
			{
				File.AppendAllText(report, $"{tag} {Get<TextBlock>("Message").Text} {Get<TextBlock>("Status").Text}\n");
			}
			Check(ready(), tag);
			await Task.Delay(80);
		}

		async Task Open(string path)
		{
			controller.Close();
			owner.Activate();
			var item = FenceItem.Create(new FileInfo(path));
			var source = PreviewSource.Create(owner, [item], [item], item, _ => true, _ => { });
			Check(controller.Start(settings, source), "format preview");
			window = Application.Current.Windows.OfType<FilePreviewWindow>().Single();
			await Until(() => window.IsLoaded && Get<Button>("Launch").IsEnabled, "loaded");
		}

		void Snapshot(string name)
		{
			window.UpdateLayout();
			var bitmap = new RenderTargetBitmap((int)window.ActualWidth, (int)window.ActualHeight, 96, 96, PixelFormats.Pbgra32);
			bitmap.Render(window);
			var encoder = new PngBitmapEncoder();
			encoder.Frames.Add(BitmapFrame.Create(bitmap));
			using var file = File.Create(Local(name + ".png"));
			encoder.Save(file);
		}

		void CheckNoticeText(string tag, bool longName = false)
		{
			window.UpdateLayout();
			var viewport = Get<Grid>("Viewport");
			var title = Get<TextBlock>("Message");
			var details = Get<TextBlock>("Details");
			Check(title.IsVisible && title.Text.Length != 0 && details.IsVisible && details.Text.Length != 0, tag + " notice text");
			foreach (var line in new[] { details, title })
			{
				// TextBlock 自身的高度可能正常，父容器的布局裁剪仍会切掉最后一行。
				var bounds = new Rect(line.RenderSize);
				var visible = bounds;
				for (Visual? layer = line; layer != null; layer = VisualTreeHelper.GetParent(layer) as Visual)
				{
					if (VisualTreeHelper.GetClip(layer) is { } clip)
					{
						var limit = layer == line ? clip.Bounds : layer.TransformToDescendant(line).TransformBounds(clip.Bounds);
						visible.Intersect(limit);
					}
					if (layer == viewport)
					{
						visible.Intersect(viewport.TransformToDescendant(line).TransformBounds(new Rect(viewport.RenderSize)));
						break;
					}
				}
				var natural = new TextBlock
				{
					Text = line.Text, FontFamily = line.FontFamily, FontWeight = line.FontWeight, FontSize = line.FontSize,
					FontStyle = line.FontStyle, FontStretch = line.FontStretch,
				};
				TextOptions.SetTextFormattingMode(natural, TextOptions.GetTextFormattingMode(line));
				VisualTreeHelper.SetRootDpi(natural, VisualTreeHelper.GetDpi(line));
				natural.Measure(new Size(double.PositiveInfinity, double.PositiveInfinity));
				File.AppendAllText(report, $"{tag} {line.Name} viewport={viewport.ActualHeight:F1} height={bounds.Height:F1} "
						+ $"visible={visible.Height:F1} line={natural.DesiredSize.Height:F1} dpi={VisualTreeHelper.GetDpi(line).DpiScaleY:F2}\n");
				Check(!visible.IsEmpty && visible.Height + 0.5 >= bounds.Height && visible.Height + 1 >= natural.DesiredSize.Height,
						tag + " clipped " + line.Name);
				if (line == details || !longName)
				{
					natural.TextWrapping = TextWrapping.Wrap;
					natural.Measure(new Size(bounds.Width, double.PositiveInfinity));
					Check(visible.Height + 1 >= natural.DesiredSize.Height && visible.Width + 1 >= natural.DesiredSize.Width, tag + " incomplete " + line.Name);
				}
			}
			Check(title.TranslatePoint(new Point(0, title.ActualHeight), viewport).Y <= details.TranslatePoint(new Point(), viewport).Y,
					tag + " notice text overlap");
		}

		async Task Thumbnails(int count)
		{
			var list = Get<ListBox>("Sections");
			await Until(() => list.Items.Count == count && Enumerable.Range(0, count).All(i =>
					list.ItemContainerGenerator.ContainerFromIndex(i) is ListBoxItem box && ItemOps.FindDescendant<Image>(box)?.Source != null), "thumbnail pixels");
		}

		foreach (var (width, height) in new[] { (1280, 800), (3200, 720), (800, 2800) })
		{
			var path = Local($"image-{width}.png");
			using (var file = File.Create(path))
			{
				var encoder = new PngBitmapEncoder();
				var bitmap = BitmapSource.Create(width, height, 144, 144, PixelFormats.Bgr24, null, new byte[width * height * 3], width * 3);
				encoder.Frames.Add(BitmapFrame.Create(bitmap));
				encoder.Save(file);
			}
			await Open(path);
			window.UpdateLayout();
			var image = Get<Image>("Picture");
			var rect = WindowRect(window);
			var (work, dpi) = GetMonitorWorkArea(MonitorFromRect(ref rect, MONITOR_DEFAULTTONEAREST));
			double w = image.ActualWidth * dpi;
			double h = image.ActualHeight * dpi;
			var zoom = Get<TextBlock>("Scale").Text;
			File.AppendAllText(report, $"image {width}x{height} size={rect.Width}x{rect.Height} pixels={w:F1}x{h:F1} zoom={zoom}\n");
			Check(rect.Left >= work.Left && rect.Top >= work.Top && rect.Right <= work.Right && rect.Bottom <= work.Bottom, "photo within work area");
			Check(w > 0 && h > 0 && w <= width + 1 && h <= height + 1 && Math.Abs(w / width - h / height) < 0.003, "proportional photo");
			Check(Get<ScrollViewer>("CanvasArea").ScrollableWidth < 1 && Get<ScrollViewer>("CanvasArea").ScrollableHeight < 1, "fit without scrolling");
			if (width == 1280 && work.Width * 0.9 >= width + 50 * dpi && work.Height * 0.9 >= height + 170 * dpi)
			{
				Check(Math.Abs(w - width) < 1.1 && Math.Abs(h - height) < 1.1 && zoom.Contains("100"), "actual size ignores file DPI");
			}
			if (Math.Max(width, height) > PreviewProtocol.MaxEdge)
			{
				Check(!zoom.Contains("100") && Math.Max(w, h) <= PreviewProtocol.MaxEdge + 1, "downsampled image percentage and budget");
			}
		}

		if (Environment.GetEnvironmentVariable("PARTITA_PREVIEW_SAMPLES") is string audioSamples)
		{
			await Open(Directory.EnumerateFiles(audioSamples, "*.mp3").Single());
			var play = Get<Button>("Play");
			var seek = Get<Slider>("Seek");
			var player = Get<Grid>("PlayerHost").Children.OfType<MediaElement>().Single();
			player.IsMuted = true;
			await Until(() => player.NaturalDuration.HasTimeSpan, "MP3 duration");
			await Until(() => play.IsEnabled && seek.IsEnabled, "MP3 ready");
			File.AppendAllText(report, $"MP3 ready={play.IsEnabled}, seek={seek.IsEnabled}, duration={player.NaturalDuration}, audio={player.HasAudio}\n");
			var volume = Get<Slider>("Volume");
			volume.Value = 68;
			Check(Math.Abs(player.Volume - .68) < .01, "mp3 volume");
			Click("Mute");
			Check(player.Volume == 0, "mp3 mute");
			Click("Mute");
			Check(Math.Abs(player.Volume - .68) < .01 && player.IsMuted, "mp3 restore, keep test inaudible");
			Snapshot("sample-mp3");
			CheckNoticeText("sample-mp3");
			Check(play.IsEnabled && seek.IsEnabled && Get<TextBlock>("Message").Text.Length != 0, "MP3 controls and title");
			var playback = (IInvokeProvider)new ButtonAutomationPeer(play).GetPattern(PatternInterface.Invoke)!;
			playback.Invoke();
			await Until(() => seek.Value > 0.1, "MP3 playing");
			playback.Invoke();
			await Until(() => Equals(play.ToolTip, L.FilePreviewPlay), "MP3 paused");
			File.AppendAllText(report, $"MP3 playback {seek.Value}\n");
			seek.Value = 4;
			await Until(() => Math.Abs(player.Position.TotalSeconds - 4) < 0.5, "MP3 seek");
			await Task.Delay(450);
			Check(Math.Abs(player.Position.TotalSeconds - 4) < 0.2, "MP3 stays paused");
			playback.Invoke();
			await Until(() => seek.Value > 4.3, "MP3 resume");
			File.AppendAllText(report, $"MP3 resumed {seek.Value}\n");
			Snapshot("sample-mp3-playing");
			window.Width = 390;
			await Task.Delay(120);
			Check(Get<Slider>("Seek").ActualWidth > 45 && volume.ActualWidth >= 50, "narrow playback toolbar");
			Snapshot("narrow-audio");
			CheckNoticeText("narrow-audio");
			string longAudio = Local("海边录音 🎵 · Recording 0123456789 — Coastal evening, 2026 — 海边的晚风和来往的船只 — Acoustic field recording.mp3");
			File.Copy(Directory.EnumerateFiles(audioSamples, "*.mp3").Single(), longAudio);
			await Open(longAudio);
			var message = Get<TextBlock>("Message");
			string fullTitle = message.Text;
			Check(fullTitle.StartsWith("海边录音") && fullTitle.Contains("Acoustic"), "actual long audio name");
			window.Width = 380;
			window.Height = 282;
			await Task.Delay(120);
			Snapshot("minimum-audio");
			CheckNoticeText("minimum-audio", true);
			Check(message.TextTrimming == TextTrimming.CharacterEllipsis && Equals(message.ToolTip, fullTitle), "long audio name still available");
			var originalFont = settings.DesktopFontSize;
			settings.DesktopFontSize = 20;
			controller.RefreshAppearance();
			await Task.Delay(120);
			Snapshot("large-font-audio");
			CheckNoticeText("large-font-audio", true);
			window.Width = 390;
			window.Height = 340;
			await Task.Delay(120);
			Snapshot("long-audio");
			CheckNoticeText("long-audio", true);
			settings.DesktopFontSize = originalFont;
			controller.RefreshAppearance();
			window.Height = 600;
			await Task.Delay(120);
			Snapshot("tall-audio");
			CheckNoticeText("tall-audio");
			Check(message.TextWrapping == TextWrapping.Wrap && message.ActualHeight > 2 * message.FontSize, "tall audio shows wrapped name");
		}
		var normalFont = settings.DesktopFontSize;
		settings.DesktopFontSize = 20;
		await Open(Local("bad.png"));
		window.Width = 380;
		window.Height = 282;
		await Task.Delay(120);
		Snapshot("bad-small");
		Check(Get<TextBlock>("Message").Text == L.FilePreviewMessage(PreviewStatus.Invalid), "damaged file notice");
		CheckNoticeText("bad-small");
		window.Width = 660;
		window.Height = 360;
		await Task.Delay(120);
		Snapshot("bad-normal");
		CheckNoticeText("bad-normal");
		settings.DesktopFontSize = normalFont;
		await Open(Local("guide.md"));
		var sections = Get<ListBox>("Sections");
		Check(sections.Items.Count == 3 && sections.IsVisible, "Markdown outline");
		Click("ToggleSide");
		Check(!sections.IsVisible, "hide contents");
		Click("ToggleSide");
		Check(sections.IsVisible, "show contents");
		ClickRow(sections, 2);
		await Until(() => Get<ScrollViewer>("Reader").VerticalOffset > 200, "heading jump");
		Snapshot("outline");
		Click("SourceMode");
		Check(TextOf(Get<RichTextBox>("Body")).StartsWith("# Coastal journal") && !sections.IsVisible, "Markdown source");
		Click("Formatted");
		Check(sections.IsVisible && Get<RichTextBox>("Body").Document.Blocks.OfType<System.Windows.Documents.Paragraph>().Any(block => block.FontWeight == FontWeights.SemiBold),
				"Markdown reading");
		await Open(Local("tail.md"));
		sections = Get<ListBox>("Sections");
		Check(sections.Items.Count == 2, "setext headings");
		Check(Get<ScrollViewer>("Reader").ScrollableHeight > 200, "long document has a scrollable tail");
		ClickRow(sections, 1);
		await Until(() => Get<ScrollViewer>("Reader").VerticalOffset > 200, "jump to end");
		Check(sections.SelectedIndex == 1, "keep last heading selected");
		void CheckBackdrop(NativeBackdrop layer)
		{
			var hwnd = new WindowInteropHelper(window).Handle;
			Check(IsWindowVisible(layer.Handle) && GetWindow(hwnd, GW_HWNDNEXT) == layer.Handle, "preview backdrop z-order");
			Check(!DesktopHost.Backdrops.Contains(layer.Handle) && GetWindow(layer.Handle, GW_OWNER) == 0, "independent preview layer");
			Check(GetWindowRect(hwnd).Equals(GetWindowRect(layer.Handle)), "preview backdrop bounds");
			Check(window.IsActive && window.AllowsTransparency && window.Resources["Surface"] is SolidColorBrush wash && wash.Color.A < 255, "transparent surface");
		}
		var acrylic = window.Backdrop;
		if (acrylic != null)
		{
			Check(acrylic is AcrylicBackdrop, "native acrylic");
			CheckBackdrop(acrylic);
		}
		File.AppendAllText(report, $"background {acrylic?.GetType().Name}\n");
		Check(window.FindName("CaptureButton") == null && window.FindName("ConsentPanel") == null, "no second capture control");
		settings.DefaultOpacity = 0.1;
		settings.DefaultEffect = BackgroundEffect.Translucent;
		controller.RefreshAppearance();
		Check(window.Backdrop == null && window.Underlay == null, "translucent requires no other window");
		var tint = Color.FromRgb(26, 53, 72);
		bool SameTint() => window.Resources["Surface"] is SolidColorBrush brush && brush.Color == Color.FromArgb(26, tint.R, tint.G, tint.B);
		Check(SystemParameters.HighContrast || SameTint(), "translucent preserves 10 percent and exact tint");
		Check(SystemParameters.HighContrast || Get<Border>("Frame").BorderBrush is SolidColorBrush edge && edge.Color == Appearance.Rim(false), "zone border color");
		var area = new RECT(-120, 10, 80, 170);
		var screen = new GlassSource(9, true, -1920, 0, 1920, 1080, 0, false);
		var granted = screen with { Borderless = true, Hdr = true };
		Check(!FilePreviewWindow.CanUseDisplay(null, area) && !FilePreviewWindow.CanUseDisplay(screen, area), "no preview without borderless access");
		Check(FilePreviewWindow.CanUseDisplay(granted, area) && !FilePreviewWindow.CanUseDisplay(granted with { Monitor = false }, area)
				&& !FilePreviewWindow.CanUseDisplay(granted, new RECT(0, 0, 500, 600)), "approved monitor only");
		var strict = granted with { RequireBorderless = true };
		Check(strict.ForLookup() == screen && strict.Hdr && strict.Handle == screen.Handle, "display validation ignores session-only flags");
		Check(!strict.AllowsSession(false) && strict.AllowsSession(true), "preview requires verified borderless result");
		Check(!(strict with { Borderless = false }).AllowsSession(true) && screen.AllowsSession(false), "no approval blocks preview but not zone capture");
		// 不提交任何窗口，验证共享来源的授权和撤销不启动采集。
		var shared = new GlassRenderer();
		shared.Select(screen, shared.BeginConsent(), allowPreview: true);
		Check(shared.Source == null && shared.Status == GlassFeedStatus.Unavailable, "standby rejects bordered preview");
		shared.Select(granted with { Monitor = false }, shared.BeginConsent(), allowPreview: true);
		Check(shared.Source == null, "wallpaper cannot substitute a display");
		shared.Select(granted, shared.BeginConsent(), allowPreview: true);
		Check(shared.Source == granted && shared.Status == GlassFeedStatus.PreviewReady && shared.Presents == 0, "standby without any glass zone");
		var right = granted with { Handle = 10, Left = 0, Hdr = false };
		shared.SelectDisplays([granted, right, screen with { Handle = 11 }], shared.BeginConsent(), allowPreview: true);
		Check(shared.Sources.SequenceEqual([granted, right]) && shared.Presents == 0 && shared.Displays.Length == 0,
				"multi-display standby filters bordered displays without taking any frames");
		Check(FilePreviewWindow.CanUseDisplay(right, area) && FilePreviewWindow.CanUseDisplay(granted, area),
				"cross-display preview keeps both approved sides");
		var pending = shared.BeginConsent();
		shared.Stop();
		shared.Select(granted, pending, allowPreview: true);
		Check(shared.Source == null && !shared.Pending && shared.Status == GlassFeedStatus.Stopped, "stop revokes pending and current display");
		foreach (int radius in new[] { 1, 6, 12 })
		{
			var frosted = FilePreviewWindow.PreviewFrame(area, 1.5f, 16, settings.GlassMaterial, settings.GlassQuality, radius, default, false, default, 10, 11, 12);
			Check(frosted.FrostScale == (float)WallpaperBlur.ScaleFor(radius) && frosted.Ratio == frosted.FrostScale, "same frost radius");
			Check(frosted.Fence == 10 && frosted.Backdrop == 11 && frosted.PreviewBase == 12 && frosted.Screens.Length == 0, "three layers without wallpaper");
		}
		settings.DefaultEffect = BackgroundEffect.Blur;
		controller.RefreshAppearance();
		if (acrylic != null)
		{
			Check(SameTint() && window.Backdrop is GlassBackdrop && window.Underlay != null && !window.UsesGlass, "frost shader and fallback");
			Check(window.IsActive && window.FindName("ConsentPanel") == null, "frost never asks for a second confirmation");
			CheckBackdrop(window.Backdrop!);
		}
		settings.DefaultEffect = BackgroundEffect.LiquidGlass;
		settings.GlassMaterial = settings.GlassMaterial with { Radius = 4, Tint = 45, LightHue = 80 };
		controller.RefreshAppearance();
		Check(Get<Border>("Frame").CornerRadius.TopLeft == 4, "glass material radius");
		var refract = FilePreviewWindow.PreviewFrame(area, 1.5f, 4, settings.GlassMaterial, settings.GlassQuality, null, new Point(20, 30), true, default, 10, 11, 12);
		Check(refract.Strength == settings.GlassMaterial.Refraction * 0.01f && refract.Dispersion == settings.GlassMaterial.Dispersion * 0.01f
				&& refract.Softness == settings.GlassMaterial.Softness && refract.Style == settings.GlassMaterial && refract.Quality == settings.GlassQuality, "glass parity");
		Check(refract.Radius == 6 && refract.PointerX == 30 && refract.PointerY == 45 && refract.Left == -120 && refract.Width == 200, "physical glass coords");
		if (acrylic != null)
		{
			Check(SameTint() && window.UsesGlass, "glass keeps exact tint");
			Check(Get<Border>("TitleShade").Background is SolidColorBrush title && title.Color == Appearance.TitleShade(false, 0.1, true), "zone title alpha");
			Check(Get<Border>("Sidebar").Background is SolidColorBrush side && side.Color.A < 255, "translucent sidebar");
			var handle = new WindowInteropHelper(window).Handle;
			var bounds = GetWindowRect(handle);
			var monitor = MonitorFromRect(ref bounds, MONITOR_DEFAULTTONULL);
			var displays = GlassLive.Choices();
			Check(displays.Count > 0 && displays.All(s => s.Monitor && s.Handle != 0 && s.Width > 0 && s.Height > 0), "display-only capture options");
			var display = displays.Single(s => s.Handle == monitor);
			var scene = FilePreviewWindow.PreviewFrame(bounds, 1, 4, settings.GlassMaterial, settings.GlassQuality, null, default, false, default,
					handle, window.Backdrop!.Handle, window.Underlay!.Handle);
			// 只在隔离桌面检查真实 HWND 层级，不创建任何显示器捕获项。
			var geometry = new GlassOcclusion();
			geometry.Scan(display, [scene]);
			Check(geometry.CanCapture(false) && geometry.Own.Count == 3 && geometry.Own.Contains(handle)
					&& !geometry.Own.Contains(new WindowInteropHelper(owner).Handle), "exclude only the preview layers");
			Check(geometry.Copies(false) is [var copy] && copy.Equals(bounds), "visible area matches preview");
			Check(!IsWindow(acrylic.Handle), "release previous acrylic");
			await Until(() => window.GlassPresents > 0, "liquid glass presentation");
			Check(window.Backdrop is GlassBackdrop, "liquid glass native layer");
			Check(window.Underlay is AcrylicBackdrop live && GetWindow(window.Backdrop!.Handle, GW_HWNDNEXT) == live.Handle, "live underlay behind glass");
			Check(GetWindowRect(window.Underlay!.Handle).Equals(GetWindowRect(window.Backdrop!.Handle)), "aligned underlay");
			CheckBackdrop(window.Backdrop!);
			var count = window.GlassPresents;
			window.Left += 15;
			window.Width -= 45;
			await Until(() => window.GlassPresents > count, "liquid glass resize");
			CheckBackdrop(window.Backdrop!);
		}
		if (window.Backdrop is GlassBackdrop failed)
		{
			// 注入与设备丢失相同的失败通知，不重置真实驱动或改变系统显示设置。
			failed.RenderFailed();
			await Until(() => failed.Closed && window.Backdrop is AcrylicBackdrop, "preview fallback after render failure");
			Check(window.Underlay == null, "fallback released the old glass layers");
			settings.DefaultEffect = BackgroundEffect.Acrylic;
			controller.RefreshAppearance();
			settings.DefaultEffect = BackgroundEffect.LiquidGlass;
			controller.RefreshAppearance();
			File.AppendAllText(report, $"glass after explicit reselect {window.Backdrop?.GetType().Name}\n");
			Check(window.UsesGlass, "preview must recover after explicitly reselecting glass");
			var retry = (GlassBackdrop)window.Backdrop!;
			var watch = Stopwatch.StartNew();
			retry.RenderFailed();
			await Until(() => retry.Closed && window.Backdrop is AcrylicBackdrop, "temporary acrylic during recovery");
			long beforeRecovery = window.GlassPresents;
			await Until(() => window.UsesGlass && window.GlassPresents > beforeRecovery, "auto-recover preview D3D surface");
			Check(window.Underlay is AcrylicBackdrop && window.IsActive, "recovered preview layers");
			CheckBackdrop(window.Backdrop!);
			File.AppendAllText(report, $"preview GPU recovery {watch.ElapsedMilliseconds}ms, new frames={window.GlassPresents - beforeRecovery}\n");
		}
		var liquid = window.Backdrop;
		var underlay = window.Underlay;
		File.AppendAllText(report, $"glass {window.Backdrop?.GetType().Name} presents={window.GlassPresents}\n");
		Snapshot("glass");
		settings.DefaultEffect = BackgroundEffect.Acrylic;
		settings.DefaultOpacity = 0.82;
		settings.DefaultColor = "#E4F0ED";
		settings.DefaultBorder = false;
		settings.CornerRadius = 0;
		settings.DesktopFontSize = 16;
		controller.RefreshAppearance();
		if (acrylic != null)
		{
			Check(window.Backdrop is AcrylicBackdrop && liquid is GlassBackdrop { Closed: true }, "return to acrylic");
			CheckBackdrop(window.Backdrop!);
		}
		Check(Get<Border>("Frame").CornerRadius.TopLeft == 0 && Get<RichTextBox>("Body").FontSize >= 18, "appearance");
		Check(SystemParameters.HighContrast || window.Resources["Ink"] is SolidColorBrush ink && ink.Color.R < 100, "dark text");
		Check(underlay == null || !IsWindow(underlay.Handle), "live layer released");
		settings.PreviewFollowsAppearance = false;
		controller.RefreshAppearance();
		Check(window.Backdrop == null && window.Underlay == null && window.Resources["Surface"] is SolidColorBrush fill && fill.Color.A == 255, "independent default");
		Snapshot("independent-default");
		if (acrylic != null)
		{
			foreach (var effect in Enum.GetValues<BackgroundEffect>())
			{
				settings.PreviewBackground = effect;
				controller.RefreshAppearance();
				Check(window.Resources["Surface"] is SolidColorBrush plain && plain.Color.A < 255, "independent tint");
				Check(effect switch
				{
					BackgroundEffect.Translucent => window.Backdrop == null,
					BackgroundEffect.Blur => window.Backdrop is GlassBackdrop && !window.UsesGlass,
					BackgroundEffect.Acrylic => window.Backdrop is AcrylicBackdrop,
					BackgroundEffect.LiquidGlass => window.UsesGlass,
				}, "independent " + effect);
				Check(window.FindName("CaptureButton") == null, "no private switch " + effect);
			}
		}
		settings.PreviewFollowsAppearance = true;
		controller.RefreshAppearance();
		Check(acrylic == null || window.Backdrop is AcrylicBackdrop && settings.PreviewBackground == BackgroundEffect.LiquidGlass, "follow keeps choice");
		const string py = "# comment\ndef add(value):\n    return value + 42\n";
		File.WriteAllText(Local("colors.py"), py);
		var last = window.Backdrop;
		controller.Close();
		Check(last == null || !IsWindow(last.Handle), "release preview layer");
		await Open(Local("colors.py"));
		var body = Get<RichTextBox>("Body");
		var inlines = ((System.Windows.Documents.Paragraph)body.Document.Blocks.FirstBlock).Inlines;
		Check(TextOf(body).ReplaceLineEndings("\n") == py && inlines.OfType<System.Windows.Documents.Run>()
				.Count(run => run.ReadLocalValue(System.Windows.Documents.TextElement.ForegroundProperty) != DependencyProperty.UnsetValue) > 2,
				"highlight and preserve code");
		await Open(Local("readings.csv"));
		Check(Get<DataGrid>("Table") is { Items.Count: 3, Columns.Count: 3 } csv && ((string[])csv.Items[1])[2] == "wind, low", "quoted CSV");
		Click("SourceMode");
		Check(TextOf(Get<RichTextBox>("Body")).Contains("wind, low"), "CSV source");
		await Open(Local("two.pdf"));
		await Thumbnails(2);
		ClickRow(Get<ListBox>("Sections"), 1);
		await Until(() => Get<TextBlock>("PageLabel").Text.Contains("2 / 2"), "PDF thumbnail navigation");
		settings.DesktopFontSize = 12;
		settings.CornerRadius = 12;
		await Open(Local("deck.pptx"));
		await Thumbnails(2);
		ClickRow(Get<ListBox>("Sections"), 1);
		await Until(() => Get<TextBlock>("PageLabel").Text.Contains("2 / 2"), "slide navigation");
		await Open(Local("doc.docx"));
		Check(Get<ListBox>("Sections").Items.Count == 1 && HasPicture(Get<RichTextBox>("Body")), "Word inline image");
		await Open(Local("sheet.xlsx"));
		Check(Get<DataGrid>("Table").Columns.Count == 3 && Get<ListBox>("Sections").Items.Count == 1, "spreadsheet");
		ClickCell(Get<DataGrid>("Table"));
		foreach (string archive in new[] { "mixed.tar", "emoji.tar" })
		{
			await Open(Local(archive));
			var rows = Get<ListBox>("Entries").Items.Cast<FilePreviewWindow.Listing>().ToArray();
			Check(rows.Length == (archive == "mixed.tar" ? 7 : 1) && rows.Any(row => row.Name == "海岸 🌊.txt"), "visible TAR entries " + archive);
			File.AppendAllText(report, $"TAR UI {archive} count={rows.Length} names={string.Join('|', rows.Select(row => row.Name))}\n");
			Snapshot(archive);
		}
		await Open(Local("tree.zip"));
		Check(Get<ListBox>("Entries").Items.Count == 7, "archive implicit folders");
		Click("SortSize");
		var entries = Get<ListBox>("Entries");
		string Name(int index) => ((FilePreviewWindow.Listing)entries.Items[index]).Name;
		int sub = Enumerable.Range(0, entries.Items.Count).Single(i => Name(i) == "子目录");
		Check(Name(sub + 1) == "b.txt" && Name(sub + 2) == "a.txt", "sort within directory");
		ClickRow(entries, sub);
		Check(entries.Items.Count == 5 && !((FilePreviewWindow.Listing)entries.Items[sub]).Expanded, "collapse directory");
		Click("SortSize");
		Check(entries.Items.Count == 5, "keep collapsed when sorting");
		ClickRow(entries, sub);
		Check(entries.Items.Count == 7 && Name(sub + 1) == "a.txt", "expand directory");
		if (Environment.GetEnvironmentVariable("PARTITA_PREVIEW_SAMPLES") is string samples)
		{
			foreach (string extension in new[] { "md", "pptx", "pdf", "xlsx", "docx", "csv", "py", "jpg", "zip", "ods", "odp", "odt" })
			{
				var directory = extension is "ods" or "odp" or "odt" ? Directory.EnumerateDirectories(samples, "B*").Single() : samples;
				string sample = Directory.EnumerateFiles(directory, "*." + extension).Single();
				bool dark = extension is "pptx" or "jpg" or "py" or "zip";
				settings.DefaultColor = dark ? "#1C394C" : "#E5F0ED";
				settings.DefaultOpacity = dark ? 0.5 : 0.85;
				settings.DefaultBorder = dark;
				settings.DefaultBackground = dark ? BackgroundEffect.Acrylic : BackgroundEffect.Blur;
				await Open(sample);
				var nav = Get<ListBox>("Sections");
				if (extension is "pdf" or "pptx" or "odp")
				{
					await Thumbnails(3);
					ClickRow(nav, 1);
					await Until(() => Get<TextBlock>("PageLabel").Text.Contains("2 / 3"), extension);
				}
				if (extension is "xlsx" or "ods")
				{
					Check(nav.Items.Count == 2, "sheet list");
					ClickRow(nav, 1);
					await Until(() => Get<TextBlock>("PageLabel").Text.Contains("2 / 2"), "sheet switch");
					ClickCell(Get<DataGrid>("Table"));
					ClickRow(nav, 0);
					await Until(() => Get<TextBlock>("PageLabel").Text.Contains("1 / 2"), "sheet reset");
				}
				if (extension is "docx" or "odt")
				{
					Check(nav.Items.Count >= 2 && HasPicture(Get<RichTextBox>("Body")), "document headings and pictures");
				}
				if (extension == "zip")
				{
					var tree = Get<ListBox>("Entries").Items.Cast<FilePreviewWindow.Listing>().ToList();
					int folder = tree.FindIndex(item => item.Name == "photos");
					Check(folder >= 0 && tree[folder + 1].Name == "harbour.jpg" && tree[folder + 1].Indent.Left > tree[folder].Indent.Left, "implicit archive directory");
				}
				Snapshot("sample-" + extension);
				if (extension is "docx" or "odt")
				{
					if (Get<ScrollViewer>("Reader").ScrollableHeight < 1)
					{
						window.Height = 460;
						await Until(() => Get<ScrollViewer>("Reader").ScrollableHeight > 0, "short Word sample needs a smaller viewport to test scrolling");
					}
					ClickRow(nav, nav.Items.Count - 1);
					await Until(() => Get<ScrollViewer>("Reader").VerticalOffset > 0, "Word heading click");
					ClickRow(nav, 0);
					await Until(() => Get<ScrollViewer>("Reader").VerticalOffset == 0, "Word first heading");
				}
				if (extension == "pptx")
				{
					window.Width = 405;
					window.Height = 460;
					await Task.Delay(200);
					Snapshot("narrow");
				}
			}
		}
		controller.Close();
		owner.Close();
	}
}
