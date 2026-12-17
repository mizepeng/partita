namespace MyDesktop.Core;

internal static partial class L
{
	public static string FileSearchTitle => T("在速览中搜索本机文件", "Search local files in Peek");

	public static string FileSearchHint => T("使用格律内置的 Everything。首次启用时选择要搜索的文件夹，输入至少两个字符后开始搜索。关闭后只搜桌面图标。",
			"Uses Partita’s copy of Everything. Choose folders on first use, then type at least two characters. When off, only desktop icons are searched.");

	public static string BuiltInSearch => T("内置 Everything", "Built-in Everything");

	public static string SearchOptions => T("Everything 设置…", "Everything options…");

	public static string SearchOptionsHint => T("在内置版的原生选项中管理索引位置和排除规则，与单独安装的 Everything 相互独立。",
			"Manage folders and exclusions in the built-in copy’s own options. Your separate Everything installation is unaffected.");

	public static string SearchPickFolders => T("选择要搜索的本机文件夹（可多选）", "Choose local folders to search");

	public static string SearchComponentMissing => T("内置组件缺失或校验失败，请重新安装格律", "Built-in component missing or invalid. Reinstall Partita.");

	public static string SearchRestricted => T("无法确认格律的搜索实例", "Could not verify Partita’s search instance");

	public static string SearchEverythingUnavailable => T("索引正在加载或暂不可用", "Index is loading or unavailable");

	public static string SearchReadyToStart => T("将在首次搜索时启动", "Starts on the first search");

	public static string SearchControlFailed => T("操作未完成。请检查内置组件、文件夹和权限后重试。", "Could not complete the operation. Check the component, folders and permissions.");

	public static string SearchFastEnable => T("启用快速索引…", "Enable fast indexing…");

	public static string SearchFastDisable => T("移除快速索引服务…", "Remove indexing service…");

	public static string SearchFastStatus => T("快速索引服务已安装", "Fast indexing service installed");

	public static string SearchNormalStatus => T("普通文件夹索引", "Folder indexing");

	public static string SearchServiceRestricted => T("无法管理专属索引服务", "Dedicated service unavailable");

	public static string SearchFastConsent => T("将请求管理员授权，安装格律专属的 Everything 服务，用于快速索引本机固定 NTFS 磁盘。"
			+ "本机其他用户也可能通过服务获取文件名列表。你可以继续使用无需服务的普通文件夹索引。是否安装并启用文件搜索？",
			"Administrator approval is needed to install Partita’s Everything service for fixed NTFS drives. Other local users may also obtain file names via the service. "
			+ "Folder indexing works without it. Install the service and enable file search?");

	public static string SearchFastRemoveConsent => T("将请求管理员授权，只移除格律专属的快速索引服务。已设置的普通文件夹索引和排除规则会保留。继续吗？",
			"Remove only Partita’s indexing service with administrator approval? Folder indexes and exclusions will be kept.");

	public static string SearchInstallService => T("授权安装", "Install service");

	public static string SearchRemoveService => T("授权移除", "Remove service");

	public static string SearchPrivacyPaused => T("隐私模式已开启，暂停文件搜索", "File search paused in privacy mode");

	public static string SearchScopePaused => T("无法确认加锁分区的保护范围，暂停文件搜索", "File search paused because protected paths could not be verified");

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
