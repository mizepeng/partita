using System.Text.Json;
using System.Windows;
using System.Windows.Media;
using System.Windows.Media.Imaging;
using MyDesktop.Models;

namespace MyDesktop.Native;

internal static partial class GlassChecks
{
	static readonly int[] BuiltIn = [0, 1, 2, 3, 4, 5, 6, 7, 9, 10];

	static double ColorDifference(byte[] a, byte[] b)
	{
		long total = 0;
		for (int i = 0; i < a.Length; i += 4)
		{
			total += Math.Abs(a[i] - b[i]) + Math.Abs(a[i + 1] - b[i + 1]) + Math.Abs(a[i + 2] - b[i + 2]);
		}
		return total / (a.Length / 4 * 3.0);
	}

	static void VerifyPresets(GlassDevice gpu)
	{
		foreach (int index in BuiltIn)
		{
			var current = GlassStyle.Presets[index];
			var old = GlassStyle.LegacyPresets[index];
			var copy = JsonSerializer.Deserialize<GlassStyle>(JsonSerializer.Serialize(old));
			var customized = old with { Readability = old.Readability + 1 };
			if (copy != old || JsonSerializer.Deserialize<GlassStyle>(JsonSerializer.Serialize(customized)) != customized
					|| GlassStyle.Match(old) != index || GlassStyle.IsLegacy(old) != (index != 0)
					|| GlassStyle.Match(current) != index || GlassStyle.IsLegacy(current) || GlassStyle.Match(customized) != 8)
			{
				throw new InvalidDataException($"材质 {index} 旧版识别或参数保留失败");
			}
		}
		Require(GlassQuality.Standard is { Percent: 100, Fps: 60 } && GlassQuality.Levels[3] is { Percent: 150, Fps: 0, Antialias: 3, Samples: 2 },
				"旧版与微调保持原值，默认画质与极致档独立");

		var scene = new GlassFrame(0, 0, 640, 480, 16, 2, 0.85f, 2, 0.08f, 1, 0, 0, 0, [GlassDevice.SampleImage()]) { Margin = 74 };
		// 按调节窗实际缩略比例取玻璃内的 96 × 64 区域，避免仅凭少数像素或哈希不同判定通过。
		var tiles = new List<byte[]>();
		double closest = double.MaxValue;
		foreach (int index in BuiltIn)
		{
			var sample = gpu.Preview(WithStyle(scene, GlassStyle.Presets[index]) with { Quality = GlassQuality.Standard });
			var tile = new TransformedBitmap(sample, new ScaleTransform(0.2, 0.2));
			var bytes = new byte[96 * 64 * 4];
			tile.CopyPixels(new Int32Rect(16, 16, 96, 64), bytes, 96 * 4, 0);
			foreach (var previous in tiles)
			{
				closest = Math.Min(closest, ColorDifference(bytes, previous));
			}
			tiles.Add(bytes);
		}
		Require(closest >= 10, $"同背景缩略图两两比较，最接近两款平均通道差 {closest:F1}/255");

		// 滚动样图从非零坐标取样。改变渲染倍率应保留轮廓位置、外部底图和输出尺寸，但细节有变化。
		var image = GlassDevice.SampleImage(3);
		var frame = WithStyle(scene with { Left = 153, Screens = [image] }, GlassStyle.Presets[7]);
		byte[] Render(int percent)
		{
			var bitmap = gpu.Preview(frame with { Quality = GlassQuality.Levels[3] with { Percent = percent } });
			if (!bitmap.IsFrozen || bitmap.PixelWidth != frame.Width || bitmap.PixelHeight != frame.Height)
			{
				throw new InvalidDataException($"预览输出尺寸或冻结状态错误 {percent}%");
			}
			var bytes = new byte[frame.Width * frame.Height * 4];
			bitmap.CopyPixels(bytes, frame.Width * 4, 0);
			return bytes;
		}
		var reference = Render(100);
		foreach (int percent in GlassQuality.Sizes)
		{
			var pixels = Render(percent);
			double delta = ColorDifference(reference, pixels);
			Require(pixels.AsSpan(0, frame.Width * 4).SequenceEqual(image.Pixels.AsSpan(frame.Left * 4, frame.Width * 4))
					&& delta < 5 && (percent == 100 ? delta == 0 : delta > 0), $"主预览 {percent}% 底图与位置稳定，平均通道差 {delta:F3}/255");
		}
		try
		{
			gpu.Preview(frame with { Quality = GlassQuality.Levels[3], Panels = [] });
			throw new InvalidDataException("预览接受了实时取景层");
		}
		catch (InvalidOperationException)
		{
			Require(true, "非原始比例预览仍拒绝实时取景层");
		}
	}
}
