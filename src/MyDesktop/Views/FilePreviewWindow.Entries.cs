using System.Windows;
using System.Windows.Controls;
using System.Windows.Input;
using MyDesktop.Core;

namespace MyDesktop.Views;

internal partial class FilePreviewWindow
{
	internal sealed class Listing(string name, string path, int depth, bool folder, long? size)
	{
		public string Name => name;
		public string PathText => path;
		public bool Folder => folder;
		public long? Size => size;
		public string Detail => Folder ? L.FilePreviewFolder : Size is long length ? FenceItem.FormatSize(length) : "";
		public List<Listing> Children { get; } = [];
		public bool Expanded { get; set; } = true;
		public string Arrow => Children.Count == 0 ? "" : Expanded ? "\uE70D" : "\uE76C";
		public Thickness Indent => new(Math.Min(depth, 8) * 20, 0, 0, 0);
		public Cursor Pointer => Children.Count > 0 ? Cursors.Hand : Cursors.Arrow;
		public string Icon => Glyph(Folder ? PreviewKind.Folder : Path.GetExtension(Name).ToLowerInvariant() switch
		{
			".jpg" or ".jpeg" or ".png" or ".bmp" or ".gif" or ".webp" or ".svg" => PreviewKind.Image,
			".pdf" => PreviewKind.Pdf,
			".zip" or ".7z" or ".rar" or ".tar" => PreviewKind.Archive,
			".pptx" or ".odp" => PreviewKind.Slides,
			".csv" or ".tsv" or ".xlsx" or ".ods" => PreviewKind.Spreadsheet,
			".mp3" or ".wav" or ".flac" => PreviewKind.Audio,
			".mkv" or ".mp4" or ".mov" => PreviewKind.Video,
			_ => PreviewKind.Document,
		});
	}

	List<Listing> _entries = [];
	bool _bySize;
	bool _descending;

	// 只用清单字符串构造目录，不解析为本地路径。压缩包可能省略文件夹记录，也可能先列文件再列目录。
	static List<Listing> BuildListing(PreviewEntry[] rows, bool archive)
	{
		var root = new List<Listing>();
		foreach (var row in rows)
		{
			string[] parts = archive ? row.Name.Split(['/', '\\'], 9, StringSplitOptions.RemoveEmptyEntries) : [row.Name];
			var parent = root;
			for (int i = 0; i < parts.Length; i++)
			{
				string name = parts[i];
				bool folder = i < parts.Length - 1 || row.Folder;
				if (!folder)
				{
					parent.Add(new Listing(name, row.Name, i, false, row.Size));
					break;
				}
				var next = parent.FirstOrDefault(item => item.Folder && item.Name == name);
				if (next == null)
				{
					next = new Listing(name, string.Join('/', parts, 0, i + 1), i, true, null);
					parent.Add(next);
				}
				parent = next.Children;
			}
		}
		return root;
	}

	void ShowEntries(PreviewEntry[] rows)
	{
		_entries = BuildListing(rows, _kind == PreviewKind.Archive);
		if (_entries.Count == 0)
		{
			ShowNotice(L.FilePreviewEmpty);
			return;
		}
		Sorting.Visibility = Tools.Visibility = Entries.Visibility = Visibility.Visible;
		SortSize.Visibility = rows.Any(e => !e.Folder && e.Size.HasValue) ? Visibility.Visible : Visibility.Collapsed;
		SortEntries(false, true);
	}

	void SortEntries(bool bySize, bool first = false)
	{
		_descending = first || bySize != _bySize ? bySize : !_descending;
		_bySize = bySize;
		string arrow = _descending ? " ↓" : " ↑";
		SortName.Content = L.FilePreviewByName + (bySize ? "" : arrow);
		SortSize.Content = L.FilePreviewBySize + (bySize ? arrow : "");
		SortName.SetResourceReference(BackgroundProperty, bySize ? "Group" : "Selection");
		SortSize.SetResourceReference(BackgroundProperty, bySize ? "Selection" : "Group");
		Entries.ItemsSource = VisibleEntries(_entries).ToArray();
		Entries.ScrollIntoView(Entries.Items[0]);
	}

	IEnumerable<Listing> VisibleEntries(List<Listing> items)
	{
		var ordered = items.OrderByDescending(e => e.Folder);
		if (_bySize)
		{
			ordered = _descending ? ordered.ThenByDescending(e => e.Size) : ordered.ThenBy(e => e.Size);
		}
		ordered = !_bySize && _descending
				? ordered.ThenByDescending(e => e.Name, StringComparer.CurrentCultureIgnoreCase)
				: ordered.ThenBy(e => e.Name, StringComparer.CurrentCultureIgnoreCase);
		foreach (var entry in ordered)
		{
			yield return entry;
			if (entry.Expanded && entry.Children.Count > 0)
			{
				foreach (var child in VisibleEntries(entry.Children))
				{
					yield return child;
				}
			}
		}
	}

	void EntryClick(object sender, MouseButtonEventArgs e)
	{
		if (e.ChangedButton == MouseButton.Left && e.OriginalSource is DependencyObject source
				&& ItemsControl.ContainerFromElement(Entries, source) is ListBoxItem { IsSelected: true, Content: Listing entry })
		{
			ToggleEntry(entry);
		}
	}

	void ToggleEntry(Listing entry)
	{
		if (entry.Children.Count == 0)
		{
			return;
		}
		entry.Expanded = !entry.Expanded;
		Entries.ItemsSource = VisibleEntries(_entries).ToArray();
		Entries.SelectedItem = entry;
		Entries.ScrollIntoView(entry);
	}
}
