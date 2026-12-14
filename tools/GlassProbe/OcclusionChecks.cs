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
		var a = new GlassFrame(-320, -30, 160, 120, 14, 1, 1, 2, 0.05f, 1, 0, 0, 0, []) { Fence = 1, Margin = 12 };
		var b = a with { Left = -160, Fence = 2 };
		var view = new GlassOcclusion();
		var left = new RECT(-305, -14, -285, 12);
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
		using var gpu = new GlassDevice();
		var frame = new GlassImage(-320, -30, 320, 120, new byte[320 * 120 * 4]);
		(byte[] Left, byte[] Right) Draw(byte value, long timestamp)
		{
			var next = frame with { Pixels = new byte[frame.Pixels.Length] };
			for (int i = 0; i < next.Pixels.Length; i += 4)
			{
				next.Pixels[i] = value;
				next.Pixels[i + 3] = 255;
			}
			gpu.UseLive(next, gpu.Texture(next), false, true);
			try
			{
				return (gpu.SyntheticPixels(a with { SuppressLive = !view.Allows(1, timestamp) }),
						gpu.SyntheticPixels(b with { SuppressLive = !view.Allows(2, timestamp) }));
			}
			finally
			{
				gpu.UseLive(null, 0, false);
			}
		}

		var unblocked = Draw(40, 1);
		Begin();
		view.Obstacle(10, 111, left, false, false);
		var partial = End(2, 2);
		var dark = Draw(80, 2);
		var bright = Draw(230, 3);
		Require(partial.Covered == 1 && partial.Active == 1 && view.CanCapture(false) && !unblocked.Left.SequenceEqual(dark.Left)
				&& dark.Left.SequenceEqual(bright.Left) && !dark.Right.SequenceEqual(bright.Right), "左区局部被挡立即撤下旧图，右区持续更新实际像素");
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
		view.Obstacle(19, 119, left, false, false);
		Require(End(15, 15, false) is { Active: 1, Covered: 1, Unknown: 0 }, "同一分区同时遇到浮层和普通窗口时只计一次真实遮挡");
		Begin();
		view.OwnWindow(2, true);
		view.Complete(true);
		Require(view.Finish(false, 16, 16) is { Active: 1, Unknown: 1 } && view.Allows(2, 16), "前景窗口短暂消失时只影响对应分区");
	}
}
