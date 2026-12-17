using MyDesktop.Native;
using MyDesktop.Services;
using MyDesktop.Views;

namespace MyDesktop.Core;

internal static class SearchRanking
{
	static readonly StringComparer IgnoreCase = StringComparer.OrdinalIgnoreCase;

	static readonly IComparer<string> Natural = Comparer<string>.Create((a, b) =>
	{
		int order = NativeMethods.StrCmpLogicalW(a, b);
		return order != 0 ? order : IgnoreCase.Compare(a, b);
	});

	static int? DesktopRank(FenceItem item, string text, string normalized)
	{
		string name = item.DisplayName;
		string file = item.FileName;
		bool regular = !item.IsFolder && !item.IsVirtual && !file.EndsWith(".lnk", StringComparison.OrdinalIgnoreCase)
				&& !file.EndsWith(".url", StringComparison.OrdinalIgnoreCase);
		if (IgnoreCase.Equals(regular ? file : name, text))
		{
			return 0;
		}
		if (regular && IgnoreCase.Equals(Path.GetFileNameWithoutExtension(file), text))
		{
			return 1;
		}
		if (IgnoreCase.Equals(name, text))
		{
			return 0;
		}
		string stem = regular && IgnoreCase.Equals(name, file) ? Path.GetFileNameWithoutExtension(name) : name;
		return NameRank(name, stem, text) ?? PinyinMatcher.Rank(name, normalized) + 4;
	}

	static int? NameRank(string name, string stem, string text)
	{
		var positions = SearchInitials.Find(stem, text, out bool complete);
		if (complete)
		{
			return 2;
		}
		int index = name.IndexOf(text, StringComparison.OrdinalIgnoreCase);
		return index >= 0 ? index == 0 ? 3 : 4 : positions != null ? 5 : null;
	}

	public static List<SearchWindow.Entry> Desktop(IEnumerable<SearchWindow.Entry> entries, string text, string normalized) =>
			entries.Select(e => (Entry: e, Rank: DesktopRank(e.Item, text, normalized)))
					.Where(x => x.Rank != null)
					.OrderBy(x => x.Rank)
					.ThenByDescending(x => UsageStats.Score(x.Entry.Item.FullPath))
					.ThenBy(x => x.Entry.Item.DisplayName.Length)
					.ThenBy(x => x.Entry.Item.DisplayName, Natural)
					.ThenBy(x => x.Entry.Item.FullPath, IgnoreCase)
					.Take(8)
					.Select(x => x.Entry).ToList();

	public static List<SearchFile> Files(SearchBatch batch, string text, IEnumerable<string> desktop, SearchProtection protection, CancellationToken token)
	{
		var seen = new HashSet<string>(desktop, IgnoreCase);
		var items = new List<(SearchFile File, string Name, string Stem, int Rank, double Score)>();
		var now = DateTime.UtcNow;
		foreach (var file in batch.Files)
		{
			token.ThrowIfCancellationRequested();
			string name = Path.GetFileName(file.Path);
			string stem = Path.GetFileNameWithoutExtension(name);
			int? rank = IgnoreCase.Equals(name, text) ? 0 : IgnoreCase.Equals(stem, text) ? 1 : NameRank(name, stem, text);
			if (rank == null || !seen.Add(file.Path) || !protection.Allows(file.Path))
			{
				continue;
			}
			items.Add((file, name, stem, rank.Value, FileSearchUsage.Get(file.Path, now)));
		}
		// 整个同名同分组缺少任意一个时间就统一按路径排，避免逐对比较产生不传递的顺序。
		return items.OrderBy(x => x.Rank).ThenByDescending(x => x.Score)
				.ThenBy(x => x.Stem.Length).ThenBy(x => x.Stem, Natural).ThenBy(x => x.Name, Natural)
				.GroupBy(x => (x.Name.ToUpperInvariant(), x.Score))
				.SelectMany(group =>
				{
					bool dated = group.All(x => x.File.Modified.HasValue);
					return group.OrderByDescending(x => dated ? x.File.Modified : null).ThenBy(x => x.File.Path, IgnoreCase);
				})
				.Select(x => x.File).ToList();
	}

	public static (int Desktop, int Files) Split(int desktop, int files)
	{
		int first = Math.Min(desktop, Math.Max(4, 8 - files));
		return (first, Math.Min(files, 8 - first));
	}
}
