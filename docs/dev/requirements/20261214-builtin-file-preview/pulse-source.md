# Pulse 文件速览源码研究

[返回格律内置文件预览方案](README.md) · [大型需求索引](../README.md)

研究日期为 2026-12-14。本页按一次空格操作的执行顺序组织。每节前半部分记录上游事实，后半部分说明格律采用或舍弃的理由。

## 一、证据范围

- 以用户环境中的 1.0.62 对应的 [GitHub 发布页][release]、[源码树][tag] 为准，标签指向 `edaa34117f76188801e9a90c741924fea31804e3`。发布说明标注“内测版”。
- 另对照当次可见的[主线快照][main] `991a6cee75b71bb46c000893811fe12d94dc4b56`。例如主线增加了[胶片条折叠操作][film]和[压缩包网格封面处理][cover]。它们只作演进参考。
- 研究对象为文件列表和桌面的独立速览。侧边栏、缩略图网格和独立窗口会共享部分解码设施，各自的限制不能直接互换。以下为源码阅读，未编译 Pulse 或实测其性能。
- 此前针对 [格律 #40][issue] 的隔离测试验证过旧插件路径。那条路径由外部宿主显示浮层，结果不能证明格律内置窗口的可用性、焦点或性能。新方案无此运行时依赖。

## 二、从按键到目标文件

### 1. 先确定用户正在看的列表

[项目快照][item]筛掉不适用对象，复制路径、属性等数据。[选区与开关][toggle]用 `PaneViewModel.ViewIndex` 把源索引转换成显示位置，形成“第几项／共几项”。可见状态下有关闭分支，并考虑临时固定。
[显示与换项][move]带入来源图标矩形、图库信息，换项时把显示索引转回源索引，再移动焦点和滚动可见区。[边界算法][nav]对无变化的目标返回哨兵值，避免重复打开首尾项。
[选择跟随][follow]将被动选中变化延后约 120 毫秒，避免原选区不断把预览内的导航拉回。显式空格和左右键无需承受这段延迟。

**格律取舍**　来源必须包含窗口、标签、当前文件夹和筛选后的顺序。用户按空格后，智能分区的下一项只能来自筛选结果。首版只移动预览游标，关闭后不改变原多选、焦点图标或滚动位置。

### 2. 同一条路径也可能属于两次请求

[桌面会话][session]区分主动预览和被动悬停。主动请求优先，取消会更新代次。[桌面桥接][bridge]读取元数据前检查前台归属，限定并发，回报时按代次筛选结果。
[内容变更处理][watch]检查大小、修改时间等，并处理当前项目消失。格律已有列表刷新和文件监视机制，应以现有来源更新为主，避免监视整棵目录树。

**格律取舍**　取 A、B、再取 A 时，第一次 A 的结果仍然过期。复核会话、请求序号、来源版本和文件身份，不能只比较路径。先不做悬停和跟随鼠标，也不接 Pulse 的内部桥接协议。

## 三、窗口和焦点

### 3. 把打开、换项、关闭拆开

[打开][show]会截断尚未结束的关闭动作、推进代次并清理旧状态。[换项][update]在同一窗口内更换内容，清理上一项的播放、尺寸等状态。[关闭][close]停止工作并释放预览资源。
有归属窗口的速览只在自身仍处于前台时尝试恢复焦点，独立弹窗另有判断。关闭动画结束时也要避免第二次抢焦点。[激活消息][active]还会处理查找框等内部交互。
[按键分支][key]里内嵌、底部工具栏、查找、全屏、媒体和普通预览对空格或 Esc 的处理不同。不能只抄一个按键判断。

**格律取舍**　首版仅一个独立浮层，空格和 Esc 始终可关。先不引入内嵌、固定、全屏、可编辑搜索框和播放状态。切应用后不追抢前台。[Windows 前台授权规则][foreground]也明确调用可能失败。

### 4. 显示器、尺寸和晚到的结果

[尺寸计算][size]输入工作区、中心点、DPI、媒体尺寸和工具栏高度，适应内容模式的上限为工作区的 90%。[视口变换][viewport]把缩放和拖拽放在统一坐标系内。
[异步尺寸探测][probe]使用一个工作线程和一个可替换的等待请求，取消不等待慢 I/O，回报带代次和路径。[异步尺寸测试][probe-test]专门覆盖旧图头晚到的情形。

**格律取舍**　格律用 WPF，工作区以物理像素取得后在窗口边界换算为 DIP。先用稳定的窗口尺寸，切图只重算内容视口。跨屏后以新 DPI 请求合适的图像，旧结果不得移动用户已经拖过的窗口。

## 四、解码和进程边界

### 5. 控制器决定读什么，解析器只产出数据

[宿主入口][host]通过管道接收请求，检查消息再分派。[协议][protocol]区分请求及内容类型、请求号、代次、帧和目标像素。静图请求长边最高 4096，GIF 另限 512，按 128 像素分档。
[调度端][spawn]负责启动宿主。[回包检查][validate]在使用内容前核对消息标识、请求对应关系和尺寸。[超时规则][timeout]对普通轻量类型给 2.5 秒，其他常见重型类型给 8 秒，大 PNG 等有例外。
[解码预算][memory]对内存估算考虑溢出和可用额度。[并发预算][slots]按全局及键限制任务。[网格缓存][grid]的默认值有特定用途，不能直接当成独立窗口的进程总内存上限。

**格律取舍**　先使用同一可执行程序的无界面工作模式，沿用单项目分发。主进程只接收受限的像素、文本和条目，不接收可执行命令。高风险解码超时可以回收子进程。单独进程提供故障隔离，权限边界另行验证。

### 6. 路由有顺序，结果有完整性

[路由约定][route]区分已生成、失败和可以交给后续解析器。[实际路由表][table]先处理设备、云缓存、目录、快捷方式，之后才是图像、扩展、PDF、压缩包、结构化数据、媒体、Shell、文本或十六进制等。
[完整性模型][integrity]把加载中、完整、部分、不支持、失败和未知分开，另有原因、单位和计数。完整的单页不代表文档已全部呈现，总量未知也不能当作空文件。

**格律取舍**　先判权限及可读范围，再选解析器。拒读、占位、损坏等结果要终止该次读取，不能借“尝试下一种格式”绕开。使用不同文案区分“空目录”“只显示前 200 项”“无法访问”。

## 五、具体格式与降级

### 7. 云端文件先判断是否会被下载

[占位判断][placeholder]对离线、打开时召回、读取时召回的项目拒读，固定到本地但数据尚未到达也不例外。[云端测试][cloud-test]用本地对照样本验证图片、文本、属性和文件夹等请求。
[Windows 属性文档][attributes]指出 `RECALL_ON_OPEN` 只出现在目录枚举类中，`RECALL_ON_DATA_ACCESS` 对目录也有意义。只在打开后检查一次 `File.GetAttributes` 已经太晚。

**格律取舍**　能拿到枚举属性就随选区保留。不了解状态的重解析点、同步目录和远程路径首版只展示已知信息。预览不得为了取得缩略图或补全属性绕过这个限制。真机再验证有没有额外下载。

### 8. 静态图片

[WIC 读取][image]取得指定帧并检查方向。源图与展示坐标不一定同向，[缩放计算][scale]对需要转置的方向交换尺寸，按解码器实际能力选择缩小路径，同时检查临时缓冲区的大小。

**格律取舍**　在工作进程内先读头，使用白名单格式，先限制源图消耗，再按窗口物理尺寸解码，最后应用旋转和镜像。即使设置了目标宽度，也须防备某些解码器在内部展开完整原图。[WPF 图像性能建议][wpf]支持按目标尺寸解码。

### 9. 文本

[读取前缀][prefix]允许其他程序继续写入、重命名和删除文件。[文本探测][text]对已知文本先读 32 KiB，对未知类型先查看 256 字节，疑似二进制可走十六进制显示。[字符截断][cut]另限 12000 个字符并处理代理对。

**格律取舍**　首版聚焦只读正文。先识别 BOM，再判断二进制与编码，避免误拒 UTF-16 的零字节。大小上限同时约束字节、字符和单行，截断要让用户知道。尚未确认的编码或二进制只显示文件信息。

### 10. 文件夹、压缩包与文档

[目录预算][folder]分别限制扫描量、深度和展示量，并标记不应进入的目录。[输出处理][partial]区分扫描未完成与展示截断。[目录测试][dir-test]把打开根目录的耗时也纳入预算。
[压缩包实现][archive]对 ZIP 读取中央目录，识别[加密标志][encrypted]。格律可先做目录清单。
特别注意 .NET 10 的 [ZipArchive.Entries][zip] 在返回集合前调用 `EnsureCentralDirectoryRead`，[内部实现][zip-read]会读取中央目录。仅对返回值取前 200 项并不能限制解析成本。
[PDF 页视图][pages]按视口请求页，页码作为帧索引，结合[缩略预览][tiles]和[PDFium 栅格化][raster]避免一次生成整本书。[系统预览处理器宿主][shell]还需要管理异步创建、撤销和过期窗口。

**格律取舍**　首版目录只列直接子项。ZIP、PDF 分别做独立试验，优先评估 [Windows.Data.Pdf][pdf]，再决定是否接受额外依赖。暂不加载任意 [Shell 预览处理器][handlers]，也不启动 Office 或网页脚本。

## 六、从上游测试反推格律的验收用例

| 上游依据 | 在格律中构造的情况 | 判定依据 |
| --- | --- | --- |
| [首尾换项][nav-test]、[图库过滤][gallery] | 智能分区过滤后，停在最后一项连按右方向键 | 游标不变，不刷新，不取筛选外的文件 |
| [迟到的尺寸][probe-test] | 慢 A → 快 B → 同名新 A，随后立即关闭 | 旧内容、错误、窗口大小和焦点均不回写 |
| [目录预算][dir-test] | 空目录、拒绝访问、超时、超长名称、联接环 | 文字与真实状态相符，联接不递归 |
| [云端样本][cloud-test] | 占位图片、占位子目录和已下载普通图片 | 前两者不发正文请求，普通图片能显示 |
| [内容边界][data-test] | 只有低清缩略图、GIF 多帧、超大源图 | 显示范围准确，不宣称完整原图或完整动画 |
| [文字版本判断][revision] | 文本切换后旧布局或旧搜索结果迟到 | 只接受当前修订。首版不引入全文搜索 |

## 七、复用边界

[Pulse 仓库声明][license]给源码使用 Apache-2.0，第三方组件各自授权。[条款第 2、4、6 节][apache]允许按许可复制、修改和分发，同时规定再分发条件和商标边界。收费本身不排除使用该许可。
本方案在免费版和赞助版都建议自行实现，不复制上游代码、图标、界面素材、解码库、测试样本或协议。文档中保留研究来源。
若后续决定直接纳入或改编代码，需逐文件查来源与依赖，附许可全文，标明改动，按条款保留适用声明及上游提供的相关 NOTICE，并分别核对两种发行包。不要宣称上游背书。

[release]: https://github.com/jimmgreen/pulse/releases/tag/v1.0.62
[tag]: https://github.com/jimmgreen/pulse/tree/edaa34117f76188801e9a90c741924fea31804e3
[main]: https://github.com/jimmgreen/pulse/tree/991a6cee75b71bb46c000893811fe12d94dc4b56
[issue]: https://github.com/mizepeng/partita/issues/40
[foreground]: https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-setforegroundwindow
[attributes]: https://learn.microsoft.com/en-us/windows/win32/fileio/file-attribute-constants
[wpf]: https://learn.microsoft.com/en-us/dotnet/desktop/wpf/advanced/optimizing-performance-2d-graphics-and-imaging
[zip]: https://github.com/dotnet/runtime/blob/v10.0.0/src/libraries/System.IO.Compression/src/System/IO/Compression/ZipArchive.cs#L211-L223
[zip-read]: https://github.com/dotnet/runtime/blob/v10.0.0/src/libraries/System.IO.Compression/src/System/IO/Compression/ZipArchive.cs#L438-L536
[pdf]: https://learn.microsoft.com/en-us/uwp/api/windows.data.pdf.pdfdocument
[handlers]: https://learn.microsoft.com/en-us/windows/win32/shell/preview-handlers
[license]: https://github.com/jimmgreen/pulse/blob/v1.0.62/README.md#L182-L184
[apache]: https://www.apache.org/licenses/LICENSE-2.0.txt
[item]: https://github.com/jimmgreen/pulse/blob/v1.0.62/src/app/app_commands.cpp#L6382-L6400
[toggle]: https://github.com/jimmgreen/pulse/blob/v1.0.62/src/app/app_commands.cpp#L6467-L6493
[move]: https://github.com/jimmgreen/pulse/blob/v1.0.62/src/app/app_commands.cpp#L6515-L6559
[nav]: https://github.com/jimmgreen/pulse/blob/v1.0.62/src/app/quick_preview_navigation.h#L5-L19
[follow]: https://github.com/jimmgreen/pulse/blob/v1.0.62/src/app/preview_selection_follow.h#L7-L17
[session]: https://github.com/jimmgreen/pulse/blob/v1.0.62/src/app/desktop_preview_session.h#L6-L30
[bridge]: https://github.com/jimmgreen/pulse/blob/v1.0.62/src/app/desktop_preview_bridge.cpp#L77-L124
[watch]: https://github.com/jimmgreen/pulse/blob/v1.0.62/src/app/app_commands.cpp#L6596-L6643
[show]: https://github.com/jimmgreen/pulse/blob/v1.0.62/src/ui/quick_preview_window.cpp#L520-L566
[update]: https://github.com/jimmgreen/pulse/blob/v1.0.62/src/ui/quick_preview_window.cpp#L692-L742
[close]: https://github.com/jimmgreen/pulse/blob/v1.0.62/src/ui/quick_preview_window.cpp#L753-L801
[active]: https://github.com/jimmgreen/pulse/blob/v1.0.62/src/ui/quick_preview_window.cpp#L4508-L4532
[key]: https://github.com/jimmgreen/pulse/blob/v1.0.62/src/ui/quick_preview_window.cpp#L4280-L4363
[size]: https://github.com/jimmgreen/pulse/blob/v1.0.62/src/ui/quick_preview_sizing.h#L17-L56
[viewport]: https://github.com/jimmgreen/pulse/blob/v1.0.62/src/ui/preview_viewport.h#L8-L51
[probe]: https://github.com/jimmgreen/pulse/blob/v1.0.62/src/ui/quick_preview_size_probe.h#L14-L86
[probe-test]: https://github.com/jimmgreen/pulse/blob/v1.0.62/src/bench/preview_async_size_test.cpp#L34-L51
[host]: https://github.com/jimmgreen/pulse/blob/v1.0.62/src/preview_host/main.cpp#L55-L82
[protocol]: https://github.com/jimmgreen/pulse/blob/v1.0.62/src/ipc/preview_protocol.h#L75-L120
[spawn]: https://github.com/jimmgreen/pulse/blob/v1.0.62/src/ui/thumbnail_cache.cpp#L1440-L1453
[validate]: https://github.com/jimmgreen/pulse/blob/v1.0.62/src/ui/thumbnail_cache.cpp#L2669-L2690
[timeout]: https://github.com/jimmgreen/pulse/blob/v1.0.62/src/ui/thumbnail_cache.cpp#L139-L164
[memory]: https://github.com/jimmgreen/pulse/blob/v1.0.62/src/preview_host/decode_budget.h#L27-L46
[slots]: https://github.com/jimmgreen/pulse/blob/v1.0.62/src/ui/preview_resource_budget.h#L37-L70
[grid]: https://github.com/jimmgreen/pulse/blob/v1.0.62/src/ui/thumbnail_cache.h#L47-L76
[route]: https://github.com/jimmgreen/pulse/blob/v1.0.62/src/preview_host/preview_router.h#L3-L12
[table]: https://github.com/jimmgreen/pulse/blob/v1.0.62/src/preview_host/preview_decoders.cpp#L2722-L2778
[integrity]: https://github.com/jimmgreen/pulse/blob/v1.0.62/src/common/preview_integrity.h#L5-L17
[placeholder]: https://github.com/jimmgreen/pulse/blob/v1.0.62/src/common/file_placeholder.h#L10-L20
[cloud-test]: https://github.com/jimmgreen/pulse/blob/v1.0.62/src/bench/cloud_preview_test.cpp#L162-L190
[image]: https://github.com/jimmgreen/pulse/blob/v1.0.62/src/preview_host/preview_decoders.cpp#L445-L501
[scale]: https://github.com/jimmgreen/pulse/blob/v1.0.62/src/preview_host/preview_decoders.cpp#L579-L625
[prefix]: https://github.com/jimmgreen/pulse/blob/v1.0.62/src/preview_host/preview_decoders.cpp#L172-L204
[text]: https://github.com/jimmgreen/pulse/blob/v1.0.62/src/preview_host/preview_decoders.cpp#L293-L317
[cut]: https://github.com/jimmgreen/pulse/blob/v1.0.62/src/preview_host/preview_decoders.cpp#L260-L266
[folder]: https://github.com/jimmgreen/pulse/blob/v1.0.62/src/preview_host/folder_listing.cpp#L14-L46
[partial]: https://github.com/jimmgreen/pulse/blob/v1.0.62/src/preview_host/folder_listing.cpp#L186-L254
[dir-test]: https://github.com/jimmgreen/pulse/blob/v1.0.62/src/bench/preview_folder_budget_test.cpp#L51-L90
[archive]: https://github.com/jimmgreen/pulse/blob/v1.0.62/src/preview_host/archive_listing.cpp#L22-L46
[encrypted]: https://github.com/jimmgreen/pulse/blob/v1.0.62/src/preview_host/archive_listing.cpp#L159-L166
[pages]: https://github.com/jimmgreen/pulse/blob/v1.0.62/src/ui/quick_preview_pages.cpp#L3-L10
[tiles]: https://github.com/jimmgreen/pulse/blob/v1.0.62/src/ui/quick_preview_pages.cpp#L310-L340
[raster]: https://github.com/jimmgreen/pulse/blob/v1.0.62/src/preview_host/pdf_raster.cpp#L172-L218
[shell]: https://github.com/jimmgreen/pulse/blob/v1.0.62/src/ui/preview_handler_host.cpp#L991-L1110
[nav-test]: https://github.com/jimmgreen/pulse/blob/v1.0.62/src/bench/quick_preview_navigation_test.cpp#L11-L28
[gallery]: https://github.com/jimmgreen/pulse/blob/v1.0.62/src/ui/quick_preview_gallery.cpp#L130-L158
[data-test]: https://github.com/jimmgreen/pulse/blob/v1.0.62/src/bench/preview_data_boundaries_test.cpp#L307-L351
[revision]: https://github.com/jimmgreen/pulse/blob/v1.0.62/src/ui/preview_text_identity.h#L6-L18
[film]: https://github.com/jimmgreen/pulse/blob/991a6cee75b71bb46c000893811fe12d94dc4b56/src/ui/quick_preview_window.cpp#L2109-L2117
[cover]: https://github.com/jimmgreen/pulse/blob/991a6cee75b71bb46c000893811fe12d94dc4b56/src/preview_host/preview_decoders.cpp#L1673-L1686
