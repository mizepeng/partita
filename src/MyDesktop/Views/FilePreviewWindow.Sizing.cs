using System.Windows;
using System.Windows.Interop;
using MyDesktop.Core;
using MyDesktop.Native;
using static MyDesktop.Native.NativeMethods;

namespace MyDesktop.Views;

/// <summary>
/// 工作区和图像都按物理像素计算，界面留白与阅读尺寸才按屏幕缩放换算。
/// </summary>
internal readonly record struct PreviewSizing(PreviewKind Kind, int PixelWidth = 0, int PixelHeight = 0)
{
	public static PreviewSizing For(FenceItem item, PreviewResult? result = null)
	{
		string ext = Path.GetExtension(item.FullPath).ToLowerInvariant();
		var kind = result?.Kind ?? (item.IsFolder ? PreviewKind.Folder : PreviewProtocol.KindForExtension(ext));
		if (kind == PreviewKind.Text)
		{
			kind = ext switch
			{
				".csv" or ".tsv" => PreviewKind.Spreadsheet,
				".md" or ".mdown" or ".markdown" => PreviewKind.Document,
				_ => kind,
			};
		}
		return new(kind, result?.Width ?? 0, result?.Height ?? 0);
	}

	public RECT Bounds(RECT work, double scale, double fontSize, RECT anchor)
	{
		int Px(double value) => (int)Math.Ceiling(value * scale);
		int maxWidth = Math.Min(work.Width, Math.Max(Px(380), (int)(work.Width * 0.90)));
		int maxHeight = Math.Min(work.Height, Math.Max(Px(282), (int)(work.Height * 0.90)));
		var (width, height) = Kind switch
		{
			PreviewKind.Document or PreviewKind.Pdf => (1100, 1180),
			PreviewKind.Spreadsheet => (1380, 980),
			PreviewKind.Slides => (1360, 810),
			PreviewKind.Text => (960, 780),
			PreviewKind.Video => (1040, 710),
			PreviewKind.Audio => (740, 340),
			PreviewKind.Information => (660, 360),
			PreviewKind.Folder or PreviewKind.Archive or PreviewKind.Image => (820, 560),
		};
		int w = Px(width), h = Px(height);
		if (Kind == PreviewKind.Image && PixelWidth > 0 && PixelHeight > 0)
		{
			// 为边框、标题、工具栏和图片四周的间距留白。窄屏时工具栏会换行。
			int minWidth = Px(Math.Max(520, 500 * fontSize / 14 + 2));
			int padX = Px(48);
			int padY = Px(160 + Math.Max(0, fontSize - 14) * 2 + (maxWidth < minWidth ? 48 : 0));
			double fit = Math.Min(1, Math.Min((maxWidth - padX) / (double)PixelWidth, (maxHeight - padY) / (double)PixelHeight));
			w = Math.Max(minWidth, padX + (int)Math.Ceiling(PixelWidth * fit));
			h = Math.Max(Px(282), padY + (int)Math.Ceiling(PixelHeight * fit));
		}
		w = Math.Min(w, maxWidth);
		h = Math.Min(h, maxHeight);
		int x = Math.Clamp(anchor.Left + (anchor.Width - w) / 2, work.Left, work.Right - w);
		int y = Math.Clamp(anchor.Top + (anchor.Height - h) / 2, work.Top, work.Bottom - h);
		return new(x, y, x + w, y + h);
	}
}

internal partial class FilePreviewWindow
{
	bool _manualSize;
	bool _moving;
	PreviewSizing? _deferredSize;
	int _sourceEdge;

	// 只在用户拖动边框时停止自动调整。移动、系统 DPI 变化和程序主动调整大小均不锁定。
	nint SizingHook(nint hwnd, int message, nint wParam, nint lParam, ref bool handled)
	{
		switch (message)
		{
			case WM_ENTERSIZEMOVE:
				_moving = true;
				break;
			case WM_SIZING:
				_manualSize = true;
				_deferredSize = null;
				break;
			case WM_EXITSIZEMOVE:
				_moving = false;
				if (_deferredSize is { } pending)
				{
					_deferredSize = null;
					ResizeForContent(pending);
				}
				break;
		}
		return 0;
	}

	void ResizeForContent(PreviewSizing sizing)
	{
		if (_closed || _manualSize || WindowState != WindowState.Normal || !IsVisible)
		{
			return;
		}
		if (_moving)
		{
			_deferredSize = sizing;
			return;
		}
		var handle = new WindowInteropHelper(this).Handle;
		var current = GetWindowRect(handle);
		var (work, scale) = GetMonitorWorkArea(MonitorFromRect(ref current, MONITOR_DEFAULTTONEAREST));
		var bounds = sizing.Bounds(work, scale, FontSize, current);
		if (!bounds.Equals(current))
		{
			PlacePreview(handle, bounds);
		}
	}

	static void PlacePreview(nint handle, RECT bounds) =>
			SetWindowPos(handle, 0, bounds.Left, bounds.Top, bounds.Width, bounds.Height, SWP_NOACTIVATE | SWP_NOZORDER);

	int DecodeEdge(FenceItem item)
	{
		var current = GetWindowRect(new WindowInteropHelper(this).Handle);
		var (work, scale) = GetMonitorWorkArea(MonitorFromRect(ref current, MONITOR_DEFAULTTONEAREST));
		var sizing = PreviewSizing.For(item);
		// 小图切到大图或文档时，按新文件需要的空间解码，避免沿用上一项的缩小尺寸。
		if (sizing.Kind == PreviewKind.Image)
		{
			return Math.Clamp(Math.Max(work.Width, work.Height), 800, PreviewProtocol.MaxEdge);
		}
		var target = _manualSize || WindowState != WindowState.Normal ? current : sizing.Bounds(work, scale, FontSize, current);
		return Math.Clamp((int)(Math.Max(target.Width, target.Height) * 1.5), 800, PreviewProtocol.MaxEdge);
	}
}
