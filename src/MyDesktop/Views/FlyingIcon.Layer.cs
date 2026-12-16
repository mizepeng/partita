using System.Runtime.InteropServices;
using MyDesktop.Core;
using MyDesktop.Native;
using static MyDesktop.Native.NativeMethods;

namespace MyDesktop.Views;

internal sealed partial class FlyingIcon
{
	// 同时飞行的所有批次共用场景，最后一个图标关闭后释放。只有界面线程创建和销毁窗口。
	static volatile GlassDevice.FlightScene? _scene;
	static readonly List<nint> SceneWindows = [];
	static volatile bool _failed;
	static volatile bool _deviceLost;
	static int _legacy;
	GlassDevice.FlightScene.Sprite? _visual;
	readonly bool _hardware;

	// 取景线程不访问界面线程的窗口集合。兼容路径的窗口不能进入高速变化的排除名单。
	internal static bool LegacyActive => Volatile.Read(ref _legacy) != 0;
	internal static bool DeferCapture => _failed || LegacyActive;
	internal static bool SharedLayerActive => _scene != null && !DeferCapture;

	internal static string StartupLayer()
	{
		string mode = SharedLayerActive ? "GPU 统一动画层" : LegacyActive ? "兼容分层窗口" : "动画层不可用";
		int displays = SceneWindows.Count == 0 ? GetSystemMetrics(SM_CMONITORS) : SceneWindows.Count;
		return $"{mode}，显示器 {displays} 个，动画窗口 {_openWindows.Count} 个（GPU {SceneWindows.Count}，兼容 {_legacy}）";
	}

	// 先让系统看到稳定的动画层，等待资源管理器图标期间即可启动取景。空批次由 EndStartupFlight 回收。
	internal static bool PrepareStartup(nint insertAfter)
	{
		if (!_failed && _scene == null && OpenIcons.Count == 0)
		{
			try
			{
				CreateScene(insertAfter);
			}
			catch (Exception ex) when (ex is not OutOfMemoryException)
			{
				FailScene(ex);
			}
		}
		return SharedLayerActive;
	}

	internal static void ReleaseIdleLayer()
	{
		if (OpenIcons.Count != 0)
		{
			return;
		}
		lock (FrameLock)
		{
			_scene?.Dispose();
			_scene = null;
			_failed = _deviceLost = false;
			ReleaseFrame();
		}
		CloseSceneWindows();
	}

	static void CreateScene(nint insertAfter)
	{
		const uint noRedirection = 0x00200000;
		var displays = new List<RECT>();
		if (!EnumDisplayMonitors(0, 0, (nint _, nint _, ref RECT rect, nint _) =>
		{
			displays.Add(rect);
			return true;
		}, 0) || displays.Count == 0)
		{
			throw new InvalidOperationException("没有可用的动画显示器");
		}
		var scene = new GlassDevice.FlightScene();
		try
		{
			foreach (var area in displays)
			{
				uint style = (uint)(WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW) | noRedirection;
				var hwnd = CreateWindowEx(style, DesktopHost.LayeredWindowClass(), null, unchecked((uint)WS_POPUP),
						area.Left, area.Top, area.Width, area.Height, 0, 0, GetModuleHandle(null), 0);
				if (hwnd == 0)
				{
					throw new System.ComponentModel.Win32Exception(Marshal.GetLastWin32Error());
				}
				SceneWindows.Add(hwnd);
				if (!SetLayeredWindowAttributes(hwnd, 0, 255, LWA_ALPHA))
				{
					throw new System.ComponentModel.Win32Exception(Marshal.GetLastWin32Error());
				}
				scene.Attach(hwnd, area);
			}
			// 验证整条上传和合成路径。空场景保持全透明，不用全屏后备位图。
			using (var probe = new GlassDevice.FlightScene.Sprite(scene, 1, [0]))
			{
				probe.Place(0, 0, 1, 1, 0);
				scene.Present();
			}
			scene.Present();
			DesktopHost.PlaceAfter(SceneWindows, insertAfter);
			foreach (var hwnd in SceneWindows)
			{
				if (!SetWindowPos(hwnd, 0, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_SHOWWINDOW))
				{
					throw new System.ComponentModel.Win32Exception(Marshal.GetLastWin32Error());
				}
			}
			_openWindows.AddRange(SceneWindows);
			_scene = scene;
		}
		catch
		{
			scene.Dispose();
			CloseSceneWindows();
			throw;
		}
	}

	static void CloseSceneWindows()
	{
		foreach (var hwnd in SceneWindows)
		{
			_openWindows.Remove(hwnd);
			DestroyWindow(hwnd);
		}
		SceneWindows.Clear();
	}

	static void FailScene(Exception error)
	{
		if (!_failed)
		{
			_failed = true;
			Log.Warn("图标动画合成失败，本轮后续图标改用分层窗口", error);
		}
	}

	void PrepareSprite(int[] pixels, RECT image, double opacity)
	{
		if (_hardware && !_failed && !LegacyActive)
		{
			try
			{
				bool first = _scene == null;
				if (first)
				{
					CreateScene(_insertAfter);
				}
				lock (FrameLock)
				{
					_visual = new GlassDevice.FlightScene.Sprite(_scene!, _spriteSize, pixels);
					PlaceCore(image, opacity);
					if (first)
					{
						_scene!.Present();
					}
				}
				return;
			}
			catch (Exception ex) when (ex is not OutOfMemoryException)
			{
				lock (FrameLock)
				{
					_visual?.Dispose();
					_visual = null;
					FailScene(ex);
				}
			}
		}
		PrepareLegacy(pixels);
		lock (FrameLock)
		{
			PlaceCore(image, opacity);
		}
	}

	static void PresentScene(System.Windows.Threading.Dispatcher dispatcher)
	{
		if (_scene is not { Dirty: true } scene || _deviceLost)
		{
			return;
		}
		try
		{
			scene.Present();
		}
		catch (Exception ex) when (ex is not OutOfMemoryException)
		{
			_deviceLost = true;
			FailScene(ex);
			// 提交失败时不能让最后一帧的图标悬在桌面上。只处理故障的这一批，窗口操作回到界面线程。
			dispatcher.BeginInvoke(() =>
			{
				if (ReferenceEquals(_scene, scene))
				{
					foreach (var hwnd in SceneWindows)
					{
						SetWindowPos(hwnd, 0, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_HIDEWINDOW);
					}
				}
			});
		}
	}
}
