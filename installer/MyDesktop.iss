; MyDesktop 安装程序（Inno Setup 6）：安装程序本体与桌面右键菜单扩展包，信任扩展包的签名证书，
; 电脑上没有不低于 RuntimeVersion（见下）的 .NET 10 桌面运行时时自动安装（在线包下载、离线包提取，保留已有旧版）。发行版用 installer\Build-Installer.ps1 生成：
; 它先发布程序、再用 ISCC 编译本脚本，最后给安装包签名（程序的自动更新只接受签过名的安装包）。
; 签名证书的公钥 MyDesktop.cer 随仓库放在本目录；更换签名证书后按 src\MyDesktop\ShellExtension\Pack-DesktopMenu.ps1 开头的命令重新导出覆盖它。

; 程序发布在哪个目录：默认 dist\发布；Build-Installer.ps1 打测试包时用 /DPublishFrom= 指定
#ifdef PublishFrom
  #define PublishDir AddBackslash(PublishFrom)
#else
  #define PublishDir AddBackslash(SourcePath) + "..\dist\发布\"
#endif
#define VerMajor
#define VerMinor
#define VerRev
#define VerBuild
#expr GetVersionComponents(PublishDir + "MyDesktop.exe", VerMajor, VerMinor, VerRev, VerBuild)
#define AppVersion Str(VerMajor) + "." + Str(VerMinor) + "." + Str(VerRev)
; 卸载时按指纹删除导入的证书；.cer 是 DER 格式，文件本身的 SHA-1 就是证书指纹
#define CertThumbprint GetSHA1OfFile(AddBackslash(SourcePath) + "MyDesktop.cer")
; 运行时固定版本并校验 SHA-256：电脑上已装的 10.x 都比 RuntimeVersion 旧（或一个都没有）时下载安装。
; 升级版本时同步更换运行时和许可归档的摘要：SHA-256 取自官方发布信息 https://builds.dotnet.microsoft.com/dotnet/release-metadata/10.0/releases.json
; （那里给的是 SHA-512，下载后核对 SHA-512 一致、签名有效，再自己算 SHA-256）
; 程序里也写了一份最低版本和下载链接（src\MyDesktop\Services\FenceManager.cs 的 MinimumRuntime、RuntimeDownloadUrl），低于它时启动后提示更新，要同步修改
#define RuntimeVersion "10.0.14"
#define RuntimeFile "windowsdesktop-runtime-" + RuntimeVersion + "-win-x64.exe"
#define RuntimeRoot "https://builds.dotnet.microsoft.com/dotnet"
#define RuntimeUrl RuntimeRoot + "/WindowsDesktop/" + RuntimeVersion + "/" + RuntimeFile
; 同版本基础运行时 zip 只用来提取 LICENSE.txt、ThirdPartyNotices.txt。SHA-512 来自上面的 releases.json。
#define NoticesSha512 "a176095f1db69b42c81acc60940744078d6bf2d2ac643e418342aa9c81889f4bd13e42f4621b131f9e77e4bc781ad46e375956219df9a4f979031d2a5a8d93cd"
#define RuntimeSha256 "91c2795a7b1e2480caa83fce9514dc2e2d21e277d9a297311faba6040bad7330"
; 要放进安装目录的文件一共多少字节，KeepOldVersion.iss 用它看空间够不够
#define NewFilesBytes FileSize(PublishDir + "MyDesktop.exe") + FileSize(PublishDir + "MyDesktop.DesktopMenu.msix")
#define NewFilesBytes NewFilesBytes + FileSize(PublishDir + "Components\Everything\Everything.exe")
#define NewFilesBytes NewFilesBytes + FileSize(PublishDir + "Components\Everything\Everything.lng")
#define NewFilesBytes NewFilesBytes + FileSize(PublishDir + "Components\Everything\License.txt")
#ifdef Offline
  #define NewFilesBytes NewFilesBytes + FileSize(PublishDir + "LICENSE.txt") + FileSize(PublishDir + "ThirdPartyNotices.txt")
#endif

[Setup]
AppId={{26C2B19F-E49A-4CA1-B523-E8932B5A74F6}
; 产品显示名 2026-12-06 由「MyDesktop 桌面分区」改为英文 Partita、中文「格律」（见 [CustomMessages] 的 ProductName）；
; 程序文件名、AppId、数据目录都不变；安装包叫 Partita-Setup-。原先另发的旧名副本 MyDesktop-Setup- 已于 2026-12-18 停发（见 InstallerFiles.ps1）
; 安装界面和「已安装的应用」里写明是经典版，同一个位置也可能装的是 Rust 版（见 docs/dev/requirements/20270101-rust-release/contract.md）
AppName={cm:EditionName}
AppVersion={#AppVersion}
VersionInfoVersion={#AppVersion}
VersionInfoProductTextVersion={#AppVersion}
; AppName 含按语言切换的常量，编译时推不出文件属性里的说明和产品名称，要直接写
VersionInfoDescription=格律 Partita Setup
VersionInfoProductName=Partita
AppPublisher=Partita
AppCopyright=Copyright © {#GetDateTimeString('yyyy', '', '')} Partita
#ifdef Offline
LicenseFile={#PublishDir}LICENSE.txt
#endif
; 新装放 Partita 目录；已装的升级时沿用原来的目录（UsePreviousAppDir 默认开着），不搬家
DefaultDirName={autopf}\Partita
DisableProgramGroupPage=yes
PrivilegesRequired=admin
ArchitecturesAllowed=x64os
ArchitecturesInstallIn64BitMode=x64os
MinVersion=10.0
OutputDir=..\dist\发布
OutputBaseFilename=Partita-Setup-{#AppVersion}
; 打进安装包的文件和摘要，Build-Installer.ps1 用它核对装进去的是不是查过的那一份程序
#ifdef Manifest
OutputManifestFile={#Manifest}
#endif
SetupIconFile=..\src\MyDesktop\Assets\app.ico
UninstallDisplayIcon={app}\MyDesktop.exe
UninstallDisplayName={cm:EditionName}
WizardStyle=modern
Compression=lzma2
SolidCompression=yes
; 升级时如果还有本程序的进程占用文件（如系统按需启动的右键菜单服务进程），直接结束它们
CloseApplications=force
; 开机自启、右键菜单扩展包都按用户注册，归运行安装程序的这个用户
UsedUserAreasWarning=no
; 按 Windows 显示语言选安装界面的语言，不弹选择框；不是中文时用 [Languages] 的第一种（英文）。
; 升级时沿用上次安装用的语言：之前的版本只有中文，老用户升级后仍是中文
LanguageDetectionMethod=uilanguage
ShowLanguageDialog=no
UsePreviousLanguage=yes

[Languages]
Name: "en"; MessagesFile: "compiler:Default.isl"
Name: "chs"; MessagesFile: "ChineseSimplified.isl"

[CustomMessages]
; 安装界面自己的文字，en、chs 两份的键要成对（tools\Check-I18n.ps1 会检查）；ProductName 与程序里的 L.ProductName 一致
en.ProductName=Partita
chs.ProductName=格律
en.EditionName=Partita Classic
chs.EditionName=格律 经典版
en.IndexServiceRemoveFailed=Partita could not remove its dedicated indexing service. Please check the service before reinstalling.
chs.IndexServiceRemoveFailed=格律专属索引服务移除失败，请在重新安装前检查服务状态。
en.IndexServiceStopFailed=Setup couldn't stop Partita's dedicated indexing service "Everything (PartitaSearch)", so its files can't be updated. Stop the service in Services (services.msc), then run Setup again.
chs.IndexServiceStopFailed=无法停止格律专属索引服务「Everything (PartitaSearch)」，它的文件无法更新。请在「服务」(services.msc) 里停止该服务，然后重新运行安装程序。
en.IndexServiceStartFailed=Partita's dedicated indexing service "Everything (PartitaSearch)" couldn't be restarted after setup. Start it in Services (services.msc), or restart your PC.
chs.IndexServiceStartFailed=安装后没能重新启动格律专属索引服务「Everything (PartitaSearch)」。请在「服务」(services.msc) 里启动它，或重启电脑。
en.AutoStartTask=Start automatically when I sign in
chs.AutoStartTask=开机自动启动
en.SendToMap=Partita - Folder zone
chs.SendToMap=格律 映射分区
en.SendToMapComment=Show the folder in a desktop zone
chs.SendToMapComment=把文件夹映射成桌面分区
en.SendToSmart=Partita - Smart zone
chs.SendToSmart=格律 智能分区
en.SendToSmartComment=Create a smart zone from the folder
chs.SendToSmartComment=用文件夹新建智能分区
en.ConfiguringMenu=Setting up the desktop context menu…
chs.ConfiguringMenu=正在配置桌面右键菜单…
en.RuntimeDownloadFailed=Couldn't download the .NET Desktop Runtime: %1
chs.RuntimeDownloadFailed=下载 .NET 桌面运行时失败：%1
en.CheckConnection=Check your internet connection and try again.
chs.CheckConnection=请检查网络连接后重试。
en.RuntimeExtractFailed=Couldn't extract or verify the bundled .NET Desktop Runtime. Download the offline installer again.
chs.RuntimeExtractFailed=无法解压或验证内置的 .NET 桌面运行时，请重新下载离线安装包。
en.RuntimeInstalling=Installing the .NET Desktop Runtime. Please wait…
chs.RuntimeInstalling=正在安装 .NET 桌面运行时，请稍候…
en.RuntimeInstallFailed=Couldn't install the .NET Desktop Runtime. Error code: %1
chs.RuntimeInstallFailed=安装 .NET 桌面运行时失败，错误代码：%1
en.RuntimeKeptOld=The .NET Desktop Runtime couldn't be updated. Setup will continue installing %1, which will use the older runtime already on this PC for now.
chs.RuntimeKeptOld=.NET 桌面运行时没有更新成功，将继续安装%1，暂时使用电脑上已有的旧版运行时。
en.RuntimeUpdateLater=After it starts, %1 will show a notification to download the new runtime.
chs.RuntimeUpdateLater=%1启动后会在通知区提示下载新版运行时。
en.KeepNoSpace=There isn't enough free space on %1. Setup needs %2 MB there, including a copy of your current version in case something goes wrong, and only %3 MB is free.%n%nNothing has been changed. Free up some space, then run Setup again.
chs.KeepNoSpace=%1 的空间不够。安装要用 %2 MB，其中包括给现在的版本留一份底，现在只剩 %3 MB。%n%n什么都没有改动。请腾出一些空间，再重新运行安装程序。
en.KeepFailed=Setup couldn't make a copy of your current version, so it stopped before replacing any files. This file couldn't be read or copied:%n%n%1%n%nClose any program that's using it, then run Setup again.
chs.KeepFailed=没能给现在的版本留一份底，所以还没开始换文件就停下了。下面这个文件读不了或者复制不了：%n%n%1%n%n请关闭正在使用它的程序，再重新运行安装程序。
en.FileInUse=Another program is using this file, so Setup can't replace it:%n%n%1%n%nNo files have been replaced. Close that program, then run Setup again.
chs.FileInUse=下面这个文件正被别的程序占用，没法更新：%n%n%1%n%n这次还没有换任何文件。请关闭占用它的程序，再重新运行安装程序。
en.OldVersionBack=Setup didn't finish. The version you had before has been put back, and you can keep using it.
chs.OldVersionBack=安装没有完成，已经换回原来的版本，可以接着用。
en.OldVersionNotBack=Setup didn't finish, and the version you had before couldn't be put back completely. These files couldn't be restored, usually because another program is still using them:%n%n%1%n%nOld and new files are mixed right now, so %3 may not open or work properly.%n%nClose the programs using these files, then click Retry. If that doesn't help, click Cancel, restart your PC, and run the %3 installer again. Your settings are safe. A copy of your previous version is in:%n%2
chs.OldVersionNotBack=安装没有完成，原来的版本也没能完整换回来。下面这些文件换不回去，多半是还被别的程序占用：%n%n%1%n%n现在新旧文件混在一起，%3可能打不开或者用不正常。%n%n请关闭占用它们的程序，然后点「重试」。还是不行就点「取消」，重启电脑，再运行一次%3的安装程序。你的设置没有丢，原来的文件留在：%n%2
en.OldVersionDamaged=Setup didn't finish, and the version you had before couldn't be put back completely. These files were already damaged or unreadable before Setup started, so there was no good copy to restore:%n%n%1%n%n%2 may not open or work properly. Run the %2 installer again to fix it. Your settings are safe.
chs.OldVersionDamaged=安装没有完成，原来的版本也没能完整换回来。下面这些文件在这次安装以前就已经坏了或者读不出来，没有好的可以换回去：%n%n%1%n%n%2可能打不开或者用不正常。请再运行一次%2的安装程序，装好就能接着用。你的设置没有丢。
en.DeleteDataTitle=Also delete %1's zone settings, logs and backups?
chs.DeleteDataTitle=是否同时删除%1的分区设置、日志和备份？
en.DeleteDataText=If you keep them, your zones will be back when you reinstall.
chs.DeleteDataText=保留的话，重新安装后分区可以接着使用。
en.KeepData=Keep
chs.KeepData=保留
en.DeleteData=Delete
chs.DeleteData=删除

[Tasks]
Name: "autostart"; Description: "{cm:AutoStartTask}"

[Files]
#ifdef Offline
; 微软安装程序已经压缩过，放到独立块中，只在需要安装时提取到临时目录
Source: "{#PublishDir}{#RuntimeFile}"; Flags: dontcopy nocompression
Source: "{#PublishDir}LICENSE.txt"; DestDir: "{app}\licenses\dotnet"; Flags: ignoreversion
Source: "{#PublishDir}ThirdPartyNotices.txt"; DestDir: "{app}\licenses\dotnet"; Flags: ignoreversion
#endif
Source: "{#PublishDir}MyDesktop.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#PublishDir}MyDesktop.DesktopMenu.msix"; DestDir: "{app}"; Flags: ignoreversion
; 仅释放专属便携组件，不运行安装器，不创建快捷方式、开机项或服务。
Source: "{#PublishDir}Components\Everything\Everything.exe"; DestDir: "{app}\Components\Everything"; Flags: ignoreversion
Source: "{#PublishDir}Components\Everything\Everything.lng"; DestDir: "{app}\Components\Everything"; Flags: ignoreversion
Source: "{#PublishDir}Components\Everything\License.txt"; DestDir: "{app}\Components\Everything"; Flags: ignoreversion
Source: "MyDesktop.cer"; DestDir: "{tmp}"; Flags: deleteafterinstall

[InstallDelete]
; 改名前的开始菜单和「发送到」快捷方式，升级时删掉，免得新旧两份并存
Type: files; Name: "{autoprograms}\MyDesktop 桌面分区.lnk"
Type: files; Name: "{usersendto}\MyDesktop 映射分区.lnk"
Type: files; Name: "{usersendto}\MyDesktop 智能分区.lnk"
; 从 Rust 版换回来时，删掉只有它才有的许可文件
Type: files; Name: "{app}\licenses\Rust.txt"
Type: dirifempty; Name: "{app}\licenses"

[Icons]
Name: "{autoprograms}\{cm:ProductName}"; Filename: "{app}\MyDesktop.exe"
; 「发送到」里的映射分区：资源管理器把选中的文件夹追加在参数后面（见 App.ParseFolders），卸载时随 [Icons] 一起删除
Name: "{usersendto}\{cm:SendToMap}"; Filename: "{app}\MyDesktop.exe"; Parameters: "--map-folder"; Comment: "{cm:SendToMapComment}"
; 「发送到」里的智能分区：同上，参数 --smart-folder，每个文件夹弹出智能分区的条件对话框
Name: "{usersendto}\{cm:SendToSmart}"; Filename: "{app}\MyDesktop.exe"; Parameters: "--smart-folder"; Comment: "{cm:SendToSmartComment}"

[Registry]
; 勾选开机自动启动时写当前用户的 Run 项，程序第一次启动时把它换成登录计划任务（跳板，见 src\MyDesktop\Core\AutoStart.cs）。
; 自动更新时不写：用户在程序里关掉开机自启后，静默升级不能又把它打开
Root: HKCU; Subkey: "Software\Microsoft\Windows\CurrentVersion\Run"; ValueType: string; ValueName: "MyDesktop"; ValueData: """{app}\MyDesktop.exe"" --autostart"; Tasks: autostart; Check: not IsAutoUpdate
; 卸载时删除开机自启（程序里也能开关，不论安装时是否勾选都要删），以及没有扩展包时程序退而写入的注册表右键菜单
Root: HKCU; Subkey: "Software\Microsoft\Windows\CurrentVersion\Run"; ValueName: "MyDesktop"; Flags: uninsdeletevalue
Root: HKCU; Subkey: "Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run"; ValueName: "MyDesktop"; Flags: uninsdeletevalue dontcreatekey
Root: HKCU; Subkey: "Software\Classes\DesktopBackground\Shell\MyDesktop"; Flags: uninsdeletekey dontcreatekey

[Run]
; 信任右键菜单扩展包的签名证书，程序启动时会自动注册扩展包。
; 每次安装都会执行的只有这一条，要放在第一个：在它前面让换上的文件写进磁盘，那时程序还没有启动，见 KeepOldVersion.iss
Filename: "{sys}\certutil.exe"; Parameters: "-addstore -f TrustedPeople ""{tmp}\MyDesktop.cer"""; Flags: runhidden; StatusMsg: "{cm:ConfiguringMenu}"; BeforeInstall: FlushNewFiles
; 勾选开机自动启动时先删掉本用户已有的开机计划任务，只留刚写的 Run 项，由程序启动时换成计划任务：免得重启前两个都在、开机启动两次
Filename: "{sys}\WindowsPowerShell\v1.0\powershell.exe"; Parameters: "-NoProfile -NonInteractive -Command ""Get-ScheduledTask -TaskPath '\' -ErrorAction SilentlyContinue | Where-Object TaskName -eq 'MyDesktop 开机启动（{username}）' | Unregister-ScheduledTask -Confirm:$false"""; Flags: runhidden waituntilterminated; Tasks: autostart; Check: not IsAutoUpdate
Filename: "{app}\MyDesktop.exe"; Description: "{cm:LaunchProgram,{cm:ProductName}}"; Flags: nowait postinstall skipifsilent
; 程序自动更新时静默安装（参数 /autoupdate=1），装完以原来的用户身份重新启动它
Filename: "{app}\MyDesktop.exe"; Flags: nowait runasoriginaluser; Check: IsAutoUpdate

[UninstallRun]
; 先让程序正常退出（恢复桌面图标），再注销右键菜单扩展包、删除证书
Filename: "{app}\MyDesktop.exe"; Parameters: "--command exit"; Flags: runhidden waituntilterminated; RunOnceId: "ExitApp"
Filename: "{sys}\WindowsPowerShell\v1.0\powershell.exe"; Parameters: "-NoProfile -NonInteractive -Command ""Get-AppxPackage -Name MyDesktop.DesktopMenu | Remove-AppxPackage"""; Flags: runhidden waituntilterminated; RunOnceId: "RemoveMenuPackage"
Filename: "{sys}\certutil.exe"; Parameters: "-delstore TrustedPeople {#CertThumbprint}"; Flags: runhidden waituntilterminated; RunOnceId: "RemoveCertificate"
; 清理各用户的开机自启计划任务（跳板，以及 1.0.9 直接启动主程序的旧任务）
Filename: "{sys}\WindowsPowerShell\v1.0\powershell.exe"; Parameters: "-NoProfile -NonInteractive -Command ""Get-ScheduledTask -TaskPath '\' -ErrorAction SilentlyContinue | Where-Object TaskName -like 'MyDesktop 开机启动*' | Unregister-ScheduledTask -Confirm:$false"""; Flags: runhidden waituntilterminated; RunOnceId: "RemoveAutoStartTask"

[UninstallDelete]
; 只删除格律自己的索引和配置，不接触用户单独安装的 Everything。
Type: filesandordirs; Name: "{localappdata}\MyDesktop\Everything"
; 扩展包的注册记录，不删的话重装同一版本时程序会以为已经注册过
Type: files; Name: "{localappdata}\MyDesktop\desktop-menu-package.txt"
; 试用的 Rust 版和它复制的配置
Type: filesandordirs; Name: "{localappdata}\MyDesktop\RustTrial"
; 经典版和 Rust 版之间更换时下载的安装包
Type: filesandordirs; Name: "{localappdata}\MyDesktop\Switch"
Type: dirifempty; Name: "{localappdata}\MyDesktop"
; 自动更新时下载到临时目录的安装包
Type: filesandordirs; Name: "{%TEMP}\MyDesktop-Update"

; 安装前留底、装不成时换回原来的版本，和 Rust 版共用一份
#include "KeepOldVersion.iss"

[Code]
const
	SearchServiceName = 'Everything (PartitaSearch)';
	SC_MANAGER_CONNECT = $0001;
	SERVICE_QUERY_STATUS = $0004;
	SERVICE_START = $0010;
	SERVICE_STOP = $0020;
	SERVICE_CONTROL_STOP = 1;
	SERVICE_STOPPED = 1;
	SERVICE_STOP_PENDING = 3;
	SERVICE_RUNNING = 4;
	SC_STATUS_PROCESS_INFO = 0;
	SYNCHRONIZE = $00100000;
	ERROR_SERVICE_ALREADY_RUNNING = 1056;
	// 停止或启动快速索引服务最多等这么多轮，每轮 250 毫秒
	SearchServiceWaitRounds = 120;

type
	// SERVICE_STATUS_PROCESS；ControlService 只填前 7 个字段（SERVICE_STATUS），共用这一个结构
	TServiceStatusProcess = record
		ServiceType: Longword;
		CurrentState: Longword;
		ControlsAccepted: Longword;
		Win32ExitCode: Longword;
		ServiceSpecificExitCode: Longword;
		CheckPoint: Longword;
		WaitHint: Longword;
		ProcessId: Longword;
		ServiceFlags: Longword;
	end;

function OpenSCManager(MachineName, DatabaseName: String; Access: Longword): THandle;
	external 'OpenSCManagerW@advapi32.dll stdcall';
function OpenService(Manager: THandle; ServiceName: String; Access: Longword): THandle;
	external 'OpenServiceW@advapi32.dll stdcall';
function CloseServiceHandle(Handle: THandle): Integer;
	external 'CloseServiceHandle@advapi32.dll stdcall';
function QueryServiceStatusEx(Service: THandle; InfoLevel: Integer; var Status: TServiceStatusProcess; Size: Longword; var Needed: Longword): Integer;
	external 'QueryServiceStatusEx@advapi32.dll stdcall';
function ControlService(Service: THandle; Control: Longword; var Status: TServiceStatusProcess): Integer;
	external 'ControlService@advapi32.dll stdcall';
function StartService(Service: THandle; ArgCount: Longword; Args: Longword): Integer;
	external 'StartServiceW@advapi32.dll stdcall';
function OpenProcess(Access: Longword; InheritHandle: Integer; ProcessId: Longword): THandle;
	external 'OpenProcess@kernel32.dll stdcall';
function WaitForSingleObject(Handle: THandle; Milliseconds: Longword): Longword;
	external 'WaitForSingleObject@kernel32.dll stdcall';
function CloseHandle(Handle: THandle): Integer;
	external 'CloseHandle@kernel32.dll stdcall';

var
	DownloadPage: TDownloadWizardPage;
	// 安装前快速索引服务在运行、由本安装程序停下：装完（或安装中途退出时）要重新启动它
	SearchServiceWasRunning: Boolean;
	// 已经让正在运行的程序退出，还没有装完
	ProgramClosed: Boolean;

function SearchProgram: String;
begin
	Result := ExpandConstant('{app}\Components\Everything\Everything.exe');
end;

// 服务 ImagePath 指向本安装目录里的便携 Everything、以 -svc 运行，才是格律自己的快速索引服务（见 EverythingIndexService.IsOurs）。
// 用户自己装的 Everything、别的实例和别的目录都不碰
function SearchServiceImageIsOurs: Boolean;
var
	Image: String;
begin
	Result := False;
	if not RegQueryStringValue(HKLM64, 'SYSTEM\CurrentControlSet\Services\' + SearchServiceName, 'ImagePath', Image) then
		exit;
	Result := (Pos('"' + Lowercase(SearchProgram) + '" ', Lowercase(Image)) = 1) and (Pos(' -svc ', Lowercase(Image) + ' ') > 0);
end;

// 索引服务登记为自动启动。用户停用了或者改成手动时是 False
function SearchServiceIsAutomatic: Boolean;
var
	Start: Cardinal;
begin
	Result := SearchServiceImageIsOurs and RegQueryDWordValue(HKLM64, 'SYSTEM\CurrentControlSet\Services\' + SearchServiceName, 'Start', Start) and (Start = 2);
end;

// 卸载时要以管理员身份运行 Everything.exe 移除服务，除了 ImagePath 还要核对文件就是随包分发的那一份。
// 升级前停服务只经服务控制管理器操作、不运行它，不核对摘要：新版换了 Everything 时，已装的旧文件摘要本来就对不上
function OwnSearchService: Boolean;
begin
	Result := False;
	if not SearchServiceImageIsOurs or not FileExists(SearchProgram) then
		exit;
	Result := CompareText(GetSHA256OfFile(SearchProgram), 'F191F756996A14A11E5445FA7103D302EFD510CF2FBF920E6C0C8ED51D512E36') = 0;
end;

function QuerySearchService(Service: THandle; var Status: TServiceStatusProcess): Boolean;
var
	Needed: Longword;
begin
	Result := QueryServiceStatusEx(Service, SC_STATUS_PROCESS_INFO, Status, 36, Needed) <> 0;
end;

// 升级会覆盖 Everything.exe，服务开着时文件被占用，Restart Manager 也关不掉服务（1.23.0 手动安装停在「关闭应用程序」）。
// 在 PrepareToInstall 里先经服务控制管理器停掉格律自己的快速索引服务，等到 STOPPED、服务进程退出，Restart Manager 随后检查时就不再占用。
// 服务不存在、不是格律的或本来就停着时什么都不做；停不下来返回 False
function StopSearchService: Boolean;
var
	Manager, Service, Process: THandle;
	Status: TServiceStatusProcess;
	ProcessId: Longword;
	I: Integer;
begin
	Result := True;
	if not SearchServiceImageIsOurs then
		exit;
	Result := False;
	Manager := OpenSCManager('', 'ServicesActive', SC_MANAGER_CONNECT);
	if Manager = 0 then
	begin
		Log(Format('停止快速索引服务：连不上服务控制管理器，错误 %d', [DLLGetLastError]));
		exit;
	end;
	try
		Service := OpenService(Manager, SearchServiceName, SERVICE_QUERY_STATUS or SERVICE_STOP);
		if Service = 0 then
		begin
			Log(Format('停止快速索引服务：打不开服务，错误 %d', [DLLGetLastError]));
			exit;
		end;
		try
			if not QuerySearchService(Service, Status) then
			begin
				Log(Format('停止快速索引服务：查询状态失败，错误 %d', [DLLGetLastError]));
				exit;
			end;
			if Status.CurrentState = SERVICE_STOPPED then
			begin
				Log('快速索引服务没有运行，不用停止');
				Result := True;
				exit;
			end;
			// 原本就在停止中的不算在运行，装完不重新启动
			SearchServiceWasRunning := Status.CurrentState <> SERVICE_STOP_PENDING;
			ProcessId := Status.ProcessId;
			Log(Format('停止快速索引服务：当前状态 %d，进程 %d', [Status.CurrentState, ProcessId]));
			for I := 1 to SearchServiceWaitRounds do
			begin
				if Status.CurrentState = SERVICE_STOPPED then
					break;
				// 启动中的服务暂时不接受停止命令，下一轮再发
				if Status.CurrentState <> SERVICE_STOP_PENDING then
					ControlService(Service, SERVICE_CONTROL_STOP, Status);
				Sleep(250);
				if not QuerySearchService(Service, Status) then
					break;
			end;
			if Status.CurrentState <> SERVICE_STOPPED then
			begin
				Log(Format('停止快速索引服务：%d 秒内没有停下，状态 %d，错误 %d', [SearchServiceWaitRounds div 4, Status.CurrentState, DLLGetLastError]));
				exit;
			end;
			// 服务报告 STOPPED 后进程可能还没退出、仍占着 Everything.exe，等它退出再让 Restart Manager 检查
			if ProcessId <> 0 then
			begin
				Process := OpenProcess(SYNCHRONIZE, 0, ProcessId);
				if Process <> 0 then
				begin
					try
						if WaitForSingleObject(Process, 10000) <> 0 then
						begin
							Log(Format('停止快速索引服务：服务已停止，进程 %d 10 秒内没有退出', [ProcessId]));
							exit;
						end;
					finally
						CloseHandle(Process);
					end;
				end;
			end;
			Log('快速索引服务已停止');
			Result := True;
		finally
			CloseServiceHandle(Service);
		end;
	finally
		CloseServiceHandle(Manager);
	end;
end;

// 安装前由本安装程序停下的快速索引服务，装完或安装中途退出时重新启动；本来就停着或没有安装的保持原样
procedure RestartSearchService;
var
	Manager, Service: THandle;
	Status: TServiceStatusProcess;
	I: Integer;
	Started: Boolean;
begin
	if not SearchServiceWasRunning then
		exit;
	SearchServiceWasRunning := False;
	// 没有装成，原来的 Everything.exe 又是坏的
	if IsBroken(SearchProgram) then
	begin
		Log('Everything.exe 坏了，不启动快速索引服务');
		exit;
	end;
	Started := False;
	Manager := OpenSCManager('', 'ServicesActive', SC_MANAGER_CONNECT);
	if Manager <> 0 then
	begin
		try
			Service := OpenService(Manager, SearchServiceName, SERVICE_QUERY_STATUS or SERVICE_START);
			if Service <> 0 then
			begin
				try
					if (StartService(Service, 0, 0) <> 0) or (DLLGetLastError = ERROR_SERVICE_ALREADY_RUNNING) then
					begin
						for I := 1 to SearchServiceWaitRounds do
						begin
							if not QuerySearchService(Service, Status) then
								break;
							Started := Status.CurrentState = SERVICE_RUNNING;
							if Started or (Status.CurrentState = SERVICE_STOPPED) then
								break;
							Sleep(250);
						end;
					end
					else
						Log(Format('重新启动快速索引服务失败，错误 %d', [DLLGetLastError]));
				finally
					CloseServiceHandle(Service);
				end;
			end
			else
				Log(Format('重新启动快速索引服务：打不开服务，错误 %d', [DLLGetLastError]));
		finally
			CloseServiceHandle(Manager);
		end;
	end
	else
		Log(Format('重新启动快速索引服务：连不上服务控制管理器，错误 %d', [DLLGetLastError]));
	if Started then
		Log('快速索引服务已重新启动')
	else
	begin
		Log('快速索引服务没能重新启动');
		TellOnTop(CustomMessage('IndexServiceStartFailed'), mbError, MB_OK, True, IDOK);
	end;
end;

// 由程序的自动更新启动（命令行带 /autoupdate=1）
function IsAutoUpdate: Boolean;
begin
	Result := ExpandConstant('{param:autoupdate|0}') = '1';
end;

// 把 10.0.14 这样的版本号拆成三段数字；带预览版后缀（如 10.0.0-rc.2.25502.107）或格式不对时返回 False
function ParseRuntimeVersion(Name: String; var Major, Minor, Patch: Integer): Boolean;
var
	P: Integer;
begin
	Result := False;
	if Pos('-', Name) > 0 then
		Exit;
	P := Pos('.', Name);
	if P = 0 then
		Exit;
	Major := StrToIntDef(Copy(Name, 1, P - 1), -1);
	Delete(Name, 1, P);
	P := Pos('.', Name);
	if P = 0 then
		Exit;
	Minor := StrToIntDef(Copy(Name, 1, P - 1), -1);
	Delete(Name, 1, P);
	Patch := StrToIntDef(Name, -1);
	Result := (Major >= 0) and (Minor >= 0) and (Patch >= 0);
end;

// 是否已装 .NET 10 桌面运行时（预览版不算）；RequireMin 为 True 时要不低于 RuntimeVersion。
// 版本号逐段按数字比较，按字符串比较时 10.0.9 会比 10.0.14 大
function FindRuntime(RequireMin: Boolean): Boolean;
var
	FindRec: TFindRec;
	Major, Minor, Patch, MinMajor, MinMinor, MinPatch: Integer;
begin
	Result := False;
	if not ParseRuntimeVersion('{#RuntimeVersion}', MinMajor, MinMinor, MinPatch) then
		RaiseException('RuntimeVersion 格式不对：{#RuntimeVersion}');
	if FindFirst(ExpandConstant('{commonpf64}\dotnet\shared\Microsoft.WindowsDesktop.App\*'), FindRec) then
	begin
		try
			repeat
				if ((FindRec.Attributes and FILE_ATTRIBUTE_DIRECTORY) <> 0)
						and ParseRuntimeVersion(FindRec.Name, Major, Minor, Patch)
						and (Major = MinMajor)
						and (not RequireMin or (Minor > MinMinor) or ((Minor = MinMinor) and (Patch >= MinPatch))) then
					Result := True;
			until Result or not FindNext(FindRec);
		finally
			FindClose(FindRec);
		end;
	end;
end;

// 已装不低于 RuntimeVersion 的运行时就不用下载；只有更旧的 10.x 时也下载安装，和旧版并存，免得用户一直停在很旧的补丁版
function IsRuntimeInstalled: Boolean;
begin
	Result := FindRuntime(True);
end;

#ifdef Offline
// 离线包再分发微软运行时，交互安装通过许可页确认，静默部署须显式接受许可。自动更新只用在线包。
function InitializeSetup: Boolean;
begin
	Result := not WizardSilent or (ExpandConstant('{param:AcceptDotNetLicense|0}') = '1');
	if not Result then
		Log('离线静默安装前请先阅读 .NET 许可，接受后加 /AcceptDotNetLicense=1');
end;
#endif

procedure InitializeWizard;
begin
	DownloadPage := CreateDownloadPage(SetupMessage(msgWizardPreparing), SetupMessage(msgPreparingDesc), nil);
	DownloadPage.ShowBaseNameInsteadOfUrl := True;
end;

// 准备并静默安装运行时；失败时提示，电脑上一个 10.x 都没有时停在「准备安装」页，可以再点「安装」重试（见 NextButtonClick）
function InstallRuntime: Boolean;
var
	ResultCode: Integer;
begin
	Result := False;
#ifndef Offline
	DownloadPage.Clear;
	DownloadPage.Add('{#RuntimeUrl}', '{#RuntimeFile}', '{#RuntimeSha256}');
#endif
	DownloadPage.Show;
	try
		try
#ifdef Offline
			ExtractTemporaryFile('{#RuntimeFile}');
			if CompareText(GetSHA256OfFile(ExpandConstant('{tmp}\{#RuntimeFile}')), '{#RuntimeSha256}') <> 0 then
				RaiseException(CustomMessage('RuntimeExtractFailed'));
#else
			DownloadPage.Download;
#endif
			Result := True;
		except
#ifdef Offline
			Log(GetExceptionMessage);
			TellOnTop(CustomMessage('RuntimeExtractFailed'), mbCriticalError, MB_OK, True, IDOK);
#else
			if not DownloadPage.AbortedByUser then
				TellOnTop(FmtMessage(CustomMessage('RuntimeDownloadFailed'), [GetExceptionMessage]) + #13#10#13#10 + CustomMessage('CheckConnection'),
						mbCriticalError, MB_OK, True, IDOK);
#endif
		end;
		if Result then
		begin
			DownloadPage.SetText(CustomMessage('RuntimeInstalling'), '');
			DownloadPage.ProgressBar.Style := npbstMarquee;
			DownloadPage.ProgressBar.Show;
			// 3010 表示安装成功、需要重启才能完全生效，本程序不受影响
			Result := Exec(ExpandConstant('{tmp}\{#RuntimeFile}'), '/install /quiet /norestart', '', SW_HIDE, ewWaitUntilTerminated, ResultCode)
					and ((ResultCode = 0) or (ResultCode = 3010));
			if not Result then
				TellOnTop(FmtMessage(CustomMessage('RuntimeInstallFailed'), [IntToStr(ResultCode)]), mbCriticalError, MB_OK, True, IDOK);
		end;
	finally
		DownloadPage.ProgressBar.Style := npbstNormal;
		DownloadPage.Hide;
	end;
end;

function NextButtonClick(CurPageID: Integer): Boolean;
begin
	Result := True;
	if (CurPageID = wpReady) and not IsRuntimeInstalled then
	begin
		Result := InstallRuntime;
		// 已有旧版 10.x 时运行时没装上也照样安装 MyDesktop，不然连不上微软下载服务器的用户自动更新一直失败；
		// 程序启动后发现运行时过旧会在通知区提示下载（FenceManager.NotifyIfRuntimeOutdated）。静默安装时不弹窗
		if not Result and FindRuntime(False) then
		begin
			Log('运行时 {#RuntimeVersion} 没有装上，电脑上已有旧版 10.x，继续安装');
			TellOnTop(FmtMessage(CustomMessage('RuntimeKeptOld'), [CustomMessage('ProductName')]) + #13#10#13#10
					+ FmtMessage(CustomMessage('RuntimeUpdateLater'), [CustomMessage('ProductName')]), mbInformation, MB_OK, True, IDOK);
			Result := True;
		end;
	end;
end;

// 覆盖安装或升级前，用新版程序让正在运行的 MyDesktop 正常退出并恢复桌面图标，不论它是从哪里启动的，是经典版还是 Rust 版；
// 它退出时会关掉自己启动的 Everything 客户端。随后停掉格律自己的快速索引服务，再给现在的版本留底。
// 本函数在 Restart Manager 检查文件占用之前调用，两者都停掉后不会再出现「关闭应用程序」页
function PrepareToInstall(var NeedsRestart: Boolean): String;
var
	ResultCode: Integer;
begin
	ExtractTemporaryFile('MyDesktop.exe');
	ProgramClosed := True;
	Exec(ExpandConstant('{tmp}\MyDesktop.exe'), '--command exit', '', SW_HIDE, ewWaitUntilTerminated, ResultCode);
	if not StopSearchService then
		Result := CustomMessage('IndexServiceStopFailed')
	else
		Result := KeepOldVersion(SearchServiceIsAutomatic, SearchServiceWasRunning);
end;

procedure CurStepChanged(CurStep: TSetupStep);
begin
	// 从这里开始换文件
	if CurStep = ssInstall then
		FilesTouched := True;
	if CurStep = ssPostInstall then
	begin
		ProgramClosed := False;
		DropKept;
		RestartSearchService;
	end;
end;

// 没有装完（取消、出错、停服务超时）也要恢复安装前的样子。Inno 这时已经回滚完，可是不还原被换掉的文件，
// 要先用留底换回来，再启动停下的服务。
// 自动更新和换版本是静默安装，中止了用户看不到，也不会走到 [Run]：不论停在哪一步，都把刚退出的程序以原用户身份重新打开。
// 带 --install-failed 让它说明没有装成、还是原来的版本，以前的版本不认识这个参数，照常启动。
// 没能完整换回来时已经弹窗说明过：主程序是原来的就照常打开，不带这个参数，不是就不打开
procedure DeinitializeSetup;
var
	Complete: Boolean;
	Parameters: String;
	ResultCode: Integer;
begin
	Complete := PutOldVersionBack(IsAutoUpdate);
	RestartSearchService;
	if not ProgramClosed or not IsAutoUpdate then
		exit;
	if not Complete and not OldProgramBack then
	begin
		Log('主程序没能换回来，不重新打开');
		exit;
	end;
	Log('没有装完，重新打开原来的程序');
	Parameters := '';
	if Complete then
		Parameters := '--install-failed';
	if not ExecAsOriginalUser(ExpandConstant('{app}\MyDesktop.exe'), Parameters, '', SW_SHOWNORMAL, ewNoWait, ResultCode) then
		Log(Format('重新打开失败，错误 %d', [ResultCode]));
end;

// 卸载完成后询问是否一并删除分区设置、日志和备份，默认保留（重新安装后可以接着用）；静默卸载时一律保留。
// TaskDialogMsgBox 的 Buttons 只认 MB_YESNO 等基本取值，叠加 MB_DEFBUTTON2 会报「Invalid Buttons」；
// 任务对话框默认选中第一个按钮，所以「保留」放在前面（IDYES），选「删除」（IDNO）才删
procedure CurUninstallStepChanged(CurUninstallStep: TUninstallStep);
var
	DataDir: String;
	ExitCode, Answer: Integer;
begin
	// 服务可能是在安装后的任意时间启用，必须在卸载时检查归属并在移除文件之前处理。
	if CurUninstallStep = usUninstall then
	begin
		if OwnSearchService then
		begin
			if not Exec(SearchProgram, '-instance PartitaSearch -uninstall-service', ExtractFileDir(SearchProgram),
					SW_HIDE, ewWaitUntilTerminated, ExitCode) or (ExitCode <> 0) or OwnSearchService then
			begin
				Log('Could not remove the PartitaSearch indexing service.');
				TellOnTop(CustomMessage('IndexServiceRemoveFailed'), mbError, MB_OK, True, IDOK);
			end;
		end;
		exit;
	end;
	if CurUninstallStep <> usPostUninstall then
		exit;
	DataDir := ExpandConstant('{userappdata}\MyDesktop');
	if not DirExists(DataDir) or UninstallSilent then
		exit;
	// 用户确认卸载以后可能去用别的窗口了，这时它也会被整个挡住。任务对话框没有置顶的写法，显示出来以后由 BoxTick 放上去。
	// 刚确认过卸载，默认又是「保留」，所以系统让它当当前窗口时不用还回去
	WatchBox(False);
	Answer := TaskDialogMsgBox(FmtMessage(CustomMessage('DeleteDataTitle'), [CustomMessage('ProductName')]), CustomMessage('DeleteDataText'),
			mbConfirmation, MB_YESNO, [CustomMessage('KeepData'), CustomMessage('DeleteData')], 0);
	StopWatchingBox;
	if Answer = IDNO then
		DelTree(DataDir, True, True, True);
end;
