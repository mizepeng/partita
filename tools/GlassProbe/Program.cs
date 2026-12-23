using System.Runtime.InteropServices;

namespace MyDesktop.Native;

/// <summary>
/// dotnet run --project tools/GlassProbe。只使用合成图和隐藏的测试窗口，不启动桌面接管，不读取屏幕。
/// </summary>
internal static class Program
{
	[DllImport("user32.dll", CharSet = CharSet.Unicode, SetLastError = true)]
	static extern nint CreateWindowEx(uint exStyle, string name, string title, uint style, int x, int y, int w, int h, nint parent, nint menu, nint instance, nint data);

	[DllImport("user32.dll")]
	static extern bool SetLayeredWindowAttributes(nint window, uint key, byte alpha, uint flags);

	[DllImport("user32.dll")]
	static extern bool DestroyWindow(nint window);

	static GlassImage Grid(int left, byte blue)
	{
		byte[] pixels = new byte[256 * 192 * 4];
		for (int i = 0; i < pixels.Length; i += 4)
		{
			int x = i / 4 % 256, y = i / 4 / 256;
			pixels[i] = blue;
			pixels[i + 1] = (byte)(x % 12 < 4 ? 190 : 30);
			pixels[i + 2] = (byte)(y % 12 < 4 ? 180 : 50);
			pixels[i + 3] = 255;
		}
		return new GlassImage(left, -40, 256, 192, pixels);
	}

	static void Require(bool passed, string check)
	{
		if (!passed)
		{
			throw new InvalidOperationException(check);
		}
		Console.WriteLine("通过 " + check);
	}

	[STAThread]
	static void Main(string[] args)
	{
		using var gpu = new GlassDevice();
		if (args is ["--preview", var path])
		{
			Sample.Write(gpu, path);
		}
		if (args is ["--gallery", var gallery])
		{
			GlassChecks.Gallery(gpu, gallery);
		}
		var frame = new GlassFrame(-80, -12, 160, 120, 22, 1, 0.85f, 0, 0.08f, 1, 40, 30, 0, [Grid(-256, 60), Grid(0, 130)]);
		byte[] pixels = gpu.Readback(frame);
		int middle = 60 * 160 * 4;
		Require(pixels[3] == 0 && pixels[^1] == 0, "圆角外透明");
		Require(pixels[middle + 79 * 4] == 60 && pixels[middle + 80 * 4] == 130, "负坐标双屏接缝");
		Require(pixels[middle + 79 * 4 + 1] == 190 && pixels[middle + 80 * 4 + 2] == 50, "中央像素与物理坐标对齐");
		byte[] flat = gpu.Readback(frame with { Strength = 0 });
		Require(!pixels.AsSpan(middle, 16 * 4).SequenceEqual(flat.AsSpan(middle, 16 * 4)), "边缘折射可变");
		Require(pixels.AsSpan(middle + 30 * 4, 100 * 4).SequenceEqual(flat.AsSpan(middle + 30 * 4, 100 * 4)), "中央不受折射影响");
		byte[] pointer = gpu.Readback(frame with { Hover = 1, PointerX = 0, PointerY = 55 });
		Require(!pointer.SequenceEqual(pixels), "指针高光");
		byte[] partial = gpu.Readback(frame with { Screens = [frame.Screens[0]] });
		Require(partial[middle + 79 * 4 + 3] == 255 && partial[middle + 80 * 4 + 3] == 0 && partial[middle + 159 * 4 + 3] > 0, "混合双屏保留无图一侧反光");
		byte[] live = gpu.Readback(frame with { Screens = [] });
		Require(live[middle + 80 * 4 + 3] == 0 && live[middle + 3] > 0, "无图片时只保留边缘");
		for (int i = 0; i < live.Length; i += 4)
		{
			if (live[i] > live[i + 3] || live[i + 1] > live[i + 3] || live[i + 2] > live[i + 3])
			{
				throw new InvalidDataException("未正确预乘透明度");
			}
		}
		Console.WriteLine("通过 预乘透明度");
		GlassChecks.Verify(gpu, frame);
		GlassDevice.VerifyOcclusion();
		// 与原生背景相同的穿透、不激活、分层工具窗口。不显示到用户桌面。
		nint window = CreateWindowEx(0x082800a0, "STATIC", "", 0x80000000, -32000, -32000, 160, 120, 0, 0, 0, 0);
		if (window == 0)
		{
			throw new System.ComponentModel.Win32Exception(Marshal.GetLastWin32Error());
		}
		try
		{
			Require(SetLayeredWindowAttributes(window, 0, 255, 2), "分层窗口透明度");
			for (int i = 0; i < 3; i++)
			{
				using var surface = new GlassDevice.Surface(gpu, window, frame);
				for (int step = 0; step < 15; step++)
				{
					surface.Present(frame with { Height = 120 - step * 6, Left = -80 + step, Scale = 1.5f });
				}
			}
			Console.WriteLine("通过 隐藏窗口合成、交换链缩放与重复重建");
			GlassChecks.Surfaces(gpu, window, frame);
			GlassDevice.VerifyStack(window);
			if (args is ["--capture-test"])
			{
				GlassDevice.CheckSyntheticFeed();
			}
		}
		finally
		{
			DestroyWindow(window);
		}
	}
}
