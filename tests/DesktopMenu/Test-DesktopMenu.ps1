# 桌面右键菜单写不写注册表：pwsh -NoProfile -File tests/DesktopMenu/Test-DesktopMenu.ps1
# 本进程的「当前用户」注册表换成临时文件里的一份，扩展包的登记换成替身，不改真的注册表和右键菜单，不建窗口、不接管桌面。
# 右键真的弹出来是什么样，要在 Windows 10 和 Windows 11 的虚拟机里看。
# -Source  另一份源码的根目录，例如改坏的，用来确认检查抓得出问题
param([string]$Source)

$ErrorActionPreference = 'Stop'
$root = (Resolve-Path (Join-Path $PSScriptRoot '..\..')).Path
$Source = if ($Source) { (Resolve-Path -LiteralPath $Source).Path } else { $root }
$output = Join-Path $root 'artifacts\desktop-menu'
$work = Join-Path $output 'work'
if (Test-Path -LiteralPath $work) { Remove-Item -LiteralPath $work -Recurse -Force }
New-Item -ItemType Directory -Path $work | Out-Null
dotnet build (Join-Path $Source 'src\MyDesktop\MyDesktop.csproj') -c Release "-p:CustomAfterMicrosoftCommonTargets=$(Join-Path $PSScriptRoot 'Harness.targets')" `
		'-p:StartupObject=MyDesktop.Tests.DesktopMenuChecks' "-p:OutDir=$output\" "-p:IntermediateOutputPath=$output\obj\" -p:NuGetAudit=false -v:q --nologo
if ($LASTEXITCODE) { throw '桌面右键菜单的检查编译失败' }
$failed = foreach ($lang in 'zh', 'en') {
	$report = Join-Path $output "result-$lang.log"
	if (Test-Path -LiteralPath $report) { Remove-Item -LiteralPath $report }
	$process = Start-Process -FilePath (Join-Path $output 'MyDesktop.exe') -WorkingDirectory $output -WindowStyle Hidden -ArgumentList $lang, "`"$work`"", "`"$report`"" -PassThru
	if (-not $process.WaitForExit(60000)) { $process.Kill(); "$lang 超时" }
	elseif ($process.ExitCode) { "$lang 没有通过（$($process.ExitCode)）" }
	if (Test-Path -LiteralPath $report) { Get-Content -LiteralPath $report -Encoding UTF8 | Out-Host }
}
Remove-Item -LiteralPath $work -Recurse -Force
if ($failed) { throw "桌面右键菜单的检查失败：$($failed -join '，')" }
