namespace MyDesktop.Core;

/// <summary>
/// 只按连续英文单词的首字母匹配。分隔符和驼峰都可分词，文件扩展名不参加缩写。
/// </summary>
internal static class SearchInitials
{
	public static bool Eligible(string text) => text.Length is >= 2 and <= 8 && text.All(char.IsAsciiLetter);

	// 返回首字母在原名称中的位置，供匹配、排序和着色共用。
	public static int[]? Find(string name, string text, out bool complete)
	{
		complete = false;
		if (!Eligible(text) || name.Length < text.Length)
		{
			return null;
		}
		var starts = new List<int>();
		for (int i = 0; i < name.Length; i++)
		{
			if (!char.IsAsciiLetter(name[i]))
			{
				continue;
			}
			if (i == 0 || !char.IsAsciiLetterOrDigit(name[i - 1])
					|| char.IsAsciiLetterUpper(name[i]) && (char.IsAsciiLetterLower(name[i - 1])
							|| i + 1 < name.Length && char.IsAsciiLetterLower(name[i + 1])))
			{
				starts.Add(i);
			}
		}
		for (int i = 0; i <= starts.Count - text.Length; i++)
		{
			int j = 0;
			while (j < text.Length && char.ToUpperInvariant(text[j]) == char.ToUpperInvariant(name[starts[i + j]]))
			{
				j++;
			}
			if (j == text.Length)
			{
				complete = starts.Count == text.Length;
				return starts.GetRange(i, j).ToArray();
			}
		}
		return null;
	}

	// Everything 普通字面量查询召回不了缩写。仅对快捷方式和程序补查，不能把用户输入直接当成表达式。
	public static string ApplicationQuery(string text)
	{
		if (!Eligible(text))
		{
			throw new ArgumentException(nameof(text));
		}
		string Letter(char c) => $"[{char.ToUpperInvariant(c)}{char.ToLowerInvariant(c)}]";
		string pattern = "(?-i)(?:^|[^A-Za-z0-9])" + Letter(text[0]);
		foreach (var c in text.AsSpan(1))
		{
			pattern += $"(?:[A-Za-z0-9]*[^A-Za-z0-9]+{Letter(c)}|[a-z0-9]*{char.ToUpperInvariant(c)})";
		}
		return "file: ext:lnk;exe regex:\"" + pattern + "\"";
	}
}
