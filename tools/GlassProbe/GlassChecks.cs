using System.Numerics;
using System.Text.Json;
using System.Windows;
using System.Windows.Media;
using System.Windows.Media.Imaging;
using MyDesktop.Models;

namespace MyDesktop.Native;

internal static partial class GlassChecks
{
	static void Require(bool passed, string check)
	{
		if (!passed)
		{
			throw new InvalidOperationException(check);
		}
		Console.WriteLine("通过 " + check);
	}

	static GlassFrame WithStyle(GlassFrame frame, GlassStyle style) => frame with
	{
		Style = style, Radius = style.Radius < 0 ? frame.Radius : frame.Scale * style.Radius,
		Strength = style.Refraction * 0.01f, Softness = style.Softness, Dispersion = style.Dispersion * 0.01f, Shine = style.Shine * 0.01f,
	};

	public static void Gallery(GlassDevice gpu, string path)
	{
		var source = GlassDevice.SampleImage();
		var frame = new GlassFrame(0, 0, 640, 480, 16, 2, 0.85f, 2, 0.08f, 1, 0, 0, 0, [source]) { Margin = 74 };
		var sheet = new WriteableBitmap(3200, 960, 96, 96, PixelFormats.Bgra32, null);
		int slot = 0;
		foreach (int index in BuiltIn)
		{
			var sample = WithStyle(frame, GlassStyle.Presets[index]);
			var bitmap = gpu.Preview(sample with { Quality = GlassQuality.Standard });
			var bytes = new byte[640 * 480 * 4];
			bitmap.CopyPixels(bytes, 640 * 4, 0);
			sheet.WritePixels(new Int32Rect(slot % 5 * 640, slot / 5 * 480, 640, 480), bytes, 640 * 4, 0);
			slot++;
		}
		var encoder = new PngBitmapEncoder();
		encoder.Frames.Add(BitmapFrame.Create(sheet));
		using var output = new FileStream(path, FileMode.CreateNew);
		encoder.Save(output);
	}

	public static void Verify(GlassDevice gpu, GlassFrame frame)
	{
		VerifyPresets(gpu);
		VerifyLighting(gpu);
		var moving = GlassDevice.SampleImage(3);
		var scene = frame with { Left = 0, Top = 0, Width = 640, Height = 480, Margin = 74, Screens = [moving], Style = GlassStyle.Standard };
		var leftScene = gpu.Readback(scene);
		var rightScene = gpu.Readback(scene with { Left = 320 });
		Require(!leftScene.SequenceEqual(rightScene), "流动样图在物理位置改变后重新取样");
		var ice = GlassStyle.Presets[10];
		Require(ice.Tint == 0 && ice.Ice > 0 && GlassStyle.Presets[9].Tint > 0 && GlassStyle.Match(ice) == 10, "冰晶取消默认染色，保留冰纹和独立染色预设");
		var styles = GlassStyle.Presets.Distinct().ToArray();
		var signatures = new HashSet<string>();
		foreach (var style in styles)
		{
			var bytes = gpu.Readback(WithStyle(frame, style));
			signatures.Add(Convert.ToHexString(System.Security.Cryptography.SHA256.HashData(bytes)));
			string json = JsonSerializer.Serialize(style);
			if (JsonSerializer.Deserialize<GlassStyle>(json) != style || json.Contains("Source") || json.Contains("Handle"))
			{
				throw new InvalidDataException("预设数据往返错误");
			}
		}
		Require(signatures.Count == styles.Length && styles.Length == 10, "十种内置材质的像素互异，预设参数往返");
		foreach (string input in new[] { "{}", """{"Version":99}""", """{"Version":1,"Shine":400}""", """{"Version":1,"Ice":"bad"}""",
				"""{"Version":1,"Tint":0,"External":"bad"}""", """{"Version":1,"Tint":0,"Tint":9}""" })
		{
			using var doc = JsonDocument.Parse(input);
			try
			{
				GlassStyleConverter.Parse(doc.RootElement, true);
				throw new Exception("非法参数未拒绝");
			}
			catch (InvalidDataException)
			{
			}
		}
		Require(true, "无版本、未知版本、越界、错误类型、未知字段和重复字段的导入均被拒绝");
		frame = WithStyle(frame, GlassStyle.Standard) with { Margin = 12 };
		var still = gpu.Readback(frame);
		foreach (var variant in new[]
		{
			GlassStyle.Standard with { FillAngle = 130 }, GlassStyle.Standard with { FillColor = 100, FillHue = 50 },
			GlassStyle.Standard with { CenterZoom = -60 }, GlassStyle.Standard with { CenterZoom = 100 },
			GlassStyle.Standard with { Refraction = -85 }, GlassStyle.Standard with { Magnify = 60 },
		})
		{
			if (still.SequenceEqual(gpu.Readback(WithStyle(frame, variant))))
			{
				throw new InvalidDataException("光学参数未改变实际像素");
			}
		}
		Require(true, "补光方向与颜色、中心缩放、凹透镜和边缘放大可独立调整");
		var start = new GlassStyle { Angle = 350, Tint = 10, Refraction = 120 };
		var target = new GlassStyle { Angle = 10, Tint = 80, Refraction = -120 };
		var half = target.BlendFrom(start, 0.5f);
		Require(half.Angle == 0 && half.Tint == 45 && half.Refraction == 0 && target.BlendFrom(start, 1) == target, "不同材质的标签过渡与色相短弧");
		var legacy = JsonSerializer.Deserialize<GlassStyle>("""{"Version":1,"Sweep":45}""");
		var custom = JsonSerializer.Deserialize<GlassStyle>("""{"Version":1,"Sweep":75}""");
		var enabled = GlassStyle.Standard with { HoverSweep = 45 };
		Require(GlassStyle.Presets.All(p => p.HoverSweep == 0) && legacy?.HoverSweep == 0 && custom?.HoverSweep == 75
				&& JsonSerializer.Deserialize<GlassStyle>(JsonSerializer.Serialize(enabled)) == enabled, "默认扫光关闭，旧默认迁移并保留自定义强度");
		var glow = new GlassMotionFrame { Icon = new(80, 60, 32, 0.55f), Glow = new(1, 0, 0, 1) };
		var transparent = frame with { Screens = [], Shine = 0, PointerX = 92, PointerY = 60, Motion = glow };
		var red = gpu.Readback(transparent);
		var blue = gpu.Readback(transparent with { Motion = glow with { Glow = new(0, 0, 1, 1) } });
		var off = gpu.Readback(transparent with { Motion = default });
		int right = (60 * frame.Width + 102) * 4;
		int left = (60 * frame.Width + 58) * 4;
		Require(red[right + 2] > 120 && red[right] == 0 && blue[right] > 120 && blue[right + 2] == 0
				&& red[right + 2] > red[left + 2] && off[right + 3] == 0, "无壁纸纹理时图标外缘显色、跟随指针并可关闭");
		var startTick = System.Diagnostics.Stopwatch.Frequency;
		var timeline = frame with
		{
			Style = enabled, Motion = new GlassMotionFrame { Capsule = new(92, 10, 145, 41), State = new(0, 1, 0, 0) },
			Transition = new GlassTransition(startTick, new(12, 10, 65, 41), false, null, startTick),
		};
		float previousX = 0;
		for (int i = 0; i <= 60; i++)
		{
			var next = timeline.Resolve(startTick + i * startTick / 240, out bool active);
			if (!active || next.Motion.Capsule.X <= previousX || i > 0 && next.Motion.Capsule.X - previousX > 3)
			{
				throw new InvalidDataException("标签胶囊帧序列跳变");
			}
			previousX = next.Motion.Capsule.X;
		}
		var final = timeline.Resolve(startTick * 2, out bool remaining);
		Require(!remaining && final.Motion.Capsule == timeline.Motion.Capsule && final.Motion.Travel.Z == 0, "标签与扫光按时间推进并自动停止");
		var movingGlass = gpu.Readback(frame with { Motion = new GlassMotionFrame { Travel = new(-10, 5, 0, 0) } });
		int middle = 4 * (frame.Width * (frame.Height / 2) + frame.Width / 2 - 10);
		Require(still.AsSpan(middle, 80).SequenceEqual(movingGlass.AsSpan(middle, 80)) && !still.SequenceEqual(movingGlass),
				"拖动惯性改变曲面，中央壁纸保持在原坐标");
		var states = new Dictionary<string, GlassMotionFrame>
		{
			["光源扫过"] = new() { Travel = new(0, 0, 0.5f, 0), Elastic = new(0, 0, 0, 1) },
			["点击涟漪"] = new()
			{
				Clicks = new GlassRipples().Press(new(70, 70), startTick, GlassStyle.Standard, 2, 1),
				ClickTime = startTick + startTick * 12 / 100,
			},
			["图标落点"] = new() { Landing = new(50, 50, 0.08f, 0.8f) },
			["拖动惯性"] = new() { Travel = new(-10, 5, 0, 0) },
			["收缩形变"] = new() { Travel = new(0, 0, 0, 0.46f) },
			["悬浮投影"] = new() { Elastic = new(0, 1, 0.5f, 0) },
			["邻区遮蔽"] = new() { Near = new(0, -1, 1, 0) },
			["液桥"] = new() { Link = new(1, 0, 46, 14) },
			["标签过渡"] = new() { Capsule = new(32, 16, 120, 38), State = new(0, 1, 0, 0) },
			["滚动边缘"] = new() { Scroll = new(38, 104, 1, 1) },
			["图标光晕"] = new() { Icon = new(55, 55, 20, 1), Glow = new(1, 0, 0, 1) },
			["拖入高光"] = new() { State = new(1, 0, 0, 0) },
			["文字衬底"] = new() { Title = new(12, 12, 148, 44) },
		};
		foreach (var (name, motion) in states)
		{
			byte[] pixels = gpu.Readback(frame with { Motion = motion });
			Require(!pixels.SequenceEqual(still), name + "改变画面");
			for (int i = 0; i < pixels.Length; i += 4)
			{
				if (Math.Max(pixels[i], Math.Max(pixels[i + 1], pixels[i + 2])) > pixels[i + 3])
				{
					throw new InvalidDataException("透明通道错误");
				}
			}
		}
		Require(still.SequenceEqual(gpu.Readback(frame)), "撤销动效后恢复静止像素");
		VerifyClickWaves(gpu);
		VerifyFlights(gpu);
		VerifyHover(gpu, frame with { Margin = 12, Style = GlassStyle.Standard });
	}

	static void VerifyHover(GlassDevice gpu, GlassFrame frame)
	{
		var style = frame.Style!;
		long tick = System.Diagnostics.Stopwatch.Frequency;
		long At(int ms) => tick + tick * ms / 1000;
		var entry = new GlassHover().Move(true, tick, style);
		var hover = frame with { Transition = new GlassTransition { Hover = entry } };
		var rise = hover.Resolve(At(80), out bool rising);
		var peak = hover.Resolve(At(200), out _);
		var held = hover.Resolve(At(900), out bool settled);
		Require(rising && !settled && rise.Motion.Elastic.Y is > 0 and < 1 && peak.Motion.Elastic.Y > 1.1f && held.Motion.Elastic.Y == 0 && held.Hover == 1,
				"悬停弹起一次后恢复原位，保留高光并停止调度");
		int Edge(GlassFrame sample)
		{
			var pixels = gpu.Readback(sample);
			return Enumerable.Range(0, frame.Height).First(y => pixels[4 * (y * frame.Width + frame.Width / 2) + 3] >= 240);
		}
		int home = Edge(frame), high = Edge(peak), steady = Edge(held);
		Console.WriteLine($"悬停顶部轮廓，静止 {home}，峰值 {high}，停留 {steady}，缩放 {frame.Scale}");
		Require(high <= home - 2 && steady == home && Edge(peak with { Style = style with { Lift = 0 } }) == home
				&& gpu.Readback(held).SequenceEqual(gpu.Readback(frame with { Hover = 1 })),
				"悬停顶部轮廓保留首次弹起幅度，停留时与原尺寸和同等光照的整帧像素一致");
		var leaving = hover with { Transition = new GlassTransition { Hover = entry.Move(false, At(900), style) } };
		var fade = leaving.Resolve(At(970), out bool fading);
		Require(fading && fade.Hover is > 0 and < 1 && fade.Motion.Elastic.Y == 0 && Edge(fade) == home
				&& gpu.Readback(leaving.Resolve(At(1200), out _)).SequenceEqual(gpu.Readback(frame)),
				"归位后移出只淡掉高光，不触发二次缩放");
		var mid = entry.Move(false, At(340), style);
		var midway = hover with { Transition = new GlassTransition { Hover = mid } };
		var back = hover with { Transition = new GlassTransition { Hover = mid.Move(true, At(390), style) } };
		Require(gpu.Readback(hover.Resolve(At(340), out _)).SequenceEqual(gpu.Readback(midway.Resolve(At(340), out _)))
				&& gpu.Readback(midway.Resolve(At(390), out _)).SequenceEqual(gpu.Readback(back.Resolve(At(390), out _)))
				&& gpu.Readback(back.Resolve(At(1050), out _)).SequenceEqual(gpu.Readback(held)), "收回途中移出再移入，切换瞬间连续并最终归位");
		var reverse = frame with { Transition = new GlassTransition { Hover = entry.Move(false, At(80), style) } };
		var rest = reverse.Resolve(At(900), out bool returning);
		Require(gpu.Readback(rise).SequenceEqual(gpu.Readback(reverse.Resolve(At(80), out _))) && !returning
				&& gpu.Readback(frame).SequenceEqual(gpu.Readback(rest)), "回弹途中移开无跳变，收尾逐像素归位");
		var basic = hover with { Quality = GlassQuality.Standard with { Motion = 1 } };
		var disabled = hover with { Quality = GlassQuality.Standard with { Motion = 0 } };
		Require(basic.Resolve(At(200), out _).Motion.Elastic.Y < 0.5f && disabled.Resolve(At(80), out bool active).Motion.Elastic.Y == 0 && !active,
				"轻微动效缩小抬升，关闭动效后无弹跳");
	}

	static void VerifyClickWaves(GlassDevice gpu)
	{
		var tick = System.Diagnostics.Stopwatch.Frequency;
		long At(int ms) => tick + tick * ms / 1000;
		var center = new Vector2(160, 140);
		var style = GlassStyle.Standard;
		var clicks = new GlassRipples().Press(center, tick, style, 2, 1);
		static Vector4[] Samples(GlassFrame sample)
		{
			Span<Vector4> waves = stackalloc Vector4[GlassRipples.Capacity];
			int count = sample.Motion.Clicks.Sample(sample.Motion.ClickTime, sample.Style!, sample.Quality?.Motion ?? 2, waves);
			return waves[..count].ToArray();
		}
		var flat = new GlassFrame(0, 0, 320, 280, 18, 1, 0.85f, 2, 0.08f, 1, 0, 0, 0, []) { Style = style };
		var wave = flat with { Transition = new GlassTransition { Clicks = clicks } };
		var quiet = gpu.Readback(flat);
		var initial = wave.Resolve(tick, out bool started);
		var end = wave.Resolve(At(1500), out bool running);
		Require(started && !running && quiet.SequenceEqual(gpu.Readback(initial)) && quiet.SequenceEqual(gpu.Readback(end)),
				"点击从静止起势，结束时停止调度并逐像素恢复");

		// 测量透明背景上反光与暗部的分布。直接检查着色器输出，不把波速公式复制到测试中。
		(double Radius, double Peak) Profile(int ms)
		{
			var pixels = gpu.Readback(wave.Resolve(At(ms), out _));
			double sum = 0, moment = 0, peak = 0;
			for (int y = 16; y < flat.Height - 16; y++)
			{
				for (int x = 16; x < flat.Width - 16; x++)
				{
					int offset = (y * flat.Width + x) * 4;
					int weight = Math.Abs(pixels[offset + 3] - quiet[offset + 3]);
					sum += weight;
					moment += weight * Vector2.Distance(new Vector2(x + 0.5f, y + 0.5f), center);
					peak = Math.Max(peak, weight);
				}
			}
			return (moment / Math.Max(sum, 1), peak);
		}

		var contact = gpu.Readback(wave.Resolve(At(17), out _));
		int startedHere = 0, outside = 0;
		for (int y = 0; y < flat.Height; y++)
		{
			for (int x = 0; x < flat.Width; x++)
			{
				int i = 4 * (y * flat.Width + x);
				float r = Vector2.Distance(new(x + 0.5f, y + 0.5f), center);
				if (r < 1 && contact[i + 3] > quiet[i + 3] + 8)
				{
					startedHere++;
				}
				if (r > 6 && !contact.AsSpan(i, 4).SequenceEqual(quiet.AsSpan(i, 4)))
				{
					outside++;
				}
			}
		}
		Require(startedHere == 4 && outside == 0 && Profile(17).Radius < Profile(45).Radius && Profile(45).Radius < Profile(90).Radius,
				"首帧落点中心四个像素可见，六像素之外保持静止，随后由内而外展开");

		var a = Profile(90);
		var b = Profile(250);
		var c = Profile(410);
		Require(a.Radius > 5 && b.Radius > a.Radius && c.Radius > b.Radius && b.Radius - a.Radius > c.Radius - b.Radius
				&& a.Peak > b.Peak && b.Peak > c.Peak && c.Peak > 0, "无取景时点击水波仍可见，向外减速并逐渐衰减");
		var other = center + new Vector2(56, 0);
		var second = wave with { Transition = new GlassTransition { Clicks = clicks.Press(other, At(130), style, 2, 1) } };
		var onlySecond = wave with { Transition = new GlassTransition { Clicks = new GlassRipples().Press(other, At(130), style, 2, 1) } };
		var old = wave.Resolve(At(130), out _);
		var overlap = second.Resolve(At(220), out _);
		Require(gpu.Readback(old).SequenceEqual(gpu.Readback(second.Resolve(At(130), out _))) && Samples(overlap) is [_, { W: > 0 }]
				&& !gpu.Readback(overlap).SequenceEqual(gpu.Readback(onlySecond.Resolve(At(220), out _))),
				"再次按下时旧波连续，随后两处波面共同影响实际像素");
		var one = gpu.Readback(wave.Resolve(At(220), out _));
		var two = gpu.Readback(onlySecond.Resolve(At(220), out _));
		var both = gpu.Readback(overlap);
		int stronger = 0, weaker = 0;
		for (int i = 3; i < both.Length; i += 4)
		{
			if (one[i] < quiet[i] + 5 || two[i] < quiet[i] + 5)
			{
				continue;
			}
			if (both[i] > Math.Max(one[i], two[i]) + 8)
			{
				stronger++;
			}
			if (both[i] + 4 < Math.Min(one[i], two[i]))
			{
				weaker++;
			}
		}
		Console.WriteLine($"相交区域比任一单波强的像素 {stronger}，比任一单波弱的像素 {weaker}");
		Require(stronger > 20 && weaker > 20, "相交区域同时出现增强与相消");
		var reduced = second with { Quality = GlassQuality.Standard with { Motion = 1 } };
		var light = reduced.Resolve(At(220), out _);
		var disabled = second with { Quality = GlassQuality.Standard with { Motion = 0 } };
		var zero = wave with { Style = style with { Ripple = 0 } };
		Require(Samples(light)[0].W > 0 && Samples(light)[0].W < Samples(overlap)[0].W
				&& disabled.Resolve(At(220), out var disabledActive).Motion == default && !disabledActive
				&& zero.Resolve(At(90), out var zeroActive).Motion == default && !zeroActive, "轻微动效降低波纹强度，关闭动效或强度为零时不调度");
		var fast = wave with { Style = style with { Speed = 200 } };
		var slowFade = wave with { Style = style with { Decay = 10 } };
		Require(Samples(fast.Resolve(At(125), out _))[0] == Samples(wave.Resolve(At(250), out _))[0]
				&& Samples(slowFade.Resolve(At(410), out _))[0].W > Samples(wave.Resolve(At(410), out _))[0].W, "动画速度和波纹衰减分别控制传播与余波");

		var train = new GlassRipples();
		int outerFrames = 0, peakOuter = 0;
		for (int n = 0; n < 32; n++)
		{
			train = train.Press(center, At(50 * n), style, 2, 1);
			var snapshot = flat with { Transition = new GlassTransition { Clicks = train } };
			var pixels = gpu.Readback(snapshot.Resolve(At(50 * n + 23), out _));
			int outer = 0;
			for (int y = 16; y < flat.Height - 16; y++)
			{
				for (int x = 16; x < flat.Width - 16; x++)
				{
					if (Vector2.DistanceSquared(center, new Vector2(x + 0.5f, y + 0.5f)) < 75 * 75)
					{
						continue;
					}
					int offset = (y * flat.Width + x) * 4 + 3;
					if (Math.Abs(pixels[offset] - quiet[offset]) > 3)
					{
						outer++;
					}
				}
			}
			peakOuter = Math.Max(outer, peakOuter);
			if (n >= 10 && outer > 100)
			{
				outerFrames++;
			}
		}
		Console.WriteLine($"每 50 毫秒点击，75 像素外有效波纹 {outerFrames}/22 帧，单帧最多 {peakOuter} 像素");

		Require(outerFrames == 22, "持续快速连点期间外圈水波连续可见");
		var finished = flat with { Transition = new GlassTransition { Clicks = train } };
		Require(quiet.SequenceEqual(gpu.Readback(finished.Resolve(At(3100), out bool live))) && !live, "连点结束后所有波纹自然消散并停止绘制");

		foreach (int detail in new[] { 1, 2 })
		{
			var slow = style with { Speed = 30, Decay = 10 };
			var pulses = new GlassRipples();
			for (int n = 0; n < 90; n++)
			{
				var tap = new Vector2(30 + 50 * (n % 5), 35 + 40 * (n / 5 % 4));
				pulses = pulses.Press(tap, At(n * 20), slow, detail, 2);
			}
			var burst = flat with
			{
				Style = slow, Quality = GlassQuality.Standard with { Motion = detail },
				Transition = new GlassTransition { Clicks = pulses },
			};
			var sampled = Samples(burst.Resolve(At(1800), out _));
			Require(sampled.Length == (detail == 1 ? 4 : GlassRipples.Capacity) && sampled[^1].Z > 0.53f
					&& sampled[0].Z < 0.01f && sampled.All(v => v.W is > 0 and <= 1),
					$"慢速多点高频连击保留首道波和最新落点，动效档 {detail} 最多 {sampled.Length} 道");
		}

		var lines = flat with { Screens = [GlassDevice.SampleImage(1)], Shine = 0, Quality = GlassQuality.Standard with { Lighting = 0 } };
		var refracted = lines with { Transition = wave.Transition };
		Require(!gpu.Readback(lines).SequenceEqual(gpu.Readback(refracted.Resolve(At(130), out _))), "关闭反光后仍有局部壁纸折射");
	}

	public static void Surfaces(GlassDevice gpu, nint hwnd, GlassFrame frame)
	{
		using var surface = new GlassDevice.Surface(gpu, hwnd, frame);
		foreach (int percent in GlassQuality.Sizes)
		{
			for (int aa = 0; aa <= 3; aa++)
			{
				var q = new GlassQuality { Percent = percent, Antialias = aa, Samples = aa % 3 };
				surface.Present(frame with { Quality = q, Height = 46 + aa, Style = GlassStyle.Standard });
			}
		}
		Require(true, "6 档渲染比例、4 档抗锯齿与交换链变换");
	}
}
