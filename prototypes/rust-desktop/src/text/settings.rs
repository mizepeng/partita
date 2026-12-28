//! 设置窗口和对话框里的文字，措辞与 WPF 版的 `Core/L*.cs` 一致。

use serde::{Deserialize, Serialize};

use super::{Language, choose, language};
use crate::badges::State as OverlayState;
use crate::moment::Local;
use crate::preview::Status as PreviewStatus;
use crate::settings::store::BackupReason;
use crate::settings::{BackgroundEffect, LanguagePreference, OverlayMode, PrivacyReveal, StartupVisibility, TabAlignment};

texts! {
	// 设置窗口
	reset_page_title: "恢复默认", "Reset to defaults";
	reset_page_button: "恢复默认", "Reset";
	language_section: "语言", "Language";
	language_title: "界面语言", "Display language";
	language_hint: "改了要重启格律才生效。跟随系统：Windows 显示语言是中文时用简体中文，其他语言用英文", "Takes effect after Partita restarts. Follow system uses Simplified Chinese when the Windows display language is Chinese, and English otherwise.";
	restart_reason_overlays: "取消勾选的角标处理程序：角标已不再显示，但已经载入的扩展要重启格律才会卸载", "Unchecked overlay handlers: the overlays are no longer shown, but extensions that are already loaded are unloaded only after Partita restarts";
	restart_reason_hardware: "关掉了硬件加速：已改用 CPU 绘制，但显卡驱动已经占用的内存要重启格律才会释放", "Hardware acceleration turned off: drawing now uses the CPU, but memory already held by the graphics driver is freed only after Partita restarts";
	restart_reason_language: "界面语言：要重启格律才会切换", "Display language: switches after Partita restarts";
}

texts! {
	// 设置窗口各页
	settings_title: "格律设置", "Partita settings";
	page_general: "常规", "General";
	section_startup: "启动", "Startup";
	auto_start_label: "开机自动启动", "Start with Windows";
	auto_start_hint: "登录 Windows 后自动显示分区", "Show zones automatically after you sign in to Windows";
	section_search: "搜索", "Search";
	clear: "清除", "Clear";
	peek_hotkey_label: "速览的快捷键", "Peek shortcut";
	peek_hotkey_hint: "把所有分区和桌面图标浮到当前窗口上面，同时弹出搜索框（支持全拼和首字母）；按 Esc、点空白处、打开或拖动图标后恢复", "Brings all zones and desktop icons above the current window and opens a search box. Press Esc, click an empty area, or open or drag an icon to go back.";
	peek_search_label: "速览时弹出搜索框", "Show the search box in Peek";
	peek_search_hint: "关掉后速览只把分区和桌面图标浮上来，不弹出搜索框", "When off, Peek only brings zones and desktop icons to the front.";
	peek_search_locked_label: "在速览中搜索加锁分区的图标", "Search icons in locked zones in Peek";
	peek_search_locked_hint: "开启后，即使桌面分区仍有密码锁，输入关键词也能找到并打开里面的图标。未输入时仍隐藏。", "When on, typing in Peek lets you find and open icons even in locked desktop zones. They stay hidden until you type.";
	peek_search_locked_verify: "验证后允许在速览中搜索并打开加锁桌面分区的图标。", "Verify to allow Peek to find and open icons in locked desktop zones.";
	section_preview: "文件预览", "File preview";
	redetect: "重新检测", "Detect again";
	space_preview_label: "空格预览文件", "Preview files with Space";
	space_preview_hint: "选中桌面或分区里的文件后按空格键预览。默认使用格律内置预览，也可指定一个第三方工具。", "Press Space on a file in a zone or on the desktop. Use Partita Preview by default or choose one external tool.";
	preview_off: "关闭", "Off";
	preview_follow: "内置预览跟随格律外观", "Match Partita appearance in built-in previews";
	preview_custom: "自定义程序", "Custom program";
	preview_args_hint: "命令行参数（{path} 会替换为选中文件的路径，默认 \"{path}\"）", "Command-line arguments ({path} is replaced with the selected file's path; default \"{path}\")";
	section_performance: "性能", "Performance";
	hardware_acceleration_label: "硬件加速", "Hardware acceleration";
	hardware_acceleration_hint: "用显卡绘制分区、桌面图标、搜索框和动画，效果更流畅，但会提高显卡负载和内存占用。关掉后立即改用 CPU 绘制，但显卡驱动已经占用的内存要重启格律软件才会释放（不用重启电脑）", "Uses the graphics card to draw zones, desktop icons, the search box and animations for smoother results, at the cost of more GPU load and memory. Turning it off switches to the CPU right away, but memory already held by the graphics driver is freed only after Partita restarts (no PC restart needed).";
	reset_page_label: "把这一页的设置恢复成默认值", "Reset the settings on this page to their defaults";
	page_desktop: "桌面", "Desktop";
	desktop_page_hint: "在桌面空白处和桌面图标上的操作。", "What happens on empty desktop space and on desktop icons.";
	section_mouse: "鼠标操作", "Mouse";
	double_click_hide_label: "双击桌面空白处隐藏/显示", "Double-click empty desktop space to hide or show";
	double_click_hide_hint: "再次双击即可恢复；隐藏哪些也可以在托盘菜单和桌面右键菜单里选", "Double-click again to bring them back. You can also choose what to hide from the tray menu or the desktop context menu.";
	startup_visibility_label: "启动时", "At startup";
	startup_visibility_hint: "开机或重新打开格律时显示还是隐藏；隐藏后双击桌面空白处恢复", "Whether to show or hide them when Windows starts or Partita reopens. When hidden, double-click empty desktop space to show them.";
	draw_to_create_label: "在桌面上用左键框选后新建分区", "Draw a box on the desktop to create a zone";
	draw_to_create_hint: "用左键在桌面空白处拖出选框，松开后在选框旁选择创建分区或映射分区；框住图标时只是选中，按住 Alt 框选才新建分区并收进这些图标", "Drag with the left button on empty desktop space, then choose to create a zone or folder zone next to the box. A box around icons just selects them; hold Alt to create a zone that holds them.";
	single_click_desktop_label: "单击打开桌面图标", "Open desktop icons with a single click";
	single_click_desktop_hint: "只管没放进分区的桌面图标，分区里的在「分区」页单独设置；按住 Ctrl 或 Shift 单击仍是多选，改名用 F2 或右键菜单", "Applies to desktop icons that aren't in a zone; icons in zones are set on the Zones page. Ctrl- or Shift-click still selects multiple icons; rename with F2 or the context menu.";
	section_context_menu: "右键菜单", "Context menu";
	show_in_desktop_menu_label: "在桌面右键菜单中显示格律", "Show Partita in the desktop context menu";
	show_in_desktop_menu_hint: "只在桌面空白处右键时出现；用安装包安装时，Windows 11 的新式菜单里也会出现", "Appears only when you right-click empty desktop space. When installed with the installer, it also appears in the new Windows 11 menu.";
	page_zones: "分区", "Zones";
	raise_fence_on_click_label: "点击分区时临时置顶", "Temporarily bring a zone to the front when clicked";
	raise_fence_on_click_hint: "点击分区露出的部分，就能看到被其他窗口挡住的图标。点分区外或按 Esc 立即恢复，只移开鼠标则等 300 毫秒", "Click the visible part of a zone to reach icons behind other windows. Click outside or press Esc to send it back immediately, or move the pointer away for 300 ms.";
	section_icons: "图标", "Icons";
	single_click_fence_label: "单击打开分区里的图标", "Open icons in zones with a single click";
	single_click_fence_hint: "桌面上没放进分区的图标在「桌面」页单独设置；按住 Ctrl 或 Shift 单击仍是多选，改名用 F2 或右键菜单", "Desktop icons that aren't in a zone are set on the Desktop page. Ctrl- or Shift-click still selects multiple icons; rename with F2 or the context menu.";
	section_roll_up: "卷起与展开", "Roll up and expand";
	hover_expand_label: "卷起的分区在鼠标悬停时自动展开", "Expand rolled-up zones on hover";
	hover_expand_hint: "双击分区标题栏可以卷起或展开分区", "Double-click a zone's title bar to roll it up or expand it";
	yield_after_open_label: "从分区打开应用程序后，悬停展开的分区自动退到后面", "Send a hover-expanded zone back after you open an app from it";
	yield_after_open_hint: "切换到其他窗口时也一样，被盖住就收起。关闭后，分区会一直在最前面，直到鼠标移开", "Also applies when you switch to another window. The zone rolls up once a window covers it. When this is off, the zone stays in front until the pointer leaves.";
	collapse_delay_label: "鼠标移开后多久收起", "Roll up again after the pointer leaves for";
	show_title_bars_label: "显示分区标题栏", "Show zone title bars";
	show_title_bars_hint: "总开关，默认开启。关掉后标题栏一直藏着（卷起后也一样），图标占满整个分区；按住 Alt 在分区里拖动来移动它，右键空白处打开分区菜单，按速览快捷键时露出来。单个分区可在分区菜单「卷起与标题栏 → 标题栏」里另外设置", "Master switch, on by default. When off, title bars stay hidden (also when rolled up) and icons fill the whole zone. Hold Alt and drag inside a zone to move it, right-click empty space for the zone menu; title bars appear when you press the Peek shortcut. Each zone can override this under Roll-up and title bar > Title bar in its menu.";
	auto_hide_label: "卷起的分区自动隐藏标题栏", "Hide the title bar of rolled-up zones";
	auto_hide_hint: "显示标题栏时才可以设置：卷起后连收起的那一条标题栏也藏起来，鼠标移到原来的位置时再展开，按速览快捷键时露出来。单个分区可在分区菜单「卷起与标题栏 → 卷起后自动隐藏标题栏」里另外设置", "Available when title bars are shown. A rolled-up zone hides its remaining title bar too and expands when the pointer moves to where it was; it appears when you press the Peek shortcut. Each zone can override this under Roll-up and title bar > Hide title bar when rolled up in its menu.";
	auto_hide_line_label: "隐藏后留一道细线", "Leave a thin line when hidden";
	auto_hide_line_hint: "在藏起来的分区收向的一侧画一道细线，提示分区藏在这里", "Draws a thin line on the side a hidden zone rolled toward, so you know it's there";
	auto_hide_line_color_label: "细线颜色", "Line color";
	pick_color: "选择颜色", "Choose a color";
	auto_hide_reveal_delay_label: "鼠标停留多久后呼出隐藏的分区", "Show a hidden zone after the pointer rests for";
	section_tabs: "标签页", "Tabs";
	tabs_fill_label: "标签平分标题栏的宽度", "Tabs share the title bar width equally";
	tabs_fill_hint: "名称在各自那一格里居中，鼠标不用移很远就能点到", "Each name is centered in its own slot, so tabs are easy to reach";
	tab_alignment_label: "标签靠哪一边排", "Tab alignment";
	tab_alignment_hint: "不平分宽度时生效", "Used when tabs don't share the width";
	tab_hover_label: "鼠标停在标签上时切换", "Switch tabs on hover";
	tab_hover_hint: "关闭后点击标签切换；在标签上滚动滚轮也能切换", "When off, click a tab to switch. Scrolling the mouse wheel over the tabs also switches.";
	tab_hover_delay_label: "停留多久切换", "Hover delay";
	section_move_resize: "移动与调整大小", "Move and resize";
	snap_label: "移动或调整分区时自动吸附对齐", "Snap zones when moving or resizing";
	snap_hint: "对齐工作区和分区的边缘、中心与间距。拖动时按住 Ctrl 暂停吸附", "Snap to edges, centers and equal gaps. Hold Ctrl while dragging to pause snapping.";
	snap_grid_label: "调整大小时按图标整行整列吸附", "Snap size to whole rows and columns of icons";
	snap_grid_hint: "分区尺寸恰好容纳一行、两行……图标时会吸住", "Sizes stick when they fit exactly one, two or more rows of icons";
	snap_gap_label: "吸附时分区之间的间距", "Gap between snapped zones";
	snap_gap_hint: "设为 0 时相邻分区紧贴在一起", "At 0, neighboring zones touch";
	folder_zones: "映射分区", "Folder zones";
	show_hidden_label: "在映射分区中显示隐藏文件", "Show hidden files in folder zones";
	show_hidden_hint: "桌面上的图标跟随资源管理器「查看 → 隐藏的项目」的设置", "Desktop icons follow File Explorer's View > Hidden items setting";
	open_folders_in_explorer_label: "双击映射分区里的文件夹时用资源管理器打开", "Open folders in File Explorer when double-clicked in folder zones";
	open_folders_in_explorer_hint: "关闭时在分区里进入这个文件夹，按 Backspace 或标题栏的返回按钮回到上一级", "When off, the folder opens inside the zone; press Backspace or the back button on the title bar to go up";
	section_manage_zones: "分区管理", "Manage zones";
	new_portal_fence_button: "新建文件夹映射分区…", "New folder zone…";
	tidy_up_button: "一键整理桌面…", "Tidy up desktop…";
	page_appearance: "外观", "Appearance";
	appearance_page_hint: "以下是所有分区的默认外观。单个分区可以在右键菜单里单独设置颜色、不透明度、背景效果、边框、图标大小和间距，以及是否显示图标名称。", "These are the defaults for all zones. Right-click a zone to set its color, opacity, background effect, border, icon size, spacing and icon names.";
	settings_appearance_title: "设置界面外观", "Settings appearance";
	settings_follow: "跟随格律全局外观", "Match Partita’s global appearance";
	settings_follow_hint: "勾选后，设置窗口和调节对话框使用全局颜色、背景效果和圆角。关闭时可单独选择背景。", "Use the global color, background effect and corners for Settings and its dialogs. Leave this off to choose a separate background.";
	settings_background: "设置窗口背景", "Settings window background";
	settings_system_default: "系统默认", "System default";
	settings_blur_hint: "毛玻璃使用静态壁纸。壁纸不可用时，改用半透明背景。", "Frosted glass uses static wallpaper and falls back to translucency if unavailable.";
	settings_glass_hint: "当前未使用实时画面。设置窗口只复用已允许的无边框取景，无法取景时使用静态壁纸或系统亚克力。", "Live view is off. Settings only uses displays already approved for borderless capture. Static wallpaper or acrylic is used otherwise.";
	settings_glass_live: "正在使用已允许的显示器取景。停止取景后，设置窗口将改用静态壁纸或系统亚克力。", "Using an approved display for live glass. Stopping capture switches Settings to static wallpaper or acrylic.";
	settings_solid_hint: "高对比度、关闭透明效果或开启隐私模式时，设置界面使用纯色背景。", "Settings uses a solid background in high contrast or privacy mode, or when transparency is off.";
	settings_fallback_hint: "当前无法使用所选材质，已临时改用半透明背景。", "This material is unavailable. Settings is temporarily using translucency.";
	minimize_window: "最小化", "Minimize";
	maximize_window: "最大化", "Maximize";
	restore_window: "还原", "Restore";
	custom_color_label: "自定义", "Custom";
	section_opacity: "背景不透明度", "Background opacity";
	fade_content_label: "图标和文字也跟着变淡", "Fade icons and text too";
	fade_content_hint: "打开后分区里的图标、名称和标题按背景的不透明度一起变淡，整体统一（最低 10%）；关闭时不透明度只管背景。单独设置过不透明度的分区按它自己的值", "When on, icons, names and titles in zones fade with the background opacity for a consistent look (minimum 10%). When off, opacity applies only to the background. Zones with their own opacity use their own value.";
	blur_label: "模糊程度", "Blur";
	blur_radius_hint: "只对毛玻璃有效，系统亚克力的模糊程度是固定的", "Applies only to frosted glass; system acrylic has a fixed blur";
	show_border_label: "显示分区边框", "Show zone borders";
	section_corner_radius: "圆角大小", "Corner radius";
	acrylic_radius_hint: "系统亚克力只有三档圆角", "System acrylic has only three corner options";
	section_icons_and_text: "图标与文字", "Icons and text";
	default_icon_size_label: "默认图标大小", "Default icon size";
	fence_font_label: "分区文字", "Zone text";
	fence_font_hint: "字号是图标名称的大小，分区标题和标签跟着变", "The size applies to icon names; zone titles and tabs scale with it";
	desktop_font_label: "桌面图标文字", "Desktop icon text";
	desktop_font_hint: "没放进分区的桌面图标；字号太大时名称可能压到下一行图标", "For desktop icons that aren't in a zone. Very large sizes may overlap the next row of icons.";
	follow_text_scale_label: "字号跟随系统的文本大小", "Follow the Windows text size";
	follow_text_scale_hint: "Windows「设置 → 辅助功能 → 文本大小」调大后，分区和桌面图标的文字按同样的比例放大，系统改了立即生效；和显示缩放是两回事", "When you increase Settings > Accessibility > Text size in Windows, text in zones and on desktop icons grows by the same ratio right away. This is separate from display scaling.";
	show_icon_names_label: "显示图标名称", "Show icon names";
	show_icon_names_hint: "分区的图标视图里在图标下面显示名称；关掉后只显示图标、排得更紧凑，鼠标停在图标上仍能看到名称。单个分区可以在它的右键菜单「图标名称」里单独设置", "Shows names under icons in a zone's icon view. When off, only icons are shown and they sit closer together; hover over an icon to see its name. Each zone can set this under Icon names in its context menu.";
	thumbnail_extensions_label: "显示缩略图的扩展名", "Extensions that show thumbnails";
	thumbnail_extensions_hint: "列表里的扩展名显示内容预览，其他文件显示类型图标，文件夹始终显示图标。用空格或逗号分隔，不区分大小写，带不带点都行；清空则所有文件都显示图标", "Files with these extensions show a preview of their contents; other files show a type icon, and folders always show an icon. Separate with spaces or commas; case and leading dots don't matter. Leave empty to show icons for all files.";
	text_shadow_label: "文字阴影", "Text shadow";
	text_shadow_hint: "在浅色壁纸上让文件名更清晰", "Makes file names easier to read on light wallpapers";
	section_staff: "五线谱装饰", "Staff lines";
	staff_in_title_bar_label: "标题栏谱线", "Staff lines in the title bar";
	staff_in_title_bar_hint: "分区标题后面空出来的地方画一行淡淡的五线谱，末尾是和程序图标里一样的一小段音符；标签平分标题栏时没有空位，不画", "Draws faint staff lines after the zone title, ending with the same little melody as the app icon. Not shown when tabs share the title bar width equally";
	bar_lines_between_tabs_label: "标签之间的小节线", "Bar lines between tabs";
	bar_lines_between_tabs_hint: "合并成标签页的分区，在相邻两个标签之间画一道细竖线", "Draws a thin vertical line between neighboring tabs";
	staff_behind_icons_label: "图标后面的谱线", "Staff lines behind icons";
	staff_behind_icons_hint: "图标视图里每一行图标后面画一组五线谱，图标像音符一样落在谱上，行尾空着时补一小段音符；列表和详细信息视图不画", "Each row of icons sits on a staff, like notes, with a short melody where the row has room. Not shown in list and details views";
	section_animation: "动画", "Animation";
	flight_animation_label: "图标飞入动画", "Icon fly-in animation";
	flight_animation_hint: "开机启动、整理桌面时图标从桌面飞进分区，删除分区时飞回桌面；关掉后图标直接出现在新位置", "Icons fly from the desktop into zones at startup and when tidying up, and fly back when a zone is deleted. When off, icons appear in their new place right away.";
	reset_all_appearance: "全部重置", "Reset all";
	reset_appearance_label: "所有分区改用默认外观", "Use the default appearance for all zones";
	reset_appearance_hint: "清除各分区单独设置的颜色、不透明度、背景效果、边框、图标大小、间距和图标名称", "Clears each zone's own color, opacity, background effect, border, icon size, spacing and icon name settings";
	menu_privacy_mode_label: "隐私模式", "Privacy mode";
	privacy_mode_hint: "把桌面和分区里的图标换成同色的色团、名称和分区标题模糊打码，适合共享屏幕、录屏或身边有人时；托盘菜单和桌面右键菜单里也能开关", "Replaces icons on the desktop and in zones with blobs of color and blurs names and zone titles, for screen sharing, recording or when people are around. You can also turn it on or off from the tray menu and the desktop context menu.";
	section_privacy_what: "打码哪些内容", "What to obscure";
	privacy_icons: "图标图片", "Icon images";
	privacy_titles: "分区标题", "Zone titles";
	privacy_desktop_icons: "桌面图标", "Desktop icons";
	privacy_desktop_icons_hint: "桌面上没有放进分区的图标；速览的搜索框里来自桌面的那几行也按这里打码", "Desktop icons that aren't in a zone. Search results from the desktop in Peek follow this setting too.";
	privacy_desktop_fences: "桌面分区", "Desktop zones";
	privacy_desktop_fences_hint: "收纳桌面图标的分区；速览的搜索框里来自分区的那几行也按这里打码", "Zones that hold desktop icons. Search results from zones in Peek follow this setting too.";
	privacy_portal_fences_hint: "显示某个文件夹内容的分区", "Zones that show the contents of a folder";
	privacy_smart_fences: "智能分区", "Smart zones";
	privacy_smart_fences_hint: "按条件筛选文件夹内容的分区", "Zones that filter a folder's contents by conditions";
	privacy_nothing_checked: "没有勾选任何内容时，打开隐私模式也不会打码", "With nothing checked, privacy mode won't obscure anything";
	section_other: "其他设置", "Other settings";
	privacy_blur_hint: "只管名称和分区标题，越往右越模糊；太轻时还能认出单词的轮廓", "Applies to names and zone titles; further right is blurrier. Too little blur may leave words recognizable.";
	privacy_reveal_label: "什么时候露出来", "When to reveal";
	privacy_reveal_hint: "鼠标指着时：桌面和分区里都是指着哪个图标露出哪个，指着标题栏露出分区标题，搜索框露出选中的那一行；桌面在前台时：点了桌面、分区或打开速览时全部露出", "On hover: the icon under the pointer is revealed on the desktop and in zones, pointing at a title bar reveals the zone title, and the selected row is revealed in search. When the desktop is active: everything is revealed after you click the desktop or a zone, or open Peek.";
	privacy_hotkey_label: "开关隐私模式的快捷键", "Privacy mode shortcut";
	privacy_hotkey_hint: "开会、共享屏幕前按一下就打开，再按一下关掉", "Press once before a meeting or screen share to turn it on, and again to turn it off";
	lock_method_password: "密码", "Password";
	lock_method_label: "分区密码锁的解锁方式", "Zone password lock unlocks with";
	lock_method_hint: "Windows Hello 用 PIN、指纹或人脸验证，验证框由系统显示；选它时密码是可选的备用，Hello 用不了时改用密码解锁", "Windows Hello verifies with a PIN, fingerprint or face in a Windows prompt. With it, a password is an optional backup used when Windows Hello isn't available.";
	clear_password: "清除密码", "Clear password";
	password_lock_label: "分区密码锁", "Zone password lock";
	password_lock_hint: "在分区右键菜单勾选「密码锁」，验证后才显示图标。卷起或鼠标离开后自动重新锁上。默认不参与速览搜索，可在「常规」中允许搜索加锁桌面分区里的图标。所有分区共用一个密码，配置里只存校验值。用密码解锁时，清除密码会取消所有分区的密码锁。", "Turn on Password lock in a zone's context menu to require verification. The zone locks again when rolled up or when the pointer leaves. Peek skips protected zones by default. In General, you can include locked desktop zones. All zones share one password. Only its hash is stored. When unlocking with a password, clearing it removes the lock from all zones.";
	relock_delay_label: "鼠标离开后多久重新锁上", "Lock again after the pointer leaves for";
	relock_delay_hint: "解锁的分区在鼠标离开这么久之后重新锁上；卷起分区时总是立即锁上", "An unlocked zone locks again this long after the pointer leaves; rolling it up always locks it right away";
	page_overlays: "角标", "Overlays";
	page_rules: "整理规则", "Rules";
	rules_page_hint: "一键整理时，桌面上的图标按下列规则从上到下匹配，归入同名分区（不存在时自动创建）。只是归类显示，文件仍留在桌面文件夹里。每条规则可以按扩展名、名称、快捷方式目标、快捷方式类别匹配：同一栏里用分号分隔的多个值满足一个即可，填了的几栏都要满足，留空的栏不参与。", "When you tidy up, desktop icons are matched against these rules from top to bottom and go into the zone with the same name (created if needed). This only changes how they're shown; files stay in your Desktop folder. A rule can match by extension, name, shortcut target and shortcut category: any one of the semicolon-separated values in a field is enough, every filled-in field must match, and empty fields are ignored.";
	auto_organize_label: "自动整理新文件", "Tidy up new files automatically";
	auto_organize_hint: "桌面上新出现的文件（如刚下载、刚保存的文件）几秒后自动按规则归入分区", "New files on the desktop (such as downloads or files you just saved) are put into zones by the rules after a few seconds";
	section_rule_list: "规则列表", "Rules";
	rule_extensions_placeholder: "扩展名，如 .jpg; .png", "Extensions, e.g. .jpg; .png";
	delete_rule: "删除规则", "Delete rule";
	rule_name_tip: "名称条件，分号分隔。带 * 或 ? 的是通配符（如 *报告*、截图??），不带的是包含（名称里有这段文字就算）。不区分大小写。", "Name conditions, separated by semicolons. Values with * or ? are wildcards (such as *report*, Screenshot??); others match names that contain them. Case doesn't matter.";
	rule_name_placeholder: "名称或通配符", "Name pattern";
	rule_target_tip: "快捷方式指向的程序，分号分隔，只对快捷方式起作用。写 exe 名（如 photoshop.exe、*code*.exe）按程序名匹配；含 \\ / : 的按完整目标匹配（如 D:\\Games\\*、steam://*）。", "Programs that shortcuts point to, separated by semicolons; applies only to shortcuts. An exe name (such as photoshop.exe, *code*.exe) matches the program name; entries containing \\ / : match the full target (such as D:\\Games\\*, steam://*).";
	rule_target_placeholder: "快捷方式目标", "Shortcut target";
	rule_category_tip: "快捷方式分类表里的类别名（如 游戏），目标程序在分类表的这个类别里才算。点下面的「编辑分类表…」修改分类表。", "A category name from the shortcut category list (such as Games). Matches when the target program is in that category. Click \"Edit category list…\" below to change the list.";
	rule_category_placeholder: "快捷方式类别", "Shortcut category";
	rule_folders_hint: "桌面上的所有文件夹", "All folders on the desktop";
	rule_fallback_hint: "其他规则都没有匹配到的项目", "Items no other rule matches";
	add_fallback_rule: "添加兜底规则", "Add catch-all rule";
	add_fallback_rule_tip: "收纳其他规则都没有匹配到的项目，固定排在最后", "Holds items no other rule matches; always stays last";
	reset_rules: "恢复默认规则", "Reset rules";
	tidy_up_now: "立即整理桌面…", "Tidy up desktop now…";
	section_categories: "快捷方式分类表", "Shortcut category list";
	categories_hint: "内置一份常见软件的分类（设计、社交、下载、多媒体、开发、游戏），按快捷方式指向的程序归类，识别不到的仍归入「快捷方式」。分类表是数据目录里的 shortcut-categories.json，可以自己增删类别和程序，保存后下次整理生效。", "A built-in list sorts common software into categories (Design, Social, Downloads, Media, Development, Games) by the program a shortcut points to; anything not recognized still goes to Shortcuts. The list is shortcut-categories.json in the data folder. Add or remove categories and programs freely; changes apply the next time you tidy up.";
	add_category_rules: "添加分类规则", "Add category rules";
	add_category_rules_tip: "为分类表里还没有规则的类别各建一条规则，排在「快捷方式」规则前面", "Adds a rule for each category in the list that has no rule yet, placed before the Shortcuts rule";
	edit_categories: "编辑分类表…", "Edit category list…";
	page_backup: "备份", "Backup";
	backup_page_hint: "备份包含全部分区（位置、成员、外观）和所有设置。一键整理、删除分区、恢复配置之前会自动备份一份，只保留最近 30 份。恢复后程序会重新启动。", "A backup contains all zones (position, contents, appearance) and all settings. A backup is made automatically before tidying up, deleting a zone or restoring settings, and the latest 30 are kept. Partita restarts after a restore.";
	backup_now: "立即备份", "Back up now";
	export_settings_button: "导出当前配置…", "Export settings…";
	import_settings_button: "从文件恢复…", "Restore from file…";
	section_backups: "备份列表", "Backups";
	no_backups: "还没有备份", "No backups yet";
	delete_backup: "删除这份备份", "Delete this backup";
	restore: "恢复", "Restore";
	reset_page_hint: "将各项设置恢复成默认值。恢复前会自动备份当前配置，可在「备份」页找回。", "Reset settings to their defaults. Your current settings are backed up first and can be found on the Backup page.";
	reset_all_button: "恢复全部默认设置…", "Reset all settings…";
	reset_all_title: "恢复全部默认设置", "Reset all settings";
	reset_all_hint: "常规、桌面、分区、外观、隐私模式、角标各页的选项和整理规则恢复成默认值；已经建好的分区、分区里的图标和各分区单独设置的外观都不受影响。恢复前自动备份一份", "Resets the options on the General, Desktop, Zones, Appearance, Privacy mode and Overlays pages and the rules. Existing zones, their icons and each zone's own appearance aren't affected. A backup is made first.";
	page_help: "使用说明", "Help";
	page_credits: "致谢", "Credits";
	credits_hint: "格律能有今天的样子，离不开下面这些用户：他们报告问题后耐心地发日志、一遍遍帮忙测试，或者提出了被采纳的好建议。谢谢你们！", "Partita wouldn't be what it is without these users. They reported problems and patiently sent logs, tested again and again, or suggested great ideas that were adopted. Thank you!";
	page_about: "关于", "About";
	sponsor_badge: "赞助版", "Supporter edition";
	sponsor_thanks_title: "感谢你的赞助", "Thank you for your support";
	sponsor_thanks_note: "谢谢你愿意为格律付费。每一份赞助，都是我继续把它打磨下去的底气。", "Thank you for choosing to pay for Partita. Every bit of support gives me the confidence to keep polishing it.";
	section_updates: "更新", "Updates";
	check_update: "检查更新", "Check for updates";
	auto_update_label: "自动检查更新", "Check for updates automatically";
	auto_update_hint: "启动后和之后每天检查一次新版本，有新版本时在通知区提示", "Checks at startup and then once a day, and shows a notification when a new version is available";
	update_notes_missing_prefix: "暂时取不到这次的更新内容，可以", "The release notes aren't available right now. You can ";
	update_install_hint: "下载完成后会自动安装并退出格律，装完自动重新启动；系统会弹出管理员确认", "After downloading, Partita installs the update, closes and starts again. Windows asks for administrator permission.";
	install_update: "立即更新", "Update now";
	skip_update: "跳过此版本", "Skip this version";
	store_updates_label: "由 Microsoft Store 自动更新", "Updated automatically by the Microsoft Store";
	store_updates_hint: "也可以在 Microsoft Store 的「库」里手动获取更新", "You can also get updates manually from Library in the Microsoft Store";
	section_data: "数据", "Data";
	open: "打开", "Open";
	data_dir_label: "配置与日志目录", "Settings and log folder";
	section_feedback: "反馈", "Feedback";
	open_releases_page: "打开发行版页面", "Open the releases page";
	view_on_releases_page: "到发行版页面查看", "view them on the releases page";
	feedback_button: "反馈问题", "Report a problem";
	feedback_label: "遇到问题或有建议", "Found a problem or have a suggestion?";
	feedback_hint: "在 GitHub 上提交；报告问题时附上上面目录里的 app.log，更容易查清原因", "Submit it on GitHub. Attaching app.log from the folder above makes problems easier to track down.";
}

texts! {
	// 设置窗口里会变的
	built_in_preview: "格律内置预览", "Partita Preview";
	preview_included: "无需安装", "Built in";
	preview_tool_installed: "已安装", "Installed";
	preview_tool_not_found: "未检测到", "Not found";
	preview_tool_running: "运行中", "Running";
	preview_tool_running_store: "运行中（商店版可能受沙盒限制）", "Running (the Store version may be limited by its sandbox)";
	preview_tool_installed_not_running: "已安装（未运行）", "Installed (not running)";
	preview_pulse: "Pulse", "Pulse";
	preview_pulse_ready: "插件已连接", "Extension connected";
	preview_pulse_disconnected: "运行中，插件未连接", "Running, extension disconnected";
	preview_pulse_setup: "在 Pulse 的「扩展商店」中选择「从文件安装」，导入 Partita.PulsePreview.pulse-ext，启用后重启 Pulse，再点「重新检测」。预览时保持 Pulse 运行。", "In the Pulse extension store, install Partita.PulsePreview.pulse-ext from file. Enable it, restart Pulse and click Detect again. Keep Pulse running.";
	pulse_install: "安装并启用插件", "Install and enable";
	pulse_export: "导出插件…", "Export extension…";
	pulse_install_hint: "格律已附带预览插件。安装并启用后，请启动或重启 Pulse。", "The extension is included. Start or restart Pulse after installation.";
	pulse_consent: "安装并启用格律自带的本地原生扩展？该扩展将在 Pulse 进程内以你的权限运行，接收选中文件的路径。安装后需要重启 Pulse。", "Install and enable the bundled native extension? It runs with your privileges in Pulse and receives selected file paths. Restart Pulse after installation.";
	pulse_installed: "插件已安装，等待连接", "Installed, waiting for Pulse";
	pulse_off: "插件已停用", "Extension disabled";
	pulse_disabled: "请在 Pulse 扩展商店启用「格律预览」，然后重启 Pulse。", "Enable Partita Preview in Pulse’s extension store and restart Pulse.";
	pulse_restart: "请重启 Pulse 后重新检测。", "Restart Pulse, then click Detect again.";
	pulse_start: "请启动 Pulse 后重新检测。", "Start Pulse, then click Detect again.";
	pulse_manual: "无法安全地自动安装。请在 Pulse 中检查现有插件，或导出插件并在扩展商店选择「从文件安装」。", "Check the extension in Pulse or export it and choose Install from file in the Pulse extension store.";
	pulse_failed: "操作未完成。请检查扩展目录、文件是否已存在及 Pulse 的签名策略，再重新检测。", "Check the extension folder, existing files and Pulse signature policy, then click Detect again.";
	pulse_exported: "插件已导出。请在 Pulse 扩展商店选择「从文件安装」。", "Exported. Choose Install from file in the Pulse extension store.";
	pick_preview_program: "选择预览程序", "Choose a preview program";
	exe_filter: "可执行文件 (*.exe)|*.exe|所有文件 (*.*)|*.*", "Programs (*.exe)|*.exe|All files (*.*)|*.*";
	restart_app_title: "重启格律软件", "Restart Partita";
	restart_app_now: "现在重启格律", "Restart Partita now";
	hotkey_not_set: "未设置", "Not set";
	hotkey_press: "请按下组合键", "Press a key combination";
	relock_immediately: "离开就锁", "Immediately";
	lock_method_title: "解锁方式", "Unlock method";
	radius_square: "直角", "Square";
	radius_small: "小圆角", "Slightly rounded";
	radius_round: "圆角", "Rounded";
	glass_refraction: "折射强度", "Refraction";
	glass_softness: "柔化程度", "Softness";
	glass_dispersion: "边缘色散", "Dispersion";
	glass_shine: "反光强度", "Highlights";
	glass_pointer: "高光跟随鼠标", "Highlights follow the pointer";
	glass_settings: "液态玻璃", "Liquid glass";
	glass_hint: "折射强度设为负值可反转弯曲方向。仅影响使用液态玻璃的分区。", "Negative refraction reverses the bend. Only affects liquid glass zones.";
	blur_unavailable: "检测到动态壁纸，毛玻璃暂不可用。切回静态壁纸后恢复。", "Frosted glass is unavailable while live wallpaper is active.";
	system_default_font: "系统默认", "System default";
	snap_gap_touching: "紧贴", "Touching";
	immediately: "立即", "Immediately";
	reset_appearance_title: "重置外观", "Reset appearance";
	reset_appearance_confirm: "所有分区单独设置的颜色、不透明度、背景效果、边框、图标大小、间距和图标名称都将清除，改用默认外观。", "Each zone's own color, opacity, background effect, border, icon size, spacing and icon name settings will be cleared. All zones will use the default appearance.";
	reset_all_confirm: "常规、桌面、分区、外观、隐私模式、角标各页的选项和整理规则都将恢复成默认值，自己加的整理规则会被删除。\n\n已经建好的分区、分区里的图标和各分区单独设置的外观都不受影响。\n\n恢复前会自动备份一份，可以在「备份」页的备份列表里找回。", "The options on the General, Desktop, Zones, Appearance, Privacy mode and Overlays pages and the rules will be reset to their defaults, and rules you added will be deleted.\n\nExisting zones, their icons and each zone's own appearance aren't affected.\n\nA backup is made first, and you can find it in the list on the Backup page.";
	reset_all_button_short: "全部恢复", "Reset all";
	new_rule_name: "新规则", "New rule";
	all_categories_have_rules: "分类表里的每个类别都已经有规则了。", "Every category in the list already has a rule.";
	edit_categories_title: "编辑分类表", "Edit category list";
	reset_rules_confirm: "当前规则将被替换为默认规则，确定吗？", "Your current rules will be replaced with the default rules. Continue?";
	category_missing_hint: "分类表里没有这个类别", "This category isn't in the category list";
	export_settings_title: "导出当前配置", "Export settings";
	settings_file_filter: "格律配置 (*.json)|*.json", "Partita settings (*.json)|*.json";
	import_settings_title: "从文件恢复配置", "Restore settings from a file";
	update_checking: "正在检查…", "Checking…";
	update_verifying: "正在核对安装包…", "Verifying the installer…";
	update_starting_installer: "正在启动安装程序…", "Starting the installer…";
	update_downloaded: "下载完成", "Download complete";
	update_never_checked: "尚未检查", "Not checked yet";
	update_failed_title: "格律更新失败", "Partita update failed";
	update_download_canceled: "已取消下载", "Download canceled";
	update_signature_failed: "安装包未通过完整性或签名校验，请重试。", "The installer failed the integrity or signature check. Please try again.";
	update_confirm_installer: "正在启动安装程序，请在系统弹出的确认里点「是」", "Starting the installer. Click Yes when Windows asks for permission.";
	update_installer_started: "安装程序已启动，格律即将退出，装完会自动重新启动", "The installer has started. Partita will close now and start again after the update.";
	update_install_canceled: "已取消安装，可以再点「立即更新」", "Installation canceled. You can click Update now again.";
	release_notes_chinese: "在发行版页面查看更新内容", "Release notes (Chinese)";
	website_link: "官网", "Website";
	thanks_load_failed_link: "致谢名单读取失败 →", "Couldn't load the credits →";
}

pub fn version_label(version: &str) -> String {
	pick!("版本 {version}", "Version {version}")
}

pub fn hotkey_in_use(hotkey: &str) -> String {
	pick!("{hotkey} 已被其他程序占用，请换一个组合键", "{hotkey} is used by another app. Choose a different combination.")
}

pub fn hello_check_failed(error: &str) -> String {
	pick!("检查 Windows Hello 时出错：{error}", "Couldn't check Windows Hello: {error}")
}

pub fn lock_method_change_failed(error: &str) -> String {
	pick!("更换时出错：{error}", "Couldn't change it: {error}")
}

pub fn edit_categories_failed(error: &str) -> String {
	pick!("打不开分类表：{error}", "Couldn't open the category list: {error}")
}

pub fn export_failed(error: &str) -> String {
	pick!("导出失败：{error}", "Couldn't export: {error}")
}

pub fn update_up_to_date(version: &str) -> String {
	pick!("已是最新版本 {version}", "You're up to date ({version})")
}

pub fn update_found(version: &str) -> String {
	pick!("发现新版本 {version}", "New version available: {version}")
}

pub fn update_downloading(version: &str) -> String {
	pick!("正在下载 {version}", "Downloading {version}")
}

pub fn update_check_failed(error: &str) -> String {
	pick!("无法获取最新版本信息：{error}", "Couldn't get the latest version info: {error}")
}

pub fn git_hub_rate_limited(detail: &str) -> String {
	pick!("GitHub 接口被限流（{detail}）", "GitHub's API rate limit was reached ({detail})")
}

pub fn update_notification_title(version: &str) -> String {
	pick!("格律 {version} 已发布", "Partita {version} is available")
}

pub fn update_notification_body(current: &str) -> String {
	pick!("当前版本 {current}，点击查看更新内容并更新。", "You have version {current}. Click for details and to update.")
}

pub fn update_failed_body(reason: &str) -> String {
	pick!("{reason}\n点击查看详情。", "{reason}\nClick for details.")
}

pub fn update_skipped(tag: &str) -> String {
	pick!("已跳过 {tag}", "Skipped {tag}")
}

pub fn update_download_failed(error: &str) -> String {
	pick!("下载安装包失败：{error}", "Couldn't download the installer: {error}")
}

pub fn update_installer_failed(error: &str) -> String {
	pick!("无法启动安装程序：{error}", "Couldn't start the installer: {error}")
}

pub fn thanks_load_failed(error: &str) -> String {
	pick!("致谢名单读取失败：{error}", "Couldn't load the credits: {error}")
}

texts! {
	// 液态玻璃的编辑器
	glass_saver: "系统节电时", "Energy saver";
	glass_transparency: "跟随 Windows 透明效果", "Follow Windows transparency";
	glass_system_off: "当前系统已关闭透明效果或启用高对比度。", "Transparency is disabled or High Contrast is active.";
	glass_editor: "液态玻璃设置", "Glass editor";
	glass_edit: "调节液态玻璃…", "Customize liquid glass…";
	glass_local: "只调整这个分区的材质", "Material for this zone";
	glass_global: "调整跟随全局的液态玻璃分区", "Material for zones using global glass settings";
	glass_profiles: "材质预设", "Material presets";
	glass_draft_pending: "请先应用或取消当前调节，再编辑其他分区或全局材质。", "Apply or cancel the current changes before editing another zone or the global material.";
	glass_original: "对比原设置", "Compare with original";
	glass_restore: "恢复预设", "Restore preset";
	glass_style_name: "预设名称", "Preset name";
	glass_duplicate: "另存副本", "Save a copy";
	glass_rename: "重命名", "Rename";
	glass_delete: "删除", "Delete";
	glass_import: "导入…", "Import…";
	glass_export: "导出…", "Export…";
	glass_preview: "合成壁纸预览 · 移动鼠标或点击试试", "Sample wallpaper · Move the pointer or click";
	glass_bad_name: "名称须为 1～48 个字符，不能重名，最多保存 100 份。", "Use a unique name of 1–48 characters. Up to 100 presets.";
	glass_bad_file: "文件不可用，请检查格式、版本、参数或访问权限。", "Check file format, version, parameter ranges and file access.";
	glass_copy_info: "预设以副本应用。删除或重命名不会改变其他分区。", "Presets apply as copies. Deleting or renaming will not change other zones.";
	glass_filter: "液态玻璃预设 (*.json)|*.json", "Liquid glass preset (*.json)|*.json";
	glass_tab_lens: "透镜", "Lens";
	glass_tab_material: "材质", "Surface";
	glass_tab_light: "光影", "Lighting";
	glass_tab_motion: "交互", "Motion";
	glass_tab_device: "画质", "Quality";
	glass_tab_source: "取景", "Source";
	glass_quality_mode: "画质预设", "Quality preset";
	glass_render_scale: "渲染比例", "Render scale";
	glass_rate: "帧率上限", "Frame rate limit";
	glass_refresh: "跟随刷新率", "Match refresh rate";
	glass_aa: "边缘抗锯齿", "Anti-aliasing";
	glass_samples: "柔化采样", "Blur sampling";
	glass_lighting: "动态光照", "Lighting";
	glass_motion: "流体动画", "Motion";
	glass_fullscreen: "全屏应用运行时", "Full-screen apps";
	glass_device_hint: "画质与取景适用于本机所有玻璃分区，不随材质导出。主预览按所选比例渲染，缩略图固定为 100%。极致档为 150%，可手动调至 200%。比例越高，显存占用越大。", "Quality and source apply to all glass zones on this PC and are excluded from exports. The main preview uses your render scale. Thumbnails use 100%. Ultra uses 150%. You can set up to 200% manually. Higher scales use more GPU memory.";
	glass_source_title: "屏幕实时取景", "Live display capture";
	glass_off: "未启动屏幕取景", "Display capture off";
	glass_choose_source: "手动指定显示器", "Choose displays manually";
	glass_source_changed: "显示器或桌面会话已变化，请刷新显示器列表。", "Display or session changed. Refresh the display list.";
	glass_auto: "自动跟随分区和预览窗口取景", "Automatically follow zones and previews";
	glass_connect: "开启自动取景", "Enable auto capture";
	glass_waiting: "已开启自动取景，等待可用的玻璃分区和桌面。", "Auto capture is on. Waiting for an available glass zone and desktop.";
	glass_start: "使用所选显示器", "Use selected displays";
	glass_stop: "停止取景", "Stop capture";
	glass_rescan: "刷新显示器", "Refresh displays";
	glass_running: "正在取景", "Capturing";
	glass_starting: "等待第一帧", "Waiting for a frame";
	glass_paused: "暂停取景", "Paused";
	glass_occluded: "取景范围内的玻璃分区均被遮挡，移开窗口后自动恢复。", "All glass zones in the capture area are covered. Capture resumes when uncovered.";
	glass_checking: "暂时无法核实窗口层级或排除覆盖层，正在重试。", "Checking window order and overlay exclusions. Retrying…";
	glass_failure: "屏幕取景不可用。请检查系统支持和授权，或重新选择显示器。", "Display capture unavailable. Check support and permissions or select the display again.";
	glass_stopped: "取景已停止，需手动重新开启", "Capture stopped. Start again manually.";
	glass_consent_pending: "正在等待 Windows 确认是否隐藏取景边框…", "Waiting for Windows to confirm borderless capture…";
	glass_border_required: " · 系统保留取景边框", " · System border enabled";
	glass_preview_source: "打开玻璃预览时，会自动跟随窗口所在的显示器取景。", "Capture automatically follows glass previews when opened.";
	glass_preview_ready: "已就绪，玻璃预览打开时取景", "Ready to capture while a glass preview is open";
	glass_preview_unavailable: "预览使用系统背景。实时预览需要允许显示器无边框取景。", "Previews use the system backdrop. Live previews require borderless display capture.";
	glass_unavailable: "请启用硬件加速并显示液态玻璃分区，或为玻璃预览选择显示器。隐私模式、锁定或会话断开时无法取景。", "Enable acceleration and show a glass zone or choose a display for glass previews. Capture is unavailable in privacy mode or while locked or disconnected.";
	glass_source_help: "仅在分区或预览所在的屏幕取景，跨屏时分别显示两侧画面。画面可能包含其他应用，仅在本机处理，不保存、不上传。若系统要求显示边框，预览使用系统背景。", "Only displays with zones or previews are captured. A window spanning displays uses the image from each display. Frames may include other apps and stay local without being saved or uploaded. Previews use the system backdrop if a border is required.";
	glass_manual_hint: "可多选。应用后关闭自动取景，仅本次运行使用勾选的屏幕。停止取景后保持关闭。取消材质编辑不会撤销取景更改。", "Select one or more displays. Applying disables auto capture and limits capture to your selection for this session. Stopping keeps capture off. Canceling material edits does not undo capture changes.";
	glass_hdr: "HDR 显示器（以浮点格式取景）", "HDR display (floating point)";
	glass_failed_preview: "预览不可用，请检查硬件加速和显卡支持。", "Preview unavailable. Check GPU support and hardware acceleration.";
	glass_default_material: "使用全局材质", "Use global material";
	glass_close: "关闭", "Close";
	glass_pick: "请先选择要取景的显示器。", "Select a display to capture first.";
	glass_reset_all: "恢复默认", "Reset";
	glass_preset_intro: "预设只改材质。全局画质可在「画质」页单独设置。", "Presets change the material only. Set global quality on the Quality tab.";
	glass_on_desktop: "在分区上预览", "Preview on zones";
	glass_device_card: "全局画质设置", "Global quality settings";
	glass_speed_hint: "滑块设为零可关闭相应特效。", "Set an effect to zero to turn it off.";
}

pub fn glass_legacy_preset(name: &str) -> String {
	pick!("{name}（旧版）", "{name} (legacy)")
}

pub fn glass_custom_preset(name: &str) -> String {
	pick!("自定义 · {name}", "Custom · {name}")
}

pub fn glass_source_name(index: usize, detail: &str) -> String {
	pick!("显示器 {index} · {detail}", "Display {index} · {detail}")
}

texts! {
	// 各种选项的名称
	color_graphite: "石墨黑", "Graphite";
	color_space_gray: "深空灰", "Space gray";
	color_navy: "海军蓝", "Navy";
	color_sky_blue: "天空蓝", "Sky blue";
	color_teal: "湖水青", "Teal";
	color_forest: "森林绿", "Forest green";
	color_twilight: "暮光紫", "Twilight purple";
	color_rose: "玫瑰红", "Rose";
	color_amber: "琥珀橙", "Amber";
	color_cloud: "云朵白", "Cloud white";
}

texts! {
	// 角标
	overlays_page_hint: "图标上叠加的小标记：快捷方式箭头、共享，以及 TortoiseGit、网盘等软件的状态角标。一个图标只显示一个角标。这里的设置只影响格律显示的图标，不改系统设置。", "Small marks on top of icons: shortcut arrows, sharing, and status overlays from apps such as TortoiseGit and cloud drives. An icon shows only one overlay. These settings only affect icons shown by Partita, not Windows settings.";
	overlay_order_label: "角标顺序", "Overlay order";
	overlay_follow_system_hint: "跟随系统：和资源管理器一样，由 Windows 加载的角标处理程序按各自报告的优先级决定；Windows 的角标位置有限，按名称排在后面的处理程序分不到位置就不显示", "Follow system: like File Explorer, the overlay handlers loaded by Windows decide by the priority each one reports. Windows has a limited number of overlay slots, so handlers later in name order may not get one and aren't shown.";
	overlay_custom_hint: "自定义顺序：由格律自己加载勾选的角标处理程序，按下面列表的顺序取第一个认领的角标", "Custom order: Partita loads the checked overlay handlers itself and uses the first overlay claimed in the order of the list below.";
	show_shortcut_arrows_label: "显示快捷方式小箭头", "Show shortcut arrows";
	show_shortcut_arrows_hint: "快捷方式图标左下角的箭头", "The arrow at the lower left of shortcut icons";
	overlay_custom_order_label: "自定义顺序", "Custom order";
	overlay_custom_order_hint: "拖动左边的把手调整顺序，越靠前越优先，图标显示第一个认领它的角标。每项注明它在系统里的加载情况；处理程序自己没有提供角标、无法加载的不能勾选。取消勾选后角标立即不再显示，但已经载入的扩展要重启格律软件才会卸载（不用重启电脑）", "Drag the handle on the left to reorder; items higher in the list take priority, and an icon shows the first overlay that claims it. Each item shows how it's loaded in Windows; handlers that provide no overlay or can't be loaded can't be checked. Unchecked overlays stop showing right away, but extensions that are already loaded are unloaded only after Partita restarts (no PC restart needed).";
	select_all: "全选", "Select all";
	overlay_checking: "正在检查角标处理程序…", "Checking overlay handlers…";
	system_overlays: "系统角标", "System overlays";
	system_overlays_hint: "Windows 内置的角标，包含下面三项", "Overlays built into Windows, including the three below";
	overlay_state_unknown: "加载情况未知", "Load status unknown";
	drag_to_reorder: "拖动调整顺序", "Drag to reorder";
	overlay_shortcut_arrow: "快捷方式箭头", "Shortcut arrow";
	overlay_shortcut_arrow_hint: "快捷方式、目录联接左下角的箭头", "The arrow at the lower left of shortcuts and directory junctions";
	overlay_share: "共享", "Sharing";
	overlay_share_hint: "共享出去的文件夹", "Shared folders";
	overlay_other_system: "其他系统角标", "Other system overlays";
	overlay_other_system_hint: "Windows 的其他内置角标，没法事先列全", "Other overlays built into Windows; they can't all be listed in advance";
	overlay_seen: "遇到过：", "Seen so far:";
	select_none: "全不选", "Select none";
}

pub fn overlay_seen_item(overlay: usize, path: &str) -> String {
	pick!("序号 {overlay}，例如 {path}", "Index {overlay}, for example {path}")
}

texts! {
	// 对话框
	disk_icon: "磁盘", "Drive";
	disk_changed: "磁盘未就绪或已更换。请刷新桌面后重新选择。", "The drive is unavailable or has changed. Refresh the desktop and select it again.";
	disk_action_unavailable: "桌面磁盘图标不支持此操作。其他项目未改动，请单独选择后再试。", "The selection includes a desktop drive icon that doesn't support this action. Select the other items separately. No items were changed.";
	open_failed_title: "打开失败", "Couldn't open";
	delete_mixed_title: "删除多个项目", "Delete multiple items";
	delete: "删除", "Delete";
	rename_title: "重命名", "Rename";
	rename_invalid_chars: "文件名不能包含下列任何字符：\n\\ / : * ? \" < > |", "A file name can't contain any of the following characters:\n\\ / : * ? \" < > |";
	drop_failed_title: "拖放失败", "Couldn't drop";
	opacity_dialog_title: "分区不透明度", "Zone opacity";
	opacity_dialog_hint: "拖动滑块调整背景的不透明度，分区会实时预览；方向键每次调 1%。", "Drag the slider to adjust the background opacity. The zone previews the change as you go; the arrow keys change it by 1%.";
	password_current: "当前密码", "Current password";
	password_new: "新密码", "New password";
	password_confirm: "再输一遍新密码", "Confirm new password";
	caps_lock_on: "大写锁定已打开", "Caps Lock is on";
	password_empty: "新密码不能为空", "The new password can't be empty";
	password_mismatch: "两次输入的新密码不一样", "The new passwords don't match";
	smart_dialog_window_title: "智能分区", "Smart zone";
	smart_dialog_hint: "分区实时显示来源文件夹里符合下面全部条件的项目，只是显示，文件不移动。留空的条件不参与；只看来源文件夹这一层，文件夹按它自己的修改时间判断，设了扩展名或大小时不显示文件夹。", "The zone shows the items in the source folder that meet all the conditions below. It only shows them; files aren't moved. Empty conditions are ignored. Only the top level of the source folder is checked; folders are judged by their own modified date and are hidden when an extension or size is set.";
	smart_dialog_name: "分区名称", "Zone name";
	smart_dialog_folder: "来源文件夹", "Source folder";
	browse: "浏览…", "Browse…";
	smart_dialog_modified: "修改时间", "Modified";
	smart_dialog_within_prefix: "最近", "Within the last";
	smart_dialog_within_suffix: "天以内（留空不限）", "days (leave empty for any)";
	smart_dialog_extensions: "扩展名", "Extensions";
	smart_dialog_extensions_tip: "用分号分隔，例如 .zip; .7z；留空不限", "Separate with semicolons, for example .zip; .7z. Leave empty for any.";
	smart_dialog_names: "名称", "Name";
	smart_dialog_names_tip: "用分号分隔，带 * 或 ? 的是通配符（如 截图*），不带的是包含；留空不限", "Separate with semicolons. Patterns with * or ? are wildcards (such as Screenshot*); others match names that contain them. Leave empty for any.";
	smart_dialog_size: "大小", "Size";
	smart_dialog_larger_than: "大于", "Larger than";
	smart_dialog_smaller_than: "MB，小于", "MB, smaller than";
	smart_dialog_subfolders: "进入子文件夹后也按这些条件筛选", "Also filter inside subfolders";
	smart_dialog_subfolders_hint: "关闭时，在分区里双击文件夹进入后显示里面的全部内容", "When off, opening a folder in the zone shows everything inside it";
	smart_dialog_pick_folder: "选择智能分区的来源文件夹", "Choose the source folder for the smart zone";
	smart_dialog_need_name: "请填写分区名称。", "Enter a zone name.";
	smart_dialog_no_desktop: "桌面上的图标已经由分区和桌面显示，来源文件夹不能选桌面。", "Desktop icons are already shown by zones and the desktop, so the source folder can't be the desktop.";
	smart_dialog_bad_days: "修改时间的天数要填正整数，不限就留空。", "Enter a whole number of days for the modified date, or leave it empty for any.";
	smart_dialog_bad_size: "大小要填不小于 0 的数字（单位 MB），不限就留空。", "Enter a size of 0 or more (in MB), or leave it empty for any.";
	smart_dialog_bad_range: "「大于」要比「小于」的值小，否则没有文件符合。", "\"Larger than\" must be less than \"smaller than\", or no files will match.";
}

pub fn open_failed(name: &str, error: &str) -> String {
	pick!("无法打开「{name}」：\n{error}", "Couldn't open \"{name}\":\n{error}")
}

pub fn shortcut_name(name: &str) -> String {
	pick!("{name} - 快捷方式", "{name} - Shortcut")
}

pub fn smart_dialog_folder_missing(folder: &str) -> String {
	pick!("来源文件夹不存在：{folder}", "The source folder doesn't exist: {folder}")
}

texts! {
	// 分区
	pick_portal_folder: "选择要映射到分区的文件夹", "Choose a folder to show in a zone";
	new_portal_fence_title: "新建映射分区", "New folder zone";
	folder_already_mapped: "这个文件夹已经有对应的分区了。", "This folder already has a zone.";
	smart_fence_default_title: "智能分区", "Smart zone";
	new_smart_fence_title: "新建智能分区", "New smart zone";
	pick_new_portal_folder: "选择要映射的文件夹", "Choose a folder";
	change_portal_folder_title: "更换映射文件夹", "Change folder";
	no_desktop_portal: "桌面上的图标请直接拖进普通分区收纳，不需要映射桌面文件夹。", "Drag desktop icons straight into a regular zone. There's no need to show the Desktop folder in a zone.";
	delete_fence_title: "删除分区", "Delete zone";
	draw_create_fence: "创建分区", "Create zone";
	draw_create_portal_fence: "创建映射分区…", "Create folder zone…";
	draw_create_smart_fence: "创建智能分区", "Create smart zone";
	highlight_red: "红色", "Red";
	highlight_orange: "橙色", "Orange";
	highlight_yellow: "黄色", "Yellow";
	highlight_green: "绿色", "Green";
	highlight_blue: "蓝色", "Blue";
	highlight_purple: "紫色", "Purple";
	remove_highlight: "取消高亮", "Remove highlight";
	highlight: "高亮", "Highlight";
	apply_appearance_title: "外观应用到所有分区", "Apply appearance to all zones";
	apply: "应用", "Apply";
	restore_settings_title: "恢复配置", "Restore settings";
	restore_confirm: "将用这份配置替换当前的全部分区和设置，程序会重新启动。\n\n当前配置会先自动备份一份，恢复错了可以再恢复回来。", "All your current zones and settings will be replaced with this file, and Partita will restart.\n\nYour current settings are backed up first, so you can switch back if needed.";
	restore_and_restart: "恢复并重启", "Restore and restart";
	set_fence_password_title: "设置分区密码", "Set zone password";
	change_fence_password_title: "修改分区密码", "Change zone password";
	set_fence_password_first: "上了密码锁的分区要输入这个密码才显示里面的图标，卷起或鼠标离开后自动重新锁上。所有分区共用这一个密码，可以在设置的「隐私模式」页修改，也可以改用 Windows Hello 解锁。", "Zones with a password lock show their icons only after you enter this password, and lock again when rolled up or when the pointer leaves. All zones share this password. You can change it on the Privacy mode page in settings, or unlock with Windows Hello instead.";
	fence_password_backup: "解锁方式是 Windows Hello，这个密码在 Hello 用不了时备用。所有分区共用这一个密码。", "Zones unlock with Windows Hello. This password is a backup for when Windows Hello isn't available. All zones share this password.";
	fence_password_main: "上了密码锁的分区要输入这个密码才显示里面的图标。所有分区共用这一个密码。", "Zones with a password lock show their icons only after you enter this password. All zones share this password.";
	clear_fence_password_title: "清除分区密码", "Clear zone password";
	cannot_lock_title: "没法上锁", "Can't lock";
	hello_unavailable_title: "Windows Hello 用不了", "Windows Hello isn't available";
	hello_verify_to_switch: "验证一次，之后分区密码锁用 Windows Hello 解锁", "Verify once to unlock zones with Windows Hello from now on";
	hello_available: "可以使用", "Available";
	hello_device_not_present: "这台电脑没有可用的 Windows Hello 设备", "This PC has no Windows Hello device";
	hello_not_configured: "还没有设置 Windows Hello（PIN、指纹或人脸）", "Windows Hello (PIN, fingerprint or face) isn't set up";
	hello_disabled_by_policy: "Windows Hello 被组策略禁用了", "Windows Hello is turned off by Group Policy";
	hello_device_busy: "Windows Hello 设备正忙", "The Windows Hello device is busy";
	hello_verified: "验证通过", "Verified";
	hello_retries_exhausted: "验证失败次数太多", "Too many failed attempts";
	hello_canceled: "取消了验证", "Verification was canceled";
}

pub fn smart_source_unavailable(error: &str) -> String {
	pick!("取不到来源文件夹：{error}", "Couldn't get the source folder: {error}")
}

pub fn smart_source_missing(folder: &str) -> String {
	pick!("来源文件夹不存在：{folder}", "The source folder doesn't exist: {folder}")
}

pub fn already_mapped(folder: &str, title: &str) -> String {
	pick!("「{folder}」已经映射成分区「{title}」了。", "\"{folder}\" is already shown in the zone \"{title}\".")
}

pub fn restore_unreadable(error: &str) -> String {
	pick!("无法读取这个配置文件：{error}", "Couldn't read this settings file: {error}")
}

texts! {
	// 文件预览
	file_preview_overview: "目录", "Contents";
	file_preview_pages: "页面", "Pages";
	file_preview_deck: "幻灯片", "Slides";
	file_preview_sheets: "工作表", "Sheets";
	file_preview_toggle: "显示或隐藏目录", "Show or hide navigation";
	file_preview_reading: "阅读", "Read";
	file_preview_source: "源码", "Source";
	file_preview_by_name: "名称", "Name";
	file_preview_by_size: "大小", "Size";
	file_preview_grid: "表格", "Table";
	file_preview_copy: "复制", "Copy";
	file_preview_loading: "正在读取…", "Loading…";
	file_preview_previous: "上一项", "Previous item";
	file_preview_next: "下一项", "Next item";
	file_preview_close: "关闭预览", "Close preview";
	file_preview_open: "打开", "Open";
	preview_background: "预览窗口外观", "Preview appearance";
	preview_default: "默认", "Default";
	preview_follow_hint: "毛玻璃和液态玻璃共用「外观」中的显示器取景设置。无法无边框取景时，预览使用系统亚克力。", "Frosted and liquid glass follow the display capture settings in Appearance. Preview falls back to system acrylic if borderless capture is unavailable.";
	file_preview_fit: "适应", "Fit";
	file_preview_in: "放大", "Zoom in";
	file_preview_out: "缩小", "Zoom out";
	file_preview_next_page: "下一页", "Next page";
	file_preview_previous_page: "上一页", "Previous page";
	file_preview_volume: "音量", "Volume";
	file_preview_mute: "静音", "Mute";
	file_preview_unmute: "取消静音", "Unmute";
	file_preview_play: "播放", "Play";
	file_preview_pause: "暂停", "Pause";
	file_preview_seek: "播放进度", "Playback position";
	file_preview_help: "空格或 Esc 收起", "Space or Esc to close";
	file_preview_empty: "没有可显示的内容", "Nothing to display";
	file_preview_folder: "文件夹", "Folder";
	file_preview_document: "正文摘录", "Document text";
	file_preview_cells: "单元格内容", "Cell values";
	file_preview_frame: "仅显示首帧", "First frame only";
	file_preview_reduced: "已缩小预览", "Reduced resolution";
	file_preview_no_media: "系统无法播放此文件", "Windows could not play this file";
	file_preview_elevated: "请在普通权限下预览媒体", "Run Partita without elevation to preview media";
}

pub fn file_preview_slide(page: usize, total: usize) -> String {
	pick!("第 {page} / {total} 张", "Slide {page} / {total}")
}

pub fn file_preview_sheet(page: usize, total: usize) -> String {
	pick!("表 {page} / {total}", "Sheet {page} / {total}")
}

pub fn file_preview_table_size(rows: usize, columns: usize) -> String {
	pick!("{rows} 行 × {columns} 列", "{rows} rows × {columns} columns")
}

pub fn file_preview_back(name: &str) -> String {
	pick!("返回「{name}」（Backspace）", "Back to \"{name}\" (Backspace)")
}

pub fn file_preview_cant_open(name: &str) -> String {
	pick!("无法打开「{name}」", "Couldn't open \"{name}\"")
}

pub fn file_preview_count(count: usize) -> String {
	pick!("已列出 {count} 项", "Items shown: {count}")
}

pub fn file_preview_page(page: usize, total: usize) -> String {
	pick!("第 {page} / {total} 页", "Page {page} / {total}")
}

texts! {
	// 文件搜索
	file_search_title: "在速览中搜索本机文件", "Search local files in Peek";
	file_search_hint: "输入至少两个字符后开始搜索。关闭后只搜桌面图标。", "Type at least two characters to search. When off, only desktop icons are searched.";
	built_in_search: "内置 Everything", "Built-in Everything";
	external_search: "外部 Everything", "External Everything";
	use_external_search: "使用已安装的 Everything", "Use my installed copy of Everything";
	external_search_hint: "请先启动自己的 Everything。格律会使用它现有的索引和排除规则，切换时保留已安装的格律索引服务。", "Start your copy of Everything to use its index and exclusions. Switching keeps any existing Partita indexing service installed.";
	external_search_missing: "未检测到运行中的 Everything，请先启动它", "Everything is not running. Start it first.";
	external_search_restricted: "无法验证外部 Everything，请检查版本和运行权限", "Cannot verify Everything. Check its version and permissions.";
	external_search_ready: "已连接到你的 Everything", "Connected to your copy of Everything";
	external_search_fallback: "外部 Everything 暂不可用，仅搜索桌面图标", "Everything unavailable. Searching desktop icons only.";
	search_options: "Everything 设置…", "Everything options…";
	search_options_hint: "内置版单独建立索引，首次搜索整台电脑需管理员授权。可在「Everything 设置…」中管理索引位置和排除规则。", "The built-in copy has its own index. Whole-PC search needs administrator approval once. Manage folders and exclusions in Everything options.";
	search_component_missing: "内置组件缺失或校验失败，请重新安装格律", "Built-in component missing or invalid. Reinstall Partita.";
	search_restricted: "无法确认格律的搜索实例", "Could not verify Partita’s search instance";
	search_everything_unavailable: "索引正在加载或暂不可用", "Index is loading or unavailable";
	search_ready_to_start: "将在首次搜索时启动", "Starts on the first search";
	search_control_failed: "操作未完成。请检查内置组件和权限后重试。", "Could not complete the operation. Check the component and permissions.";
	search_service_upgrade: "改为搜索整台电脑…", "Search the whole PC…";
	search_service_remove: "移除索引服务…", "Remove indexing service…";
	search_service_status: "搜索整台电脑", "Whole PC";
	search_folder_status: "只搜索之前选的文件夹", "Previously chosen folders only";
	search_service_restricted: "无法管理专属索引服务", "Dedicated service unavailable";
	search_service_blocked: "格律的索引服务现在不能安装或使用，可能是已有同名服务，但不属于当前安装的格律。请重新安装格律后再试。", "Partita’s indexing service cannot be installed or used right now. A service with the same name may belong to another copy of Partita. Reinstall Partita and try again.";
	search_service_consent: "速览将搜索这台电脑所有固定磁盘（NTFS）上的文件。\n\n需要管理员授权一次，安装格律专属的 Everything 索引服务。本机其他用户也可能通过这个服务看到文件名。以后可以随时在这里移除。", "Peek will search files on all fixed NTFS drives of this PC.\n\nThis needs administrator approval once, to install Partita’s own Everything indexing service. Other users of this PC may also be able to see file names through it. You can remove it here at any time.";
	search_service_remove_consent: "将请求管理员授权，移除格律专属的索引服务，并关闭本机文件搜索。在「Everything 设置…」里改过的内容会保留。继续吗？", "Remove Partita’s indexing service with administrator approval and turn off local file search? Changes made in Everything options will be kept.";
	search_install_service: "授权并开启", "Approve and turn on";
	search_remove_service: "授权移除", "Remove service";
	search_privacy_paused: "隐私模式已开启，暂停文件搜索", "File search paused in privacy mode";
	search_scope_paused: "无法确认加锁分区的保护范围，暂停文件搜索", "File search paused because protected paths could not be verified";
	search_desktop_fallback: "当前仅搜索桌面图标", "Currently searching desktop icons only";
	clear_file_usage: "清除文件使用记录", "Clear file usage";
	file_usage_hint: "只清除速览文件组的排序记录，保留桌面「常用」。", "Keeps frequent desktop icons and clears only file ranking data.";
	cleared_file_usage: "已清除文件使用记录", "File usage cleared";
	clear_file_usage_failed: "清除失败，请重试", "Could not clear file usage. Try again.";
	search_desktop_group: "桌面与分区", "Desktop and zones";
	search_files_group: "文件", "Files";
	searching_files: "正在搜索文件…", "Searching files…";
	refine_file_search: "仅显示部分结果，继续输入可缩小范围", "Showing some results. Keep typing to narrow the search.";
	search_collapse: "收起", "Show less";
	search_locate: "在文件资源管理器中定位 (Ctrl+Enter)", "Show in File Explorer (Ctrl+Enter)";
	search_file_failed: "文件已移动、受保护或无法访问，请重新搜索。", "The file has moved, is protected or cannot be accessed. Search again.";
	file_search_placeholder: "搜索桌面图标和文件", "Search desktop icons and files";
	search_no_matches: "没有找到匹配的结果", "No matches found";
}

pub fn search_expand(count: usize) -> String {
	pick!("再显示 {count} 项", "Show {count} more")
}

texts! {
	// 启动
	instance_not_responding: "格律正在运行，但没有响应。请稍后再试。", "Partita is running but isn't responding. Try again later.";
	auto_start_title: "格律开机启动", "Partita startup";
	desktop_window_missing: "资源管理器的桌面窗口还没出现", "The File Explorer desktop window hasn't appeared yet";
	sponsor_edition_title: "格律赞助版", "Partita Sponsor Edition";
	free_edition_installed: "电脑上还装着免费版格律。两个版本不能同时使用（桌面右键菜单、开机启动会冲突），请先卸载免费版。\n\n分区和设置两个版本共用：卸载最后问是否删除分区设置时选「保留」，换成赞助版后原样保留。\n\n卸载完成后，从开始菜单重新打开格律。", "The free edition of Partita is still installed on this PC. The two editions can't be used at the same time (their desktop context menus and startup entries conflict), so uninstall the free edition first.\n\nBoth editions share the same zones and settings. When the uninstaller asks at the end whether to delete them, choose \"Keep\", and the Sponsor Edition will pick them up as they are.\n\nAfter uninstalling, open Partita again from the Start menu.";
	uninstall_free_edition: "卸载免费版", "Uninstall free edition";
}

texts! {
	// 赞助
	support_author: "支持作者", "Support the author";
	support_author_tip: "赞助版和免费版是同一个程序，功能完全一样。喜欢格律的话，可以在爱发电购买赞助版支持作者，付款后用私信里的激活码在「关于」页解锁一张专属的感谢卡，上面有你的赞助编号。", "The supporter edition is the same app as the free edition, with exactly the same features. If you like Partita, you can support the author by buying it on Afdian, then use the activation code from your Afdian message on the About page to unlock a special thank-you card with your own supporter number.";
	support_author_menu: "支持作者（赞助版）…", "Support the author (supporter edition)…";
	activate_sponsor_title: "激活赞助版", "Activate supporter edition";
	activate_sponsor_hint: "在爱发电私信里复制激活码，粘贴到这里。激活不需要联网，不限电脑台数。", "Copy the activation code from your Afdian message and paste it here. Activation works offline and on as many PCs as you like.";
	activate_sponsor_placeholder: "粘贴激活码", "Paste activation code";
	activate_sponsor_button: "激活", "Activate";
	buy_sponsor_link: "购买赞助版", "Get the supporter edition";
	sponsor_activated: "激活成功，感谢你的赞助！", "Activated. Thank you for your support!";
	sponsor_code_incomplete: "激活码不完整，请从爱发电私信里完整复制。", "This activation code is incomplete. Copy the whole code from your Afdian message.";
	sponsor_code_too_long: "粘贴的内容里有多余的字符，请只复制一个激活码。", "There are extra characters. Copy just one activation code.";
	sponsor_code_invalid_characters: "激活码里有无法识别的字符，请从爱发电私信里重新复制。", "This activation code contains characters that aren't allowed. Copy it again from your Afdian message.";
	sponsor_code_invalid: "激活码无效。请确认复制的是格律赞助版的激活码；如果是新发的码，请先把格律更新到最新版本。", "This activation code isn't valid. Make sure it's a Partita supporter edition code. If you just got it, update Partita to the latest version first.";
	sponsor_code_revoked: "这个激活码已停用。如果它是你购买时收到的，请私信作者换一个新码。", "This activation code has been disabled. If you got it when you paid, message the author for a new one.";
	sponsor_number_label: "赞助编号", "SUPPORTER NO.";
}

pub fn sponsor_page_open_failed(url: &str) -> String {
	pick!("没能打开浏览器，可以手动打开下面的链接：\n\n{url}", "Couldn't open the browser. You can open this link yourself:\n\n{url}")
}

pub fn sponsor_save_failed(reason: &str) -> String {
	pick!("激活码有效，但没能保存：{reason}", "The activation code is valid, but it couldn't be saved: {reason}")
}

/// 「使用说明」页的各组说明。
pub fn help_sections() -> Vec<(&'static str, Vec<&'static str>)> {
	vec![
		(
			choose("收纳图标", "Storing icons"),
			vec![
				choose("把桌面上的图标拖进分区即可收纳，从分区拖回桌面即可还原；文件始终留在桌面文件夹里，退出后桌面保持原样", "Drag desktop icons into a zone to store them, and drag them back to the desktop to restore them. Files always stay in your Desktop folder, and the desktop is unchanged when you exit."),
				choose("拖入时按住 Ctrl 为复制，按住 Alt 为创建快捷方式", "Hold Ctrl while dragging in to copy, or Alt to create a shortcut"),
				choose("在分区内拖动图标可以自由调整顺序", "Drag icons within a zone to rearrange them"),
			],
		),
		(
			choose("新建分区", "Creating zones"),
			vec![
				choose("用左键在桌面空白处拖出选框，松开后在选框旁点「创建分区」或「创建映射分区」", "Drag with the left button on empty desktop space, then click \"Create zone\" or \"Create folder zone\" next to the box"),
				choose("框住图标时只是选中它们；按住 Alt 框选，新建的分区会把框住的图标一起收进去", "A box around icons just selects them; hold Alt while drawing to create a zone that holds them"),
			],
		),
		(
			choose("调整分区", "Arranging zones"),
			vec![
				choose("拖动标题栏移动分区、拖动边缘调整大小（会按整行整列吸附），双击标题栏卷起/展开", "Drag the title bar to move a zone and drag its edges to resize it (snapping to whole rows and columns). Double-click the title bar to roll it up or expand it."),
				choose("把一个分区拖到另一个分区的标题栏上松手，就合并成标签页；按住 Shift 拖动标签可以调整顺序，拖出标题栏就拆成独立分区", "Drop a zone onto another zone's title bar to combine them as tabs. Hold Shift and drag a tab to reorder it; drag it off the title bar to make it a separate zone."),
				choose("右键分区空白处或点击标题栏的「⋯」打开分区菜单，可修改颜色、排序、视图等；映射分区的菜单里可以复制文件夹路径", "Right-click empty space in a zone or click \"⋯\" on the title bar to open the zone menu, where you can change the color, sorting, view and more. A folder zone's menu can copy the folder path."),
			],
		),
		(
			choose("文件操作", "Working with files"),
			vec![
				choose("右键文件弹出系统右键菜单", "Right-click a file for the Windows context menu"),
				choose("想突出重要的文件，右键选「高亮」给它铺上一种颜色，分区和桌面上的图标都可以", "To make an important file stand out, right-click it and choose \"Highlight\" to give it a color. Works for icons in zones and on the desktop."),
				choose("F2 重命名，Delete 删除到回收站", "F2 renames, Delete moves to the Recycle Bin"),
				choose("想单击就打开图标，分区里的在「分区」页、桌面上的在「桌面」页分别打开「单击打开」", "To open icons with a single click, turn on single-click opening on the Zones page for icons in zones and on the Desktop page for desktop icons"),
			],
		),
		(
			choose("桌面与搜索", "Desktop and search"),
			vec![
				choose("双击桌面空白处可以一键隐藏/显示图标和分区；隐藏哪些可以在「桌面」页、托盘菜单或桌面右键菜单里选", "Double-click empty desktop space to hide or show icons and zones. Choose what to hide on the Desktop page, in the tray menu or in the desktop context menu."),
				choose("按速览快捷键（默认 Ctrl+Alt+Space，可在「常规」里修改），分区和桌面图标浮到当前窗口上面，同时弹出搜索框（也可以在「常规」里关掉）：输入名称、全拼或首字母找到图标，回车打开；按 Esc 或点空白处退出", "Press the Peek shortcut (Ctrl+Alt+Space by default; change it on the General page) to bring zones and desktop icons above the current window with a search box (you can turn it off on the General page). Type a name to find an icon and press Enter to open it; press Esc or click an empty area to exit."),
				choose("桌面空白处的右键菜单里有格律子菜单", "Right-clicking empty desktop space shows a Partita submenu"),
			],
		),
	]
}

/// 设置窗口的一页，次序就是导航里的次序。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Page {
	#[default]
	General,
	Desktop,
	Zones,
	Appearance,
	Privacy,
	Overlays,
	Rules,
	Backup,
	Reset,
	Help,
	Credits,
	About,
}

impl Page {
	pub const ALL: [Self; 12] = [
		Self::General,
		Self::Desktop,
		Self::Zones,
		Self::Appearance,
		Self::Privacy,
		Self::Overlays,
		Self::Rules,
		Self::Backup,
		Self::Reset,
		Self::Help,
		Self::Credits,
		Self::About,
	];

	pub fn name(self) -> &'static str {
		match self {
			Self::General => choose("常规", "General"),
			Self::Desktop => choose("桌面", "Desktop"),
			Self::Zones => choose("分区", "Zones"),
			Self::Appearance => choose("外观", "Appearance"),
			Self::Privacy => choose("隐私模式", "Privacy mode"),
			Self::Overlays => choose("角标", "Overlays"),
			Self::Rules => choose("整理规则", "Rules"),
			Self::Backup => choose("备份", "Backup"),
			Self::Reset => choose("恢复默认", "Reset"),
			Self::Help => choose("使用说明", "Help"),
			Self::Credits => choose("致谢", "Credits"),
			Self::About => choose("关于", "About"),
		}
	}
}

pub fn reset_page_confirm(page: Page) -> String {
	let name = page.name();
	pick!("把「{name}」页的设置恢复成默认值吗？", "Reset the settings on the \"{name}\" page to their defaults?")
}

/// 两种语言写各自的原名，看不懂当前界面的人也找得到自己的语言。
pub fn language_name(language: LanguagePreference) -> &'static str {
	match language {
		LanguagePreference::FollowSystem => choose("跟随系统", "Follow system"),
		LanguagePreference::Chinese => "简体中文",
		LanguagePreference::English => "English",
	}
}

/// 改了界面语言后问要不要重启：标题、正文和两个按钮。用切换后的语言写，选错了语言的人也看得懂。
pub fn language_restart(target: Language) -> (String, String, [&'static str; 2]) {
	match target {
		Language::Chinese => (
			"重启格律".to_owned(),
			"界面语言要重启格律才能切换。只是关掉再打开格律，几秒钟就好，不会重启电脑。现在重启吗？".to_owned(),
			["现在重启", "稍后"],
		),
		Language::English => (
			"Restart Partita".to_owned(),
			"Partita needs to restart to switch the display language. It only closes and reopens Partita, which takes a few seconds; your PC won't restart. Restart now?".to_owned(),
			["Restart now", "Later"],
		),
	}
}

pub fn restart_app_message(reasons: &[&str]) -> String {
	let list = reasons.iter().map(|r| format!("· {r}")).collect::<Vec<_>>().join("\n");
	pick!(
		"这次改的设置已经生效，但下面这些要重启格律软件才能完全清掉：\n\n{list}\n\n只是关掉再打开格律，几秒钟就好，不会重启电脑。现在重启格律吗？",
		"Your changes have taken effect, but these are fully cleared only after Partita restarts:\n\n{list}\n\nThis only closes and reopens Partita, which takes a few seconds; your PC won't restart. Restart Partita now?"
	)
}

/// 本程序换不换显卡绘制要重启才定，和 WPF 版不同。
pub fn restart_reason_rendering() -> &'static str {
	choose("硬件加速：要重启格律才会切换", "Hardware acceleration: switches after Partita restarts")
}

pub fn milliseconds(value: i32) -> String {
	pick!("{value} 毫秒", "{value} ms")
}

pub fn relock_delay(seconds: f64) -> String {
	let minutes = seconds / 60.0;
	if seconds == 0.0 {
		return relock_immediately().to_owned();
	}
	if seconds >= 60.0 && minutes.fract() == 0.0 {
		return if minutes == 1.0 { choose("1 分钟", "1 minute").to_owned() } else { pick!("{minutes} 分钟", "{minutes} minutes") };
	}
	let shown = (seconds * 10.0).round() / 10.0;
	if shown == 1.0 { choose("1 秒", "1 second").to_owned() } else { pick!("{shown} 秒", "{shown} seconds") }
}

/// 分区密码的按钮：有没有设过密码，是不是用 Windows Hello 解锁。
pub fn fence_lock_password_button(set: bool, hello: bool) -> &'static str {
	match (set, hello) {
		(true, true) => choose("修改备用密码", "Change backup password"),
		(true, false) => choose("修改密码", "Change password"),
		(false, true) => choose("设置备用密码", "Set backup password"),
		(false, false) => choose("设置密码", "Set password"),
	}
}

pub fn fence_lock_status(hello: bool, set: bool, locked: usize) -> String {
	let state = match (locked, language()) {
		(0, Language::Chinese) => "还没有分区上锁".to_owned(),
		(n, Language::Chinese) => format!("{n} 个分区上了密码锁"),
		(0, Language::English) => "no zones are locked yet".to_owned(),
		(1, Language::English) => "1 zone is locked".to_owned(),
		(n, Language::English) => format!("{n} zones are locked"),
	};
	match (hello, set) {
		(true, true) => pick!("用 Windows Hello 解锁，设了备用密码，{state}", "Unlocks with Windows Hello, backup password set, {state}"),
		(true, false) => pick!("用 Windows Hello 解锁，没设备用密码，{state}", "Unlocks with Windows Hello, no backup password, {state}"),
		(false, true) => pick!("已设密码，{state}", "Password set, {state}"),
		(false, false) => choose("还没设密码", "No password set yet").to_owned(),
	}
}

pub fn effect_hint(effect: BackgroundEffect) -> &'static str {
	match effect {
		BackgroundEffect::Translucent => choose("只有背景颜色，后面的壁纸原样透出来", "Only the background color; the wallpaper behind shows through as is"),
		BackgroundEffect::Blur => choose(
			"分区后面的壁纸模糊后透出来，不透明度越低越通透；用动态壁纸或视频壁纸时自动改为半透明",
			"The wallpaper behind the zone shows through blurred; lower opacity makes it clearer. Switches to translucent automatically with animated or video wallpapers.",
		),
		BackgroundEffect::LiquidGlass => choose(
			"默认自动取景，分区和内置预览可折射下方应用。画面仅在本机处理，不保存、不上传。可随时停止。",
			"Zones and previews can refract other apps. Display capture is on by default. Frames stay on this PC and are never saved or uploaded. Stop at any time.",
		),
		BackgroundEffect::Acrylic => choose(
			"系统实时模糊背景，支持动态壁纸。圆角有三档。系统关闭透明效果或开启节电时可能不显示模糊。",
			"Windows blurs the background in real time, including live wallpapers. Three corner sizes are available. Energy saver or disabled transparency may remove the blur.",
		),
	}
}

pub fn overlay_mode_name(mode: OverlayMode) -> &'static str {
	match mode {
		OverlayMode::FollowSystem => choose("跟随系统", "Follow system"),
		OverlayMode::Custom => choose("自定义顺序", "Custom order"),
	}
}

pub fn startup_visibility_name(visibility: StartupVisibility) -> &'static str {
	match visibility {
		StartupVisibility::Show => choose("全部显示", "Show all"),
		StartupVisibility::Hide => choose("隐藏", "Hide"),
		StartupVisibility::Restore => choose("和上次退出时一样", "Same as last time"),
	}
}

pub fn privacy_reveal_name(reveal: PrivacyReveal) -> &'static str {
	match reveal {
		PrivacyReveal::Hover => choose("鼠标指着时露出", "On hover"),
		PrivacyReveal::DesktopActive => choose("桌面在前台时露出", "When the desktop is active"),
		PrivacyReveal::Never => choose("一直不露出", "Never"),
	}
}

pub fn tab_alignment_name(alignment: TabAlignment) -> &'static str {
	match alignment {
		TabAlignment::Left => choose("靠左", "Left"),
		TabAlignment::Right => choose("靠右", "Right"),
	}
}

pub fn backup_reason(reason: BackupReason) -> &'static str {
	match reason {
		BackupReason::Manual => choose("手动备份", "Manual backup"),
		BackupReason::Organize => choose("一键整理前自动备份", "Automatic backup before tidying up"),
		BackupReason::DeleteFence => choose("删除分区前自动备份", "Automatic backup before deleting a zone"),
		BackupReason::Restore => choose("恢复配置前自动备份", "Automatic backup before restoring settings"),
		BackupReason::ApplyAppearance => choose("外观应用到所有分区前自动备份", "Automatic backup before applying an appearance to all zones"),
		BackupReason::ResetAll => choose("恢复全部默认设置前自动备份", "Automatic backup before resetting all settings"),
	}
}

pub fn backup_failed(error: &str, folder: &str) -> String {
	pick!("备份当前配置失败：{error}\n\n请检查数据目录 {folder} 是否可写。", "Couldn't back up your settings: {error}\n\nCheck that the data folder {folder} can be written to.")
}

/// 导出的文件叫什么，`date` 是 2026-12-28 这样的日期。
pub fn export_file_name(date: &str) -> String {
	pick!("格律配置 {date}.json", "Partita settings {date}.json")
}

pub fn thanks_link(count: usize) -> String {
	if count == 1 { choose("感谢 1 位用户的帮助 →", "Thanks to 1 user for their help →").to_owned() } else { pick!("感谢 {count} 位用户的帮助 →", "Thanks to {count} users for their help →") }
}

/// 角标处理程序的加载情况。
pub fn overlay_state(state: OverlayState) -> &'static str {
	match state {
		OverlayState::Loaded => choose("系统已加载，资源管理器里也显示", "Loaded by Windows and shown in File Explorer too"),
		OverlayState::Full => choose("系统角标位置已满，资源管理器里不显示", "Windows overlay slots are full, so it isn't shown in File Explorer"),
		OverlayState::Nothing => choose(
			"处理程序自己没有提供角标（可能在它的设置里关掉了），不能勾选",
			"The handler provides no overlay (it may be turned off in its own settings), so it can't be checked",
		),
		OverlayState::Failed => choose("无法加载，不能勾选", "Can't be loaded, so it can't be checked"),
	}
}

pub fn restart_app_later() -> &'static str {
	choose("稍后", "Later")
}

pub fn product_full_name() -> &'static str {
	choose("格律 · 桌面分区", "Partita")
}

pub fn category_table_unreadable(file: &str, error: &str) -> String {
	pick!("快捷方式分类表读不出来：\n\n{error}\n\n请先改好 {file}。", "The shortcut category list can't be read:\n\n{error}\n\nFix {file} first.")
}

/// 壁纸不会动，玻璃直接折射读到的壁纸。
pub fn glass_still() -> &'static str {
	choose("壁纸是静止的，不需要取景", "The wallpaper is still, so no capture is needed")
}

pub fn smart_dialog_title(new: bool) -> &'static str {
	if new { choose("新建智能分区", "New smart zone") } else { choose("修改智能分区", "Edit smart zone") }
}

pub fn smart_dialog_ok(new: bool) -> &'static str {
	if new { choose("创建", "Create") } else { super::ok() }
}

pub fn smart_not_folders(list: &str) -> String {
	pick!("只能用文件夹新建智能分区，下面这些不是文件夹：\n\n{list}", "Smart zones can only be made from folders. These aren't folders:\n\n{list}")
}

pub fn menu_adjust_opacity(percent: f64) -> String {
	pick!("调整…（当前 {percent:.0}%）", "Adjust… (now {percent:.0}%)")
}

pub fn glass_toggle() -> [&'static str; 2] {
	[choose("否", "No"), choose("是", "Yes")]
}

/// 预览里的几张样图。
pub fn glass_scenes() -> [&'static str; 4] {
	[choose("海面与日落", "Sunset"), choose("网格与直线", "Grid"), choose("明暗对比", "Contrast"), choose("流动壁纸演示", "Moving wallpaper demo")]
}

/// 内置材质的名称，次序和 `glass::PRESETS` 一样。
pub fn glass_presets() -> [&'static str; 11] {
	[
		choose("液态玻璃", "Liquid glass"),
		choose("极致通透", "Clear"),
		choose("柔和磨砂", "Frosted"),
		choose("厚重水晶", "Crystal"),
		choose("柔软凝胶", "Gel"),
		choose("霓虹虹彩", "Iridescent"),
		choose("深邃黑晶", "Obsidian"),
		choose("光学玻璃", "Optical glass"),
		choose("自定义", "Custom"),
		choose("染色玻璃", "Tinted"),
		choose("冰晶玻璃", "Ice"),
	]
}

/// 画质的几档，最后一项是自定义。
pub fn glass_quality_options() -> [&'static str; 5] {
	[
		choose("标准", "Standard"),
		choose("高", "High"),
		choose("极高", "Very high"),
		choose("极致", "Ultra"),
		choose("自定义", "Custom"),
	]
}

pub fn glass_detail_options() -> [&'static str; 3] {
	[choose("关闭", "Off"), choose("基础", "Basic"), choose("完整", "Full")]
}

pub fn glass_fullscreen_options() -> [&'static str; 3] {
	[choose("保持效果", "Keep effects"), choose("限制帧率", "Limit to 15 fps"), choose("暂停", "Pause")]
}

pub fn glass_aa_options() -> [&'static str; 4] {
	[choose("关闭", "Off"), choose("标准", "Standard"), choose("高质量", "High quality"), choose("超采样", "Supersampling")]
}

pub fn glass_samples_options() -> [&'static str; 3] {
	[choose("普通", "Normal"), choose("高精度", "Fine"), choose("多重采样", "Multiple samples")]
}

/// 材质参数的名称，`key` 是保存用的名称。
pub fn glass_parameter_name(key: &str) -> &'static str {
	match key {
		"Refraction" => choose("折射强度", "Refraction"),
		"Width" => choose("折射带宽", "Lens width"),
		"Thickness" => choose("厚度", "Thickness"),
		"Curve" => choose("曲面弧度", "Curvature"),
		"Magnify" => choose("边缘放大", "Edge magnification"),
		"CenterZoom" => choose("中心放大", "Center magnification"),
		"Compress" => choose("边缘压缩", "Edge compression"),
		"Double" => choose("双重折射", "Secondary refraction"),
		"Caustics" => choose("焦散", "Caustics"),
		"Dispersion" => choose("色散", "Dispersion"),
		"Radius" => choose("圆角（-1 跟随全局）", "Radius (-1 inherits)"),
		"Continuity" => choose("连续圆角", "Corner smoothing"),
		"Softness" => choose("中央柔化", "Softness"),
		"EdgeBlur" => choose("边缘模糊", "Edge blur"),
		"Grain" => choose("磨砂颗粒", "Grain"),
		"Ice" => choose("冰晶纹理", "Ice texture"),
		"IceScale" => choose("冰晶尺度", "Ice scale"),
		"Saturation" => choose("饱和度", "Saturation"),
		"Brightness" => choose("亮度", "Brightness"),
		"Contrast" => choose("对比度", "Contrast"),
		"Tint" => choose("染色浓度", "Tint amount"),
		"TintHue" => choose("染色色相", "Tint hue"),
		"Iridescence" => choose("虹彩", "Iridescence"),
		"Shine" => choose("镜面高光", "Highlights"),
		"ShineWidth" => choose("高光宽度", "Highlight width"),
		"Angle" => choose("光源方向", "Light angle"),
		"LightHue" => choose("光源色相", "Light hue"),
		"LightColor" => choose("光源颜色浓度", "Light color"),
		"Fill" => choose("补光强度", "Fill light"),
		"FillAngle" => choose("补光方向", "Fill direction"),
		"FillHue" => choose("补光色相", "Fill hue"),
		"FillColor" => choose("补光颜色浓度", "Fill color intensity"),
		"Fresnel" => choose("菲涅耳反射", "Fresnel"),
		"Reflection" => choose("环境反射", "Reflection"),
		"Clarity" => choose("反射清晰度", "Reflection clarity"),
		"InnerLight" => choose("内侧高光", "Inner light"),
		"Ambient" => choose("环境色混合", "Ambient color"),
		"Bloom" => choose("彩色光晕", "Bloom"),
		"InnerShadow" => choose("内阴影", "Inner shadow"),
		"Shadow" => choose("外投影", "Shadow"),
		"Elevation" => choose("悬浮高度", "Elevation"),
		"ShadowSoftness" => choose("阴影柔度", "Shadow softness"),
		"Occlusion" => choose("环境光遮蔽", "Occlusion"),
		"Speed" => choose("动画速度", "Speed"),
		"Elasticity" => choose("弹性", "Elasticity"),
		"Damping" => choose("阻尼", "Damping"),
		"Inertia" => choose("惯性", "Inertia"),
		"Deform" => choose("形变幅度", "Flex"),
		"Decay" => choose("波纹衰减", "Ripple decay"),
		"Pointer" => choose("鼠标光源", "Pointer light"),
		"Proximity" => choose("靠近亮边", "Proximity"),
		"Lift" => choose("悬停浮起", "Hover lift"),
		"HoverSweep" => choose("鼠标移入时扫光", "Sweep on pointer entry"),
		"Ripple" => choose("点击涟漪", "Click ripples"),
		"Landing" => choose("落点涟漪", "Drop ripples"),
		"FlightLight" => choose("飞入图标彩光", "Fly-in icon glow"),
		"ImpactShape" => choose("落点形变", "Landing deformation"),
		"VelocityResponse" => choose("速度对光效和冲击的影响", "Speed response"),
		"Fusion" => choose("融合与拆分", "Merge and split"),
		"Tab" => choose("标签胶囊", "Tab capsule"),
		"Scroll" => choose("滚动边缘", "Scroll edges"),
		"Glow" => choose("图标光晕", "Icon glow"),
		"Accent" => choose("控件与选中高光", "Control highlights"),
		"Readability" => choose("文字衬底", "Text contrast"),
		_ => unreachable!("没有这个参数：{key}"),
	}
}

/// 预览用哪张样图。
pub fn glass_preview_scene() -> &'static str {
	choose("预览的样图", "Preview image")
}

/// 只取壁纸，不取屏幕，所以和 WPF 版的说法不一样。
pub fn glass_source_wallpaper() -> &'static str {
	choose("动态壁纸取景", "Live wallpaper capture")
}

pub fn glass_source_auto() -> &'static str {
	choose("有动态壁纸时自动取景", "Capture automatically when the wallpaper moves")
}

pub fn glass_source_about() -> &'static str {
	choose(
		"只取桌面上壁纸的画面，不包含分区和其他应用的窗口。画面只在本机的显存里处理，不保存、不上传。壁纸静止时不需要取景。",
		"Only the wallpaper itself is captured, never zones or other app windows. Frames stay in this PC's video memory and are never saved or uploaded. A still wallpaper needs no capture.",
	)
}

/// 预览读得怎么样，读全了是空的。
pub fn file_preview_message(status: PreviewStatus) -> &'static str {
	match status {
		PreviewStatus::Complete => "",
		PreviewStatus::Partial => choose("仅显示部分内容", "Partial preview"),
		PreviewStatus::Unsupported => choose("此类型仅显示文件信息", "Only file details are available for this type"),
		PreviewStatus::Unavailable => choose("文件已更改、移除或无法访问", "The item changed or is unavailable"),
		PreviewStatus::NotLocal => choose("已跳过远程、离线或链接目标", "Remote, offline and linked items are skipped"),
		PreviewStatus::TooLarge => choose("内容超出预览限制", "Content exceeds preview limits"),
		PreviewStatus::UnknownEncoding => choose("无法识别文本编码", "Unrecognized text encoding"),
		PreviewStatus::Invalid => choose("文件损坏或系统无法解码", "The file is damaged or cannot be decoded"),
		PreviewStatus::Timeout => choose("读取超时，请稍后重试", "Timed out. Try again later"),
		PreviewStatus::WorkerFailed => choose("预览进程不可用，请重新打开预览", "Preview worker unavailable. Reopen the preview"),
		PreviewStatus::Protected => choose("文件受密码保护", "Password-protected file"),
	}
}

/// 更新里连上了服务器，可是它没有给。
pub fn server_refused(status: &str) -> String {
	pick!("服务器返回 {status}", "the server answered {status}")
}

pub fn rate_limit_resets_at(clock: &str) -> String {
	pick!("，额度在 {clock} 恢复", ", resets at {clock}")
}

pub fn update_version_title(version: &str, current: &str) -> String {
	pick!("格律 {version}（当前版本 {current}）", "Partita {version} (current version {current})")
}

/// 上次检查更新的时间：今天、昨天只写时刻，更早的写日期。
pub fn update_last_checked(last: &Local, today: &Local) -> String {
	const MONTHS: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
	let Local { year, month, day, .. } = *last;
	let (clock, name) = (last.clock(), MONTHS[usize::from(month.clamp(1, 12)) - 1]);
	match today.day_number() - last.day_number() {
		0 => pick!("上次检查：今天 {clock}", "Last checked: Today, {clock}"),
		1 => pick!("上次检查：昨天 {clock}", "Last checked: Yesterday, {clock}"),
		_ if year == today.year => pick!("上次检查：{month} 月 {day} 日 {clock}", "Last checked: {name} {day}, {clock}"),
		_ => pick!("上次检查：{year} 年 {month} 月 {day} 日 {clock}", "Last checked: {name} {day}, {year}, {clock}"),
	}
}

/// 只有原型会遇到：没有安装过，安装程序不知道要换掉哪一份。
pub fn update_not_installed() -> &'static str {
	choose("这一份不是安装的版本，不能自动更新。", "This copy wasn't installed, so it can't update itself.")
}

/// 更新的进程没有说结果就结束了。
pub fn update_interrupted() -> &'static str {
	choose("更新进程意外结束", "the update process ended unexpectedly")
}
