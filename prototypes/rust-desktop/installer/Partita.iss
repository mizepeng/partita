; 格律 Rust 版的安装脚本，由同目录的 Build-Installer.ps1 编译。和经典版装在同一个位置、共用 AppId，约定见
; docs\dev\requirements\20270101-rust-release\contract.md。规则照 installer\MyDesktop.iss，改动时两份一起看，区别有这几处：
; 1. 程序不用 .NET 运行时，没有下载和安装它的步骤，也不分在线包、离线包
; 2. 从带离线许可文件的旧版升级时，把 .NET 的许可文件删掉
; 3. 附上程序用到的 Rust 库的许可
; 4. 图标、证书取仓库里原来的那份，中文界面文字用原来的 ChineseSimplified.isl
; 5. 让正在运行的退出以前，先用解压出来的新版自查能不能在这台电脑上运行，不能就不装
; 6. 安装界面、安装包的文件名和产品名称写明是 Rust 版
#define Repository AddBackslash(SourcePath) + "..\..\..\"
#ifndef PublishFrom
	#error 请用 Build-Installer.ps1 打包
#endif
#define PublishDir AddBackslash(PublishFrom)
#define AppVersion GetVersionNumbersString(PublishDir + "MyDesktop.exe")
#define AppVersion Copy(AppVersion, 1, RPos(".", AppVersion) - 1)
#define CertThumbprint GetSHA1OfFile(Repository + "installer\MyDesktop.cer")
; 要放进安装目录的文件一共多少字节，KeepOldVersion.iss 用它看空间够不够
#define NewFilesBytes FileSize(PublishDir + "MyDesktop.exe") + FileSize(PublishDir + "MyDesktop.DesktopMenu.msix")
#define NewFilesBytes NewFilesBytes + FileSize(PublishDir + "Components\Everything\Everything.exe")
#define NewFilesBytes NewFilesBytes + FileSize(PublishDir + "Components\Everything\Everything.lng")
#define NewFilesBytes NewFilesBytes + FileSize(PublishDir + "Components\Everything\License.txt")
#define NewFilesBytes NewFilesBytes + FileSize(PublishDir + "licenses\Rust.txt")

[Setup]
AppId={{26C2B19F-E49A-4CA1-B523-E8932B5A74F6}
; 产品显示名 2026-12-06 由「MyDesktop 桌面分区」改为英文 Partita、中文「格律」（见 [CustomMessages] 的 ProductName）；
; 程序文件名、AppId、数据目录都不变；安装包叫 Partita-Rust-Setup-
; 安装界面和「已安装的应用」里写明是 Rust 版，同一个位置也可能装的是经典版
AppName={cm:EditionName}
AppVersion={#AppVersion}
VersionInfoVersion={#AppVersion}
VersionInfoProductTextVersion={#AppVersion}
; AppName 按语言切换，编译时推不出文件属性里的说明和产品名称，要直接写
VersionInfoDescription=格律 Partita Rust Setup
VersionInfoProductName=Partita Rust
AppPublisher=Partita
AppCopyright=Copyright © {#GetDateTimeString('yyyy', '', '')} Partita
; 新装放 Partita 目录；已装的升级时沿用原来的目录（UsePreviousAppDir 默认开着），不搬家
DefaultDirName={autopf}\Partita
DisableProgramGroupPage=yes
PrivilegesRequired=admin
ArchitecturesAllowed=x64os
ArchitecturesInstallIn64BitMode=x64os
MinVersion=10.0
OutputDir=.
OutputBaseFilename=Partita-Rust-Setup-{#AppVersion}
SetupIconFile={#Repository}src\MyDesktop\Assets\app.ico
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
Name: "chs"; MessagesFile: "{#Repository}installer\ChineseSimplified.isl"

[CustomMessages]
; 安装界面自己的文字，en、chs 两份的键要成对（tools\Check-I18n.ps1 会检查）；ProductName 与程序里的 L.ProductName 一致
en.ProductName=Partita
chs.ProductName=格律
en.EditionName=Partita Rust
chs.EditionName=格律 Rust 版
en.CheckFailed=This version of Partita can't run on this PC. It may need a newer graphics driver. Nothing was changed, and the version you have keeps working.
chs.CheckFailed=这台电脑运行不了格律 Rust 版，可能是显卡驱动太旧。什么都没有改动，原来的版本可以接着用。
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
Source: "{#PublishDir}MyDesktop.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#PublishDir}MyDesktop.DesktopMenu.msix"; DestDir: "{app}"; Flags: ignoreversion
; 仅释放专属便携组件，不运行安装器，不创建快捷方式、开机项或服务。
Source: "{#PublishDir}Components\Everything\Everything.exe"; DestDir: "{app}\Components\Everything"; Flags: ignoreversion
Source: "{#PublishDir}Components\Everything\Everything.lng"; DestDir: "{app}\Components\Everything"; Flags: ignoreversion
Source: "{#PublishDir}Components\Everything\License.txt"; DestDir: "{app}\Components\Everything"; Flags: ignoreversion
Source: "{#PublishDir}licenses\Rust.txt"; DestDir: "{app}\licenses"; Flags: ignoreversion
Source: "{#Repository}installer\MyDesktop.cer"; DestDir: "{tmp}"; Flags: deleteafterinstall

[InstallDelete]
; 改名前的开始菜单和「发送到」快捷方式，升级时删掉，免得新旧两份并存
Type: files; Name: "{autoprograms}\MyDesktop 桌面分区.lnk"
Type: files; Name: "{usersendto}\MyDesktop 映射分区.lnk"
Type: files; Name: "{usersendto}\MyDesktop 智能分区.lnk"
; 从经典版换过来时，删掉只有它的离线包才有的 .NET 许可
Type: filesandordirs; Name: "{app}\licenses\dotnet"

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

; 安装前留底、装不成时换回原来的版本，和经典版共用一份
#include Repository + "installer\KeepOldVersion.iss"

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

// 覆盖安装或升级前，先用新版程序自查：建得出显卡设备才返回 0，20 秒内自己结束。不行就到此为止，这时正在运行的还没有退出。
// 再用它让正在运行的 MyDesktop 正常退出并恢复桌面图标，不论它是从哪里启动的，是经典版还是 Rust 版；
// 它退出时会关掉自己启动的 Everything 客户端。随后停掉格律自己的快速索引服务，再给现在的版本留底。
// 本函数在 Restart Manager 检查文件占用之前调用，两者都停掉后不会再出现「关闭应用程序」页
function PrepareToInstall(var NeedsRestart: Boolean): String;
var
	ResultCode: Integer;
begin
	ExtractTemporaryFile('MyDesktop.exe');
	if not Exec(ExpandConstant('{tmp}\MyDesktop.exe'), '--install-check 1', '', SW_HIDE, ewWaitUntilTerminated, ResultCode) or (ResultCode <> 0) then
	begin
		Log(Format('新版自查没有通过，结果 %d', [ResultCode]));
		Result := CustomMessage('CheckFailed');
		exit;
	end;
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
