using System.Windows.Media;
using System.Windows.Media.Imaging;

namespace MyDesktop.Native;

/// <summary>
/// 通过 --preview 文件名.png 保存同一张合成底图的原图和实际像素着色器输出。只演示材质，不模拟桌面或应用界面。
/// </summary>
internal static class Sample
{
	const int Width = 640;
	const int Height = 480;

	public static void Write(GlassDevice gpu, string path)
	{
		var image = new GlassImage(0, 0, Width, Height, new byte[Width * Height * 4]);
		for (int y = 0; y < Height; y++)
		{
			for (int x = 0; x < Width; x++)
			{
				var color = GlassDevice.Background(x, y);
				int i = 4 * (y * Width + x);
				image.Pixels[i] = (byte)color.Z;
				image.Pixels[i + 1] = (byte)color.Y;
				image.Pixels[i + 2] = (byte)color.X;
				image.Pixels[i + 3] = 255;
			}
		}
		var frame = new GlassFrame(86, 84, 468, 312, 32, 2, 0.85f, 2, 0.08f, 1, 0, 0, 0, [image]);
		var panel = gpu.Readback(frame);
		int stride = (Width * 2 + 4) * 4;
		var result = new byte[stride * Height];
		for (int y = 0; y < Height; y++)
		{
			var original = image.Pixels.AsSpan(y * Width * 4, Width * 4);
			original.CopyTo(result.AsSpan(y * stride));
			result.AsSpan(y * stride + Width * 4, 16).Fill(255);
			var right = result.AsSpan(y * stride + (Width + 4) * 4, Width * 4);
			original.CopyTo(right);
			if (y < frame.Top || y >= frame.Top + frame.Height)
			{
				continue;
			}
			for (int x = frame.Left; x < frame.Left + frame.Width; x++)
			{
				int p = ((y - frame.Top) * frame.Width + x - frame.Left) * 4;
				for (int c = 0; c < 3; c++)
				{
					int dst = x * 4 + c;
					right[dst] = (byte)Math.Min(255, panel[p + c] + right[dst] * (255 - panel[p + 3]) / 255);
				}
			}
		}
		var bitmap = BitmapSource.Create(stride / 4, Height, 96, 96, PixelFormats.Bgra32, null, result, stride);
		var encoder = new PngBitmapEncoder();
		encoder.Frames.Add(BitmapFrame.Create(bitmap));
		using var stream = new FileStream(path, FileMode.CreateNew, FileAccess.Write);
		encoder.Save(stream);
	}


}
