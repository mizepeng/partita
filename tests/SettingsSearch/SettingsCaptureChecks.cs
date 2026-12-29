using System.Collections.Concurrent;
using System.Reflection;
using System.Runtime.InteropServices;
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

namespace MyDesktop.Native
{
	// 仅由隔离测试的渲染线程调用。合成图与静态纹理缓存分别持有一份引用。
	internal sealed unsafe partial class GlassDevice
	{
		internal void BindSettingsSample(GlassImage image)
		{
			nint view = Texture(image);
			Marshal.AddRef(view);
			_displays.Add(image, (view, false));
		}

		internal void ReleaseSettingsSample(GlassImage image)
		{
			if (_displays.Remove(image, out var binding))
			{
				Marshal.Release(binding.View);
			}
		}

		// 只读本测试的单张合成色卡及已核验的私有窗口叠层，不读取桌面、壁纸或其他来源。
		internal byte[] ReadSettingsSample(Surface surface, GlassFrame frame, GlassImage image)
		{
			if (_live != null || _liveView != 0 || _displays.Count != 1 || !_displays.ContainsKey(image)
					|| frame.Panels is not [var panel] || !ReferenceEquals(panel.Image, image) || frame.Screens.Length != 0
					|| !frame.IsSettingsGlass || frame.Ratio != 1 || frame.SuppressLive
					|| frame.Overlay is { } overlay && (frame.Layers == null || _displays.ContainsKey(overlay.Image)))
			{
				throw new InvalidOperationException("拒绝读取非合成设置帧");
			}
			int width = frame.Width, height = frame.Height;
			nint texture;
			((delegate* unmanaged[Stdcall]<nint, nint*, void>)Slot(surface.Shown, 7))(surface.Shown, &texture);
			nint staging = 0;
			try
			{
				var desc = new TextureDesc { Width = width, Height = height, Format = Bgra8, Mips = 1, Layers = 1, Samples = 1, Usage = 3, Cpu = 0x20000 };
				nint copy;
				Check(((delegate* unmanaged[Stdcall]<nint, TextureDesc*, void*, nint*, int>)Slot(_device, 5))(_device, &desc, null, &copy));
				staging = copy;
				((delegate* unmanaged[Stdcall]<nint, nint, nint, void>)Slot(_context, 47))(_context, staging, texture);
				Mapped mapped;
				Check(((delegate* unmanaged[Stdcall]<nint, nint, int, int, int, Mapped*, int>)Slot(_context, 14))(_context, staging, 0, 1, 0, &mapped));
				var pixels = new byte[width * height * 4];
				for (int y = 0; y < height; y++)
				{
					Marshal.Copy(mapped.Data + y * mapped.Pitch, pixels, y * width * 4, width * 4);
				}
				((delegate* unmanaged[Stdcall]<nint, nint, int, void>)Slot(_context, 15))(_context, staging, 0);
				return pixels;
			}
			finally
			{
				Release(ref staging);
				Release(ref texture);
			}
		}
	}
}

namespace MyDesktop.Views
{
	internal partial class SettingsWindow
	{
		sealed record CaptureObstacle(nint Window, RECT Bounds);
		sealed record CaptureShot(GlassSource Source, GlassFrame Frame, nint[] Exclusions, byte[] Pixels, long StackBytes);

		// 渲染线程与测试窗口不在同一个桌面。从已知的私有设置窗口向上、向下找同组句柄，
		// 不从渲染线程的桌面顶层开始遍历，也不假设提交帧的先后代表窗口顺序。
		static List<nint> SettingsOrder(nint anchor, HashSet<nint> pending)
		{
			var ordered = new List<nint>(pending.Count);
			nint hwnd = anchor;
			for (int i = 0; i < 256 && hwnd != 0 && pending.Count > 0; i++, hwnd = NativeMethods.GetWindow(hwnd, GW_HWNDPREV))
			{
				if (pending.Remove(hwnd))
				{
					ordered.Add(hwnd);
				}
			}
			ordered.Reverse();
			hwnd = anchor;
			for (int i = 0; i < 256 && hwnd != 0 && pending.Count > 0; i++, hwnd = NativeMethods.GetWindow(hwnd, GW_HWNDNEXT))
			{
				if (pending.Remove(hwnd))
				{
					ordered.Add(hwnd);
				}
			}
			return ordered;
		}

		// 只在渲染线程上改动纹理。界面线程通过不可变快照检查最新显示结果。
		sealed class CaptureScene(nint unrelated)
		{
			public readonly nint Unrelated = unrelated;
			public GlassDevice Device = null!;
			public GlassImage? Image;
			public GlassSource Source = null!;
			public nint[] Exclusions = [];
			public readonly ConcurrentDictionary<nint, CaptureShot> Shots = new();
			public volatile bool HideBase, Repeat;
			public volatile CaptureObstacle? Obstacle;
			public int MainPresents;
			public nint Main, ChildWindow;
			public readonly HashSet<nint> Allowed = [];
			public int Created, Released, Interruptions;

			public GlassDisplaySet Create(GlassDevice device)
			{
				Device = device;
				return new GlassDisplaySet(_ => new SettingsFeed(device, this), null);
			}

			// 下层玻璃只能来自本批次的合成窗口。前景图只允许设置主窗和已登记的测试调节器。
			// 密码窗口可以作为玻璃背板，其控件绝不允许进入上层前景图。
			bool Trusted(GlassFrame frame)
			{
				if (!frame.IsSettingsGlass || !Allowed.Contains(frame.Fence))
				{
					return false;
				}
				if (frame.Layers is { } layers && (!ReferenceEquals(layers.Source, Source) || layers.Fence != frame.Fence
						|| layers.Slices.Any(s => !Allowed.Contains(s.Window) || s.Window == frame.Fence)))
				{
					return false;
				}
				if (frame.Overlay is not { } overlay)
				{
					return true;
				}
				var target = overlay.Target ?? overlay.Layers;
				return ReferenceEquals(overlay.Layers.Source, Source) && ReferenceEquals(target, frame.Layers)
						&& overlay.Image.Pixels.Length == overlay.Image.Width * overlay.Image.Height * 4
						&& overlay.Patches.Length > 0 && overlay.Patches.All(p =>
						{
							var id = target.Slices[p.Slice].Window;
							return id == Main || id == ChildWindow;
						});
			}

			public void Presented(GlassBackdrop layer, GlassDevice.Surface surface, GlassFrame frame)
			{
				if (frame.Panels == null)
				{
					if (Shots.TryRemove(layer.Handle, out var old) && old.Frame.Fence == Main)
					{
						Interlocked.Increment(ref Interruptions);
					}
					return;
				}
				if (Image == null || frame.Backdrop != layer.Handle || !Trusted(frame))
				{
					throw new InvalidOperationException("未绑定合成底图或设置玻璃窗口不匹配");
				}
				if (frame.Fence == Main)
				{
					Interlocked.Increment(ref MainPresents);
				}
				if (Shots.TryGetValue(layer.Handle, out var previous) && previous.Frame.Bounds.Equals(frame.Bounds) && previous.Frame.Style == frame.Style
						&& ReferenceEquals(previous.Frame.LiveAreas, frame.LiveAreas) && ReferenceEquals(previous.Source, Source)
						&& ReferenceEquals(previous.Frame.Layers, frame.Layers) && ReferenceEquals(previous.Frame.Overlay, frame.Overlay)
						&& previous.Frame.Below == frame.Below
						&& ReferenceEquals(previous.Exclusions, Exclusions))
				{
					return;
				}
				Shots[layer.Handle] = new(Source, frame, Exclusions, Device.ReadSettingsSample(surface, frame, Image), surface.StackBytes);
			}
		}

		sealed class SettingsFeed(GlassDevice device, CaptureScene scene) : IGlassDisplayFeed
		{
			readonly GlassOcclusion _view = new();
			long _clock = 100;

			public GlassCoverage Coverage { get; private set; }
			public GlassFeedStatus Status { get; private set; }
			public GlassCaptureStage Stage => GlassCaptureStage.Frame;
			public bool BorderRequired => false;
			public GlassImage? Image { get; private set; }
			public nint[] ContentWindows { private get; set; } = [];
			public nint FloatingWindow { private get; set; }
			public int FrameInterval { private get; set; }

			public void Prepare(GlassSource source)
			{
			}

			// 色卡中心三分之一带有亮绿色分量。中心放大后，左右边界应向外偏移。换源后红蓝通道互换。
			static GlassImage Sample(GlassSource source)
			{
				var pixels = new byte[source.Width * source.Height * 4];
				for (int y = 0; y < source.Height; y++)
				{
					for (int x = 0; x < source.Width; x++)
					{
						int i = (y * source.Width + x) * 4;
						pixels[i] = (byte)(source.Handle == 7111 ? 30 : 220);
						pixels[i + 1] = (byte)(x >= source.Width / 3 && x < 2 * source.Width / 3 ? 205 : 25);
						pixels[i + 2] = (byte)(source.Handle == 7111 ? 220 : 30);
						// 第三张色卡模拟高反差的背景与密集横线，便于检查标准材质和文字的叠加效果。
						if (source.Handle == 7113)
						{
							bool light = (x / 102 + y / 102) % 2 == 0;
							byte tone = (byte)(light ^ (y % 34 < 5 && x % 102 < 88) ? 238 : 18);
							pixels[i] = (byte)Math.Min(255, tone + 45);
							pixels[i + 1] = (byte)(tone * 0.90);
							pixels[i + 2] = tone;
						}
						pixels[i + 3] = 255;
					}
				}
				return new(source.Left, source.Top, source.Width, source.Height, pixels);
			}

			public bool? Tick(GlassSource source, IEnumerable<GlassFrame> frames, Func<bool> layoutChanged, bool moved)
			{
				bool fresh = Image == null;
				if (fresh)
				{
					Image = Sample(source);
					device.BindSettingsSample(Image);
					scene.Image = Image;
					scene.Source = source;
					Interlocked.Increment(ref scene.Created);
				}
				_view.Begin(source, frames);
				if (scene.Obstacle is { } obstacle)
				{
					_view.Obstacle(obstacle.Window, 77, obstacle.Bounds, false, false);
				}
				_view.OwnWindow(scene.Unrelated, true);
				var handles = new HashSet<nint>();
				uint thread = GetWindowThreadProcessId(scene.Unrelated, out _);
				scene.Allowed.Clear();
				foreach (var f in frames)
				{
					if (f.Fence == 0)
					{
						continue;
					}
					if (thread != 0 && GetWindowThreadProcessId(f.Fence, out uint pid) == thread && pid == Environment.ProcessId
							&& f.IsSettingsGlass && f.Screens.Length == 0)
					{
						scene.Allowed.Add(f.Fence);
						handles.Add(f.Fence);
						handles.Add(f.Backdrop);
						if (!scene.HideBase)
						{
							handles.Add(f.PreviewBase);
						}
					}
				}
				foreach (var hwnd in SettingsOrder(scene.Main, handles))
				{
					_view.OwnWindow(hwnd, IsWindowVisible(hwnd));
				}
				_view.Complete(handles.Count == 0);
				if (layoutChanged())
				{
					return null;
				}
				// 窗口交接可能打断一轮呈现，在每扇窗收到新一组排除名单前继续供应合成帧。
				if (!scene.Exclusions.AsSpan().SequenceEqual(CollectionsMarshal.AsSpan(_view.Own)))
				{
					scene.Exclusions = [.. _view.Own];
					foreach (var handle in scene.Shots.Keys)
					{
						if (!frames.Any(f => f.Backdrop == handle))
						{
							scene.Shots.TryRemove(handle, out _);
						}
					}
					fresh = true;
				}
				_clock += 10;
				Coverage = _view.Finish(true, _clock, _clock + 5);
				Status = Coverage.Active > 0 ? GlassFeedStatus.Running : Coverage.Covered > 0 ? GlassFeedStatus.Occluded : GlassFeedStatus.Checking;
				return fresh || scene.Repeat || frames.Any(f => f.IsSettingsGlass && _view.Allows(f.Fence, _clock + 5)
						&& (!scene.Shots.TryGetValue(f.Backdrop, out var shot) || !ReferenceEquals(shot.Exclusions, scene.Exclusions)));
			}

			public GlassLayers? Layers(GlassSource source, nint fence, GlassLayers? previous) => _view.Layers(source, fence, _clock + 5, previous);
			public RECT[]? Regions(nint fence) => _view.Regions(fence);
			public bool Allows(in GlassFrame frame) => _view.Allows(frame.Fence, _clock + 5);
			public bool CanKeepPresentation(in GlassFrame previous, in GlassFrame next) => false;

			public void Dispose()
			{
				if (Image != null)
				{
					device.ReleaseSettingsSample(Image);
					Image = scene.Image = null;
					scene.Shots.Clear();
					scene.Exclusions = [];
					Interlocked.Increment(ref scene.Released);
				}
				_view.Reset();
				Status = GlassFeedStatus.Off;
			}
		}

		// 只改变当前线程私有桌面的激活窗口，不切换用户输入桌面。
		[DllImport("user32.dll", EntryPoint = "SetActiveWindow")]
		static extern nint ActivateTestWindow(nint hwnd);

		async Task<int> CheckSettingsCapture(string output, string lang)
		{
			const BindingFlags flags = BindingFlags.Instance | BindingFlags.NonPublic;
			static nint Hwnd(Window window) => new WindowInteropHelper(window).Handle;
			int count = 0;
			void Check(bool ok, string label)
			{
				if (!ok)
				{
					throw new InvalidOperationException(label);
				}
				count++;
			}

			// 先以系统背景构造全新的管理器，所有测试桩就绪之后才显示液态玻璃。
			var settings = new AppSettings { HardwareAcceleration = false, GlassAutoCapture = false };
			var window = new SettingsWindow(settings) { ShowActivated = false, ShowInTaskbar = false };
			var manager = window._manager;
			var service = manager.SettingsAppearance;
			var renderer = (GlassRenderer)typeof(SettingsAppearance).GetField("_glass", flags)!.GetValue(service)!;
			var wallpaper = manager.Wallpaper;
			typeof(WallpaperBlur).GetField("_refreshing", flags)!.SetValue(wallpaper, true);
			((DispatcherTimer)typeof(WallpaperBlur).GetField("_checkTimer", flags)!.GetValue(wallpaper)!).Interval = TimeSpan.FromHours(1);
			typeof(FenceManager).GetField("_transparency", flags)!.SetValue(manager, true);

			var scene = new CaptureScene(Hwnd(this));
			var factory = typeof(GlassRenderer).GetProperty(nameof(GlassRenderer.CreateFeed), flags)!;
			Func<GlassDevice, GlassDisplaySet> standby = _ => throw new InvalidOperationException("测试上游只能待机");
			Func<GlassDevice, GlassDisplaySet> synthetic = scene.Create;
			Action<GlassBackdrop, GlassDevice.Surface, GlassFrame> presented = scene.Presented;
			factory.SetValue(manager.Glass, standby);
			factory.SetValue(renderer, synthetic);
			typeof(GlassRenderer).GetProperty(nameof(GlassRenderer.Presented), flags)!.SetValue(renderer, presented);
			Check(ReferenceEquals(factory.GetValue(manager.Glass), standby) && ReferenceEquals(factory.GetValue(renderer), synthetic)
					&& manager.Glass.Sources.Length == 0 && renderer.Sources.Length == 0 && renderer.Presents == 0, "先注入双重隔离，再发布合成源");

			async Task Wait(Func<bool> ready, string label)
			{
				long start = Environment.TickCount64;
				while (!ready() && Environment.TickCount64 - start < 5000)
				{
					await Task.Delay(25);
				}
				Check(ready(), $"{label}，主窗活动={window.IsActive}，状态={renderer.Status}，区域={renderer.VisibleAreas().Length}，呈现={renderer.Presents}，窗口={scene.Shots.Count}");
			}

			void Publish(GlassSource source)
			{
				manager.Glass.SelectDisplays([source], allowPreview: true);
				service.SyncCapture();
			}

			bool Idle() => renderer.Sources.Length == 0 && renderer.VisibleAreas().Length == 0;

			var hidden = new HashSet<nint>();
			nint Below(nint hwnd)
			{
				// 输入法辅助窗口可能排在设置的两个窗口之间。与实际遮挡检查一样，只数可见窗口。
				for (int i = 0; i < 64; i++)
				{
					hwnd = NativeMethods.GetWindow(hwnd, GW_HWNDNEXT);
					if (hwnd == 0 || IsWindowVisible(hwnd))
					{
						return hwnd;
					}
					if (hidden.Add(hwnd))
					{
						File.AppendAllText(Path.Combine(output, $"{lang}-settings-capture.log"), $"\n隐藏窗口 {GetClassName(hwnd)}");
					}
				}
				return 0;
			}

			nint[] Layers(Window target)
			{
				nint front = Hwnd(target);
				nint glass = Below(front);
				return [front, glass, Below(glass)];
			}

			CaptureShot Shot(Window target) => scene.Shots[Layers(target)[1]];

			static bool HasForeground(CaptureShot shot, nint lower) =>
					shot.StackBytes > 0 && shot.Frame.Below != 0 && shot.Frame.Layers is { } layers && shot.Frame.Overlay is { } overlay
					&& overlay.Patches.Any(p => layers.Slices[p.Slice].Window == lower);

			async Task<CaptureShot> Live(Window active, GlassSource source, string label, params Window[] others)
			{
				Window[] group = [active, .. others];
				bool Ready()
				{
					if (!active.IsActive || renderer.Status != GlassFeedStatus.Running || scene.Shots.Count != group.Length)
					{
						return false;
					}
					var expected = group.SelectMany(Layers).Order().ToArray();
					foreach (var target in group)
					{
						var ids = Layers(target);
						if (!scene.Shots.TryGetValue(ids[1], out var shot) || shot.Source.Handle != source.Handle
								|| !shot.Exclusions.SequenceEqual(expected) || shot.Frame.Fence != ids[0] || shot.Frame.PreviewBase != ids[2]
								|| target != window && !HasForeground(shot, scene.Main))
						{
							return false;
						}
					}
					return true;
				}
				try
				{
					await Wait(Ready, label);
				}
				catch (InvalidOperationException ex)
				{
					var actual = string.Join(" / ", scene.Shots.Values.Select(s => $"{s.Source.Handle} {s.Frame.Fence} [{string.Join(",", s.Exclusions)}]"));
					var classes = group.SelectMany(Layers).Select(id => $"{id} {GetClassName(id)}");
					throw new InvalidOperationException($"期望窗口 {string.Join(",", classes)}，实际 {actual}", ex);
				}
				Check(renderer.VisibleAreas().Length == group.Length && renderer.Sources is [var current] && current.RequireBorderless
						&& group.All(w => ReferenceEquals(Shot(w).Source, current)), "设置窗口组共享一次独立核验的显示器许可");
				foreach (var target in group)
				{
					var shot = Shot(target);
					var f = shot.Frame;
					Check(f.IsSettingsGlass && f.Panels is [{ Areas.Length: > 0 }] && !f.SuppressLive && f.Backdrop == Layers(target)[1]
							&& shot.Exclusions.Distinct().Count() == 3 * group.Length && !shot.Exclusions.Contains(nint.Zero),
							"每个设置窗口独立呈现并完整排除各窗前景、玻璃与衬底");
				}
				return Shot(active);
			}

			void CheckExclusions(GlassSource source, Window dialog)
			{
				var main = Shot(window).Frame;
				var popup = Shot(dialog).Frame;
				var all = Layers(window).Concat(Layers(dialog)).Order().ToArray();
				var remote = popup with { Left = source.Left + source.Width + 100 };
				GlassOcclusion Inspect(GlassFrame[] frames, nint missing = 0)
				{
					var view = new GlassOcclusion();
					view.Begin(source, frames);
					view.OwnWindow(scene.Unrelated, true);
					foreach (var handle in SettingsOrder(main.Fence, [.. all]))
					{
						view.OwnWindow(handle, handle != missing && IsWindowVisible(handle));
					}
					view.Complete(true);
					view.Finish(true, 100, 105);
					return view;
				}
				// 在非输入桌面的界面线程上再走一次真实 Z 序遍历，只检查句柄归属和可见性。
				var scan = new GlassOcclusion();
				scan.Scan(source, [main, popup]);
				Check(scan.Own.SequenceEqual(all) && scan.CanCapture(true), $"实际窗口遍历排除六层，得到 {string.Join(",", scan.Own)}");
				var local = Inspect([main, popup]);
				Check(local.Count == 2 && local.Own.SequenceEqual(all) && local.Allows(main.Fence, 105) && local.Allows(popup.Fence, 105),
						"两扇设置窗口的六层均已核实，分别允许合成");
				Check(local.Layers(source, main.Fence, 105, null) == null && local.Layers(source, popup.Fence, 105, null)?.Slices is [var lower]
						&& lower.Window == main.Fence && lower.Bounds.Equals(main.Bounds), "仅上层窗口取用下层设置玻璃");
				scan.Finish(true, 100, 105);
				Check(scan.Layers(source, popup.Fence, 105, null)?.Slices.Any(s => s.Window == main.Fence) == true, "实际窗口遍历与测试的叠放顺序一致");
				var otherScreen = Inspect([main, remote]);
				Check(otherScreen.Count == 1 && otherScreen.Own.SequenceEqual(all) && otherScreen.Allows(main.Fence, 105) && !otherScreen.Allows(popup.Fence, 105),
						"跨屏仅减少取样区域，异屏设置窗口三层仍在排除名单");
				Check(!Inspect([main, remote], remote.PreviewBase).CanCapture(true), "异屏衬底缺失时不采样");
				Check(!Inspect([main, popup], main.Backdrop).CanCapture(true), "本屏玻璃缺失时不采样");
				Check(!Inspect([main, popup with { PreviewBase = main.PreviewBase }]).CanCapture(true), "重复使用同一衬底不得按完整两组放行");
				Check(!Inspect([main, popup with { PreviewBase = 0 }]).CanCapture(true), "缺失衬底句柄不得按完整两组放行");
				Check(!Inspect([main with { IsSettingsGlass = false }, popup with { IsSettingsGlass = false }]).CanCapture(true),
						"普通文件预览仍只接受一组三层");
			}

			void Save(CaptureShot shot, string name, FrameworkElement? target = null)
			{
				var frame = shot.Frame;
				var image = BitmapSource.Create(frame.Width, frame.Height, 96, 96, PixelFormats.Pbgra32, null, shot.Pixels, frame.Width * 4);
				if (target != null)
				{
					target.UpdateLayout();
					var dpi = VisualTreeHelper.GetDpi(target);
					var composed = new RenderTargetBitmap(frame.Width, frame.Height, dpi.PixelsPerInchX, dpi.PixelsPerInchY, PixelFormats.Pbgra32);
					var background = new DrawingVisual();
					using (var context = background.RenderOpen())
					{
						context.DrawImage(image, new Rect(target.RenderSize));
					}
					composed.Render(background);
					composed.Render(target is Window ? (Visual)VisualTreeHelper.GetChild(target, 0) : target);
					image = composed;
				}
				var png = new PngBitmapEncoder();
				png.Frames.Add(BitmapFrame.Create(image));
				using var file = File.Create(Path.Combine(output, $"{lang}-settings-capture-{name}.png"));
				png.Save(file);
			}

			// 在主窗真实 WPF 内容上移动红蓝分界。先在已提交的下层前景图中量出分界位置，
			// 再在上层交换链的同一行复测，区分正常折射、简单透传和一直沿用旧画面。
			async Task CheckRefraction(CaptureShot upper, string name)
			{
				var frame = upper.Frame;
				Check(frame.Style?.CenterZoom == 100 && HasForeground(upper, scene.Main), $"{name} 使用中心放大材质和主窗前景");
				var content = (Grid)window.Content;
				var band = new Canvas { Background = Brushes.Red, IsHitTestVisible = false };
				var blue = new Border { Background = Brushes.Blue, Width = content.ActualWidth, Height = content.ActualHeight };
				Grid.SetColumnSpan(band, content.ColumnDefinitions.Count);
				Panel.SetZIndex(band, 1000);
				band.Children.Add(blue);
				int width = frame.Width;
				int row = frame.Height / 2;

				int Edge(CaptureShot shot, bool input)
				{
					var overlay = shot.Frame.Overlay!;
					var patch = overlay.Patches.First(p => shot.Frame.Layers!.Slices[p.Slice].Window == scene.Main);
					var atlas = overlay.Area.Offset(patch.X, patch.Y);
					int Difference(int x)
					{
						var pixels = shot.Pixels;
						int index = (width * row + x) * 4;
						if (input)
						{
							if (!patch.Area.Contains(new POINT(frame.Left + x, frame.Top + row)))
							{
								return 0;
							}
							var image = overlay.Image;
							int col = (int)((frame.Left + x + 0.5 - atlas.Left) * image.Width / atlas.Width);
							int line = (int)((frame.Top + row + 0.5 - atlas.Top) * image.Height / atlas.Height);
							pixels = image.Pixels;
							index = (image.Width * line + col) * 4;
						}
						return pixels[index] - pixels[index + 2];
					}
					int left = width / 5, right = width - left;
					if (Difference(left) > -90 || Difference(right) < 90)
					{
						return -1;
					}
					while (left < right && Difference(left) < 0)
					{
						left++;
					}
					return left;
				}

				async Task<CaptureShot> Move(int split, int direction)
				{
					Canvas.SetLeft(blue, content.PointFromScreen(new Point(frame.Left + split, frame.Top + row)).X);
					window.UpdateLayout();
					CaptureShot? result = null;
					int input = -1, outputEdge = -1;
					await Wait(() =>
					{
						if (!scene.Shots.TryGetValue(frame.Backdrop, out var sample) || !HasForeground(sample, scene.Main)
								|| !sample.Frame.Bounds.Equals(frame.Bounds))
						{
							return false;
						}
						input = Edge(sample, true);
						outputEdge = Edge(sample, false);
						result = sample;
						return Math.Abs(input - split) <= 4 && outputEdge >= 0;
					}, $"{name} 下层色带移动到 {split} 后刷新上层真实像素");
					File.AppendAllText(Path.Combine(output, $"{lang}-settings-capture.log"), $"\n{name} width={width}, input={input}, output={outputEdge}");
					Check((outputEdge - input) * direction >= Math.Max(2, width / 55), $"{name} 分界向外折射，原始={input}，呈现={outputEdge}");
					Save(result!, $"{name}-shift-{(direction < 0 ? "left" : "right")}");
					return result!;
				}

				content.Children.Add(band);
				try
				{
					var left = await Move(width / 3, -1);
					var right = await Move(2 * width / 3, 1);
					int center = (row * width + width / 2) * 4;
					Check(left.Pixels[center] - left.Pixels[center + 2] > 100 && right.Pixels[center + 2] - right.Pixels[center] > 100
							&& !ReferenceEquals(left.Frame.Overlay!.Image, right.Frame.Overlay!.Image), $"{name} 背板随主窗前景移动由蓝转红");
				}
				finally
				{
					content.Children.Remove(band);
					window.UpdateLayout();
				}
				await Wait(() => scene.Shots.TryGetValue(frame.Backdrop, out var shot) && HasForeground(shot, scene.Main)
						&& Edge(shot, true) < 0 && Edge(shot, false) < 0, $"{name} 移除色带后没有残影");
			}

			async Task CheckPopup(GlassSource source, string theme)
			{
				// 使用截图中的解锁方式列表，只设显示值，绝不调用真实的 Hello 验证或切换解锁方式。
				window.ShowPage(SettingsPage.Privacy);
				var combo = window.FenceLockMethodBox;
				window._fenceLockLoading = true;
				combo.SelectedIndex = 1;
				combo.BringIntoView();
				window.UpdateLayout();
				window.PageScroll.ScrollToVerticalOffset(window.PageScroll.VerticalOffset + 160);
				await Dispatcher.Yield(DispatcherPriority.ApplicationIdle);
				var keep = WatchContinuity();
				combo.IsDropDownOpen = true;
				await Dispatcher.Yield(DispatcherPriority.ApplicationIdle);
				var popup = (Popup)combo.Template.FindName("PART_Popup", combo);
				var panel = (Border)popup.Child;
				Check(panel.Background is DrawingBrush && popup.IsOpen && window.FenceLockHelloItem.IsSelected, "打开解锁方式列表并保留选择");
				var hwnd = ((HwndSource)PresentationSource.FromVisual(panel)).Handle;
				nint glass = Below(hwnd), bottom = Below(glass);
				var all = Layers(window).Concat(new[] { hwnd, glass, bottom }).Order().ToArray();
				await Wait(() => scene.Shots.TryGetValue(glass, out var shown) && shown.Frame.Fence == hwnd && shown.Exclusions.SequenceEqual(all)
						&& Shot(window).Exclusions.SequenceEqual(all) && HasForeground(shown, scene.Main),
						$"下拉与设置主窗共用取景、排除六层并合成主窗前景 {GetClassName(glass)} {GetClassName(bottom)}");
				var list = scene.Shots[glass];
				Check(list.Frame.IsSettingsGlass && list.Frame.PreviewBase == bottom && list.Frame.Bounds.Equals(GetWindowRect(hwnd))
						&& list.Frame.Style == Shot(window).Frame.Style && ReferenceEquals(list.Source, Shot(window).Source), "下拉框使用窗口同款材质和自己的取样范围");
				var view = new GlassOcclusion();
				view.Scan(source, [Shot(window).Frame, list.Frame]);
				Check(view.CanCapture(true) && view.Own.SequenceEqual(all), "实际 Z 序中能排除完整的弹层和设置窗");
				// Fluent 在独立 HWND 内滑入列表。等列表内容到位才保存，防止仅截到已选的一行。
				var root = (FrameworkElement)PresentationSource.FromVisual(panel).RootVisual;
				var first = (ComboBoxItem)combo.Items[0];
				await Wait(() => first.IsVisible && first.TranslatePoint(new Point(), root).Y >= -1
						&& window.FenceLockHelloItem.TranslatePoint(new Point(0, window.FenceLockHelloItem.ActualHeight), root).Y <= root.ActualHeight + 1,
						"下拉两个选项均已在窗口内");
				Save(scene.Shots[glass], "dropdown-" + theme, root);
				if (theme == "zoom")
				{
					await CheckRefraction(scene.Shots[glass], "dropdown");
				}
				keep();
				if (theme == "dark")
				{
					var escape = new KeyEventArgs(Keyboard.PrimaryDevice, PresentationSource.FromVisual(combo), Environment.TickCount, Key.Escape)
					{
						RoutedEvent = Keyboard.KeyDownEvent,
					};
					combo.RaiseEvent(escape);
					Check(!combo.IsDropDownOpen, "Esc 收起下拉框");
				}
				else
				{
					combo.IsDropDownOpen = false;
				}
				await Wait(() => !IsWindow(glass) && !IsWindow(bottom) && scene.Shots.Count == 1 && Shot(window).Exclusions.Length == 3, "收起后只保留设置窗口三层");
				keep();
				Check(!scene.Shots.ContainsKey(glass) && Shot(window) is { StackBytes: 0, Frame: { Layers: null, Overlay: null, Below: 0 } },
						"下拉收起后释放叠层，主窗口不残留弹层内容");
				Check(combo.SelectedIndex == 1 && window.FenceLockHelloItem.IsSelected, "收起后选项没变");
				window._fenceLockLoading = false;
			}

			// 不能只检查最终又亮起来了。主窗中途退回静态画面，或换了一条同参数的取景通道，都算交接失败。
			Action WatchContinuity()
			{
				var initial = Shot(window);
				int created = scene.Created, released = scene.Released, interruptions = scene.Interruptions;
				return () =>
				{
					var current = Shot(window);
					Check(ReferenceEquals(initial.Source, current.Source) && initial.Frame.Backdrop == current.Frame.Backdrop
							&& created == scene.Created && released == scene.Released && interruptions == scene.Interruptions,
							$"切换焦点不重建合成源、不打断主窗口，创建={created}/{scene.Created}，释放={released}/{scene.Released}，回退={interruptions}/{scene.Interruptions}");
				};
			}

			PasswordDialog ShowPassword()
			{
				var dialog = CreateTestPassword(manager);
				dialog.Show();
				ActivateTestWindow(Hwnd(dialog));
				return dialog;
			}

			OpacityDialog? child = null;
			PasswordDialog? password = null;
			try
			{
				settings.HardwareAcceleration = true;
				settings.DefaultEffect = BackgroundEffect.LiquidGlass;
				settings.SettingsFollowsAppearance = true;
				settings.GlassMaterial = GlassStyle.Standard with { CenterZoom = 100, Softness = 0 };
				window.LoadSettingsAppearance();
				window.Show();
				scene.Main = Hwnd(window);
				ActivateTestWindow(Hwnd(window));
				await Wait(() => window.IsActive && renderer.Presents > 0, "私有桌面显示静态玻璃");
				Check(service.UsesGlass && Idle() && !manager.Glass.Pending && manager.Glass.Sources.Length == 0, "开启设置不自动选屏");
				var rect = GetWindowRect(Hwnd(window));
				var red = new GlassSource(7111, true, rect.Left, rect.Top, rect.Width, rect.Height, 0, false) { Borderless = true };
				var blue = red with { Handle = 7112 };
				Publish(red with { Borderless = false });
				Check(Idle(), "拒绝不具备无边框能力的来源");
				Publish(red with { Monitor = false });
				Check(Idle(), "拒绝非显示器来源");
				Publish(red);
				var first = await Live(window, red, "合成显示器首次呈现");
				await Wait(() => window.SettingsMaterialHint.Text == L.SettingsGlassLive, "活动窗口显示实时背景提示");
				Save(first, "red");
				int width = first.Frame.Width;
				int row = first.Frame.Height / 2 * width;
				int center = (row + width / 2) * 4;
				Check(first.Pixels[center + 2] - first.Pixels[center] > 80, "首次呈现红色合成底图");
				int left = width / 5;
				while (left < width / 2 && first.Pixels[(row + left) * 4 + 1] < 110)
				{
					left++;
				}
				Check(first.Frame.Style?.CenterZoom == 100 && left > width / 5 && left < width / 3 - width / 50,
						$"中心放大使色卡绿带左界外移，原始={width / 3}，实测={left}");
				File.WriteAllText(Path.Combine(output, $"{lang}-settings-capture.log"), $"width={width}, input={width / 3}, output={left}, offset={left - width / 3}");

				scene.HideBase = true;
				await Wait(() => renderer.Status == GlassFeedStatus.Checking && scene.Shots.IsEmpty, "缺一层时撤下旧画面");
				scene.HideBase = false;
				await Live(window, red, "三层齐备后恢复");
				Publish(blue);
				var next = await Live(window, blue, "替换合成显示器");
				Save(next, "blue");
				Check(next.Pixels[center] - next.Pixels[center + 2] > 80 && scene.Released > 0, "换源释放旧红色纹理并显示蓝色");

				var uninterrupted = WatchContinuity();
				child = OpacityDialog.Open(manager, 0.5, _ => { }, _ => { });
				scene.ChildWindow = Hwnd(child);
				ActivateTestWindow(Hwnd(child));
				await Live(child, blue, "调节器激活时主窗口与调节器都保留实时玻璃", window);
				await Wait(() => !window.IsActive && window.SettingsMaterialHint.Text == L.SettingsGlassLive, "组内切换后主窗口仍显示实时取景提示");
				CheckExclusions(blue, child);
				await CheckRefraction(Shot(child), "opacity");
				uninterrupted();

				password = ShowPassword();
				var top = await Live(password, blue, "密码框、调节器与主窗口同时合成并排除九层", window, child);
				Check(HasForeground(top, Hwnd(child)) && top.Frame.Layers!.Slices.Select(s => s.Window).SequenceEqual(new[] { scene.Main, Hwnd(child) }),
						"密码框按自下而上的顺序合成主窗口和普通调节器前景");
				// 翻转两扇测试弹窗的层级。下层密码窗只提供玻璃，前景仍只能来自主窗。
				var protectedWindow = Hwnd(password);
				ActivateTestWindow(Hwnd(child));
				SetWindowPos(Hwnd(child), HWND_TOPMOST, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
				await Wait(() => scene.Shots.TryGetValue(Layers(child)[1], out var shown) && HasForeground(shown, scene.Main)
						&& shown.Frame.Layers!.Slices.Any(s => s.Window == protectedWindow) && !HasForeground(shown, protectedWindow),
						"密码框位于下层时仅复用其玻璃，不把密码表单作为前景");
				uninterrupted();
				password.Close();
				password = null;
				ActivateTestWindow(Hwnd(child));
				await Live(child, blue, "关闭密码框后只排除主窗口和调节器六层", window);
				uninterrupted();
				child.Close();
				child = null;
				ActivateTestWindow(Hwnd(window));
				await Live(window, blue, "关闭调节器后主窗口保持实时取景");
				scene.ChildWindow = 0;
				uninterrupted();
				await CheckPopup(blue, "zoom");

				// 用私有桌面上不归设置管理器管理的窗口接收焦点，避免同时用遮挡模拟失焦。
				var other = new Window { WindowStyle = WindowStyle.None, Width = 48, Height = 48, ShowActivated = false, ShowInTaskbar = false };
				try
				{
					other.Show();
					nint external = Hwnd(other);
					SetWindowPos(external, 0, rect.Right + 24, rect.Top, 0, 0, SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE);
					var outside = new CaptureObstacle(external, GetWindowRect(external));
					Check(!outside.Bounds.IntersectsWith(GetWindowRect(Hwnd(window))), "接收焦点的测试窗口位于设置窗口外");
					scene.Obstacle = outside;
					scene.Repeat = true;

					async Task BackgroundLive(string label)
					{
						await Dispatcher.Yield(DispatcherPriority.ApplicationIdle);
						int start = Volatile.Read(ref scene.MainPresents);
						await Wait(() => other.IsActive && !window.IsActive && window.IsVisible && renderer.Status == GlassFeedStatus.Running
								&& Volatile.Read(ref scene.MainPresents) >= start + 3 && window.SettingsMaterialHint.Text == L.SettingsGlassLive, label);
						Check(renderer.VisibleAreas().Length == 1 && Shot(window).Source.Handle == blue.Handle
								&& Shot(window).Exclusions.SequenceEqual(Layers(window).Order()), "后台呈现只排除设置窗口自己的三层");
					}

					ActivateTestWindow(external);
					await BackgroundLive("焦点切到其他窗口后主设置持续呈现新帧");
					uninterrupted();
					ActivateTestWindow(Hwnd(window));
					await Live(window, blue, "重新激活设置不重建取景通道");
					uninterrupted();

					// 保持焦点不变，只改变合成遮挡范围。完全遮住时不再使用旧画面，重新露出时无需激活。
					ActivateTestWindow(external);
					await BackgroundLive("再次切出设置后仍在呈现");
					var halfway = blue.Left + blue.Width / 2;
					scene.Obstacle = outside with { Bounds = new RECT(blue.Left, blue.Top, halfway, blue.Top + blue.Height) };
					await Wait(() => scene.Shots.TryGetValue(Layers(window)[1], out var part) && part.Frame.LiveAreas is [var area]
							&& area.Left == halfway && area.Right == blue.Left + blue.Width && !window.IsActive, "部分遮挡时只呈现仍露出的半扇窗口");
					uninterrupted();
					scene.Obstacle = outside with { Bounds = blue.Bounds };
					await Wait(() => renderer.Status == GlassFeedStatus.Occluded && scene.Shots.IsEmpty, "完全遮挡时停止使用旧画面");
					scene.Obstacle = outside;
					await BackgroundLive("解除遮挡后后台设置窗口自动恢复实时玻璃");

					var upstream = manager.Glass.Source;
					window.WindowState = WindowState.Minimized;
					await Wait(() => IsIconic(Hwnd(window)) && Idle() && scene.Shots.IsEmpty, "最小化最后一扇设置窗口时撤下取景");
					window.WindowState = WindowState.Normal;
					ActivateTestWindow(external);
					await BackgroundLive("还原后无需激活即可恢复实时玻璃");
					window.Hide();
					await Wait(() => !window.IsVisible && Idle() && scene.Shots.IsEmpty, "隐藏最后一扇设置窗口时撤下取景");
					window.Show();
					ActivateTestWindow(external);
					await BackgroundLive("重新显示但未激活时仍可恢复实时玻璃");
					Check(upstream != null && ReferenceEquals(manager.Glass.Source, upstream), "最小化、隐藏和恢复不改变上游许可");
					ActivateTestWindow(Hwnd(window));
					await Live(window, blue, "恢复主窗口后继续使用原显示器");
				}
				finally
				{
					scene.Repeat = false;
					scene.Obstacle = null;
					other.Close();
				}

				manager.GlassCapture.SetAutomatic(false);
				Check(Idle(), "上游停止后同步撤销来源和区域");
				await Wait(() => scene.Shots.IsEmpty && window.SettingsMaterialHint.Text == L.SettingsGlassHint, "停止后不残留旧画面");
				Publish(red);
				await Live(window, red, "重新选屏后恢复");
				settings.PrivacyMode = true;
				service.Refresh();
				service.SyncCapture();
				Check(Idle() && !service.UsesGlass && manager.Glass.Sources.Length == 1, "合成隐私状态阻止取景且不修改上游");
				await Wait(() => scene.Shots.IsEmpty, "隐私状态释放纹理");
				settings.PrivacyMode = false;
				service.Refresh();
				await Live(window, red, "恢复隐私状态后重新使用允许的来源");
				manager.Glass.BeginConsent();
				await Wait(() => Idle() && scene.Shots.IsEmpty, "等待新许可时撤下画面");
				manager.Glass.EndConsent();
				await Live(window, red, "等待结束后响应上游通知");
				manager.Glass.Stop();
				await Wait(() => Idle() && scene.Shots.IsEmpty, "收到上游停止通知后清空来源");

				settings.GlassMaterial = GlassStyle.Standard;
				window.ShowPage(SettingsPage.Appearance);
				window.SettingsMaterialHint.BringIntoView();
				window.UpdateLayout();
				window.PageScroll.ScrollToVerticalOffset(window.PageScroll.VerticalOffset + 185);
				service.Refresh();
				var grid = red with { Handle = 7113 };
				manager.Glass.SelectDisplays([grid], allowPreview: true);
				var standard = await Live(window, grid, "通过通知取得已允许的显示器并应用标准材质");
				await Wait(() => window.SettingsMaterialHint.Text == L.SettingsGlassLive, "标准材质使用已允许的取景");
				Check(standard.Frame.Style == GlassStyle.Standard, "标准材质参数未改写");
				Save(standard, "standard");
				Check(window.Resources["CardBackgroundFillColorDefaultBrush"] is SolidColorBrush { Color.A: > 120 }, "深色卡片有独立阅读底色");
				Save(standard, "dark", window);
				count += await window.CheckSettingsStack(scene, grid, output, lang);
				await CheckPopup(grid, "dark");

				// 从主设置直接打开密码修改框，使用真实控件和私有测试色卡，不输入或加载密码。
				uninterrupted = WatchContinuity();
				password = CreateTestPassword(manager);
				password.ShowActivated = true;
				password.Loaded += (_, _) => ActivateTestWindow(Hwnd(password));
				var modal = Dispatcher.InvokeAsync(() => password.ShowDialog());
				await Wait(() => password.IsVisible, "私有桌面上的密码模态窗口已显示");
				ActivateTestWindow(Hwnd(password));
				var passwordShot = await Live(password, grid, "密码修改窗口打开时两窗都使用标准材质", window);
				CheckExclusions(grid, password);
				await Wait(() => !window.IsActive && passwordShot.Frame.Style == GlassStyle.Standard && window.SettingsMaterialHint.Text == L.SettingsGlassLive,
						"密码框激活后主窗口仍保留实时标准玻璃");
				uninterrupted();
				Save(Shot(window), "password-main", window);
				Save(passwordShot, "password-empty", password);
				password.Close();
				await modal.Task;
				password = null;
				ActivateTestWindow(Hwnd(window));
				await Live(window, grid, "关闭密码修改窗口后主设置继续实时合成");
				uninterrupted();
				password = ShowPassword();
				await Live(password, grid, "重复打开密码框后仍使用已允许的显示器", window);
				manager.GlassCapture.SetAutomatic(false);
				await Wait(() => Idle() && scene.Shots.IsEmpty, "密码框开启时停止取景，两个窗口同时释放");
				Publish(grid);
				await Live(password, grid, "密码框开启时恢复合成源", window);
				settings.PrivacyMode = true;
				service.Refresh();
				await Wait(() => Idle() && scene.Shots.IsEmpty, "密码框开启时隐私回退");
				Check(password.Resources["SettingsPaper"] is SolidColorBrush { Color.A: 255 } && window.Resources["SettingsPaper"] is SolidColorBrush { Color.A: 255 },
						"密码框和主窗同时回退纯色");
				settings.PrivacyMode = false;
				settings.DefaultColor = "#FAFAFA";
				service.Refresh();
				var light = await Live(password, grid, "浅色密码框和主窗口恢复同组玻璃", window);
				Check(password.ThemeMode == ThemeMode.Light && password.CurrentBox.Background is SolidColorBrush { Color.A: 255 }, "密码输入区跟随主题但不透出背景");
				Save(light, "password-light", password);
				password.Close();
				password = null;
				ActivateTestWindow(Hwnd(window));
				await Live(window, grid, "关闭浅色密码框后主窗口持续取景");
				await Dispatcher.Yield(DispatcherPriority.ApplicationIdle);
				Check(window.ThemeMode == ThemeMode.Light && window.Resources["CardBackgroundFillColorDefaultBrush"] is not SolidColorBrush { Color.A: 150 },
						"切回浅色恢复 Fluent 卡片");
				Save(standard, "light", window);
				await CheckPopup(grid, "light");
				window.FenceLockMethodBox.IsDropDownOpen = true;
				await Wait(() => scene.Shots.Count == 2, "重复打开下拉框时仍有两扇玻璃窗口");
				var menu = scene.Shots.Values.Single(s => s.Frame.Fence != Hwnd(window)).Frame;
				manager.GlassCapture.SetAutomatic(false);
				await Wait(() => scene.Shots.IsEmpty && Idle(), "展开时停止取景，弹层与主窗均撤下实时画面");
				Publish(grid);
				await Wait(() => scene.Shots.Count == 2 && scene.Shots.ContainsKey(menu.Backdrop), "恢复取景时仍复用下拉框的背板");
				window.Close();
				await Wait(() => !IsWindow(menu.Backdrop) && !IsWindow(menu.PreviewBase), "列表展开期间关闭主窗不残留背景");
				await Wait(() => Idle() && scene.Shots.IsEmpty, "关闭活动窗口后释放全部取景资源");
				Check(manager.Glass.Status == GlassFeedStatus.PreviewReady && manager.Glass.Presents == 0 && !manager.Glass.Pending
						&& !settings.GlassAutoCapture, "全程上游只待机，未启动分区渲染和自动取景");
				return count;
			}
			finally
			{
				manager.Glass.Stop();
				service.StopCapture();
				password?.Close();
				child?.Close();
				if (window.IsVisible)
				{
					window.Close();
				}
			}
		}
	}
}
