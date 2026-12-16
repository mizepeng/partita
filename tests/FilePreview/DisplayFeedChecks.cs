using MyDesktop.Native;
using MyDesktop.Services;

namespace MyDesktop.Tests;

internal static partial class PreviewTests
{
	// 只向真实调度器注入内存通道。故障、遮挡、热插拔和重选不会访问屏幕或调用任何系统授权接口。
	sealed class TestFeed : IGlassDisplayFeed
	{
		public int Starts, Ticks, Releases, Prepares;
		public bool Fail, Covered, Warm, Hold;
		readonly Dictionary<nint, RECT[]> _areas = [];
		public GlassCoverage Coverage { get; private set; }
		public GlassFeedStatus Status { get; private set; }
		public GlassCaptureStage Stage => GlassCaptureStage.Start;
		public bool BorderRequired => false;
		public GlassImage? Image { get; private set; }
		public nint[] ContentWindows { private get; set; } = [];

		public void Prepare(GlassSource source)
		{
			Warm = true;
			Prepares++;
		}

		public bool? Tick(GlassSource source, IEnumerable<GlassFrame> frames, Func<bool> layoutChanged)
		{
			Ticks++;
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

	static void DisplayFeedChecks()
	{
		CheckCaptureRevocation();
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
