# 架构

本文从 AGENTS.md 拆出，描述 WPF 入口 `src/MyDesktop` 的整体结构；改动对应模块前阅读。文中「实测得出的约束」见 [constraints.md](constraints.md)。

## 接管模式
- 运行时隐藏资源管理器的桌面图标列表（`SHELLDLL_DefView` 下的 `SysListView32`），全部图标由本程序绘制：归入分区的画在分区窗口（`Views/FenceWindow`），其余「散放图标」画在每个显示器一个的透明图标层（`Views/DesktopLayerWindow`：左上角在工作区左上角，只盖住图标所在的范围，本程序发起拖动时临时扩成整个工作区，原因见「实测得出的约束」）。退出时恢复系统图标；主程序被强制结束时由守护进程 `MyDesktop.exe --guard <pid>` 恢复。
- 文件始终留在桌面文件夹：桌面分区只记成员（`FenceSettings.Members`，文件为完整路径，此电脑等系统图标为 `::{CLSID}`）；映射分区直接显示任意文件夹。一键整理、自动整理（`Services/DesktopOrganizer`）也只改成员，不移动文件。整理规则（`OrganizeRule`）按列表顺序匹配，兜底规则（`IsFallback`）收纳都没匹配到的项目、固定排在最后；设置里删掉后规则列表下方出现「添加兜底规则」单独补回。规则的条件分类型（扩展名、文件夹）、名称、快捷方式目标、快捷方式类别四类，同一类里多个值是「或」，填了的几类是「且」（`OrganizeRule.Matches`）；快捷方式目标由 `Services/ShortcutTargets` 读（.lnk 用 IShellLink，.url 读网址），类别查数据目录的 `shortcut-categories.json`（`Services/ShortcutCategories`，不存在时写入内置的 `OrganizeRule.DefaultShortcutCategories`）。新装的默认规则里类别规则排在「快捷方式」之前；旧配置升级后第一次启动时补一次（`FenceManager.MigrateCategoryRules`，插在名为「快捷方式」的规则前面，同名或同类别已有规则的跳过，找不到「快捷方式」规则就不插，`AppSettings.CategoryRulesMigrated` 记下做过，之后删掉不再加回），设置里「添加分类规则」可以手动补。分区里图标右键「以后把这类文件都放到这里…」（`FenceManager.AddRuleFromItems`）在规则列表最前面建规则。
- 智能分区：映射分区的变体（`FenceSettings.IsPortal` 为 true、`Smart` 不为空，`FolderPath` 是来源文件夹），只显示来源文件夹这一层里符合 `SmartFilter` 全部条件（最近 N 天修改、扩展名、名称、大小）的项目，文件不移动；沿用映射分区的文件夹监视实时刷新，按修改时间筛选的另外每 10 分钟重新筛一次（`FenceWindow.CheckFolder`）。和映射分区一样接收拖放、放进当前文件夹，放进去的不符合筛选条件时在通知区提示放到了哪里（`FenceWindow.ReportFilteredDrops`）；双击文件夹和映射分区一样在分区里进入（设置「双击映射分区里的文件夹时用资源管理器打开」`AppSettings.OpenPortalFoldersInExplorer` 开着时两者都改用资源管理器打开，#22），子文件夹里默认显示全部内容、不筛选（空提示、标题提示都按映射分区），开了 `SmartFilter.FilterSubfolders` 时子文件夹里也按同样的条件筛选（`FenceWindow.ActiveSmart`）；和映射同一文件夹的分区不算重复（`FenceManager.IsFolderUsed`）。入口在托盘、框选菜单的「新建智能分区」和分区菜单「新建 → 智能分区」（模板 `Services/SmartTemplates`，「自定义条件…」和分区菜单「文件夹 → 修改筛选条件…」用 `Views/SmartFenceDialog`）。
- `Core/ExplorerDesktopView`：在独立的 STA 线程上跨进程读写资源管理器的桌面视图（IShellWindows → IShellBrowser → IFolderView2），产出快照（位置、间距、自动排列、图标大小）。散放图标的排列与位置以它为准，拖动后用 `SelectAndPositionItems` 写回；资源管理器无响应时不会拖住界面。视图里列着、磁盘上已不存在的项目（改名、删除后视图没跟上，图标层会画成只有名称、点不动的「幽灵」）超过 5 秒还在时，记 Warn 日志，重新取视图并调 `IShellView.Refresh` 让资源管理器重新枚举（`RepairStaleItems`，最多每 30 秒一次，同一项目自动修两次仍在就不再自动修）；图标层、分区按 F5 时不等宽限期立即修。视图正常时 F5 不让资源管理器刷新，免得开着自动排列时图标被重排。
- `Services/DesktopTakeover` 统筹接管：图标层、隐藏与恢复、看门狗（资源管理器重启后重新接管）、守护进程、缩放变化处理，以及改名接手（系统「新建」后在隐藏列表里开始的改名，通过 WinEvent 发现后取消，改在图标层上进行）。`Services/DesktopItems` 管快照刷新和桌面文件夹监视。
- `Core/DesktopMouseWatcher`：低级鼠标、键盘钩子。负责双击桌面空白处隐藏、空白处框选（资源管理器的图标列表被隐藏后收不到鼠标，系统的框选用不上，左右键框选都由本程序做；左键框选松开后弹出新建分区的菜单，框住了图标时要按着 Alt 才弹）。鼠标事件一律不扣，右键单击、长按原样交给系统，桌面右键菜单和其他软件的右键手势照常工作；右键框选框住了图标时，由跟在鼠标下的透明小窗口（`Views/ClickCatcherWindow`）接住松开，改为弹出这些图标的右键菜单；桌面在前台时拦下 Delete、F2、Ctrl+A 等按键和首字母定位，转给图标层，防止作用到隐藏列表里看不见的文件（按着 Win 键时一律放行）。
- `Core/DesktopHost`：窗口层级。图标层紧贴桌面窗口之上，系统亚克力窗口在图标层之上，分区再压在它们之上，靠在 `WM_WINDOWPOSCHANGING` 中改写层级维持。所有调整层级都在窗口自己的 `WM_WINDOWPOSCHANGING` 里写入插入位置（`SetZOrder`、`PlaceAfter`、`KeepAboveDesktop`、`KeepBackdropAboveFloor`），不直接传给 `SetWindowPos`，原因见「实测得出的约束」；飞行图标、截图顶替窗口用 `DesktopHost.LayeredWindowClass` 创建，窗口过程才会应用插入位置。
- `Services/FenceManager`：分区窗口的生命周期、托盘菜单、命令分发、按缩放比例记忆分区布局（`LayoutDpi`、`BoundsByDpi`），按显示器组合记忆分区布局（`DisplayKey`、`LayoutByDisplay`，接上或拔掉显示器时 `SwitchDisplayLayout` 存旧组合、恢复新组合的布局；第一次到某个组合时 `RemapToDisplays` 按原显示器上的相对位置和比例换算：原显示器还在的不动，同样大小只换了坐标的平移，原显示器没了的换算到新组合里没对应上的显示器或主显示器的工作区，换算后压住别的分区的由 `ResolveRemappedOverlaps` 滑到空位）。启动和显示器变化时 `EnsureAllOnScreen` 把整个跑出屏幕的分区拉回来；托盘菜单「重置分区位置」（`ResetFencePositions`）按更严的标准：分区（卷起的只算收起的那一条）四个角有一个不在任何显示器的工作区里（跑出屏幕、压在任务栏下面），就收进最近的显示器工作区（`PullIntoWorkArea`），压住别的分区时再滑到最近的空位。命令定义在 `Core/AppCommand`：再次启动程序时用 `--command <名称>` 广播给正在运行的实例，`exit` 供安装程序在升级、卸载前让实例正常退出。
- `Views/ItemOps` 汇集分区和图标层共用的项目操作（打开、删除、剪贴板、改名、拖放）；单击已选中图标的名称、过了双击时间开始改名见 `Views/ClickToRename`。GDI 画法下鼠标命中 `TextShadow`，通过它的正文判断名称，打码时不触发。桌面分区里打开单个真实文件夹时，若同组恰有一个普通映射标签以它为根目录，`FenceWindow.TryOpenPortalTab` 让目标标签返回映射根目录并清空筛选，再切换标签，密码锁照常生效。单击打开图标分区和桌面分开设置（`AppSettings.FenceSingleClickOpen`、`DesktopSingleClickOpen`），1.7.2 及以前共用的 `SingleClickOpen` 只读不写，读到时两个都取它的值。
	- [属性和打开命令](requirements/20261226-native-shell/README.md)共用 `ItemOps.TryMenuCommand`。分区和散放图标按 Alt+Enter 查看属性，菜单键和 Shift+F10 打开所选项的菜单。键盘和鼠标使用同一组 `SelectionForShell`。
	- `Native/ShellContextMenu` 只允许拦截主菜单直接命令。单选属性由 `Core/ExplorerShell` 从桌面视图取得自动化对象，按父目录和完整文件名核对原项再调用 `InvokeVerb`。快捷方式保留 .lnk 本身。右键打开和受支持的管理员运行用明确动词，双击仍用默认动词。
	- 多选属性仅在本地同一目录下尝试转交。限制枚举开销，逐项核对同一份 Shell 快照的完整路径，确认与选择完全相符才调用一次 `InvokeVerbEx`。此电脑、回收站和映射分区空白处的属性取当前对象的 `Self`。不修改资源管理器窗口的选择。
	- 批量打开、未识别的特殊对象、带修饰键的菜单命令和动态子菜单保留原上下文。转交前失败可以回退，原菜单解析不全时取消操作，避免只操作部分文件。取消或发出后失败不再重试。打开时分区让位，属性和提权不按目标应用提窗。
	- `IContextMenu2/3` 的子菜单和自绘消息只由当前宿主窗口转发，内层菜单结束后恢复外层。映射目录的背景菜单保留 `FolderViewSite` 和当前工作目录。命令名缺失或不完整时仍用原命令编号，不按显示文字猜测。
- `Core/TrayIcon`：托盘图标，附带接收托盘回调和系统广播的隐藏窗口。`NIM_ADD` 失败（登录后任务栏还没就绪）时每 3 秒重试、最多 20 次，失败、重试成功、最终放弃都写日志；资源管理器重建任务栏（`TaskbarCreated`）时重新添加。
- `Core/NoticeQueue`：通知区的通知都经过它，不要直接调 `TrayIcon.ShowBalloon`。启动动画播放时通知弹不出横幅（见[约束](constraints.md)），所以先排着，动画结束后隔 0.25 秒看一次 `SHQueryUserNotificationState`，连着两次不忙就发。最多等 5 秒，还忙就是用户在全屏用别的程序，照常发，由系统收进通知中心。不播动画的启动后马上发。开机时桌面还没就绪、托盘图标还没建，通知也先排着。退出时在去掉托盘图标之前发完。检查：`pwsh -NoProfile -File tests/StartupNotices/Test-StartupNotices.ps1`，任务栏是替身，不会弹到桌面上。
- 启动日志：`App.OnStartup` 的第一行记下版本、数据目录、管理员权限、.NET 运行时版本（`Environment.Version`）和带内部版本号的 Windows 版本（UBR 从注册表 `CurrentVersion` 读），排查时不用再让用户自己查。
	- `GlassStartupTrace` 在启动的第一分钟内只记录首次成功建立的分区取景会话和第一张通过来源、遮挡核验的可用画面。若首帧前发生会话重建，日志标出对应会话序号。文件预览的取景不参与。
	- `DesktopOrganizer` 记录首个图标起飞时的取景状态、图标与动画窗口数量、实际渲染路径和落地清理。飞行期间只有带新取景画面的分区成功提交到交换链，才记为并行。重绘旧图、仅选源或者授权不计入，不逐帧写日志。
	- 原有内存日志在启动完成约一分钟后采样。`DriverMemoryBytes` 统计写合并的进程私有内存，不能用它代替专用显存。
- 图标与角标（`Native/ShellIconLoader`）：两个后台 STA 线程用 IShellItemImageFactory 取图标（扩展名在设置「显示缩略图的扩展名」里的优先取缩略图，默认是图片和视频；其他文件只取类型图标；列表变了清缓存全部重载），再叠资源管理器的角标（`IShellIconOverlay.GetOverlayIndex`）和管理员盾牌，结果按「尺寸 + 修改时间 + 图标位置 + 路径」缓存。
	- 角标顺序（`Native/IconOverlayHandlers`，设置里的「角标」页，#18）：系统的角标管理器按 `ShellIconOverlayIdentifiers` 的注册表枚举顺序（按键名排序）加载处理程序，但角标位置有限，`GetOverlayInfo` 出错或返回 S_FALSE 的不占位置，所以排第几推不出是否加载；同一个图标按各处理程序报告的优先级（`GetPriority`，全局固定）逐个问 `IsMemberOf`，只显示第一个认领的。`AppSettings.OverlayMode` 默认「跟随系统」，只用系统给出的结果，不创建任何处理程序。「自定义顺序」时「系统角标」和处理程序排成一个列表（`AppSettings.CustomOverlayHandlers`，可拖动排序），本程序在每个加载线程上各建一套勾选的处理程序（`[ThreadStatic]`），按列表顺序取第一个认领的，角标图像用 `SHDefExtractIcon` 按 256 提取。「系统角标」是 Windows 内置的角标（`ShellIconLoader.SystemEntryOverlay`）：设置页里它是三态勾选框，下面固定列出快捷方式箭头（就是 `ShowShortcutArrows`，自定义顺序时那张单独的开关卡片隐藏）、共享（`ShowShareOverlay`）、其他系统角标（`ShowOtherSystemOverlays`）三项，跟着父项整组拖动。共享、快捷方式箭头按项目的 `SFGAO_SHARE`、`SFGAO_LINK` 自己判断；其余内置角标没法事先列全，用系统给出的角标，但系统给的序号分不出来自哪个处理程序，要问系统加载的处理程序有没有认领这个文件，有就跳过（由那个处理程序自己那一项决定），没有就照样显示，并记日志、在设置页这一项下面列出遇到过的（`IconOverlayHandlers.OtherOverlays`）。局限：同一个文件既有认不出来的内置角标、又被处理程序认领，而系统给了后者时，内置角标会漏掉，和资源管理器显示的一样。第一次切到自定义顺序时处理程序按系统的优先级排，「系统角标」在最后：Git 仓库里的快捷方式默认显示 Git 状态而不是箭头，也只有处理程序都不认领的图标才去问系统。设置窗口的「角标」页是单独的控件（`Views/OverlaySettingsPage`），在后台 STA 线程逐个创建处理程序，用 `SHGetIconOverlayIndex` 查它的角标图像有没有分到位置，标出「系统已加载 / 位置已满 / 自己不提供角标 / 无法加载」（`GetStatusAsync`，每个进程只查一次）。取消勾选只是不再问，已载入的扩展要重启程序才卸载；关闭设置窗口时，这次的改动留下了要重启才清掉的东西（这种扩展、关掉硬件加速后显卡驱动占着的内存，`FenceManager.RestartReasons`）就提示现在重启。TortoiseOverlays 的忽略、未版本控制、锁定、只读四种角标有自己的开关（`HKCU\Software\TortoiseOverlays` 的 `Show*Overlay`），关着时 `GetOverlayInfo` 返回 S_FALSE，怎样都不会显示。
	- 角标及时更新（`Core/ShellChangeWatcher`）：缓存键带修改时间，git 提交、网盘同步完成这类只改状态不改文件的变化不会让缓存失效。角标软件状态变了会调 `SHChangeNotify`，本程序和资源管理器一样用 `SHChangeNotifyRegister` 在隐藏的消息窗口上接收：`SHCNE_UPDATEITEM` 作废该路径、`SHCNE_UPDATEDIR` 作废该目录本身和其下项目的缓存，`SHCNE_UPDATEIMAGE`、`SHCNE_ASSOCCHANGED` 整体清空；首条通知后 500 毫秒合并成一批，由 `FenceManager.OnShellChanged` 让分区和图标层重新请求符合的图标（加载完成前保留旧图标，不重新排版）。除了整个桌面那一份，桌面、公用桌面和各映射分区正显示的文件夹（没显示的标签也算）要逐个登记，原因见 [constraints.md](constraints.md)；分区增删、换文件夹、进出子文件夹时由 `FenceManager.FollowShellChanges` 跟着增减。登记存在资源管理器进程里，看门狗发现换了进程就全部重新登记，并把图标全部重新加载。测试：`pwsh -NoProfile -File tests/ShellChanges/Test-ShellChanges.ps1`。加载期间缓存被作废的结果不进缓存、重新加载，免得旧状态晚到把新图标盖回去。
- `Services/WallpaperBlur`：分区的毛玻璃背景。在后台线程经 IDesktopWallpaper 读各显示器的壁纸和契合度，按 1/8 尺寸画好并模糊，拼成覆盖整个虚拟屏幕的一张图；分区在背景颜色下面铺一层这张图，按自己的屏幕位置截取。拖动、调整大小时毛玻璃先淡出、松手再淡入：边拖边更新的话，背景要等重绘才跟上，看上去慢半拍。动态壁纸（Progman 或资源管理器的 WorkerW 下出现别的程序的可见窗口）、读不出图片的壁纸（如视频）时不画，分区退回半透明。
- 背景效果有半透明、毛玻璃、系统亚克力、液态玻璃。通过 `AppSettings.DefaultEffect` 和 `FenceSettings.Effect` 读写有效值，兼容旧版的 `DefaultBlur`、`Blur` 及玻璃标志。
	- 系统亚克力画在分区下面的独立原生窗口，由 DWM 实时模糊。卷起展开时逐帧跟着改大小，淡入淡出时跟着调整透明度，显示桌面时的临时置顶也一起置顶。
	- 液态玻璃的遮挡判断见[液态玻璃方案](requirements/20261214-liquid-glass/README.md)。实时来源现已统一为[显示器取景](requirements/20261214-builtin-file-preview/README.md)。分区与文件预览共用来源、授权和着色器，各自持有取景会话。
	- 液态玻璃分区重叠时，`GlassStackPlan` 从下到上安排绘制，上层直接读取下层交换链里最近呈现的画面，与下层图标和文字一起合成进取样范围（`Native/GlassStack.cs`）。没有重叠时不合成。见[重叠方案](requirements/20261223-glass-stack/README.md)。
- 字号跟随系统文本大小（`AppSettings.FollowTextScale`，默认开，设置「外观」页）：「设置 → 辅助功能 → 文本大小」存在 `HKCU\Software\Microsoft\Accessibility` 的 `TextScaleFactor`（100～225，没设过时没有这个值），和显示缩放是两回事，WPF 不会自动跟随。启动时读一次（`TextFont.Scale`），`TextFont.Apply` 把设置里的字号乘上它；用 `RegistryWatcher` 监视这个键，改了立即重新套用字号（`FenceManager.WatchTextScale`）。分区标题仍最大 16，标题栏高度固定。
- 图标和文字跟着变淡（`AppSettings.ContentFollowsOpacity`，默认关，设置「外观」页「背景不透明度」下）：开着时分区的内容区和标题栏文字的 `Opacity` 取分区背景的不透明度（分区单独设置的也算），最低 10%（`FenceWindow.ApplyAppearance`）；关着时不透明度只管背景。
- 五线谱装饰（`Views/StaffDecoration`，设置「外观」页三个开关，默认都关，取值见 docs/dev/brand.md）：开关和线的颜色（`FenceForeground`）是往下继承的附加属性，`FenceWindow.ApplyAppearance` 设在窗口上。单分区标题后面的谱线是 `StaffLines`（跟着 `SingleTitleHost` 显示、隐藏，改名、筛选时一起藏起来）；按钮淡出后，`FenceWindow.UpdateTitleWidth` 让单分区横排标题和谱线一起跨到按钮列。标签、面包屑和竖排标题保持原位，谱线靠 `StaffDecoration.TitleOverhang` 伸过按钮列。按钮出现时标题和谱线一起让回位置。标签页的谱线和标签之间的小节线由 `TabStripPanel` 画。图标后面的谱线由图标视图的 `StaffWrapPanel` 和自由摆放的 `FreeGridPanel` 在 `OnRender` 里画，排列后行的位置变了才要求重画。都是静态的线，不加动画；面板没有背景时跳过自己的命中测试，谱线不接收鼠标。
- 分区单独的外观（颜色、不透明度、背景效果、边框、图标大小、水平间距、垂直间距、是否显示图标名称）是 `FenceSettings` 里的可空字段，图标大小和间距在分区菜单「查看」里改，其他项在「外观」里改（不透明度用非模态的滑块对话框 `Views/OpacityDialog`，1% 一档，开着时分区照常能拖动，删除分区、退出程序时按取消关掉；存的一直是 0～1 的小数，以前的预设档原样显示成对应百分比），为空时跟随全局（`AppSettings.Default*`、`ShowIconNames`）；分区菜单「外观 → 应用到所有分区」确认并备份后把这些设置照搬到其他分区（`FenceManager.ApplyAppearanceToAll`）；设置「外观」页的「全部重置」把它们清空（`FenceManager.ResetAllAppearance`）。分区菜单「全部跟随全局设置…」（`FenceWindow.FollowGlobalSettings`、`CustomizedSettings`）列出该分区单独改过的项（背景颜色、不透明度、背景效果、边框、图标大小、水平间距、垂直间距、图标名称、标题栏、卷起后自动隐藏标题栏），确认后一并清空改回跟随全局（排序、卷起方向、锁定、密码锁没有全局设置，不在其列）；菜单里所有「跟随默认」统一写成「跟随全局」。
- [分区图标大小与间距](requirements/20261226-icon-layout/README.md)只影响图标视图。四档预设和精确尺寸共用 `IconLayoutOptions.Resolve`，三项分别跟随全局。`IconLayoutDialog` 预览时只调整窗口资源，确认后写回配置并按当前 DPI 请求图标。
- `Services/SettingsStore`：保存时先写临时文件并刷盘，再用 `Core/FileReplace` 替换、留下上一版 `settings.json.bak`；配置文件读不出来时从 `.bak` 恢复并写回，两份都坏才用默认设置。配置文件不在就是首次运行，不看 `.bak`，用户删掉它可以重置。
- 配置文件由经典版（本项目）和 Rust 版共用，用户会换来换去，[两版约定](requirements/20270101-rust-release/contract.md#7-共用的-settingsjson)的兼容规则改字段前必读。每一层都有 `Unknown`（`JsonExtensionData`，在 `Models/UnknownSettings`）保留不认识的字段，不认识的选项值按默认值用、原样写回。给模型加一层对象，或者新建、复制、重建某一层时，都要把 `Unknown` 带上。来回读写的测试：`pwsh -NoProfile -File tests/SettingsRoundTrip/Test-SettingsRoundTrip.ps1`。
- `Core/FileReplace`：用 POSIX 语义的改名（`FileRenameInfoEx`）一次盖过去，配置文件和激活文件在替换时一直都在，别的程序正开着也能换。`File.Replace` 要改两次名，中间文件不在，正好断电会当成首次运行；`File.Move` 在文件被开着时换不了。系统或磁盘不支持时退回 `File.Replace`。后台测试：`pwsh -NoProfile -File tests/SettingsSave/Test-SettingsSave.ps1`。
- `Services/SettingsBackup`：整份配置备份到数据目录的 `backups`，一键整理、删除分区、恢复配置之前自动备份，保留最近 30 份。恢复配置时写入新配置后以 `--restart` 重启程序，新进程等旧进程释放单实例互斥体后再启动。
- 整理动画（`DesktopOrganizer.ExecuteAnimatedAsync`，一键整理和自动整理都播）：按规则顺序逐个分区归入，图标从桌面原处飞进分区的格子。`FenceManager.FlightInsertAfter` 让动画层紧贴在最上面的分区之上，跟随分区的层级并让文件预览在上方。轮到之前图标仍留在桌面（`DesktopTakeover` 的待起飞集合不算已归入），飞行期间分区里先不显示（`FenceItem.IsInFlight`）。启动时（包括恢复配置后重启）也一样：分区里的图标先不显示，接管桌面、藏起资源管理器图标列表的那一刻，从列表里的原处飞进分区（`DesktopOrganizer.FlyInAtStartupAsync`，起点按快照推算 `DesktopTakeover.ExplorerIconRects`）。资源管理器开着自动排列时，散放图标层接管时先停在资源管理器排的原处（`DesktopTakeover.KeepExplorerPlaces`），起飞时重排，换了格子的图标同时飞过去，落点上还停着要飞进分区的图标时跟它同时出发（`DesktopOrganizer.SettleAsync`），不然会补进还没飞走的图标的格子、叠在一起。接管不等动画：打开分区窗口之前用 `WTSQuerySessionInformation(WTSSessionInfoEx)` 查会话（`Core/StartupTimeline` 的 `SessionState`），只有会话活动且已解锁才播启动动画，锁屏（开机 ARSO 自动登录后立即锁屏）、断开、锁定状态未知、查询失败都立即接管、不播，并记下原因（以前等登录界面 LogonUI 退出再接管，ARSO 时白等约 20 秒）；接管后先等分区图标的图像加载好（最多 3 秒，`FenceManager.WaitForFenceIconsAsync`）再藏起列表、起飞：分区读到桌面视图才有图标，图像没出来的图标飞不起来；30 秒内接管不了就直接显示。一键整理归入同一组的几个标签时，等前一个标签的图标都落定再切到下一个。删除桌面分区时反过来（`FenceManager.FlyHomeAsync`）：关分区前在每个图标的位置放上飞行的图标，图标层立即重排，回到桌面的图标落地前不显示。
	- `Views/FlyingIcon.Layer` 为启动、整理和飞回共用每屏一个的鼠标穿透窗口。`Native/FlightScene` 由独立的 Direct3D 11 设备上传预乘图像，DirectComposition 复用图层内容。帧时钟按同一时刻更新所有图标变换，每帧统一提交。
	- 有可见液态玻璃分区且开启自动取景时，启动飞入前用透明图预热合成层。成功后可并行取景。硬件加速关闭或合成失败时回退到分层窗口。兼容图标在场时 `GlassRenderer` 暂停取景，避免反复更改排除名单。最后一个图标关闭后释放资源。
	- `Native/GlassFlights` 提供共享的飞行轨迹、速度响应与局部光源。`FenceWindow.Glass` 只为有实际可见落点且未打码的图标生成彩光与落地反馈。点击与落点分别保存波源，像素着色器先叠加位移再计算光照。调节面板使用合成双落点演示。
- 拖动分区松手时（只算移动，不算调整大小），分区跑出屏幕或压在任务栏下面的，先收进所在显示器的工作区（`FenceManager.PullIntoWorkArea`，`FenceWindow.SaveAndAvoidOverlap`），再按下一条避开别的分区。
- 框选分区一起移动（参考 Fences 7）：在桌面空白处框选时完全框住的分区（卷起的按收起的那一条算）被选中，边框标成蓝色，这时不弹新建分区的菜单（`FenceManager.SelectFencesIn`）；拖动其中一个的标题栏，其余显示着、没锁定的选中分区按拖动前的位置跟着挪同样的距离（`FenceWindow.MoveCompanionsWith`），吸附时不吸到同伴身上，不合并成标签页；松手后各自记下新位置，保持相对位置、不单独收进屏幕或避开别的分区，按 Esc 取消时一起回去。点桌面空白处、点图标、拖动没选中的分区时取消选中。
- 置顶图标：图标右键「在分区里置顶」（`FenceSettings.Pinned`），不管按什么排序都按置顶的先后排在最前面；自由摆放和映射分区的子文件夹里不起作用。
- 分区松手时若压住其他分区（卷起时只算收起的那一条），滑到所在显示器最近的空位，放不下就滑回原处（`FenceManager.FindFreeSpot`、`FenceWindow.FinishMoveSize`）。调整大小时拖动的边止于相邻分区（`FenceWindow.StopAtNeighbors`）。旧布局已有的重叠等下次拖动时再处理。
- 分区层级由 `DesktopHost` 维护。`BringAboveFences` 调整分区之间的次序。`RaiseExpanded` 将单独浮起的分区及其原生背景放到普通应用之上、任务栏等置顶窗口之下。`LowerExpanded` 放回桌面层。全体临时置顶（`Lift` / `Unlift`）优先，结束后恢复仍需单独浮起的分区。
	- 卷起的分区悬停展开或拖放展开时浮起，收起动画结束后恢复层级。固定展开本身不触发置顶。
	- 从浮起的分区打开项目或切到别的程序时，分区退回桌面层但保持展开，被别的窗口盖住时收起，鼠标离开再进来才重新浮起（`FenceWindow.YieldHoverRaise`、`IsCoveredBy`，`FenceManager.OnItemOpening`、`OnAppForeground`）。右键菜单等操作进行中先等结束。当前选用的第三方预览工具抢前台不算切走。开关 `AppSettings.YieldAfterOpen` 默认开启，关闭时一直浮到鼠标移开。
	- [点击分区时临时置顶](requirements/20261215-click-raise/README.md) 默认开启。`FenceManager` 只跟踪一个点击目标，点分区外立即解除，仅移出等 300 毫秒。分区菜单和关联预览仍受保护。`FenceWindow.SyncExpandedZOrder` 合并点击与临时展开两个原因。
- 打开的程序到最前面（`Services/LaunchForeground`，各处交给资源管理器打开之前调用 `Begin`）：资源管理器不在前台，新窗口靠本进程用 `AllowSetForegroundWindow` 转让权限，而这个权限到下一次用户输入就被收回，启动慢的程序弹出窗口时已经没有了。所以打开后 15 秒内，前台还停在打开时那个窗口上就一直续；新窗口出来一轮（150 毫秒）后还没到前台的，由本进程提一次。程序早就开着、2.5 秒没动静的，提它原来的窗口（带参数的快捷方式除外，它可能要另开窗口）。只认这次打开的程序：按快捷方式的目标文件、同目录或商店应用的包名对照，文档和网址认不出程序，只认打开之后才启动的进程。前台一换到别的窗口就停，重命名、拖动、开着菜单时先不提。
- 卷起与展开（包括悬停临时展开和收回）带动画（`FenceWindow.ApplyRollBounds`）：窗口先取展开时的范围，用 `UIElement.Clip` 从标题栏那一条伸展开或缩回，收起时动画结束后才缩小窗口。内容始终按展开的大小排好，不逐帧改窗口大小：透明窗口每改一次大小都要整窗重画，内容还会边动边重新排版。别处直接调 `ApplyBounds` 时动画跳到结束。标题栏在下边、右边时，展开开始和收起结束那一下要挪窗口左上角，由截图窗口（`Views/StandInWindow`）顶替（`FenceWindow.MoveBehindStandIn`，原因见「实测得出的约束」）。
- 自动隐藏（默认关）：卷起的分区连标题栏也藏起来，全局 `AppSettings.AutoHide`，分区单独设置 `FenceSettings.AutoHide`（为空时跟随全局，标签组内同步）。收起动画播完后背景、标题栏和亚克力都不画，只留 1/255 底色的 `HiddenStrip` 接收鼠标（可选细线 `AutoHideShowLine`，颜色 `AutoHideLineColor`），鼠标在上面停 `AutoHideRevealDelay` 毫秒后走原来的悬停展开（不受「悬停展开」开关影响），移开后照常按 `CollapseDelay` 收回再藏起（`FenceWindow.UpdateAutoHideVisuals`）。
- 隐藏标题栏（默认显示）：全局 `AppSettings.ShowTitleBars`，分区单独设置 `FenceSettings.ShowTitleBar`（为空时跟随全局，标签组内同步，分区菜单「卷起与标题栏 → 标题栏」）。展开时标题栏那一行（列）不占位置，内容占满分区；标题栏一直藏着，鼠标移过去也不浮出（Max 要求，早先的版本鼠标移到那一条会浮出来），只有改名、映射分区筛选要用输入框时露出（`FenceWindow.ApplyTitleFloating`、`SetTitlePeek`）。移动靠按住 Alt 在分区任意位置拖动（`FenceWindow.OnPreviewMouseLeftButtonDown`，所有分区都能这样拖，吸附、框选后一起移动照常），菜单靠右键空白处。卷起后和「卷起后自动隐藏」一样藏起来（`FenceWindow.AutoHides` 把隐藏标题栏算进去，可选的细线照常显示；菜单里「卷起后自动隐藏标题栏」和设置里的同名开关这时灰掉；设置里「显示分区标题栏」是总开关），悬停那一条时照常展开。速览期间所有分区的标题栏和卷起后藏起来的那一条都露出来（`FenceWindow.SetPeekReveal`，由 `FenceManager.StartPeek`、`EndPeek` 调用），免得忘了位置就找不到。合并成标签页的分区隐藏标题栏后平时没法切换标签，速览时可以。
- 自由摆放（#35，分区菜单「排序方式 → 自由摆放」，`FenceSettings.FreeLayout`、`FreeCells`）：只在图标视图、映射分区的顶层起作用，图标排在一样大的格子里（`Views/FreeGridPanel`，格子按最大的图标算），各自放在记下的格子，中间可以留空；没记格子的（新放进来的、一键整理归入的）按 SortBy 的顺序接在最后一个记了格子的图标后面，不去填用户留的空格。拖动时鼠标下的格子画成淡色方块，松手后挪进去的图标从那一格开始依次放进空格子，挪之前把所有图标现在的格子都记下来（`FenceWindow.MoveToFreeCell`）；从别处拖进来的也放在松手的格子。分区变窄、记下的列放不下时暂时按没记格子排，记录不变。打开时从当前样子开始（清空旧记录），选别的排序方式即关闭；「去掉空格，重新排紧」清空记录。键和自定义顺序一样（桌面分区记完整解析名，映射分区记文件名），改名时跟着改（`FenceSettings.RenameKey`），移出分区时去掉（`RemoveRecords`）。
	- 只有看得到的图标才算占着格子（#46）。暂时看不到的（桌面视图里没有的成员、隐藏文件、被智能分区筛掉的）记录留着，但那一格照样能放别的图标。两条记录是同一格时，排在前面的优先（`ApplyFreeCells`），`MoveToFreeCell` 总把看得到的写在前面，所以回来的图标不会挤走后放的，接在最后面排；格子又空出来就回到原处。
	- 桌面分区里已经不是成员的顺序、置顶和格子记录由 `FenceManager.PruneMembers` 去掉，以前的版本删除文件后留下的也在启动后第一次读到桌面时清掉。所在的文件夹读不到时（桌面在网络位置、移动硬盘上，暂时没接上）成员和记录都不动。
	- 映射分区没有成员列表，分不清文件是删了还是会恢复，记录先留着：格子给了别的图标、文件也确实不在了才去掉（`FenceWindow.IsDeleted`）。回归测试在 `tests/FreeCells`。
- 标签页（分区合并）：`AppSettings.Groups` 记录合并成标签页的分区组（成员顺序 + 当前标签）。每个标签仍是独立的分区窗口，同组只显示当前标签那一个，其余照常加载内容但不显示（`FenceManager.IsHiddenTab`）；位置、大小、卷起和锁定在组内同步（`FenceManager.SyncGroup`、`CopyFrame`），所以缩放、显示器布局等按单个分区写的逻辑不用改，只是同组的分区互相不算重叠。切换标签时新标签先用 DWM 藏着（cloak）显示在当前标签正下方、画好后在同一次屏幕刷新里换手（`FenceWindow.ShowInPlaceOf`、`TakeOverFrom`）：分区多是半透明的，两个叠着显示时下面那个会透出来；切换要等几帧，期间又切换时排队（`FenceManager.ActivateTabAsync`）。拖动分区时鼠标停在别的分区标题栏上松手就合并（`MergeTargetAt`、`MergeAsync`）；按住 Shift 拖标签调整顺序或拖出拆分（`DetachTab`）。
- 速览（`FenceManager.StartPeek`、`EndPeek`，1.11.0 及以前的「搜索桌面图标」并进了速览）：全局快捷键注册在托盘的隐藏窗口上（`TrayIcon.SetHotkey`，`TrayIcon.PeekHotkeyId`，`AppSettings.PeekHotkey` 默认 Ctrl+Alt+Space，为空表示不用；旧配置的 `SearchHotkey` 只读不写，沿用为速览快捷键，还是旧默认 Alt+Space 的改用新默认）。进入时先在置顶层显示铺满虚拟屏幕的半透明遮罩（`Views/PeekBackdrop`，原生窗口加整体透明度，不用 WPF 透明窗口），再用显示桌面那一套 `DesktopHost.Lift` 把图标层、亚克力和分区临时置顶压在它上面，并弹出搜索框 `Views/SearchWindow`。搜索框可以在设置「常规」里关掉（`AppSettings.PeekShowSearch`，默认开，#37）：关掉时由遮罩接过前台（`PeekBackdrop.Activate`，在置顶分区之前调用，激活会把它提到最上面），键盘输入不落到被盖住的程序里，隐私模式也照样算本程序在前台；遮罩在前台时按 Alt+F4 当作退出速览，不让系统销毁它。速览期间临时注册单独的 Esc 为全局快捷键（`TrayIcon.SetEscapeHotkey`），焦点在哪都能退出；点遮罩（空白处）、再按快捷键、打开图标（`ItemOps.Opening`）也退出，撤销置顶后摆回桌面之上；不是因为打开图标退出时把前台还给进入前的窗口。搜索框平时在分区上面，鼠标移进分区时把那个分区连同背景提到搜索框之上，移开、移到搜索框上或接着打字时搜索框回来，键盘焦点始终在搜索框（`FenceManager.PeekRaise.cs`，`DesktopHost.RaiseLifted`、`SettleLifted`）；鼠标没有真的移动过不算移进，否则弹出时鼠标正好停着的分区会马上盖住搜索框。液态玻璃取景会排除格律自己的窗口，搜索框例外、始终留在画面里（`GlassOcclusion.FloatingWindow`），分区盖住它时才透得出它；它盖住分区时也不算遮挡。它夹在两个重叠的分区之间时，`Layers` 从下层里去掉它盖住的部分，免得下层被补画到搜索框上面。速览期间 `_unliftTimer` 不撤销置顶。速览中开始拖动图标（分区里的和散放的都算，`DesktopDrag.CurrentChanged` → `FenceManager.OnDragChanged`）时撤掉遮罩和 Esc 快捷键（Esc 交给拖放取消拖动），用 `DesktopHost.LowerLayers` 只把图标层放回桌面正上方、其他窗口之下，亚克力和分区仍然置顶：拖动期间图标层铺满屏幕接放置，置顶着会盖住所有窗口，拖到资源管理器窗口上也落在它上面、文件被移到桌面（#37）；放回去以后其他窗口照常接住放置，露出桌面的地方仍由图标层接住，分区也仍能接住。松手或取消后退出速览、前台还给进入前的窗口；`Unlift` 不再挪已经放回去的图标层，免得它先被提到普通窗口最上层、盖住其他窗口闪一下。
- 隐私模式（`Views/Privacy`，`AppSettings.PrivacyMode` 等，入口在设置「隐私模式」页、托盘菜单、桌面右键菜单 `AppCommand.TogglePrivacy` 和全局快捷键 `PrivacyHotkey`，默认 Ctrl+Alt+P）：图标图片、名称、分区标题三项各用一个往下继承的附加属性（`Privacy.IconsHidden`、`NamesHidden`、`TitlesHidden`）标在窗口上。打码内容按区域分开设置（`AppSettings.PrivacyAreas`，设置页每个区域一张卡片的矩阵，全都没勾时提示不会打码）：区域按「画在哪个窗口」判定（`PrivacyArea`、`Privacy.AreaOf`），散放图标层是桌面图标（只有图标图片、名称两项），分区按 `Model` 分桌面分区、映射分区、智能分区。新装默认桌面图标不打码、三种分区全打码；1.15.3 及以前的配置没有 `PrivacyAreas`，读入时（`AppSettings.OnDeserialized`）四个区域都按旧的全局开关 `PrivacyIcons`、`PrivacyNames`、`PrivacyTitles`（只读不写）填，保留升级前的样子，下次保存写回新字段；「恢复默认」还原成新装的默认值。`FenceManager.ApplyPrivacy` 按开关、各区域勾选的内容和露出时机算出 `PrivacyState`（每个区域一组 `PrivacyMask`），分区、图标层订阅 `Privacy.Changed` 按自己的区域设到窗口上（`Privacy.Apply`）。内容来自多个区域的地方不写本地值（本地值会盖过鼠标指着时露出的触发器），由模板的 `DataTrigger` 按来源打码、排在露出的触发器之前：标签页按每个标签所属分区（`FenceTab.TitleObscured`，标签条 `TabStrip` 上设回不打码，断开从标题栏继承的值），速览搜索框按行（`SearchWindow.Row` 的 `IconsObscured` 等，`SearchWindow.Entry.Area` 在 `FenceManager.SearchEntries` 构建时写明：桌面分区或桌面图标，「桌面」行的位置文字不算分区标题），开着时改设置各行跟着刷新。飞行图标由调用方按起点、终点区域决定是否打码（`PrivacyState.IconsBetween`，两端任一打码就打码）。图标色团缓存、文字模糊位图只在所有区域都不再打码该项时释放。露出时机：鼠标指着时（分区、图标层、搜索框的项目样式在 `RevealOnHover` 且 `IsMouseOver`（搜索框还有 `IsSelected`）时把三项改回 false，按单个图标露出；分区标题在鼠标指着标题栏时露出，标签页按单个标签露出（模板触发器，不跟着整个标题栏露出）；切换标签时新标签刚显示、鼠标没动收不到 MouseEnter，接着露出标题和鼠标下的那个标签，由定时器看鼠标是否还在原处，`FenceWindow.SetTitleRevealed`、`CarryTabReveal`）、桌面在前台时（单独一个不跳过本进程的前台钩子，资源管理器桌面或本程序除设置窗口外的窗口在前台就全部露出，速览时前台是搜索框，也算）、一直不露出。打码不用 `BlurEffect`（每次重画都过一遍效果，硬件加速时显卡驱动内存上涨）。图标不模糊原图，只取主题色（按色相分组，取鲜艳部分分量最大的一组求平均，整张一起平均的话黄加蓝的文件夹会混成土绿色）画成统一的圆形色团（`Privacy.BlurIcon`，中心不透明度 0.85，往外渐隐，按图像缓存），形状、轮廓都看不出来；之前模糊原图时方形应用图标要靠渐隐削圆，削多了看着缩小、削少了成硬边圆点，还有放大后四边亮边、超出范围被截断等问题，换成色团后都没有了（Max 2026-11 提议）。色团只画在图标自己的范围里（`PrivacyImage`），不往外扩：往外扩的部分在桌面图标层上会被截断（窗口只比图标范围大一点；Max 实机截图里名称那一条还抹掉了上面图标伸下来的部分，离屏复现不出来，原因没查清），也会让打码时能指中的范围比露出时大、鼠标停在边上来回切换。模糊程度 1～10（`PrivacyBlurLevel`，默认 8，设置里有拉条，经继承的 `Privacy.Level` 传到各元素）只管文字：每 DIP 画几像素，再做四遍方框模糊，按到中心的椭圆距离渐隐（最外一圈像素中心上全透明；只按位图边缘算时四条边正中还剩一点颜色，放大后被图像边界切断成亮边），名称才不会是硬边的矩形。名称、标题由 `TextShadow` 把正文裁掉（`Clip` 为空，不动不透明度和可见性，触发器照常生效）、不建阴影副本，按正文的排版画成小位图再模糊（`Privacy.BlurText`），最浓处拉到 0.6（细笔画模糊后很淡，短标题只剩一小团灰影）；模糊强度用真实软件图标对比过几档，见 `Privacy` 里的注释，跟着正文的变换贴上去（竖排标题也对）；打码的标签连底色一起加一个小的 `BlurEffect`（标签只有几个，只在打码时加），否则清楚的选中底色衬着模糊的标题很突兀。映射分区子文件夹的路径只在那时出现，整块加一个小的 `BlurEffect`。带名称、标题的提示（`Privacy.NameToolTip`、`TitleToolTip`）打码时不显示；起飞时正在给图标打码的话，飞行图标也画色团，阴影也按色团画（`FlyingIcon`）。
- 分区密码锁（`FenceSettings.PasswordLocked`，分区右键菜单「锁定 → 密码锁」；解锁方式、密码在设置「隐私模式」页设置）：和隐私模式的开关无关，上了锁的分区一直锁着。解锁方式 `AppSettings.FenceLockMethod`：密码（默认）或 Windows Hello。密码所有分区共用，配置里只存 PBKDF2-SHA256 的校验串（`AppSettings.FenceLockPassword`，格式见 `Core/FenceLockPassword`，20 万次迭代、随机盐），不存明文；不随「恢复默认」清掉。Windows Hello（`Core/WindowsHello`）调系统的 `UserConsentVerifier`，验证框由系统进程 CredentialUIBroker 显示、样式跟随系统；不引用 Windows SDK 的 WinRT 投影（csproj 设了 `IncludeWindowsSDKRefFrameworkReferences=false`；引用会多带 25 MB，调用后工作集多约 9 MB，2026-11 实测），而是手写 WinRT 激活：`RoGetActivationFactory` 取工厂，按虚函数表序号调方法，`IAsyncOperation<UserConsentVerificationResult>` 的 IID 按 WinRT 规则由签名算出（算法用 `IAsyncOperation<UserConsentVerifierAvailability>` 的 QueryInterface 验证过），异步结果按 `IAsyncInfo` 的状态每 50 ms 轮询；取消异步操作并不会关掉系统的验证框（实测），所以不做超时取消。验证框不挂在分区上：分区在普通窗口最下面，挂在它名下的验证框跟着落到下面、和分区叠在一起（Max 实测），也会让系统进程的窗口和分区建立跨进程的所属关系；改挂在一个临时的 1×1 透明置顶窗口上（`FenceManager.CreateVerifyOwner`）。关掉所属窗口也关不掉系统的验证框（实测），所以验证框开着时再点别的分区或再次点已经在等验证框的分区（第三次及以后的点击，走 `FenceManager.RetargetVerification`），都不会弹第二个，共用这一个，通过后只解开最后点的分区（`_helloVerify`、`_verifyTarget`），并把验证框（所属窗口是 `_helloOwner` 的那个系统窗口）切回前台，焦点回到 PIN 输入框（`FocusHelloDialog`）。很多用户没开 Windows Hello：设置里检查可用性，用不了时选项灰掉并写出原因；换成 Hello 时当场验证一次；选了 Hello 后变得用不了（删了 PIN 等）时，有备用密码就说明原因并改用密码，没有就提示去设置（`FenceManager.VerifyFenceLockAsync`）；用户自己取消或失败次数太多不换成密码。用 Hello 时没有备用密码又用不了的话不让上锁（`PrepareFenceLockAsync`）。锁着（`FenceWindow.IsLockedAway`）时图标列表收起，换成 `LockCover`（只有一个锁图标，不写文字；点一下验证，等验证框期间不重复弹（再点会把验证框切回前台并改解当前分区）；右键弹分区菜单而不是映射文件夹的系统背景菜单，菜单里的粘贴、新建文件夹和按键都不响应），标题旁多一个锁按钮（单分区在标题左侧、合并成标签页时在对应标签的标题左侧，平时可见；锁着时点了验证，解锁后点了立即锁上，点非当前标签的锁按钮会先切过去），不接收拖放、不交给里面的图标，筛选按钮和「在资源管理器中打开」不可用；速览的搜索不收上锁分区的图标（解锁着也不收，速览不经过分区，没法跟着重新锁上）。解锁后卷起或收起（`UpdateRollVisuals`）立即重新锁上，鼠标离开分区后按设置的时长重新锁上（`AppSettings.FenceRelockSeconds`，默认 3 秒，可选离开就锁到 5 分钟；菜单、拖放、改名期间不锁；刚解锁时鼠标还在验证框那边，有 5 秒宽限，鼠标回到分区就结束）。密码框在大写锁定打开时提示。用密码解锁时清除密码会取消所有分区的锁，用 Hello 时只去掉备用密码；启动时发现用密码解锁、有上锁的分区却没有密码（配置被手动改过），取消这些锁并记警告。这是防旁人瞟一眼的遮挡，不加密文件，映射分区的文件夹在资源管理器里照样能打开。
- 映射分区内筛选（参考 Fences 7）：映射分区（含智能分区）标题栏按钮里多一个放大镜，点它或按 Ctrl+F 时标题换成输入框（`FenceWindow.OpenFilter`），边输入边按名称筛选当前显示的文件夹，匹配和速览一样用 `PinyinMatcher`（全拼、首字母混输），顺序仍按分区的排序；回车打开第一个（或选中的）项目，下方向键转到图标上，Esc 清空并收起，没输入就离开输入框时收起。筛选期间自由摆放暂时按普通方式排列，进入子文件夹时清掉筛选。
- 搜索框的候选是各桌面分区和散放图标层里的图标，不含映射分区；没输入时分「常用」和「全部」两类列出：常用按 `Services/UsageStats` 记录的打开次数（数据目录的 `usage.json`，随时间衰减）排序、没有记录时不列，全部只列前面一部分。`Core/PinyinMatcher` 支持全拼、首字母混输，拼音表 `Assets/pinyin.txt` 由 Unicode 的 Unihan 数据生成（文件开头写明取哪些字段）。
- 本机文件搜索用内置的 Everything 组件（`Core/BundledEverything`、`Core/EverythingStartup`）。断电会让它的索引后面一段变成零，组件自己认不出来，会一直搜不到文件，或者弹出错误框后卡住。所以由格律来查、来重建，规则和 Rust 版相同：
	- 启动组件以前先查（`Core/SearchIndex.Damage`）：最后一张排序表里零多于一个，或者没有排序表而末尾连着 256 个以上的零，就是坏的。认不出格式、读不了、正在被写的都当作好的，交给组件自己认，免得重建好好的索引。
	- 坏的删掉，组件会从头建。删不掉时改用官方的 `-reindex`（`BundledEverything.Discard`）。格律打开一次最多重建一次，再坏就不再启动组件，只搜桌面图标，下次打开再试。
	- 用的时候才坏、组件弹出 `database is corrupt` 的，结束它再重建（`BundledEverything.Unjam`），退出和更新时也先看一眼。认框只看文字，不看显不显示：隐藏启动时，它的第一个框也会跟着隐藏。
	- 组件退出以后把索引和配置写进磁盘（`SearchIndex.Flush`）。
	- 建索引时速览里写「正在建立文件索引，完成后会自动显示文件」，建好以后自动列出来，不用再打字（`EverythingStartup.WaitAsync`）。
	- 用户自己安装的 Everything 不查、不结束，也不动它的索引。
	- 检查：`pwsh -NoProfile -File tests/SearchIndex/Test-SearchIndex.ps1`，用不会响的小程序代替组件，不启动真的 Everything。
- `Core/AutoStart`：开机自启用当前用户的登录计划任务（`MyDesktop 开机启动（用户名）`，普通权限），只启动跳板 `MyDesktop.exe --autostart-launch`：跳板不占单实例互斥体，主程序已在运行就退出；等资源管理器的桌面窗口和 `IShellWindows` 里的桌面就绪（最多 3 分钟），经 `Core/ExplorerShell.Open` 让资源管理器拉起真正的主程序 `--autostart`（其余参数照传），然后退出。主程序的父进程是资源管理器，不在计划任务的作业对象里（1.0.9 计划任务直接启动主程序时，它打开的程序继承了作业对象的限制，GitHub #9）；所以跳板等不到时绝不在本进程里运行主程序，只弹窗提示、可以重试。Run 项要等资源管理器逐个拉起，ARSO 开机解锁后还要排队 8～34 秒（2026-12 实测），计划任务跳板就是为了绕开它（Max 2026-12-05 拍板，推翻 2026-11-15「维持 Run 项」）。创建计划任务失败时退回 Run 项（`--autostart`）并记日志，两者只留一个。启动时迁移（`AutoStart.Migrate`，失败保留原方式、下次再试）：启用着的 Run 项换成计划任务，建好才删 Run 项；任务管理器里禁用了的 Run 项（`StartupApproved`）保持原样；1.0.9 直接启动主程序的旧任务换成跳板，保留启用状态和参数。安装时勾选开机自启会先删掉本用户已有的任务、只写 Run 项，由程序启动时换成任务；卸载时清理 Run、StartupApproved 和各用户的任务。主程序启动时记启动分段日志（`Core/StartupTimeline`：是否开机自启、距开机秒数、会话与锁定状态、`IsProcessInJob` 的结果（在作业里时另记作业的限制标志和进程数：作者电脑上资源管理器启动的未签名程序也会单独进一个只有它自己、限制标志 0x800 的作业，只看真假分不出是不是计划任务的作业）、等桌面视图和接管用时；启动时确认锁屏的另记随后第一次解锁到接管完成的时差），跳板也写进同一个 app.log，开机慢时和 `Winlogon/Operational` 812、`TaskScheduler/Operational` 事件对齐着看。外部项目由 `Core/ExplorerShell` 经资源管理器打开，避免继承 MyDesktop 的 Job 限制。
- 空格预览文件（#32、#40，[实现和验证](requirements/20261214-builtin-file-preview/README.md)）。设置「常规 → 文件预览」默认使用格律内置预览。旧的自动选择迁移到内置，保留关闭及手动指定的工具。
	- `FenceWindow`、`DesktopLayerWindow` 和 `DesktopMouseWatcher` 通过 `FenceManager` 进入 `PreviewController`。钩子查选区快照。内置预览不受外部工具两秒缓存过期影响，不注册全局空格。桌面速览、重命名、菜单和输入框优先。
	- `PreviewSource` 按当前视图排列，排除虚拟对象，单选浏览来源列表，多选只浏览已选项。`FilePreviewWindow` 管理浮层、缩放、翻页与键盘。密码锁、隐私打码、隐藏来源或失焦时收起。只在主动收起且仍有前台时恢复原焦点。
	- `Core/Preview` 通过同一可执行程序的 `--preview-worker` 模式解析文件，不启动桌面应用。按需启动并在会话结束时退出。命名管道传递受限的文本、清单和像素。媒体在普通权限主窗口内用 WPF 播放。系统归档工具只列目录。图片和 PDF 由系统的 `Windows.Graphics.Imaging`、`Windows.Data.Pdf` 解码，在 `Core/Preview/PreviewWinRT.cs` 按虚表手写调用，不带 Windows SDK 投影（[原因和实测](requirements/20261219-drop-winrt-projection/README.md)）。
	- 预览窗口的 `Appearance`、`Navigation`、`Reading` 分别处理来源外观、目录与缩略图、阅读和表格；文本、代码、Markdown 和 Word 都放在只读 RichTextBox（`Body`）里，文字可以选中复制。主图和缩略图复用解析进程，依次发送请求。Office 包内图片只在工作进程解码。压缩包清单由 `Entries` 按层级组织。普通文件夹可逐层进入子文件夹，返回时用缓存的上一层清单恢复选中和滚动位置；其中的文件由 `PreviewSource.OpenFile` 交给资源管理器用默认程序打开。PDF 按分段（每段 `PreviewProtocol.LayoutSpan` 页）连成一列连续滚动，只为视口附近的页面建控件、请求像素（`FilePreviewWindow.Sheets`）；PDF 文字层由工作进程自己解析（`Core/Preview/PdfText*`），界面在页面图像上画选区、拼复制文字（`FilePreviewWindow.PdfText`）；幻灯片逐张显示，滚轮翻页按滚轮停顿和 300 毫秒间隔节流（`FilePreviewWindow.Wheel`）。
	- `PreviewFollowsAppearance` 默认开启，关闭时读 `PreviewBackground`。空值是默认的纯色明暗外观，其他值使用所选材质。再次跟随仍保留独立选择。音视频共享当前预览窗口的音量和静音状态，不调系统音量。
	- `FilePreviewWindow.Sizing` 复用解码器的扩展名分类预估窗口尺寸，解析完成后按真实类型和图片像素调整。使用当前屏幕的物理工作区和缩放率。翻页保留外框，手动拉伸后在本次预览内保留用户的尺寸。
	- 预览前景置顶，原生背景紧贴前景，均不加入分区升降列表。`DesktopHost.PreviewFloor` 记录预览最下层的可见窗口。点击、悬停展开、整体置顶和图标动画都要排在它下面。隐藏、关闭或替换材质时撤销旧登记。
	- `Models/Appearance` 共用叠色、边框、标题底色和圆角。半透明只叠色，系统亚克力共用 `AcrylicBackdrop`，正文底色单独绘制。
	- `GlassCaptureController` 发布本次运行中允许使用的显示器。自动模式跟随分区和预览，手动模式只用勾选的显示器。无分区时 `PreviewReady` 只保留已获准的范围。显示器变化时核对句柄与几何，移除失效项。停止、进入隐私模式或锁屏时撤销全部取景。
	- `GlassDisplayPlan` 按去除阴影的物理范围和移动方向判断逐屏需求。`GlassDisplaySet` 在同一个渲染线程按需调度，每屏一个 `GlassLive` 负责帧池、遮挡和可见区域。相邻屏幕先预热资源，实际进入并核实排除名单后才启动捕获。
	- `GlassDevice` 按每屏的有效区域分别绑定纹理绘制，单个跨屏窗口仍只提交一次。没有合格画面的另一侧使用自己的静态或透明背景。屏幕暂不可用时单独降级，系统缺少接口或拒绝访问时等待重选或重新进入。
	- `FilePreviewWindow.Capture` 在毛玻璃和液态玻璃下同步外观所选的显示器、HDR 及无边框许可。独立会话按 `RequireBorderless` 再次核实无边框设置，未生效时不启动预览取景。收起预览即释放预览帧池，不影响分区。
	- `GlassOcclusion` 对预览只排除前景、合成层和亚克力底层，保留下方格律窗口。系统按显示器供帧，应用只复制获准的可见交集供 `LiquidGlass.ps` 折射或 `Frosted.ps` 高斯模糊。裁剪在每个采样点生效。
	- 标题栏提示等临时窗口会改变分区取景排除名单。核验成功后等待新帧时，`GlassOcclusion.CanKeepPresentation` 允许保持已显示的合成结果最多 150 毫秒，不重采样旧纹理。跨屏时各侧均需通过核验。来源、几何、遮挡范围或下层折射关系变化时立即放弃。
	- 未授权、被遮挡或无法验证排除名单时保留系统背景。预览不传静态壁纸。实时毛玻璃沿用 `WallpaperBlur.ScaleFor` 换算模糊半径。修改着色器后用 `Assets/Shaders/Compile-Shaders.ps1` 更新内嵌资源。
	- `WallpaperBlur.HasLiveWallpaper` 检出动态壁纸时，设置和分区菜单通过 `CanSelect` 禁选毛玻璃，保留已存的选择。分区自己的取景范围不变。
	- `Core/FilePreview` 继续通过 QuickLook 管道、Peek 多路径命令、Seer 单路径或自定义参数传递选区。`Core/PeekPreview` 只跟踪自己启动的实例，同选区再按关闭，慢启动保留最新请求。
	- 手动选择 Pulse 时仅向已连接的 `src/PulsePreview` 配套插件发送一个有效路径，由宿主的 Workbench 接口打开独立浮层，不用定位文件或模拟快捷键。
	- `Core/PulseExtension` 从主程序集读取扩展，核对清单和 DLL。仅在用户确认后向 Pulse 1.0.62 的默认扩展目录首次安装，持锁更新注册表文件。已有其他版本、签名策略或格式不兼容时保留从文件导入途径。
	- `AppSettings.PreviewTool` 的内置和 Pulse 选项分别以 `None` 加 `UseBuiltInPreview` 或 `UsePulsePreview` 保存，兼容旧设置。
## 桌面右键菜单
签名的外部位置稀疏包 `MyDesktop.DesktopMenu`（`ShellExtension/AppxManifest.xml`）加进程外 COM：系统以包身份按需启动 `MyDesktop.exe --shell-extension`（`Core/DesktopMenuServer`，实现 IExplorerCommand）。程序启动时注册扩展包（`Core/DesktopMenuPackage`，注册记录在 `%LOCALAPPDATA%\MyDesktop\desktop-menu-package.txt`），注册失败时退回写当前用户注册表的静态菜单（`Core/DesktopMenu`）。设置里关掉菜单时后台注销扩展包要好几秒，菜单服务弹出菜单前都向主程序查询状态（`AppCommands.EncodeState`），关掉了就立即隐藏。
- Windows 10 上扩展包和注册表菜单两样都要。扩展包登记的是文件夹空白处（`Directory\Background`），Windows 11 连桌面空白处一起算，Windows 10 不算（19045.2965 虚拟机实测）。
	- 扩展包在 Windows 10 上也登记得成功，所以按系统版本判断，不看登记结果：扩展包照常登记，桌面空白处另写 `HKCU\Software\Classes\DesktopBackground\Shell\MyDesktop`。文件夹的菜单扩展包已经有，不另写，免得出现两个。
	- `DesktopMenu.Update` 每次启动都重新判断。老用户更新后菜单自己出来，升级到 Windows 11 后注册表那份自己删掉。设置里关掉时两样都撤掉。
	- 注册表菜单是固定的，不随状态变：没有「双击桌面隐藏」那几项，隐私模式不打勾、写成「开关隐私模式」，格律没在运行时也显示。
	- 检查：`pwsh -NoProfile -File tests/DesktopMenu/Test-DesktopMenu.ps1`，用临时的注册表和扩展包替身。
- 映射文件夹（`--map-folder <文件夹>…`）和用文件夹新建智能分区（`--smart-folder <文件夹>…`）：同一个扩展包在文件夹上注册一个「MyDesktop」子菜单，下面是「映射到桌面分区」「用这个文件夹新建智能分区」（`DesktopMenuServer.FolderMenuCommand`，第二个 CLSID；只登记一个命令，因为同一个包提供多个命令时 Files 等文件管理器会收进没有图标的分组），安装包在「发送到」里建快捷方式「MyDesktop 映射分区」「MyDesktop 智能分区」（参数只有 `--map-folder`、`--smart-folder`，资源管理器把选中项追加在后面）；商店版没有「发送到」：MSIX 清单放不了这类快捷方式，程序自己建的话卸载时清不掉，文件夹右键菜单已有同样的两个命令（Max 2026-12-07 定不补）。已有实例时用 `WM_COPYDATA` 把「数据目录 + 文件夹」发给托盘窗口（`AppCommands.SendFolders`，`MapFolderData`、`SmartFolderData` 区分两种，各实例只收数据目录相同的）；没有实例时菜单服务经资源管理器带参数启动主程序，不继承包身份。新分区放在空位、名字用文件夹名，已映射过的定位到那个分区并提示（`FenceManager.MapFoldersAsync`）。智能分区逐个弹出条件对话框，来源文件夹填好、名称用文件夹名（`FenceManager.CreateSmartFencesFor`）。桌面右键菜单的 MyDesktop 子菜单里「新建智能分区…」是运行时生成的子命令（`AppCommand.NewSmartFence`），不用改清单。扩展包版本跟程序版本走，同一版本的清单变了时系统拒绝原地更新（见 `DesktopMenuPackage.Register`），测试包要先注销旧包才看得到新菜单项。
## 安装包与自动更新

### 从构建到对外发布

[发布入口](../../installer/Publish-FreeEdition.ps1) 调用 [构建脚本](../../installer/Build-Installer.ps1)，将同一份 win-x64 程序打成两个签名安装包。
版本和签名规则集中在 [InstallerFiles.ps1](../../installer/InstallerFiles.ps1)，经典版和 Rust 版怎么区分在 [EditionRules.ps1](../../installer/EditionRules.ps1)，两版的发布脚本共用。环境、命令及失败恢复见 [开发环境与发版](setup-and-release.md)。

| 产物 | 由谁读取 | 何时可用 |
| --- | --- | --- |
| GitHub Release `vX.Y.Z` | 旧客户端、GitHub 回退路径、官网构建 | 先上传到草稿，逐份读回，核对两端文件及目标提交后公开为 latest |
| OSS `releases/X.Y.Z/Partita-Setup-X.Y.Z.exe` | 在线安装、软件内更新 | 与 GitHub 同名附件逐字节相同，发布前从匿名地址校验 |
| OSS `releases/X.Y.Z/Partita-Offline-X.Y.Z.exe` | 手动离线安装 | 同样验证，不作为自动更新候选 |
| OSS `releases/latest.json` | 带镜像地址的免费版客户端 | GitHub 已公开、标签与匿名 latest 一致且公开附件全部验过后才切换 |
| 官网 `data/release.json` | 中英文页面的下载区 | Pages 构建时从 GitHub 最新正式发行版生成，Rust 版的从它的更新清单和发行版生成 |

`Partita-Setup-` 与 `Partita-Offline-` 使用相同产品标识，安装后运行同一程序。1.17.0 及以前的客户端只认 `MyDesktop-Setup-`。
原先每版另附在线包的旧名副本，只上传 GitHub。2026-12-18 起停发，这些旧客户端从此收不到自动更新。停发前构建的批次只能在其发布提交上续发。

版本目录中的对象禁止覆盖。清单独立更新，旧清单在新版制品就绪前继续生效。GitHub 公开、OSS 切换和 Pages 部署分开完成，可能暂时显示不同版本。
[site.yml](../../.github/workflows/site.yml) 将发布事件转到 main 部署。[Build-Site.ps1](../../site/Build-Site.ps1) 从附件取大小和摘要，从正文匹配同版文件的国内地址和 GitHub 地址。刚上传的网站包可能要等一会儿才查得到，工作流会自动重试部署。
匹配不到镜像时该包只显示 GitHub 下载。历史版本没有离线包时隐藏离线入口。网站构建无需 OSS 凭据，客户端也不依赖官网更新。

官网的 Rust 版取自[更新清单](requirements/20270101-rust-release/contract.md)，验过签名才用。GitHub 上没有 `rust-v*` 标签、清单也读不到，才算没有发布，只显示经典版。
已经发布而清单读不到、验不过时构建失败，线上的网站保持原样，不会把 Rust 版撤下。页面里 `<!-- if rust -->` 这类标记由构建脚本展开，推荐哪一版只改 `site.js` 的 `recommended`。
各种情况用 [Test-Site.ps1](../../tools/Test-Site.ps1) 离线检查。

### 运行时与安装

[MyDesktop.iss](../../installer/MyDesktop.iss) 使用 Inno Setup 6。中文界面使用 `ChineseSimplified.isl`，自定义文本在 `[CustomMessages]` 中提供中英两份。

- `FindRuntime` 枚举 `Microsoft.WindowsDesktop.App` 的安装目录，按数字比较版本的三段，忽略预览版。已有满足 `RuntimeVersion` 的同主版本运行时就跳过安装。
- 在线包缺少所需版本时从微软下载 Windows x64 .NET 10 Desktop Runtime。离线包用 `ExtractTemporaryFile` 提取内置的原版安装程序。两条路径执行前都核对 `RuntimeSha256`。
- 离线包展示微软许可，并安装许可和第三方声明到 `{app}\licenses\dotnet`。静默部署须事先阅读并接受许可，传 `/AcceptDotNetLicense=1`。自动更新使用在线包。
- 运行时安装接受退出码 0 和 3010，保留已有版本。准备或安装失败时，已有较旧正式版 10.x 可以继续，交互安装会提示，静默时不弹窗。没有可用的 10.x 时拦住安装，允许重试。
- 运行时低于 `FenceManager.MinimumRuntime` 时，程序按 `RuntimeNoticeDate` 每天最多提示一次。点击通知经资源管理器用默认浏览器下载。
- 升级运行时时同步核对 `RuntimeVersion`、`RuntimeSha256`、许可归档的 `NoticesSha512` 及 `FenceManager` 中的 `MinimumRuntime` 和 `RuntimeDownloadUrl`。构建缓存的下载与校验见开发环境文档。
- 装到一半失败时，Inno 不还原已经换掉的文件。[KeepOldVersion.iss](../../installer/KeepOldVersion.iss) 在动手前检查占用和空间、给旧版留底，失败后换回来，Rust 版的脚本也包含它。留底和换上的新文件都要先写进磁盘，新文件要在启动程序以前写。旧文件自己坏了不能挡住安装。脚本里的弹窗用 `TellOnTop`，放在所有普通窗口上面又不抢键盘，不直接用 Inno 的 `MsgBox`。规则见[两版约定](requirements/20270101-rust-release/contract.md#装到一半失败)。
- 安装和卸载前先让运行中的实例正常退出。卸载会注销扩展包、清理证书和开机自启，并询问是否删除配置。默认及静默卸载都保留配置。
- 静默的自动更新和换版本在程序退出以后，不论停在哪一步（`DeinitializeSetup` 里 `ProgramClosed` 还是真），都以原用户身份重新打开安装目录里的程序，带 `--install-failed`，程序据此通知没有装成。
- 升级会覆盖 `Components\Everything\Everything.exe`，本机文件搜索必需的索引服务 `Everything (PartitaSearch)` 开着时文件被占用，Restart Manager 停不掉它（1.23.0 手动安装停在「关闭应用程序」页）。`PrepareToInstall` 在 Restart Manager 检查之前核对服务 `ImagePath` 指向本安装目录且带 `-svc`，经服务控制管理器停止并等服务进程退出，最多约 30 秒。停不下来时中止安装并提示。装完或中途退出时，重新启动安装前在运行的服务。上次没有装完，或者原来的 `Everything.exe` 坏了时，服务停着不是用户要停，登记为自动启动的也启动，停用的和手动的不动。用户自己的 Everything 和其他实例不受影响。

### 客户端如何选源

[Updater.cs](../../src/MyDesktop/Services/Updater.cs) 的 `FetchLatestAsync` 同时服务手动检查和后台检查。旧版沿用 GitHub，1.21.0 起由构建参数决定是否启用 OSS。

1. 构建脚本从 `-DownloadBase` 或 `PARTITA_DOWNLOAD_BASE` 取得公开 HTTPS 基址，通过 MSBuild 的 `PartitaDownloadBase` 写入程序集元数据。客户端读取 `MirrorBase`，无需本机发布环境或凭据。
2. 有基址时，`FetchMirrorAsync` 优先 GET `<基址>/releases/latest.json`，请求要求重新验证缓存，服务端对象设置 `Cache-Control: no-store`。超时为 6 秒，响应上限为 512 KiB。
3. 清单通过验签后，用版本号推导在线包文件名和同版 GitHub 备用地址。清单没有可自由指定的下载 URL。中文版从清单日志中截取当前版本之后的各版更新，英文界面保留打开中文发行说明的按钮。
4. 未嵌入基址或清单读取、解析、验证失败时调用 `FetchGitHubAsync`。清单版本低于本机时也回退。有效清单与本机同版时直接返回已是最新版，即使手动检查也不再查询 GitHub。
5. 这意味着 GitHub 发布后若清单仍停在旧版，装着该版的用户可能收不到新版本提示。发布验收必须单独查清单，不能只看 GitHub 和官网。

### 更新清单的签名约定

发布脚本的 `New-UpdateManifest` 写出 `artifacts/releases/X.Y.Z/update-manifest.json`，上传到 OSS 时使用 `releases/latest.json`。
`Get-ManifestPayload` 和客户端 `FetchMirrorAsync` 必须保持一致。清单包含五个字段。

| 字段 | 含义 |
| --- | --- |
| `version` | 三段版本号 `X.Y.Z`，不带 `v` |
| `size` | 签名在线包的字节数，正整数 |
| `sha256` | 签名在线包的 SHA-256，发布脚本输出 64 位小写十六进制 |
| `changelog` | 完整的 `docs/CHANGELOG.md`，移除 CR，保留 LF |
| `signature` | 用原发布证书对下列字节签名，结果按 Base64 编码 |

签名输入按以下顺序用 LF 分隔，编码为 UTF-8。最后一项保留日志自身的结尾，不额外追加换行。签名算法为 RSA PKCS#1 v1.5 与 SHA-256，公钥来自嵌入的 `installer/MyDesktop.cer`。

```text
Partita/updates/v1
<version>
<size>
<sha256>
<changelog>
```

签名覆盖字段值，不依赖 JSON 属性顺序和排版。只有通过校验的签名清单才能提供镜像更新。同版清单的内容冲突或版本倒退会阻止发布脚本覆盖它。

### GitHub 回退、下载与安装

- `FetchLatestFromPageAsync` 先通过 `/releases/latest` 的 HEAD 跳转取得标签，再按 `InstallerPrefixes` 优先检查 `Partita-Setup-`，找不到时检查 `MyDesktop-Setup-`（读 1.17.0 及以前的发行版仍要用到）。文件名带对应版本。
- 页面路径失败时调用 `FetchLatestFromApiAsync`。中文说明缺失或手动检查时页面版本不比本机新，也尝试 API 补查。两个有效结果取较高版本，补查失败仍可用页面结果。
- 页面路径的发行说明来自标签下的 `docs/CHANGELOG.md`。API 路径读取 Release 正文的「本版更新」，必要时补取历次发行版。`FormatNotes` 对每个版本取前 12 个非空行。
- `PrepareInstallerAsync` 先复核临时目录 `MyDesktop-Update` 中的缓存。无有效缓存时写入 `.part`，验证接收长度后移到目标文件。等待响应头及单次读取分别按来源限时，OSS 为 15 秒，GitHub 为 60 秒。
- `VerifyInstaller` 总是核对大小、产品版本和发布者签名。来自签名清单的包还要核对 SHA-256。GitHub API 返回 `sha256:` 摘要时同样核对，单独从页面取得的版本可能没有摘要。
- OSS 下载失败、超时或校验不通过时，改从 GitHub 下载一次，沿用用户已确认的版本、清单大小和摘要。用户主动取消时停止下载并清理临时文件，不触发回退。
- `WinVerifyTrust` 检查签名完整性，不联网检查吊销。仅接受成功或自签根不受信任的结果，并要求签名者指纹匹配内置证书。最终校验失败不启动安装。
- 通过校验后以 `/VERYSILENT /SUPPRESSMSGBOXES /NORESTART /autoupdate=1` 启动安装（`Services/InstallerRun`），并等它的退出码。安装包以普通权限启动、自己再请求管理员权限，用户点「否」时是**退出码 2**，不是启动失败，这时回到可更新状态，再次点击仍要校验缓存。安装程序结束而本程序还在运行，其他退出码都按没有装成处理。
- 只认经典版：版本号的主版本必须是 1，安装包的产品名称必须是 `Partita`。Rust 版的安装包放错了地方也装不上。
- 安装完成后以原用户身份重启。程序发现版本高于 `LastRunVersion` 时提示一次已更新，手动覆盖安装也一样。`LastRunVersion` 是 Rust 版的版本号时，说明刚换回来，只提示「已换回经典版」（`FenceManager.CompareLastRun`）。

### 换成 Rust 版

「关于」页的「换成 Rust 版…」由 [EditionSwitch.cs](../../src/MyDesktop/Services/EditionSwitch.cs) 处理。两个版本的安装包装在同一个位置，同时只有一个。清单、文件名、步骤、参数和备份的格式见[两版约定](requirements/20270101-rust-release/contract.md)，改之前先改约定。

- 顺序固定：取清单、用户同意、下载并核对 Rust 版、备好和自己同一版本的经典版安装包、整套备份、启动安装程序。前面任何一步没成，都不会启动安装程序。
- Rust 版还没有发布（明确回答 404 或 403）、被召回、连不上、没有通过核对，分别有说明，都留在经典版。
- 启动之前再核对一次安装包，并占住文件直到安装程序结束，别的程序换不掉它。
- 整套备份在 `Services/SwitchBackup`，放在 `backups\<时间>-Switch\`，先写成 `.partial`、读回核对后才改名。设置「备份」页列出它们，可以恢复换版本前的设置。没有换成就删掉刚写的那份。
- 更新、换版本和试用同一时间只进行一个。
- 后台测试：`pwsh -NoProfile -File tests/EditionSwitch/Test-EditionSwitch.ps1`，下载来源和安装程序都是替身，窗口在非输入桌面上，不会真的安装。

### 试用 Rust 版

[RustTrial.cs](../../src/MyDesktop/Services/RustTrial.cs) 下载并打开用 Rust 重写的预览版，和自动更新是两回事：只在用户点「关于」页的「先试用…」时联网，不安装，也不改正式版的配置。

- 清单和程序都用安装包的证书签名，位置先 OSS 后 GitHub 的固定预发布 `rust-preview`。清单的签名开头和更新清单不同，不能互相冒充。
- 退出正式版以前，先让预览版自查能不能在这台电脑上运行。没通过就什么都不改。
- 预览版结束或崩溃后，由它的桌面助手用 `--trial-ended` 打开正式版。正式版启动时总是先让正在运行的预览版退出（`RustTrial.EndRunning`），要在占住单实例互斥体以后做，否则桌面助手会再开一个正式版。
- 参数、环境和退出的约定见[方案](requirements/20261231-rust-trial/README.md)，和 Rust 版的 `src/trial.rs` 要一起改。

### 检查时机与界面状态

- `FenceManager` 为普通免费版启动定时检查，`--data` 测试实例不自动检查。启用自动检查时启动约一分钟后检查一次，此后每小时判断距上次检查是否已满一天。
- `Updater` 持有状态和下载任务，在界面线程发 `StateChanged`。`SettingsWindow.RenderUpdate` 在「关于」页显示空闲、检查中、已是最新、发现新版本、下载中、校验中、安装中或失败状态。
- 空闲时显示上次检查时间，离开检查状态时关闭不定进度条。更新内容沿用 `MessageDialog.FillMessage` 排版并限高滚动。关闭设置窗口只退订，下载继续，后续失败时通过通知区提示。
- 后台检查尊重跳过版本的选择。发现新版由 `FenceManager.ShowNotification` 提示。点击通知（`NIN_BALLOONUSERCLICK`）或托盘「检查更新…」都会通过 `FenceManager.ShowUpdateInSettings` 打开「关于」页并手动复查。
- 手动检查忽略跳过标记。连点合并为一次，遇后台检查时等它完成后再查。对后台结果点击「立即更新」也会先复查，版本变化时先显示新说明，等用户再次确认。

## 商店版（赞助版）

- 赞助版曾通过 Microsoft Store 分发，2026-12-16 停售，已购买的用户仍可使用和重新下载。主包清单为 `installer/Store/AppxManifest.xml`。`Build-StorePackage.ps1` 自带运行时，使用 makepri 和 makeappx。旁加载测试包由本机签名，`-Store` 上传包由商店签名。
- `Core/StoreEdition` 依靠 `GetCurrentPackageFullName` 识别商店主包。免费版的右键菜单服务进程也有包身份，需要排除 `MyDesktop.DesktopMenu`。
- 商店版由 Microsoft Store 更新，不启动免费版的 `Updater`，不通过 OSS 或 GitHub 检查更新。托盘移除「检查更新…」，「关于」页显示「由 Microsoft Store 自动更新」。
- 免费版原来在设置窗口导航栏底部和托盘菜单有「支持作者」入口，打开赞助版的商店页。商店停售后移除，2026-12 改成打开爱发电的商品页后加回，见下面的「爱发电赞助版（激活码）」。
- 右键菜单和 `fileExplorerContextMenus` 直接写在商店主包清单里，不注册免费版的扩展包或右键菜单注册表项。
- 清单关着文件和注册表的写入虚拟化（`desktop6:FileSystemWriteVirtualization`、`RegistryWriteVirtualization` 设为 disabled，要受限功能 `unvirtualizedResources`）：分区里的文件用的右键菜单和「属性」对话框在本进程里运行，开着虚拟化时它们写的 HKCU、AppData 进了包私有的注册表和目录，包外不生效（2026-12-07 实测：Start11 的「固定到 Start11」、「兼容性」页的「以管理员身份运行」都不生效；在包里注册的注册表变更通知也收不到包外的改动）。2026-12-07 第一次申请按 10.6.3 没批，1.17、1.18 开着虚拟化上架；第二次申请（1.18.1）2026-12-16 仍按 10.6.3 没批，商店版随即停售，赞助改用爱发电。双击和右键菜单启动的程序没有包身份，在包外运行，开不开虚拟化都不受影响。
- 配置与日志和免费版共用 `%APPDATA%\MyDesktop`，卸载商店版不删（`StoreEdition.ChooseDataDir`）。1.17、1.18 开着虚拟化时，包内新建的目录整个落到包的私有目录 `LocalCache\Roaming`，包外按原路径找不到，所以那时没装过免费版的放在包的 `LocalState`；`LocalState` 里已有配置的一直用它，不搬文件，卸载商店版时随包删除。应用装在别的盘时，包的数据目录是通到 `X:\WpSystem` 的联接，在那里 `File.Replace` 合并权限会报「参数错误」，所以 `SettingsStore.Save` 替换时忽略元数据错误。单实例互斥体按 `%APPDATA%\MyDesktop` 命名（`--data` 时按指定目录），两个版本互相认得。两个版本不能同时装：启动时（占互斥体之前）发现免费版的卸载项就提示卸载，经资源管理器打开它的卸载程序，本次不启动（`StoreEdition.EnsureFreeEditionRemoved`）。
- 开机自启（`AutoStart`，Max 2026-12-06 实测后定为方案 B）：和免费版一样用计划任务跳板，任务名 `MyDesktop 赞助版开机启动（用户名）`（不能以免费版卸载时按前缀删除的「MyDesktop 开机启动」开头），经应用别名 `%LOCALAPPDATA%\Microsoft\WindowsApps\MyDesktop.exe` 启动（安装目录带版本号，商店更新后会变），开关记在包的 LocalState（`autostart.txt`），记着开启、任务却没了时启动时重建。第一次运行怎么定（商店政策 10.2.8 要求改 Windows 设置让用户知情，Max 2026-12-06 定）：检测到免费版时先记下它开没开（计划任务启用，或 Run 项在且没被禁用；`AutoStart.RememberFreeEdition`），卸载免费版后照搬；没见过免费版的默认开启，欢迎语里说一句怎么关，已有配置不出欢迎语的改在通知区提示。实测开机后约 25 秒接管完成（登录后约 1 秒跳板就跑起来）。卸载商店版时任务会残留，之后每次登录悄悄失败（`0x80070002`，不弹窗）。
- 备用方案 A：清单里的启动任务（`desktop:StartupTask`，`uap10:Parameters="--autostart"`），`Build-StorePackage.ps1 -AutoStart StartupTask` 打的包才保留，程序发现包里声明了它就改用它，经 WinRT 的 StartupTask 开关（`Core/PackagedStartupTask`，按虚表直接调用，不引入 C#/WinRT 投影）。卸载干净，但资源管理器把它排在所有 Run 项之后启动（Shell-Core 事件 62408），实测约 50 秒才接管；用户在任务管理器里禁用后程序开不了（`DisabledByUser`）。上架审核不接受计划任务时改用它。

## 爱发电赞助版（激活码）

商店停售后，赞助版改在爱发电电铺卖一次性商品，买家用私信里的激活码在免费版里解锁，程序还是同一个。方案和上线步骤见 [需求方案](requirements/20261221-爱发电解锁/README.md)。

- 激活码由 Max 本机的 `tools/New-SponsorCodes.ps1` 用 ECDSA P-256 私钥离线签发，私钥加口令存在发布机上，不进仓库。码里带格式版本、密钥编号、批次和序号，二进制 70 字节，用 Crockford Base32 编成 112 个字符，显示为 `PARTITA-` 加每 8 个一组，共 133 个字符。字母表、签名前缀和字节布局是持久格式，已发出的码依赖它们。
- 程序只内置公钥（`Assets/sponsor-keys.txt`，嵌入资源），`Core/SponsorCode` 离线验签，不联网、不绑设备、不限次数。验签顺序：容错读码、解码、检查格式版本和非零的批次序号、按密钥编号验签，最后查拉黑名单。
- 容错读码（`SponsorCodeVerifier.Normalize`）：NFKC 规范化、去零宽字符、转大写；空白、换行、`-`、`_`、`.` 是分隔符，O 当 0，I、L 当 1。私信里的说明文字也带 `PARTITA`，所以逐个前缀尝试，取第一个读得出完整码的；读满 112 个后隔着分隔符的内容不算码（两个码分行粘贴时取第一个），紧跟着的字母数字报「多余的字符」。
- 拉黑名单 `Assets/sponsor-revoked.txt` 也是嵌入资源，按「批次/序号」「批次/起-止」「批次/*」「key 编号」停用公开传播的码，只对升级后的程序生效。格式不对的行记日志后跳过，测试要求仓库里的名单每行都有效。
- 激活结果存在数据目录的 `sponsor-license.json`（`format`、`code`、`activatedAt`），不进 `settings.json`，恢复备份或导入配置都不影响它。文件里存的是码本身，每次启动第一次用到时重新验签、查名单，不缓存「已激活」标记；验不过按未激活处理，文件保留。写入同 `SettingsStore.Save`：临时文件刷盘后替换。
- `Core/Sponsor.IsActive`：商店版或激活过就算赞助版。赞助版「关于」页把普通卡片换成 `Views/SponsorCard`，激活码激活的在右下角显示赞助编号（批次-序号）；不是赞助版时「关于」页显示激活卡片，导航栏底部和托盘菜单显示「支持作者」，和激活卡片的「购买赞助版」一样直接打开爱发电的商品页。网址只写在 `Sponsor.PageUrl`，发布后的旧版本改不了，所以商品上架后不能删除重建，网址变了要发新版。在设置窗口里激活成功后，`SponsorLicense.Changed` 让窗口收起输入框、换上赞助版卡片并播放动效。
- 赞助版卡片分三层：`SponsorCardFace` 画卡面和投影，`SponsorCardScore` 画谱线、音符和扫光，`SponsorCard.xaml` 放文字。投影按高斯模糊的公式直接算成位图，大小或深浅色变了才重算，不用 `BlurEffect`（动效播放时会跟着逐帧重算）。动效只推动 `Played`（播到第几秒）和 `Sweep`（扫光走到哪）两个属性，默认值就是播完的样子，播完撤掉动画；所以任何一刻都能离屏画出来，测试和官网演示片段都靠它。左上角文字和感谢语占到哪里由 `HeaderCorner`、`TitleCorner` 告诉纹样，纹样据此变窄、放平。卡片比设计稿宽时右边一段不变，谱线和音符往左延伸到铺满，样子只由到右边的距离决定，拉窗口时不会跳。改布局后先跑下面的离线测试（会检查有没有压到文字）。
- 正式包要求 `sponsor-keys.txt` 里有 k1、k2（`Build-Installer.ps1` 检查），测试包可以没有，这时任何码都验不过。
- 离线测试：`pwsh -NoProfile -File tests/SponsorCodes/Test-SponsorCodes.ps1`，在临时目录生成测试密钥和测试码，在非输入桌面上跑验签、容错、名单、激活文件、激活卡片和赞助版卡片，截图在 `artifacts/sponsor-codes`，结束时删除临时目录。加 `-ClipFrames` 另外逐帧画出官网的演示片段。
