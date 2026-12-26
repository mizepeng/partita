using System.Windows;
using System.Windows.Controls;
using System.Windows.Controls.Primitives;
using System.Windows.Interop;
using System.Windows.Media;
using MyDesktop.Models;
using MyDesktop.Native;
using static MyDesktop.Native.NativeMethods;

namespace MyDesktop.Views;

internal sealed partial class SettingsAppearance
{
	sealed partial class Surface
	{
		readonly Border? _panel;
		ComboBox? _box;
		Popup? _popup;
		HwndSource? _popupSource;
		public Surface? DropDown { get; private set; }

		// 组合框的弹层有独立的 HWND。保留 Fluent 模板、滚动区、焦点与选中项，只绘制列表背板。
		Surface(Surface parent, Border panel, nint hwnd)
		{
			_owner = parent._owner;
			_wallpaper = parent._wallpaper;
			Window = parent.Window;
			_panel = panel;
			_hwnd = hwnd;
			WatchGlass();
		}

		// 构造窗口句柄时调节器动态生成的画质选项也已就绪。逻辑树还包括未选中的页面。
		void WatchDropDowns(DependencyObject node)
		{
			if (node is ComboBox box)
			{
				box.DropDownOpened += DropDownOpened;
				return;
			}
			foreach (var item in LogicalTreeHelper.GetChildren(node))
			{
				if (item is DependencyObject child)
				{
					WatchDropDowns(child);
				}
			}
		}

		void DropDownOpened(object? sender, EventArgs e)
		{
			if (_closed || sender is not ComboBox box || box.Template?.FindName("PART_Popup", box) is not Popup { AllowsTransparency: true } popup)
			{
				return;
			}
			CloseDropDown();
			_box = box;
			_box.DropDownClosed += DropDownClosed;
			// ComboBox 可能先通知展开，等待 Popup 自己的 Opened，避免首次打开或换肤时漏掉窗口。
			_popup = popup;
			popup.Opened += PopupReady;
			popup.Closed += DropDownClosed;
			if (popup.IsOpen)
			{
				PopupReady(popup, EventArgs.Empty);
			}
		}

		void PopupReady(object? sender, EventArgs e)
		{
			if (DropDown != null || _popup?.Child is not Border panel || PresentationSource.FromVisual(panel) is not HwndSource source || source.Handle == 0)
			{
				return;
			}
			_popupSource = source;
			source.Disposed += DropDownClosed;
			source.AddHook(PopupProc);
			DropDown = new Surface(this, panel, source.Handle);
			DropDown.Apply(_palette);
		}

		nint PopupProc(nint hwnd, int msg, nint wParam, nint lParam, ref bool handled)
		{
			if (msg == WM_WINDOWPOSCHANGED)
			{
				DropDown?.Position();
			}
			return 0;
		}

		void DropDownClosed(object? sender, EventArgs e) => CloseDropDown();

		void CloseDropDown()
		{
			if (_popup == null)
			{
				return;
			}
			_popup.Opened -= PopupReady;
			_popup.Closed -= DropDownClosed;
			_popup = null;
			_box!.DropDownClosed -= DropDownClosed;
			_box = null;
			if (_popupSource != null)
			{
				_popupSource.Disposed -= DropDownClosed;
				if (!_popupSource.IsDisposed)
				{
					_popupSource.RemoveHook(PopupProc);
				}
				_popupSource = null;
			}
			if (DropDown is not { } child)
			{
				return;
			}
			DropDown = null;
			child.Release();
			// SetCurrentValue 不替换模板里的动态资源，关闭后重新取值供下次展开使用。
			var panel = child._panel!;
			panel.InvalidateProperty(Border.BackgroundProperty);
			panel.InvalidateProperty(Border.BorderBrushProperty);
			panel.InvalidateProperty(Border.CornerRadiusProperty);
		}

		void UpdateDropDown()
		{
			double material = Effect == BackgroundEffect.LiquidGlass ? _palette.Material.Radius : -1;
			_radius = _palette.HighContrast ? 0 : Math.Min(12, Appearance.Radius(_palette.Radius, Effect == BackgroundEffect.Acrylic, material));
			_panel!.SetCurrentValue(Border.CornerRadiusProperty, new CornerRadius(_radius));
			_panel.SetCurrentValue(Border.BorderBrushProperty, _palette.HighContrast ? SystemColors.WindowTextBrush :
					_palette.Border ? new SolidColorBrush(Appearance.Rim(_palette.Light)) : Brushes.Transparent);
			if (Effect != BackgroundEffect.Blur)
			{
				PaintDropDown(default);
			}
		}

		void PaintDropDown(RECT rect)
		{
			if (_palette.HighContrast)
			{
				_panel!.SetCurrentValue(Border.BackgroundProperty, SystemColors.WindowBrush);
				return;
			}
			// 弹层下方通常还有一行设置文字。叠加独立阅读底色，不降低选项、焦点框或滚动条的不透明度。
			var paper = _palette.Light ? Color.FromRgb(249, 250, 253) : Color.FromRgb(32, 34, 39);
			var background = new DrawingGroup();
			var bounds = new Rect(0, 0, 1, 1);
			using (var context = background.Open())
			{
				if (Effect == BackgroundEffect.Blur && _wallpaper.Image is { } image)
				{
					context.DrawRectangle(new ImageBrush(image) { ViewboxUnits = BrushMappingMode.Absolute, Viewbox = _wallpaper.ViewboxFor(rect) }, null, bounds);
				}
				var tint = Appearance.Surface(_palette.Tint, Effect == null ? 1 : _palette.Opacity);
				context.DrawRectangle(new SolidColorBrush(tint), null, bounds);
				Brush veil = Effect == BackgroundEffect.LiquidGlass ? GlassPaper(paper, 0.78)
						: new SolidColorBrush(Appearance.Surface(paper, Effect == null ? 0.83 : 0.73));
				context.DrawRectangle(veil, null, bounds);
			}
			var brush = new DrawingBrush(background);
			brush.Freeze();
			_panel!.SetCurrentValue(Border.BackgroundProperty, brush);
		}
	}
}
