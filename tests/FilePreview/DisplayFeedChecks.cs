using System.Reflection;
using System.Windows.Interop;
using MyDesktop.Native;
using MyDesktop.Services;
using MyDesktop.Views;
using static MyDesktop.Native.NativeMethods;

namespace MyDesktop.Tests;

internal static partial class PreviewTests
{
	// 只向真实调度器注入内存通道。故障、遮挡、热插拔和重选不会访问屏幕或调用任何系统授权接口。
	sealed class TestFeed : IGlassDisplayFeed
	{
		public int Starts, Ticks, Releases, Prepares;
		public int Interval = -1;
		public bool Fail, Covered, Warm, Hold;
		// 每轮收到的 moved。分区没动时通道可以沿用上次的可见性检查。
		public readonly List<bool> Moves = [];
		readonly Dictionary<nint, RECT[]> _areas = [];
		public GlassCoverage Coverage { get; private set; }
		public GlassFeedStatus Status { get; private set; }
		public GlassCaptureStage Stage => GlassCaptureStage.Start;
		public bool BorderRequired => false;
		public GlassImage? Image { get; private set; }
		public nint[] ContentWindows { private get; set; } = [];
		public nint FloatingWindow { private get; set; }
		public int FrameInterval { set => Interval = value; }

		public void Prepare(GlassSource source)
		{
			Warm = true;
			Prepares++;
		}

		public bool? Tick(GlassSource source, IEnumerable<GlassFrame> frames, Func<bool> layoutChanged, bool moved)
		{
			Ticks++;
			Moves.Add(moved);
			if (Fail)
			{
				throw new UnauthorizedAccessException("合成通道拒绝启动");
			}
			_areas.Clear();
			if (Covered)
			{
				Dispose();
				Status = GlassFeedStatus.Occluded;
				return false;
			}
			if (Image == null)
			{
				Starts++;
				Image = new(source.Left, source.Top, source.Width, source.Height, []);
			}
			Warm = false;
			foreach (var frame in frames)
			{
				var r = frame.Bounds;
				var s = source.Bounds;
				if (r.IntersectsWith(s))
				{
					_areas[frame.Fence] = [new(Math.Max(r.Left, s.Left), Math.Max(r.Top, s.Top), Math.Min(r.Right, s.Right), Math.Min(r.Bottom, s.Bottom))];
				}
			}
			Coverage = new(_areas.Count, 0, 0, 0);
			Status = GlassFeedStatus.Running;
			return true;
		}

		public GlassLayers? Layers(GlassSource source, nint fence, GlassLayers? previous) => null;
		public RECT[]? Regions(nint fence) => _areas.GetValueOrDefault(fence);
		public bool Allows(in GlassFrame frame) => _areas.ContainsKey(frame.Fence);
		public bool CanKeepPresentation(in GlassFrame previous, in GlassFrame next) => Hold;

		public void Dispose()
		{
			if (Image != null || Warm)
			{
				Releases++;
			}
			Warm = false;
			Image = null;
			Coverage = default;
			Status = GlassFeedStatus.Off;
			_areas.Clear();
		}
	}

	// 两次选择之间没有渲染帧。撤销不能被紧接着的重选合并掉，普通热插拔则不能让其他屏闪一下。
	static void CheckCaptureRevocation()
	{
		var a = new GlassSource(201, true, -1280, 0, 1280, 720, 0, false) { Borderless = true };
		var b = a with { Handle = 202, Left = 0 };
		var frame = new GlassFrame(-80, 10, 160, 120, 10, 1, 1, 0, 0, 1, 0, 0, 0, []) { Fence = 31 };
		var source = new GlassRenderer();
		var left = new TestFeed();
		var right = new TestFeed();
		using var set = new GlassDisplaySet(s => s == a ? left : right, null);
		int layout = 0;
		void Select(params GlassSource[] screens) => source.SelectDisplays(screens, allowPreview: true);
		void Render()
		{
			Check(set.Tick(source.Sources, [frame], false, () => false, (++layout, 0), [], 16), "授权切换后可继续推进");
			set.AfterPresent(() => false);
		}

		Select(a);
		Render();
		Select(a with { }, b);
		Render();
		Check(left.Starts == 1 && right.Starts == 1, "增加显示器时不打断原屏会话");
		var parent = source.Sources;
		var strict = GlassRenderer.RenewSources([], parent, []);
		var previous = left.Image;
		source.Stop();
		Select(a, b);
		Render();
		var next = GlassRenderer.RenewSources(strict, source.Sources, parent);
		Check(next.All(s => s.RequireBorderless) && !ReferenceEquals(strict[0], next[0]) && !ReferenceEquals(strict[1], next[1]),
				"预览重新核实两侧授权且不能沿用旧会话");
		parent = source.Sources;
		Check(left.Releases == 1 && right.Releases == 1 && left.Starts == 2 && !ReferenceEquals(left.Image, previous),
				$"快速停止再开启必须丢弃旧会话和纹理，实际启动 {left.Starts}/{right.Starts}，释放 {left.Releases}/{right.Releases}");
		Select(a);
		Select(a, b);
		Render();
		var restored = GlassRenderer.RenewSources(next, source.Sources, parent);
		Check(ReferenceEquals(next[0], restored[0]) && !ReferenceEquals(next[1], restored[1]), "预览只复用授权连续的一侧");
		Check(left.Starts == 2 && right.Starts == 3, "短暂移除又恢复同一个显示器时仅重开对应通道");
		Select();
		Select(a, b);
		Render();
		Check(left.Starts == 3 && right.Starts == 4, "快速清空范围后重新勾选会重建全部通道");
	}

	const int WS_VISIBLE = 0x10000000;

	static HwndSource Popup(int x, int y, int width, int height) => new(new HwndSourceParameters("GlassMark", width, height)
	{
		WindowStyle = unchecked((int)WS_POPUP) | WS_VISIBLE, PositionX = x, PositionY = y,
	});

	static void Place(HwndSource window, nint after, int x, int y, uint flags) =>
			SetWindowPos(window.Handle, after, x, y, 0, 0, SWP_NOSIZE | SWP_NOACTIVATE | flags);

	// 静止时跳过逐帧检查的前提：自有窗口和覆盖窗口没有移动、显隐或换层级，也没有分区范围在等新帧。
	// 窗口建在测试专用的私有桌面上，只按句柄驱动遮挡检查，不读取屏幕画面。
	static void StillChecks()
	{
		using var own = Popup(100, 100, 200, 100);
		using var other = Popup(600, 100, 200, 100);
		var screen = new GlassSource(301, true, 0, 0, 1000, 800, 0, false);
		var frame = new GlassFrame(100, 100, 200, 100, 10, 1, 1, 0, 0, 1, 0, 0, 0, []) { Fence = own.Handle };
		var area = new RECT(100, 100, 300, 200);
		var right = new RECT(200, 100, 300, 200);
		var view = new GlassOcclusion();
		GlassCoverage Round(long now, long frameTime, bool covered = false, bool overlay = false)
		{
			view.Begin(screen, [frame]);
			if (covered)
			{
				// 其他应用的窗口挡住左半边。
				view.Obstacle(other.Handle, 77, new RECT(100, 100, 200, 200), false, false);
			}
			if (overlay)
			{
				view.Obstacle(other.Handle, 78, new RECT(250, 100, 350, 200), true, false);
			}
			view.OwnWindow(own.Handle, true);
			view.Complete(true);
			return view.Finish(false, now, frameTime);
		}

		var coverage = Round(100, 150, covered: true);
		Check(coverage == new GlassCoverage(1, 0, 0, 0, 1) && view.Regions(own.Handle) is [var half] && half.Equals(right)
				&& view.Areas is [var zone] && zone.Equals(area) && !view.Pending(), "部分遮挡只取可见块，记下分区范围供新帧比对");
		coverage = Round(200, 150);
		Check(view.Pending() && view.Regions(own.Handle) is [var waiting] && waiting.Equals(right) && coverage.Partial == 1,
				"遮挡移开后新露出的部分要等检查之后的新帧，期间不能跳过检查");
		coverage = Round(300, 250);
		Check(!view.Pending() && view.Regions(own.Handle) is [var full] && full.Equals(area) && coverage == new GlassCoverage(1, 0, 0, 0, 0),
				"新帧到达后恢复完整范围，不再等待");
		Check(view.Unchanged(), "自有窗口没变时可沿用检查结果");
		// 按实际位置移动和还原，不受测试进程缩放影响。
		GetWindowRect(own.Handle, out var origin);
		Place(own, 0, origin.Left + 20, origin.Top, SWP_NOZORDER);
		Check(!view.Unchanged(), "自有窗口移动后重新检查");
		Place(own, 0, origin.Left, origin.Top, SWP_NOZORDER);
		Check(view.Unchanged(), "移回原位后可再次沿用");
		Place(own, 0, 0, 0, SWP_NOMOVE | SWP_NOZORDER | SWP_HIDEWINDOW);
		Check(!view.Unchanged(), "自有窗口隐藏后重新检查");
		Place(own, 0, 0, 0, SWP_NOMOVE | SWP_NOZORDER | SWP_SHOWWINDOW);
		Check(view.Unchanged(), "重新显示后可再次沿用");
		Place(own, HWND_BOTTOM, 0, 0, SWP_NOMOVE);
		Check(!view.Unchanged(), "自有窗口换层级后重新检查");
		Round(400, 450, overlay: true);
		Check(view.Unchanged(), "覆盖窗口没变时可沿用检查结果");
		GetWindowRect(other.Handle, out var cover);
		Place(other, 0, cover.Left + 20, cover.Top, SWP_NOZORDER);
		Check(!view.Unchanged(), "覆盖窗口不进画面，移动后同样要重新检查");
	}

	// 最后一个玻璃分区隐藏时渲染线程结束并记下选屏，再次显示时接着取景，期间拔掉的显示器不再使用。
	// 持锁完成提交和移除：渲染线程醒来时已没有分区，直接退出，不创建设备、不取景。
	static void ParkingChecks()
	{
		var displays = GlassLive.Choices();
		Check(displays.Count > 0, "能列出显示器");
		var a = displays[0];
		var ghost = a with { Handle = a.Handle + 0x7000, Left = a.Left - 100000 };
		var renderer = new GlassRenderer();
		var gate = (Lock)typeof(GlassRenderer).GetField("_gate", BindingFlags.NonPublic | BindingFlags.Instance)!.GetValue(renderer)!;
		var signal = typeof(GlassRenderer).GetField("_signal", BindingFlags.NonPublic | BindingFlags.Instance)!;
		using var backdrop = new GlassBackdrop(renderer, () => { });
		var frame = new GlassFrame(10, 10, 160, 120, 10, 1, 1, 0, 0, 1, 0, 0, 0, []) { Fence = 41 };
		(GlassSource[] Sources, GlassFeedStatus Status) Show(Action? select = null)
		{
			(GlassSource[], GlassFeedStatus) shown;
			gate.Enter();
			try
			{
				renderer.Submit(backdrop, frame);
				select?.Invoke();
				shown = (renderer.Sources, renderer.Status);
				renderer.Remove(backdrop);
			}
			finally
			{
				gate.Exit();
			}
			var timer = System.Diagnostics.Stopwatch.StartNew();
			while (signal.GetValue(renderer) != null && timer.ElapsedMilliseconds < 4000)
			{
				Thread.Sleep(5);
			}
			Check(signal.GetValue(renderer) == null, "没有分区时渲染线程退出");
			return shown;
		}

		Check(Show(() => renderer.SelectDisplays([a, ghost])).Sources.Length == 2 && renderer.Status == GlassFeedStatus.Paused
				&& renderer.Sources.Length == 0, "最后一个分区隐藏后暂停取景并记下选屏");
		var resumed = Show();
		Check(resumed.Sources is [var kept] && kept.Handle == a.Handle && resumed.Status == GlassFeedStatus.Starting
				&& renderer.Status == GlassFeedStatus.Paused, "再次显示时恢复选屏，期间拔掉的显示器不再使用");
		renderer.Stop();
		Check(Show().Sources.Length == 0 && renderer.Status == GlassFeedStatus.Stopped, "停止取景后再显示分区不自动恢复");
		Show(() => renderer.SelectDisplays([ghost]));
		var gone = Show();
		Check(gone.Sources.Length == 0 && gone.Status == GlassFeedStatus.Stopped && renderer.Status == GlassFeedStatus.Stopped,
				"选过的显示器都已拔掉时停止取景");
		Show(() => renderer.SelectDisplays([a]));
		renderer.SelectDisplays([]);
		Check(Show().Sources.Length == 0, "重新选屏后丢弃记下的选屏");
	}

	static void DisplayFeedChecks()
	{
		CheckCaptureRevocation();
		StillChecks();
		ParkingChecks();
		var a = new GlassSource(101, true, -1000, 0, 1000, 800, 0, false);
		var b = a with { Handle = 102, Left = 0 };
		GlassSource[] selection = [a, b];
		var left = new TestFeed();
		var right = new TestFeed();
		using var set = new GlassDisplaySet(s => s == a ? left : right, null);
		var f = new GlassFrame(-400, 10, 160, 120, 10, 1, 1, 0, 0, 1, 0, 0, 0, []) { Moving = true, Fence = 10 };
		int bounds = 0;
		void Step(int x, bool pause = false)
		{
			if (f.Left != x)
			{
				f = f with { Left = x };
				bounds++;
			}
			Check(set.Tick(selection, [f, f with { Fence = 11 }], pause, () => false, (0, bounds), [], 16), "合成多屏推进");
			set.AfterPresent(() => false);
		}

		Step(-400);
		Check(left.Starts == 1 && right.Ticks == 0 && set.States is [{ Coverage.Total: 2 }], "同屏两个分区只用一个会话");
		Step(-210);
		Step(-210);
		Check(right.Warm && right.Prepares == 1 && right.Ticks == 0, "临近边界只准备一次，不读帧");
		Check(left.Moves is [.., true, false] && left.Interval == 16, "分区移动的那一轮要求完整检查，静止时允许沿用检查结果，帧间隔同步给取景");
		Step(-80);
		Check(left.Starts == 1 && right.Starts == 1 && right.Releases == 0 && set.Panels(f, null, out _) is { Length: 2 },
				"跨屏保留主屏并复用预热通道");
		var previous = f with { Panels = set.Panels(f, null, out _) };
		left.Hold = true;
		Check(!set.CanKeepPresentation(previous, f), "单侧核验不足以保留旧表面");
		right.Hold = true;
		Check(set.CanKeepPresentation(previous, f), "双侧核验通过可短暂保留原地表面");
		left.Hold = right.Hold = false;
		right.Covered = true;
		Step(-80);
		Check(set.Status == GlassFeedStatus.Partial && set.Panels(f, null, out _) is [{ Image.Left: -1000 }], "单侧全遮挡仅释放该侧");
		right.Covered = false;
		Step(-72);
		Check(right.Starts == 2 && set.Panels(f, null, out _) is { Length: 2 }, "移动立即打断遮挡等待");
		right.Fail = true;
		Step(-69);
		int attempts = right.Ticks;
		Step(-68);
		Check(set.Status == GlassFeedStatus.Partial && right.Ticks == attempts && left.Starts == 1 && set.Failure == null
				&& set.States[1].Failure != null && set.Panels(f, null, out _) is [{ Image.Left: -1000 }], "权限失败不反复打开、不影响其他屏");
		right.Fail = false;
		selection = [a, b];
		Step(-67);
		Check(right.Starts == 3 && left.Starts == 1 && set.Status == GlassFeedStatus.Running, "主动重新选择只重试故障屏");
		selection = [a];
		Step(-66);
		Check(right.Image == null && left.Starts == 1 && set.Panels(f, null, out _) is [{ Image.Left: -1000 }], "热拔出只移除失效屏");
		Step(40);
		Check(left.Image == null && set.States.Length == 0 && set.Delay == Timeout.Infinite, "手动范围外没有取景和轮询");
		selection = [a, b];
		Step(40);
		Step(40, true);
		Check(left.Image == null && right.Image == null && !left.Warm && !right.Warm, "全局暂停释放所有取景资源");
		Step(-80);
		selection = [];
		Step(-80);
		Check(set.Panels(f, null, out _) == null && left.Image == null && right.Image == null, "撤销范围清空双路画面");
	}
}
