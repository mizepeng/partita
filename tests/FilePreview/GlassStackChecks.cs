using System.Diagnostics;
using System.Reflection;
using System.Runtime.InteropServices;
using System.Windows;
using System.Windows.Interop;
using System.Windows.Media;
using System.Windows.Media.Imaging;
using MyDesktop.Models;
using MyDesktop.Native;
using MyDesktop.Services;
using MyDesktop.Views;

namespace MyDesktop.Native
{
	// 只在测试构建里存在，全部由渲染线程调用。
	internal sealed unsafe partial class GlassDevice
	{
		readonly Dictionary<GlassImage, nint> _scenes = new(ReferenceEqualityComparer.Instance);

		// 合成底图代替取景纹理。单独持有一份引用，不受每轮回收静态纹理影响。
		internal void BindScene(GlassImage image)
		{
			if (!_scenes.ContainsKey(image))
			{
				nint view = Texture(image);
				Marshal.AddRef(view);
				_scenes.Add(image, view);
				_displays[image] = (view, false);
			}
		}

		internal void UnbindScenes()
		{
			foreach (var (image, view) in _scenes)
			{
				_displays.Remove(image);
				Marshal.Release(view);
			}
			_scenes.Clear();
		}

		internal byte[] ReadShown(Surface surface, int width, int height)
		{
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

namespace MyDesktop.Tests
{
	internal static partial class PreviewTests
	{
		[DllImport("kernel32.dll")]
		static extern nint GetCurrentThread();

		[DllImport("kernel32.dll")]
		static extern bool QueryThreadCycleTime(nint thread, out ulong cycles);

		sealed record StackShot(GlassBackdrop Window, GlassFrame Frame, long Time, long Bytes, byte[]? Pixels);

		// 界面线程摆好窗口次序和底图，渲染线程读取。绘制全部走正式的渲染循环和可见性检查，不读取屏幕。
		sealed class StackScene
		{
			public readonly Lock Gate = new();
			public GlassDevice? Device;
			public GlassImage Screen = null!;
			public GlassImage[] Others = [];
			// 由上到下，每个分区先前景后背板。
			public nint[] Order = [];
			public (RECT Area, nint Above)? App;
			public bool Hold, Refresh, Read = true;
			public int Ticks;
			public ulong Cycles;
			public readonly List<StackShot> Shots = [];

			public void Record(GlassBackdrop window, GlassDevice.Surface surface, GlassFrame frame)
			{
				var pixels = Read ? Device!.ReadShown(surface, frame.Width, frame.Height) : null;
				lock (Gate)
				{
					Shots.Add(new(window, frame, surface.PresentedAt, surface.StackBytes, pixels));
				}
			}
		}

		sealed class StackFeed(GlassDevice device, StackScene scene, int index) : IGlassDisplayFeed
		{
			readonly GlassOcclusion _view = new();
			GlassSource? _source;
			long _clock = 100;
			bool _hold;

			public GlassCoverage Coverage { get; private set; }
			public GlassFeedStatus Status { get; private set; }
			public GlassCaptureStage Stage => GlassCaptureStage.Frame;
			public bool BorderRequired => false;
			public GlassImage? Image { get; private set; }
			public nint[] ContentWindows { private get; set; } = [];
			public int FrameInterval { private get; set; }
			// 悬停展开分支会给取景通道加上这个成员。
			public nint FloatingWindow { private get; set; }

			public void Prepare(GlassSource source)
			{
			}

			public bool? Tick(GlassSource source, IEnumerable<GlassFrame> frames, Func<bool> layoutChanged, bool moved)
			{
				lock (scene.Gate)
				{
					scene.Device = device;
					var screen = index == 0 ? scene.Screen : scene.Others[index - 1];
					bool fresh = scene.Refresh || !ReferenceEquals(Image, screen);
					scene.Refresh = false;
					Image = screen;
					device.BindScene(screen);
					_source = source;
					_hold = scene.Hold;
					_view.Begin(source, frames);
					foreach (var window in scene.Order)
					{
						if (scene.App is { } app && app.Above == window)
						{
							_view.Obstacle(1, 77, app.Area, false, false);
						}
						_view.OwnWindow(window, true);
					}
					_view.Complete(true);
					_clock += 10;
					Coverage = _view.Finish(true, _clock, _clock + 5);
					Status = _hold ? GlassFeedStatus.Starting : GlassFeedStatus.Running;
					scene.Ticks++;
					QueryThreadCycleTime(GetCurrentThread(), out scene.Cycles);
					return fresh;
				}
			}

			public GlassLayers? Layers(GlassSource source, nint fence, GlassLayers? previous) =>
					_hold ? null : _view.Layers(source, fence, _clock + 5, previous);
			public RECT[]? Regions(nint fence) => _view.Regions(fence);
			public bool Allows(in GlassFrame frame) => !_hold && _view.Allows(frame.Fence, _clock + 5);

			public bool CanKeepPresentation(in GlassFrame previous, in GlassFrame next)
			{
				if (_hold && previous.Panels != null)
				{
					foreach (var panel in previous.Panels)
					{
						if (ReferenceEquals(panel.Image, Image))
						{
							return _view.CanKeepPresentation(_source!, previous with { LiveAreas = panel.Areas }, next, _clock + 5, 10);
						}
					}
				}
				return false;
			}

			public void Dispose()
			{
				device.UnbindScenes();
				_view.Reset();
				Image = null;
				Status = GlassFeedStatus.Off;
			}
		}

		static GlassImage StackScreen(int left, int top, int width, int height)
		{
			var pixels = new byte[width * height * 4];
			for (int y = 0; y < height; y++)
			{
				for (int x = 0; x < width; x++)
				{
					int i = (y * width + x) * 4;
					bool line = (x + y) / 9 % 4 == 0;
					pixels[i] = (byte)(line ? 230 : 60 + x * 90 / width);
					pixels[i + 1] = (byte)(line ? 215 : 90 + y * 80 / height);
					pixels[i + 2] = (byte)(line ? 200 : 120);
					pixels[i + 3] = 255;
				}
			}
			return new(left, top, width, height, pixels);
		}

		// 把某层画面直接画进底图。上层再对它做普通折射，就是真实叠放应有的结果。
		static GlassImage Flatten(GlassImage screen, byte[] pixels, RECT area, float opacity = 1)
		{
			var result = screen with { Pixels = (byte[])screen.Pixels.Clone() };
			for (int y = Math.Max(area.Top, screen.Top); y < Math.Min(area.Bottom, screen.Top + screen.Height); y++)
			{
				for (int x = Math.Max(area.Left, screen.Left); x < Math.Min(area.Right, screen.Left + screen.Width); x++)
				{
					int from = ((y - area.Top) * area.Width + x - area.Left) * 4, to = ((y - screen.Top) * screen.Width + x - screen.Left) * 4;
					float rest = 1 - pixels[from + 3] / 255f * opacity;
					for (int c = 0; c < 3; c++)
					{
						result.Pixels[to + c] = (byte)Math.Clamp(MathF.Round(pixels[from + c] * opacity + result.Pixels[to + c] * rest), 0, 255);
					}
				}
			}
			return result;
		}

		static RECT Whole(GlassFrame f) => new(f.Left, f.Top, f.Left + f.Width, f.Top + f.Height);

		static int Gap(byte[] a, byte[] b)
		{
			int max = a.Length == b.Length ? 0 : 255;
			for (int i = 0; i < a.Length && max < 255; i++)
			{
				max = Math.Max(max, Math.Abs(a[i] - b[i]));
			}
			return max;
		}

		// 用真实分区窗口核对界面线程画出的前景：几个下层互相重叠时各占一格、都画完整，下层移动途中也能画。
		static async Task StackForegroundTest(string report)
		{
			if (SystemParameters.HighContrast)
			{
				return;
			}
			const BindingFlags Private = BindingFlags.NonPublic | BindingFlags.Instance;
			var settings = new AppSettings { GlassAutoCapture = false, GlassQuality = GlassQuality.Standard with { FollowTransparency = false } };
			var manager = new FenceManager(settings);
			var windows = (List<FenceWindow>)manager.Windows;
			var icon = BitmapSource.Create(32, 32, 96, 96, PixelFormats.Pbgra32, null, Enumerable.Repeat(unchecked((int)0xff32cfec), 32 * 32).ToArray(), 128);
			icon.Freeze();
			FenceWindow Open(int x, int y)
			{
				var model = new FenceSettings { Title = "Stack", X = x, Y = y, Width = 220, Height = 170, Effect = BackgroundEffect.LiquidGlass, View = FenceView.Icons };
				var window = new FenceWindow(manager, model) { ShowActivated = false };
				windows.Add(window);
				new WindowInteropHelper(window).EnsureHandle();
				window.UpdateTitle();
				window.ApplyFonts();
				window.ApplyAppearance();
				window.ApplyViewMode();
				window.ApplyBounds();
				for (int index = 0; index < 4; index++)
				{
					string path = Local($"stack-{index}.txt");
					File.WriteAllText(path, "fixture");
					var item = FenceItem.Create(new FileInfo(path));
					item.Icon = icon;
					((IList<FenceItem>)window.Items).Add(item);
				}
				window.Show();
				return window;
			}
			try
			{
				var bottom = Open(200, 200);
				var middle = Open(240, 236);
				var top = Open(260, 250);
				await Task.Delay(300);
				RECT Visible(FenceWindow window)
				{
					var rect = (RECT)typeof(FenceWindow).GetField("_glassRect", Private)!.GetValue(window)!;
					return rect.Inflate(-Convert.ToInt32(typeof(FenceWindow).GetField("_glassPadding", Private)!.GetValue(window)));
				}
				var source = new GlassSource(601, true, 0, 0, 1920, 1080, 0, false);
				GlassOverlay? Paint(params GlassSlice[] slices)
				{
					typeof(FenceWindow).GetField("_overlay", Private)!.SetValue(top, null);
					return (GlassOverlay?)typeof(FenceWindow).GetMethod("PaintForeground", Private)!.Invoke(top, [new GlassLayers(source, top.Handle, slices)]);
				}
				var a = Visible(bottom);
				var b = Visible(middle);
				var low = Paint(new GlassSlice(bottom.Handle, a, a));
				var mid = Paint(new GlassSlice(middle.Handle, b, b));
				var both = Paint(new GlassSlice(bottom.Handle, a, a), new GlassSlice(middle.Handle, b, b));
				Check(low != null && mid != null && both != null && both.Image.Width == both.Area.Width && both.Image.Height == both.Area.Height, "三层前景可绘制");
				// 图中属于第 slice 个下层的一格，与单独画它时逐像素比较。
				static (int Painted, int Wrong) Compare(GlassOverlay all, int slice, GlassOverlay single)
				{
					int painted = 0, wrong = 0;
					var patch = all.Patches[slice];
					for (int y = 0; y < single.Area.Height; y++)
					{
						for (int x = 0; x < single.Area.Width; x++)
						{
							int expected = BitConverter.ToInt32(single.Image.Pixels, (y * single.Area.Width + x) * 4);
							int cx = patch.Area.Left - patch.X - all.Area.Left + x, cy = patch.Area.Top - patch.Y - all.Area.Top + y;
							painted += expected != 0 ? 1 : 0;
							wrong += BitConverter.ToInt32(all.Image.Pixels, (cy * all.Area.Width + cx) * 4) != expected ? 1 : 0;
						}
					}
					return (painted, wrong);
				}
				var under = Compare(both!, 0, low!);
				var over = Compare(both!, 1, mid!);
				Check(under.Painted > 100 && under.Wrong == 0 && over.Painted > 100 && over.Wrong == 0,
						$"互相重叠的两个下层都画完整，{under.Painted}、{over.Painted} 像素，不符 {under.Wrong}、{over.Wrong}");
				// 同一分区被切成几块时保持相对位置，各分区的格子互不重叠。
				var pieces = new GlassSlice[] { new(1, new(0, 0, 90, 20), new(0, 0, 90, 60)), new(1, new(0, 20, 30, 60), new(0, 0, 90, 60)), new(2, new(50, 10, 120, 70), new(50, 10, 120, 70)) };
				var (packed, parts) = GlassStackPlan.Pack(pieces);
				var spots = parts.Select(q => q.Area.Offset(-q.X, -q.Y)).ToArray();
				Check(spots[0].Left == spots[1].Left && spots[0].Bottom == spots[1].Top && !spots[2].IntersectsWith(spots[0]) && !spots[2].IntersectsWith(spots[1])
						&& spots.All(q => q.Left >= packed.Left && q.Top >= packed.Top && q.Right <= packed.Right && q.Bottom <= packed.Bottom), "前景图的格子互不重叠，也不越界");
				var stale = a.Offset(-12, -7);
				var moving = Paint(new GlassSlice(bottom.Handle, stale, stale));
				Check(moving != null && moving.Area.Equals(stale) && moving.Image.Pixels.AsSpan().SequenceEqual(low!.Image.Pixels), "名单落后于下层移动时仍画出同一块内容");
				var grown = new RECT(a.Left, a.Top, a.Right, a.Bottom + 20);
				Check(Paint(new GlassSlice(bottom.Handle, grown, grown)) == null, "下层大小与名单不符时不重画，由渲染线程沿用");
				File.AppendAllText(report, $"stacked glass foreground OK under={under.Painted} over={over.Painted}\n");
			}
			finally
			{
				foreach (var window in windows.ToArray())
				{
					windows.Remove(window);
					window.CloseForReal();
				}
			}
		}

		static async Task GlassStackTest(string report)
		{
			var scene = new StackScene { Screen = StackScreen(0, 0, 900, 700) };
			var screens = new List<GlassSource>();
			var renderer = new GlassRenderer
			{
				CreateFeed = gpu => new GlassDisplaySet(source => new StackFeed(gpu, scene, Math.Max(0, screens.FindIndex(s => s.Handle == source.Handle))), null),
				Presented = scene.Record,
			};
			using var low = new GlassBackdrop(renderer, () => { });
			using var mid = new GlassBackdrop(renderer, () => { });
			using var top = new GlassBackdrop(renderer, () => { });
			var quality = GlassQuality.Standard with { Fps = 240 };
			var style = GlassStyle.Standard with { Tint = 40, TintHue = 205 };
			GlassFrame Frame(GlassBackdrop window, nint fence, int x, int y, int width, int height, GlassStyle look) =>
					new(x - 20, y - 20, width + 40, height + 40, 14, 1, look.Refraction * 0.01f, look.Softness, look.Dispersion * 0.01f, look.Shine * 0.01f, 0, 0, 0, [])
					{
						Margin = 20, Style = look, Quality = quality, Fence = fence, Backdrop = window.Handle,
					};
			var lower = Frame(low, 9001, 100, 100, 260, 200, style);
			var middle = Frame(mid, 9002, 220, 170, 300, 240, GlassStyle.Presets[1]);
			var upper = Frame(top, 9003, 300, 230, 260, 260, GlassStyle.Presets[1]);

			StackShot Last(GlassBackdrop window)
			{
				lock (scene.Gate)
				{
					return scene.Shots.Last(s => s.Window == window);
				}
			}
			List<StackShot> Take()
			{
				lock (scene.Gate)
				{
					var result = scene.Shots.ToList();
					scene.Shots.Clear();
					return result;
				}
			}
			void Change(Action change)
			{
				lock (scene.Gate)
				{
					change();
				}
			}
			// 连续几轮都没有新画面才算画完。
			async Task Settle(string name)
			{
				var timer = Stopwatch.StartNew();
				(int Ticks, int Shots) mark = (-1, -1);
				while (timer.ElapsedMilliseconds < 5000)
				{
					lock (scene.Gate)
					{
						if (scene.Shots.Count != mark.Shots)
						{
							mark = (scene.Ticks, scene.Shots.Count);
						}
						else if (scene.Ticks >= mark.Ticks + 12)
						{
							return;
						}
					}
					await Task.Delay(4);
				}
				Check(false, "渲染未稳定：" + name);
			}
			// 上层单独对着已经画好的底图折射一次，得到标准答案。
			async Task<byte[]> Alone(GlassBackdrop window, GlassFrame frame, GlassImage screen, GlassBackdrop[] hidden)
			{
				var before = scene.Screen;
				var order = scene.Order;
				Change(() =>
				{
					scene.Screen = screen;
					scene.Order = [frame.Fence, window.Handle];
				});
				foreach (var other in hidden)
				{
					renderer.Remove(other);
				}
				renderer.Submit(window, frame with { Overlay = null });
				await Settle("标准答案");
				var result = Last(window);
				Check(result.Frame.Layers == null && result.Bytes == 0, "下层隐藏后上层恢复单独绘制，并释放合成纹理");
				Change(() =>
				{
					scene.Screen = before;
					scene.Order = order;
				});
				return result.Pixels!;
			}

			Change(() => scene.Order = [middle.Fence, mid.Handle, lower.Fence, low.Handle]);
			// 先提交上层。绘制次序应由叠放关系决定，不随提交先后变化。
			renderer.Submit(mid, middle);
			renderer.Submit(low, lower);
			screens.Add(new GlassSource(501, true, 0, 0, 900, 700, 0, false) { Borderless = true });
			renderer.SelectDisplays([.. screens], allowPreview: true);
			await Settle("首次重叠");
			var below = Last(low);
			var stacked = Last(mid);
			Check(stacked.Frame.Layers is { Slices: [{ Window: 9001 }] } && stacked.Bytes > 0 && stacked.Time > below.Time, "上层在下层之后绘制");
			Check(below.Frame.Layers == null && below.Bytes == 0, "最下层不合成");
			var alone = await Alone(mid, middle, scene.Screen, [low]);
			var truth = await Alone(mid, middle, Flatten(scene.Screen, below.Pixels!, Whole(lower)), [low]);
			int error = Gap(stacked.Pixels!, truth), missing = Gap(alone, truth);
			Check(missing > 60 && error <= 3, $"渲染循环里上层透出下层，与直接叠放相差 {error}，不透出时相差 {missing}");
			renderer.Submit(low, lower);
			await Settle("恢复重叠");
			Check(Gap(Last(mid).Pixels!, stacked.Pixels!) <= 1, "下层重新显示后上层恢复");

			// 静止时两层都不再重画。
			Take();
			await Task.Delay(120);
			Check(Take().Count == 0, "静止重叠时没有多余绘制");

			// 下层连续变化，上层跟随但不超过限频，停下后收敛到最后一帧。
			Change(() => scene.Read = false);
			var clock = Stopwatch.StartNew();
			while (clock.ElapsedMilliseconds < 600)
			{
				renderer.Submit(low, lower with { Hover = 1, PointerX = 30 + clock.ElapsedMilliseconds % 200, PointerY = 90 });
				await Task.Delay(1);
			}
			var followed = Take();
			var ups = followed.Where(s => s.Window == mid).Select(s => s.Time).ToArray();
			int downs = followed.Count(s => s.Window == low);
			double shortest = ups.Zip(ups.Skip(1), (a, b) => Stopwatch.GetElapsedTime(a, b).TotalMilliseconds).DefaultIfEmpty(999).Min();
			Check(ups.Length >= 15 && ups.Length <= 42 && shortest >= GlassStackPlan.FollowInterval - 1,
					$"下层变化时上层跟随并限频：下层 {downs} 次，上层 {ups.Length} 次，最短间隔 {shortest:F1} ms");
			File.AppendAllText(report, $"上层与直接叠放相差 {error}（不透出时 {missing}），跟随下层 {downs} 次变化重画 {ups.Length} 次，最短间隔 {shortest:F1} ms\n");
			Change(() => scene.Read = true);
			var lit = lower with { Hover = 1, PointerX = 160, PointerY = 110 };
			renderer.Submit(low, lit);
			await Settle("下层停下");
			var follow = Last(mid).Pixels!;
			truth = await Alone(mid, middle, Flatten(scene.Screen, Last(low).Pixels!, Whole(lower)), [low]);
			Check(Gap(follow, truth) <= 3 && Gap(follow, stacked.Pixels!) > 3, $"停下后上层显示下层最后一帧，相差 {Gap(follow, truth)}");
			renderer.Submit(low, lower);
			await Settle("下层复原");
			long quiet = Last(low).Time;
			Take();

			// 上层自己的动效不受限频影响，也不会带着下层重画。
			for (int i = 0; i < 20; i++)
			{
				renderer.Submit(mid, middle with { Hover = 1, PointerX = 40 + i * 6, PointerY = 90 });
				await Task.Delay(8);
			}
			renderer.Submit(mid, middle);
			await Settle("上层动效");
			Check(Take().All(s => s.Window == mid), "上层变化时下层不重画");

			// 淡入淡出只改变背板的整体透明度，下层自己不重画。
			low.Show(lower.Bounds, 102);
			await Settle("下层半透明");
			var faded = Take();
			Check(faded.Count > 0 && faded.All(s => s.Window == mid), "下层淡出时只重画上层");
			truth = await Alone(mid, middle, Flatten(scene.Screen, below.Pixels!, Whole(lower), 0.4f), [low]);
			Check(Gap(faded[^1].Pixels!, truth) <= 3, $"淡出按背板透明度减弱，相差 {Gap(faded[^1].Pixels!, truth)}");
			low.Show(lower.Bounds, 0);
			renderer.Submit(low, lower);
			await Settle("下层全透明");
			Check(Gap(Last(mid).Pixels!, alone) <= 1, "完全淡出后没有残影");
			low.Show(lower.Bounds, 255);
			await Settle("下层恢复不透明");
			Check(Gap(Last(mid).Pixels!, stacked.Pixels!) <= 1, "淡入完成后恢复");

			await StackMotion();
			await StackHold();
			await StackThree();
			await StackDisplays();
			await StackCost();

			// 撤销取景（隐私模式、密码锁和用户停止都走这里）后，上层立即去掉下层画面和前景。
			renderer.Submit(mid, middle);
			renderer.Submit(low, lower);
			await Settle("撤销之前");
			Check(Last(mid).Bytes > 0, "撤销之前正在合成");
			Take();
			renderer.Stop();
			var wait = Stopwatch.StartNew();
			while (wait.ElapsedMilliseconds < 3000 && !Shown(mid, s => s.Frame.SuppressLive))
			{
				await Task.Delay(4);
			}
			var stopped = Last(mid);
			Check(stopped.Frame is { SuppressLive: true, Layers: null, Overlay: null } && stopped.Bytes == 0, "撤销取景后不再透出下层");
			foreach (var window in new[] { low, mid, top })
			{
				renderer.Remove(window);
			}
			File.AppendAllText(report, "stacked glass order, follow, fade, motion, hold, layers, displays and revocation OK\n");

			bool Shown(GlassBackdrop window, Func<StackShot, bool> match)
			{
				lock (scene.Gate)
				{
					return scene.Shots.Any(s => s.Window == window && match(s));
				}
			}

			GlassOverlay Label(GlassLayers layers)
			{
				var area = layers.Slices[0].Area;
				var pixels = new byte[area.Width * area.Height * 4];
				for (int y = 0; y < area.Height; y++)
				{
					for (int x = 0; x < area.Width; x++)
					{
						// 相当于几行文字，锚定在下层分区的左上角。
						if (y % 30 is > 10 and < 18 && x % 14 < 8)
						{
							pixels.AsSpan((y * area.Width + x) * 4, 4).Fill(255);
						}
					}
				}
				return new GlassOverlay(layers, area, new GlassImage(area.Left, area.Top, area.Width, area.Height, pixels), [new(0, area, 0, 0)]);
			}

			async Task StackMotion()
			{
				// 界面线程按公布的名单交来前景，此后不再重画。移动和展开期间全靠渲染线程沿用。
				var overlay = Label(mid.Layers!);
				renderer.Submit(mid, middle with { Overlay = overlay });
				await Settle("带前景");
				var text = overlay.Image.Pixels;
				truth = await Alone(mid, middle, Flatten(Flatten(scene.Screen, below.Pixels!, Whole(lower)), text, overlay.Area), [low]);
				renderer.Submit(mid, middle with { Overlay = overlay });
				renderer.Submit(low, lower);
				await Settle("恢复前景");
				Check(Gap(Last(mid).Pixels!, truth) <= 3, $"前景叠在下层玻璃之上，相差 {Gap(Last(mid).Pixels!, truth)}");
				Take();
				var moved = lower;
				for (int i = 1; i <= 30; i++)
				{
					moved = lower with { Left = lower.Left + i * 2, Top = lower.Top + i };
					renderer.Submit(low, moved);
					await Task.Delay(7);
				}
				await Settle("拖动下层");
				var drag = Take();
				Check(Consistent(drag), "拖动下层时上层每一帧都与下层同位置，图标和文字不消失");
				var final = drag.Last(s => s.Window == mid).Pixels!;
				truth = await Alone(mid, middle, Flatten(Flatten(scene.Screen, drag.Last(s => s.Window == low).Pixels!, Whole(moved)), text,
						overlay.Area.Offset(60, 30)), [low]);
				Check(Gap(final, truth) <= 3, $"拖动结束后没有残影，相差 {Gap(final, truth)}");

				// 展开和收起，内容留在原位，只多出或少掉一段。
				renderer.Submit(low, lower);
				renderer.Submit(mid, middle with { Overlay = overlay });
				await Settle("展开之前");
				Take();
				GlassFrame rolled = lower;
				foreach (int step in Enumerable.Range(1, 40))
				{
					rolled = lower with { Height = lower.Height - (step <= 20 ? step * 3 : 120 - step * 3) };
					renderer.Submit(low, rolled);
					await Task.Delay(7);
				}
				await Settle("展开之后");
				var roll = Take();
				Check(Consistent(roll) && roll.Count(s => s.Window == mid) > 8, "下层收起再展开时图标和文字不闪烁");
				Check(Gap(roll.Last(s => s.Window == mid).Pixels!, await With(overlay)) <= 3, "展开结束后恢复原样");

				// 上层移动只改变取样位置，前景不变。
				Take();
				for (int i = 1; i <= 20; i++)
				{
					renderer.Submit(mid, middle with { Left = middle.Left - i * 2, Overlay = overlay });
					await Task.Delay(7);
				}
				await Settle("拖动上层");
				Check(Consistent(Take()), "拖动上层时下层玻璃和前景都不消失");

				// 界面线程明确撤下前景时最多再沿用片刻。
				renderer.Submit(mid, middle);
				await Task.Delay(520);
				await Settle("前景过期");
				Check(Last(mid).Frame.Overlay == null && Gap(Last(mid).Pixels!, stacked.Pixels!) <= 1, "撤下的前景不会一直留着");

				// 移到别处后不再合成。
				renderer.Submit(low, lower with { Left = 560, Top = 440 });
				await Settle("移开下层");
				Check(Last(mid) is { Bytes: 0, Frame.Layers: null } && Gap(Last(mid).Pixels!, alone) <= 1, "移开后没有残影，也不占用合成显存");
				renderer.Submit(low, lower);
				await Settle("移回下层");

				// 夹在中间的应用挡住下层的一部分。
				Change(() => scene.App = (new RECT(230, 180, 300, 260), lower.Fence));
				await Settle("中间有应用");
				var cut = Last(mid);
				int at = ((220 - middle.Top) * middle.Width + 265 - middle.Left) * 4, open = ((280 - middle.Top) * middle.Width + 330 - middle.Left) * 4;
				Check(Math.Abs(cut.Pixels![at + 2] - alone[at + 2]) <= 1 && Math.Abs(cut.Pixels[open + 2] - stacked.Pixels![open + 2]) <= 1,
						"被应用挡住的下层不透出，其余部分照常");
				Change(() => scene.App = null);
				await Settle("应用移开");

				async Task<byte[]> With(GlassOverlay foreground)
				{
					var result = await Alone(mid, middle, Flatten(Flatten(scene.Screen, below.Pixels!, Whole(lower)), foreground.Image.Pixels, foreground.Area), [low]);
					renderer.Submit(mid, middle with { Overlay = foreground });
					renderer.Submit(low, lower);
					await Settle("恢复前景");
					return result;
				}
			}

			// 上层每次呈现时，下层都已在同一轮画到名单里的位置，前景也在。
			bool Consistent(List<StackShot> shots)
			{
				RECT? at = null;
				foreach (var shot in shots)
				{
					if (shot.Window == low)
					{
						at = shot.Frame.Bounds;
					}
					else if (shot.Frame is not { Layers: { } layers, Overlay: not null } || shot.Bytes == 0
							|| at is { } bounds && layers.Slices.Any(s => s.Window == lower.Fence && !s.Bounds.Equals(bounds)))
					{
						return false;
					}
				}
				return true;
			}

			async Task StackHold()
			{
				// 等待新取景帧期间，没有变化的重叠画面整组保留。
				await Settle("保留之前");
				Take();
				Change(() => scene.Hold = true);
				renderer.Submit(low, lower with { Hover = 1, PointerX = 60, PointerY = 60 });
				await Task.Delay(80);
				Check(Take().Count == 0, "等待新取景帧时保留两层画面");
				// 下层移动后不能再保留，上层也要一起去掉旧的下层。
				renderer.Submit(low, lower with { Left = lower.Left + 40 });
				await Settle("保留期间移动下层");
				var broken = Take();
				Check(broken.Any(s => s.Window == low && s.Frame.SuppressLive) && broken.Last(s => s.Window == mid) is { Bytes: 0, Frame: { SuppressLive: true, Layers: null } },
						"保留期间下层移动，上层不留下旧位置的残影");
				Change(() => scene.Hold = false);
				renderer.Submit(low, lower);
				await Settle("恢复取景");
				Check(Gap(Last(mid).Pixels!, stacked.Pixels!) <= 1, "取景恢复后重新合成");
			}

			async Task StackThree()
			{
				Change(() => scene.Order = [upper.Fence, top.Handle, middle.Fence, mid.Handle, lower.Fence, low.Handle]);
				renderer.Submit(top, upper);
				await Settle("三层");
				var shot = Last(top);
				Check(shot.Frame.Layers is { Slices: [{ Window: 9001 }, { Window: 9002 }] } && Gap(Last(mid).Pixels!, stacked.Pixels!) <= 1, "三层由下到上列出");
				var flat = Flatten(Flatten(scene.Screen, below.Pixels!, Whole(lower)), stacked.Pixels!, Whole(middle));
				truth = await Alone(top, upper, flat, [low, mid]);
				Check(Gap(shot.Pixels!, truth) <= 3, $"三层依次透出，相差 {Gap(shot.Pixels!, truth)}");
				renderer.Submit(low, lower);
				renderer.Submit(mid, middle);
				await Settle("三层恢复");
				Take();
				renderer.Submit(low, lit);
				await Settle("最下层变化");
				var chain = Take();
				Check(chain.Any(s => s.Window == mid) && chain.Last().Window == top, "最下层变化逐层传到最上层");
				renderer.Submit(low, lower);
				await Settle("最下层复原");
				await StackCrossing();
				// 内容和位置都没变，调换层级后画出的每一帧都应与最终画面一致。先画上层会把它自己的旧画面叠进来，出现重影。
				async Task Swap(string name, params nint[] order)
				{
					Take();
					Change(() => scene.Order = order);
					await Settle(name);
					List<StackShot> shots;
					lock (scene.Gate)
					{
						shots = scene.Shots.ToList();
					}
					int worst = shots.GroupBy(s => s.Window).Max(g => g.Max(s => Gap(s.Pixels!, g.Last().Pixels!)));
					Check(shots.Count > 0 && worst <= 1, $"{name}途中没有重影，相差 {worst}");
				}
				// 调换上下次序后，原来的下层改为透出原来的上层。
				await Swap("调换层级", lower.Fence, low.Handle, upper.Fence, top.Handle, middle.Fence, mid.Handle);
				Check(Last(mid) is { Bytes: 0, Frame.Layers: null } && Last(low) is { Bytes: > 0, Frame.Layers.Slices.Length: 2 }, "层级调换后重新安排绘制次序");
				await Swap("中间一层置顶", upper.Fence, top.Handle, lower.Fence, low.Handle, middle.Fence, mid.Handle);
				await Swap("最下层置顶", middle.Fence, mid.Handle, upper.Fence, top.Handle, lower.Fence, low.Handle);
				renderer.Remove(top);
				await Settle("撤下一层");
				// 两个分区轮流置顶，登记次序不能影响结果。
				await Swap("下层置顶", lower.Fence, low.Handle, middle.Fence, mid.Handle);
				await Swap("恢复两层", middle.Fence, mid.Handle, lower.Fence, low.Handle);
				Check(Gap(Last(mid).Pixels!, stacked.Pixels!) <= 1, "恢复层级后画面一致");
			}

			// 下面两层互相重叠。压住的层数变化或其中一层移动后界面线程不再重画，全靠渲染线程沿用原来的前景。
			async Task StackCrossing()
			{
				// 每层的文字锚定在自己的左上角，各占一格，与界面线程的画法一致。
				GlassOverlay Labels(GlassLayers layers)
				{
					var (area, patches) = GlassStackPlan.Pack(layers.Slices);
					var pixels = new byte[area.Width * area.Height * 4];
					foreach (var patch in patches)
					{
						var slice = layers.Slices[patch.Slice];
						for (int y = slice.Area.Top; y < slice.Area.Bottom; y++)
						{
							for (int x = slice.Area.Left; x < slice.Area.Right; x++)
							{
								int u = x - slice.Bounds.Left, v = y - slice.Bounds.Top;
								bool ink = slice.Window == lower.Fence ? v % 30 is > 10 and < 18 && u % 14 < 8 : u % 26 is > 8 and < 15 && v % 18 < 11;
								pixels.AsSpan(((y - patch.Y - area.Top) * area.Width + x - patch.X - area.Left) * 4, 4).Fill(ink ? (byte)255 : (byte)0);
							}
						}
					}
					return new GlassOverlay(layers, area, new GlassImage(area.Left, area.Top, area.Width, area.Height, pixels), patches);
				}
				// 标准答案按真实叠放顺序逐层画好再折射一次。
				async Task<byte[]> Truth(GlassFrame front, GlassFrame between, byte[] glass, bool labelled)
				{
					var source = new GlassSource(1, true, 0, 0, 900, 700, 0, false);
					var bottom = Labels(new(source, front.Fence, [new(lower.Fence, lower.Bounds, lower.Bounds)]));
					var flat = Flatten(Flatten(scene.Screen, below.Pixels!, Whole(lower)), bottom.Image.Pixels, bottom.Area);
					flat = Flatten(flat, glass, Whole(between));
					if (labelled)
					{
						var middleText = Labels(new(source, front.Fence, [new(between.Fence, between.Bounds, between.Bounds)]));
						flat = Flatten(flat, middleText.Image.Pixels, middleText.Area);
					}
					var result = await Alone(top, front, flat, [low, mid]);
					renderer.Submit(low, lower);
					renderer.Submit(mid, between);
					return result;
				}
				bool Whole3(List<StackShot> shots) => shots.Any(s => s.Window == top) && shots.Where(s => s.Window == top).All(s => s.Frame is { Layers: not null, Overlay: not null });

				// 上层先只压住最下面一层，展开后同时压住两层，再收起。
				var rolled = upper with { Left = 100, Top = 86, Width = 260, Height = 80 };
				var open = rolled with { Height = 230 };
				renderer.Submit(top, rolled);
				await Settle("只压住一层");
				Check(top.Layers is { Slices: [{ Window: 9001 }] }, "收起时只压住最下层");
				var single = Labels(top.Layers!);
				renderer.Submit(top, rolled with { Overlay = single });
				await Settle("收起时的前景");
				var closed = Last(top).Pixels!;
				Take();
				for (int height = 80; height <= 230; height += 6)
				{
					renderer.Submit(top, open with { Height = height, Overlay = single });
					await Task.Delay(7);
				}
				renderer.Submit(top, open with { Overlay = single });
				await Settle("展开压住两层");
				var opening = Take();
				var shown = opening.Last(s => s.Window == top);
				Check(shown.Frame.Layers is { Slices: [{ Window: 9001 }, { Window: 9002 }] } && Whole3(opening), "展开后多压住一层，原有的图标和文字不消失");
				truth = await Truth(open, middle, stacked.Pixels!, false);
				Check(Gap(shown.Pixels!, truth) <= 3, $"新压住的一层下面不重复画，相差 {Gap(shown.Pixels!, truth)}");
				renderer.Submit(top, open with { Overlay = single });
				await Settle("恢复展开");
				var both = Labels(top.Layers!);
				renderer.Submit(top, open with { Overlay = both });
				await Settle("展开后的前景");
				Take();
				for (int height = 230; height >= 80; height -= 6)
				{
					renderer.Submit(top, open with { Height = height, Overlay = both });
					await Task.Delay(7);
				}
				renderer.Submit(top, rolled with { Overlay = both });
				await Settle("收起只压住一层");
				var closing = Take();
				shown = closing.Last(s => s.Window == top);
				Check(Whole3(closing) && Gap(shown.Pixels!, closed) <= 3, $"收起后少压住一层，图标和文字不消失也没有残影，相差 {Gap(shown.Pixels!, closed)}");

				// 中间一层移动时，它的图标跟着走，让开的地方立刻露出最下层的图标。
				renderer.Submit(top, upper);
				await Settle("回到三层");
				both = Labels(top.Layers!);
				renderer.Submit(top, upper with { Overlay = both });
				await Settle("三层前景");
				Take();
				var moved = middle;
				for (int i = 1; i <= 20; i++)
				{
					moved = middle with { Left = middle.Left + i, Top = middle.Top + i * 2 };
					renderer.Submit(mid, moved);
					await Task.Delay(7);
				}
				await Settle("移动中间层");
				var drag = Take();
				Check(Whole3(drag), "移动中间层时最上层的图标和文字不消失");
				truth = await Truth(upper, moved, drag.Last(s => s.Window == mid).Pixels!, true);
				Check(Gap(drag.Last(s => s.Window == top).Pixels!, truth) <= 3, $"移动中间层后没有残影，让开处的图标都在，相差 {Gap(drag.Last(s => s.Window == top).Pixels!, truth)}");
				renderer.Submit(mid, middle);
				await StackTabs(both);
				renderer.Submit(top, upper);
				await Task.Delay(420);
				await Settle("重叠检查结束");
			}

			// 切换标签后前景窗口换了句柄，新标签画好之前沿用原来的图标和文字。不是同一组的窗口不能沿用。
			async Task StackTabs(GlassOverlay overlay)
			{
				async Task Switch(string name, bool grouped, bool front)
				{
					const nint next = 9101;
					var (window, frame) = front ? (top, upper with { Overlay = overlay }) : (mid, middle);
					nint[]? tabs = grouped ? [frame.Fence, window.Handle, next, window.Handle] : null;
					renderer.Submit(top, upper with { Overlay = overlay });
					renderer.Submit(window, frame with { TabWindows = tabs });
					await Settle(name + "之前");
					var before = Last(top).Pixels!;
					var order = scene.Order;
					Take();
					Change(() => scene.Order = order.Select(w => w == frame.Fence ? next : w).ToArray());
					renderer.Submit(window, frame with { Fence = next, TabWindows = tabs });
					if (!front)
					{
						// 界面线程发现名单变了、新标签还没画好时交来的是空前景。
						renderer.Submit(top, upper);
					}
					await Settle(name);
					var shots = Take();
					var final = shots.Last(s => s.Window == top);
					bool kept = shots.Where(s => s.Window == top).All(s => s.Frame.Layers == null || Gap(s.Pixels!, before) <= 1);
					Check(final.Frame.Layers != null && kept == grouped, $"{name}时{(grouped ? "图标和文字不消失" : "不沿用别的窗口的图标和文字")}");
					Change(() => scene.Order = order);
					renderer.Submit(window, frame);
					renderer.Submit(top, upper with { Overlay = overlay });
					await Settle(name + "之后");
				}
				await Switch("下层切换标签", true, false);
				await Switch("上层切换标签", true, true);
				await Switch("下层换成别的窗口", false, false);
			}

			async Task StackDisplays()
			{
				// 交集跨过两屏边界，左右各取一张底图，结果应与单屏一致。
				var full = scene.Screen;
				GlassImage Part(int left, int width)
				{
					var pixels = new byte[width * full.Height * 4];
					for (int y = 0; y < full.Height; y++)
					{
						full.Pixels.AsSpan((y * full.Width + left) * 4, width * 4).CopyTo(pixels.AsSpan(y * width * 4));
					}
					return new(left, 0, width, full.Height, pixels);
				}
				var first = screens[0];
				const int Edge = 300;
				Change(() =>
				{
					scene.Screen = Part(0, Edge);
					scene.Others = [Part(Edge, full.Width - Edge)];
				});
				screens.Clear();
				screens.Add(first with { Handle = 502, Width = Edge });
				screens.Add(first with { Handle = 503, Left = Edge, Width = full.Width - Edge });
				renderer.SelectDisplays([.. screens], allowPreview: true);
				await Settle("跨屏");
				var split = Last(mid);
				Check(split.Frame is { Panels.Length: 2, Layers.Slices.Length: 2 } && split.Bytes > 0, "跨屏重叠时两侧都列出下层");
				// 每屏的折射只在本屏内取样，边界附近本来就和单屏不同。两层各自的影响范围之外应当一致。
				int worst = 0;
				for (int y = 0; y < middle.Height; y++)
				{
					for (int x = 0; x < middle.Width; x++)
					{
						if (Math.Abs(x + middle.Left - Edge) > 70)
						{
							int i = (y * middle.Width + x) * 4;
							for (int c = 0; c < 4; c++)
							{
								worst = Math.Max(worst, Math.Abs(split.Pixels![i + c] - stacked.Pixels![i + c]));
							}
						}
					}
				}
				Check(worst <= 3, $"跨屏时两侧都透出下层，边界以外相差 {worst}");
				Change(() =>
				{
					scene.Screen = full;
					scene.Others = [];
				});
				screens.Clear();
				screens.Add(first with { Handle = 504 });
				renderer.SelectDisplays([.. screens], allowPreview: true);
				await Settle("回到单屏");
				Check(Gap(Last(mid).Pixels!, stacked.Pixels!) <= 1, "回到单屏后画面一致");
			}

			async Task StackCost()
			{
				Change(() => scene.Read = false);
				ulong cyclesAt = 0;
				double perMicrosecond = 0;
				var calibrate = new Thread(() =>
				{
					QueryThreadCycleTime(GetCurrentThread(), out ulong begin);
					var spin = Stopwatch.StartNew();
					while (spin.ElapsedMilliseconds < 60)
					{
					}
					QueryThreadCycleTime(GetCurrentThread(), out cyclesAt);
					perMicrosecond = (cyclesAt - begin) / spin.Elapsed.TotalMicroseconds;
				});
				calibrate.Start();
				calibrate.Join();
				async Task<string> Run(string name, GlassFrame place, bool animate)
				{
					renderer.Submit(low, place);
					renderer.Submit(mid, middle);
					await Settle(name);
					long bytes = Last(mid).Bytes;
					Take();
					int ticks = 0;
					ulong cycles = 0;
					Change(() => (ticks, cycles) = (scene.Ticks, scene.Cycles));
					var timer = Stopwatch.StartNew();
					while (timer.ElapsedMilliseconds < 1000)
					{
						if (animate)
						{
							renderer.Submit(low, place with { Hover = 1, PointerX = 30 + timer.ElapsedMilliseconds % 200, PointerY = 90 });
						}
						await Task.Delay(5);
					}
					Change(() => (ticks, cycles) = (scene.Ticks - ticks, scene.Cycles - cycles));
					var shots = Take();
					renderer.Submit(low, place);
					await Settle(name + "结束");
					return $"{name}：每轮 CPU {cycles / perMicrosecond / ticks:F0} µs，上层重画 {shots.Count(s => s.Window == mid)} 次、下层 {shots.Count(s => s.Window == low)} 次，"
							+ $"合成显存 {bytes / 1024} KB";
				}
				var away = lower with { Left = 560, Top = 440 };
				string cost = string.Join('\n', await Run("不重叠、静止", away, false), await Run("重叠、静止", lower, false),
						await Run("不重叠、下层动", away, true), await Run("重叠、下层动", lower, true));
				File.AppendAllText(report, cost + "\n");
				Change(() => scene.Read = true);
				renderer.Submit(low, lower);
				await Settle("计时结束");
			}
		}
	}
}
