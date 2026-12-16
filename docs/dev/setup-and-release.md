# 开发环境与发版

在 Windows 11 x64 上从仓库根目录执行命令。客户端的安装、清单格式及回退逻辑见 [安装包与自动更新](architecture.md#安装包与自动更新)。
版本号只改 [MyDesktop.csproj](../../src/MyDesktop/MyDesktop.csproj) 的 `<Version>`。以下 `X.Y.Z` 代表三段版本号，只有 GitHub 标签带 `v`。

## 开发环境

| 任务 | 所需环境 |
| --- | --- |
| 编译和调试 | Git、.NET 10 SDK。可用 `winget install Git.Git` 和 `winget install Microsoft.DotNet.SDK.10` 安装。 |
| 两个版本的预览插件 | PowerShell 7.4+（`pwsh.exe`）、Visual Studio x64 C++ 生成工具和 Windows SDK。普通调试构建可不带插件。 |
| 免费版签名构建 | Windows PowerShell 5.1、`curl.exe`、Inno Setup 6 和原签名证书。`winget install JRSoftware.InnoSetup` 默认按用户安装。 |
| 发布和离线演练 | PowerShell 7.4+（`pwsh`）。正式发布还需要已登录的 GitHub CLI（`gh`）和官方 ossutil v2。 |
| 商店版打包 | Windows SDK 中的 makeappx、makepri、signtool。可用 `winget install Microsoft.WindowsSDK.10.0.26100` 安装。 |

[构建脚本](../../installer/Build-Installer.ps1) 在 `%LOCALAPPDATA%\Programs\Inno Setup 6` 或 `Program Files (x86)\Inno Setup 6` 中找 `ISCC.exe`。
免费版的右键菜单扩展调用系统接口打包、签名。构建随包分发的 Pulse 预览插件需要 Windows SDK。

### 随包分发的 Pulse 预览插件

- 免费版和商店版构建脚本共用 [PreviewBundle.ps1](../../installer/PreviewBundle.ps1)。发布时传入 `-p:BundlePulsePreview=true`，打包前逐字节检查单文件程序或主程序集是否嵌入本次生成的扩展。安装格律不会修改 Pulse。
- [Build-PulsePreview.ps1](../../src/PulsePreview/Build-PulsePreview.ps1) 首次从固定提交下载 `abi.h` 和 `workbench.h` 到 `src/PulsePreview/obj/pulse`。每次核对各自的 SHA-256，缓存有效即可离线复用。
- 运行 `pwsh -NoProfile -File src/PulsePreview/Build-PulsePreview.ps1 -Test` 验证模拟宿主，测试要求 PowerShell 7.6+ 和 .NET 10 SDK。
- 生成的 `.pulse-ext` 位于 `artifacts/PulsePreview`，不提交二进制文件或 SDK 缓存。

### 签名与证书

- 使用原有 `CN=MyDesktop` 代码签名证书。指纹为 `6C9E104E1EADB0E1E2C87A7DB52110ACC0ECA3D3`，应与仓库中的 `installer/MyDesktop.cer` 一致。
- 公钥编入客户端，用于核对安装包签名者和验证 OSS 清单。私钥仅由 Windows 当前用户证书存储提供。不能另建证书替换，否则旧客户端会拒绝新包。
- 换电脑时由开发者本人导入 PFX、处理密码并按需信任公钥。备份、导入命令见 [Pack-DesktopMenu.ps1](../../src/MyDesktop/ShellExtension/Pack-DesktopMenu.ps1) 开头。PFX 和密码分开保管，不进仓库或日志。
- 编译时该脚本按证书主题查找并签名 `MyDesktop.DesktopMenu.msix`。没有证书时仍可调试，扩展可能跳过。免费版打包要求扩展和每份安装包签名均为 `Valid`，且指纹匹配原证书。
- 安装程序会将公钥导入本机「受信任人」。直接运行开发构建且需要右键菜单时，可由开发者按上面脚本说明自行信任公钥。
- 遇到 MSBuild 子进程找不到 `Cert:`，先在 Windows PowerShell 5.1 中复查扩展签名。统一发布脚本通过 `powershell.exe` 调用构建脚本。只看 `dotnet build` 的退出码不能证明扩展已签名。

## 安装包与发版

`main`、`dev` 和 `test` 共用项目主目录，只有需求分支从 `main` 建独立工作树。切换前按[需求分支流程](requirements/README.md)核对目录、分支占用和工作区，保留其他会话的改动。

- `dev` 用于日常集成、回归和开发测试包。它可以含有不发布的需求。
- `test` 只验收这次要发布的内容。发布前签名测试包只能在 `test` 上生成。不能将 `dev` 合入 `test`。
- `main` 负责正式构建和发布。禁止把 `dev` 或 `test` 合入 `main` 或需求分支。测试包不能用于正式发布。

### 准备发布前验收

1. 比较本地和远端 `main`，核对差异，确定本轮使用的最新 `main` 提交。记录其完整 SHA、选定的需求分支名、各自完整提交 SHA 和指定合入顺序。可用 `git rev-parse --verify '<引用>^{commit}'` 获取完整 SHA。保留记录，不在候选树中写入验收结果。
2. 逐项核对相对基线的提交历史和代码差异。发现未选中的功能或依赖时，先在需求分支拆分或解决。不能因需求分支名相同而忽略它实际包含的内容。
3. 在主目录准备 `test`。新一轮开始合入之前，必须处于干净的 `test`，且 `git rev-parse HEAD` 与本轮基线精确相同。不能沿用上轮候选，也不能靠把 `main` 合进旧 `test` 清除上轮功能。

| 起始状态 | 处理方式 |
| --- | --- |
| 本地没有 `test` | 核对远端旧记录后，执行 `git switch --no-track -c test <基线SHA>`。 |
| 本地 `test` 已等于或落后于基线 | 执行 `git switch test`，必要时运行 `git merge --ff-only <基线SHA>`。复查 HEAD，提示已是最新仍可能有额外提交。 |
| 本地 `test` 无法快进到基线或仍有上轮内容 | 核实旧提交和远端状态，保留验收记录。经授权在主目录切到 `main`，用 `git branch -m test <未占用的本地保留名>` 留存旧历史，再从基线新建不跟踪上游的 `test`。 |

远端 `test` 若不能快进，保留其历史，说明分歧后再处理远端同步。不得擅自强推、重写已推送的历史或删除远端分支。准备本地验收不要求重写远端。

按清单顺序逐项运行 `git merge --no-ff <固定需求SHA>`，合并说明写明分支名及提交。核对实际差异、合并顺序和冲突处理。分支头前移时仍用原 SHA。需要新内容时更新清单，从干净起点重新验收。

在 `test` 上按下节编译、核对双语并使用 `-Test` 打签名包。核实版本、原证书签名、下载基址和包摘要，按选定范围做功能与组合验证。记录以下内容，未验证的场景单列。

| 记录项 | 内容 |
| --- | --- |
| 起点与范围 | 本轮 `main` 完整 SHA、按顺序排列的需求分支名和固定完整 SHA |
| 实际内容 | `test` 验收提交 `git rev-parse HEAD`、完整 Git 树 `git rev-parse 'HEAD^{tree}'`、冲突处理记录 |
| 验证依据 | 包名、SHA-256、构建配置、测试环境和项目、结果、未测项 |

发现问题回需求分支修复。基线、范围、顺序、选定提交或合并结果变化时，从新确认的起点重新准备并复验。仅要求测试时到此为止，不改变发布元数据，不上传测试制品。

### 本地构建和演练

日常开发包可以在 `dev` 上打。发布前的验收与演练在 `test` 上进行。打包前按下文配置 `PARTITA_DOWNLOAD_BASE`，使公开下载基址与正式构建一致。只做验收时建议加唯一的 `-Label <场景>`。下面的无标签示例用于离线演练，执行前先保存 `dist\测试` 里的其他测试包。

```powershell
dotnet build src/MyDesktop/MyDesktop.csproj -c Release
powershell.exe -NoProfile -ExecutionPolicy Bypass -File tools/Check-I18n.ps1
powershell.exe -NoProfile -ExecutionPolicy Bypass -File installer/Build-Installer.ps1 -Test
pwsh -NoProfile -File tools/Test-FreeEditionRelease.ps1
```

每步成功后再继续。测试打包与正式构建共用签名检查。`-Test` 输出到 `dist\测试`，文件名加 `-测试`，不改 `dist\发布`。
普通测试构建会清理同目录的旧测试包。要保留多个场景时加 `-Label <场景>`。离线演练使用不带场景名的测试包。

[演练脚本](../../tools/Test-FreeEditionRelease.ps1) 用原证书签本地模拟清单，用模拟服务验证草稿、上传、校验、清单切换、异常重试及官网历史版本兼容。
产物在 `artifacts/rehearsal-*/`，不访问真实 GitHub 或 OSS，不验证远端权限。可将演练目录的 `release.json` 传给 `site/Build-Site.ps1 -ReleaseFile` 预览。

首次打包需从微软下载 Windows x64 .NET 10 桌面运行时安装程序和同版基础运行时归档，之后可复用 `artifacts/runtime/<运行时版本>/`。每次都核对安装程序的固定 SHA-256 和微软签名。
归档校验 SHA-512 后只提取 `LICENSE.txt` 和 `ThirdPartyNotices.txt`。缓存损坏会重新下载，校验仍失败则中止。缓存齐全时准备运行时无需联网。项目还原所需依赖也要本机可用。

### 产物及分发

所有免费版安装包都由 `Build-Installer.ps1` 构建。正式发布由统一入口调用它。正式输出在 `dist\发布`，以前版本需要保留的制品应提前备份。

| 文件 | 用途 | GitHub Release | OSS |
| --- | --- | --- | --- |
| `Partita-Setup-X.Y.Z.exe` | 在线包，按需从微软下载运行时，供自动更新 | 是 | 是 |
| `Partita-Offline-X.Y.Z.exe` | 离线包，内置微软原版安装程序和许可声明 | 是 | 是 |
| `MyDesktop-Setup-X.Y.Z.exe` | 在线包签名后的原样副本，兼容只认旧名前缀的客户端 | 过渡期内 | 否 |

[InstallerFiles.ps1](../../installer/InstallerFiles.ps1) 统一决定版本、证书和旧名规则。`$legacyNameUntil` 暂定为 2027-03-01，包含当天，按首次构建日期判断。
1.17.0 及以前的客户端只认旧名前缀，且只看最新版。重试沿用 `build.json` 的 `legacy` 值，不能因跨过截止日省略附件。

### 发布机一次性准备

`gh` 登录的身份需要管理 `mizepeng/partita` 发行版、读取 Actions 运行状态。主动重部署官网时还需能触发工作流。
使用 [官方 ossutil v2](https://help.aliyun.com/zh/oss/developer-reference/ossutil-overview/) 和独立命名配置。将工具目录加入当前终端的 PATH 后，由开发者本人交互配置凭据。

```powershell
ossutil config credential --profile partita-release
```

如提示配置名，填写 `partita-release`。选用已授权的身份方式，按提示加密保存。只由官方工具读取凭据。不要把密钥写进命令参数、脚本、仓库、Actions、页面或日志。
配置方式见 [ossutil 配置文档](https://help.aliyun.com/zh/oss/developer-reference/config-create-configuration-file)。

| 当前进程环境变量 | 内容 |
| --- | --- |
| `PARTITA_OSS_BUCKET` | 发布桶名称 |
| `PARTITA_OSS_REGION` | 地域 ID，例如 `cn-beijing` |
| `PARTITA_OSS_ENDPOINT` | 上传端 HTTPS 域名，不带对象路径。受默认公网访问限制时用已绑定的自定义域名。 |
| `PARTITA_OSS_CNAME` | 自定义上传域名填 `true`，普通虚拟主机寻址默认 `false`。 |
| `PARTITA_DOWNLOAD_BASE` | 对外匿名 HTTPS 下载基址，可带路径前缀，不带查询参数、临时签名或 `/releases` 后缀。 |
| `PARTITA_OSS_PROFILE` | 本机 ossutil 命名配置，默认 `partita-release`。 |

上传端和下载端分别配置。`PARTITA_DOWNLOAD_BASE` 会编入本版客户端，使用长期可用的公开域名。更换基址时要考虑已安装版本仍访问原地址。
打测试包可传 `-DownloadBase` 指定公开基址。不带基址的构建只通过 GitHub 检查更新，正式发布要求配置齐全。

- 发布账号只需目标桶 `releases/*` 下的 `oss:GetObject` 和 `oss:PutObject`。脚本使用单次 PUT 和按对象 GET，不需要列桶、删除或管理权限。不要给匿名用户写权限。
- 匿名 HTTPS 只读开放 `releases/*/Partita-Setup-*.exe`、`releases/*/Partita-Offline-*.exe` 及单一对象 `releases/latest.json`。清单设为 `no-store`，避免 CDN 返回旧版本。
- 使用从未启用版本控制的发布桶。已启用或暂停版本控制时，OSS 会忽略禁止覆盖头。详见 [PutObject](https://help.aliyun.com/zh/oss/developer-reference/putobject)。
- 按 [GetObject](https://help.aliyun.com/zh/oss/developer-reference/getobject) 探测对象。只有授权 GET 明确返回 404 和 `NoSuchKey` 才视为缺失。首次无清单时还要确认公开地址返回 404。403 要排查权限和域名。

### 从验收记录重现正式版本

用户明确要求「现在发布」且范围已确认时，按授权自动完成必要的验收、合并和发布。复用与本轮完全匹配且通过的验收记录。若缺少匹配记录，先在 `test` 补做验收，不能以 `dev` 验证代替。范围不明或验证失败时停止发版。已获授权的常规步骤不重复询问。

在主目录切到 `main`，确认工作区干净，HEAD 等于验收记录中的起点。检查本轮所有固定提交仍可用，按原顺序逐个执行 `git merge --no-ff <固定需求SHA>`。若基线或选定需求已改变，先重新验收。切勿直接合入 `test`、`dev` 或已前移的需求分支头。

**在更新版本、日志和致谢前**，用验收记录的完整 SHA 设置 `$accepted`（验收提交）和 `$acceptedTree`（验收树）。核实当前位于干净的 `main`，逐字比较两个完整树 ID。两次合并的提交号可以不同。

```powershell
if ((git branch --show-current) -ne 'main' -or $LASTEXITCODE) { throw '当前分支应为 main' }
if ((git status --porcelain=v1 --untracked-files=all) -or $LASTEXITCODE) { throw '请核对 main 工作区' }
if ($accepted -notmatch '^[0-9a-f]{40}$' -or $acceptedTree -notmatch '^[0-9a-f]{40}$') { throw '缺少完整验收记录' }
$actual = git rev-parse --verify "${accepted}^{tree}"
if ($LASTEXITCODE -ne 0 -or $actual -ne $acceptedTree) { throw '验收记录与提交不符' }
$integrated = git rev-parse --verify HEAD
if ($LASTEXITCODE -ne 0) { throw '无法读取 main 集成提交' }
$mainTree = git rev-parse --verify "${integrated}^{tree}"
if ($LASTEXITCODE -ne 0 -or $mainTree -ne $acceptedTree) { throw '主线与验收树不一致，停止发版' }
```

保留 `$integrated` 作为修改发布元数据前的提交。树一致后才更新版本、日志和致谢。按路径暂存，先查 `git diff --cached $integrated --`，提交后再查 `git diff $integrated HEAD --`。逐行核对完整差异，仅允许以下改动。

- `src/MyDesktop/MyDesktop.csproj` 中本次 `<Version>` 的值。必须检查项目文件的其他行，不能排除整个 csproj。
- `docs/CHANGELOG.md` 中的本版日志和 `docs/THANKS.md` 对应的致谢。

若有非预期差异，先查明原因并修正，复验通过后再发布。中断续发先按[中断恢复和验收](#中断恢复和验收)核对已有批次，避免重复合入或升级版本。给出提交信息时，在代码块外分别标明是否已提交、是否已推送。

### 统一发布入口

通过上述验收与差异核对后，在干净的 `main` 上完成编译、双语及针对性回归。正式构建、GitHub Release 和 OSS 发布均使用同一份 `main` 发布提交。
推送后确认 `HEAD`、`origin/main` 和 GitHub main 指向同一提交。核对 [编译工作流](../../.github/workflows/build.yml) 在该 SHA 的 push 检查成功。PR 也会编译，CI 不签包。Issue 模板在 `.github/ISSUE_TEMPLATE/`。

在本机已准备专用入口时，先在 PowerShell 中加载环境。该入口在仓库外，只设置当前进程的工具路径和非敏感参数。换机也可按上表自行准备环境。另开进程时需重新加载。

```powershell
$ErrorActionPreference = 'Stop'
& "$env:LOCALAPPDATA\Programs\PartitaRelease\Use-PartitaRelease.ps1"
pwsh -NoProfile -File installer/Publish-FreeEdition.ps1
```

无参数为只读预检，会访问真实服务。核对提交、编译状态、草稿、标签、发布身份、清单和目标对象，不会构建、上传或验证实际写权限。编译未完成时先等候再重试。
预检通过后，确认本版更新和上版「主要功能」可用。在同一环境单独运行下列正式命令。

```powershell
pwsh -NoProfile -File installer/Publish-FreeEdition.ps1 -Publish
```

[Publish-FreeEdition.ps1](../../installer/Publish-FreeEdition.ps1) 负责完整的免费版流程。不要再单独建 Release 或预先手工打包上传。

1. 构建签名包，保存本批记录，生成签名清单和 UTF-8 发行说明。`Get-ReleaseNotes` 使用本版更新日志首节、上版主要功能、实际下载地址及哈希。脚本输出正文后会继续发布。
2. 先建或复用 GitHub 草稿，下载附件逐一核对。向 `releases/X.Y.Z/<文件名>` 上传相同的两份 Partita 包，从匿名下载域名完整读回，比较大小和 SHA-256。
3. 复查 main、目标标签及草稿附件，最后才把草稿公开为最新正式版。验证匿名 GitHub latest、标签提交和全部公开附件后，再以一次 PUT 更新 OSS 签名清单并匿名验签。
4. [官网工作流](../../.github/workflows/site.yml) 收到发布事件后在 main 触发 Pages 部署。发布脚本核对 `data/release.json` 和中英文页面标记。另需在实际页面核对两种包的四条直链和摘要。

### 中断恢复和验收

保留 `artifacts/releases/X.Y.Z/` 整个目录。`build.json` 绑定提交、下载基址、附件摘要和旧名状态。随流程产生的签名包、`notes.md`、`update-manifest.json`、`draft.id` 和锁文件也在其中。
不要多机并发发布。不要用测试制品补正式版本。

| 情况 | 处理 |
| --- | --- |
| 超时、EOF 或部分上传中断 | 确认旧进程已结束，检查远端实际状态。在原提交、原配置、原目录重跑 `-Publish`。有记录时复用已签名文件，核验已上传内容，只补缺失文件。 |
| GitHub 已公开，清单未更新 | 原命令复核同版正式 Release，恢复缺失镜像并完成清单切换。无需重打包或再建标签。 |
| 只有官网未更新 | 先查对应 Actions 运行。需补部署时用 `pwsh -NoProfile -File installer/Publish-FreeEdition.ps1 -Publish -RedeploySite`。该命令仍会执行发布核验。 |
| 同版内容不同、签名错误、清单版本更高、远端已有文件但构建记录丢失 | 停止写入，先找回原始记录并确认归属。不能通过删记录、重签同版、覆盖制品或回退清单解决。 |

验收时区分 GitHub 发行版、OSS 更新清单和官网数据。核对 `vX.Y.Z` 指向发布提交、附件大小与哈希、清单签名和完整日志、官网链接。
分别验证旧客户端走 GitHub、新客户端优先走 OSS，并模拟清单失败、下载失败和用户取消。可离屏完成下载和验签，实际安装升级另行在获准的隔离环境中验证。

## 商店版（赞助版）

在与免费版相同的发布提交使用 [Build-StorePackage.ps1](../../installer/Build-StorePackage.ps1)。商店版自带运行时，由 Microsoft Store 更新。

```powershell
powershell.exe -NoProfile -ExecutionPolicy Bypass -File installer/Build-StorePackage.ps1 -Store
```

- 默认计划任务方案输出 `dist\商店版\MyDesktop-X.Y.Z-计划任务-商店上传.msix`。核对包标识 `A93170CA.MyDesktop`、商店 Publisher、x64、`X.Y.Z.0`、清单权限、资源和 SHA-256。
- 上传包必须为 `NotSigned`，由商店签名。不能带免费版的右键菜单扩展包。不加 `-Store` 生成使用本机证书的旁加载测试包，不能拿它提交。
- 双语「此版本中的新增功能」按商店实际覆盖范围撰写，考虑上版尚未提交或仍在审核的情况，不包含免费版独有变化。按约定只在主仓库根目录本地保留 `格律-X.Y.Z-商店新增内容.md`，不纳入版本控制。
- 开发者本人在 Partner Center 上传并提交认证。制作上传包不代表已提交或已上架。
