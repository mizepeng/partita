using System.Runtime.InteropServices;
using MyDesktop.Core;
using MyDesktop.Native;
using static MyDesktop.Native.NativeMethods;

namespace MyDesktop.Views;

/// <summary>
/// 位于分区下方的原生背景窗口。亚克力和液态玻璃共用穿透、层级、裁剪与淡入淡出逻辑。
/// </summary>
internal abstract class NativeBackdrop : IDisposable
{
	const int UserData = -21;
	const string ClassName = "MyDesktopAcrylicBackdrop";
	// 窗口过程要一直被引用，免得被回收
	static readonly WindowProc Proc = WindowProcedure;
	static bool _registered;

	readonly IntPtr _hwnd;
	readonly IntPtr _previewAnchor;
	volatile byte _alpha = 255;
	// 正在预热（见 WarmUpAsync）
	bool _warming;

	// 由 DirectComposition 提供全部像素时，避免下方另有一块不透明的 GDI 重定向位图。
	const uint NoRedirectionBitmap = 0x00200000;

	protected NativeBackdrop(bool composition = false, nint preview = 0)
	{
		var instance = GetModuleHandle(null);
		if (!_registered)
		{
			// 不设背景画刷：窗口内容一直是空的，背景由合成器绘制
			var windowClass = new WNDCLASS { lpfnWndProc = Proc, hInstance = instance, lpszClassName = ClassName };
			if (RegisterClass(ref windowClass) == 0)
			{
				throw new InvalidOperationException($"注册分区背景窗口类失败（错误码 {Marshal.GetLastWin32Error()}）");
			}
			_registered = true;
		}
		uint style = (uint)(WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW);
		_hwnd = CreateWindowEx(style | (composition ? NoRedirectionBitmap : 0), ClassName, null,
				unchecked((uint)WS_POPUP), 0, 0, 1, 1, IntPtr.Zero, IntPtr.Zero, instance, IntPtr.Zero);
		if (_hwnd == IntPtr.Zero)
		{
			throw new InvalidOperationException($"创建分区背景窗口失败（错误码 {Marshal.GetLastWin32Error()}）");
		}
		if (preview == 0)
		{
			DesktopHost.Backdrops.Add(_hwnd);
		}
		else
		{
			// 预览背景只跟随本进程的上一层预览 HWND，不参与分区升降和显示桌面重排。
			_previewAnchor = preview;
			SetWindowLongPtr(_hwnd, UserData, preview);
		}
		SetLayeredWindowAttributes(_hwnd, 0, _alpha, LWA_ALPHA);
		// DWM 给圆角窗口画的那圈边框去掉，边框由分区自己画
		int border = DWMWA_COLOR_NONE;
		DwmSetWindowAttribute(_hwnd, DWMWA_BORDER_COLOR, ref border, sizeof(int));
	}

	static IntPtr WindowProcedure(IntPtr hwnd, uint msg, IntPtr wParam, IntPtr lParam)
	{
		if (msg == WM_WINDOWPOSCHANGING)
		{
			var preview = GetWindowLongPtr(hwnd, UserData);
			if (preview == 0)
			{
				DesktopHost.KeepBackdropAboveFloor(hwnd, lParam);
			}
			else
			{
				var pos = Marshal.PtrToStructure<WINDOWPOS>(lParam);
				if ((pos.flags & SWP_NOZORDER) == 0)
				{
					pos.hwndInsertAfter = preview;
					Marshal.StructureToPtr(pos, lParam, false);
				}
			}
		}
		return DefWindowProc(hwnd, msg, wParam, lParam);
	}

	/// <summary>
	/// 显示在 rect（屏幕物理像素）处、整体透明度 alpha；层级在所有分区之下：传 HWND_TOP，
	/// 由 WM_WINDOWPOSCHANGING 改写成紧贴底座之上（DesktopHost.KeepBackdropAboveFloor），直接传插在哪个窗口之后不可靠（见 DesktopHost.SetZOrder）。
	/// </summary>
	public void Show(RECT rect, byte alpha)
	{
		_warming = false;
		if (alpha != _alpha)
		{
			_alpha = alpha;
			SetLayeredWindowAttributes(_hwnd, 0, alpha, LWA_ALPHA);
			OnAlphaChanged();
		}
		// 调整层级的过程中（比如这一批正把亚克力窗口和分区一起摆好），分区收到 WM_WINDOWPOSCHANGED 就会来这里：只改位置，
		// 否则它会按那一批的要求再插一次，跑到刚摆好的分区上面
		// 拖动预览时已贴在上一层下方的背景只需跟随坐标，避免每帧重复重排。
		bool aligned = _previewAnchor != 0 && GetWindow(_hwnd, GW_HWNDPREV) == _previewAnchor
				&& (GetWindowLongPtr(_hwnd, GWL_EXSTYLE).ToInt64() & WS_EX_TOPMOST) != 0;
		uint zOrder = DesktopHost.IsAdjustingZOrder || aligned ? SWP_NOZORDER : 0;
		SetWindowPos(_hwnd, HWND_TOP, rect.Left, rect.Top, rect.Width, rect.Height, SWP_NOACTIVATE | SWP_SHOWWINDOW | zOrder);
	}

	/// <summary>
	/// 预热：DWM 第一次合成亚克力窗口时，头一帧还没模糊好，分区底下透出来的不对，整个分区连标题栏看上去闪一下
	/// （用户反馈：重启后第一次切到同组没显示的标签时闪，之后就不太闪；对照实验：背景改成半透明就不闪）。
	/// 所以先以几乎全透明（1/255）在 rect（屏幕物理像素）显示几帧，让 DWM 准备好，再藏起来；准备过一次以后藏起再显示不会再闪。
	/// 期间正式显示（Show）了就不再藏起。
	/// </summary>
	public async Task WarmUpAsync(RECT rect)
	{
		Show(rect, 1);
		_warming = true;
		for (int i = 0; i < 3; i++)
		{
			await FlyingIcon.NextFrame();
		}
		if (_warming)
		{
			_warming = false;
			Hide();
		}
	}

	public IntPtr Handle => _hwnd;

	/// <summary>
	/// 窗口的整体透明度，渲染线程也会读取。
	/// </summary>
	public byte Alpha => _alpha;

	protected virtual void OnAlphaChanged()
	{
	}

	public virtual void Hide() => SetWindowPos(_hwnd, IntPtr.Zero, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_HIDEWINDOW);

	public void SetCloaked(bool cloaked)
	{
		int value = cloaked ? 1 : 0;
		DwmSetWindowAttribute(_hwnd, DWMWA_CLOAK, ref value, sizeof(int));
	}

	public virtual void Dispose()
	{
		DesktopHost.Backdrops.Remove(_hwnd);
		DestroyWindow(_hwnd);
	}
}
