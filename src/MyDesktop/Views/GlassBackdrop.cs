using System.Numerics;
using System.Windows.Threading;
using MyDesktop.Core;
using MyDesktop.Models;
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
	Action _fallback;
	readonly Dispatcher _dispatcher = Dispatcher.CurrentDispatcher;
	volatile bool _closed;

	public GlassBackdrop(GlassRenderer renderer, Action fallback, nint preview = 0) : base(composition: true, preview: preview)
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

	protected override void OnAlphaChanged() => _renderer.OpacityChanged();

	// 渲染线程公布可见交集，界面线程按需绘制前景。此处不保留像素。
	volatile GlassLayers? _layers;
	int _layersPending;
	public Action? LayersChanged { get; init; }

	public GlassLayers? Layers
	{
		get => _layers;
		set
		{
			if (ReferenceEquals(_layers, value))
			{
				return;
			}
			_layers = value;
			// 设置窗口没有常驻的动画时钟。首次重叠、移动或分离时，只通知一次界面线程读取最新名单。
			if (!_closed && LayersChanged != null && Interlocked.Exchange(ref _layersPending, 1) == 0)
			{
				_dispatcher.InvokeAsync(() =>
				{
					Interlocked.Exchange(ref _layersPending, 0);
					if (!_closed)
					{
						LayersChanged();
					}
				}, DispatcherPriority.Render);
			}
		}
	}

	readonly Lock _presentation = new();
	(Vector4 Capsule, GlassStyle? Style) _last;

	// 只保留最后提交的轮廓与材质，快速反向时从当前画面继续，绝不保留背景像素。
	public void RecordPresentation(in GlassFrame frame)
	{
		var tab = frame.Motion.Capsule;
		lock (_presentation)
		{
			_last = (tab == default ? default : tab + new Vector4(frame.Left, frame.Top, frame.Left, frame.Top), frame.Style);
		}
	}

	public (Vector4 Capsule, GlassStyle? Style) LastPresentation()
	{
		lock (_presentation)
		{
			return _last;
		}
	}

	public void Submit(GlassFrame frame)
	{
		if (!_closed && frame.Width > 0 && frame.Height > 0)
		{
			// 文件预览自行管理前景、合成和系统背景三层，分区配对不能改写预览的层级。
			bool selected = frame.PreviewBase == 0 && _renderer.Covers(frame.Bounds);
			DesktopHost.SetGlassFront(Handle, selected ? frame.Fence : 0, hiding: false);
			_renderer.Submit(this, frame);
		}
	}

	// 分区交接时背景窗口留在原位，失败回调仍归当前持有它的分区。
	public void ExchangeFallback(GlassBackdrop other) => (_fallback, other._fallback) = (other._fallback, _fallback);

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
		Layers = null;
		DesktopHost.SetGlassFront(Handle, 0, hiding: true);
		_renderer.Remove(this);
		base.Hide();
	}

	public override void Dispose()
	{
		_closed = true;
		Layers = null;
		DesktopHost.SetGlassFront(Handle, 0, hiding: true);
		_renderer.Remove(this);
		base.Dispose();
	}
}
