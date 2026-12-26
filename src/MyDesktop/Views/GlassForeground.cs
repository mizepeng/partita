using System.Diagnostics;
using System.Windows;
using System.Windows.Media;
using System.Windows.Media.Imaging;
using MyDesktop.Core;
using MyDesktop.Native;
using MyDesktop.Services;

namespace MyDesktop.Views;

internal readonly record struct GlassContent(Visual? Content, RECT Bounds, RECT Visible, double Scale, double Opacity);

/// <summary>
/// 分区和设置共用的下层前景合成。只重画已核验的 WPF 可见块，玻璃背板由渲染线程从下层交换链取得。
/// </summary>
internal sealed class GlassForeground(Func<nint, GlassContent?> find)
{
	// 交集稳定时重复利用 WPF 画布和对照缓冲区。发给渲染线程的像素始终只读。
	sealed class OverlayCache(GlassLayers layers, int width, int height)
	{
		public readonly GlassLayers Layers = layers;
		public readonly RenderTargetBitmap Canvas = new(width, height, 96, 96, PixelFormats.Pbgra32);
		public readonly byte[] Pixels = new byte[width * height * 4];
		public long Next;
		public GlassOverlay? Image;
	}

	OverlayCache? _overlay;

	public GlassOverlay? Paint(GlassLayers layers)
	{
		// 下层只是移动时前景内容不变，渲染线程会按位移沿用，仍按原来的节奏重画。
		if (_overlay is { } previous && Stopwatch.GetTimestamp() < previous.Next
				&& (ReferenceEquals(previous.Layers, layers) || previous.Image != null && GlassStackPlan.Moved(previous.Layers, layers)))
		{
			return previous.Image;
		}
		try
		{
			var (area, patches) = GlassStackPlan.Pack(layers.Slices);
			// 每个下层窗口约一兆字节的预乘纹理，最多按三个计，不随窗口数量和屏幕分辨率无界增长。
			int count = Math.Min(3, layers.Slices.Select(s => s.Window).Distinct().Count());
			double ratio = Math.Min(1, Math.Min(2048.0 / Math.Max(area.Width, area.Height), 512 * Math.Sqrt(count / ((double)area.Width * area.Height))));
			int width = Math.Max(1, (int)(area.Width * ratio));
			int height = Math.Max(1, (int)(area.Height * ratio));
			if (_overlay == null || !ReferenceEquals(_overlay.Layers, layers))
			{
				_overlay = new OverlayCache(layers, width, height);
			}
			var cache = _overlay;
			cache.Next = Stopwatch.GetTimestamp() + Stopwatch.Frequency / 6;
			List<GlassPatch>? included = null;
			var visual = new DrawingVisual();
			using (var dc = visual.RenderOpen())
			{
				dc.PushTransform(new ScaleTransform((double)width / area.Width, (double)height / area.Height));
				for (int i = 0; i < layers.Slices.Length; i++)
				{
					var slice = layers.Slices[i];
					if (find(slice.Window) is not { } other)
					{
						return cache.Image = null;
					}
					if (other.Content == null)
					{
						// 受保护的下层只提供玻璃背板，不访问其控件，也不为它提交前景块。
						included ??= [.. patches.Take(i)];
						continue;
					}
					included?.Add(patches[i]);
					var bounds = other.Bounds;
					var visible = other.Visible;
					// 名单公布后下层可能又移动了。大小没变时取同一块内容，不必等它停下。
					var r = slice.Area.Offset(visible.Left - slice.Bounds.Left, visible.Top - slice.Bounds.Top);
					if (visible.Width != slice.Bounds.Width || visible.Height != slice.Bounds.Height
							|| r.Left < visible.Left || r.Right > visible.Right || r.Top < visible.Top || r.Bottom > visible.Bottom)
					{
						return cache.Image = null;
					}
					double scale = other.Scale;
					var brush = new VisualBrush(other.Content)
					{
						ViewboxUnits = BrushMappingMode.Absolute,
						Viewbox = new Rect((r.Left - bounds.Left) / scale, (r.Top - bounds.Top) / scale, r.Width / scale, r.Height / scale),
						Stretch = Stretch.Fill,
						Opacity = other.Opacity,
					};
					dc.DrawRectangle(brush, null, new Rect(slice.Area.Left - patches[i].X - area.Left, slice.Area.Top - patches[i].Y - area.Top, r.Width, r.Height));
				}
				dc.Pop();
			}
			if (included != null)
			{
				if (included.Count == 0)
				{
					return cache.Image = null;
				}
				patches = [.. included];
			}
			cache.Canvas.Clear();
			cache.Canvas.Render(visual);
			cache.Canvas.CopyPixels(cache.Pixels, width * 4, 0);
			if (cache.Image != null && cache.Pixels.AsSpan().SequenceEqual(cache.Image.Image.Pixels) && patches.AsSpan().SequenceEqual(cache.Image.Patches))
			{
				return cache.Image;
			}
			var image = new GlassImage(area.Left, area.Top, width, height, (byte[])cache.Pixels.Clone());
			return cache.Image = new GlassOverlay(layers, area, image, patches);
		}
		catch (Exception ex) when (ex is InvalidOperationException or ArgumentException or System.Runtime.InteropServices.COMException)
		{
			Log.Warn("下层窗口暂时无法合成，保留原取景", ex);
			if (_overlay != null)
			{
				_overlay.Image = null;
			}
			return null;
		}
	}
}
