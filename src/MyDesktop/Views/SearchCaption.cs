using System.Windows;
using System.Windows.Controls;
using System.Windows.Documents;
using MyDesktop.Core;

namespace MyDesktop.Views;

/// <summary>
/// 保持原有的 TextShadow 隐私遮挡，在结果名称中强调命中的英文单词首字母。
/// </summary>
internal sealed class SearchCaption : TextBlock
{
	public SearchCaption()
	{
		DataContextChanged += (_, e) => RenderName(e.NewValue as SearchWindow.Row);
	}

	void RenderName(SearchWindow.Row? row)
	{
		Inlines.Clear();
		var item = row?.Entry?.Item;
		string name = item?.DisplayName ?? row?.FileName ?? "";
		if (row == null || !SearchInitials.Eligible(row.Query))
		{
			Text = name;
			return;
		}
		var stem = item == null || !item.IsFolder && !item.IsVirtual && string.Equals(name, item.FileName, StringComparison.OrdinalIgnoreCase)
				? Path.GetFileNameWithoutExtension(name) : name;
		var positions = SearchInitials.Find(stem, row.Query, out bool complete);
		if (positions == null || !complete && name.Contains(row.Query, StringComparison.OrdinalIgnoreCase))
		{
			Text = name;
			return;
		}
		int start = 0;
		foreach (int position in positions)
		{
			if (position > start)
			{
				Inlines.Add(new Run(name[start..position]));
			}
			var initial = new Run(name[position].ToString()) { FontWeight = FontWeights.SemiBold };
			initial.SetResourceReference(ForegroundProperty, "SearchHit");
			Inlines.Add(initial);
			start = position + 1;
		}
		if (start < name.Length)
		{
			Inlines.Add(new Run(name[start..]));
		}
	}
}
