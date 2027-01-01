# 经典版和 Rust 版的共同约定

[返回方案](README.md)

两个版本的代码都照这一份写。改动任何一条，两边要一起改，并在[末尾](#改动记录)记一行。

- 「经典版」指 `src/MyDesktop`（WPF），「Rust 版」指 `prototypes/rust-desktop` 的正式安装版，「试用版」指不安装的预览版。
- 试用版的约定不变，见[从正式版试用 Rust 版](../20261231-rust-trial/README.md)。
- 下文的 `{镜像}` 是打包时写进程序的 `PARTITA_DOWNLOAD_BASE`，可能没有，没有时只用 GitHub。

## 1. 名称和编号

| 项目 | 经典版 | Rust 版 |
| --- | --- | --- |
| 中文名、英文名 | 格律 经典版、Partita Classic | 格律 Rust 版、Partita Rust |
| 版本号 | `1.x.y` | `2.0.0` 起 |
| 在线安装包 | `Partita-Setup-X.Y.Z.exe` | `Partita-Rust-Setup-X.Y.Z.exe` |
| 安装包和程序的产品名称（版本信息 `ProductName`） | `Partita` | `Partita Rust` |
| GitHub 标签 | `vX.Y.Z`，始终是 latest | `rust-vX.Y.Z`，任何时候都不是 latest |
| 更新清单 | `{镜像}/releases/latest.json` | `{镜像}/releases/rust/latest.json` |
| 镜像上的安装包 | `{镜像}/releases/X.Y.Z/` | `{镜像}/releases/rust/X.Y.Z/` |
| 清单签名开头 | `Partita/updates/v1` | `Partita/rust/v1` |
| `switch.json` 里的代号 | `classic` | `rust` |

版本号一律是三段，没有多余的零，主版本号就能分出是哪一版：**1 是经典版，2 和以上是 Rust 版**。经典版以后不能用 2.x。

两个版本必须相同：

| 项目 | 值 |
| --- | --- |
| Inno 的 `AppId` | `{26C2B19F-E49A-4CA1-B523-E8932B5A74F6}`，安装目录沿用上次的 |
| 程序文件名 | `MyDesktop.exe`，在安装目录最外层 |
| 配置目录 | `%APPDATA%\MyDesktop`，`--data <目录>` 时用指定的 |
| 签名证书 | `installer/MyDesktop.cer` 这一张 |
| 单实例互斥体 | `Local\MyDesktop-` 加配置目录（转大写、UTF-8）SHA-256 的前 16 位大写十六进制 |
| 命令消息 | 窗口消息名 `MyDesktop.Command`，`wParam` 是 `AppCommand` 的编号，7 是退出 |
| 开机启动 | 登录计划任务 `MyDesktop 开机启动（用户名）`，运行 `MyDesktop.exe --autostart-launch`，有 `--data` 时跟在后面。建不了任务才写 Run 项 `MyDesktop`，参数 `--autostart` |
| 右键菜单扩展包 | 包名 `MyDesktop.DesktopMenu`，版本跟随程序，注册时带 `-ForceUpdateFromAnyVersion`，登记在 `%LOCALAPPDATA%\MyDesktop\desktop-menu-package.txt` |
| 开始菜单和「发送到」快捷方式 | 名称不带版本字样，换版本时直接盖掉。中文「格律」「格律 映射分区」「格律 智能分区」，英文「Partita」「Partita - Folder zone」「Partita - Smart zone」 |
| 命令行 | `--data`、`--lang`、`--command`、`--autostart`、`--autostart-launch`、`--restart`、`--map-folder`、`--smart-folder` 含义相同 |

哪一版只在这几处写明：「关于」页、安装界面的标题、系统「已安装的应用」里的名称。

## 2. Rust 版的更新清单

取清单的地址按顺序试，前一个不行再试后一个：

1. `{镜像}/releases/rust/latest.json`
2. `https://github.com/mizepeng/partita/releases/download/rust/latest.json`。`rust` 是固定标签的预发布，只放这一个文件，每次发版替换

清单是 UTF-8 的 JSON，不超过 512 KiB：

```json
{
	"version": "2.0.1",
	"size": 12345678,
	"sha256": "64 位小写十六进制",
	"recalled": ["2.0.0"],
	"changelog": "整份 Rust 版更新日志",
	"signature": "Base64"
}
```

| 字段 | 要求 |
| --- | --- |
| `version` | 三段版本号，主版本号至少是 2 |
| `size` | 在线安装包的字节数，1 到 200 MiB |
| `sha256` | 在线安装包的摘要 |
| `recalled` | 被召回的版本，没有时写 `[]`，不能省略。三段版本号，从小到大，不重复，都不高于 `version`，最多 100 个 |
| `changelog` | 不能为空，去掉 `\r`。标题写法和 `docs/CHANGELOG.md` 一样：`## 2.0.1（2027-02-01）` |
| `signature` | RSA PKCS#1 v1.5、SHA-256，用安装包的证书签 |

签名内容是下面六段用 `\n` 连起来的 UTF-8 文本，末尾没有换行，没有 BOM。`recalled` 用 `,` 连接、不加空格，为空时这一行是空的：

```text
Partita/rust/v1
<version>
<size>
<sha256>
<recalled>
<changelog>
```

例：版本 2.0.1、大小 5、召回了 2.0.0 时是 `Partita/rust/v1\n2.0.1\n5\n<sha256>\n2.0.0\n<changelog>`。

清单不能指定下载地址和文件名。字段不认识的忽略，要让旧程序也相信新字段就换签名开头。

安装包的地址由程序自己拼：

1. `{镜像}/releases/rust/X.Y.Z/Partita-Rust-Setup-X.Y.Z.exe`
2. `https://github.com/mizepeng/partita/releases/download/rust-vX.Y.Z/Partita-Rust-Setup-X.Y.Z.exe`

### 召回

出了严重问题的版本写进 `recalled`，写了就不再去掉。清单的 `version` 只升不降。

| 情况 | 经典版 | Rust 版 |
| --- | --- | --- |
| `version` 不在 `recalled` 里 | 提供这一版 | 自己在 `recalled` 里时，明确说这一版有问题，请更新到 `version` |
| `version` 也在 `recalled` 里，还没有修好的版本 | 说「暂停提供」，不能换，照样可以试用 | 自己在 `recalled` 里时，明确说这一版有问题，给出「换回经典版」 |

召回只提示，不自动更新，也不自动换版本。用户跳过了某个版本，召回提示照样出现。

### 怎样算「还没有发布」

没有取到可用的清单时按下面判断，经典版据此不把它当成出错：

1. 有一处给了清单，但字段或签名不对：说没有通过核对。
2. 有一处明确回答 404 或 403：还没有发布。镜像没开放匿名读取时，文件不存在也回答 403。
3. 都连不上：说连不上，请稍后再试。

## 3. 安装包的核对

启动安装程序之前全部通过才行，用过的、下载过的每次都重新核对：

1. 大小和 SHA-256 跟清单一致。
2. Authenticode 签名完好（自签名证书报「根证书不受信任」也算完好），签名证书的指纹和 `installer/MyDesktop.cer` 相同。
3. 版本信息 `ProductVersion` 去掉首尾空格后等于 `X.Y.Z`。
4. 版本信息 `ProductName` 去掉首尾空格后等于[第 1 节](#1-名称和编号)里那一版的值。

备用的经典版安装包可能不是最新版，没有清单可以对照，只核对后三条。

两边的自动更新都只认自己的清单、自己的主版本号和自己的产品名称。

## 4. 换版本

### 文件放在哪里

`%LOCALAPPDATA%\MyDesktop\Switch`，用 `--data` 启动的放在 `<数据目录>\Switch`。两边共用，卸载任何一版都删掉整个文件夹。

| 文件 | 谁写 | 用途 |
| --- | --- | --- |
| `Partita-Rust-Setup-X.Y.Z.exe` | 经典版 | 要装的 Rust 版 |
| `Partita-Setup-X.Y.Z.exe` | 两边都写 | 换回经典版用的安装包 |

同一种安装包只留刚核对过的一份。下载到一半的文件叫 `<文件名>.part`。

### 步骤

两个方向一样。「旧版」是现在装着的，「新版」是要换成的。

| 步骤 | 谁 | 做什么 | 没成的话 |
| --- | --- | --- | --- |
| 1 | 旧版 | 取新版的清单，说明会发生什么，用户同意才继续 | 留在旧版，没有任何改动 |
| 2 | 旧版 | 下载并核对新版的安装包 | 同上 |
| 3 | 旧版 | 经典版换到 Rust 版时，再备好**和自己同一版本**的经典版安装包。`Switch` 里已经有而且通过核对的直接用 | 同上 |
| 4 | 旧版 | 把手里的设置存进 `settings.json`，再整套备份，见[第 5 节](#5-换版本前的备份) | 同上，说明是存不进去还是备份没成 |
| 5 | 旧版 | 再核对一次安装包，打开它并只允许别人读，直到安装程序结束。然后启动安装程序，等它的退出码 | 删掉刚写的备份，留在旧版。点了「否」的退出码是 2 |
| 6 | 安装程序 | 先确认新版在这台电脑上能运行，旧版这时还在正常使用 | 退出码不是 0，旧版没有退出过 |
| 7 | 安装程序 | 用解压到临时目录的新版程序执行 `--command exit`，让旧版正常退出 | 重新打开安装目录里的程序，带 `--install-failed` |
| 8 | 安装程序 | 安装，以原来的用户身份打开新版 | Inno 会还原文件，随后同上 |
| 9 | 新版 | 第一次启动，见[第 6 节](#6-换过来以后的第一次启动) | |

Rust 版换回经典版时，第 2 步用经典版的清单取最新版。取不到就用 `Switch` 里备好的那一份，它是换过来时用的版本。1.27.1 和更早的经典版不会保留 Rust 版的新设置，也没有换版本的功能，不能选它。

### 启动参数和退出码

```text
<安装包> /VERYSILENT /SUPPRESSMSGBOXES /NORESTART /autoupdate=1 /LOG
```

- 前四个和自动更新相同。`/autoupdate=1` 表示不改开机启动，装完以原来的用户身份打开程序。
- `/LOG` 让 Inno 在 `%TEMP%` 留一份 `Setup Log 日期 #序号.txt`，换版本失败时查原因用。
- 用 `ShellExecute` 以普通权限启动并保留进程句柄。Inno 的安装包自己再请求管理员权限，所以点「否」时启动已经成功，**安装程序以退出码 2 结束**，不会报错误 1223。两种都当作「否」，说「没有同意管理员确认」，不算失败。
- 安装程序结束时旧版还在运行，就是没有装成：除了 2，都说明「安装没有完成（代码 N）」。自动更新也照这样处理，不能一直停在「安装程序已启动」。

| 退出码 | 意思 |
| --- | --- |
| 1 | 安装程序没能启动 |
| 2 | 安装前取消，包括点「否」 |
| 3、4 | 安装过程中出了严重错误 |
| 5 | 安装过程中取消 |
| 7、8 | `PrepareToInstall` 中止，例如第 6 步的自查没有通过 |

### 安装程序必须做到

两份安装脚本都要满足：

1. 第 6 步的自查：Rust 版运行 `MyDesktop.exe --install-check 1`，建得出显卡设备才返回 0，20 秒内必须自己结束。不是 0 就在 `PrepareToInstall` 里中止，这时还没有让旧版退出。经典版由安装程序确认 .NET 运行时，不用这一步。
2. 新版的 `--command exit` 要能让**另一版**正常退出：广播退出命令，等互斥体最多 20 秒，再等本会话里其余的 `MyDesktop` 进程 3 秒，还在的直接结束，最后结束正在运行的试用版。
3. 静默安装时，旧版退出以后不论在哪一步中止，都以原来的用户身份重新打开安装目录里的程序，带参数 `--install-failed`，只打开一次。两版都要认识这个参数：正常启动，再通知「安装没有完成，还是原来的版本」。不认识它的旧版照常启动。
4. 停下快速索引服务，装完再启动，规则照现在的。
5. 删掉另一版独有的文件：经典版删 `{app}\licenses\Rust.txt`，Rust 版删 `{app}\licenses\dotnet`。
6. 卸载时删 `%LOCALAPPDATA%\MyDesktop` 下的 `Switch` 和 `RustTrial`。

## 5. 换版本前的备份

放在 `<数据目录>\backups\<时间>-Switch\`，时间是本地时间 `yyyyMMdd-HHmmss-fff`。两版的备份列表都只看 `backups` 里的 `.json` 文件，不会把这个文件夹算进去，也不会清理它。

里面是下面这些文件，原来没有的就不放：

| 文件 | 内容 |
| --- | --- |
| `settings.json` | 分区和设置。由程序把内存里现在的设置写出来，不抄磁盘上可能没存完的 |
| `shortcut-categories.json` | 快捷方式分类表 |
| `sponsor-license.json` | 赞助版激活码 |
| `usage.json` | 图标打开次数 |
| `file-search.json` | 速览打开文件的次数 |
| `switch.json` | 这份备份的说明 |

```json
{
	"format": 1,
	"from": "classic",
	"fromVersion": "1.28.0",
	"to": "rust",
	"toVersion": "2.0.0",
	"time": "2027-02-01T10:20:30+08:00",
	"files": [{ "name": "settings.json", "size": 12345, "sha256": "64 位小写十六进制" }]
}
```

1. 备份之前先存一次设置。存不进去就停止换版本：换过去的那一版读的是磁盘上的，会少了最近的改动。
2. 先写进 `<时间>-Switch.partial`，每个文件写完再读回来核对，全部对上才改名成正式的名字，改好名以后整份再核对一次。没有改名的不算备份。同一毫秒已经有一份时不去动它，等下一毫秒。
3. 只有确实没有的文件才不放。打不开、查不到属性的不能当作没有。
4. 文件或文件夹被别的程序占着时，每 10 毫秒再试一次，最多等 2 秒。启动时读 `settings.json` 也一样，暂时打不开不算坏，不拿上一版盖掉。
5. 任何一步失败都删掉写了一半的并停止换版本。
6. 新备份写好以后，只留最近 5 份。系统时间往回拨过时，刚写的这一份也要留下。清理失败只记日志。没有换成的，刚写的这份删掉。
7. `format` 不是 1、`files` 里没有 `settings.json`、文件名带路径的，都不认。多出来的字段忽略。
8. `time` 是带时区的 ISO 8601，可以有小数秒。

### 恢复换版本前的设置

两版都在「设置 → 备份」列出这些备份，写明从哪一版换到哪一版、什么时间。恢复时：

1. 按 `switch.json` 核对大小和摘要，不对就停下，什么都不改。
2. 用户确认后，先把现在的设置按「恢复配置」（`Restore`）自动备份一份，备份不了就停下。
3. 正常退出，写入备份里的 `settings.json`。`LastRunVersion` 保持现在的值，免得误报更新。恢复平时的备份、导入配置文件时也一样。
4. 分类表和现在的不同时换成备份里的，原来的留作 `shortcut-categories.json.bak`。
5. 激活码和两份次数只在现在没有这个文件时才放回去。
6. 重新启动。

换版本时默认沿用现在的设置，不自动恢复。

## 6. 换过来以后的第一次启动

`settings.json` 的 `LastRunVersion` 是上次运行的版本，两版共用，启动后都写成自己的版本。启动时先看它，再做别的：

| `LastRunVersion` | 怎么处理 |
| --- | --- |
| 主版本号属于另一版 | 刚换过来。**不提示「已更新」**，改为提示「已换成格律 Rust 版 2.0.0」或「已换回经典版 1.28.0」 |
| 同一版，比自己低 | 提示「已更新」 |
| 同一版，不比自己低 | 不提示 |
| 没有这一项 | 有配置文件的是 1.0.2 及以前的经典版。经典版提示「已更新」，Rust 版按刚换过来处理 |

属于另一版时，还要看有没有备份：最近一份换版本备份的 `to` 是自己、`fromVersion` 等于 `LastRunVersion`，说明是点按钮换的。否则是用户自己下载安装包装的，要在第一次保存之前补一份，`settings.json` 直接抄磁盘上的。补不上只记日志，照常启动。

## 7. 共用的 settings.json

两版读写同一个文件，用户随时会换来换去。**任何一版写出来的文件，另一版都要读得懂，再写回去时不丢东西。**

### 加新设置

1. **加新字段。** 每一版都把不认识的字段原样保留，保存时写回去。
2. **不给已有的选项加新值。** 已经发出去的版本遇到不认识的值，会把整份配置当成损坏。新选项这样写：旧字段写一个旧版认识、最接近的值，另加一个新字段记真正的选择，新字段只在旧字段还是那个值时有效。
3. **不扩大数字的范围，不改字段的含义、类型和名称。** 超出范围的数字会被改回允许的值。
4. 没有新字段时，行为和以前一样。
5. 不再使用的字段继续按原来的含义写出，直到两版都不读它。

现成的例子：

| 新选项 | 旧字段写成 | 新字段 |
| --- | --- | --- |
| 背景是液态玻璃 | `DefaultBackground` 写 `Blur`，分区是 `Background` | `DefaultGlass` 写 `true`，分区是 `Glass` |
| 空格预览用格律内置的 | `PreviewTool` 写 `None` | `UseBuiltInPreview` 写 `true` |
| 图标大小 40 | `IconSize` 写最接近的一档 | `IconSizeDip` 写 `40` |

### 每一层都要保留不认识的字段

| 位置 | 说明 |
| --- | --- |
| 最外层 | |
| `PrivacyAreas` 和里面四个区域 | 复制一份时也要带上 |
| `CustomOverlayHandlers` 的每一项 | |
| `GlassMaterial`、`GlassLibrary` 的每一项、分区的 `GlassMaterial` | `Version` 固定是 1，改了旧版会丢掉整个材质。新参数用新字段 |
| `GlassQuality` | 换成别的档位时也带上 |
| `Fences` 的每一项 | |
| 分区的 `BoundsByDpi`、`LayoutByDisplay` 的每一项 | 重新记录同一个缩放比例、同一种显示器组合时带上原来的 |
| 分区的 `FreeCells` 的每一项 | 重新摆放图标时会整个重建，要给同一个图标带上原来的 |
| 分区的 `Smart` | 改筛选条件时带上原来的 |
| `Groups` 的每一项 | |
| `Rules` 的每一项 | |

- 比较两个材质、两组画质是不是同一个预设时，不看不认识的字段。
- 用户恢复默认、换成另一个材质预设、删除分区时，随那个对象一起去掉。
- 导出的材质文件只写认识的参数，另一版导入时才不会被拒绝。

### 遇到不认识的选项值

按约定不会出现，但用户可能手改文件，或者以后有人违反约定。读到时不能报错，也不能连累别的设置：

1. 这一项按「没有写」处理，用默认值。
2. 保存时原样写回去，直到用户在这一版里改了这一项。
3. 整数写成的选项值在范围以外时一样处理。

### 两版各用各的字段

| 字段 | 谁用 |
| --- | --- |
| `SkippedVersion` | 只归经典版，值是 `v1.28.0` 这样的标签 |
| `SkippedRustVersion` | 只归 Rust 版，值是 `2.0.1` 这样的版本号 |
| `RuntimeNoticeDate`、`GlassPresetRevision`、`CategoryRulesMigrated`、`SnapGuidesDefaultedOff` | 做过一次的标记，没做过的那一版也要原样保留，新装时按经典版的默认值写 |
| `AutoCheckUpdates`、`LastUpdateCheck` | 共用，检查的都是自己的更新 |

### 新增字段登记

功能要两版同步，先在这里登记名称再写代码，免得两边各起一个名字。

| 字段 | 在哪一层 | 类型和默认值 | 含义 | 经典版 | Rust 版 |
| --- | --- | --- | --- | --- | --- |
| `SkippedRustVersion` | 最外层 | 字符串，默认没有 | 用户跳过的 Rust 版版本 | 只保留 | 待实现 |

### 另外几个文件

| 文件 | 约定 |
| --- | --- |
| `settings.json` | UTF-8。先写 `settings.json.tmp`，刷到磁盘再替换，换下来的留作 `settings.json.bak` |
| `shortcut-categories.json` | 用户会自己改，可以有注释和多余的逗号。已经有就不改写 |
| `sponsor-license.json` | `format` 固定是 1，公钥和停用名单两版相同 |
| `usage.json`、`file-search.json` | 格式照经典版的 `UsageStats.cs`、`FileSearchUsage.cs` |
| `backups\*.json` | 文件名里的原因只用现有六个：`Manual`、`Organize`、`DeleteFence`、`Restore`、`ApplyAppearance`、`ResetAll` |

## 8. 发布时的检查

两边的发布脚本都用 [EditionRules.ps1](../../../../installer/EditionRules.ps1) 里的检查，不要各写一份。点源 `InstallerFiles.ps1` 就会带上它，版本代号用 `classic`、`rust`：

| 函数 | 检查什么 |
| --- | --- |
| `Assert-EditionVersion <代号> <版本>` | 版本号属于这一版 |
| `Assert-EditionFile <代号> <路径> <版本>` | 签名证书、产品名称、产品版本 |
| `Assert-EditionInstaller <代号> <路径> <版本>` | 上面两项，再加在线安装包的文件名。写更新清单之前调用 |
| `Assert-ClassicLatest <GitHub 发行版>` | latest 是经典版 `v1.x.y`，返回它的版本 |

**经典版**

1. 项目版本号必须是 `1.x.y`。
2. 更新清单只接受名称是 `Partita-Setup-X.Y.Z.exe`、产品名称是 `Partita`、由原证书签名的安装包。
3. 发布前后 GitHub 的 latest 都必须是 `v1.x.y`，匿名再查一次。

**Rust 版**

1. 版本号必须是 `2.0.0` 以上。清单只接受 `Partita-Rust-Setup-X.Y.Z.exe`，产品名称是 `Partita Rust`。
2. 发行版用标签 `rust-vX.Y.Z`，创建和公开草稿时都要明确写 `make_latest=false`。GitHub 默认会把新公开的发行版当成 latest。
3. 固定标签 `rust` 是预发布。
4. 先传安装包，两处都能匿名下载、核对通过，再换清单，GitHub 的先换，镜像的后换。
5. 动 GitHub 之前记下 latest，做完每一步都核对它没有变。变了立即停下。
6. 清单的 `version` 不能比线上的低，线上 `recalled` 里有的不能少。

镜像要另外匿名只读开放 `releases/rust/*`，由麦格马戈登改一次桶策略。

## 改动记录

| 日期 | 改动 |
| --- | --- |
| 2027-01-01 | 第一版 |
