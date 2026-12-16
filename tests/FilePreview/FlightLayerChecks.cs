using System.Windows.Media;
using System.Windows.Media.Imaging;
using MyDesktop.Models;
using MyDesktop.Native;
using MyDesktop.Services;
using MyDesktop.Views;
using static MyDesktop.Native.NativeMethods;

namespace MyDesktop.Tests;

internal static partial class PreviewTests
{
	// 只注入取景状态，不创建系统捕获会话。
	static void StartupTraceChecks()
	{
		var messages = new List<string>();
		var trace = new GlassStartupTrace(messages.Add);
		var display = new GlassSource(1, true, 0, 0, 3840, 2160, 0, false);
		var ready = new GlassCoverage(4, 0, 0, 0);
		var multi = new GlassStartupTrace(messages.Add);
		multi.Opened(display);
		multi.Opened(display with { Handle = display.Handle + 1 });
		multi.FirstFrame(display, ready);
		Check(messages.Count == 2 && messages[1].Contains("第 1 个会话"), "多屏首帧按实际显示器匹配会话");
		messages.Clear();
		trace.FirstFrame(display, ready);
		Check(messages.Count == 0 && new GlassRenderer().Startup == null, "仅分区启动记录取景，选源不计作首帧");
		trace.Opened(display);
		trace.BeginFlight();
		trace.FirstFrame(display, new GlassCoverage(4, 4, 0, 0));
		trace.FirstFrame(display, new GlassCoverage(4, 0, 1, 3));
		Check(messages.Count == 1 && !trace.EndFlight(), "全遮挡或等待安全帧时不能误报");
		trace.Opened(display);
		trace.FirstFrame(display, new GlassCoverage(4, 1, 1, 0));
		Check(messages.Count == 2 && messages[1].Contains("第 2 个会话") && messages[1].Contains("2/4"), "重建后首张可用画面属于新会话");
		trace.Presented();
		trace.BeginFlight();
		Check(!trace.EndFlight(), "飞入前提交的画面不算并行");
		trace.BeginFlight();
		for (int i = 0; i < 120; i++)
		{
			trace.FirstFrame(display, ready);
			trace.Presented();
		}
		trace.Opened(display);
		Check(trace.EndFlight() && messages.Count == 2, "飞行期间有新帧，连续帧和再次取景不重复写日志");
	}

	static async Task FlightPrivacyChecks(string report, ImageSource image, bool hardware)
	{
		var old = Privacy.Current;
		var start = new RECT(10, 20, 42, 52);
		var queued = new FlyingIcon(image, 0, false, hardware);
		var moving = new FlyingIcon(image, 0, false, hardware);
		Task? animation = null;
		try
		{
			foreach (var icon in new[] { queued, moving })
			{
				icon.Place(start, 1);
				icon.Show();
			}
			var windows = FlyingIcon.OpenWindows.ToArray();
			Check(windows.Length > 0 && FlyingIcon.SharedLayerActive == hardware, "预热和起飞时的实际图层");
			var waiting = queued.WaitForTakeoffAsync(TimeSpan.FromMilliseconds(2320));
			animation = moving.FlyAsync(start, start.Offset(350, 100), false, false);
			Privacy.Update(old with { DesktopFences = new(true, true, false) });
			bool removed = windows.All(h => !IsWindow(h));
			File.AppendAllText(report, $"flight privacy gpu={hardware} removed={removed} animationEnded={animation.IsCompleted} remaining={FlyingIcon.OpenWindows.Count}\n");
			Check(removed && animation.IsCompletedSuccessfully && moving.Arrival == null, "隐私收紧时立即撤下排队和飞行中的原图");
			Check(!await waiting.WaitAsync(TimeSpan.FromSeconds(1)), "终止排队不等待原有 2.32 秒延时");
			queued.Place(start.Offset(30, 0), 1);
			queued.Show();
			await queued.FlyAsync(start, start.Offset(20, 10), false, false);
			Check(FlyingIcon.OpenWindows.Count == 0, "迟到的摆放和起飞不能恢复原图");

			Privacy.Update(old);
			var first = new FlyingIcon(image, 0, PrivacyArea.DesktopFences, hardware);
			var other = new FlyingIcon(image, 0, PrivacyArea.PortalFences, hardware);
			try
			{
				first.Place(start, 1);
				first.Show();
				other.Place(start.Offset(100, 0), 1);
				other.Show();
				var layer = FlyingIcon.OpenWindows.Last();
				Privacy.Update(old with { DesktopFences = new(true, false, false) });
				Check(!await first.WaitForTakeoffAsync(TimeSpan.Zero) && await other.WaitForTakeoffAsync(TimeSpan.Zero)
						&& IsWindowVisible(layer), "仅中断覆盖区域的航线，共用场景中的其他图标继续");
				var travel = other.FlyAsync(start, start.Offset(400, 0), false, false);
				Privacy.Update(old with { DesktopIcons = new(true, false, false) });
				Check(travel.IsCompletedSuccessfully && !IsWindow(layer) && !FlyingIcon.LegacyActive && !FlyingIcon.SharedLayerActive,
						"桌面端隐私收紧时回收剩余图层");
			}
			finally
			{
				first.Close();
				other.Close();
			}
		}
		finally
		{
			if (animation != null)
			{
				await animation;
			}
			queued.Close();
			moving.Close();
			Privacy.Update(old);
		}
	}

	// 此测试只在预览测试的非输入桌面运行。枚举候选句柄，不启动显示器捕获或真实接管。
	static async Task FlightLayerTest(string report)
	{
		StartupTraceChecks();
		DisplayFeedChecks();
		var image = BitmapSource.Create(32, 32, 96, 96, PixelFormats.Pbgra32, null, Enumerable.Repeat((byte)180, 32 * 32 * 4).ToArray(), 128);
		image.Freeze();
		await FlightPrivacyChecks(report, image, false);
		await FlightPrivacyChecks(report, image, true);
		Check(FlyingIcon.OpenWindows.Count == 0, "飞入测试前没有遗留窗口");
		Check(FlyingIcon.PrepareStartup(0), "初始化动画层");
		var handles = FlyingIcon.OpenWindows.ToArray();
		int displays = 0;
		EnumDisplayMonitors(0, 0, (nint _, nint _, ref RECT rect, nint _) =>
		{
			displays++;
			return true;
		}, 0);
		Check(handles.Length == displays && handles.Length > 0, "每个显示器一个动画窗口");
		long style = WS_EX_NOACTIVATE | WS_EX_TRANSPARENT | WS_EX_TOOLWINDOW | WS_EX_LAYERED;
		Check(handles.All(h => IsWindowVisible(h) && (GetWindowLongPtr(h, GWL_EXSTYLE).ToInt64() & style) == style), "不激活且鼠标穿透");
		Check(!handles.Contains(WindowFromPoint(new POINT(50, 50))) && !handles.Contains(GetForegroundWindow()), "保持命中和焦点");
		var tasks = new List<Task>();
		async Task Fly(int index)
		{
			var icon = new FlyingIcon(image, 0, false, true);
			try
			{
				int x = 30 + index % 10 * 55, y = 50 + index / 10 * 55;
				var start = new RECT(x, y, x + 32, y + 32);
				icon.Place(start, 1);
				icon.Show();
				await icon.FlyAsync(start, start.Offset(280, 120), false, index % 2 == 0);
			}
			finally
			{
				icon.Close();
			}
		}
		for (int i = 0; i < 59; i++)
		{
			tasks.Add(Fly(i));
		}
		Check(FlyingIcon.SharedLayerActive && handles.SequenceEqual(FlyingIcon.OpenWindows), "图标起飞不新增窗口");
		await Task.WhenAll(tasks);
		Check(!FlyingIcon.SharedLayerActive && FlyingIcon.OpenWindows.Count == 0 && handles.All(h => !IsWindow(h)), "落地后释放动画层");
		var legacy = new FlyingIcon(image, 0, false, false);
		try
		{
			legacy.Place(new RECT(20, 20, 52, 52), 1);
			legacy.Show();
			Check(FlyingIcon.LegacyActive && !FlyingIcon.SharedLayerActive, "兼容窗口在场时阻止取景");
		}
		finally
		{
			legacy.Close();
		}
		Check(!FlyingIcon.LegacyActive && FlyingIcon.OpenWindows.Count == 0, "兼容窗口清理后解除保护");
		File.AppendAllText(report, $"flight icons=59 displays={displays} windows={handles.Length} remaining={FlyingIcon.OpenWindows.Count}\n");
	}
}
