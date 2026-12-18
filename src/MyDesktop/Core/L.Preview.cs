namespace MyDesktop.Core;

internal static partial class L
{
	public static string FilePreviewOverview => T("目录", "Contents");
	public static string FilePreviewPages => T("页面", "Pages");
	public static string FilePreviewDeck => T("幻灯片", "Slides");
	public static string FilePreviewSheets => T("工作表", "Sheets");
	public static string FilePreviewToggle => T("显示或隐藏目录", "Show or hide navigation");
	public static string FilePreviewReading => T("阅读", "Read");
	public static string FilePreviewSource => T("源码", "Source");
	public static string FilePreviewByName => T("名称", "Name");
	public static string FilePreviewBySize => T("大小", "Size");
	public static string FilePreviewGrid => T("表格", "Table");
	public static string FilePreviewCopy => T("复制", "Copy");
	public static string FilePreviewSlide(int page, int total) => T($"第 {page} / {total} 张", $"Slide {page} / {total}");
	public static string FilePreviewSheet(int page, int total) => T($"表 {page} / {total}", $"Sheet {page} / {total}");
	public static string FilePreviewTableSize(int rows, int columns) => T($"{rows} 行 × {columns} 列", $"{rows} rows × {columns} columns");
	public static string FilePreviewLoading => T("正在读取…", "Loading…");
	public static string FilePreviewPrevious => T("上一项", "Previous item");
	public static string FilePreviewNext => T("下一项", "Next item");
	public static string FilePreviewClose => T("关闭预览", "Close preview");
	public static string FilePreviewOpen => T("打开", "Open");
	public static string PreviewBackground => T("预览窗口外观", "Preview appearance");
	public static string PreviewDefault => T("默认", "Default");
	public static string PreviewFollowHint => T("毛玻璃和液态玻璃共用「外观」中的显示器取景设置。无法无边框取景时，预览使用系统亚克力。",
			"Frosted and liquid glass follow the display capture settings in Appearance. Preview falls back to system acrylic if borderless capture is unavailable.");
	public static string FilePreviewFit => T("适应", "Fit");
	public static string FilePreviewIn => T("放大", "Zoom in");
	public static string FilePreviewOut => T("缩小", "Zoom out");
	public static string FilePreviewNextPage => T("下一页", "Next page");
	public static string FilePreviewPreviousPage => T("上一页", "Previous page");
	public static string FilePreviewVolume => T("音量", "Volume");
	public static string FilePreviewMute => T("静音", "Mute");
	public static string FilePreviewUnmute => T("取消静音", "Unmute");
	public static string FilePreviewPlay => T("播放", "Play");
	public static string FilePreviewPause => T("暂停", "Pause");
	public static string FilePreviewSeek => T("播放进度", "Playback position");
	public static string FilePreviewHelp => T("空格或 Esc 收起", "Space or Esc to close");
	public static string FilePreviewEmpty => T("没有可显示的内容", "Nothing to display");
	public static string FilePreviewFolder => T("文件夹", "Folder");
	public static string FilePreviewBack(string name) => T($"返回「{name}」（Backspace）", $"Back to \"{name}\" (Backspace)");
	public static string FilePreviewCantOpen(string name) => T($"无法打开「{name}」", $"Couldn't open \"{name}\"");
	public static string FilePreviewDocument => T("正文摘录", "Document text");
	public static string FilePreviewCells => T("单元格内容", "Cell values");
	public static string FilePreviewFrame => T("仅显示首帧", "First frame only");
	public static string FilePreviewReduced => T("已缩小预览", "Reduced resolution");
	public static string FilePreviewNoMedia => T("系统无法播放此文件", "Windows could not play this file");
	public static string FilePreviewElevated => T("请在普通权限下预览媒体", "Run Partita without elevation to preview media");
	public static string FilePreviewCount(int count) => T($"已列出 {count} 项", $"Items shown: {count}");
	public static string FilePreviewPage(int page, int total) => T($"第 {page} / {total} 页", $"Page {page} / {total}");

	public static string FilePreviewMessage(PreviewStatus status) => status switch
	{
		PreviewStatus.Complete => string.Empty,
		PreviewStatus.Partial => T("仅显示部分内容", "Partial preview"),
		PreviewStatus.Unsupported => T("此类型仅显示文件信息", "Only file details are available for this type"),
		PreviewStatus.Unavailable => T("文件已更改、移除或无法访问", "The item changed or is unavailable"),
		PreviewStatus.NotLocal => T("已跳过远程、离线或链接目标", "Remote, offline and linked items are skipped"),
		PreviewStatus.TooLarge => T("内容超出预览限制", "Content exceeds preview limits"),
		PreviewStatus.UnknownEncoding => T("无法识别文本编码", "Unrecognized text encoding"),
		PreviewStatus.Invalid => T("文件损坏或系统无法解码", "The file is damaged or cannot be decoded"),
		PreviewStatus.Timeout => T("读取超时，请稍后重试", "Timed out. Try again later"),
		PreviewStatus.WorkerFailed => T("预览进程不可用，请重新打开预览", "Preview worker unavailable. Reopen the preview"),
		PreviewStatus.Protected => T("文件受密码保护", "Password-protected file"),
	};
}
