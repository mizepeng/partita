using MyDesktop.Services;

namespace MyDesktop.Native;

internal sealed unsafe partial class GlassDevice
{
	// 使用合成 Z 序和显存色块，覆盖实际分区判断、回退、恢复及着色器路径。无需桌面内容。
	public static void VerifyOcclusion()
	{
		static void Require(bool condition, string description)
		{
			if (!condition)
			{
				throw new InvalidOperationException(description);
			}
			Console.WriteLine("通过 " + description);
		}

		var screen = new GlassSource(90, true, -320, -30, 320, 120, 0, false);
		Require((screen with { Hdr = true, Borderless = true }).ForLookup() == screen && (screen with { Handle = 91 }).ForLookup() != screen,
				"取景范围复核忽略会话选项，仍识别来源变化");
		VerifyDisplays(Require);
		var a = new GlassFrame(-320, -30, 160, 120, 14, 1, 1, 2, 0.05f, 1, 0, 0, 0, []) { Fence = 1, Margin = 12 };
		var b = a with { Left = -160, Fence = 2 };
		var view = new GlassOcclusion();
		var left = new RECT(-305, -14, -285, 12);
		var wholeLeft = new RECT(-320, -30, -160, 90);
		var both = new RECT(-320, -30, 0, 90);
		var right = new RECT(-129, -11, -21, 73);
		void Begin() => view.Begin(screen, [a, b, a with { Fence = 0 }, b with { Fence = 3, Left = 0 }]);
		GlassCoverage End(long now, long frame, bool excluded = true, bool valid = true)
		{
			view.OwnWindow(1, true);
			view.OwnWindow(2, true);
			view.Complete(valid);
			return view.Finish(excluded, now, frame);
		}

		Begin();
		Require(End(1, 1).Active == 2, "独立分区计数排除其他屏幕和装饰层");
		var shownA = a with { LiveAreas = view.Regions(1) };
		var shownB = b with { LiveAreas = view.Regions(2) };
		var waitingA = a with { PointerX = 55, Hover = 1 };
		bool Keep(GlassFrame shown, GlassFrame next, long time, long elapsed) => view.CanKeepPresentation(screen, shown, next, time, elapsed);
		Begin();
		view.OwnWindow(33, true);
		Require(End(2, 0).Waiting == 2 && view.Own.Contains(33) && Keep(shownA, waitingA, 1, 16)
				&& Keep(shownB, b, 1, 16), "提示窗出现时等候新一轮取景，两区均保留已显示的画面");
		Begin();
		Require(End(3, 0).Waiting == 2 && !view.Own.Contains(33) && Keep(shownA, waitingA, 1, 64)
				&& !Keep(shownA, waitingA, 0, 0) && !Keep(shownA, waitingA, 1, 151),
				"提示窗退出不闪烁，冷启动和超过时限不保留");
		Require(!Keep(shownA, waitingA with { Left = -319 }, 1, 1)
				&& !Keep(shownA, waitingA with { Width = 150 }, 1, 1)
				&& !Keep(shownA, waitingA with { Backdrop = 9 }, 1, 1), "移动、缩放或背景替换时撤下旧画面");
		Begin();
		view.Obstacle(34, 112, left, false, false);
		End(4, 0);
		Require(!Keep(shownA, waitingA, 1, 32) && Keep(shownB, b, 1, 32), "局部遮挡只撤下相交分区的旧画面");
		Begin();
		End(5, 0, valid: false);
		Require(!Keep(shownB, b, 1, 32), "遍历不完整时不能保留旧画面");
		view.Reset();
		Begin();
		End(1, 1);
		using var gpu = new GlassDevice();
		var frame = new GlassImage(-320, -30, 320, 120, new byte[320 * 120 * 4]);
		(byte[] Left, byte[] Right) Draw(byte value, long timestamp, RECT masked = default)
		{
			var next = frame with { Pixels = new byte[frame.Pixels.Length] };
			for (int i = 0; i < next.Pixels.Length; i += 4)
			{
				next.Pixels[i] = masked.Contains(new POINT(next.Left + i / 4 % next.Width, next.Top + i / 4 / next.Width)) ? (byte)250 : value;
				next.Pixels[i + 3] = 255;
			}
			gpu.UseLive(next, gpu.Texture(next), false, true);
			try
			{
				return (gpu.SyntheticPixels(a with
				{
					SuppressLive = !view.Allows(1, timestamp), LiveAreas = view.Regions(1),
					Strength = -1.5f, Softness = 16, Dispersion = 0.35f, Style = new() { Width = 46, Thickness = 200, CenterZoom = -60, Ice = 100 },
				}), gpu.SyntheticPixels(b with { SuppressLive = !view.Allows(2, timestamp), LiveAreas = view.Regions(2) }));
			}
			finally
			{
				gpu.UseLive(null, 0, false);
			}
		}

		var unblocked = Draw(40, 1);
		Begin();
		view.Obstacle(10, 111, wholeLeft, false, false);
		var partial = End(2, 2);
		var dark = Draw(80, 2);
		var bright = Draw(230, 3);
		Require(partial.Covered == 1 && partial.Active == 1 && view.CanCapture(false) && !unblocked.Left.SequenceEqual(dark.Left)
				&& dark.Left.SequenceEqual(bright.Left) && !dark.Right.SequenceEqual(bright.Right), "左区完全被挡立即撤下旧图，右区持续更新实际像素");
		Begin();
		Require(End(5, 4).Waiting == 1 && !view.Allows(1, 4) && view.Allows(2, 4), "遮挡移开后丢弃旧帧，其他分区不等候");
		Begin();
		Require(End(6, 5).Active == 2 && !Draw(200, 5).Left.SequenceEqual(dark.Left), "恢复后只用解除遮挡后的新帧");
		Begin();
		view.OwnWindow(1, true);
		view.Obstacle(11, 112, both, false, false);
		view.OwnWindow(2, true);
		view.Complete(true);
		Require(view.Finish(true, 7, 7).Covered == 1 && view.Allows(1, 7) && !view.Allows(2, 7), "位于两个分区之间的窗口仅遮挡下层");
		Begin();
		view.Obstacle(12, 113, both, false, false);
		Require(End(8, 8).PausedStatus == GlassFeedStatus.Occluded && !view.CanCapture(false), "全部被挡时停止共享取景");
		Begin();
		view.Obstacle(13, 114, right, true, false);
		Require(End(9, 9, false).Unknown == 1 && view.Allows(1, 9) && !view.Allows(2, 9), "未能排除覆盖层时只保护相交分区");
		Begin();
		view.Obstacle(13, 114, right, true, false);
		Require(End(10, 10).Active == 2, "已核实排除的覆盖层不再暂停分区");
		Begin();
		view.Obstacle(14, 0, left, false, true);
		Require(End(11, 11).Unknown == 1 && view.Allows(2, 11), "窗口信息不全时区分核实失败和真实遮挡");
		Begin();
		Require(End(12, 12, valid: false).PausedStatus == GlassFeedStatus.Checking && !view.Allows(1, 12), "遍历失败时不误报被挡或显示不可信画面");
		view.Begin(screen, [a with { Height = 45 }, b]);
		view.Obstacle(15, 115, new RECT(-300, 4, -250, 79), false, false);
		view.Obstacle(16, 116, new RECT(-320, -30, -309, -10), false, false);
		Require(End(13, 13).Active == 2, "卷起后不把隐藏内容和阴影当作取景区");
		view.Begin(screen, [a with { Left = -65 }]);
		view.Obstacle(17, 117, new RECT(8, 0, 27, 39), false, false);
		Require(End(14, 14).Active == 1, "跨屏分区只检测所选显示器内的交集");
		Begin();
		view.Obstacle(18, 118, left, true, false);
		view.Obstacle(19, 119, wholeLeft, false, false);
		Require(End(15, 15, false) is { Active: 1, Covered: 1, Unknown: 0 }, "同一分区同时遇到浮层和普通窗口时只计一次真实遮挡");
		Begin();
		view.OwnWindow(2, true);
		view.Complete(true);
		Require(view.Finish(false, 16, 16) is { Active: 1, Unknown: 1 } && view.Allows(2, 16), "前景窗口短暂消失时只影响对应分区");

		view.Reset();
		var middle = new RECT(-270, 10, -210, 48);
		Begin();
		view.Obstacle(44, 220, middle, false, false);
		Require(End(30, 30) is { Active: 2, Partial: 1, Covered: 0 } && view.Allows(1, 30) && view.Allows(2, 30), "遮住中央只裁掉交集，两个分区都能刷新");
		var copies = view.Copies(true);
		Require(copies.Count == 5 && copies.All(r => !r.IntersectsWith(middle))
				&& copies.Sum(r => r.Width * r.Height) == 136 * 96 * 2 - middle.Width * middle.Height, "显示器仅复制分区可见像素，不复制遮挡和投影");
		var normal = Draw(50, 30);
		var changed = Draw(200, 30);
		int center = (160 * 60 + 80) * 4;
		Require(normal.Left[center + 3] == 0 && changed.Left[center + 3] == 0 && !normal.Left.SequenceEqual(changed.Left)
				&& !normal.Right.SequenceEqual(changed.Right), "实际像素验证被挡块未着色，左区余下部分与右区持续刷新");
		Require(normal.Left.SequenceEqual(Draw(50, 30, middle).Left), "大幅色散、柔化与折射不会将遮挡内容带入可见块");
		Begin();
		Require(End(31, 30).Partial == 1 && Draw(50, 30).Left[center + 3] == 0, "移开遮挡时不从旧帧恢复刚露出的像素");
		Begin();
		Require(End(32, 31).Partial == 0 && Draw(50, 31).Left[center + 3] > 0, "收到安全新帧后恢复完整画面");
		Begin();
		view.Obstacle(45, 221, middle, false, false);
		view.Obstacle(46, 222, left, false, false);
		Require(End(33, 33).Partial == 1 && view.Regions(1)!.All(r => !r.IntersectsWith(left) && !r.IntersectsWith(middle)), "多个窗口只扣除各自相交范围");
		Begin();
		for (int i = 0; i < 14; i++)
		{
			view.Obstacle(50 + i, 223, new RECT(-305 + i * 8, -30, -302 + i * 8, 90), false, false);
		}
		Require(End(34, 34).Covered == 1 && !view.Allows(1, 34) && view.Allows(2, 34), "碎片过多时仅回退受影响分区");

		// 模拟 100 纳秒制的帧时间领先核验时刻 3.53 毫秒，一毫秒后仍只有同一张旧帧。
		view.Reset();
		Begin();
		view.Obstacle(62, 229, middle, false, false);
		End(1000000, 1035300);
		Begin();
		var retained = End(1010000, 1035300);
		bool partialHeld = retained.Partial == 1 && view.Regions(1)!.All(r => !r.IntersectsWith(middle)) && view.Allows(2, 1035300);
		Begin();
		view.Obstacle(62, 229, wholeLeft, false, false);
		End(1100000, 1135300);
		Begin();
		var reopened = End(1110000, 1135300);
		bool wholeHeld = reopened.Waiting == 1 && !view.Allows(1, 1135300) && view.Allows(2, 1135300);
		Console.WriteLine($"帧时间超前 3.53 毫秒，旧帧保护局部={partialHeld}，整区={wholeHeld}");
		Require(partialHeld && wholeHeld, "超前的旧帧不能解锁刚露出的局部和整区，未遮挡分区仍可用");
		Begin();
		Require(End(1150000, 1140000).Active == 2, "新帧越过解除遮挡时间和旧帧后恢复");

		view.Reset();
		nint[] group = [1, 20, 2, 21];
		var tab = a with { Backdrop = 20, TabWindows = group };
		GlassCoverage Switch(GlassFrame active, long time, long available, bool preparing = false, bool blocked = false)
		{
			var other = active.Fence == 1 ? 2 : 1;
			view.Begin(screen, [active, active with { Fence = 0 }]);
			if (blocked)
			{
				view.Obstacle(31, 130, wholeLeft, false, false);
			}
			view.OwnWindow(active.Fence, true);
			view.OwnWindow(20, true);
			if (preparing)
			{
				view.OwnWindow(other, false);
			}
			else
			{
				view.HiddenWindow(other);
			}
			view.HiddenWindow(21);
			view.HiddenWindow(99);
			view.Complete(true);
			return view.Finish(false, time, available);
		}

		var next = tab with { Fence = 2 };
		Require(Switch(tab, 20, 20).Active == 1 && view.Own.SequenceEqual([1, 2, 20, 21]) && view.Visible.SequenceEqual([1, 20]),
				"同组标签预先排除，兼容名单只列可见窗口，无关隐藏窗口不加入");
		Require(Switch(tab, 21, 20, preparing: true) is { Total: 1, Active: 1 } && view.Own.SequenceEqual([1, 2, 20, 21])
				&& view.Visible.SequenceEqual([1, 2, 20]), "预热中的新标签不重复计入分区，排除名单不变");
		Require(Switch(next, 22, 20).Active == 1 && view.Own.SequenceEqual([1, 2, 20, 21]) && view.Allows(2, 20) && !view.Allows(1, 20),
				"同一背景移交给新前景后无需等待新帧");
		Require(Switch(tab, 23, 22, blocked: true).Covered == 1 && !view.Allows(1, 22) && Switch(next, 24, 23).Waiting == 1 && !view.Allows(2, 23),
				"标签交接仍检查遮挡并保留旧帧隔离");
		Require(Switch(next, 25, 25).Active == 1 && Switch(tab with { Left = tab.Left + 2 }, 26, 25).Waiting == 1,
				"换到不同位置的标签不继承先前取景区的画面");

		view.Reset();
		// 用与真实取景相同的采样和绘制路径对照交接前后的像素，不读取任何外部画面。
		byte[] TabPixels(GlassFrame active, byte level, long timestamp)
		{
			var source = frame with { Pixels = new byte[frame.Pixels.Length] };
			for (int i = 0; i < source.Pixels.Length; i += 4)
			{
				source.Pixels[i] = level;
				source.Pixels[i + 3] = 255;
			}
			gpu.UseLive(source, gpu.Texture(source), false, true);
			try
			{
				return gpu.SyntheticPixels(active with { SuppressLive = !view.Allows(active.Fence, timestamp), LiveAreas = view.Regions(active.Fence) });
			}
			finally
			{
				gpu.UseLive(null, 0, false);
			}
		}
		Switch(tab, 36, 36);
		var oldPixels = TabPixels(tab, 80, 36);
		Switch(next, 37, 36);
		Require(oldPixels.SequenceEqual(TabPixels(next, 80, 36)) && oldPixels[center + 3] == 255, "同一取景帧交接时玻璃背景逐像素一致且没有透明空帧");
		view.Reset();
		var opening = tab with { Height = 58 };
		Require(Switch(opening, 40, 40).Active == 1 && Switch(next, 41, 40) is { Active: 1, Partial: 1, Waiting: 0 }
				&& view.Regions(2) is [{ Height: 34 }] && !view.Allows(1, 40), "展开途中标签换手不清空原取景区，新露出部分暂不读取");
		var transitioning = TabPixels(next, 80, 40);
		int strip = (160 * 27 + 80) * 4;
		Require(transitioning[strip + 3] == 255 && transitioning[strip] == oldPixels[strip] && transitioning[center + 3] == 0,
				"展开途中原有区域持续显示，未核验的新区域不绘制旧帧");
		Require(Switch(next, 42, 41) is { Active: 1, Partial: 0 } && view.Regions(2) is [{ Height: 96 }], "首个安全新帧补齐展开区域");
		var resumed = TabPixels(next, 220, 41);
		Require(resumed[center + 3] == 255 && resumed[center] > oldPixels[center] && resumed[strip] > transitioning[strip],
				"收到新帧后已展开和刚露出的区域同时更新");
		Require(Switch(tab, 43, 42, blocked: true).Covered == 1 && !view.Allows(1, 42), "展开换手后真实遮挡仍立即撤下旧画面");
		view.Reset();
		Switch(tab, 50, 50);
		Require(Switch(next with { Backdrop = 21 }, 51, 50).Waiting == 1 && !view.Allows(2, 50), "更换背景窗口时不可沿用其他表面的取景授权状态");

		var preview = a with { Fence = 100, Backdrop = 101, PreviewBase = 102, Margin = 0 };
		void Layers(GlassFrame window, bool complete)
		{
			view.Begin(screen, [window]);
			view.OwnWindow(100, true);
			view.OwnWindow(101, true);
			view.OwnWindow(102, complete);
			view.OwnWindow(1, true);
			view.OwnWindow(2, true);
			view.Obstacle(14, 450, both, false, false);
			view.Complete(true);
		}
		Layers(preview, false);
		Require(!view.CanCapture(true) && view.Copies(true).Count == 0, "预览底层窗口缺失时不允许采集");
		Layers(preview, true);
		Require(view.Own is [100, 101, 102] && view.Copies(true) is [var copy] && copy.Equals(wholeLeft) && view.Finish(true, 60, 60).Active == 1,
				"预览只排除自身三层，保留下方其他应用、格律分区和图标");
		Layers(preview with { Left = -60 }, true);
		Require(view.Copies(true) is [{ Width: 60, Right: 0 }] && view.Finish(true, 61, 60).Waiting == 1, "预览跨屏只取获准交集，移动后等待新帧");
		Layers(preview with { Left = 0 }, true);
		Require(!view.CanCapture(true) && view.Copies(true).Count == 0, "离开获准显示器即停采");

		// 用两张不同的合成色条模拟前后两帧，复用真实着色器和显示器纹理裁剪路径。
		byte[] SamplePreview(byte phase, float strength, float frost, byte outside = 248)
		{
			var nextImage = frame with { Pixels = new byte[frame.Pixels.Length] };
			for (int i = 0; i < nextImage.Pixels.Length; i += 4)
			{
				int x = i / 4 % nextImage.Width;
				nextImage.Pixels[i] = x is < 8 or >= 150 ? outside : (byte)(((x + phase) / 6 % 2) * 220);
				nextImage.Pixels[i + 3] = 255;
			}
			gpu.UseLive(nextImage, gpu.Texture(nextImage), false, true);
			try
			{
				return gpu.SyntheticPixels(preview with
				{
					LiveAreas = [new RECT(-312, -30, -170, 90)], Strength = strength, Softness = 0, FrostScale = frost,
				});
			}
			finally
			{
				gpu.UseLive(null, 0, false);
			}
		}
		var warped = SamplePreview(0, 1, 0);
		Require(!warped.SequenceEqual(SamplePreview(0, 0, 0)) && !warped.SequenceEqual(SamplePreview(3, 1, 0)), "预览随背景变化，折射强度改变真实输出像素");
		var blur = SamplePreview(0, 0, 1);
		Require(blur[(60 * 160 + 78) * 4] is > 20 and < 200 && !blur.SequenceEqual(SamplePreview(3, 0, 1)), "实时毛玻璃混合相邻颜色且响应背景变化");
		Require(blur.SequenceEqual(SamplePreview(0, 0, 1, 0)) && warped.SequenceEqual(SamplePreview(0, 1, 0, 0)), "两种材质都不读入遮挡区域外的测试色");

		view.Reset();
		view.ContentWindows = [1, 2, 3, 4];
		view.Begin(screen, [tab]);
		var wallpaper = screen with { Monitor = false };
		Require(view.IsContent(screen, 3) && !view.IsContent(screen, 1) && !view.IsContent(screen, 2)
				&& !view.IsContent(screen, 5) && !view.IsContent(wallpaper, 3), "显示器只放行登记的独立前景，排除玻璃、同组标签和未登记的自有窗口");
		var lower = b with { Left = a.Left + 44 };
		void Stack(int time, bool reverse = false, bool covered = false)
		{
			view.Begin(screen, [a, lower]);
			view.OwnWindow(reverse ? 2 : 1, true);
			if (covered)
			{
				view.Obstacle(24, 8, new RECT(-245, -30, -232, 90), false, false);
			}
			view.OwnWindow(reverse ? 1 : 2, true);
			view.Complete(true);
			view.Finish(true, time, time);
		}
		Stack(60);
		var plan = view.Layers(screen, 1, 60, null)!;
		Require(plan.Slices is [{ Window: 2, Area: { Left: -264, Right: -128 } }] && view.Layers(screen, 2, 60, null) == null
				&& ReferenceEquals(plan, view.Layers(screen, 1, 60, plan)), "仅为相交的下层可见块建立纹理，坐标与下层对齐");
		Require(view.Layers(wallpaper, 1, 60, plan) == null && !ReferenceEquals(plan, view.Layers(screen with { }, 1, 60, plan)),
				"取景换源不能沿用旧前景，单独取壁纸时不合成分区");

		var area = plan.Slices[0].Area;
		var layer = new GlassImage(area.Left, area.Top, 1, 1, [0, 0, 150, 150]);
		var decorated = a with { Overlay = new(plan, area, layer, [new(0, area, 0, 0)]) };
		var layeredFrame = decorated with { LiveAreas = view.Regions(1) };
		Require(Keep(layeredFrame, decorated, 60, 16) && !view.CanKeepPresentation(screen with { }, layeredFrame, decorated, 60, 16),
				"同源且下层交集不变时保留已合成的分区，换源不保留");
		// 下层没有图标和文字时只透出玻璃，同样依赖下层的位置和可见范围。
		var glassOnly = a with { Layers = plan, Below = 7, LiveAreas = view.Regions(1) };
		Require(Keep(glassOnly, a, 60, 16) && !view.CanKeepPresentation(screen with { }, glassOnly, a, 60, 16),
				"只透出下层玻璃时同样核对下层交集");
		var plain = TabPixels(a, 60, 60);
		var result = TabPixels(decorated, 60, 60);
		int outside = 4 * (160 * 60 + 36);
		Require(result[center + 2] > plain[center + 2] + 100 && result[center] < plain[center]
				&& result.AsSpan(outside, 4).SequenceEqual(plain.AsSpan(outside, 4)), "预乘前景仅在交集内进入真实着色器，保留下方透射色");
		Stack(61, covered: true);
		Require(!Keep(layeredFrame, decorated, 60, 32) && !Keep(glassOnly, a, 60, 32), "下层被部分遮挡时立即撤掉旧的下层玻璃和图标折射");
		var cut = view.Layers(screen, 1, 61, plan)!;
		Require(!ReferenceEquals(cut, plan) && cut.Slices.Length == 2 && cut.Slices.All(x => x.Area.Right <= -245 || x.Area.Left >= -232),
				"上下分区之间插入窗口时切掉被挡部分并作废旧图");
		Stack(62, reverse: true);
		Require(!Keep(layeredFrame, decorated, 60, 48), "上下分区交换时不能保留旧方向的折射");
		Require(view.Layers(screen, 1, 62, plan) == null && view.Layers(screen, 2, 62, null) is { Slices: [{ Window: 1 }] },
				"交换层级后立即清除旧方向，不产生双向递归");

		GlassLayers? CheckLens(params nint[] order)
		{
			view.Begin(screen, [a with { Backdrop = 17 }, lower]);
			foreach (nint window in order)
			{
				view.OwnWindow(window, true);
			}
			view.Complete(true);
			view.Finish(true, 70, 70);
			return view.Layers(screen, 1, 70, plan);
		}
		Require(CheckLens(1, 17, 2) != null && CheckLens(1, 2, 17) == null && CheckLens(17, 2, 1) == null,
				"实际前景位于上层玻璃背板之前时不重复折射，位于背板之后才允许合成");
		Require(ReferenceEquals(CheckLens(17, 1, 2), plan), "收起后分区先放下、背板还没跟上时，仍透出两者下面的分区");

		// 让前景重绘落后渲染一帧，模拟移动消息和 WPF 绘制交错。图标固定在屏幕坐标上，始终位于两分区交集内。
		GlassOverlay IconImage(GlassLayers layers)
		{
			var r = layers.Slices.Single().Area;
			var pixels = new byte[r.Width * r.Height * 4];
			for (int y = 25; y < 35; y++)
			{
				for (int x = -233; x < -223; x++)
				{
					int pixel = ((y - r.Top) * r.Width + x - r.Left) * 4;
					pixels[pixel + 2] = pixels[pixel + 3] = 255;
				}
			}
			return new(layers, r, new GlassImage(r.Left, r.Top, r.Width, r.Height, pixels), [new(0, r, 0, 0)]);
		}

		view.Reset();
		Stack(90);
		var cached = IconImage(view.Layers(screen, 1, 90, null)!);
		int missing = 0, redraws = 0;
		for (int i = 0; i < 80; i++)
		{
			int step = i < 40 ? 1 + i / 2 : (79 - i) / 2;
			var moving = a with { Left = a.Left + step * 2, Top = a.Top + step / 2 };
			int time = 100 + i;
			view.Begin(screen, [moving, lower]);
			view.OwnWindow(1, true);
			view.OwnWindow(2, true);
			view.Complete(true);
			view.Finish(true, time, time);
			var current = view.Layers(screen, 1, time, cached.Layers)!;
			var ready = ReferenceEquals(current, cached.Layers) ? cached : null;
			var pixels = TabPixels(moving with { Overlay = ready }, 32, time);
			int icon = ((30 - moving.Top) * moving.Width + (-228 - moving.Left)) * 4;
			if (pixels[icon + 2] < 190)
			{
				missing++;
			}
			if (ready == null)
			{
				cached = IconImage(current);
				redraws++;
			}
		}
		Console.WriteLine($"交叠往返 80 帧，图标消失 {missing} 帧，前景重建 {redraws} 次");
		Require(missing == 0 && redraws == 0, "玻璃往返移动时下层图标连续显示，静止图标无需逐帧重画");
		// 捕获慢于拖动。新露出的边缘要等新帧，连续可见的中心仍有可靠的像素。
		int blanks = 0;
		for (int i = 1; i <= 16; i++)
		{
			var moving = a with { Left = a.Left + 2 * i };
			view.Begin(screen, [moving, lower]);
			view.OwnWindow(1, true);
			view.OwnWindow(2, true);
			view.Complete(true);
			view.Finish(true, 179 + i, 179);
			var current = view.Layers(screen, 1, 179, cached.Layers);
			if (!ReferenceEquals(current, cached.Layers))
			{
				blanks++;
			}
			if (view.Regions(1)!.Any(r => r.Right > a.Left + a.Width - a.Margin))
			{
				throw new InvalidOperationException("拖动新露出的区域读取了旧帧");
			}
		}
		Console.WriteLine($"取景滞后 16 步，交叠图标中断 {blanks} 步");
		Require(blanks == 0, "取景落后多次移动时仅保留连续可见的交集");
		Require(view.Regions(1) is [{ Left: -276, Right: -172 }], "旧帧只保留始终可见的区域，两端均不越界");
		view.Begin(screen, [a with { Left = a.Left + 32 }, lower]);
		Require(End(196, 196).Active == 2 && view.Regions(1) is [{ Left: -276, Right: -140 }], "取景追上移动后补齐新露出的边缘");
		var history = new GlassTiles();
		for (int i = 0; i <= 12; i++)
		{
			history.Begin(new RECT(i, 0, i + 160, 120));
			if (i == 2)
			{
				history.Subtract(new RECT(60, 0, 90, 120));
			}
			history.Resolve(1 + i, 1);
		}
		Require(history.Visible.Length == 2 && history.Visible.All(r => r.Left >= 12 && r.Right <= 160 && (r.Right <= 60 || r.Left >= 90)),
				"压缩多轮拖动历史后仍保留期间遮挡过的缺口");
		history.Begin(new RECT(12, 0, 172, 120));
		history.Resolve(14, 14);
		Require(history.Visible is [{ Left: 12, Right: 172 }], "安全新帧到达后解除历史裁剪");
		view.Begin(screen, [a, b]);
		End(197, 197);
		Require(view.Layers(screen, 1, 197, cached.Layers) == null, "移出下层分区后立即停止合成原图标");
	}
}
