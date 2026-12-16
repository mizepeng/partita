using System.Numerics;
using System.Runtime.InteropServices;
using System.Windows.Media;
using System.Windows.Media.Imaging;

namespace MyDesktop.Native;

internal sealed unsafe partial class GlassDevice
{
	[StructLayout(LayoutKind.Sequential)]
	struct Mapped
	{
		public nint Data;
		public int Pitch, Depth;
	}

	// 仅用于合成样图与测试，实时来源从不允许回读。
	public byte[] Readback(GlassFrame frame)
	{
		if (_live != null || _displays.Count != 0 || frame.Panels != null || frame.Ratio != 1)
		{
			throw new InvalidOperationException("预览只允许原始比例的合成图像");
		}
		var desc = new TextureDesc { Width = frame.Width, Height = frame.Height, Format = Bgra8, Mips = 1, Layers = 1, Samples = 1, Bind = 32 };
		nint output = 0, view = 0, staging = 0;
		try
		{
			var create = (delegate* unmanaged[Stdcall]<nint, TextureDesc*, void*, nint*, int>)Slot(_device, 5);
			Check(create(_device, &desc, null, &output));
			view = CreateView(output, 9);
			Draw(view, frame);
			desc.Bind = 0;
			desc.Usage = 3;
			desc.Cpu = 0x20000;
			Check(create(_device, &desc, null, &staging));
			((delegate* unmanaged[Stdcall]<nint, nint, nint, void>)Slot(_context, 47))(_context, staging, output);
			Mapped mapped;
			Check(((delegate* unmanaged[Stdcall]<nint, nint, int, int, int, Mapped*, int>)Slot(_context, 14))(_context, staging, 0, 1, 0, &mapped));
			try
			{
				int stride = frame.Width * 4;
				var pixels = new byte[stride * frame.Height];
				for (int y = 0; y < frame.Height; y++)
				{
					Marshal.Copy(mapped.Data + y * mapped.Pitch, pixels, y * stride, stride);
				}
				return pixels;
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

	internal static Vector3 Background(float x, float y)
	{
		var ink = new Vector3(16, 23, 68);
		var turquoise = new Vector3(50, 218, 220);
		var coral = new Vector3(255, 107, 112);
		var gold = new Vector3(255, 196, 117);
		float wave = y + 0.36f * x + 64 * MathF.Sin(x / 117 + y / 190);
		float distance = Vector2.Distance(new Vector2(x, y), new Vector2(418, 154));
		var color = Vector3.Lerp(new Vector3(62, 64, 170), ink, Math.Clamp(wave / 430, 0, 1));
		color = Vector3.Lerp(color, coral, MathF.Exp(-MathF.Pow((wave - 265) / 84, 2)));
		color = Vector3.Lerp(color, gold, Math.Clamp(89 - distance, 0, 1));
		if (wave > 316)
		{
			color = Vector3.Lerp(turquoise, ink, 1 - MathF.Exp(-(wave - 316) / 88));
		}
		float line = MathF.Abs((wave + 2) % 22 - 11);
		float intensity = Math.Clamp(1.3f - line, 0, 1) * (wave > 316 ? 0.66f : 0.26f);
		if (distance < 88 && wave < 316)
		{
			intensity = 0;
		}
		return Vector3.Lerp(color, new Vector3(255), intensity);
	}

	public static GlassImage SampleImage(int scene = 0)
	{
		int width = scene == 3 ? 960 : 640;
		var image = new GlassImage(0, 0, width, 480, new byte[width * 480 * 4]);
		for (int y = 0; y < image.Height; y++)
		{
			for (int x = 0; x < image.Width; x++)
			{
				var c = scene switch
				{
					1 => x % 32 < 2 || y % 32 < 2 ? new Vector3(229, 239, 255) : new Vector3(23, 55, 117),
					2 => x + y * 0.45f < 428 ? new Vector3(245) : new Vector3(16, 17, 26),
					_ => Background(x, y),
				};
				int i = (y * image.Width + x) * 4;
				image.Pixels[i] = (byte)c.Z;
				image.Pixels[i + 1] = (byte)c.Y;
				image.Pixels[i + 2] = (byte)c.X;
				image.Pixels[i + 3] = 255;
			}
		}
		return image;
	}

	public BitmapSource Preview(GlassFrame frame)
	{
		var pixels = Readback(frame);
		var source = frame.Screens[0];
		var original = source.Pixels;
		for (int i = 0; i < pixels.Length; i += 4)
		{
			int alpha = 255 - pixels[i + 3];
			int at = i + 4 * (frame.Left + (i / 4 / frame.Width) * (source.Width - frame.Width));
			for (int c = 0; c < 3; c++)
			{
				pixels[i + c] = (byte)Math.Min(255, pixels[i + c] + original[at + c] * alpha / 255);
			}
			pixels[i + 3] = 255;
		}
		var image = BitmapSource.Create(frame.Width, frame.Height, 96, 96, PixelFormats.Bgra32, null, pixels, frame.Width * 4);
		image.Freeze();
		return image;
	}
}
