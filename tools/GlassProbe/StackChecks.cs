using System.Diagnostics;
using System.Runtime.InteropServices;
using MyDesktop.Models;

namespace MyDesktop.Native;

internal sealed unsafe partial class GlassDevice
{
	// 离屏的合成图层，代替交换链里保留的画面。
	(nint Texture, nint View) StackTarget(int width, int height, int bind)
	{
		var desc = new TextureDesc { Width = width, Height = height, Format = Bgra8, Mips = 1, Layers = 1, Samples = 1, Bind = bind | 32 };
		nint texture;
		Check(((delegate* unmanaged[Stdcall]<nint, TextureDesc*, void*, nint*, int>)Slot(_device, 5))(_device, &desc, null, &texture));
		return (texture, CreateView(texture, 9));
	}

	byte[] ReadStack(nint texture, int width, int height)
	{
		var desc = new TextureDesc { Width = width, Height = height, Format = Bgra8, Mips = 1, Layers = 1, Samples = 1, Usage = 3, Cpu = 0x20000 };
		nint staging;
		Check(((delegate* unmanaged[Stdcall]<nint, TextureDesc*, void*, nint*, int>)Slot(_device, 5))(_device, &desc, null, &staging));
		try
		{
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
		}
	}

	sealed class Picture(nint texture, nint target, nint view, GlassFrame frame, byte[] pixels) : IDisposable
	{
		public nint View => view;
		public GlassFrame Frame => frame;
		public byte[] Pixels => pixels;

		public GlassLower Below(RECT? area = null, float opacity = 1) => new(view, frame, area ?? frame.Bounds, opacity);

		public void Dispose()
		{
			Marshal.Release(view);
			Marshal.Release(target);
			Marshal.Release(texture);
		}
	}

	// 与分区走同一条取景绘制路径，画面来自进程内合成图。
	Picture PaintStack(GlassImage screen, GlassFrame frame, params GlassLower[] lowers)
	{
		using var stack = new Stack(this);
		if (lowers.Length != 0 || frame.Overlay != null)
		{
			stack.Compose(frame, lowers);
		}
		int width = Scaled(frame.Width, frame.Ratio), height = Scaled(frame.Height, frame.Ratio);
		var (texture, target) = StackTarget(width, height, BindShaderResource);
		UseLive(screen, Texture(screen), StackHdr, true);
		try
		{
			Draw(target, frame with { LiveAreas = frame.LiveAreas ?? [frame.Bounds] }, stack);
			return new Picture(texture, target, CreateView(texture, 7), frame, ReadStack(texture, width, height));
		}
		finally
		{
			UseLive(null, 0, false);
		}
	}

	bool StackHdr { get; set; }

	// 标准答案：把下层玻璃和前景直接画进底图，上层再对这张底图做普通折射。
	static GlassImage Flatten(GlassImage screen, params (GlassFrame Frame, byte[] Pixels, float Opacity)[] layers)
	{
		var result = screen with { Pixels = (byte[])screen.Pixels.Clone() };
		foreach (var (frame, pixels, opacity) in layers)
		{
			for (int y = 0; y < frame.Height; y++)
			{
				for (int x = 0; x < frame.Width; x++)
				{
					int sx = frame.Left + x - screen.Left, sy = frame.Top + y - screen.Top;
					if (sx < 0 || sy < 0 || sx >= screen.Width || sy >= screen.Height)
					{
						continue;
					}
					int from = (y * frame.Width + x) * 4, to = (sy * screen.Width + sx) * 4;
					float alpha = 1 - pixels[from + 3] / 255f * opacity;
					for (int c = 0; c < 3; c++)
					{
						result.Pixels[to + c] = (byte)Math.Clamp(MathF.Round(pixels[from + c] * opacity + result.Pixels[to + c] * alpha), 0, 255);
					}
				}
			}
		}
		return result;
	}

	static (int Max, double Mean) Difference(byte[] a, byte[] b)
	{
		int max = 0;
		long sum = 0;
		for (int i = 0; i < a.Length; i++)
		{
			int d = Math.Abs(a[i] - b[i]);
			max = Math.Max(max, d);
			sum += d;
		}
		return (max, (double)sum / a.Length);
	}

	public static void VerifyStack(nint window)
	{
		static void Require(bool condition, string description)
		{
			if (!condition)
			{
				throw new InvalidOperationException(description);
			}
			Console.WriteLine("通过 " + description);
		}

		using var gpu = new GlassDevice();
		var sample = SampleImage();
		var screen = sample with { Left = -200, Top = -60 };
		var style = GlassStyle.Standard with { Tint = 35, TintHue = 205 };
		var lower = new GlassFrame(-150, 0, 260, 180, 16, 1, style.Refraction * 0.01f, style.Softness, style.Dispersion * 0.01f, style.Shine * 0.01f, 0, 0, 0, [])
		{
			Margin = 20, Style = style, Quality = GlassQuality.Standard, Fence = 2,
		};
		var clear = GlassStyle.Presets[1];
		var upper = lower with
		{
			Left = -40, Top = 40, Width = 300, Height = 240, Fence = 1, Style = clear, Strength = clear.Refraction * 0.01f, Softness = clear.Softness,
			Dispersion = clear.Dispersion * 0.01f, Shine = clear.Shine * 0.01f,
		};
		using var below = gpu.PaintStack(screen, lower);
		using var alone = gpu.PaintStack(screen, upper);
		using var stacked = gpu.PaintStack(screen, upper, below.Below());
		using var truth = gpu.PaintStack(Flatten(screen, (lower, below.Pixels, 1)), upper);
		var error = Difference(stacked.Pixels, truth.Pixels);
		var gap = Difference(alone.Pixels, truth.Pixels);
		Console.WriteLine($"上层透出下层，与直接画进底图相比最大差 {error.Max}、平均差 {error.Mean:F3}；不合成时最大差 {gap.Max}、平均差 {gap.Mean:F3}");
		Require(gap.Max > 60 && error.Max <= 3 && error.Mean < 0.2, "上层里出现下层的描边、染色和圆角，折射结果与真实叠放一致");
		int far = (200 * upper.Width + 260) * 4;
		Require(stacked.Pixels.AsSpan(far, 40).SequenceEqual(alone.Pixels.AsSpan(far, 40)), "交集以外的像素不变");

		// 前景叠在下层玻璃之上。
		var label = new GlassImage(-60, 60, 120, 60, new byte[120 * 60 * 4]);
		for (int i = 0; i < label.Pixels.Length; i += 4)
		{
			if (i / 4 % 120 % 16 < 5)
			{
				label.Pixels[i] = label.Pixels[i + 1] = label.Pixels[i + 2] = label.Pixels[i + 3] = 255;
			}
		}
		var plan = new GlassLayers(new GlassSource(1, true, 0, 0, 1, 1, 0, false), 1, [new(2, lower.Bounds, lower.Bounds)]);
		var written = new RECT(-60, 60, 60, 120);
		var overlay = new GlassOverlay(plan, written, label, [new(0, written, 0, 0)]);
		var text = lower with { Left = -60, Top = 60, Width = 120, Height = 60 };
		using (var labelled = gpu.PaintStack(screen, upper with { Overlay = overlay }, below.Below()))
		using (var expected = gpu.PaintStack(Flatten(screen, (lower, below.Pixels, 1), (text, label.Pixels, 1)), upper))
		{
			error = Difference(labelled.Pixels, expected.Pixels);
			Require(error.Max <= 3 && !labelled.Pixels.SequenceEqual(stacked.Pixels), $"图标和文字叠在下层玻璃之上，最大差 {error.Max}");
		}
		using (var faded = gpu.PaintStack(screen, upper, below.Below(opacity: 0.4f)))
		using (var expected = gpu.PaintStack(Flatten(screen, (lower, below.Pixels, 0.4f)), upper))
		{
			Require(Difference(faded.Pixels, expected.Pixels).Max <= 3, "下层淡入淡出时按背板透明度减弱");
		}

		// 中间一层先折射底层，再整体透进最上层。
		var top = upper with { Left = 20, Top = 70, Width = 220, Height = 170, Fence = 3 };
		using (var three = gpu.PaintStack(screen, top, below.Below(), stacked.Below()))
		using (var expected = gpu.PaintStack(Flatten(screen, (lower, below.Pixels, 1), (upper, stacked.Pixels, 1)), top))
		{
			error = Difference(three.Pixels, expected.Pixels);
			Require(error.Max <= 3, $"三层依次叠加，最大差 {error.Max}");
		}
		// 最下层的文字排在中间玻璃之前，被它盖住的部分只剩折射后的样子，不会再直接画一遍。
		var shifted = overlay with { Area = written.Offset(500, 40), Patches = [new(0, written, -500, -40)] };
		using (var three = gpu.PaintStack(screen, top with { Overlay = shifted }, below.Below(), stacked.Below() with { Slice = 1 }))
		using (var expected = gpu.PaintStack(Flatten(screen, (lower, below.Pixels, 1), (text, label.Pixels, 1), (upper, stacked.Pixels, 1)), top))
		{
			error = Difference(three.Pixels, expected.Pixels);
			Require(error.Max <= 3, $"下层文字由中间玻璃盖住，最大差 {error.Max}");
		}
		using (var orphan = gpu.PaintStack(screen, upper with { Overlay = overlay }))
		using (var expected = gpu.PaintStack(Flatten(screen, (text, label.Pixels, 1)), upper))
		{
			Require(Difference(orphan.Pixels, expected.Pixels).Max <= 3, "下层玻璃暂时不可用时仍单独叠加图标和文字");
		}
		// 夹在两层之间的应用切掉下层的一部分。
		var cut = new RECT(-130, 20, 10, 160);
		using (var partial = gpu.PaintStack(screen, upper, below.Below(cut)))
		{
			int hidden = ((60 - upper.Top) * upper.Width + 60 - upper.Left) * 4, open = ((90 - upper.Top) * upper.Width - 5 - upper.Left) * 4;
			Require(partial.Pixels.AsSpan(hidden, 4).SequenceEqual(alone.Pixels.AsSpan(hidden, 4))
					&& Math.Abs(partial.Pixels[open + 2] - stacked.Pixels[open + 2]) <= 1, "下层被应用挡住的部分不透出");
		}
		// 取样仍限制在上层当前可见块内。
		var visible = new RECT(upper.Bounds.Left, upper.Bounds.Top, 0, upper.Bounds.Bottom);
		using (var clipped = gpu.PaintStack(screen, upper with { LiveAreas = [visible] }, below.Below()))
		{
			Require(clipped.Pixels[((150 - upper.Top) * upper.Width + 60 - upper.Left) * 4 + 3] == 0, "上层自己被挡的部分不绘制");
		}

		gpu.StackHdr = true;
		var flat = upper with { Style = null, Strength = 0, Softness = 0, Dispersion = 0, Shine = 0 };
		using (var hdr = gpu.PaintStack(screen, flat, below.Below()))
		{
			int at = ((110 - flat.Top) * flat.Width + 20 - flat.Left) * 4, from = ((110 - lower.Top) * lower.Width + 20 - lower.Left) * 4;
			Require(hdr.Pixels.AsSpan(at, 3).SequenceEqual(below.Pixels.AsSpan(from, 3)), "HDR 取景下层已换算到 SDR，上层不重复压暗");
		}
		gpu.StackHdr = false;

		// 渲染比例不同的下层按逻辑坐标对齐。
		foreach (int percent in new[] { 50, 200 })
		{
			using var scaled = gpu.PaintStack(screen, lower with { Quality = GlassQuality.Standard with { Percent = percent } });
			using var result = gpu.PaintStack(screen, upper, scaled.Below());
			error = Difference(result.Pixels, truth.Pixels);
			Require(error.Mean < 3 && error.Mean < gap.Mean / 4, $"下层渲染比例 {percent}% 时位置一致，平均差 {error.Mean:F2}");
		}

		using (var stack = new Stack(gpu))
		{
			var big = lower with { Left = 0, Top = 0, Width = 6000, Height = 4000 };
			stack.Compose(big with { Left = 500, Fence = 1 }, [below.Below() with { Frame = big, Area = big.Bounds }]);
			Require(stack.Ready && stack.Bytes <= 4L * Stack.Limit * 11 / 10, $"超大交集缩小合成，显存 {stack.Bytes / 1048576.0:F1} MB");
			stack.Compose(upper, [below.Below()]);
			// 释放后驱动可能把同一地址分给新纹理，不能靠地址判断是否重建，只看尺寸。
			Require(stack.Bytes < 1 << 20, $"交集变小后收回显存，剩 {stack.Bytes / 1024} KB");
			nint view = stack.View;
			for (int i = 0; i < 12; i++)
			{
				stack.Compose(upper with { Left = upper.Left + i }, [below.Below()]);
			}
			Require(stack.View == view, "小幅拖动不重建纹理");
			stack.Compose(upper with { Left = 5000 }, [below.Below()]);
			Require(!stack.Ready, "移开后不再合成");
		}
		VerifyShown(gpu, window, screen, lower, upper, Require);
		MeasureStack(gpu, screen, lower, upper);
	}

	// 真实交换链：上层始终取到下层最近一次呈现的画面，改变大小后引用不失效。
	static void VerifyShown(GlassDevice gpu, nint window, GlassImage screen, GlassFrame lower, GlassFrame upper, Action<bool, string> require)
	{
		gpu.UseLive(screen, gpu.Texture(screen), false, true);
		try
		{
			using var a = new Surface(gpu, window, lower with { LiveAreas = [lower.Bounds] });
			bool latest = true;
			long version = a.Version;
			for (int i = 0; i < 12; i++)
			{
				var next = lower with { Hover = i % 2, PointerX = 30 + i * 9, PointerY = 40, Height = i < 6 ? lower.Height : lower.Height - 30 };
				gpu.UseLive(screen, gpu.Texture(screen), false, true);
				a.Present(next with { LiveAreas = [next.Bounds] });
				nint resource;
				((delegate* unmanaged[Stdcall]<nint, nint*, void>)Slot(a.Shown, 7))(a.Shown, &resource);
				var shown = gpu.ReadStack(resource, next.Width, next.Height);
				Marshal.Release(resource);
				using var expected = gpu.PaintStack(screen, next);
				latest &= shown.SequenceEqual(expected.Pixels) && a.Version > version;
				version = a.Version;
			}
			require(latest, "连续呈现和改变大小后，取到的都是下层最近一帧");
		}
		finally
		{
			gpu.UseLive(null, 0, false);
		}
	}

	nint TimerQuery(int kind)
	{
		int* desc = stackalloc int[2] { kind, 0 };
		nint query;
		Check(((delegate* unmanaged[Stdcall]<nint, int*, nint*, int>)Slot(_device, 24))(_device, desc, &query));
		return query;
	}

	double GpuTime(Action draw)
	{
		nint disjoint = TimerQuery(3), start = TimerQuery(2), end = TimerQuery(2);
		var begin = (delegate* unmanaged[Stdcall]<nint, nint, void>)Slot(_context, 27);
		var finish = (delegate* unmanaged[Stdcall]<nint, nint, void>)Slot(_context, 28);
		var read = (delegate* unmanaged[Stdcall]<nint, nint, void*, int, int, int>)Slot(_context, 29);
		try
		{
			begin(_context, disjoint);
			finish(_context, start);
			draw();
			finish(_context, end);
			finish(_context, disjoint);
			ulong* rate = stackalloc ulong[2];
			ulong from, to;
			while (read(_context, disjoint, rate, 16, 0) != 0 || read(_context, start, &from, 8, 0) != 0 || read(_context, end, &to, 8, 0) != 0)
			{
				Thread.Yield();
			}
			return rate[1] != 0 ? double.NaN : (to - from) * 1000.0 / rate[0];
		}
		finally
		{
			Release(ref disjoint);
			Release(ref start);
			Release(ref end);
		}
	}

	static void MeasureStack(GlassDevice gpu, GlassImage screen, GlassFrame lower, GlassFrame upper)
	{
		// 150% 缩放下常见的两块分区，交集约四成。
		var big = new GlassImage(0, 0, 1600, 1200, new byte[1600 * 1200 * 4]);
		for (int i = 0; i < big.Pixels.Length; i++)
		{
			big.Pixels[i] = i % 4 == 3 ? (byte)255 : screen.Pixels[i % screen.Pixels.Length];
		}
		var a = lower with { Left = 100, Top = 100, Width = 800, Height = 700, Margin = 40, Scale = 1.5f };
		var b = upper with { Left = 420, Top = 260, Width = 800, Height = 700, Margin = 40, Scale = 1.5f };
		var c = b with { Left = 700, Top = 420 };
		a = a with { LiveAreas = [a.Bounds] };
		b = b with { LiveAreas = [b.Bounds] };
		c = c with { LiveAreas = [c.Bounds] };
		using var below = gpu.PaintStack(big, a);
		using var middle = gpu.PaintStack(big, b, below.Below());
		var (texture, target) = gpu.StackTarget(800, 700, BindShaderResource);
		using var stack = new Stack(gpu);
		(double Gpu, double Cpu) Run(GlassFrame frame, params GlassLower[] lowers)
		{
			var gpuTimes = new List<double>();
			var cpuTimes = new List<double>();
			for (int i = 0; i < 240; i++)
			{
				double cpu = 0;
				double time = gpu.GpuTime(() =>
				{
					long begin = Stopwatch.GetTimestamp();
					if (lowers.Length != 0)
					{
						stack.Compose(frame, lowers);
					}
					gpu.UseLive(big, gpu.Texture(big), false, true);
					gpu.Draw(target, frame, lowers.Length != 0 ? stack : null);
					cpu = Stopwatch.GetElapsedTime(begin).TotalMilliseconds;
				});
				if (i >= 40 && !double.IsNaN(time))
				{
					gpuTimes.Add(time);
					cpuTimes.Add(cpu);
				}
			}
			gpuTimes.Sort();
			cpuTimes.Sort();
			return (gpuTimes[gpuTimes.Count / 2], cpuTimes[cpuTimes.Count / 2]);
		}
		try
		{
			var none = Run(b);
			var two = Run(b, below.Below());
			long twoBytes = stack.Bytes;
			var three = Run(c, below.Below(), middle.Below());
			Console.WriteLine($"单个 800 × 700 上层的中位耗时：无重叠 GPU {none.Gpu:F3} ms、CPU {none.Cpu:F3} ms；"
					+ $"压住一层 GPU {two.Gpu:F3} ms、CPU {two.Cpu:F3} ms、显存 {twoBytes / 1048576.0:F2} MB；"
					+ $"压住两层 GPU {three.Gpu:F3} ms、CPU {three.Cpu:F3} ms、显存 {stack.Bytes / 1048576.0:F2} MB");
		}
		finally
		{
			gpu.UseLive(null, 0, false);
			Marshal.Release(target);
			Marshal.Release(texture);
		}
	}
}
