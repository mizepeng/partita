; 安装前给现在的版本留一份底，装到一半失败时完整换回来。经典版（MyDesktop.iss）和 Rust 版（prototypes\rust-desktop\installer\Partita.iss）
; 都包含这一份，规则只在这里改。约定见 docs\dev\requirements\20270101-rust-release\contract.md 第 4 节。
;
; Inno 6.7.3 中止安装时（出错、点「取消」、静默安装遇到占用）只删掉它新加的文件，不还原已经换掉的旧文件；
; 回滚时还会删掉本来就有的快捷方式、开机启动项和「已安装的应用」里的登记。DeinitializeSetup 在回滚之后才运行，所以在那里换回来。
; 安装程序被强制结束或者断电时 DeinitializeSetup 不会运行，留底留在磁盘上，由下一次安装接着用。
; 刚写的文件几秒以后才真正进磁盘，断电时还没写进去的，大小是对的，内容全是 0（虚拟机里断电实测）。所以留底写完、删掉留底以前，都要让它们先写进磁盘。
;
; 包含它以前要定义 NewFilesBytes（要放进安装目录的文件一共多少字节），并在 [CustomMessages] 里写好
; KeepNoSpace、KeepFailed、FileInUse、OldVersionBack、OldVersionNotBack、OldVersionDamaged。
#ifndef NewFilesBytes
	#error 包含 KeepOldVersion.iss 以前要定义 NewFilesBytes
#endif

[UninstallDelete]
; 断电或强制结束以后一直没有再安装过，留底还在
Type: filesandordirs; Name: "{app}\InstallBackup*"

[Code]
const
	KeptFolderName = 'InstallBackup';
	KeptListTitle = 'Partita-InstallBackup-1';
	// 除了要用的，再多留 32 MB 空间
	KeptSpareBytes = 33554432;
	// 文件被占着时隔这么多毫秒再试一次；动手之前最多等 15 秒，换回来时最多等 60 秒
	KeptRetryMs = 500;
	KeptCheckMs = 15000;
	KeptRestoreMs = 60000;
	KeptReadAccess = $80000000;
	KeptWriteAccess = $40000000;
	KeptDeleteAccess = $00010000;
	KeptShareAll = 7;
	KeptOpenExisting = 3;
	// Windows 的弹窗图标和 MB_TOPMOST
	BoxStopIcon = $10;
	BoxQuestionIcon = $20;
	BoxWarningIcon = $30;
	BoxInformationIcon = $40;
	BoxTopMost = $40000;
	// HWND_TOPMOST，以及 SWP_NOSIZE、SWP_NOMOVE、SWP_NOACTIVATE、SWP_NOOWNERZORDER。
	// 弹窗归向导管时，少了最后一个就报成功却放不上去（虚拟机实测）
	BoxAboveAll = -1;
	BoxStayInPlace = $213;
	BoxExtendedStyle = -20;
	BoxTopMostStyle = 8;
	// 系统的弹窗和任务对话框都是这个窗口类
	BoxClass = '#32770';
	// 等弹窗出来时隔这么多毫秒看一次，出来以后隔这么多毫秒看一次
	BoxWaitMs = 10;
	BoxWatchMs = 250;

type
	TKeptFile = record
		// 清单里的名字。程序文件就是相对安装目录的路径，留底的文件名是把其中的 \ 换成 _
		Name: String;
		Target: String;
		// 动手之前先确认没有被占着、删得掉
		MustBeFree: Boolean;
		// 留底时有没有这个文件，以及它的 SHA-256
		Existed: Boolean;
		Hash: String;
		// 留底时是哪一个文件，见 FileMark
		Mark: String;
		// 没有能用的留底：旧文件在这次安装以前就坏了，或者上次的留底坏了。没有装成时换不回来
		Lost: Boolean;
		// 已经是原来的样子，不用再换
		Back: Boolean;
		// 换上的新文件确认写进磁盘了
		Flushed: Boolean;
	end;
	// 「已安装的应用」里的一项，Kind 是 s（文字）或 d（数字）
	TKeptValue = record
		Kind: String;
		Name: String;
		Data: String;
	end;
	// Windows 的 BY_HANDLE_FILE_INFORMATION，时间拆成低位和高位
	TKeptFileInfo = record
		Attributes: Longword;
		CreatedLow: Longword;
		CreatedHigh: Longword;
		ReadLow: Longword;
		ReadHigh: Longword;
		WrittenLow: Longword;
		WrittenHigh: Longword;
		Volume: Longword;
		SizeHigh: Longword;
		SizeLow: Longword;
		Links: Longword;
		IndexHigh: Longword;
		IndexLow: Longword;
	end;

var
	KeptFiles: array of TKeptFile;
	KeptValues: array of TKeptValue;
	KeptRoot: String;
	KeptFolder: String;
	// 留底齐全，可以用它换回来
	KeptReady: Boolean;
	// 现在的文件可能已经不是原来的版本：这一次开始换了，或者上一次没有装完
	FilesTouched: Boolean;
	KeptRun: String;
	KeptRunExisted: Boolean;
	KeptApproval: AnsiString;
	KeptApprovalExisted: Boolean;
	// 正弹着的窗口、用户正在用的别的程序的窗口。没有就是 0
	BoxWindow: HWND;
	BoxUserWindow: HWND;
	BoxTimer: UINT_PTR;
	BoxCallback: UINT_PTR;

function OpenFileHandle(FileName: String; Access, Share, Security, Creation, Flags, Template: Longword): Integer;
	external 'CreateFileW@kernel32.dll stdcall';
function CloseFileHandle(Handle: Integer): Integer;
	external 'CloseHandle@kernel32.dll stdcall';
function ReadFileInfo(Handle: Integer; var Info: TKeptFileInfo): Integer;
	external 'GetFileInformationByHandle@kernel32.dll stdcall';
function FlushFileHandle(Handle: Integer): Integer;
	external 'FlushFileBuffers@kernel32.dll stdcall';
// 和 Inno 的 CopyFile 一样，用这个是因为失败时能用 DLLGetLastError 查到原因
function CopyFileRaw(ExistingName, NewName: String; FailIfExists: Integer): Integer;
	external 'CopyFileW@kernel32.dll stdcall';
function MessageBoxRaw(Owner: HWND; Text, Caption: String; Kind: UINT): Integer;
	external 'MessageBoxW@user32.dll stdcall';
function SetWindowPos(Window, Above: HWND; Left, Top, Width, Height: Integer; Flags: UINT): Integer;
	external 'SetWindowPos@user32.dll stdcall';
function GetWindowLong(Window: HWND; Index: Integer): Longint;
	external 'GetWindowLongW@user32.dll stdcall';
function IsWindowVisible(Window: HWND): Integer;
	external 'IsWindowVisible@user32.dll stdcall';
function FindWindowEx(Parent, After: HWND; ClassName: String; Title: UINT_PTR): HWND;
	external 'FindWindowExW@user32.dll stdcall';
function GetForegroundWindow: HWND;
	external 'GetForegroundWindow@user32.dll stdcall';
function SetForegroundWindow(Window: HWND): Integer;
	external 'SetForegroundWindow@user32.dll stdcall';
function GetWindowThreadProcessId(Window: HWND; var ProcessId: DWORD): DWORD;
	external 'GetWindowThreadProcessId@user32.dll stdcall';
function GetCurrentProcessId: DWORD;
	external 'GetCurrentProcessId@kernel32.dll stdcall';
function SetTimer(Window: HWND; Id: UINT_PTR; Delay: UINT; Callback: UINT_PTR): UINT_PTR;
	external 'SetTimer@user32.dll stdcall';
function KillTimer(Window: HWND; Id: UINT_PTR): Integer;
	external 'KillTimer@user32.dll stdcall';

// 用户正在用的是不是别的程序的窗口，是就返回它，不是就返回 0
function OtherForegroundWindow: HWND;
var
	ProcessId: DWORD;
begin
	ProcessId := 0;
	Result := GetForegroundWindow;
	GetWindowThreadProcessId(Result, ProcessId);
	if ProcessId = GetCurrentProcessId then
		Result := 0;
end;

// 这个安装程序正显示着的弹窗，没有就返回 0。不能看活动窗口是哪个：换回原来版本的时候安装程序顾不上处理窗口消息，
// 用户这时切到别的程序，要等弹窗出来以后才轮到处理，弹窗马上被取消置顶，活动窗口也没有了（虚拟机实测）
function ShownBox: HWND;
var
	ProcessId: DWORD;
begin
	Result := 0;
	repeat
		Result := FindWindowEx(0, Result, BoxClass, 0);
		ProcessId := 0;
		GetWindowThreadProcessId(Result, ProcessId);
	until (Result = 0) or ((ProcessId = GetCurrentProcessId) and (IsWindowVisible(Result) <> 0));
end;

// 弹窗以前和弹着的时候由计时器调用。弹窗一出来，用户本来在用别的窗口、弹窗却成了当前窗口的，马上还回去，
// 不然正在打的回车、空格会按到弹窗的按钮上。随后一直看着，不在所有普通窗口上面就放上去：
// 卸载时的询问自己不会置顶，Inno 用的界面库在用户换到别的程序时也可能取消置顶
procedure BoxTick(Window: HWND; Message: UINT; Timer: UINT_PTR; Time: DWORD);
begin
	if BoxWindow = 0 then
	begin
		BoxWindow := ShownBox;
		if BoxWindow = 0 then
			exit;
		KillTimer(0, BoxTimer);
		BoxTimer := SetTimer(0, 0, BoxWatchMs, BoxCallback);
		if (BoxUserWindow <> 0) and (OtherForegroundWindow = 0) then
			SetForegroundWindow(BoxUserWindow);
	end;
	if GetWindowLong(BoxWindow, BoxExtendedStyle) and BoxTopMostStyle = 0 then
		SetWindowPos(BoxWindow, BoxAboveAll, 0, 0, 0, 0, BoxStayInPlace);
end;

// 弹窗以前调用，弹窗关掉以后调用 StopWatchingBox。KeepForeground 表示弹窗不能当当前窗口
procedure WatchBox(KeepForeground: Boolean);
begin
	BoxWindow := 0;
	BoxUserWindow := 0;
	if KeepForeground then
		BoxUserWindow := OtherForegroundWindow;
	if BoxCallback = 0 then
		BoxCallback := CreateCallback(@BoxTick);
	BoxTimer := SetTimer(0, 0, BoxWaitMs, BoxCallback);
end;

procedure StopWatchingBox;
begin
	KillTimer(0, BoxTimer);
end;

// 看得见的向导或者卸载进度窗口。弹窗归它管，就一定在它上面，它也点不动。静默安装时没有，返回 0，弹窗自己有任务栏按钮
function BoxOwner: HWND;
begin
	if IsUninstaller then
		Result := UninstallProgressForm.Handle
	else
		Result := StrToIntDef(ExpandConstant('{wizardhwnd}'), 0);
	if IsWindowVisible(Result) = 0 then
		Result := 0;
end;

// 命令行有没有要求不弹窗，和 Inno 一样只在静默时才算。用 /LOADINF 时看不到文件里怎么写的，也交给 Inno 判断
function MayBeSuppressed: Boolean;
var
	I: Integer;
begin
	Result := False;
	if IsUninstaller then
	begin
		if not UninstallSilent then
			exit;
	end
	else if not WizardSilent then
		exit;
	for I := 1 to ParamCount do
	begin
		if (CompareText(ParamStr(I), '/SUPPRESSMSGBOXES') = 0) or (Pos('/LOADINF=', Uppercase(ParamStr(I))) = 1) then
			Result := True;
	end;
end;

// 代替 Inno 的 MsgBox 和 SuppressibleMsgBox，文字、按钮、图标、标题和返回值都一样，只是一定看得到，又不抢键盘。
// Inno 的弹窗要当当前窗口，用户正在用别的窗口时 Windows 不让它当，它就留在那个窗口后面，最大化时完全看不到，只有任务栏图标在闪（虚拟机实测）。
// 这里放到所有普通窗口上面，不去当当前窗口。CanSuppress 为 False 时，不管命令行怎么写都要弹
function TellOnTop(Text: String; Kind: TMsgBoxType; Buttons: Integer; CanSuppress: Boolean; Default: Integer): Integer;
var
	Caption: String;
	Icon: UINT;
begin
	if CanSuppress and MayBeSuppressed then
	begin
		Result := SuppressibleMsgBox(Text, Kind, Buttons, Default);
		exit;
	end;
	case Kind of
		mbInformation: Icon := BoxInformationIcon;
		mbConfirmation: Icon := BoxQuestionIcon;
		mbError: Icon := BoxWarningIcon;
		mbCriticalError: Icon := BoxStopIcon;
	end;
	if IsUninstaller then
		Caption := SetupMessage(msgUninstallAppTitle)
	else
		Caption := SetupMessage(msgSetupAppTitle);
	Log('弹窗：' + #13#10 + Text);
	WatchBox(True);
	Result := MessageBoxRaw(BoxOwner, Text, Caption, Buttons or Icon or BoxTopMost);
	StopWatchingBox;
	case Result of
		IDOK: Log('弹窗里点了「确定」');
		IDRETRY: Log('弹窗里点了「重试」');
		IDCANCEL: Log('弹窗里点了「取消」');
		0:
			begin
				Log('没能自己弹窗，改用 Inno 的');
				Result := MsgBox(Text, Kind, Buttons);
			end;
	end;
end;

// 文件不存在或者现在读不了时返回空串
function FileHash(FileName: String): String;
begin
	Result := '';
	if not FileExists(FileName) then
		exit;
	try
		Result := GetSHA256OfFile(FileName);
	except
		Result := '';
	end;
end;

// 文件在磁盘上的编号、大小和修改时间，别的程序独占着、读不了内容时也查得到。查不到返回空串。
// Inno 换文件是删掉旧的再放上新的，换过以后编号就不一样了
function FileMark(FileName: String): String;
var
	Handle: Integer;
	Info: TKeptFileInfo;
begin
	Result := '';
	Handle := OpenFileHandle(FileName, 0, KeptShareAll, 0, KeptOpenExisting, 0, 0);
	if Handle = -1 then
		exit;
	if ReadFileInfo(Handle, Info) <> 0 then
		Result := IntToStr(Info.IndexHigh) + '-' + IntToStr(Info.IndexLow) + '-' + IntToStr(Info.SizeHigh) + '-' + IntToStr(Info.SizeLow)
				+ '-' + IntToStr(Info.WrittenHigh) + '-' + IntToStr(Info.WrittenLow);
	CloseFileHandle(Handle);
end;

// 现在的文件是不是和留底时一样。读得了就比内容，被独占着读不了就看是不是同一个文件
function IsUnchanged(I: Integer): Boolean;
var
	Hash: String;
begin
	Hash := FileHash(KeptFiles[I].Target);
	if Hash <> '' then
		Result := Hash = KeptFiles[I].Hash
	else
		Result := (KeptFiles[I].Mark <> '') and (FileMark(KeptFiles[I].Target) = KeptFiles[I].Mark);
end;

// 让刚写的文件真正写进磁盘。刚写完时可能正被杀毒软件读着，打不开就再试，最多半秒
function FlushFile(FileName: String): Boolean;
var
	Handle, Left: Integer;
	Code: Longint;
begin
	for Left := 5 downto 0 do
	begin
		Code := 0;
		Handle := OpenFileHandle(FileName, KeptWriteAccess, KeptShareAll, 0, KeptOpenExisting, 0, 0);
		if Handle = -1 then
			Code := DLLGetLastError
		else
		begin
			if FlushFileHandle(Handle) = 0 then
				Code := DLLGetLastError;
			CloseFileHandle(Handle);
		end;
		if ((Code <> 32) and (Code <> 33)) or (Left = 0) then
			break;
		Sleep(100);
	end;
	Result := Code = 0;
	if not Result then
		Log(Format('没能确认已经写进磁盘：%s，错误 %d', [FileName, Code]));
end;

// 读得出来，可是一看开头就知道坏了。断电时没来得及写进磁盘的文件从头就是 0，要换的文件开头都不是 0，程序开头是 MZ
function IsBroken(FileName: String): Boolean;
var
	Content: AnsiString;
begin
	Result := False;
	if not LoadStringFromLockedFile(FileName, Content) then
		exit;
	if ExtractFileExt(FileName) = '.exe' then
		Result := Copy(Content, 1, 2) <> 'MZ'
	else if Length(Content) > 0 then
		Result := Content[1] = #0;
end;

// 删不删得掉。Inno 换文件只是删掉旧的，不用读它，所以删得掉就换得了
function CanDelete(I: Integer): Boolean;
var
	Handle: Integer;
begin
	Handle := OpenFileHandle(KeptFiles[I].Target, KeptDeleteAccess, KeptShareAll, 0, KeptOpenExisting, 0, 0);
	Result := Handle <> -1;
	if Result then
		CloseFileHandle(Handle);
end;

// 这个错误码说明文件正被别的程序占着：共享冲突、一部分被锁住、正在删除、映射在内存里。
// 拒绝访问（5）要看删不删得掉：删不掉的是正在删除，或者没有权限换它，也当成占着
function IsBusyCode(I: Integer; Code: Longint): Boolean;
begin
	Result := (Code = 32) or (Code = 33) or (Code = 303) or (Code = 1224) or ((Code = 5) and not CanDelete(I));
end;

// 这个错误码说明文件读不出来，再等也不会好：校验出错、找不到扇区、读取失败、硬件错误、文件内容无效、设备读写错误、
// 文件或目录损坏、磁盘结构损坏，还有拒绝访问可是删得掉，也就是只缺读的权限
function IsDamageCode(I: Integer; Code: Longint): Boolean;
begin
	Result := (Code = 23) or (Code = 27) or (Code = 30) or (Code = 483) or (Code = 1006) or (Code = 1117) or (Code = 1392) or (Code = 1393)
			or ((Code = 5) and CanDelete(I));
end;

procedure MarkLost(I: Integer; Why: String);
begin
	KeptFiles[I].Lost := True;
	Log(Format('%s，没有能用的留底，这次没装成的话换不回来：%s', [Why, KeptFiles[I].Target]));
end;

procedure AddKeptFile(Name, Target: String; MustBeFree: Boolean);
var
	I: Integer;
begin
	I := GetArrayLength(KeptFiles);
	SetArrayLength(KeptFiles, I + 1);
	KeptFiles[I].Name := Name;
	KeptFiles[I].Target := Target;
	KeptFiles[I].MustBeFree := MustBeFree;
	KeptFiles[I].Existed := False;
	KeptFiles[I].Hash := '';
	KeptFiles[I].Mark := '';
	KeptFiles[I].Lost := False;
	KeptFiles[I].Back := True;
	KeptFiles[I].Flushed := False;
end;

// 快捷方式被占着不会让安装失败，不用先确认。已经列过的不再列
procedure AddShortcut(Folder, Name: String);
var
	I: Integer;
begin
	for I := 0 to GetArrayLength(KeptFiles) - 1 do
	begin
		if KeptFiles[I].Name = 'shortcuts\' + Name then
			exit;
	end;
	AddKeptFile('shortcuts\' + Name, ExpandConstant(Folder) + '\' + Name, False);
end;

// 两版的安装包会换掉或删掉的文件，都列在这里，第一个必须是主程序，第二个必须是 Everything.exe。一版独有的文件也要列上，换版本时才换得回来。
// 要换回哪些文件只认这里的清单，不认磁盘上留底清单里写的路径：安装目录可能不是管理员才能写的，安装程序却有管理员权限
procedure ListKeptFiles;
var
	I: Integer;
	Name: String;
begin
	SetArrayLength(KeptFiles, 0);
	// 这两个 .exe 被占着时，Inno 会让 Restart Manager 关掉占用它的程序，在 PrepareToInstall 之后，这里只要读得了就不拦
	AddKeptFile('MyDesktop.exe', KeptRoot + '\MyDesktop.exe', False);
	AddKeptFile('Components\Everything\Everything.exe', KeptRoot + '\Components\Everything\Everything.exe', False);
	AddKeptFile('MyDesktop.DesktopMenu.msix', KeptRoot + '\MyDesktop.DesktopMenu.msix', True);
	AddKeptFile('Components\Everything\Everything.lng', KeptRoot + '\Components\Everything\Everything.lng', True);
	AddKeptFile('Components\Everything\License.txt', KeptRoot + '\Components\Everything\License.txt', True);
	AddKeptFile('licenses\Rust.txt', KeptRoot + '\licenses\Rust.txt', True);
	AddKeptFile('licenses\dotnet\LICENSE.txt', KeptRoot + '\licenses\dotnet\LICENSE.txt', True);
	AddKeptFile('licenses\dotnet\ThirdPartyNotices.txt', KeptRoot + '\licenses\dotnet\ThirdPartyNotices.txt', True);
	// 卸载程序和它的记录，平时只有 unins000
	for I := 0 to 9 do
	begin
		Name := Format('unins%.3d', [I]);
		AddKeptFile(Name + '.dat', KeptRoot + '\' + Name + '.dat', True);
		AddKeptFile(Name + '.exe', KeptRoot + '\' + Name + '.exe', True);
		AddKeptFile(Name + '.msg', KeptRoot + '\' + Name + '.msg', True);
	end;
	// 快捷方式的名字跟着安装语言走。断电以后再装时可能换了语言，每种语言的都要列，改了名字也要把旧的留在这里
	AddShortcut('{autoprograms}', ExpandConstant('{cm:ProductName}.lnk'));
	AddShortcut('{usersendto}', ExpandConstant('{cm:SendToMap}.lnk'));
	AddShortcut('{usersendto}', ExpandConstant('{cm:SendToSmart}.lnk'));
	AddShortcut('{autoprograms}', '格律.lnk');
	AddShortcut('{usersendto}', '格律 映射分区.lnk');
	AddShortcut('{usersendto}', '格律 智能分区.lnk');
	AddShortcut('{autoprograms}', 'Partita.lnk');
	AddShortcut('{usersendto}', 'Partita - Folder zone.lnk');
	AddShortcut('{usersendto}', 'Partita - Smart zone.lnk');
	AddShortcut('{autoprograms}', 'MyDesktop 桌面分区.lnk');
	AddShortcut('{usersendto}', 'MyDesktop 映射分区.lnk');
	AddShortcut('{usersendto}', 'MyDesktop 智能分区.lnk');
end;

function KeptCopy(I: Integer): String;
var
	Name: String;
begin
	Name := KeptFiles[I].Name;
	StringChangeEx(Name, '\', '_', True);
	Result := KeptFolder + '\' + Name;
end;

function IsUninstallLog(I: Integer): Boolean;
begin
	Result := (Pos('unins', KeptFiles[I].Name) = 1) and (ExtractFileExt(KeptFiles[I].Name) = '.dat');
end;

function UninstallKey: String;
begin
	Result := 'Software\Microsoft\Windows\CurrentVersion\Uninstall\' + ExpandConstant('{#SetupSetting("AppId")}') + '_is1';
end;

procedure AddKeptValue(Kind, Name, Data: String);
var
	I: Integer;
begin
	I := GetArrayLength(KeptValues);
	SetArrayLength(KeptValues, I + 1);
	KeptValues[I].Kind := Kind;
	KeptValues[I].Name := Name;
	KeptValues[I].Data := Data;
end;

procedure KeepUninstallValues;
var
	Names: TArrayOfString;
	I: Integer;
	Text: String;
	Number: Cardinal;
begin
	SetArrayLength(KeptValues, 0);
	if not RegGetValueNames(HKLM64, UninstallKey, Names) then
		exit;
	for I := 0 to GetArrayLength(Names) - 1 do
	begin
		if RegQueryStringValue(HKLM64, UninstallKey, Names[I], Text) then
			AddKeptValue('s', Names[I], Text)
		else if RegQueryDWordValue(HKLM64, UninstallKey, Names[I], Number) then
			AddKeptValue('d', Names[I], IntToStr(Number))
		else
			Log(Format('留底：「已安装的应用」里的 %s 认不出类型，没有留', [Names[I]]));
	end;
end;

// 开机启动项和它在任务管理器里的开关。只有回滚会删掉它们，强制结束时不会，所以不用写到磁盘上。
// 桌面右键菜单的注册表项也会被回滚删掉，程序每次启动都会重写，不用管
procedure KeepUserValues;
begin
	KeptRunExisted := RegQueryStringValue(HKCU, 'Software\Microsoft\Windows\CurrentVersion\Run', 'MyDesktop', KeptRun);
	KeptApprovalExisted := RegQueryBinaryValue(HKCU, 'Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run', 'MyDesktop', KeptApproval);
end;

procedure PutValuesBack;
var
	I: Integer;
	Text: String;
	Bytes: AnsiString;
	Done: Boolean;
begin
	for I := 0 to GetArrayLength(KeptValues) - 1 do
	begin
		if KeptValues[I].Kind = 's' then
			Done := RegWriteStringValue(HKLM64, UninstallKey, KeptValues[I].Name, KeptValues[I].Data)
		else
			Done := RegWriteDWordValue(HKLM64, UninstallKey, KeptValues[I].Name, StrToInt64Def(KeptValues[I].Data, 0));
		if not Done then
			Log(Format('「已安装的应用」里的 %s 没能写回去', [KeptValues[I].Name]));
	end;
	if KeptRunExisted and (not RegQueryStringValue(HKCU, 'Software\Microsoft\Windows\CurrentVersion\Run', 'MyDesktop', Text) or (Text <> KeptRun)) then
	begin
		if not RegWriteStringValue(HKCU, 'Software\Microsoft\Windows\CurrentVersion\Run', 'MyDesktop', KeptRun) then
			Log('开机启动项没能写回去');
	end;
	if KeptApprovalExisted and (not RegQueryBinaryValue(HKCU, 'Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run', 'MyDesktop', Bytes)
			or (Bytes <> KeptApproval)) then
	begin
		if not RegWriteBinaryValue(HKCU, 'Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run', 'MyDesktop', KeptApproval) then
			Log('开机启动在任务管理器里的开关没能写回去');
	end;
end;

// 让换上的文件写进磁盘。两份脚本都在 [Run] 第一条的 BeforeInstall 里先调用一次，这时文件、快捷方式和卸载记录都已经写好，程序还没有启动：
// 程序跑起来以后，就打不开 MyDesktop.exe 来写了。删留底以前再调用一次，只补上次没写成的。
// 没有换过的文件不用写，它可能还被别的程序占着
procedure FlushNewFiles;
var
	I: Integer;
	Started, Failed: Boolean;
begin
	if not FilesTouched then
		exit;
	Started := False;
	Failed := False;
	for I := 0 to GetArrayLength(KeptFiles) - 1 do
	begin
		if not KeptFiles[I].Flushed and FileExists(KeptFiles[I].Target)
				and ((KeptFiles[I].Mark = '') or (FileMark(KeptFiles[I].Target) <> KeptFiles[I].Mark)) then
		begin
			if not Started then
				Log('让换上的文件写进磁盘');
			Started := True;
			KeptFiles[I].Flushed := FlushFile(KeptFiles[I].Target);
			Failed := Failed or not KeptFiles[I].Flushed;
		end;
	end;
	if Failed then
		Log('换上的文件写过了，有的没能确认')
	else if Started then
		Log('换上的文件都写进磁盘了');
end;

// 先让换上的文件写进磁盘，不然紧接着断电，新的没写进去，留底也没了。
// 再先删清单后删文件：只删掉一半时，剩下的不会被当成可用的留底
procedure DropKept;
var
	I: Integer;
begin
	FlushNewFiles;
	KeptReady := False;
	FilesTouched := False;
	if KeptRoot = '' then
		exit;
	for I := 1 to 6 do
	begin
		DeleteFile(KeptFolder + '\kept.txt');
		if DelTree(KeptRoot + '\' + KeptFolderName + '*', False, True, True) then
			break;
		Sleep(KeptRetryMs);
	end;
	if DirExists(KeptFolder) then
		Log('留底没能删干净，下次安装时再删：' + KeptFolder);
	// 换了目录安装又没有装成时，安装目录是为了放留底才建的。里面有东西就删不掉
	RemoveDir(KeptRoot);
	KeptRoot := '';
end;

// 读一份留底清单，核对它是不是这个安装目录的、是不是齐全，并且从留底到现在没有别的安装完成过。
// 安装快结束时才会改卸载记录（unins000.dat），它和留底里的一样，就说明那次没有装完，留底正是原来的版本；
// 不一样就是后来又装好过，留底已经过时，不能用。
// 没有过时，只是有几份坏了，而且现在的文件也不是原来的：AcceptLost 时其余的照用，坏的记成 Lost。整份不用的话，
// 新旧混着的文件会被当成原来的版本，没有装成时就说错了
function LoadKept(AcceptLost: Boolean): Boolean;
var
	Lines: TArrayOfString;
	I, J, P: Integer;
	Line, First, Second, Third: String;
	HasLog: Boolean;
begin
	Result := False;
	ListKeptFiles;
	SetArrayLength(KeptValues, 0);
	if not FileExists(KeptFolder + '\kept.txt') or not LoadStringsFromFile(KeptFolder + '\kept.txt', Lines) then
		exit;
	if (GetArrayLength(Lines) < 3) or (Lines[0] <> KeptListTitle) or (Lines[GetArrayLength(Lines) - 1] <> 'end')
			or (CompareText(Lines[1], 'root=' + KeptRoot) <> 0) then
	begin
		Log('上次的留底清单不完整，不用它：' + KeptFolder);
		exit;
	end;
	for I := 2 to GetArrayLength(Lines) - 2 do
	begin
		// file=摘要|编号|名字，原来没有这个文件时摘要是 -，文件坏了没有留底时是 ?；value=类型|名字|内容
		Line := Lines[I];
		P := Pos('=', Line);
		First := Copy(Line, P + 1, Length(Line));
		Line := Copy(Line, 1, P - 1);
		P := Pos('|', First);
		Second := Copy(First, P + 1, Length(First));
		First := Copy(First, 1, P - 1);
		P := Pos('|', Second);
		Third := Copy(Second, P + 1, Length(Second));
		Second := Copy(Second, 1, P - 1);
		if Line = 'file' then
		begin
			for J := 0 to GetArrayLength(KeptFiles) - 1 do
			begin
				if KeptFiles[J].Name = Third then
				begin
					KeptFiles[J].Existed := First <> '-';
					KeptFiles[J].Lost := First = '?';
					if KeptFiles[J].Existed and not KeptFiles[J].Lost then
						KeptFiles[J].Hash := First;
					KeptFiles[J].Mark := Second;
					KeptFiles[J].Back := False;
				end;
			end;
		end
		else if Line = 'value' then
			AddKeptValue(First, Second, Third);
	end;
	HasLog := False;
	for I := 0 to GetArrayLength(KeptFiles) - 1 do
	begin
		if not KeptFiles[I].Back then
		begin
			if IsUninstallLog(I) then
			begin
				HasLog := HasLog or KeptFiles[I].Existed;
				if (FileExists(KeptFiles[I].Target) <> KeptFiles[I].Existed) or (KeptFiles[I].Existed and not IsUnchanged(I)) then
				begin
					Log('留底以后又装好过别的版本，不用它：' + KeptFolder);
					exit;
				end;
			end;
			if KeptFiles[I].Existed and not KeptFiles[I].Lost and (FileHash(KeptCopy(I)) <> KeptFiles[I].Hash) and not IsUnchanged(I) then
			begin
				if not AcceptLost then
					exit;
				MarkLost(I, '上次的留底少了这个文件或者写坏了');
			end;
		end;
	end;
	if not HasLog then
	begin
		Log('上次的留底里没有卸载记录，认不出是不是最近的，不用它：' + KeptFolder);
		exit;
	end;
	Result := True;
end;

// 上一次没有装完就断电或被强制结束，而且留底还能用时返回 True，这次接着用它：现在的文件可能新旧混着，不能拿来留底。
// 留底也可能正被别的程序读着，暂时打不开，不能因此就当成坏的，多试几次，最后一次还读不了才算坏了
function FindKept: Boolean;
var
	I, Left: Integer;
begin
	Result := False;
	for I := 0 to 9 do
	begin
		KeptFolder := KeptRoot + '\' + KeptFolderName;
		if I > 0 then
			KeptFolder := KeptFolder + IntToStr(I);
		for Left := 5 downto 0 do
		begin
			if not FileExists(KeptFolder + '\kept.txt') then
				break;
			Result := LoadKept(Left = 0);
			if Result then
				exit;
			if Left > 0 then
				Sleep(KeptRetryMs);
		end;
	end;
end;

// 空间够不够放下留底和新版本。返回空串就是够
function CheckSpace: String;
var
	I: Integer;
	Size, Needed, Free, Total: Int64;
begin
	Result := '';
	Needed := {#NewFilesBytes};
	Needed := Needed + KeptSpareBytes;
	for I := 0 to GetArrayLength(KeptFiles) - 1 do
	begin
		if FileSize64(KeptFiles[I].Target, Size) then
			Needed := Needed + Size;
	end;
	if not GetSpaceOnDisk64(KeptRoot, Free, Total) then
	begin
		Log('查不到剩余空间，接着安装');
		exit;
	end;
	Log(Format('留底和安装要用 %d 字节，剩余 %d 字节', [Needed, Free]));
	if Free < Needed then
		Result := FmtMessage(CustomMessage('KeepNoSpace'), [ExtractFileDrive(KeptRoot), IntToStr((Needed + 1048575) div 1048576), IntToStr(Free div 1048576)]);
end;

// 把一个文件复制进留底，写进磁盘，再读回来核对，暂时读不了的隔一会儿再试，最多 5 秒。复制好了就记下摘要。
// 一直被占着，或者留底写不下来时返回 False，不能接着装。文件自己坏了、没被占着却读不出来时记成 Lost，返回 True：
// 它不会自己好，停在这里就永远装不上，而 Inno 换文件只是删掉旧的，不用读它
function CopyToKept(I: Integer): Boolean;
var
	Hash: String;
	Left: Integer;
	Code: Longint;
begin
	Result := True;
	for Left := 10 downto 0 do
	begin
		Code := 0;
		Hash := FileHash(KeptFiles[I].Target);
		if CopyFileRaw(KeptFiles[I].Target, KeptCopy(I), 0) = 0 then
			Code := DLLGetLastError
		// 试到最后还确认不了有没有写进磁盘，也算留好了：只有紧接着断电才用得上，不能因此装不了
		else if (Hash <> '') and (FlushFile(KeptCopy(I)) or (Left = 0)) and (FileHash(KeptCopy(I)) = Hash) then
		begin
			KeptFiles[I].Hash := Hash;
			KeptFiles[I].Mark := FileMark(KeptFiles[I].Target);
			exit;
		end;
		if (Hash = '') and IsDamageCode(I, Code) then
			break;
		if Left > 0 then
			Sleep(KeptRetryMs);
	end;
	if (Hash = '') and (Code <> 0) and not IsBusyCode(I, Code) then
	begin
		MarkLost(I, Format('文件坏了或者读不出来（错误 %d）', [Code]));
		exit;
	end;
	Log(Format('留底失败：%s，错误 %d', [KeptFiles[I].Target, Code]));
	Result := False;
end;

// 把现在的文件复制一份，逐个核对，最后才写清单：没有清单的不算留底。返回空串就是留好了，或者没有旧版本、不用留
function SaveKept: String;
var
	Lines: TArrayOfString;
	I, N: Integer;
	Found, Done: Boolean;
	Hash: String;
begin
	Result := '';
	Found := False;
	for I := 0 to GetArrayLength(KeptFiles) - 1 do
		Found := Found or FileExists(KeptFiles[I].Target);
	if not Found then
	begin
		Log('没有旧版本，不用留底');
		exit;
	end;
	Result := CheckSpace;
	if Result <> '' then
		exit;
	// 上次剩下的用不上了。删不掉也不挡住这次安装，换一个文件夹名
	DelTree(KeptRoot + '\' + KeptFolderName + '*', False, True, True);
	for I := 0 to 9 do
	begin
		KeptFolder := KeptRoot + '\' + KeptFolderName;
		if I > 0 then
			KeptFolder := KeptFolder + IntToStr(I);
		if not DirExists(KeptFolder) then
			break;
	end;
	if not ForceDirectories(KeptFolder) then
	begin
		Result := FmtMessage(CustomMessage('KeepFailed'), [KeptFolder]);
		exit;
	end;
	KeepUninstallValues;
	SetArrayLength(Lines, 2);
	Lines[0] := KeptListTitle;
	Lines[1] := 'root=' + KeptRoot;
	for I := 0 to GetArrayLength(KeptFiles) - 1 do
	begin
		KeptFiles[I].Existed := FileExists(KeptFiles[I].Target);
		KeptFiles[I].Back := False;
		Hash := '-';
		if KeptFiles[I].Existed then
		begin
			if IsBroken(KeptFiles[I].Target) then
				MarkLost(I, '文件内容坏了')
			else if not CopyToKept(I) then
			begin
				Result := FmtMessage(CustomMessage('KeepFailed'), [KeptFiles[I].Target]);
				exit;
			end;
			Hash := KeptFiles[I].Hash;
			if KeptFiles[I].Lost then
			begin
				Hash := '?';
				KeptFiles[I].Mark := FileMark(KeptFiles[I].Target);
			end;
		end;
		N := GetArrayLength(Lines);
		SetArrayLength(Lines, N + 1);
		Lines[N] := 'file=' + Hash + '|' + KeptFiles[I].Mark + '|' + KeptFiles[I].Name;
	end;
	for I := 0 to GetArrayLength(KeptValues) - 1 do
	begin
		N := GetArrayLength(Lines);
		SetArrayLength(Lines, N + 1);
		Lines[N] := 'value=' + KeptValues[I].Kind + '|' + KeptValues[I].Name + '|' + KeptValues[I].Data;
	end;
	N := GetArrayLength(Lines);
	SetArrayLength(Lines, N + 1);
	Lines[N] := 'end';
	Done := SaveStringsToUTF8File(KeptFolder + '\kept.new', Lines, False);
	if Done then
	begin
		FlushFile(KeptFolder + '\kept.new');
		Done := RenameFile(KeptFolder + '\kept.new', KeptFolder + '\kept.txt');
	end;
	if not Done then
	begin
		Result := FmtMessage(CustomMessage('KeepFailed'), [KeptFolder + '\kept.txt']);
		exit;
	end;
	// 改名也要先落到磁盘上，再开始换文件
	FlushFile(KeptFolder + '\kept.txt');
	KeptReady := True;
	Log('已经给现在的版本留底：' + KeptFolder);
end;

// Inno 换文件前要先删掉旧的，别的程序打开着又不允许删除时就会失败；留底还要读得了。用同样的权限打开一次，看现在行不行。
// 卸载记录是打开来接着写的，而且只试一次，别的程序只要打开着就会失败。返回 0 就是行，否则是系统错误码
function OpenCode(I: Integer): Longint;
var
	Access, Share: Longword;
	Handle: Integer;
begin
	Result := 0;
	if not FileExists(KeptFiles[I].Target) then
		exit;
	Access := KeptReadAccess;
	if KeptFiles[I].MustBeFree then
		Access := Access or KeptDeleteAccess;
	Share := KeptShareAll;
	if IsUninstallLog(I) then
		Share := 0;
	Handle := OpenFileHandle(KeptFiles[I].Target, Access, Share, 0, KeptOpenExisting, 0, 0);
	if Handle = -1 then
		Result := DLLGetLastError
	else
		CloseFileHandle(Handle);
end;

// 等要换的文件都松开。返回空串就是都没有被占着。文件坏了、读不出来的不用等，留底时再处理。
// 错误码认不准、又删不掉的，先等满 15 秒，还是一样就接着装：真被占着的话，Inno 换不了它，会停下来换回去，没有损失；
// 当成占着而停下，文件其实是坏的，就永远装不上了
function WaitUntilFree: String;
var
	I, Waited: Integer;
	Code: Longint;
	Busy: String;
begin
	Waited := 0;
	repeat
		Busy := '';
		for I := 0 to GetArrayLength(KeptFiles) - 1 do
		begin
			Code := OpenCode(I);
			if (Code = 0) or IsDamageCode(I, Code) then
				continue;
			if IsBusyCode(I, Code) or ((Waited < KeptCheckMs) and not CanDelete(I)) then
			begin
				Busy := KeptFiles[I].Target;
				break;
			end;
		end;
		if (Busy = '') or (Waited >= KeptCheckMs) then
			break;
		if Waited = 0 then
			Log(Format('被别的程序占着，等它松开：%s，错误 %d', [Busy, Code]));
		Sleep(KeptRetryMs);
		Waited := Waited + KeptRetryMs;
	until False;
	Result := '';
	if Busy <> '' then
	begin
		Log(Format('一直被占着，不装了：%s，错误 %d', [Busy, Code]));
		Result := FmtMessage(CustomMessage('FileInUse'), [Busy]);
	end;
end;

// 上次被强制结束或者断电时，Inno 解压到一半的临时文件会留在安装目录里。留底能不能用都要删
procedure DeleteUnpackedLeftovers;
begin
	DelTree(KeptRoot + '\is-*.tmp', False, True, False);
	DelTree(KeptRoot + '\Components\Everything\is-*.tmp', False, True, False);
	DelTree(KeptRoot + '\licenses\is-*.tmp', False, True, False);
	DelTree(KeptRoot + '\licenses\dotnet\is-*.tmp', False, True, False);
end;

// 补上一份留底，已经有的不动。现在的文件还是原来的，才能拿来补；不是的话，留底多半正被别的程序读着，等它松开，最多 5 秒，不能用现在的盖掉它。
// 文件坏了、补不了时记成 Lost，也返回 True
function CompleteCopy(I: Integer): Boolean;
var
	Hash: String;
	Left: Integer;
begin
	Hash := KeptFiles[I].Hash;
	for Left := 10 downto 0 do
	begin
		Result := FileHash(KeptCopy(I)) = Hash;
		if Result then
			exit;
		if IsUnchanged(I) then
		begin
			Log('补上留底：' + KeptFiles[I].Target);
			Result := CopyToKept(I) and (KeptFiles[I].Hash = Hash);
			KeptFiles[I].Hash := Hash;
			exit;
		end;
		if Left > 0 then
			Sleep(KeptRetryMs);
	end;
end;

// 上次换回来的途中被强制结束，或者没能全部换回来时，已经放回去的文件不再有留底，开始换之前要补上。返回空串就是齐了
function CompleteKept: String;
var
	I: Integer;
begin
	Result := '';
	for I := 0 to GetArrayLength(KeptFiles) - 1 do
	begin
		if KeptFiles[I].Existed and not KeptFiles[I].Lost and not CompleteCopy(I) then
		begin
			Result := FmtMessage(CustomMessage('KeepFailed'), [KeptFiles[I].Target]);
			exit;
		end;
	end;
end;

function HasAny(Pattern: String): Boolean;
var
	Found: TFindRec;
begin
	Result := FindFirst(Pattern, Found);
	if Result then
		FindClose(Found);
end;

// 上一次没有装完就断电或被强制结束：留底还在，或者有解压到一半的临时文件。没有留底功能的旧安装包只会剩下后一种
function WasInterrupted: Boolean;
begin
	Result := HasAny(KeptRoot + '\' + KeptFolderName + '*') or HasAny(KeptRoot + '\is-*.tmp') or HasAny(KeptRoot + '\Components\Everything\is-*.tmp');
end;

// 索引服务这时没有在运行，可是不是用户停掉的，装好以后也要启动。Automatic 是它登记为自动启动，用户停用了或者改成手动的不动
procedure StartServiceLater(Automatic: Boolean; var WasRunning: Boolean; Why: String);
begin
	if not Automatic or WasRunning then
		exit;
	Log('快速索引服务登记为自动启动，' + Why + '，装好以后启动它');
	WasRunning := True;
end;

// 在 PrepareToInstall 里、程序退出并停下服务以后调用：确认要换的文件没被占着、空间够用，再给现在的版本留底。
// 返回空串才能接着安装，否则是停下来的原因，这时还没有换任何文件。从「准备安装」页退回去再点「安装」会再调用一次。
// ServiceWasRunning 是结束以后要不要启动索引服务，上次没有装完或者 Everything.exe 坏了时会改成 True
function KeepOldVersion(ServiceIsAutomatic: Boolean; var ServiceWasRunning: Boolean): String;
begin
	if KeptReady and (CompareText(KeptRoot, ExpandConstant('{app}')) <> 0) then
		DropKept;
	if not KeptReady then
	begin
		KeptRoot := ExpandConstant('{app}');
		if WasInterrupted then
			StartServiceLater(ServiceIsAutomatic, ServiceWasRunning, '上一次没有装完，它被停下了');
		DeleteUnpackedLeftovers;
		if FindKept then
		begin
			Log('上一次没有装完，留底还在，接着用它：' + KeptFolder);
			KeptReady := True;
			FilesTouched := True;
		end
		else
			ListKeptFiles;
	end;
	KeepUserValues;
	Result := WaitUntilFree;
	if Result <> '' then
		exit;
	if KeptReady then
		Result := CompleteKept
	else
		Result := SaveKept;
	// 断电会把 Everything.exe 变成全 0，开机时服务就起不来
	if not KeptFiles[1].Existed or KeptFiles[1].Lost then
		StartServiceLater(ServiceIsAutomatic, ServiceWasRunning, '原来的 Everything.exe 坏了或者没有了，它起不来');
end;

// 把一个文件换回原来的样子，换成了返回 True
function PutFileBack(I: Integer): Boolean;
var
	Target: String;
begin
	Target := KeptFiles[I].Target;
	if not KeptFiles[I].Existed then
	begin
		Result := not FileExists(Target) or DeleteFile(Target);
		exit;
	end;
	Result := IsUnchanged(I);
	if Result or KeptFiles[I].Lost or (FileHash(KeptCopy(I)) <> KeptFiles[I].Hash) then
		exit;
	if FileExists(Target) and not DeleteFile(Target) then
		exit;
	ForceDirectories(ExtractFileDir(Target));
	// 安装目录里的直接改名放回去，磁盘满了也能成。快捷方式在别的位置，改名会带着安装目录的权限，用户自己就删不掉了，要用复制
	if Pos('shortcuts\', KeptFiles[I].Name) = 1 then
		CopyFile(KeptCopy(I), Target, False)
	else
		RenameFile(KeptCopy(I), Target);
	Result := FileHash(Target) = KeptFiles[I].Hash;
end;

// 把所有文件换回来，被占着的等一会儿再试。返回没能换回来的文件，每行一个。没有留底的等也没用，不算在里面，见 LostFiles
function PutFilesBack: String;
var
	I, Waited: Integer;
begin
	Waited := 0;
	repeat
		Result := '';
		for I := 0 to GetArrayLength(KeptFiles) - 1 do
		begin
			if not KeptFiles[I].Back then
			begin
				KeptFiles[I].Back := PutFileBack(I);
				if not KeptFiles[I].Back and not KeptFiles[I].Lost then
				begin
					if Result <> '' then
						Result := Result + #13#10;
					Result := Result + KeptFiles[I].Target;
				end;
			end;
		end;
		if (Result = '') or (Waited >= KeptRestoreMs) then
			break;
		if Waited = 0 then
			Log('这些文件暂时换不回去，等一会儿再试：' + Result);
		Sleep(KeptRetryMs);
		Waited := Waited + KeptRetryMs;
	until False;
end;

// 没有能用的留底、换不回来的文件，每行一个
function LostFiles: String;
var
	I: Integer;
begin
	Result := '';
	for I := 0 to GetArrayLength(KeptFiles) - 1 do
	begin
		if KeptFiles[I].Lost then
		begin
			if Result <> '' then
				Result := Result + #13#10;
			Result := Result + KeptFiles[I].Target;
		end;
	end;
end;

// 在 DeinitializeSetup 里最先调用。没有装完就换回原来的版本，换不全时说清楚现在是什么情况、该怎么办，返回 False，留底也留着。
// AlwaysTell：自动更新和换版本时不弹窗，可是文件新旧混着必须让用户知道，这时照样弹
function PutOldVersionBack(AlwaysTell: Boolean): Boolean;
var
	Left, Lost, Text: String;
begin
	Result := True;
	if not KeptReady or not FilesTouched then
	begin
		DropKept;
		exit;
	end;
	Log('没有装完，换回原来的版本');
	repeat
		Left := PutFilesBack;
		PutValuesBack;
		Lost := LostFiles;
		if (Left = '') and (Lost = '') then
		begin
			Log('已经换回原来的版本');
			DropKept;
			if not AlwaysTell then
				TellOnTop(CustomMessage('OldVersionBack'), mbInformation, MB_OK, True, IDOK);
			exit;
		end;
		if Lost <> '' then
			Log('这些文件在这次安装以前就坏了，没有能用的留底：' + Lost);
		if Left = '' then
		begin
			// 剩下的都是换不回来的，再试也没用，只说清楚
			Log('没能完整换回原来的版本，留底在 ' + KeptFolder + '，没换回来的：' + Lost);
			Text := FmtMessage(CustomMessage('OldVersionDamaged'), [Lost, CustomMessage('ProductName')]);
			TellOnTop(Text, mbCriticalError, MB_OK, not AlwaysTell, IDOK);
			break;
		end;
		if Lost <> '' then
			Left := Left + #13#10 + Lost;
		Log('没能完整换回原来的版本，留底在 ' + KeptFolder + '，没换回来的：' + Left);
		Text := FmtMessage(CustomMessage('OldVersionNotBack'), [Left, KeptFolder, CustomMessage('ProductName')]);
	until TellOnTop(Text, mbCriticalError, MB_RETRYCANCEL, not AlwaysTell, IDCANCEL) <> IDRETRY;
	Result := False;
end;

// 没能完整换回来时，主程序是不是已经是原来的那个
function OldProgramBack: Boolean;
begin
	Result := (GetArrayLength(KeptFiles) > 0) and KeptFiles[0].Back;
end;
