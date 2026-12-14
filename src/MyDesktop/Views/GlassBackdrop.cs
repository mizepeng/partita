using System.Windows.Threading;
using MyDesktop.Native;
using MyDesktop.Services;
using static MyDesktop.Native.NativeMethods;

namespace MyDesktop.Views;

/// <summary>
/// HWND 由界面线程拥有。隐藏时不保留交换链，关闭时让已排队的失败通知自动失效。
/// </summary>
internal sealed class GlassBackdrop : NativeBackdrop
{
	readonly GlassRenderer _renderer;
	readonly Action _fallback;
	readonly Dispatcher _dispatcher = Dispatcher.CurrentDispatcher;
	volatile bool _closed;

	public GlassBackdrop(GlassRenderer renderer, Action fallback) : base(composition: true)
	{
		_renderer = renderer;
		_fallback = fallback;
		SetCornerPreference();
	}

	void SetCornerPreference()
	{
		// 圆角由像素着色器按当前曲面裁切，避免 DWM 再次裁切时产生重边。
		int corner = DWMWCP_DONOTROUND;
		DwmSetWindowAttribute(Handle, DWMWA_WINDOW_CORNER_PREFERENCE, ref corner, sizeof(int));
	}

	public bool Closed => _closed;

	public void Submit(GlassFrame frame)
	{
		if (!_closed && frame.Width > 0 && frame.Height > 0)
		{
			_renderer.Submit(this, frame);
		}
	}

	public void RenderFailed()
	{
		_dispatcher.BeginInvoke(() =>
		{
			if (!_closed)
			{
				_fallback();
			}
		});
	}

	public override void Hide()
	{
		_renderer.Remove(this);
		base.Hide();
	}

	public override void Dispose()
	{
		_closed = true;
		_renderer.Remove(this);
		base.Dispose();
	}
}
