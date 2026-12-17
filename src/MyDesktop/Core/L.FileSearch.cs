namespace MyDesktop.Core;

internal static partial class L
{
	public static string FileSearchTitle => T("文件搜索工具", "File search tool");

	public static string FileSearchHint => T("输入至少两个字符后，将关键词交给选中的本机工具。没有可用工具时只搜桌面。Tab 切换分组，Ctrl+Enter 定位文件。",
			"Type two or more characters to send a query to the selected local tool, if available. Tab switches groups. Ctrl+Enter shows the file in Explorer.");

	public static string FileSearchAuto => T("自动选择", "Automatic");

	public static string FileSearchDesktop => T("仅搜索桌面图标", "Desktop icons only");

	public static string SearchEverything => T("Everything", "Everything");

	public static string SearchListary => T("Listary", "Listary");

	public static string SearchRestricted => T("检测受限，无法确认客户端", "Could not verify the client");

	public static string SearchEverythingUnavailable => T("运行中，索引未就绪或窗口接口不可用", "Running, index or window interface unavailable");

	public static string SearchListaryVersion => T("运行中，需要 7.1.0.43 或更高版本", "Running, requires version 7.1.0.43 or later");

	public static string SearchListaryApi => T("运行中，未检测到可用的本机 HTTP 接口", "Running, local HTTP API unavailable");

	public static string SearchPrivacyPaused => T("隐私模式已开启，暂停文件搜索", "File search paused in privacy mode");

	public static string SearchScopePaused => T("无法确认加锁分区的保护范围，暂停文件搜索", "File search paused because protected paths could not be verified");

	public static string SearchCurrent(string name) => T($"当前使用 {name}", $"Using {name}");

	public static string SearchDesktopFallback => T("当前仅搜索桌面图标", "Currently searching desktop icons only");

	public static string ClearFileUsage => T("清除文件使用记录", "Clear file usage");

	public static string FileUsageHint => T("只清除速览文件组的排序记录，保留桌面「常用」。", "Keeps frequent desktop icons and clears only file ranking data.");

	public static string ClearedFileUsage => T("已清除文件使用记录", "File usage cleared");

	public static string ClearFileUsageFailed => T("清除失败，请重试", "Could not clear file usage. Try again.");

	public static string SearchDesktopGroup => T("桌面与分区", "Desktop and zones");

	public static string SearchFilesGroup => T("文件", "Files");

	public static string SearchingFiles => T("正在搜索文件…", "Searching files…");

	public static string RefineFileSearch => T("仅显示部分结果，继续输入可缩小范围", "Showing some results. Keep typing to narrow the search.");

	public static string SearchExpand(int count) => T($"再显示 {count} 项", $"Show {count} more");

	public static string SearchCollapse => T("收起", "Show less");

	public static string SearchLocate => T("在文件资源管理器中定位 (Ctrl+Enter)", "Show in File Explorer (Ctrl+Enter)");

	public static string SearchFileFailed => T("文件已移动、受保护或无法访问，请重新搜索。", "The file has moved, is protected or cannot be accessed. Search again.");

	public static string FileSearchPlaceholder => T("搜索桌面图标和文件", "Search desktop icons and files");

	public static string SearchNoMatches => T("没有找到匹配的结果", "No matches found");
}
