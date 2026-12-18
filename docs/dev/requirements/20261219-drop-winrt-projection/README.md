# 去掉 WinRT 全量投影，缩小安装包

[返回需求索引](../README.md) · 2026-12-19

Max 发现免费版在线安装包涨到约 8 MB。1.21.1 的在线包是 2.79 MB，1.22.0 涨到 6.65 MB，1.23.0 是 8.35 MB，1.24.0 是 8.39 MB。1.22.0 为内置预览把目标框架改成 `net10.0-windows10.0.19041.0`，SDK 因此隐式引用 `Microsoft.Windows.SDK.NET.Ref`，单文件 exe 带上了整套 WinRT 投影：`Microsoft.Windows.SDK.NET.dll` 24,877,600 字节，`WinRT.Runtime.dll` 528,944 字节。1.23.0 又加入了内置 Everything 组件，约 1.69 MB，这部分不在本需求范围内。

整个项目只有 `Core/Preview/PreviewDecoder.cs` 用到投影：`Windows.Data.Pdf` 渲染 PDF，`Windows.Graphics.Imaging` 解码图片，`Windows.Storage.Streams` 提供流。`Core/WindowsHello.cs`、`Core/PackagedStartupTask.cs` 和 `Native/GlassCapture.cs` 已经在用手写的 WinRT 调用，不依赖投影。解码只在 `--preview-worker` 工作进程里跑，主进程不加载投影。

## 已定的方向

- 2026-12-19 Max 选定方案 (a)：去掉投影，手写 WinRT 调用。测试构建里加回投影，只用来生成 mp4 测试文件。
- `SupportedOSPlatformVersion`（10.0.10240.0）和 Win10 兼容声明保持现状。
- 安装包只用 `installer/Build-Installer.ps1` 生成并签名。
- 在工作树分支 `claude/zen-cray-7be058` 上开发，起点是 `main` 的 f0fa97e。完成后不合入 `dev`，由管家统一集成。

## 实测体积

方法：在临时副本里改动，按 `Build-Installer.ps1 -Test` 的同一流程打在线包，包括 `dotnet publish` 单文件框架依赖发布、内嵌 Pulse 扩展、Everything 组件、ISCC 编译和签名。三次测量都用主目录已有的同一个 `Partita.PulsePreview.pulse-ext`。现状另用正式的 `Build-Installer.ps1 -Test` 复核，结果同为 8,367,912 字节。

| 方案 | MyDesktop.exe | 在线包 | 比现状 |
| --- | --- | --- | --- |
| 现状 `main` f0fa97e（1.24.0） | 28,141,518 | 8,367,912 | — |
| (a) 不要投影，手写调用（打桩） | 2,723,546 | 4,742,632 | −3,625,280（−43.3%） |
| (a) 实现后，正式脚本 `-Test` | — | 4,748,392 | −3,619,520（−43.3%） |
| (b) CsWinRT 只生成所需类型 | 4,352,152 | 5,142,288 | −3,225,624（−38.5%） |

单位为字节。(a)（打桩）测的是去掉投影、把两个解码函数临时打桩后的体积；实现后用正式脚本打包，只多出 5,760 字节。(b) 是能编译通过的原型，比 (a) 大 0.40 MB：生成的投影代码让 MyDesktop.dll 增加约 1.1 MB，另外还带一个 598,840 字节的 `WinRT.Runtime.dll`。

## 方案对比

### (a) 不要投影，手写 WinRT 调用（推荐）

- 在 csproj 里加 `<IncludeWindowsSDKRefFrameworkReferences>false</IncludeWindowsSDKRefFrameworkReferences>`。TFM 仍是 `net10.0-windows10.0.19041.0`，`SupportedOSPlatformVersion` 不变。直接退回 `net10.0-windows` 会报 NETSDK1135：SupportedOSPlatformVersion 10.0.10240.0 不能高于 TargetPlatformVersion 7.0。这个属性是 .NET SDK `Microsoft.NET.Windows.targets` 判断是否加投影的开关，只在为空时默认设为 true。
- 新增一个预览专用的 WinRT 调用文件，沿用 `GlassCapture` 的 `delegate* unmanaged[Stdcall]` 写法，用 `RoGetActivationFactory` 和 `RoActivateInstance` 激活类，按虚表序号调用方法。IID 和虚表序号以 Windows SDK 10.0.26100 的 `windows.graphics.imaging.idl`、`windows.data.pdf.idl` 为准。WinRT 的 ABI 发布后不再变化。
  - 图片：`IBitmapDecoderStatics.CreateAsync`（14），`IBitmapFrame` 的宽高、方向宽高（12～15）和 `GetPixelDataTransformedAsync`（17），`IBitmapDecoder.FrameCount`（8），激活 `BitmapTransform` 后设置缩放尺寸，最后用 `IPixelDataProvider.DetachPixelData` 取像素（由 CoTaskMem 分配，取完后释放）。
  - PDF：`IPdfDocumentStatics.LoadFromStreamAsync`（8），`IPdfDocument.GetPage` 和 `PageCount`，`IPdfPage.Size` 和 `RenderWithOptionsToStreamAsync`，激活 `PdfPageRenderOptions` 设置目标宽高，页面用 `IClosable.Close` 关闭。渲染输出写到激活的 `InMemoryRandomAccessStream`，`Seek(0)` 后再交给图片解码。
  - 输入流：用托管类实现 `IStream`，以指针传参、不复制数据，读取已经打开的文件句柄，再经 shcore 的 `CreateRandomAccessStreamOverStream` 转成 `IRandomAccessStream`。原有的安全打开方式保留：不跟随重解析点，不召回离线文件，解码后核对文件长度和修改时间。
  - 异步等待：用托管 CCW 实现完成回调（同时应答 `IAgileObject`），完成时设置 `TaskCompletionSource`，不再像 `WindowsHello` 那样每 50 毫秒轮询，避免连续翻页时增加延迟。需要的回调 IID 有三个 `AsyncOperationCompletedHandler<T>`（T 分别是 BitmapDecoder、PixelDataProvider、PdfDocument）和一个 `AsyncActionCompletedHandler`。出错时按 `IAsyncInfo.ErrorCode` 抛出异常，保留现有的分类：加密的 PDF 是 0x8007052B，还有拒绝访问、文件不存在等。
- 体积：收益最大，exe 从 28.1 MB 降到约 2.7 MB。
- 维护：新增一个文件，约 300～400 行 unsafe 互操作代码，其余代码不变，`PreviewDecoder` 的逻辑和用到的系统组件也都不变。以后要用新的 WinRT API，就得接着手写虚表调用，不能直接调投影。仓库里已有三处同样的写法，`docs/dev/architecture.md` 也记录过这样做的理由：WindowsHello 那次实测，投影要多带 25 MB，调用后工作集多约 9 MB。
- 风险：引用计数漏释放或虚表序号写错，会导致泄漏或崩溃。解码在独立的工作进程里运行，有 7 秒看门狗，出错只影响这一次预览。现有测试中英文各 1272 项，覆盖 PDF 渲染、连续滚动、文字选中和图片解码，可以兜住大部分问题。
- 构建：不新增依赖。`Build-Installer.ps1`、签名、CI（`build.yml` 只做 `dotnet build`）都不用改。
- 测试：`tests/FilePreview/PreviewTests.cs` 用投影的 `Windows.Media.Editing` 和 `StorageFolder` 生成 mp4 夹具，所以 `Test-Preview.ps1` 构建测试入口时要加 `-p:IncludeWindowsSDKRefFrameworkReferences=true`，只在测试构建里把投影加回来。测的仍然是手写调用这条路径，因为产品代码不引用投影类型。
- 附带收益：预览工作进程不再加载 24 MB 的投影程序集。工作集和首次预览延迟在实现后测量。

### (b) 用 CsWinRT 只生成所需的投影

- 改法：同样加 `IncludeWindowsSDKRefFrameworkReferences=false`，再加 `PackageReference Microsoft.Windows.CsWinRT`（原型用的是 2.3.1，本机 NuGet 缓存里已有），用 `CsWinRTIncludes` 只生成要用的类型，`CsWinRTWindowsMetadata` 指向本机 Windows SDK 10.0.26100.0。`PreviewDecoder.cs` 不用改。
- 实测：只写三个命名空间编译不过。WinRT 类型之间互相引用，比如 `PdfDocument.LoadFromFileAsync(IStorageFile)` 会牵出 `Windows.Storage`、`Windows.System.User`、`Windows.Storage.Search`、`FileProperties` 等。按编译错误逐轮补齐，最终需要 131 条类型或命名空间。CsWinRT 还缺一个 `Windows.UI.Color`，要在项目里手写一个同名结构体。`AsRandomAccessStream` 扩展方法要求把整个 `Windows.Storage.Streams` 都写进去。
- 体积：比现状少 3.23 MB，比 (a) 多 0.40 MB。
- 是否算新增依赖：算。CsWinRT 是微软的包，但它是项目里第一个 NuGet 包，这和「没有第三方依赖」的约定冲突。它既是构建时的代码生成器，也会把 `WinRT.Runtime.dll` 打进 exe。
- 构建、打包、签名、CI：`Build-Installer.ps1` 和签名不用改，`WinRT.Runtime.dll` 会一起打进单文件。构建要先从 nuget.org 还原包，构建机和 CI 都要装与 `CsWinRTWindowsMetadata` 对应的 Windows SDK 元数据（`windows-latest` 一般带着，但多了一层耦合）。包要跟着升级。
- 维护：要维护 131 条的包含清单和手写的 Color 补丁。以后加用任何 WinRT API，都要重新补齐引用的类型。
- 测试：测试夹具要用全量投影，和小投影里的同名 `Windows.*` 类型冲突，测试入口编译不过。要么改写夹具，要么在测试构建里继续扩充清单。原型没有通过运行时测试，所以运行时行为没有验证。

### (c) 其他方式

- (c1) 只裁剪投影程序集（ILLink）：`PublishTrimmed` 要求独立部署，框架依赖发布会报 NETSDK1102（已实测）。WPF 也不支持裁剪，会报 NETSDK1168。绕过的办法只有在发布流程里自己调用 ILLink，只裁这一个程序集，这条路没有官方支持，ILLink 版本、COM 和反射相关的告警都要自己处理，`WinRT.Runtime.dll` 也还在，预计体积和 (b) 接近。没有做原型，不推荐。
- (c2) 图片改用 WIC（经 WPF `BitmapDecoder` 或直接调 `IWICImagingFactory`），PDF 仍然手写 WinRT 调用：体积和 (a) 一样，但 EXIF 方向和色彩管理要自己重写，图片显示可能和现在不同，而且 PDF 仍然需要 (a) 的全部基础设施。工作量更大，没有额外收益，不推荐。
- (c3) 把预览解码拆成按需下载的组件：在线包能更小，但多了联网下载、签名校验和版本一致的问题，离线包和首次预览也会受影响，不推荐。

## 推荐

推荐 (a)：在线包减少约 3.6 MB，预计降到 4.74 MB 左右；不新增依赖，构建、打包、签名、CI 都不受影响；PDF 和图片仍然由系统的同一组件解码，行为不变；仓库里已有三处同样的写法。代价是新增几百行互操作代码，靠现有的预览测试和实机预览来验证。

## 实现

- `MyDesktop.csproj` 加 `IncludeWindowsSDKRefFrameworkReferences=false`，TFM 和 `SupportedOSPlatformVersion` 不变。
- 新增 `Core/Preview/PreviewWinRT.cs`：
  - `WinRTInterop`：激活类、按虚表调用、检查 HRESULT、等待异步结果。首次使用时调 `CoIncrementMTAUsage`，让线程池里没有初始化过 COM 的线程也能按隐式 MTA 调用。
  - `WinRTStream`：文件只读流和内存流。
  - `WinRTBitmapDecoder`：图片解码器，读取首帧尺寸和像素。
  - `WinRTPdfDocument`、`WinRTPdfPage`：PDF 文档和页面。
  - `WinRTCompletion`：异步完成回调。
  - `FileReadStream`：在文件句柄上按位置读取的 IStream。
  - 系统组件在 `Dispose` 时释放，流和 PDF 页面先调 `Close`。
- `PreviewDecoder` 中图片和 PDF 的流程、尺寸计算和状态判断都不变，改用上面这些封装。系统组件直接读原文件句柄（只读，持有者负责关闭）。句柄关闭后，如果系统组件还来读，只会得到错误码，不会读到别的文件。
- `tests/FilePreview/Test-Preview.ps1` 构建测试入口时传 `-p:IncludeWindowsSDKRefFrameworkReferences=true`。测试仍用投影的 `MediaComposition` 生成 mp4，产品代码不引用投影类型，所以测到的是手写调用这条路径。
- 文档同步：`architecture.md` 的预览和 Windows Hello 段落，内置预览方案里关于投影的说明，`WindowsHello.cs` 的注释。

## 验证

- `dotnet build`：0 个错误，只有主线原有的 CS9107、CS4014 警告。`tools/Check-I18n.ps1` 通过。
- `tests/FilePreview/Test-Preview.ps1`：中文和英文各 PASS 1272，和现状一样多。
- 同一套测试的耗时（单次运行，现状 → 新版，中文/英文）：长 PDF 版面 189/310 → 57/52 ms，末页 175/206 → 48/50 ms；冷启动工作进程的首张图片 136/134 → 80/87 ms；其余单项基本相同。
- `Test-Preview.ps1 -Measure`（每项 30 次，4000×3000 的 JPEG 缩到 1600 宽）：每次新开工作进程 p50 184 → 139 ms，p95 203 → 143 ms；复用工作进程 p50 20 → 15 ms。文本预览不经过 WinRT，冷启动 p50 都是 109 ms。
- `installer/Build-Installer.ps1 -Test`：在线包 4,748,392 字节，签名有效，证书 6C9E104E…；`MyDesktop.dll` 不再引用 `Microsoft.Windows.SDK.NET` 和 `WinRT.Runtime`。

## 打包环境

本机的 PowerShell 7.6.9 在 `%USERPROFILE%\.cache\codex-runtimes\codex-primary-runtime\dependencies\native\powershell\pwsh.exe`，不在 PATH 里。打包前只在当前进程里把这个目录加到 PATH 最前面，再运行 `installer/Build-Installer.ps1 -Test`。

- 实机：12-19 在正式实例未运行时，用单文件发布的测试程序加 `--data` 启动独立实例，Max 实测 PDF 和图片预览都正常。测试实例用 `--command exit` 正常退出，桌面图标已交还资源管理器。

## 交付状态

方案 (a) 已全部实现并通过验证，等管家统一集成到 `dev`。测试实例启动时注册过一次桌面右键菜单扩展包，正式实例重启后会重新注册。
