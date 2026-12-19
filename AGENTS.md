# AGENTS.md

本文件为在此仓库中工作的 AI 编程助手提供项目约定和开发指导。只放每次都要遵守的内容，细节按需阅读下面的文档。

## 项目概况
MyDesktop：Windows 10 / 11 桌面分区整理工具（对标 Fences），.NET 10 + WPF，单个项目 `src/MyDesktop`，没有第三方依赖。产品显示名中文「格律」、英文 Partita，GitHub 仓库 `mizepeng/partita`；代码、exe、数据目录等内部标识仍叫 MyDesktop。界面中英双语，跟随系统语言，可在设置里切换。没有测试项目和 lint 配置，验证靠编译加实机运行。README 面向最终用户，开发说明写在脚本开头：`installer/MyDesktop.iss`、`src/MyDesktop/ShellExtension/Pack-DesktopMenu.ps1`。
## 需求开发与集成
- `main` 和 `dev` 长期保留在本地与远端。`test` 仅在本地临时使用，不设上游、不推送。三者共用项目主目录，按需切换。只有开发中的需求从 `main` 创建独立分支和工作树。禁止把 `dev` 或 `test` 合入需求分支或 `main`。
- 动手前用 `git branch --show-current` 和 `git status` 核对分支与工作区。切换主目录分支前，先与正在使用该目录的会话协调。若有未提交改动，说明改动及归属，请用户决定如何处理，不得擅自暂存、搁置、覆盖或切换分支。
- 较大需求先读[大型需求索引](docs/dev/requirements/README.md)，在 `docs/dev/requirements/YYYYMMDD-需求名/` 写好 `README.md` 开发方案并登记索引，再开始开发。
- `dev` 日常增量集成，重建前保留已有合并和冲突处理。需求验证通过后，按授权用 `--no-ff` 逐项合入，按批验证后统一推送。开发测试包可从 `dev` 构建，禁止把 `dev` 合入 `test`。`dev` 不随验收重建，只在发版后满足下面的条件时从 `main` 重建。
- 发布前只在 `test` 验收。每轮新验收、调整范围或修复后复验时，先按[验收步骤](docs/dev/setup-and-release.md#准备发布前验收)保护旧成果，删除旧本地 `test`，从最新确认的 `main` 完整 SHA 重建且不设上游。按顺序合入固定提交，用 `-Test` 打签名包并记录验收结果。
- 用户明确要求发布后，在同一 `main` 基线上按同一顺序逐项用 `--no-ff` 合入已验收的固定提交。改版本、日志和致谢前核对完整 Git 树相同，随后复核仅有预期的发布元数据变更。仅从 `main` 将免费版发布到 GitHub 和 OSS。
- 微软商店版已下架并停止维护。保留历史文件和旧客户端兼容逻辑。免费版右键菜单扩展 `MyDesktop.DesktopMenu.msix` 仍须使用原证书签名并验证。
- 每次正式发布或续发通过线上核验后，按[发布后同步](docs/dev/setup-and-release.md#发布后同步)盘点本轮和历次需求，再处理 `dev`、在用需求分支和已结束的需求。逐项核验、汇报，受阻项只补同步、重建或清理，不重发。
	- 合进过 `dev` 的需求已全部完整发布或确认废弃、`dev` 相对最新 `main` 没有未发布的有效改动时，按[重建 dev](docs/dev/setup-and-release.md#重建-dev)删除本地和远端 `dev`，从最新 `main` 重新创建并推送，不强推。用户已长期授权这项删除和重推，删除须限定预期旧 SHA，有疑问就保留。
	- 只发布了一部分时保留 `dev`，照常将已核实的最新 `main` 同步到 `dev`，等下次满足条件再重建。所有在用需求分支同样同步最新 `main`，再清理已结束的需求。
- 用户已长期授权自动清理符合条件的需求工作树、本地分支及对应远端分支，无需逐次确认。仅限确认停用、完整合入正式版且无新增或独有提交、在途改动、活跃占用或开放 PR 的需求。逐端核对完整 SHA，远端删除须限定预期旧 SHA。有疑问就保留。
- 保留 `main`、`dev`、归档备份、WinUI 实验、在用需求、标签和验收制品。`test` 只按验收流程管理。其他远端分支删除仍须先征得用户明确同意。
- 除上述清理授权外，提交、推送、发布或代用户发送消息仍按用户的明确授权执行。每次给出提交信息时，在代码块外分别标明是否已提交、是否已推送。
## 按需阅读的文档
| 文档 | 什么时候读 |
| --- | --- |
| [docs/dev/requirements/README.md](docs/dev/requirements/README.md) | 较大需求启动前必读。查需求目录和方案、登记进度、集成到 `dev` 或准备发版时也读 |
| [docs/dev/architecture.md](docs/dev/architecture.md) | 改接管、窗口层级、分区、标签页、背景效果、整理动画、搜索、右键菜单、安装与自动更新等模块前 |
| [docs/dev/constraints.md](docs/dev/constraints.md) | 改窗口层级、透明窗口、钩子、Shell 图标、亚克力与毛玻璃、动画、内存相关代码前（必读，都是实测结论） |
| [docs/dev/setup-and-release.md](docs/dev/setup-and-release.md) | 配置环境和签名、打开发测试包、准备 `test` 验收、复核文件树或从 `main` 正式发布时 |
| [docs/dev/brand.md](docs/dev/brand.md) | 改应用图标、官网视觉、更新视频合成台前（图标 SVG 源稿在 `docs/dev/brand/`） |
| [docs/dev/winui-migration-retrospective.md](docs/dev/winui-migration-retrospective.md) | 想重新考虑换界面框架（如 WinUI 3）时；2026-10 的 WinUI 迁移已暂停，记录了原因、内存实测和经验教训 |
## 常用命令
```bash
dotnet build src/MyDesktop/MyDesktop.csproj
powershell -ExecutionPolicy Bypass -File installer/Build-Installer.ps1
```
- 编译偶尔报找不到 `obj\...\*.g.cs` 或 `App.baml`：VS Code 的 C# 扩展在后台同时编译、抢了中间文件，重试即可。
- 独立测试实例：`MyDesktop.exe --data <目录>`，配置和日志都放在该目录。测试实例同样会接管桌面图标，会和正在运行的正式实例冲突，测试前先退出正式实例；不要在真实桌面上跑一键整理。
- 正式实例的配置与日志：`%APPDATA%\MyDesktop\settings.json`、`app.log`。
## 不能违反的规则
- 导入 PFX、信任证书由开发者本人在自己的终端里执行，PFX 密码不要交给 agent；不要另建新证书，自动更新只认 `installer/MyDesktop.cer` 这一张。
- 安装包一律用 `Build-Installer.ps1` 生成并签名，漏签会让所有用户自动更新失败；版本号只改 csproj 的 `<Version>`。
- 分区窗口绝不能把 owner 或 parent 设成资源管理器的窗口：跨进程窗口关系会共享输入队列，两个进程互相等待而死锁。
## 代码约定
- 遵循 `.editorconfig`：tab 缩进；含中文的 `.ps1` 必须是 UTF-8 带 BOM（Windows PowerShell 5.1 按系统代码页读取无 BOM 的脚本）。
- 文本文件一律 LF 换行，由 `.gitattributes`（`* text=auto eol=lf`）统一，不依赖各电脑的 `core.autocrlf`：扩展包清单原样打进 msix，换行符不一致会让不同电脑打出内容不同的同版本扩展包。
- csproj 把 CS8509（switch 表达式没有覆盖全部枚举值）设为错误：对枚举优先用 switch 表达式列全所有值，不写 default。
- 界面文字（XAML、对话框、托盘、通知、右键菜单和安装包）中英双语。程序内一律写进 `Core/L*.cs` 字符串表，用 `T(中文, 英文)` 同时写，别处不写界面字面量，也不拿界面文字当逻辑键。Inno 用 `[CustomMessages]`。
- 代码注释、日志和只进日志的内部异常仍用中文。持久化的键和协议标识保持兼容。打包脚本会先跑 `tools/Check-I18n.ps1` 检查双语是否齐全。
