using MyDesktop.Services;

namespace MyDesktop.Native;

internal sealed unsafe partial class GlassDevice
{
	// 只使用虚拟布局和内存色块，不枚举用户显示器，也不启动显示器取景。
	static void VerifyDisplays(Action<bool, string> require)
	{
		var a = new GlassSource(101, true, -1920, 0, 1920, 1080, 0, false);
		var b = a with { Handle = 102, Left = 0, Width = 2560, Height = 1440, Hdr = true };
		var top = a with { Handle = 103, Top = -1080 };
		GlassSource[] sources = [a, b, top];
		var plan = new GlassDisplayPlan();
		var f = new GlassFrame(-460, 400, 160, 120, 10, 1, 1, 0, 0, 1, 0, 0, 0, []) { Moving = true, Margin = 10, Fence = 1 };
		GlassDemand Demand(GlassSource s) => plan.Demand(s, [f], false);
		void Move(int x, int y, long now)
		{
			f = f with { Left = x, Top = y };
			plan.Move(sources, [f], now);
		}

		Move(-460, 400, 0);
		require(Demand(a) == GlassDemand.Live && Demand(b) == GlassDemand.Idle && Demand(top) == GlassDemand.Idle, "只启用所在屏幕");
		Move(-396, 400, 16);
		require(Demand(b) == GlassDemand.Prepare && Demand(top) == GlassDemand.Idle, "快速靠近时按速度预热唯一目标屏");
		Move(-395, 400, 48);
		require(Demand(b) == GlassDemand.Prepare, "快速拖动后减速仍保留目标屏预热");
		Move(-395, 402, 64);
		require(Demand(b) == GlassDemand.Prepare, "短暂沿边界平移不重建帧池");
		Move(-406, 400, 80);
		require(Demand(b) == GlassDemand.Idle, "折返立即撤销预热");
		f = f with { Scale = 1.5f };
		Move(-332, 400, 800);
		require(Demand(b) == GlassDemand.Prepare && plan.Demand(b, [f], true) == GlassDemand.Idle, "混合 DPI 慢拖按 DIP 预热，暂停时不预热");
		Move(-332, 400, 1400);
		require(Demand(b) == GlassDemand.Idle, "停在边界不持续占用副屏帧池");
		Move(-150, 400, 1450);
		require(Demand(b) == GlassDemand.Prepare, "仅投影进入另一屏时不读帧");
		f = f with { Moving = false };
		Move(-150, 400, 1451);
		require(Demand(b) == GlassDemand.Idle, "在边界松手撤销准备");
		f = f with { Moving = true };
		Move(-149, 400, 1460);
		require(Demand(a) == GlassDemand.Live && Demand(b) == GlassDemand.Live, "一列实景进入便按物理交集同时取景");
		Move(-9, 400, 1470);
		require(Demand(a) == GlassDemand.Idle && Demand(b) == GlassDemand.Live, "完全离开后原屏仅余投影即可释放");
		var other = f with { Fence = 2, Left = -500 };
		require(plan.Demand(a, [f, other], false) == GlassDemand.Live && plan.Demand(a, [other with { Fence = 0 }], false) == GlassDemand.Idle,
				"有其他分区仍保留原屏，装饰和后台标签不占用通道");
		var paused = other with { Motion = new() { State = new(0, 0, 1, 0) }, Quality = new() { Fullscreen = 2 } };
		require(plan.Demand(a, [f, paused], false) == GlassDemand.Pause && plan.Demand(b, [f, paused], false) == GlassDemand.Live
				&& plan.Demand(a, [paused with { Quality = new() { Fullscreen = 1 } }], false) == GlassDemand.Reduced, "全屏暂停和限帧按显示器独立判断");
		Move(-600, 500, 1600);
		Move(-600, 80, 1640);
		require(Demand(top) == GlassDemand.Prepare, "负坐标上方屏预热");
		plan.Move([a], [f], 1645);
		require(Demand(top) == GlassDemand.Idle && Demand(a) == GlassDemand.Live, "热拔出与缩小手动范围均取消预热");
		Move(-600, -70, 1660);
		require(Demand(top) == GlassDemand.Live && Demand(a) == GlassDemand.Live && Demand(b) == GlassDemand.Idle, "上下拼接只使用相交屏幕");
		require(plan.Demand(a with { Monitor = false }, [f], false) == GlassDemand.Idle, "窗口来源不能替代显示器");
		plan.Move(sources, [], 1670);
		require(plan.Demand(top, [], false) == GlassDemand.Idle && plan.Demand(a, [], false) == GlassDemand.Idle, "无分区时释放全部通道");

		var frame = f with { Left = -80, Top = 0, Margin = 0, Scale = 1, Moving = false };
		var l = new GlassOcclusion();
		var r = new GlassOcclusion();
		GlassCoverage Scan(GlassOcclusion v, GlassSource source, bool cover)
		{
			v.Begin(source, [frame]);
			if (cover)
			{
				v.Obstacle(22, 123, source.Bounds, false, false);
			}
			v.OwnWindow(frame.Fence, true);
			v.Complete(true);
			return v.Finish(true, 1, 1);
		}
		require(Scan(l, a, true).Covered == 1 && Scan(r, b, false).Active == 1 && !l.CanCapture(true) && r.CanCapture(true),
				"同一跨屏分区左边被挡只暂停左屏");
		Scan(l, a, false);
		RECT[] left = l.Regions(frame.Fence)!, right = r.Regions(frame.Fence)!;
		require(left is [var la] && right is [var ra] && la.Right == ra.Left && la.Width + ra.Width == 160, "跨屏遮挡裁剪无重叠、无空洞");

		using var gpu = new GlassDevice();
		GlassImage Solid(int x, int y, byte blue)
		{
			var image = new GlassImage(x, y, 160, 120, new byte[160 * 120 * 4]);
			for (int i = 0; i < image.Pixels.Length; i += 4)
			{
				image.Pixels[i] = blue;
				image.Pixels[i + 3] = 255;
			}
			return image;
		}
		GlassPanel Panel(GlassImage image, RECT[] areas)
		{
			gpu._displays.Add(image, (gpu.Texture(image), false));
			return new GlassPanel(image, areas);
		}
		static byte Blue(byte[] pixels, int x, int y = 60) => pixels[(160 * y + x) * 4];
		try
		{
			var first = Panel(Solid(-160, 0, 48), left);
			var second = Panel(Solid(0, 0, 192), right);
			frame = frame with { Panels = [first, second], Screens = [Solid(-80, 0, 96)] };
			var split = gpu.SyntheticPixels(frame);
			require(Blue(split, 79) == 48 && Blue(split, 80) == 192 && gpu._live == null, "双路纹理在负坐标交界逐像素接合，提交后解除绑定");
			var swapped = gpu.SyntheticPixels(frame with { Panels = [second, first] });
			require(split.SequenceEqual(swapped), "显示器枚举顺序不改变跨屏画面");
			var fallback = gpu.SyntheticPixels(frame with { Panels = [first], LiveAreas = left });
			require(Blue(fallback, 79) == 48 && Blue(fallback, 80) == 96, "副屏失效只在该侧恢复静态底图");
			var partial = gpu.SyntheticPixels(frame with { Panels = [first, second with { Areas = [new RECT(20, 0, 80, 120)] }] });
			require(Blue(partial, 79) == 48 && Blue(partial, 88) == 0 && Blue(partial, 105) == 192, "被挡局部不绘制旧纹理或静态底图");
			var upper = Panel(Solid(-80, -120, 30), [new RECT(-80, -60, 80, 0)]);
			var lower = Panel(Solid(-80, 0, 160), [new RECT(-80, 0, 80, 60)]);
			var stacked = gpu.SyntheticPixels(frame with { Top = -60, Panels = [upper, lower], Screens = [] });
			require(Blue(stacked, 80, 59) == 30 && Blue(stacked, 80, 60) == 160, "竖排负坐标双路合成无接缝");
			bool denied = false;
			try
			{
				gpu.Readback(frame);
			}
			catch (InvalidOperationException)
			{
				denied = true;
			}
			require(denied, "正式读回接口拒绝多屏取景");
		}
		finally
		{
			gpu._displays.Clear();
		}
	}
}
