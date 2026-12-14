using MyDesktop.Core;
using MyDesktop.Services;

namespace MyDesktop;

internal static class Program
{
	[STAThread]
	static void Main(string[] args)
	{
		if (args.FirstOrDefault() == PreviewWorker.Argument)
		{
			// 预览进程不参与单实例、守护、桌面接管或用户配置初始化。
			PreviewWorker.Run(args);
			return;
		}
		if (args.FirstOrDefault() == PeekPreview.LaunchArgument)
		{
			if (args is [_, var request, var exe, .. var paths] && paths.Length > 0 && Guid.TryParseExact(request, "N", out var id))
			{
				PeekPreview.RunLauncher(id, exe, paths);
			}
			return;
		}
		// 系统为桌面右键菜单按需启动的服务进程：不加载 WPF，尽快响应 Explorer
		if (args.Contains(DesktopMenuServer.Argument, StringComparer.OrdinalIgnoreCase))
		{
			Log.Init(AppPaths.DataDir);
			// 主程序没在运行时菜单按配置里的语言显示；在运行时每次弹菜单都按主程序当时的语言（见 DesktopMenuServer.MenuLanguage）
			L.Init(L.Resolve(SettingsStore.ReadLanguage(), null));
			DesktopMenuServer.Run();
			return;
		}
		// 接管桌面图标期间的守护进程：主程序被强制结束时恢复资源管理器的桌面图标
		if (args.Contains(DesktopGuard.Argument, StringComparer.OrdinalIgnoreCase))
		{
			DesktopGuard.Run(args);
			return;
		}
		var app = new App();
		app.InitializeComponent();
		app.Run();
	}
}
