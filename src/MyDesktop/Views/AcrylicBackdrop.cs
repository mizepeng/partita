using System.Runtime.InteropServices;
using MyDesktop.Core;
using MyDesktop.Native;
using static MyDesktop.Native.NativeMethods;

namespace MyDesktop.Views;

/// <summary>
/// 毛玻璃改用系统亚克力时，垫在分区下面显示亚克力的原生窗口：鼠标穿透、不抢焦点、不画任何内容。
/// 亚克力铺满整个窗口，窗口区域（SetWindowRgn）裁不掉它，WPF 窗口的不透明度也管不了它（实测），
/// 所以不直接加在分区上，而是放在这个窗口上：卷起展开的动画期间逐帧改它的大小（约 1 毫秒），淡入淡出时改它的整体透明度。
/// </summary>
internal sealed class AcrylicBackdrop : NativeBackdrop
{
	int _corner = -1;

	public AcrylicBackdrop(nint preview = 0) : base(preview: preview)
	{
		// 系统亚克力自己不叠色（AccentFlags 为 0），分区的背景颜色叠在上面当作叠色；指定叠色的话不论透明度多少都几乎只剩叠色（实测）
		var policy = new ACCENT_POLICY { AccentState = ACCENT_ENABLE_ACRYLICBLURBEHIND };
		int size = Marshal.SizeOf<ACCENT_POLICY>();
		IntPtr data = Marshal.AllocHGlobal(size);
		try
		{
			Marshal.StructureToPtr(policy, data, false);
			var attribute = new WINDOWCOMPOSITIONATTRIBDATA { Attribute = WCA_ACCENT_POLICY, Data = data, SizeOfData = size };
			if (SetWindowCompositionAttribute(Handle, ref attribute) == 0)
			{
				throw new InvalidOperationException("系统未能启用亚克力");
			}
		}
		catch
		{
			Dispose();
			throw;
		}
		finally
		{
			Marshal.FreeHGlobal(data);
		}
	}

	/// <summary>
	/// DWM 窗口圆角（DWMWCP_*）：亚克力只按它裁剪。
	/// </summary>
	public void SetCorner(int corner)
	{
		if (corner == _corner)
		{
			return;
		}
		_corner = corner;
		DwmSetWindowAttribute(Handle, DWMWA_WINDOW_CORNER_PREFERENCE, ref corner, sizeof(int));
	}
}
