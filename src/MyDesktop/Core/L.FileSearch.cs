namespace MyDesktop.Core;

internal static partial class L
{
	public static string FileSearchTitle => T("在速览中搜索本机文件", "Search local files in Peek");

	public static string FileSearchHint => T("输入至少两个字符后开始搜索。关闭后只搜桌面图标。", "Type at least two characters to search. When off, only desktop icons are searched.");

	public static string BuiltInSearch => T("内置 Everything", "Built-in Everything");

	public static string ExternalSearch => T("外部 Everything", "External Everything");

	public static string UseExternalSearch => T("使用已安装的 Everything", "Use my installed copy of Everything");

	public static string ExternalSearchHint => T("请先启动自己的 Everything。格律会使用它现有的索引和排除规则，切换时保留已安装的格律索引服务。",
			"Start your copy of Everything to use its index and exclusions. Switching keeps any existing Partita indexing service installed.");

	public static string ExternalSearchMissing => T("未检测到运行中的 Everything，请先启动它", "Everything is not running. Start it first.");

	public static string ExternalSearchRestricted => T("无法验证外部 Everything，请检查版本和运行权限", "Cannot verify Everything. Check its version and permissions.");

	public static string ExternalSearchReady => T("已连接到你的 Everything", "Connected to your copy of Everything");

	public static string ExternalSearchFallback => T("外部 Everything 暂不可用，仅搜索桌面图标", "Everything unavailable. Searching desktop icons only.");

	public static string SearchOptions => T("Everything 设置…", "Everything options…");

	public static string SearchOptionsHint => T("内置版单独建立索引，首次搜索整台电脑需管理员授权。可在「Everything 设置…」中管理索引位置和排除规则。",
			"The built-in copy has its own index. Whole-PC search needs administrator approval once. Manage folders and exclusions in Everything options.");

	public static string SearchComponentMissing => T("内置组件缺失或校验失败，请重新安装格律", "Built-in component missing or invalid. Reinstall Partita.");

	public static string SearchRestricted => T("无法确认格律的搜索实例", "Could not verify Partita’s search instance");

	public static string SearchEverythingUnavailable => T("索引正在加载或暂不可用", "Index is loading or unavailable");

	public static string SearchReadyToStart => T("将在首次搜索时启动", "Starts on the first search");

	public static string SearchControlFailed => T("操作未完成。请检查内置组件和权限后重试。", "Could not complete the operation. Check the component and permissions.");

	public static string SearchServiceUpgrade => T("改为搜索整台电脑…", "Search the whole PC…");

	public static string SearchServiceRemove => T("移除索引服务…", "Remove indexing service…");

	public static string SearchServiceStatus => T("搜索整台电脑", "Whole PC");

	public static string SearchFolderStatus => T("只搜索之前选的文件夹", "Previously chosen folders only");

	public static string SearchServiceRestricted => T("无法管理专属索引服务", "Dedicated service unavailable");

	public static string SearchServiceBlocked => T("格律的索引服务现在不能安装或使用，可能是已有同名服务，但不属于当前安装的格律。请重新安装格律后再试。",
			"Partita’s indexing service cannot be installed or used right now. A service with the same name may belong to another copy of Partita. Reinstall Partita and try again.");

	public static string SearchServiceConsent => T("速览将搜索这台电脑所有固定磁盘（NTFS）上的文件。\n\n需要管理员授权一次，安装格律专属的 Everything 索引服务。"
			+ "本机其他用户也可能通过这个服务看到文件名。以后可以随时在这里移除。",
			"Peek will search files on all fixed NTFS drives of this PC.\n\nThis needs administrator approval once, to install Partita’s own Everything indexing service. "
			+ "Other users of this PC may also be able to see file names through it. You can remove it here at any time.");

	public static string SearchServiceRemoveConsent => T("将请求管理员授权，移除格律专属的索引服务，并关闭本机文件搜索。在「Everything 设置…」里改过的内容会保留。继续吗？",
			"Remove Partita’s indexing service with administrator approval and turn off local file search? Changes made in Everything options will be kept.");

	public static string SearchInstallService => T("授权并开启", "Approve and turn on");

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

	public static string SearchIndexBuilding => T("正在建立文件索引，完成后会自动显示文件", "Building the file index. Files will appear when it’s ready.");

	public static string RefineFileSearch => T("仅显示部分结果，继续输入可缩小范围", "Showing some results. Keep typing to narrow the search.");

	public static string SearchExpand(int count) => T($"再显示 {count} 项", $"Show {count} more");

	public static string SearchCollapse => T("收起", "Show less");

	public static string SearchLocate => T("在文件资源管理器中定位 (Ctrl+Enter)", "Show in File Explorer (Ctrl+Enter)");

	public static string SearchFileFailed => T("文件已移动、受保护或无法访问，请重新搜索。", "The file has moved, is protected or cannot be accessed. Search again.");

	public static string FileSearchPlaceholder => T("搜索桌面图标和文件", "Search desktop icons and files");

	public static string SearchNoMatches => T("没有找到匹配的结果", "No matches found");
}
