using System.Diagnostics;
using System.Runtime.InteropServices;

namespace MyDesktop.Native;

internal sealed unsafe partial class GlassDevice
{
	[DllImport("combase.dll")]
	static extern int RoInitialize(int type);

	[DllImport("combase.dll")]
	static extern void RoUninitialize();

	[DllImport("combase.dll", CharSet = CharSet.Unicode, ExactSpelling = true)]
	static extern int WindowsCreateString(string text, int length, out nint handle);

	[DllImport("combase.dll")]
	static extern int WindowsDeleteString(nint handle);

	[DllImport("combase.dll")]
	static extern int RoGetActivationFactory(nint name, in Guid iid, out nint value);

	[DllImport("combase.dll")]
	static extern int RoActivateInstance(nint name, out nint instance);

	[StructLayout(LayoutKind.Sequential)]
	struct QueueOptions
	{
		public int Size, Thread, Apartment;
	}

	[DllImport("CoreMessaging.dll")]
	static extern int CreateDispatcherQueueController(QueueOptions options, out nint controller);

	static nint Query(nint obj, Guid id)
	{
		Check(Marshal.QueryInterface(obj, in id, out var value));
		return value;
	}

	// 此验证仅编入独立工具。构造与显示器同形的合成纹理，验证域外测试色不会进入分区或投影。
	static void VerifySamplingBounds()
	{
		using var gpu = new GlassDevice();
		var frame = new GlassFrame(0, 0, 160, 120, 20, 1, -1.5f, 16, 0.35f, 1, 0, 0, 0, [])
		{
			Margin = 23, Style = new() { Width = 46, Thickness = 200, Magnify = -60, Double = 70, Clarity = 0, Reflection = 100, Bloom = 100 },
		};
		byte[] DrawSample(byte outside, bool monitor)
		{
			var source = new GlassImage(0, 0, 160, 120, new byte[160 * 120 * 4]);
			for (int y = 0; y < 120; y++)
			{
				for (int x = 0; x < 160; x++)
				{
					int i = (y * 160 + x) * 4;
					source.Pixels[i] = x is < 23 or >= 137 || y is < 23 or >= 97 ? outside : (byte)60;
					source.Pixels[i + 3] = 255;
				}
			}
			if (!monitor)
			{
				return gpu.Readback(frame with { Screens = [source] });
			}
			gpu.UseLive(source, gpu.Texture(source), false, true);
			try
			{
				return gpu.SyntheticPixels(frame);
			}
			finally
			{
				gpu.UseLive(null, 0, false);
			}
		}
		if (DrawSample(0, false).SequenceEqual(DrawSample(255, false)) || !DrawSample(0, true).SequenceEqual(DrawSample(255, true)))
		{
			throw new InvalidDataException("显示器采样范围不正确");
		}
		Console.WriteLine("通过 域外测试色变化只影响未限制采样的对照图，显示器模式的分区和投影像素均不变");
	}

	// 仅接收单区或双区的进程内合成色块。与主程序的预览接口分离，后者仍拒绝一切实时来源。
	byte[] SyntheticPixels(GlassFrame frame)
	{
		bool syntheticPanels = frame.Panels is { Length: > 0 } panels && _live == null
				&& panels.All(p => p.Image.Pixels.Length == 160 * 120 * 4 && _displays.ContainsKey(p.Image));
		if (!syntheticPanels && _live is not { Width: 160 or 320, Height: 120 } || frame.Width != 160 || frame.Height != 120)
		{
			throw new InvalidOperationException();
		}
		var desc = new TextureDesc { Width = 160, Height = 120, Format = Bgra8, Mips = 1, Layers = 1, Samples = 1, Bind = 32 };
		nint output = 0, view = 0, staging = 0;
		try
		{
			var create = (delegate* unmanaged[Stdcall]<nint, TextureDesc*, void*, nint*, int>)Slot(_device, 5);
			Check(create(_device, &desc, null, &output));
			view = CreateView(output, 9);
			using var stack = new Stack(this);
			stack.Compose(frame, default);
			Draw(view, frame, stack);
			desc.Bind = 0;
			desc.Usage = 3;
			desc.Cpu = 0x20000;
			Check(create(_device, &desc, null, &staging));
			((delegate* unmanaged[Stdcall]<nint, nint, nint, void>)Slot(_context, 47))(_context, staging, output);
			Mapped mapped;
			Check(((delegate* unmanaged[Stdcall]<nint, nint, int, int, int, Mapped*, int>)Slot(_context, 14))(_context, staging, 0, 1, 0, &mapped));
			try
			{
				var rgba = new byte[160 * 120 * 4];
				for (int y = 0; y < 120; y++)
				{
					Marshal.Copy(mapped.Data + y * mapped.Pitch, rgba, y * 640, 640);
				}
				return rgba;
			}
			finally
			{
				((delegate* unmanaged[Stdcall]<nint, nint, int, void>)Slot(_context, 15))(_context, staging, 0);
			}
		}
		finally
		{
			Release(ref staging);
			Release(ref view);
			Release(ref output);
		}
	}

	// 仅构造当前进程的内存画面，既不读取桌面也不要求系统权限弹窗。
	public static void CheckSyntheticFeed()
	{
		VerifySamplingBounds();
		Exception? failure = null;
		var thread = new Thread(() =>
		{
			try
			{
				TestVisual();
			}
			catch (Exception ex)
			{
				failure = ex;
			}
		}) { IsBackground = true };
		thread.Start();
		if (!thread.Join(8000))
		{
			throw new TimeoutException();
		}
		if (failure != null)
		{
			throw new InvalidOperationException("动态合成帧验证失败", failure);
		}
	}

	static void TestVisual()
	{
		Check(RoInitialize(1));
		nint controller = 0, obj = 0, compositor = 0, sprite = 0, visual = 0, color = 0, brush = 0, factory = 0, item = 0;
		try
		{
			Check(CreateDispatcherQueueController(new QueueOptions { Size = 12, Thread = 2 }, out controller));
			string name = "Windows.UI.Composition.Compositor";
			Check(WindowsCreateString(name, name.Length, out nint text));
			int result = RoActivateInstance(text, out obj);
			WindowsDeleteString(text);
			Check(result);
			compositor = Query(obj, new("b403ca50-7f8c-4e83-985f-cc45060036d8"));
			Check(((delegate* unmanaged[Stdcall]<nint, nint*, int>)Slot(compositor, 22))(compositor, &sprite));
			visual = Query(sprite, new("117e202d-a859-4c89-873b-c2aa566788e3"));
			float* dimensions = stackalloc float[2] { 160, 120 };
			Check(((delegate* unmanaged[Stdcall]<nint, long, int>)Slot(visual, 36))(visual, *(long*)dimensions));
			Check(((delegate* unmanaged[Stdcall]<nint, uint, nint*, int>)Slot(compositor, 8))(compositor, 0xff0000ff, &color));
			brush = Query(color, new("ab0d7608-30c0-40e9-b568-b60a6bd1fb46"));
			Check(((delegate* unmanaged[Stdcall]<nint, nint, int>)Slot(sprite, 7))(sprite, brush));
			name = "Windows.Graphics.Capture.GraphicsCaptureItem";
			Check(WindowsCreateString(name, name.Length, out text));
			result = RoGetActivationFactory(text, new Guid("a87ebea5-457c-5788-ab47-0cf1d3637e74"), out factory);
			WindowsDeleteString(text);
			Check(result);
			Check(((delegate* unmanaged[Stdcall]<nint, nint, nint*, int>)Slot(factory, 6))(factory, visual, &item));
			using var device = new GlassDevice();
			using var capture = new Capture(device, new GlassSource(0, false, 0, 0, 160, 120, 0, false), [], item, prepareOnly: true);
			if (capture.Ready || capture.FrameTime != 0 || device._live != null)
			{
				throw new InvalidDataException("预热阶段不应有取景帧");
			}
			long started = Stopwatch.GetElapsedTime(0).Ticks;
			capture.Start();
			Console.WriteLine("通过 进程内合成画面预热后在同一帧池启动");
			var sample = new GlassFrame(0, 0, 160, 120, 16, 1, 0.85f, 0, 0, 1, 0, 0, 0, []);
			var colors = new HashSet<int>();
			var outside = new HashSet<int>();
			List<RECT> visible = [new RECT(55, 15, 135, 100)];
			int frames = 0;
			const int periodMs = 20;
			long previous = 0, maxLead = 0;
			var time = Stopwatch.StartNew();
			var dispatcher = System.Windows.Threading.Dispatcher.CurrentDispatcher;
			while (time.ElapsedMilliseconds < 3000 && frames < 6)
			{
				uint rgb = (frames & 1) == 0 ? 0x00ff00ffu : 0xff0000ffu;
				Check(((delegate* unmanaged[Stdcall]<nint, uint, int>)Slot(color, 7))(color, rgb));
				var loop = new System.Windows.Threading.DispatcherFrame();
				dispatcher.BeginInvoke(System.Windows.Threading.DispatcherPriority.Background, () => loop.Continue = false);
				System.Windows.Threading.Dispatcher.PushFrame(loop);
				Thread.Sleep(periodMs);
				// 先铺满合成画面作为对照，后续只复制中央一块。外部像素必须保持首帧颜色。
				if (capture.Update(frames == 0 ? null : visible))
				{
					long stamp = capture.FrameTime;
					long now = Stopwatch.GetElapsedTime(0).Ticks;
					// 合成帧可能在标注的呈现时刻前到达。限定在本次采样周期内，并等待同一时钟实际追上。
					if (stamp <= 0 || stamp < started || stamp < previous || stamp - now > TimeSpan.FromMilliseconds(periodMs).Ticks
							|| stamp > now && !SpinWait.SpinUntil(() => Stopwatch.GetElapsedTime(0).Ticks >= stamp, periodMs))
					{
						throw new InvalidDataException($"帧时间越界，启动={started}，上一帧={previous}，本帧={stamp}，当前={now}");
					}
					maxLead = Math.Max(maxLead, stamp - now);
					previous = stamp;
					var pixels = device.SyntheticPixels(sample);
					colors.Add(BitConverter.ToInt32(pixels, (60 * 160 + 80) * 4));
					outside.Add(BitConverter.ToInt32(pixels, (60 * 160 + 30) * 4));
					frames++;
				}
			}
			if (frames < 2 || colors.Count < 2 || !capture.Ready || device._liveView == 0)
			{
				throw new InvalidOperationException($"只收到 {frames} 帧");
			}
			if (outside.Count != 1)
			{
				throw new InvalidDataException("可见区域之外的显存像素被更新");
			}
			Console.WriteLine($"通过 合成帧时间不倒退且落在本次采样窗口内，最大超前 {TimeSpan.FromTicks(maxLead).TotalMilliseconds:F3} 毫秒");
			Console.WriteLine("通过 局部显存复制只刷新合成画面的可见区域");
			if (device.PrepareForPreviewReuse())
			{
				throw new InvalidDataException("带有上一次合成帧的设备不能交接");
			}
			// 提前关闭测试帧池，在同一设备上绘制没有任何来源的新预览，中央应回到透明。
			capture.Dispose();
			if (!device.PrepareForPreviewReuse() || device.Readback(sample)[(60 * 160 + 80) * 4 + 3] != 0)
			{
				throw new InvalidDataException("预览复用时残留旧帧或设备不可用");
			}
			Console.WriteLine("通过 关闭帧池后复用原设备，新预览不含旧画面");
			Console.WriteLine($"通过 进程内动态画面、WinRT 帧池和显存纹理，共 {frames} 次更新、{colors.Count} 种中心像素");
		}
		finally
		{
			Release(ref item);
			Release(ref factory);
			Release(ref brush);
			Release(ref color);
			Release(ref visual);
			Release(ref sprite);
			Release(ref compositor);
			Release(ref obj);
			Release(ref controller);
			RoUninitialize();
		}
	}
}
