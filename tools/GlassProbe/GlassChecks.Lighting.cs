using System.Numerics;
using MyDesktop.Models;

namespace MyDesktop.Native;

internal static partial class GlassChecks
{
	static void VerifyLighting(GlassDevice gpu)
	{
		VerifyFacets(gpu);
		// 用纯黑底和已知的单色光分开验证发光与染色。采样点处于光斑中心，不依赖屏幕颜色。
		var plain = GlassStyle.Standard with { Softness = 0, Fill = 0, Ambient = 0, LightColor = 100, Pointer = 100 };
		var black = new GlassImage(0, 0, 160, 120, new byte[160 * 120 * 4]);
		var frame = new GlassFrame(0, 0, 160, 120, 12, 1, 1, 0, 0, 1, 80, 60, 1, [black]);
		GlassFrame Lit(GlassStyle material, Vector3 rgb) => WithStyle(frame, material) with
		{
			Motion = new GlassMotionFrame { Icon = new(80, 60, 32, 0.55f), Glow = new(rgb, 1) },
		};
		Vector3 Center(GlassFrame f)
		{
			var image = gpu.Readback(f);
			const int i = (60 * 160 + 80) * 4;
			return new(image[i + 2], image[i + 1], image[i]);
		}

		var yellow = Center(Lit(plain with { LightHue = 120 }, Vector3.UnitX));
		var purple = Center(Lit(plain with { LightHue = 240 }, Vector3.UnitX));
		var cyan = Center(Lit(plain with { LightHue = 240 }, Vector3.UnitY));
		Require(yellow is { X: > 95, Y: > 95, Z: < 4 } && purple is { X: > 95, Y: < 4, Z: > 95 } && cyan is { X: < 4, Y: > 95, Z: > 95 },
				$"中性玻璃红绿、红蓝、绿蓝叠光 {yellow}、{purple}、{cyan}");

		// 不传壁纸，单独读出透射光与表面反射，避免把底色误认为光源。
		var tinted = plain with { Pointer = 0, Tint = 70, TintHue = 180 };
		Vector3 Through(Vector3 source, int hue) => Center(Lit(tinted with { TintHue = hue }, source) with { Screens = [] });
		var white = Through(Vector3.One, 180);
		var red = Through(Vector3.UnitX, 0);
		var blocked = Through(Vector3.UnitX, 180);
		Require(white.X < white.Y * 0.65f && Math.Abs(white.Y - white.Z) <= 1 && blocked.X > 10 && blocked.X < red.X * 0.65f
				&& blocked.Y == 0 && blocked.Z == 0, "青玻璃使白光偏青、红光减弱但保留表面反射");

		var ice = plain with { Ice = 76, IceScale = 6, LightColor = 0 };
		var lit = Lit(ice, Vector3.One);
		var still = gpu.Readback(lit);
		var moved = gpu.Readback(lit with { PointerX = 98 });
		var near = gpu.Readback(lit with { PointerX = 81 });
		Require(still.SequenceEqual(gpu.Readback(lit)) && ColorDifference(still, near) < ColorDifference(still, moved) * 0.25,
				"冰晶光源返回原位逐像素复原，小幅移动连续");
		var smooth = Lit(ice with { Ice = 0 }, Vector3.One);
		var flat = gpu.Readback(smooth);
		Require(flat.SequenceEqual(gpu.Readback(WithStyle(smooth, ice with { Ice = 0, IceScale = 42 })))
				&& ColorDifference(still, gpu.Readback(WithStyle(lit, ice with { IceScale = 42 }))) > 3
				&& ColorDifference(flat, gpu.Readback(WithStyle(lit, ice with { Ice = 1 }))) < 1,
				"晶体尺度只对开启冰晶的光斑生效，强度接近零时平滑过渡");
		var quiet = lit with { Hover = 0, Motion = default };
		Require(gpu.Readback(quiet).SequenceEqual(gpu.Readback(lit with { Hover = 0, Motion = lit.Motion with { Icon = default } }))
				&& !gpu.Readback(quiet).SequenceEqual(gpu.Readback(quiet with { Hover = 1 })), "无图标时指针仍照出晶面，关闭光源无残留");

		// 同一图标在两倍 DPI 下按相同的物理比例放大，比较相同 DIP 处的晶面响应。
		var single = gpu.Readback(lit with { Screens = [] });
		var enlarged = gpu.Readback(lit with
		{
			Screens = [], Scale = 2, Width = 320, Height = 240, Radius = 24, PointerX = 160, PointerY = 120,
			Motion = lit.Motion with { Icon = new(160, 120, 64, 0.55f) },
		});
		long delta = 0;
		for (int y = 30; y < 90; y++)
		{
			for (int x = 50; x < 110; x++)
			{
				int at = (2 * y * 320 + 2 * x) * 4;
				int mean = (enlarged[at] + enlarged[at + 4] + enlarged[at + 1280] + enlarged[at + 1284]) / 4;
				delta += Math.Abs(single[(y * 160 + x) * 4] - mean);
			}
		}
		Require(delta < 60 * 60 * 12, $"两倍 DPI 的光斑和晶面位置保持一致，平均蓝通道差 {delta / 3600.0:F2}/255");
	}

	// 坐标写进底图的红绿通道。在无柔化、无色散的中央区域，读回值减去坐标就是晶面折射位移。
	static void VerifyFacets(GlassDevice gpu)
	{
		var ramp = new GlassImage(0, 0, 256, 256, new byte[256 * 256 * 4]);
		for (int i = 0; i < 256 * 256; i++)
		{
			ramp.Pixels[4 * i + 2] = (byte)(i % 256);
			ramp.Pixels[4 * i + 1] = (byte)(i / 256);
			ramp.Pixels[4 * i + 3] = 255;
		}
		var frame = new GlassFrame(0, 0, 256, 256, 8, 1, 1, 0, 0, 0, 0, 0, 0, [ramp]);
		foreach (int scale in new[] { 6, 18 })
		{
			var ice = new GlassStyle { Ice = 76, IceScale = scale, Thickness = 150, Saturation = 100, Dispersion = 0, Softness = 0, Shine = 0 };
			var image = gpu.Readback(WithStyle(frame, ice));
			var runs = new List<int>();
			for (int y = 32; y < 224; y++)
			{
				int start = 32;
				for (int x = 33; x < 224; x++)
				{
					int i = (y * 256 + x) * 4;
					if (image[i + 2] - image[i - 2] == 1 && image[i + 1] == image[i - 3])
					{
						continue;
					}
					if (start > 32)
					{
						runs.Add(x - start);
					}
					start = x;
				}
			}
			Require(runs.Count > 0, $"冰晶尺度 {scale} 的底图出现多个折射面");
			runs.Sort();
			int narrow = runs[runs.Count / 5], wide = runs[runs.Count * 9 / 10];
			Require(narrow < scale / 2 && wide >= scale && wide > 3 * narrow, $"冰晶尺度 {scale} 的晶面横向跨度 P20、P90 为 {narrow}、{wide} 像素");
		}
	}
}
