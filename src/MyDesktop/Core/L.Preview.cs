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
	public static string FilePreviewSlide(int page, int total) => T($"第 {page} / {total} 张", $"Slide {page} / {total}");
	public static string FilePreviewSheet(int page, int total) => T($"表 {page} / {total}", $"Sheet {page} / {total}");
	public static string FilePreviewTableSize(int rows, int columns) => T($"{rows} 行 × {columns} 列", $"{rows} rows × {columns} columns");
	public static string FilePreviewLoading => T("正在读取…", "Loading…");
	public static string FilePreviewPrevious => T("上一项", "Previous item");
	public static string FilePreviewNext => T("下一项", "Next item");
	public static string FilePreviewClose => T("关闭预览", "Close preview");
	public static string FilePreviewOpen => T("打开", "Open");
	public static string StopPreviewCapture => T("停止文件预览取景", "Stop file preview capture");
	public static string PreviewFollowHint => T("毛玻璃和液态玻璃可在预览窗口中选择「实时取景」，显示窗口下方的画面。",
			"For frosted or liquid glass, select Live background in the preview window to show what is behind it.");
	public static string PreviewPartial => T("仅取已授权的可见区域", "Capturing only the approved visible area");
	public static string PreviewCaptureHint => T("在预览时实时取景下方画面。未开启时使用系统亚克力。",
			"Use a live view of the area behind the preview. System acrylic is used while capture is off.");
	public static string PreviewCaptureConsent => T("Windows 将提供整台显示器的画面，可能包含其他应用。格律只在本机处理预览窗口下方可见区域，不保存画面。",
			"Windows supplies the full display, including other apps. Partita processes only the visible area behind the preview locally and saves no images.");
	public static string PreviewCaptureDuration => T("授权仅限本次运行中的毛玻璃和液态玻璃预览。收起预览即停止采集，再次预览时恢复。可随时在预览窗口或托盘中撤销。",
			"Applies to frosted and liquid glass previews for this session. Capture stops when the preview closes and resumes on reopen. Revoke here or in the tray.");
	public static string PreviewCaptureFallback => T("取景不可用，已回退到系统背景。", "Capture unavailable. Using the system backdrop.");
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
