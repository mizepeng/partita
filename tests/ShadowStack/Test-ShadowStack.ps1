# 启动程序的 CET 影子堆栈标记：Windows PowerShell 5.1 和 PowerShell 7 都能跑，pwsh -NoProfile -File tests/ShadowStack/Test-ShadowStack.ps1
# 和打包用同样的参数发布两次，故意打开的要被拦下，照 csproj 打的要通过。再各装进一个只有这个程序的小安装包，核对安装包里的那一份。
# 不签名，不运行安装包，只用守护进程的空参数运行一次程序，确认打得开。
$ErrorActionPreference = 'Stop'
(Get-Process -Id $PID).PriorityClass = 'BelowNormal'
. (Join-Path $PSScriptRoot '..\..\installer\InstallerFiles.ps1')
$root = (Resolve-Path (Join-Path $PSScriptRoot '..\..')).Path
$output = Join-Path $root 'artifacts\shadow-stack'
$intermediate = Join-Path $output 'obj'
$targets = Join-Path $PSScriptRoot 'Harness.targets'
$failed = 0

function Publish-Program([string]$Name, [string[]]$More = @()) {
	$out = Join-Path $output $Name
	if (Test-Path -LiteralPath $out) { Remove-Item -LiteralPath $out -Recurse -Force }
	dotnet publish $project -c Release -r win-x64 --self-contained false -p:PublishSingleFile=true "-p:CustomAfterMicrosoftCommonTargets=$targets" `
			"-p:IntermediateOutputPath=$intermediate\" "-p:OutDir=$output\bin\" -p:NuGetAudit=false @More -o $out -nologo -v q | Out-Host
	if ($LASTEXITCODE) { throw "发布失败：$Name" }
	return Join-Path $out 'MyDesktop.exe'
}

function Check([bool]$Passed, [string]$What) {
	Write-Host "$(if ($Passed) { '通过' } else { '不符' })：$What"
	if (-not $Passed) { $script:failed++ }
}

function Test-Rejected([string]$Reason, [scriptblock]$Action) {
	try { & $Action | Out-Null }
	catch {
		if ($_.Exception.Message -notlike "*$Reason*") { throw }
		return $true
	}
	return $false
}

# 只装这一个程序的小安装包，返回 Inno 写的清单。
function New-Package([string]$Program) {
	$folder = Split-Path $Program
	$script = Join-Path $folder 'Package.iss'
	$manifest = Join-Path $folder 'Package.txt'
	[IO.File]::WriteAllText($script, @"
[Setup]
AppName=ShadowStack
AppVersion=1
DefaultDirName={tmp}
OutputDir=$folder
OutputBaseFilename=Package
OutputManifestFile=$manifest
[Files]
Source: "$Program"; DestDir: "{app}"
"@)
	$iscc = Join-Path $env:LOCALAPPDATA 'Programs\Inno Setup 6\ISCC.exe'
	if (-not (Test-Path $iscc)) { $iscc = Join-Path ([Environment]::GetFolderPath('ProgramFilesX86')) 'Inno Setup 6\ISCC.exe' }
	& $iscc /Q $script | Out-Host
	if ($LASTEXITCODE) { throw '编译小安装包失败' }
	return $manifest
}

Clear-AppHost $intermediate
$marked = Publish-Program 'on' @('-p:CETCompat=true')
Check (Test-Rejected 'CET 影子堆栈' { Assert-ShadowStackOff $marked }) '故意打开的被拦下'
# 接着用同一个 obj，上次打开着的启动程序还在，和打包前一样先删掉
Clear-AppHost $intermediate
$program = Publish-Program 'off'
Check (-not (Test-Rejected 'CET 影子堆栈' { Assert-ShadowStackOff $program })) '照 csproj 打的通过'
$bad = New-Package $marked
$good = New-Package $program
Check (Test-Rejected 'CET 影子堆栈' { Assert-PackedProgram $bad $marked }) '装进故意打开的，安装包被拦下'
Check (Test-Rejected '不是同一份' { Assert-PackedProgram $bad $program }) '编译目录里的是好的，装进去的是另一份，也被拦下'
Check (-not (Test-Rejected 'CET 影子堆栈' { Assert-PackedProgram $good $program })) '装进照 csproj 打的，安装包通过'
$guard = Start-Process -FilePath $program -ArgumentList '--guard' -PassThru -WindowStyle Hidden
Check $guard.WaitForExit(20000) "打得开，以 $($guard.ExitCode) 结束"
if ($failed) { throw "CET 标记测试不符 $failed 项" }
Write-Host '全部通过'
