using System.Windows.Controls;
using System.Windows.Input;
using System.Windows.Threading;
using MyDesktop.Native;

namespace MyDesktop.Views;

/// <summary>
/// 和资源管理器一样：单击已经选中的图标的名称，过了双击的时间还没有第二下，就开始改名。分区和桌面图标层共用。
/// </summary>
internal sealed class ClickToRename
{
	readonly DispatcherTimer _timer;
	TextBlock? _name;
	FenceItem? _pending;

	public bool IsPending => _pending != null;

	/// <param name="beginRename">开始改名。</param>
	/// <param name="canStart">计时结束时还能不能开始改名：所在窗口仍在前台、这个图标仍是唯一选中的。</param>
	public ClickToRename(Action<FenceItem> beginRename, Func<FenceItem, bool> canStart)
	{
		_timer = new DispatcherTimer { Interval = TimeSpan.FromMilliseconds(NativeMethods.GetDoubleClickTime()) };
		_timer.Tick += (_, _) =>
		{
			var item = _pending;
			var name = _name;
			Cancel();
			if (item != null && !item.IsRenaming && name != null && IsName(name, item) && Mouse.LeftButton == MouseButtonState.Released && canStart(item))
			{
				beginRename(item);
			}
		};
	}

	/// <summary>
	/// 左键按下：先取消还在等的改名；第一下按在唯一选中的那个图标的名称上时记下它，等抬起。
	/// </summary>
	/// <param name="soleSelected">按下前这个图标是不是唯一选中的（分区和桌面一起算）。</param>
	public void Press(MouseButtonEventArgs e, FenceItem? item, bool soleSelected)
	{
		Cancel();
		if (item == null || !soleSelected || e.ClickCount != 1 || Keyboard.Modifiers != ModifierKeys.None || !IsName(e.OriginalSource, item))
		{
			return;
		}
		// GDI 位图还包含阴影和文字两侧的空白，只有点到正文才改名。
		if (e.OriginalSource is TextShadow shadow && !shadow.ContainsText(e.GetPosition(shadow.Child)))
		{
			return;
		}
		_name = NameText(e.OriginalSource);
	}

	/// <summary>
	/// 左键抬起：抬起时按着的还是这个图标（中间没有拖动）才开始计时。
	/// </summary>
	public void Release(FenceItem? item)
	{
		if (item is { CanRename: true } && _name?.DataContext == item)
		{
			_pending = item;
			_timer.Start();
		}
		else
		{
			Cancel();
		}
	}

	public void Cancel()
	{
		_timer.Stop();
		_pending = null;
		_name = null;
	}

	// GDI 画法把正文裁掉、由外层 TextShadow 画位图，鼠标命中的是外层；WPF 画法直接命中正文。
	static TextBlock? NameText(object source) => (source is TextShadow shadow ? shadow.Child : source) as TextBlock;

	/// <summary>
	/// 按在图标名称的文字上（图标视图选中后展开的完整名称也算）；按在图标图像或格子空白处不算。
	/// </summary>
	static bool IsName(object source, FenceItem item)
	{
		// 详细信息里的类型等列即使碰巧和文件名相同也不算。等待双击期间重新打码的名称也不能露出来。
		return NameText(source) is { IsVisible: true, Opacity: > 0 } text && text.DataContext == item && text.Text == item.DisplayName
				&& text.GetBindingExpression(TextBlock.TextProperty)?.ParentBinding.Path?.Path is null or nameof(FenceItem.DisplayName)
				&& !item.IsInFlight && !Privacy.GetNamesHidden(text);
	}
}
