using System.Windows.Media;

namespace MyDesktop.Views;

/// <summary>
/// 角标通知测试用的分区操作。
/// </summary>
internal partial class FenceWindow
{
	internal bool HasAllIcons => _items.Count > 0 && _items.All(i => i.Icon != null);

	/// <summary>
	/// 把图标都换成记号，重新取过的会换回真的图标。
	/// </summary>
	internal void MarkIcons(ImageSource mark)
	{
		foreach (var item in _items)
		{
			item.Icon = mark;
		}
	}

	/// <summary>
	/// 重新取过图标的文件名，按名称排列。
	/// </summary>
	internal string[] Reloaded(ImageSource mark) => _items.Where(i => i.Icon != mark).Select(i => i.FileName).Order(StringComparer.Ordinal).ToArray();

	internal string PathOf(string name) => _items.Single(i => i.FileName == name).FullPath;

	internal void Enter(string? folder) => NavigateTo(folder);
}
