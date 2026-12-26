using System.Windows;
using System.Windows.Controls;
using System.Windows.Controls.Primitives;
using System.Windows.Interop;
using System.Windows.Media;
using System.Windows.Media.Imaging;
using System.Windows.Threading;
using MyDesktop.Models;
using MyDesktop.Native;
using MyDesktop.Services;
using static MyDesktop.Native.NativeMethods;

namespace MyDesktop.Views;

internal partial class SettingsWindow
{
	// 复现从主窗打开液态玻璃调节器的所属关系。只在非输入桌面移动测试 HWND。
	async Task<int> CheckSettingsStack(CaptureScene scene, GlassSource source, string output, string lang)
	{
		int checks = 0;
		var log = Path.Combine(output, $"{lang}-settings-stack.log");
		File.WriteAllText(log, "");
		var original = Settings.GlassMaterial;
		Settings.GlassMaterial = GlassStyle.Presets.First(style => style.Ice > 0);
		_manager.SettingsAppearance.Refresh();
		var studio = new GlassStudio(_manager, null)
		{
			Owner = this, ShowActivated = false, WindowStartupLocation = WindowStartupLocation.CenterOwner, Width = 760, Height = 540,
		};
		nint main = scene.Main;
		nint editor = new WindowInteropHelper(studio).EnsureHandle();
		scene.ChildWindow = editor;

		void Check(bool valid, string label)
		{
			if (!valid)
			{
				throw new InvalidOperationException(label);
			}
			checks++;
		}

		async Task Wait(Func<bool> ready, string label)
		{
			long start = Environment.TickCount64;
			while (!ready() && Environment.TickCount64 - start < 4500)
			{
				await Task.Delay(25);
			}
			Check(ready(), $"{label}，已呈现 {scene.Shots.Count} 窗口");
		}

		CaptureShot? Find(nint hwnd) => scene.Shots.Values.FirstOrDefault(s => s.Frame.Fence == hwnd);
		async Task CheckStack(string label, params nint[] order)
		{
			await Dispatcher.Yield(DispatcherPriority.ApplicationIdle);
			await Wait(() => scene.Shots.Count == order.Length && order.All(w => Find(w)?.Exclusions.Length == order.Length * 3), label);
			var expected = order.SelectMany(w =>
			{
				var f = Find(w)!.Frame;
				return new[] { w, f.Backdrop, f.PreviewBase };
			}).ToArray();
			int[] Order() => SettingsOrder(main, [.. expected]).Select(id => Array.IndexOf(expected, id)).ToArray();
			var sequence = Enumerable.Range(0, expected.Length);
			await Task.Delay(100);
			var actual = Order();
			File.AppendAllText(log, $"{label} 层级={string.Join(",", actual)}\n");
			Check(sequence.SequenceEqual(actual), $"{label} 前景、玻璃与衬底被拆散 {string.Join(",", actual)}");
			for (int i = 0; i < order.Length; i++)
			{
				var hwnd = order[i];
				var below = order.Skip(i + 1).Reverse().ToArray();
				if (below.Length == 0)
				{
					Check(Find(hwnd) is { Frame.Layers: null, Frame.Overlay: null, StackBytes: 0 }, $"{label} 最下层不合成");
					continue;
				}
				await Wait(() => Find(hwnd) is { Frame.Layers: { } layers, Frame.Overlay: { } overlay, StackBytes: > 0 }
						&& layers.Slices.Select(s => s.Window).SequenceEqual(below)
						&& overlay.Patches.Select(p => layers.Slices[p.Slice].Window).SequenceEqual(below), $"{label} 按实际层级叠加前景和玻璃");
			}
			var view = new GlassOcclusion();
			view.Scan(source, order.Select(w => Find(w)!.Frame));
			view.Finish(true, 100, 105);
			Check(view.Own.Order().SequenceEqual(expected.Order()) && view.Layers(source, order[0], 105, null)?.Slices.Length == order.Length - 1,
					$"{label} 原生窗口遍历核对重叠和排除名单");
		}

		void Save(CaptureShot shot, string name, Visual? foreground = null)
		{
			var f = shot.Frame;
			var bitmap = BitmapSource.Create(f.Width, f.Height, 96, 96, PixelFormats.Pbgra32, null, shot.Pixels, f.Width * 4);
			if (foreground != null)
			{
				var dpi = VisualTreeHelper.GetDpi(foreground);
				var composed = new RenderTargetBitmap(f.Width, f.Height, dpi.PixelsPerInchX, dpi.PixelsPerInchY, PixelFormats.Pbgra32);
				var background = new DrawingVisual();
				using (var dc = background.RenderOpen())
				{
					dc.DrawImage(bitmap, new Rect(0, 0, f.Width / dpi.DpiScaleX, f.Height / dpi.DpiScaleY));
				}
				composed.Render(background);
				composed.Render(foreground);
				bitmap = composed;
			}
			var png = new PngBitmapEncoder();
			png.Frames.Add(BitmapFrame.Create(bitmap));
			using var stream = File.Create(Path.Combine(output, $"{lang}-stack-{name}.png"));
			png.Save(stream);
		}

		try
		{
			studio.Show();
			ActivateTestWindow(editor);
			await CheckStack("调节器打开", editor, main);
			Check(Find(editor)!.Frame.Style?.Ice > 0, "调节器使用全局冰晶材质");
			Save(Find(editor)!, "studio-glass");
			Save(Find(editor)!, "studio", (Visual)VisualTreeHelper.GetChild(studio, 0));
			SetWindowPos(main, HWND_TOP, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
			ActivateTestWindow(main);
			await CheckStack("重新激活主窗", editor, main);
			ActivateTestWindow(editor);
			studio.Left -= 32;
			await CheckStack("移动调节器", editor, main);
			studio.Scenes.IsDropDownOpen = true;
			await Dispatcher.Yield(DispatcherPriority.ApplicationIdle);
			var popup = (Popup)studio.Scenes.Template.FindName("PART_Popup", studio.Scenes);
			var root = (HwndSource)PresentationSource.FromVisual(popup.Child);
			await CheckStack("调节器下拉", root.Handle, editor, main);
			await Task.Delay(250);
			Save(Find(root.Handle)!, "studio-dropdown", root.RootVisual);
			studio.Scenes.IsDropDownOpen = false;
			await CheckStack("调节器下拉收起", editor, main);
			var old = GetWindowRect(editor);
			SetWindowPos(editor, 0, source.Bounds.Right + 24, old.Top, 0, 0, SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE);
			await Wait(() => Find(editor) == null && Find(main) is { Frame.Overlay: null, StackBytes: 0 }, "移到合成屏外不采样或残留叠层");
			SetWindowPos(editor, 0, old.Left, old.Top, 0, 0, SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE);
			await CheckStack("调节器移回", editor, main);
		}
		finally
		{
			studio.Close();
			Settings.GlassMaterial = original;
			_manager.SettingsAppearance.Refresh();
			ActivateTestWindow(main);
		}
		await Wait(() => scene.Shots.Count == 1 && Find(main) is { Frame.Layers: null, Frame.Overlay: null, StackBytes: 0 } only && only.Frame.Style == original,
				"调节器关闭后释放叠层");
		scene.ChildWindow = 0;
		return checks;
	}
}
