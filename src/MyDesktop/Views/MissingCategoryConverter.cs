using System.Globalization;
using System.Windows;
using System.Windows.Data;
using MyDesktop.Services;

namespace MyDesktop.Views;

/// <summary>
/// 整理规则页：规则填的快捷方式类别在分类表里找不到时显示提示（见 ShortcutCategories.IsMissing）。
/// </summary>
internal sealed class MissingCategoryConverter : IValueConverter
{
	public object Convert(object? value, Type targetType, object? parameter, CultureInfo culture)
	{
		return value is string category && ShortcutCategories.IsMissing(category) ? Visibility.Visible : Visibility.Collapsed;
	}

	public object ConvertBack(object? value, Type targetType, object? parameter, CultureInfo culture)
	{
		throw new NotSupportedException();
	}
}
