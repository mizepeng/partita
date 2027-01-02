# 开发环境与发版

在 Windows 11 x64 上从仓库根目录执行命令。客户端的安装、清单格式及回退逻辑见 [安装包与自动更新](architecture.md#安装包与自动更新)。
版本号只改 [MyDesktop.csproj](../../src/MyDesktop/MyDesktop.csproj) 的 `<Version>`。以下 `X.Y.Z` 代表三段版本号，只有 GitHub 标签带 `v`。

微软商店版（赞助版）已下架并停止维护。此后只发布免费版，保留历史文件和旧客户端兼容逻辑。免费版右键菜单扩展 `MyDesktop.DesktopMenu.msix` 仍须签名并核验。

## 开发环境

| 任务 | 所需环境 |
| --- | --- |
| 编译和调试 | Git、.NET 10 SDK。可用 `winget install Git.Git` 和 `winget install Microsoft.DotNet.SDK.10` 安装。 |
| Pulse 预览插件 | PowerShell 7.4+（`pwsh.exe`）、Visual Studio x64 C++ 生成工具和 Windows SDK。普通调试构建可不带插件。 |
| 免费版签名构建 | Windows PowerShell 5.1、`curl.exe`、Inno Setup 6 和原签名证书。`winget install JRSoftware.InnoSetup` 默认按用户安装。 |
| 发布和离线演练 | PowerShell 7.4+（`pwsh`）。正式发布还需要已登录的 GitHub CLI（`gh`）和官方 ossutil v2。 |

[构建脚本](../../installer/Build-Installer.ps1) 在 `%LOCALAPPDATA%\Programs\Inno Setup 6` 或 `Program Files (x86)\Inno Setup 6` 中找 `ISCC.exe`。
免费版的右键菜单扩展调用系统接口打包、签名。构建随包分发的 Pulse 预览插件需要 Windows SDK。

### 随包分发的 Pulse 预览插件

- 构建脚本调用 [PreviewBundle.ps1](../../installer/PreviewBundle.ps1)。发布时传入 `-p:BundlePulsePreview=true`，打包前逐字节检查单文件程序是否嵌入本次生成的扩展。安装格律不会修改 Pulse。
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

`main` 和 `dev` 常驻本地与远端，`test` 只在本地临时使用。三者共用主目录，只有开发中的需求从 `main` 建独立工作树。切换前按[需求分支流程](requirements/README.md)核对占用和工作区，保留其他会话的改动。

- `dev` 日常增量集成，可含不发布的需求。按批验证后在授权范围内统一推送。重建前保留已有历史和冲突处理，不随验收重建。发版后待发内容清空时按[重建 dev](#重建-dev)从 `main` 重建，条件见[需求分支流程](requirements/README.md)。
- `test` 只用于本轮发布前验收及签名测试包，不设上游、不推送，不从远端旧引用检出。禁止把 `dev` 合入 `test`。
- `main` 负责正式构建和发布。禁止把 `dev` 或 `test` 合入 `main` 或需求分支。测试包不能用于正式发布。

### 准备发布前验收

1. 比较本地和远端 `main`，核对差异，确定本轮使用的最新 `main` 提交。记录其完整 SHA、选定的需求分支名、各自完整提交 SHA 和指定合入顺序。可用 `git rev-parse --verify '<引用>^{commit}'` 获取完整 SHA。保留记录，不在候选树中写入验收结果。
2. 逐项核对相对基线的提交历史和代码差异。发现未选中的功能或依赖时，先在需求分支拆分或解决。不能因需求分支名相同而忽略它实际包含的内容。
3. 每轮新验收、范围调整或修复后复验，都要删除旧的本地 `test` 再重建。即使旧分支能快进也不沿用。复用完全匹配的通过记录、恢复同一批发布和单独补做发布后同步或清理，均不算新一轮。
4. 有旧 `test` 时，先确认上轮结束，没有会话占用、未提交工作或未结束的 Git 操作。保存验收记录，核对 `git log main..test` 和差异。已用同一批 SHA 在 `main` 重现的合并可能只有提交号不同，可比较验收树与改发布元数据前的树。独有修复或冲突处理须先保留，无法确认就暂缓删除。
5. 在主目录切到 `main`，核对 `git worktree list`。若旧 `test` 有上游，执行 `git branch --unset-upstream test`。
	- 已被 `main` 包含时用 `git branch -d test` 删除旧本地分支。若有未合并的提交，用独立本地引用保留并核验旧提交，确认无遗漏后再删除旧 `test`。不得直接丢弃历史。
6. 从本轮核实的完整提交执行 `git switch --no-track -c test <基线SHA>`。核对当前分支为 `test`、`git rev-parse HEAD` 与基线完全一致且 `git status --porcelain` 无输出。
	- 用 `git for-each-ref --format='%(upstream)' refs/heads/test` 确认没有上游。任一检查不符先排查。

按清单顺序逐项运行 `git merge --no-ff <固定需求SHA>`，合并说明写明分支名及提交。核对实际差异、合并顺序和冲突处理。分支头前移时仍用原 SHA。需要新内容时更新清单，从干净起点重新验收。

在 `test` 上按下节编译、核对双语并使用 `-Test` 打签名包。平常只打在线包，本轮改了离线包相关内容或要验收离线包时加 `-IncludeOffline`。核实版本、原证书签名、下载基址和包摘要，按选定范围做功能与组合验证。记录以下内容，未验证的场景单列。

| 记录项 | 内容 |
| --- | --- |
| 起点与范围 | 本轮 `main` 完整 SHA、按顺序排列的需求分支名和固定完整 SHA |
| 实际内容 | `test` 验收提交 `git rev-parse HEAD`、完整 Git 树 `git rev-parse 'HEAD^{tree}'`、冲突处理记录 |
| 验证依据 | 包名、SHA-256、构建配置、测试环境和项目、结果、未测项 |

发现问题回需求分支修复。基线、范围、顺序、选定提交或合并结果变化时，从新确认的起点重新准备并复验。仅要求测试时到此为止，不改变发布元数据，不上传测试制品。

### 本地构建和演练

日常开发包可以在 `dev` 上打。发布前的验收与演练在 `test` 上进行。打包前按下文配置 `PARTITA_DOWNLOAD_BASE`，使公开下载基址与正式构建一致。只做验收时建议加唯一的 `-Label <场景>`。
`-Test` 平常只打在线包，不准备运行时，离线包只在正式发布时需要。改了离线包相关内容（运行时打包、离线安装逻辑等）、要单独测离线包或做离线演练时，才加 `-IncludeOffline` 打出两个包。正式构建不受影响，总是打两个包。
下面的无标签示例用于离线演练，执行前先保存 `dist\测试` 里的其他测试包。

```powershell
dotnet build src/MyDesktop/MyDesktop.csproj -c Release
powershell.exe -NoProfile -ExecutionPolicy Bypass -File tools/Check-I18n.ps1
powershell.exe -NoProfile -ExecutionPolicy Bypass -File installer/Build-Installer.ps1 -Test -IncludeOffline
pwsh -NoProfile -File tools/Test-FreeEditionRelease.ps1
```

每步成功后再继续。测试打包与正式构建共用签名检查。`-Test` 输出到 `dist\测试`，文件名加 `-测试`，不改 `dist\发布`。
普通测试构建会清理同目录的旧测试包，带 `-Label <场景>` 时只清理同一场景名的。只打在线包时，同名的旧离线包也会删掉。离线演练使用不带场景名、带 `-IncludeOffline` 打的两个测试包。

[演练脚本](../../tools/Test-FreeEditionRelease.ps1) 用原证书签本地模拟清单，用模拟服务验证草稿、上传、校验、清单切换、异常重试及官网历史版本兼容。
它也验证经典版和 Rust 版不会发混：更新清单只收经典版自己的在线包，GitHub 的 latest 在发布前后都必须是 `v1.x.y`。冒充的安装包在演练目录里临时生成，用原证书签名，用完就删。
产物在 `artifacts/rehearsal-*/`，不访问真实 GitHub 或 OSS，不验证远端权限。可将演练目录的 `release.json` 传给 `site/Build-Site.ps1 -ReleaseFile` 预览。

首次打包需从微软下载 Windows x64 .NET 10 桌面运行时安装程序和同版基础运行时归档，之后可复用 `artifacts/runtime/<运行时版本>/`。每次都核对安装程序的固定 SHA-256 和微软签名。
归档校验 SHA-512 后只提取 `LICENSE.txt` 和 `ThirdPartyNotices.txt`。缓存损坏会重新下载，校验仍失败则中止。缓存齐全时准备运行时无需联网。项目还原所需依赖也要本机可用。

### 产物及分发

所有免费版安装包都由 `Build-Installer.ps1` 构建。正式发布由统一入口调用它。正式输出在 `dist\发布`，以前版本需要保留的制品应提前备份。

| 文件 | 用途 | GitHub Release | OSS |
| --- | --- | --- | --- |
| `Partita-Setup-X.Y.Z.exe` | 在线包，按需从微软下载运行时，供自动更新 | 是 | 是 |
| `Partita-Offline-X.Y.Z.exe` | 离线包，内置微软原版安装程序和许可声明 | 是 | 是 |

[InstallerFiles.ps1](../../installer/InstallerFiles.ps1) 统一决定版本、证书和安装包清单。
程序必须关掉 CET 影子堆栈的标记（csproj 的 `CETCompat`），不然较旧的 Windows 10 上一打开就崩溃，原因见 [constraints.md](constraints.md)。打包脚本先删掉上次编译留下的启动程序，编译安装包后再按 Inno 写的清单核对装进去的那一份，带着标记就停下。
升级 .NET、改打包脚本以后运行 `pwsh -NoProfile -File tests/ShadowStack/Test-ShadowStack.ps1`，它会故意打开标记，确认拦得住。
经典版（1.x）和 Rust 版（2.0.0 以上）的版本号、文件名、产品名称和 latest 的规则在 [EditionRules.ps1](../../installer/EditionRules.ps1)，两版的发布脚本共用，见[两版约定](requirements/20270101-rust-release/contract.md#8-发布时的检查)。
原先每版另附的 `MyDesktop-Setup-X.Y.Z.exe` 旧名副本于 2026-12-18 停发，原定截止日为 2027-03-01。1.17.0 及以前的客户端只认旧名前缀且只看最新版，从此收不到自动更新。
停发前构建的批次在 `build.json` 中记有 `legacy: true`，当前脚本拒绝续发，只能在其发布提交上用当时的脚本处理。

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

### 赞助版激活码

爱发电赞助版的激活码由 Max 在发布机上用 `tools/New-SponsorCodes.ps1` 生成（需要 PowerShell 7），原理见 [架构说明](architecture.md#爱发电赞助版激活码)。私钥、口令和码文件都不交给 agent，不进仓库；脚本发现目标目录在 Git 工作区里会拒绝运行。默认目录 `%LOCALAPPDATA%\Programs\PartitaRelease\sponsor\`。

1. 一次性：`pwsh -NoProfile -File tools/New-SponsorCodes.ps1 -Init`，按提示设口令（至少 12 个字符，存进密码管理器），并另外备份 `keys` 目录。k1、k2 用同一个口令加密，口令丢了两把都不能再签发，只能换新密钥并发布新版，已生成的码不受影响。备份好后把 `sponsor-k2.p8` 移出本机，只留离线备份。把打印的两行公钥（不是机密）发给开发会话，或原样填进 `src/MyDesktop/Assets/sponsor-keys.txt`。之后用 `-PublicKeys` 可以再打印。
2. 生成一批：`pwsh -NoProfile -File tools/New-SponsorCodes.ps1 -Batch 1 -Count 1000 -Note 爱发电第1批`。销售批次从 1 起递增，手动发放的从 9000 起（9000 = 商店版老用户）。都用默认的 k1 签发，`-Key k2` 只在 k1 不能用时使用。销售批次号用过会被拒绝。手动批次可以反复生成，序号自动接着往下编：每来一位商店版老用户，就运行一次 `-Batch 9000 -Count 1 -Note 商店版老用户`，新码追加在 `codes\b9000-k1.txt` 末尾，用脚本打印的命令复制。码在 `codes\b0001-k1.txt`，台账在 `ledger.csv`；随机回复一次放不下时加 `-ChunkSize 100` 拆成分段文件。
3. 每批码在爱发电原商品里新建一个型号，「型号库存」填成这批的码数，再把码文件内容粘贴进「自动随机回复」；旧型号卖完再删。库存只有新建型号时能填，用「补货」追加码不会增加库存。程序里写死了商品网址（`Sponsor.PageUrl`），商品上架后不能删除重建，补码只新建型号；万一网址变了，要改程序并发新版，官网卡片的链接也要改。
4. 有码被公开传播：`-Decode <码>` 查出批次和序号，按提示在 `src/MyDesktop/Assets/sponsor-revoked.txt` 加一行并注明日期和原因，随下一版发布。
5. 改了激活码相关代码后跑一遍 `pwsh -NoProfile -File tests/SponsorCodes/Test-SponsorCodes.ps1`。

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

1. 构建签名包，保存本批记录，生成签名清单和 UTF-8 发行说明。`Get-ReleaseNotes` 使用本版更新日志首节、上版主要功能和实际下载地址，用表格说明两种包的区别和适合的人。第一行指向最新的正式 Rust 版，以后只发 Rust 版时由它的脚本更新。脚本输出正文后会继续发布。
2. 先建或复用 GitHub 草稿，下载附件逐一核对。向 `releases/X.Y.Z/<文件名>` 上传相同的两份 Partita 包，从匿名下载域名完整读回，比较大小和 SHA-256。
3. 复查 main、目标标签及草稿附件，最后才把草稿公开为最新正式版。验证匿名 GitHub latest、标签提交和全部公开附件后，再以一次 PUT 更新 OSS 签名清单并匿名验签。发布前 latest 已经不是经典版的 `v1.x.y` 时停下，先在 GitHub 上把最新的经典版设回 latest。
4. [官网工作流](../../.github/workflows/site.yml) 收到发布事件后在 main 触发 Pages 部署。发布脚本核对 `data/release.json` 和中英文页面标记。另需在实际页面核对两种包的四条直链和摘要。脚本最后再匿名查一次 latest，仍是本版才算通过。

### Rust 预览版

「关于」页的「先试用…」下载的是单独发布的预览版，有自己的版本号（`prototypes/rust-desktop/Cargo.toml`），不随正式版一起打包。要先让 `cargo` 在 PATH 里。

```powershell
pwsh -NoProfile -File prototypes/rust-desktop/installer/Build-Preview.ps1
```

默认只在本机编译和签名，结果在 `artifacts\rust-preview\X.Y.Z`：程序、签名清单和开源库的许可。用这一份验收。

发布前先跑 `--check-trial`，它把试用数据放在和真的安装一样的 `MyDesktop\RustTrial` 下面。实机试用也要用这个位置：用 `--data` 启动的测试包把数据放在别处，查不出和位置有关的问题，0.1.0 就是这样漏掉的。

用户明确要求发布后，先加载正式发布用的 OSS 环境，再在和远端一致的干净 `main` 上加 `-Publish` 运行。它原样上传验收过的那一份，不重新编译，先放进 GitHub 固定的预发布 `rust-preview`，再放到 OSS 的 `releases/rust-preview/`，两边都匿名下载回来核对。已经放出去的版本不覆盖，内容变了先改 `[package.metadata.preview]` 的版本号。中断了用原命令重跑。

它核对打包时记下的源码，`prototypes/rust-desktop` 有任何改动都要重新打包、重新验收。在别的工作树打的包，把 `artifacts\rust-preview\X.Y.Z` 整个文件夹复制到发布用的工作树就行，不要在那边重新打一份。

正式版先从 OSS 下载，不行再换 GitHub。桶策略要另外匿名只读开放 `releases/rust-preview/*`。没放行时脚本在上传任何东西之前就停下。

先发布预览版，再发布带按钮的正式版，免得用户点了没有东西。

### Rust 正式版

和经典版装在同一个位置的安装包，单独发布，从 2.0.0 起。清单、文件名、latest 的规则见[两版约定](requirements/20270101-rust-release/contract.md)，改之前先改约定。

- 安装版的版本号和召回过的版本写在 `prototypes/rust-desktop/Cargo.toml` 的 `[package.metadata.installer]`，试用版的在 `[package.metadata.preview]`，两个互不影响。`[package]` 的 `version` 固定不改：它参与编译，从 0.1.1 改成 0.1.2，安装版约一半的程序字节会跟着变。
- 更新日志是 `docs/CHANGELOG-Rust.md`，标题写法和经典版一样。整份进更新清单，第一节进发行说明。
- Rust 版不需要 .NET，只有一个安装包，没有离线包。

```powershell
pwsh -NoProfile -File prototypes/rust-desktop/installer/Build-Installer.ps1
pwsh -NoProfile -File prototypes/rust-desktop/installer/Test-PublishInstaller.ps1
pwsh -NoProfile -File prototypes/rust-desktop/installer/Publish-Installer.ps1
```

1. 第一条打签名的测试包，文件名带「-测试」，放在 `artifacts/rust-installer/`。没有设好 `PARTITA_DOWNLOAD_BASE` 时，包里没有镜像地址，只从 GitHub 更新。
2. 第二条拿测试包离线演练整个发布过程，GitHub、OSS 和下载都是替身，不连网。
3. 第三条是只读预检，什么都不上传。它和经典版用同一套 OSS 配置，也只在和远端一致的干净 `main` 上运行。

用户明确要求发布以后，给第三条加上 `-Publish`。它重新编译正式的安装包，先传 GitHub 草稿和 `releases/rust/X.Y.Z/`，两处都能匿名下载、核对通过，再把 `rust-vX.Y.Z` 公开，最后换清单，GitHub 固定预发布 `rust` 的先换，镜像的后换。每动一次 GitHub 都核对 latest 没有变，变了立即停下。最后把最新经典版发行页第一行的链接换成这一版，只换这一行，改完核对别的没有变，改之前的正文留在本批记录里。中断了用原命令重跑，已经公开的 Rust 版不改。本批记录在 `artifacts/rust-releases/X.Y.Z/`，保留整个目录。

- 桶策略要另外匿名只读开放 `releases/rust/*`。没有开放时，脚本在上传任何东西之前就停下。
- 出了严重问题、修好的还没有时，把版本写进 `recalled`，提交以后用 `-Publish -ManifestOnly` 只换清单，安装包不动。写进去的不能再去掉。
- 不要和经典版同时发布，否则 latest 一变就会停下。

### 中断恢复和验收

保留 `artifacts/releases/X.Y.Z/` 整个目录。`build.json` 绑定提交、下载基址和附件摘要。随流程产生的签名包、`notes.md`、`update-manifest.json`、`draft.id` 和锁文件也在其中。
不要多机并发发布。不要用测试制品补正式版本。

| 情况 | 处理 |
| --- | --- |
| 超时、EOF 或部分上传中断 | 确认旧进程已结束，检查远端实际状态。在原提交、原配置、原目录重跑 `-Publish`。有记录时复用已签名文件，核验已上传内容，只补缺失文件。 |
| GitHub 已公开，清单未更新 | 原命令复核同版正式 Release，恢复缺失镜像并完成清单切换。无需重打包或再建标签。 |
| 只有官网未更新 | 先查对应 Actions 运行。需补部署时用 `pwsh -NoProfile -File installer/Publish-FreeEdition.ps1 -Publish -RedeploySite`。该命令仍会执行发布核验。 |
| 同版内容不同、签名错误、清单版本更高、远端已有文件但构建记录丢失 | 停止写入，先找回原始记录并确认归属。不能通过删记录、重签同版、覆盖制品或回退清单解决。 |

验收时区分 GitHub 发行版、OSS 更新清单和官网数据。核对 `vX.Y.Z` 指向发布提交、附件大小与哈希、清单签名和完整日志、官网链接。
分别验证旧客户端走 GitHub、新客户端优先走 OSS，并模拟清单失败、下载失败和用户取消。可离屏完成下载和验签，实际安装升级另行在获准的隔离环境中验证。

## 发布后同步

每次正式发布或续发完成 GitHub、OSS、官网及更新核验后，自动盘点、同步或重建 `dev` 并清理。仅测试、演练、预检或未完成的发布不触发。各项独立核验，遇阻保留现场，继续其他项。

### 盘点本轮和历次需求

1. 核对正式标签 `vX.Y.Z` 指向的**发布提交**和本地、远端 `main`。确认最新 `main` 包含发布提交，记录两者的完整 SHA。若主线又有变化，先核实来源和范围。同步统一用最新 `main`，判断是否已发布只用已核实的正式发布提交。
2. 核对 `origin` 的读取和推送地址均指向 `mizepeng/partita`。用 `git worktree list --porcelain` 记录工作树绝对路径、分支及 HEAD。
	- 用 `git for-each-ref --format='%(refname) %(objectname) %(upstream)' refs/heads` 和 `git ls-remote --heads origin` 记录精确引用、上游及各端完整 SHA。
3. 包括无工作树的本地分支、仅远端分支及往期遗留。结合任务、验收和发布记录、会话占用及仓库全部开放 PR（含草稿、源分支和目标分支）区分**在用、已结束、待核实**。不能只凭命名、时间、与主线同头或已合入 `dev` 判定停用。
4. `main`、`dev`、`test`、归档备份和标签不参与清理。`test` 仅按[验收步骤](#准备发布前验收)管理。仍在开发的需求（如 Everything）只参加同步。待核实项保留并说明。

### 同步在用分支

1. 先按[重建 dev](#重建-dev)判断 `dev` 是否满足重建条件。满足就重建，`dev` 不再参加下面的同步。不满足就保留 `dev`，与在用需求一起同步最新 `main`。
2. 逐项核对 `dev` 和所有在用需求的分支、提交及工作区。主目录切换前协调占用，在各需求自己的工作树操作。不得把在途修改带入合并，缺少工作树、存在占用或改动无法安全保留时单列待处理。
3. 已包含来源就跳过合并。能快进用 `git merge --ff-only <来源SHA>`，分叉时正常合并同一提交，保留原需求和冲突处理。用 `git merge-base --is-ancestor <来源SHA> HEAD` 验证包含关系，复核差异和原有进度，做相应编译与回归。
4. 核实 `origin/dev..dev` 全部提交和差异属本次允许范围后，按授权普通推送 `dev` 并核对远端。不得强推、推送 `test` 或擅自推送需求分支。

### 重建 dev

合进过 `dev` 的需求已全部完整发布或确认废弃时重建。只发布了一部分时保留 `dev`，等下次满足条件。用户已长期授权按本节删除并重推远端 `dev`，无需逐次确认。不得强推，条件不确定就保留。

1. **核实没有待发内容。** 用 `git diff <最新main完整SHA> dev` 核对差异，逐项确认均已发布或属于确认废弃的需求。只看提交记录不够，早期合入、后来在新分支重做并发布的提交在 `git log main..dev` 中仍会出现。只在 `dev` 上的集成记录等文档差异，先移到 `main` 或确认可以丢弃。
2. **核对两端一致。** 用 `git ls-remote origin refs/heads/dev` 查远端实际 SHA，确认与本地 `dev` 完全相同，没有未推送或他人新推的提交。把旧 `dev` 的完整 SHA 写进发布记录，便于恢复。
3. **保护现场。** 主目录切到 `main` 前协调占用，确认工作区干净，没有未完成的 Git 操作。
4. **先删远端。** `$old` 为上一步核实的远端 `dev` 完整 SHA，不得为空。远端已变化时删除会失败，这时停下重新核对。

	```powershell
	git push --no-follow-tags "--force-with-lease=refs/heads/dev:$old" origin ':refs/heads/dev'
	```

5. **重建并推送。** 用 `git branch -D dev` 删除本地旧分支，执行 `git switch -c dev <最新main完整SHA>`，再用 `git push -u origin dev` 推送。核对本地、远端 `dev` 都等于最新 `main`，上游为 `origin/dev`。
6. **处理其他副本。** 其他电脑或工作区留下的旧本地 `dev` 不得再推送。先删除，再从 `origin/dev` 重新检出。

### 清理已结束的需求

用户已长期授权自动清理符合下列条件的需求工作树、本地分支及对应远端分支，无需逐次确认。授权仅限已确认停用、完整合入正式版且无新增或独有提交、在途改动、活跃占用或开放 PR 的需求。不得删除其他分支或标签。

1. **核实已发布。** 对每个实际存在的本地、远端分支头分别运行 `git merge-base --is-ancestor <分支头完整SHA> <发布提交完整SHA>`，均须返回 0。缺少对象先取回核对。核实整个需求均已发布，排除部分合入、已回退和仍有后续工作的情况。任一端不确定就保留整项。
2. **保护现场。** 对照工作树登记，核实规范化绝对路径、所属仓库、分支及 HEAD，排除主目录、锁定、会话占用及未完成的 Git 操作。检查 `git status --porcelain=v1 --untracked-files=all --ignored`，有暂存、未暂存或未跟踪改动就保留。
	- 单独核对忽略文件。把验收记录、测试包和其他重要文件保存在工作树外并核验，记录位置。无法判定用途或无法安全保留时跳过。
3. **逐项复查。** 操作前重查分支、SHA、工作树状态、占用和开放 PR。远端按仓库及完整 `refs/heads/<分支名>` 匹配，重查实际 SHA，禁止用本地跟踪引用替代。任何变化、查询失败或保护限制均跳过，保留完整引用、SHA 和路径供恢复。
4. **先清理对应远端。** 仅在确认该远端分支存在时，用下列 PowerShell 命令限定期望旧 SHA。`$ref` 为核实的单个完整分支引用，`$old` 为该远端头的完整 SHA，两者不得为空。禁止无条件强推、批量删除或绕过保护。

	```powershell
	git push --no-follow-tags "--force-with-lease=${ref}:$old" origin ":$ref"
	```

	核对命令成功并重新查询远端，确认精确引用已消失。无权限、远端变化或删除失败时保留本地工作树和分支，单列原因。确认原本无对应远端时直接处理本地。
5. **再清理本地。** 复核路径、状态和分支头后，依次用 `git worktree remove -- <已核实绝对路径>`、`git branch -d -- <精确分支名>` 处理实际存在的对象。无工作树时只处理分支。每步核对结果，不强删、不直接删目录。最后复查工作树及本地、远端引用。

分别汇报发布与同步来源 SHA、各目标同步前后的提交、验证及推送结果，逐项列出清理、保留、失败及原因和制品保存位置。补做时复核来源及当前状态，只补未完成的同步、验证、推送或清理，不重新发布、升版或打标签。
