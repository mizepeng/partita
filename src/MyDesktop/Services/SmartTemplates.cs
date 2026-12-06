using System.Runtime.InteropServices;
using MyDesktop.Core;
using MyDesktop.Models;

namespace MyDesktop.Services;

/// <summary>
/// 新建智能分区的模板：名称、来源文件夹和筛选条件。
/// </summary>
internal sealed record SmartTemplate(string Title, Func<string> Folder, Func<SmartFilter> Filter);

internal static class SmartTemplates
{
	static readonly Guid DownloadsId = new("374DE290-123F-4565-9164-39C4925E467B");

	[DllImport("shell32.dll", CharSet = CharSet.Unicode)]
	static extern int SHGetKnownFolderPath(ref Guid id, uint flags, IntPtr token, out IntPtr path);

	/// <summary>
	/// 「下载」文件夹的实际位置（用户可能把它挪到了别的盘），取不到时抛出异常。
	/// </summary>
	public static string Downloads
	{
		get
		{
			var id = DownloadsId;
			int result = SHGetKnownFolderPath(ref id, 0, IntPtr.Zero, out var pointer);
			try
			{
				Marshal.ThrowExceptionForHR(result);
				return Marshal.PtrToStringUni(pointer) ?? throw new InvalidOperationException(L.DownloadsFolderUnavailable);
			}
			finally
			{
				Marshal.FreeCoTaskMem(pointer);
			}
		}
	}

	static IReadOnlyList<SmartTemplate>? _all;

	/// <summary>
	/// 全部模板；名称按界面语言，第一次用到时生成（界面语言定下之后）。
	/// </summary>
	public static IReadOnlyList<SmartTemplate> All => _all ??=
	[
		new(L.TemplateRecentDownloads, () => Downloads, () => new SmartFilter { ModifiedWithinDays = 7 }),
		new(L.TemplateLargeDownloads, () => Downloads, () => new SmartFilter { MinSizeMB = 1024 }),
		new(L.TemplateInstallers, () => Downloads, () => new SmartFilter { Extensions = ".exe; .msi; .msix; .appx; .msixbundle" }),
		new(L.TemplateArchives, () => Downloads, () => new SmartFilter { Extensions = ".zip; .rar; .7z; .tar; .gz; .xz; .iso" }),
		new(L.TemplateRecentDocuments, () => Environment.GetFolderPath(Environment.SpecialFolder.MyDocuments),
				() => new SmartFilter { ModifiedWithinDays = 30, Extensions = ".doc; .docx; .xls; .xlsx; .ppt; .pptx; .pdf; .txt; .md; .wps; .et; .dps" }),
	];
}
