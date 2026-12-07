using System.ComponentModel;
using System.Diagnostics;
using System.Runtime.InteropServices;
using System.Text;
using Microsoft.Win32;
using MyDesktop.Native;
using MyDesktop.Views;

namespace MyDesktop.Core;

/// <summary>
/// 商店版（赞助版）：以 MSIX 主包身份运行的 MyDesktop，程序文件和免费版相同，按有没有包身份区分（GetCurrentPackageFullName）。
/// 免费版的右键菜单服务进程也有包身份（外部位置稀疏包 MyDesktop.DesktopMenu），按包名排除。
/// 商店版由商店负责更新，不查 GitHub；右键菜单由主包清单提供，不注册扩展包；开机自启见 AutoStart。
/// 两个版本不能同时装：右键菜单的 COM 类相同，开机也会各启动一次。
/// 配置与日志放在哪见 ChooseDataDir。
/// </summary>
internal static class StoreEdition
{
	const int ErrorSuccess = 0;
	const int ErrorInsufficientBuffer = 122;
	const int AppModelErrorNoPackage = 15700;

	/// <summary>
	/// 赞助版在微软商店的产品 ID（Partner Center 里的产品「格律」）。
	/// </summary>
	const string StoreProductId = "9NLXHNBQH3W9";

	/// <summary>
	/// 免费版安装程序（Inno Setup，AppId {26C2B19F-…}）写的卸载项：安装程序要求管理员权限，只写在 HKLM 的 64 位视图里。
	/// </summary>
	const string FreeUninstallKey = @"Software\Microsoft\Windows\CurrentVersion\Uninstall\{26C2B19F-E49A-4CA1-B523-E8932B5A74F6}_is1";

	/// <summary>
	/// 包的完整名（名称_版本_架构_资源_发布者）；没有包身份时为 null。
	/// </summary>
	public static string? PackageFullName { get; } = ReadPackageName(GetCurrentPackageFullName);

	public static bool IsStore { get; } = PackageFullName != null
			&& !PackageFullName.StartsWith(DesktopMenuPackage.PackageName + "_", StringComparison.OrdinalIgnoreCase);

	/// <summary>
	/// 清单里的应用别名（uap3:AppExecutionAlias）。安装目录带版本号，商店更新后就换了，从包外启动（计划任务、交给资源管理器启动）都走别名。
	/// </summary>
	public static string AliasPath => Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.LocalApplicationData), "Microsoft", "WindowsApps", "MyDesktop.exe");

	/// <summary>
	/// 包的本地数据目录（%LOCALAPPDATA%\Packages\包系列名\LocalState），不经过写入虚拟化，卸载商店版时系统一并删除。
	/// 放商店版自己的状态（开机自启的开关）；没装过免费版的，配置和日志也在这里（见 ChooseDataDir）。
	/// </summary>
	public static string LocalStateDir
	{
		get
		{
			var family = ReadPackageName(GetCurrentPackageFamilyName) ?? throw new InvalidOperationException("不是以包身份运行，没有包的本地数据目录");
			return Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.LocalApplicationData), "Packages", family, "LocalState");
		}
	}

	/// <summary>
	/// 商店版的配置与日志目录。清单开着文件写入虚拟化（关掉要受限功能 unvirtualizedResources，2026-12-07 商店认证没批），Win11 上实测（2026-12-07）：
	/// %APPDATA% 下本来就在的目录，包内的读写（改文件、新建文件和子目录、替换、删除）都落在真实位置；
	/// 包内新建的目录整个落到包的私有目录（%LOCALAPPDATA%\Packages\包系列名\LocalCache\Roaming）下，包内照原路径读写，包外按原路径找不到。
	/// 所以装过免费版的（%APPDATA%\MyDesktop 已在）和免费版共用它，卸载商店版不删；没装过的放在包的正式数据目录 LocalState：不经过虚拟化，
	/// 显示、打开的路径就是实际位置，卸载商店版时一并删除。
	/// LocalState 里已经有配置的一直用它，之后才出现的 %APPDATA%\MyDesktop（如又装了免费版）不换过去。
	/// </summary>
	/// <param name="sharedDataDir">免费版的配置目录 %APPDATA%\MyDesktop。</param>
	public static string ChooseDataDir(string sharedDataDir)
	{
		var localState = LocalStateDir;
		return File.Exists(Path.Combine(localState, AppPaths.SettingsFileName)) || !Directory.Exists(sharedDataDir) ? localState : sharedDataDir;
	}

	/// <summary>
	/// 商店版启动时（占单实例互斥体之前）检查免费版是否还装着，还装着就提示卸载。
	/// 返回 false 表示本次不再启动：用户去卸载（免费版的卸载程序会先让所有 MyDesktop 实例退出）或选择退出。
	/// </summary>
	public static bool EnsureFreeEditionRemoved()
	{
		string uninstaller;
		// 卸载项里实际的名字：打不开卸载程序时让用户在「已安装的应用」里按它找，免费版改名后也对得上
		string displayName;
		using (var key = Registry.LocalMachine.OpenSubKey(FreeUninstallKey))
		{
			if (key == null)
			{
				return true;
			}
			uninstaller = key.GetValue("UninstallString") as string ?? throw new InvalidDataException("免费版的卸载项里没有 UninstallString");
			displayName = key.GetValue("DisplayName") as string ?? throw new InvalidDataException("免费版的卸载项里没有 DisplayName");
			Log.Info($"商店版：检测到免费版 {key.GetValue("DisplayVersion")} 还装着（{key.GetValue("InstallLocation")}），提示卸载");
		}
		// 卸载程序会删掉免费版的计划任务，先记下它开没开开机自启，换过来后照此设置
		AutoStart.RememberFreeEdition();
		int choice = MessageDialog.ShowInForeground(L.SponsorEditionTitle, L.FreeEditionInstalled, L.UninstallFreeEdition, L.Exit);
		if (choice != 0)
		{
			Log.Info("商店版：用户选择退出，没有卸载免费版");
			return false;
		}
		var (path, arguments) = SplitCommand(uninstaller);
		try
		{
			// 卸载程序要管理员权限；交给资源管理器启动，不带上本程序的包身份
			// 资源管理器不在前台，它启动的卸载程序拿不到前台，确认框会开在别的窗口后面（Max 实测）；本进程刚被点过、有前台权限，转让出去（同 ItemOps.Open）
			NativeMethods.AllowSetForegroundWindow(NativeMethods.ASFW_ANY);
			ExplorerShell.Open(path, arguments, Path.GetDirectoryName(path)!);
			Log.Info($"商店版：已打开免费版的卸载程序 {uninstaller}");
		}
		catch (Exception ex) when (ex is InvalidOperationException or COMException)
		{
			Log.Error("商店版：打开免费版的卸载程序失败", ex);
			MessageDialog.ShowInForeground(L.SponsorEditionTitle, L.UninstallerOpenFailed(ex.Message, displayName), L.Ok);
		}
		return false;
	}

	/// <summary>
	/// 商店更新时系统会结束包里的全部进程，登记让系统装完后重新启动本程序（RegisterApplicationRestart）。
	/// 只在更新后重启：崩溃、无响应、重启电脑后都不由系统拉起（开机自启另有计划任务）。
	/// </summary>
	public static void RegisterRestartAfterUpdate()
	{
		const int RestartNoCrash = 1;
		const int RestartNoHang = 2;
		const int RestartNoReboot = 8;
		int result = RegisterApplicationRestart(null, RestartNoCrash | RestartNoHang | RestartNoReboot);
		if (result != 0)
		{
			Log.Warn($"商店版：登记更新后重新启动失败，HRESULT 0x{result:X8}");
		}
	}

	/// <summary>
	/// 免费版的「支持作者」入口（设置窗口导航栏底部、托盘菜单）：打开赞助版的商店页。
	/// 先用 ms-windows-store 协议打开商店应用；没有商店应用（协议没有关联的程序）时退回打开商店网页，网页也打不开时把链接显示出来。
	/// </summary>
	public static void OpenStorePage()
	{
		try
		{
			Process.Start(new ProcessStartInfo($"ms-windows-store://pdp/?productid={StoreProductId}") { UseShellExecute = true })?.Dispose();
			Log.Info("已用商店应用打开赞助版的页面");
			return;
		}
		catch (Win32Exception ex)
		{
			Log.Warn("用商店应用打开赞助版的页面失败，改为打开商店网页", ex);
		}
		var web = $"https://apps.microsoft.com/detail/{StoreProductId}";
		try
		{
			Process.Start(new ProcessStartInfo(web) { UseShellExecute = true })?.Dispose();
			Log.Info("已打开赞助版的商店网页");
		}
		catch (Win32Exception ex)
		{
			Log.Warn("打开赞助版的商店网页失败", ex);
			MessageDialog.Show(L.SupportAuthor, L.StorePageOpenFailed(web), L.Ok);
		}
	}

	/// <summary>
	/// 把卸载项的命令行拆成程序路径和参数；Inno Setup 写的是带引号的路径，后面可能跟参数。
	/// </summary>
	static (string Path, string? Arguments) SplitCommand(string command)
	{
		var text = command.Trim();
		if (!text.StartsWith('"'))
		{
			return (text, null);
		}
		int end = text.IndexOf('"', 1);
		if (end < 0)
		{
			throw new InvalidDataException($"免费版的卸载命令格式不对：{command}");
		}
		var rest = text[(end + 1)..].Trim();
		return (text[1..end], rest.Length == 0 ? null : rest);
	}

	delegate int PackageNameReader(ref uint length, StringBuilder? buffer);

	/// <summary>
	/// 按「先问长度、再取内容」读包的完整名或包系列名；没有包身份时返回 null，其余错误照实抛出。
	/// </summary>
	static string? ReadPackageName(PackageNameReader reader)
	{
		uint length = 0;
		int result = reader(ref length, null);
		if (result == AppModelErrorNoPackage)
		{
			return null;
		}
		if (result != ErrorInsufficientBuffer)
		{
			throw new Win32Exception(result);
		}
		var buffer = new StringBuilder((int)length);
		result = reader(ref length, buffer);
		if (result != ErrorSuccess)
		{
			throw new Win32Exception(result);
		}
		return buffer.ToString();
	}

	[DllImport("kernel32.dll", CharSet = CharSet.Unicode)]
	static extern int GetCurrentPackageFullName(ref uint packageFullNameLength, StringBuilder? packageFullName);

	[DllImport("kernel32.dll", CharSet = CharSet.Unicode)]
	static extern int GetCurrentPackageFamilyName(ref uint packageFamilyNameLength, StringBuilder? packageFamilyName);

	[DllImport("kernel32.dll", CharSet = CharSet.Unicode)]
	static extern int RegisterApplicationRestart(string? commandLine, int flags);
}
