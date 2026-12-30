namespace MyDesktop.Core;

/// <summary>
/// 设置窗口各页（XAML）的固定文字。
/// </summary>
internal static partial class L
{
	public static string SettingsTitle => T($"{ProductName}设置", $"{ProductName} settings");

	public static string PageGeneral => T("常规", "General");

	public static string SectionStartup => T("启动", "Startup");

	public static string AutoStartLabel => T("开机自动启动", "Start with Windows");

	public static string AutoStartHint => T("登录 Windows 后自动显示分区", "Show zones automatically after you sign in to Windows");

	public static string SectionSearch => T("搜索", "Search");

	public static string Clear => T("清除", "Clear");

	public static string PeekHotkeyLabel => T("速览的快捷键", "Peek shortcut");

	public static string PeekHotkeyHint => T("把所有分区和桌面图标浮到当前窗口上面，同时弹出搜索框（支持全拼和首字母）；按 Esc、点空白处、打开或拖动图标后恢复",
			"Brings all zones and desktop icons above the current window and opens a search box. Press Esc, click an empty area, or open or drag an icon to go back.");

	public static string PeekSearchLabel => T("速览时弹出搜索框", "Show the search box in Peek");

	public static string PeekSearchHint => T("关掉后速览只把分区和桌面图标浮上来，不弹出搜索框", "When off, Peek only brings zones and desktop icons to the front.");

	public static string PeekSearchLockedLabel => T("在速览中搜索加锁分区的图标", "Search icons in locked zones in Peek");

	public static string PeekSearchLockedHint => T("开启后，即使桌面分区仍有密码锁，输入关键词也能找到并打开里面的图标。未输入时仍隐藏。",
			"When on, typing in Peek lets you find and open icons even in locked desktop zones. They stay hidden until you type.");

	public static string PeekSearchLockedVerify => T("验证后允许在速览中搜索并打开加锁桌面分区的图标。", "Verify to allow Peek to find and open icons in locked desktop zones.");

	public static string SectionPreview => T("文件预览", "File preview");

	public static string Redetect => T("重新检测", "Detect again");

	public static string SpacePreviewLabel => T("空格预览文件", "Preview files with Space");

	public static string SpacePreviewHint => T("选中桌面或分区里的文件后按空格键预览。默认使用格律内置预览，也可指定一个第三方工具。",
			"Press Space on a file in a zone or on the desktop. Use Partita Preview by default or choose one external tool.");

	public static string PreviewOff => T("关闭", "Off");

	public static string PreviewFollow => T("内置预览跟随格律外观", "Match Partita appearance in built-in previews");

	public static string PreviewCustom => T("自定义程序", "Custom program");

	public static string PreviewArgsHint => T("命令行参数（{path} 会替换为选中文件的路径，默认 \"{path}\"）",
			"Command-line arguments ({path} is replaced with the selected file's path; default \"{path}\")");

	public static string SectionPerformance => T("性能", "Performance");

	public static string HardwareAccelerationLabel => T("硬件加速", "Hardware acceleration");

	public static string HardwareAccelerationHint => T($"用显卡绘制分区、桌面图标、搜索框和动画，效果更流畅，但会提高显卡负载和内存占用。关掉后立即改用 CPU 绘制，但显卡驱动已经占用的内存要重启{ProductName}软件才会释放（不用重启电脑）",
			"Uses the graphics card to draw zones, desktop icons, the search box and animations for smoother results, at the cost of more GPU load and memory. Turning it off "
			+ $"switches to the CPU right away, but memory already held by the graphics driver is freed only after {ProductName} restarts (no PC restart needed).");

	public static string ResetPageLabel => T("把这一页的设置恢复成默认值", "Reset the settings on this page to their defaults");

	public static string PageDesktop => T("桌面", "Desktop");

	public static string DesktopPageHint => T("在桌面空白处和桌面图标上的操作。", "What happens on empty desktop space and on desktop icons.");

	public static string SectionMouse => T("鼠标操作", "Mouse");

	public static string DoubleClickHideLabel => T("双击桌面空白处隐藏/显示", "Double-click empty desktop space to hide or show");

	public static string DoubleClickHideHint => T("再次双击即可恢复；隐藏哪些也可以在托盘菜单和桌面右键菜单里选",
			"Double-click again to bring them back. You can also choose what to hide from the tray menu or the desktop context menu.");

	public static string StartupVisibilityLabel => T("启动时", "At startup");

	public static string StartupVisibilityHint => T($"开机或重新打开{ProductName}时显示还是隐藏；隐藏后双击桌面空白处恢复",
			$"Whether to show or hide them when Windows starts or {ProductName} reopens. When hidden, double-click empty desktop space to show them.");

	public static string DrawToCreateLabel => T("在桌面上用左键框选后新建分区", "Draw a box on the desktop to create a zone");

	public static string DrawToCreateHint => T("用左键在桌面空白处拖出选框，松开后在选框旁选择创建分区或映射分区；框住图标时只是选中，按住 Alt 框选才新建分区并收进这些图标",
			"Drag with the left button on empty desktop space, then choose to create a zone or folder zone next to the box. A box around icons just selects them; hold Alt to "
			+ "create a zone that holds them.");

	public static string SingleClickDesktopLabel => T("单击打开桌面图标", "Open desktop icons with a single click");

	public static string SingleClickDesktopHint => T("只管没放进分区的桌面图标，分区里的在「分区」页单独设置；按住 Ctrl 或 Shift 单击仍是多选，改名用 F2 或右键菜单",
			"Applies to desktop icons that aren't in a zone; icons in zones are set on the Zones page. Ctrl- or Shift-click still selects multiple icons; rename with F2 or the "
			+ "context menu.");

	public static string SectionContextMenu => T("右键菜单", "Context menu");

	public static string ShowInDesktopMenuLabel => T($"在桌面右键菜单中显示{ProductName}", $"Show {ProductName} in the desktop context menu");

	public static string ShowInDesktopMenuHint => T("只在桌面空白处右键时出现；用安装包安装时，Windows 11 的新式菜单里也会出现",
			"Appears only when you right-click empty desktop space. When installed with the installer, it also appears in the new Windows 11 menu.");

	public static string PageZones => T("分区", "Zones");

	public static string RaiseFenceOnClickLabel => T("点击分区时临时置顶", "Temporarily bring a zone to the front when clicked");

	public static string RaiseFenceOnClickHint => T("点击分区露出的部分，就能看到被其他窗口挡住的图标。点分区外或按 Esc 立即恢复，只移开鼠标则等 300 毫秒",
			"Click the visible part of a zone to reach icons behind other windows. Click outside or press Esc to send it back immediately, or move the pointer away for 300 ms.");

	public static string SectionIcons => T("图标", "Icons");

	public static string SingleClickFenceLabel => T("单击打开分区里的图标", "Open icons in zones with a single click");

	public static string SingleClickFenceHint => T("桌面上没放进分区的图标在「桌面」页单独设置；按住 Ctrl 或 Shift 单击仍是多选，改名用 F2 或右键菜单",
			"Desktop icons that aren't in a zone are set on the Desktop page. Ctrl- or Shift-click still selects multiple icons; rename with F2 or the context menu.");

	public static string SectionRollUp => T("卷起与展开", "Roll up and expand");

	public static string HoverExpandLabel => T("卷起的分区在鼠标悬停时自动展开", "Expand rolled-up zones on hover");

	public static string HoverExpandHint => T("双击分区标题栏可以卷起或展开分区", "Double-click a zone's title bar to roll it up or expand it");

	public static string YieldAfterOpenLabel => T("从分区打开应用程序后，悬停展开的分区自动退到后面", "Send a hover-expanded zone back after you open an app from it");

	public static string YieldAfterOpenHint => T("切换到其他窗口时也一样，被盖住就收起。关闭后，分区会一直在最前面，直到鼠标移开",
			"Also applies when you switch to another window. The zone rolls up once a window covers it. When this is off, the zone stays in front until the pointer leaves.");

	public static string CollapseDelayLabel => T("鼠标移开后多久收起", "Roll up again after the pointer leaves for");

	public static string ShowTitleBarsLabel => T("显示分区标题栏", "Show zone title bars");

	public static string ShowTitleBarsHint => T("总开关，默认开启。关掉后标题栏一直藏着（卷起后也一样），图标占满整个分区；按住 Alt 在分区里拖动来移动它，右键空白处打开分区菜单，按速览快捷键时露出来。单个分区可在分区菜单「卷起与标题栏 → 标题栏」里另外设置",
			"Master switch, on by default. When off, title bars stay hidden (also when rolled up) and icons fill the whole zone. Hold Alt and drag inside a zone to move it, "
			+ "right-click empty space for the zone menu; title bars appear when you press the Peek shortcut. Each zone can override this under Roll-up and title bar > Title bar "
			+ "in its menu.");

	public static string AutoHideLabel => T("卷起的分区自动隐藏标题栏", "Hide the title bar of rolled-up zones");

	public static string AutoHideHint => T("显示标题栏时才可以设置：卷起后连收起的那一条标题栏也藏起来，鼠标移到原来的位置时再展开，按速览快捷键时露出来。单个分区可在分区菜单「卷起与标题栏 → 卷起后自动隐藏标题栏」里另外设置",
			"Available when title bars are shown. A rolled-up zone hides its remaining title bar too and expands when the pointer moves to where it was; it appears when you "
			+ "press the Peek shortcut. Each zone can override this under Roll-up and title bar > Hide title bar when rolled up in its menu.");

	public static string AutoHideLineLabel => T("隐藏后留一道细线", "Leave a thin line when hidden");

	public static string AutoHideLineHint => T("在藏起来的分区收向的一侧画一道细线，提示分区藏在这里", "Draws a thin line on the side a hidden zone rolled toward, so you know it's there");

	public static string AutoHideLineColorLabel => T("细线颜色", "Line color");

	public static string PickColor => T("选择颜色", "Choose a color");

	public static string AutoHideRevealDelayLabel => T("鼠标停留多久后呼出隐藏的分区", "Show a hidden zone after the pointer rests for");

	public static string SectionTabs => T("标签页", "Tabs");

	public static string TabsFillLabel => T("标签平分标题栏的宽度", "Tabs share the title bar width equally");

	public static string TabsFillHint => T("名称在各自那一格里居中，鼠标不用移很远就能点到", "Each name is centered in its own slot, so tabs are easy to reach");

	public static string TabAlignmentLabel => T("标签靠哪一边排", "Tab alignment");

	public static string TabAlignmentHint => T("不平分宽度时生效", "Used when tabs don't share the width");

	public static string TabHoverLabel => T("鼠标停在标签上时切换", "Switch tabs on hover");

	public static string TabHoverHint => T("关闭后点击标签切换；在标签上滚动滚轮也能切换", "When off, click a tab to switch. Scrolling the mouse wheel over the tabs also switches.");

	public static string TabHoverDelayLabel => T("停留多久切换", "Hover delay");

	public static string SectionMoveResize => T("移动与调整大小", "Move and resize");

	public static string SnapLabel => T("移动或调整分区时自动吸附", "Snap zones when moving or resizing");

	public static string SnapHint => T("吸到屏幕边缘和相邻的分区。拖动时按住 Ctrl 暂停吸附", "Snap to screen edges and neighboring zones. Hold Ctrl while dragging to pause snapping.");

	public static string SnapGridLabel => T("调整大小时按图标整行整列吸附", "Snap size to whole rows and columns of icons");

	public static string SnapGridHint => T("分区尺寸恰好容纳一行、两行……图标时会吸住", "Sizes stick when they fit exactly one, two or more rows of icons");

	public static string SnapGapLabel => T("吸附时分区之间的间距", "Gap between snapped zones");

	public static string SnapGapHint => T("设为 0 时相邻分区紧贴在一起", "At 0, neighboring zones touch");

	public static string FolderZones => T("映射分区", "Folder zones");

	public static string ShowHiddenLabel => T("在映射分区中显示隐藏文件", "Show hidden files in folder zones");

	public static string ShowHiddenHint => T("桌面上的图标跟随资源管理器「查看 → 隐藏的项目」的设置", "Desktop icons follow File Explorer's View > Hidden items setting");

	public static string OpenFoldersInExplorerLabel => T("双击映射分区里的文件夹时用资源管理器打开", "Open folders in File Explorer when double-clicked in folder zones");

	public static string OpenFoldersInExplorerHint => T("关闭时在分区里进入这个文件夹，按 Backspace 或标题栏的返回按钮回到上一级",
			"When off, the folder opens inside the zone; press Backspace or the back button on the title bar to go up");

	public static string SectionManageZones => T("分区管理", "Manage zones");

	public static string NewPortalFenceButton => T("新建文件夹映射分区…", "New folder zone…");

	public static string TidyUpButton => T("一键整理桌面…", "Tidy up desktop…");

	public static string PageAppearance => T("外观", "Appearance");

	public static string AppearancePageHint => T("以下是所有分区的默认外观。单个分区可以在右键菜单里单独设置颜色、不透明度、背景效果、边框、图标大小和间距，以及是否显示图标名称。",
			"These are the defaults for all zones. Right-click a zone to set its color, opacity, background effect, border, icon size, spacing and icon names.");

	public static string SettingsAppearanceTitle => T("设置界面外观", "Settings appearance");
	public static string SettingsFollow => T("跟随格律全局外观", "Match Partita’s global appearance");
	public static string SettingsFollowHint => T("勾选后，设置窗口和调节对话框使用全局颜色、背景效果和圆角。关闭时可单独选择背景。",
			"Use the global color, background effect and corners for Settings and its dialogs. Leave this off to choose a separate background.");
	public static string SettingsBackground => T("设置窗口背景", "Settings window background");
	public static string SettingsSystemDefault => T("系统默认", "System default");
	public static string SettingsBlurHint => T("毛玻璃使用静态壁纸。壁纸不可用时，改用半透明背景。", "Frosted glass uses static wallpaper and falls back to translucency if unavailable.");
	public static string SettingsGlassHint => T("当前未使用实时画面。设置窗口只复用已允许的无边框取景，无法取景时使用静态壁纸或系统亚克力。",
			"Live view is off. Settings only uses displays already approved for borderless capture. Static wallpaper or acrylic is used otherwise.");
	public static string SettingsGlassLive => T("正在使用已允许的显示器取景。停止取景后，设置窗口将改用静态壁纸或系统亚克力。",
			"Using an approved display for live glass. Stopping capture switches Settings to static wallpaper or acrylic.");
	public static string SettingsSolidHint => T("高对比度、关闭透明效果或开启隐私模式时，设置界面使用纯色背景。",
			"Settings uses a solid background in high contrast or privacy mode, or when transparency is off.");
	public static string SettingsFallbackHint => T("当前无法使用所选材质，已临时改用半透明背景。", "This material is unavailable. Settings is temporarily using translucency.");
	public static string MinimizeWindow => T("最小化", "Minimize");
	public static string MaximizeWindow => T("最大化", "Maximize");
	public static string RestoreWindow => T("还原", "Restore");

	public static string CustomColorLabel => T("自定义", "Custom");

	public static string SectionOpacity => T("背景不透明度", "Background opacity");

	public static string FadeContentLabel => T("图标和文字也跟着变淡", "Fade icons and text too");

	public static string FadeContentHint => T("打开后分区里的图标、名称和标题按背景的不透明度一起变淡，整体统一（最低 10%）；关闭时不透明度只管背景。单独设置过不透明度的分区按它自己的值",
			"When on, icons, names and titles in zones fade with the background opacity for a consistent look (minimum 10%). When off, opacity applies only to the background. "
			+ "Zones with their own opacity use their own value.");

	public static string BlurLabel => T("模糊程度", "Blur");

	public static string BlurRadiusHint => T("只对毛玻璃有效，系统亚克力的模糊程度是固定的", "Applies only to frosted glass; system acrylic has a fixed blur");

	public static string ShowBorderLabel => T("显示分区边框", "Show zone borders");

	public static string SectionCornerRadius => T("圆角大小", "Corner radius");

	public static string AcrylicRadiusHint => T("系统亚克力只有三档圆角", "System acrylic has only three corner options");

	public static string SectionIconsAndText => T("图标与文字", "Icons and text");

	public static string DefaultIconSizeLabel => T("默认图标大小", "Default icon size");

	public static string FenceFontLabel => T("分区文字", "Zone text");

	public static string FenceFontHint => T("字号是图标名称的大小，分区标题和标签跟着变", "The size applies to icon names; zone titles and tabs scale with it");

	public static string DesktopFontLabel => T("桌面图标文字", "Desktop icon text");

	public static string DesktopFontHint => T("没放进分区的桌面图标；字号太大时名称可能压到下一行图标", "For desktop icons that aren't in a zone. Very large sizes may overlap the next row of icons.");

	public static string FollowTextScaleLabel => T("字号跟随系统的文本大小", "Follow the Windows text size");

	public static string FollowTextScaleHint => T("Windows「设置 → 辅助功能 → 文本大小」调大后，分区和桌面图标的文字按同样的比例放大，系统改了立即生效；和显示缩放是两回事",
			"When you increase Settings > Accessibility > Text size in Windows, text in zones and on desktop icons grows by the same ratio right away. This is separate from "
			+ "display scaling.");

	public static string ShowIconNamesLabel => T("显示图标名称", "Show icon names");

	public static string ShowIconNamesHint => T("分区的图标视图里在图标下面显示名称；关掉后只显示图标、排得更紧凑，鼠标停在图标上仍能看到名称。单个分区可以在它的右键菜单「图标名称」里单独设置",
			"Shows names under icons in a zone's icon view. When off, only icons are shown and they sit closer together; hover over an icon to see its name. Each zone can set "
			+ "this under Icon names in its context menu.");

	public static string ThumbnailExtensionsLabel => T("显示缩略图的扩展名", "Extensions that show thumbnails");

	public static string ThumbnailExtensionsHint => T("列表里的扩展名显示内容预览，其他文件显示类型图标，文件夹始终显示图标。用空格或逗号分隔，不区分大小写，带不带点都行；清空则所有文件都显示图标",
			"Files with these extensions show a preview of their contents; other files show a type icon, and folders always show an icon. Separate with spaces or commas; case "
			+ "and leading dots don't matter. Leave empty to show icons for all files.");

	public static string TextShadowLabel => T("文字阴影", "Text shadow");

	public static string TextShadowHint => T("在浅色壁纸上让文件名更清晰", "Makes file names easier to read on light wallpapers");

	public static string SectionStaff => T("五线谱装饰", "Staff lines");

	public static string StaffInTitleBarLabel => T("标题栏谱线", "Staff lines in the title bar");

	public static string StaffInTitleBarHint => T("分区标题后面空出来的地方画一行淡淡的五线谱，末尾是和程序图标里一样的一小段音符；标签平分标题栏时没有空位，不画",
			"Draws faint staff lines after the zone title, ending with the same little melody as the app icon. Not shown when tabs share the title bar width equally");

	public static string BarLinesBetweenTabsLabel => T("标签之间的小节线", "Bar lines between tabs");

	public static string BarLinesBetweenTabsHint => T("合并成标签页的分区，在相邻两个标签之间画一道细竖线", "Draws a thin vertical line between neighboring tabs");

	public static string StaffBehindIconsLabel => T("图标后面的谱线", "Staff lines behind icons");

	public static string StaffBehindIconsHint => T("图标视图里每一行图标后面画一组五线谱，图标像音符一样落在谱上，行尾空着时补一小段音符；列表和详细信息视图不画",
			"Each row of icons sits on a staff, like notes, with a short melody where the row has room. Not shown in list and details views");

	public static string SectionAnimation => T("动画", "Animation");

	public static string FlightAnimationLabel => T("图标飞入动画", "Icon fly-in animation");

	public static string FlightAnimationHint => T("开机启动、整理桌面时图标从桌面飞进分区，删除分区时飞回桌面；关掉后图标直接出现在新位置",
			"Icons fly from the desktop into zones at startup and when tidying up, and fly back when a zone is deleted. When off, icons appear in their new place right away.");

	public static string ResetAllAppearance => T("全部重置", "Reset all");

	public static string ResetAppearanceLabel => T("所有分区改用默认外观", "Use the default appearance for all zones");

	public static string ResetAppearanceHint => T("清除各分区单独设置的颜色、不透明度、背景效果、边框、图标大小、间距和图标名称",
			"Clears each zone's own color, opacity, background effect, border, icon size, spacing and icon name settings");

	public static string MenuPrivacyModeLabel => T("隐私模式", "Privacy mode");

	public static string PrivacyModeHint => T("把桌面和分区里的图标换成同色的色团、名称和分区标题模糊打码，适合共享屏幕、录屏或身边有人时；托盘菜单和桌面右键菜单里也能开关",
			"Replaces icons on the desktop and in zones with blobs of color and blurs names and zone titles, for screen sharing, recording or when people are around. You can "
			+ "also turn it on or off from the tray menu and the desktop context menu.");

	public static string SectionPrivacyWhat => T("打码哪些内容", "What to obscure");

	public static string PrivacyIcons => T("图标图片", "Icon images");

	public static string PrivacyTitles => T("分区标题", "Zone titles");

	public static string PrivacyDesktopIcons => T("桌面图标", "Desktop icons");

	public static string PrivacyDesktopIconsHint => T("桌面上没有放进分区的图标；速览的搜索框里来自桌面的那几行也按这里打码",
			"Desktop icons that aren't in a zone. Search results from the desktop in Peek follow this setting too.");

	public static string PrivacyDesktopFences => T("桌面分区", "Desktop zones");

	public static string PrivacyDesktopFencesHint => T("收纳桌面图标的分区；速览的搜索框里来自分区的那几行也按这里打码",
			"Zones that hold desktop icons. Search results from zones in Peek follow this setting too.");

	public static string PrivacyPortalFencesHint => T("显示某个文件夹内容的分区", "Zones that show the contents of a folder");

	public static string PrivacySmartFences => T("智能分区", "Smart zones");

	public static string PrivacySmartFencesHint => T("按条件筛选文件夹内容的分区", "Zones that filter a folder's contents by conditions");

	public static string PrivacyNothingChecked => T("没有勾选任何内容时，打开隐私模式也不会打码", "With nothing checked, privacy mode won't obscure anything");

	public static string SectionOther => T("其他设置", "Other settings");

	public static string PrivacyBlurHint => T("只管名称和分区标题，越往右越模糊；太轻时还能认出单词的轮廓",
			"Applies to names and zone titles; further right is blurrier. Too little blur may leave words recognizable.");

	public static string PrivacyRevealLabel => T("什么时候露出来", "When to reveal");

	public static string PrivacyRevealHint => T("鼠标指着时：桌面和分区里都是指着哪个图标露出哪个，指着标题栏露出分区标题，搜索框露出选中的那一行；桌面在前台时：点了桌面、分区或打开速览时全部露出",
			"On hover: the icon under the pointer is revealed on the desktop and in zones, pointing at a title bar reveals the zone title, and the selected row is revealed in "
			+ "search. When the desktop is active: everything is revealed after you click the desktop or a zone, or open Peek.");

	public static string PrivacyHotkeyLabel => T("开关隐私模式的快捷键", "Privacy mode shortcut");

	public static string PrivacyHotkeyHint => T("开会、共享屏幕前按一下就打开，再按一下关掉", "Press once before a meeting or screen share to turn it on, and again to turn it off");

	public static string LockMethodPassword => T("密码", "Password");

	public static string LockMethodLabel => T("分区密码锁的解锁方式", "Zone password lock unlocks with");

	public static string LockMethodHint => T("Windows Hello 用 PIN、指纹或人脸验证，验证框由系统显示；选它时密码是可选的备用，Hello 用不了时改用密码解锁",
			"Windows Hello verifies with a PIN, fingerprint or face in a Windows prompt. With it, a password is an optional backup used when Windows Hello isn't available.");

	public static string ClearPassword => T("清除密码", "Clear password");

	public static string PasswordLockLabel => T("分区密码锁", "Zone password lock");

	public static string PasswordLockHint => T("在分区右键菜单勾选「密码锁」，验证后才显示图标。卷起或鼠标离开后自动重新锁上。默认不参与速览搜索，可在「常规」中允许搜索加锁桌面分区里的图标。所有分区共用一个密码，配置里只存校验值。用密码解锁时，清除密码会取消所有分区的密码锁。",
			"Turn on Password lock in a zone's context menu to require verification. The zone locks again when rolled up or when the pointer leaves. "
			+ "Peek skips protected zones by default. In General, you can include locked desktop zones. All zones share one password. Only its hash is stored. "
			+ "When unlocking with a password, clearing it removes the lock from all zones.");

	public static string RelockDelayLabel => T("鼠标离开后多久重新锁上", "Lock again after the pointer leaves for");

	public static string RelockDelayHint => T("解锁的分区在鼠标离开这么久之后重新锁上；卷起分区时总是立即锁上",
			"An unlocked zone locks again this long after the pointer leaves; rolling it up always locks it right away");

	public static string PageOverlays => T("角标", "Overlays");

	public static string PageRules => T("整理规则", "Rules");

	public static string RulesPageHint => T("一键整理时，桌面上的图标按下列规则从上到下匹配，归入同名分区（不存在时自动创建）。只是归类显示，文件仍留在桌面文件夹里。每条规则可以按扩展名、名称、快捷方式目标、快捷方式类别匹配：同一栏里用分号分隔的多个值满足一个即可，填了的几栏都要满足，留空的栏不参与。",
			"When you tidy up, desktop icons are matched against these rules from top to bottom and go into the zone with the same name (created if needed). This only changes "
			+ "how they're shown; files stay in your Desktop folder. A rule can match by extension, name, shortcut target and shortcut category: any one of the "
			+ "semicolon-separated values in a field is enough, every filled-in field must match, and empty fields are ignored.");

	public static string AutoOrganizeLabel => T("自动整理新文件", "Tidy up new files automatically");

	public static string AutoOrganizeHint => T("桌面上新出现的文件（如刚下载、刚保存的文件）几秒后自动按规则归入分区",
			"New files on the desktop (such as downloads or files you just saved) are put into zones by the rules after a few seconds");

	public static string SectionRuleList => T("规则列表", "Rules");

	public static string RuleExtensionsPlaceholder => T("扩展名，如 .jpg; .png", "Extensions, e.g. .jpg; .png");

	public static string DeleteRule => T("删除规则", "Delete rule");

	public static string RuleNameTip => T("名称条件，分号分隔。带 * 或 ? 的是通配符（如 *报告*、截图??），不带的是包含（名称里有这段文字就算）。不区分大小写。",
			"Name conditions, separated by semicolons. Values with * or ? are wildcards (such as *report*, Screenshot??); others match names that contain them. Case doesn't "
			+ "matter.");

	public static string RuleNamePlaceholder => T("名称或通配符", "Name pattern");

	public static string RuleTargetTip => T("快捷方式指向的程序，分号分隔，只对快捷方式起作用。写 exe 名（如 photoshop.exe、*code*.exe）按程序名匹配；含 \\ / : 的按完整目标匹配（如 D:\\Games\\*、steam://*）。",
			"Programs that shortcuts point to, separated by semicolons; applies only to shortcuts. An exe name (such as photoshop.exe, *code*.exe) matches the program name; "
			+ "entries containing \\ / : match the full target (such as D:\\Games\\*, steam://*).");

	public static string RuleTargetPlaceholder => T("快捷方式目标", "Shortcut target");

	public static string RuleCategoryTip => T("快捷方式分类表里的类别名（如 游戏），目标程序在分类表的这个类别里才算。点下面的「编辑分类表…」修改分类表。",
			"A category name from the shortcut category list (such as Games). Matches when the target program is in that category. Click \"Edit category list…\" below to change "
			+ "the list.");

	public static string RuleCategoryPlaceholder => T("快捷方式类别", "Shortcut category");

	public static string RuleFoldersHint => T("桌面上的所有文件夹", "All folders on the desktop");

	public static string RuleFallbackHint => T("其他规则都没有匹配到的项目", "Items no other rule matches");

	public static string AddFallbackRule => T("添加兜底规则", "Add catch-all rule");

	public static string AddFallbackRuleTip => T("收纳其他规则都没有匹配到的项目，固定排在最后", "Holds items no other rule matches; always stays last");

	public static string ResetRules => T("恢复默认规则", "Reset rules");

	public static string TidyUpNow => T("立即整理桌面…", "Tidy up desktop now…");

	public static string SectionCategories => T("快捷方式分类表", "Shortcut category list");

	public static string CategoriesHint => T("内置一份常见软件的分类（设计、社交、下载、多媒体、开发、游戏），按快捷方式指向的程序归类，识别不到的仍归入「快捷方式」。分类表是数据目录里的 shortcut-categories.json，可以自己增删类别和程序，保存后下次整理生效。",
			"A built-in list sorts common software into categories (Design, Social, Downloads, Media, Development, Games) by the program a shortcut points to; anything not "
			+ "recognized still goes to Shortcuts. The list is shortcut-categories.json in the data folder. Add or remove categories and programs freely; changes apply the next "
			+ "time you tidy up.");

	public static string AddCategoryRules => T("添加分类规则", "Add category rules");

	public static string AddCategoryRulesTip => T("为分类表里还没有规则的类别各建一条规则，排在「快捷方式」规则前面",
			"Adds a rule for each category in the list that has no rule yet, placed before the Shortcuts rule");

	public static string EditCategories => T("编辑分类表…", "Edit category list…");

	public static string PageBackup => T("备份", "Backup");

	public static string BackupPageHint => T($"备份包含全部分区（位置、成员、外观）和所有设置。一键整理、删除分区、恢复配置之前会自动备份一份，只保留最近 30 份。恢复后程序会重新启动。",
			"A backup contains all zones (position, contents, appearance) and all settings. A backup is made automatically before tidying up, deleting a zone or restoring "
			+ $"settings, and the latest 30 are kept. {ProductName} restarts after a restore.");

	public static string BackupNow => T("立即备份", "Back up now");

	public static string ExportSettingsButton => T("导出当前配置…", "Export settings…");

	public static string ImportSettingsButton => T("从文件恢复…", "Restore from file…");

	public static string SectionBackups => T("备份列表", "Backups");

	public static string NoBackups => T("还没有备份", "No backups yet");

	public static string DeleteBackup => T("删除这份备份", "Delete this backup");

	public static string Restore => T("恢复", "Restore");

	public static string ResetPageHint => T("将各项设置恢复成默认值。恢复前会自动备份当前配置，可在「备份」页找回。",
			"Reset settings to their defaults. Your current settings are backed up first and can be found on the Backup page.");

	public static string ResetAllButton => T("恢复全部默认设置…", "Reset all settings…");

	public static string ResetAllTitle => T("恢复全部默认设置", "Reset all settings");

	public static string ResetAllHint => T("常规、桌面、分区、外观、隐私模式、角标各页的选项和整理规则恢复成默认值；已经建好的分区、分区里的图标和各分区单独设置的外观都不受影响。恢复前自动备份一份",
			"Resets the options on the General, Desktop, Zones, Appearance, Privacy mode and Overlays pages and the rules. Existing zones, their icons and each zone's own "
			+ "appearance aren't affected. A backup is made first.");

	public static string PageHelp => T("使用说明", "Help");

	public static string PageCredits => T("致谢", "Credits");

	public static string CreditsHint => T($"{ProductName}能有今天的样子，离不开下面这些用户：他们报告问题后耐心地发日志、一遍遍帮忙测试，或者提出了被采纳的好建议。谢谢你们！",
			$"{ProductName} wouldn't be what it is without these users. They reported problems and patiently sent logs, tested again and again, or suggested great ideas that were "
			+ "adopted. Thank you!");

	public static string PageAbout => T("关于", "About");

	public static string SponsorBadge => T("赞助版", "Supporter edition");

	public static string SponsorThanksTitle => T("感谢你的赞助", "Thank you for your support");

	public static string SponsorThanksNote => T($"谢谢你愿意为{ProductName}付费。每一份赞助，都是我继续把它打磨下去的底气。",
			$"Thank you for choosing to pay for {ProductName}. Every bit of support gives me the confidence to keep polishing it.");

	public static string SectionUpdates => T("更新", "Updates");

	public static string CheckUpdate => T("检查更新", "Check for updates");

	public static string AutoUpdateLabel => T("自动检查更新", "Check for updates automatically");

	public static string AutoUpdateHint => T("启动后和之后每天检查一次新版本，有新版本时在通知区提示", "Checks at startup and then once a day, and shows a notification when a new version is available");

	public static string UpdateNotesMissingPrefix => T("暂时取不到这次的更新内容，可以", "The release notes aren't available right now. You can ");

	public static string UpdateInstallHint => T($"下载完成后会自动安装并退出{ProductName}，装完自动重新启动；系统会弹出管理员确认",
			$"After downloading, {ProductName} installs the update, closes and starts again. Windows asks for administrator permission.");

	public static string InstallUpdate => T("立即更新", "Update now");

	public static string SkipUpdate => T("跳过此版本", "Skip this version");

	public static string StoreUpdatesLabel => T("由 Microsoft Store 自动更新", "Updated automatically by the Microsoft Store");

	public static string StoreUpdatesHint => T("也可以在 Microsoft Store 的「库」里手动获取更新", "You can also get updates manually from Library in the Microsoft Store");

	public static string RustTrialLabel => T("试用 Rust 版（预览）", "Try the Rust version (preview)");

	public static string RustTrialHint => T($"用 Rust 重写的{ProductName}，占用内存更少。不用安装，随时可以回到现在这一版",
			$"{ProductName} rewritten in Rust, using less memory. Nothing to install, and you can return to this version at any time");

	public static string RustTrialButton => T("试用…", "Try it…");

	public static string SectionData => T("数据", "Data");

	public static string Open => T("打开", "Open");

	public static string DataDirLabel => T("配置与日志目录", "Settings and log folder");

	public static string SectionFeedback => T("反馈", "Feedback");

	public static string OpenReleasesPage => T("打开发行版页面", "Open the releases page");

	public static string ViewOnReleasesPage => T("到发行版页面查看", "view them on the releases page");

	public static string FeedbackButton => T("反馈问题", "Report a problem");

	public static string FeedbackLabel => T("遇到问题或有建议", "Found a problem or have a suggestion?");

	public static string FeedbackHint => T("在 GitHub 上提交；报告问题时附上上面目录里的 app.log，更容易查清原因",
			"Submit it on GitHub. Attaching app.log from the folder above makes problems easier to track down.");
}
