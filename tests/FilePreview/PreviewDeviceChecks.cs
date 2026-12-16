using System.Diagnostics;
using System.Windows;
using System.Windows.Controls;
using MyDesktop.Models;
using MyDesktop.Native;
using MyDesktop.Services;
using MyDesktop.Views;

namespace MyDesktop.Tests;

internal static partial class PreviewTests
{
	// 只在私有桌面使用测试数据。观察设备标识和线程，图形方法全部留在对应的渲染线程。
	static async Task PreviewDeviceChecks(string report)
	{
		static async Task Wait(Func<bool> ready, string message)
		{
			var timer = Stopwatch.StartNew();
			while (!ready() && timer.ElapsedMilliseconds < 4000)
			{
				await Task.Delay(10);
			}
			Check(ready(), message);
		}

		var settings = new AppSettings
		{
			PreviewTool = PreviewProvider.BuiltIn, GlassAutoCapture = false, PreviewFollowsAppearance = false,
			PreviewBackground = BackgroundEffect.LiquidGlass, GlassQuality = GlassQuality.Standard with { FollowTransparency = false },
		};
		var manager = new FenceManager(settings);
		var controller = manager.Preview;
		var pool = controller.Devices;
		async Task<(Thread Thread, GlassDevice Device)> Submit(bool fail = false, bool lost = false, ManualResetEventSlim? hold = null)
		{
			var entered = new TaskCompletionSource<(Thread, GlassDevice)>(TaskCreationOptions.RunContinuationsAsynchronously);
			pool.Start((ref GlassDevice? device) =>
			{
				device ??= new GlassDevice();
				entered.SetResult((Thread.CurrentThread, device));
				hold?.Wait(4000);
				if (lost)
				{
					// 只销毁本次测试设备，避免更改真实显卡状态。
					device.Dispose();
				}
				if (fail)
				{
					throw new InvalidOperationException("模拟预览渲染异常");
				}
			});
			return await entered.Task.WaitAsync(TimeSpan.FromSeconds(5));
		}

		var first = await Submit();
		await Wait(() => pool.IsIdle, "首个预览设备可复用");
		var second = await Submit();
		Check(first == second, "复用同一个线程和设备");
		await Wait(() => pool.IsIdle, "第二次归还");
		await Wait(() => !second.Thread.IsAlive, "空闲超时释放");
		Check(!pool.IsIdle, "超时后无残留设备");
		using var hold = new ManualResetEventSlim();
		var earlier = await Submit(hold: hold);
		var later = await Submit();
		Check(earlier.Thread != later.Thread && earlier.Device != later.Device, "重叠预览互相隔离");
		await Wait(() => pool.IsIdle, "新预览先关闭");
		hold.Set();
		await Wait(() => !earlier.Thread.IsAlive, "旧会话延迟归还时退出");
		Check(await Submit(lost: true) == later, "旧会话不能关闭新会话的设备");
		await Wait(() => !later.Thread.IsAlive, "失效的设备不得继续复用");
		var failed = await Submit(fail: true);
		await Wait(() => !failed.Thread.IsAlive, "渲染异常时释放设备");
		Check(!pool.IsIdle, "异常后不归还设备");
		hold.Reset();
		var revoked = await Submit(hold: hold);
		controller.StopCapture();
		hold.Set();
		await Wait(() => !revoked.Thread.IsAlive, "撤销期间正在使用的设备不能归还");
		var restored = await Submit();
		await Wait(() => pool.IsIdle, "撤销后重建成功");
		settings.HardwareAcceleration = false;
		controller.SettingsChanged(settings);
		Check(!pool.IsIdle, "停用硬件时立即撤销空闲资格");
		await Wait(() => !restored.Thread.IsAlive, "停用硬件时唤醒并退出");
		settings.HardwareAcceleration = true;
		File.AppendAllText(report, "preview device reuse, overlap, timeout, revocation and failure OK\n");

		if (SystemParameters.HighContrast)
		{
			return;
		}
		var owner = new Window { ShowInTaskbar = false, Width = 400, Height = 300 };
		owner.Show();
		var text = FenceItem.Create(new FileInfo(Local("中文 and English.txt")));
		var image = FenceItem.Create(new FileInfo(Local("photo.png")));
		async Task<FilePreviewWindow> Open()
		{
			owner.Activate();
			var source = PreviewSource.Create(owner, [text, image], [text], text, _ => true, _ => { });
			Check(controller.Start(settings, source), "预览启动");
			var window = Application.Current.Windows.OfType<FilePreviewWindow>().Single();
			await Wait(() => window.GlassPresents > 0, "新窗口独立提交首帧");
			return window;
		}
		try
		{
			var old = await Open();
			var backdrop = (GlassBackdrop)old.Backdrop!;
			controller.Close();
			await Wait(() => pool.IsIdle, "预览关闭后设备可短暂复用");
			Check(old.Backdrop == null && old.Underlay == null && backdrop.Closed && backdrop.Layers == null, "归还前已清除窗口层和交叠状态");
			var window = await Open();
			backdrop.RenderFailed();
			var current = window.Backdrop;
			((Button)window.FindName("Next")).RaiseEvent(new RoutedEventArgs(Button.ClickEvent));
			await Wait(() => ((Image)window.FindName("Picture")).Source != null, "同窗切换图片");
			Check(window.UsesGlass && current == window.Backdrop && !pool.IsIdle, "旧失败通知和换项不影响新预览");
			settings.PrivacyMode = true;
			controller.SettingsChanged(settings);
			Check(!window.UsesGlass && !pool.IsIdle, "隐私模式立即撤销预览玻璃");
			settings.PrivacyMode = false;
			long before = window.GlassPresents;
			controller.RefreshAppearance();
			await Wait(() => window.GlassPresents > before && window.UsesGlass, "隐私解除后重新渲染");
			Check(manager.Glass.Presents == 0 && manager.Glass.Sources.Length == 0, "复用预览没有改动分区或授权");
			controller.Close();
			await Wait(() => pool.IsIdle, "重新开启后可归还");
			settings.PrivacyMode = true;
			controller.SettingsChanged(settings);
			Check(!pool.IsIdle, "隐私模式清除已关闭窗口的空闲设备");
			File.AppendAllText(report, "preview layers, late callback, same-window navigation and privacy OK\n");
		}
		finally
		{
			controller.Close();
			pool.Clear();
			owner.Close();
		}
	}
}
