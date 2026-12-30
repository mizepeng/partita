# 配置保存的后台测试：pwsh -NoProfile -File tests/SettingsSave/Test-SettingsSave.ps1
# 只读写 %TEMP% 里新建的目录，不建窗口、不接管桌面，也不碰正式配置，结束时删掉那个目录。
$ErrorActionPreference = 'Stop'
$root = (Resolve-Path (Join-Path $PSScriptRoot '..\..')).Path
$output = Join-Path $root 'artifacts\settings-save'
$targets = Join-Path $PSScriptRoot 'Harness.targets'
$project = Join-Path $root 'src\MyDesktop\MyDesktop.csproj'
$work = Join-Path ([IO.Path]::GetTempPath()) "partita-settings-save-$([guid]::NewGuid().ToString('N'))"
dotnet build $project -c Release "-p:CustomAfterMicrosoftCommonTargets=$targets" "-p:StartupObject=MyDesktop.Tests.SettingsSaveChecks" `
		"-p:OutDir=$output\" "-p:IntermediateOutputPath=$output\obj\" -p:NuGetAudit=false -v:q --nologo
if ($LASTEXITCODE) { throw '配置保存测试编译失败' }
$report = Join-Path $output 'result.log'
if (Test-Path -LiteralPath $report) { Remove-Item -LiteralPath $report }
New-Item -ItemType Directory -Path $work | Out-Null
try {
	$process = Start-Process -FilePath (Join-Path $output 'MyDesktop.exe') -WorkingDirectory $output -WindowStyle Hidden -ArgumentList "`"$work`"", "`"$report`"" -PassThru
	if (-not $process.WaitForExit(120000)) { $process.Kill(); throw '配置保存测试超时' }
	if (Test-Path -LiteralPath $report) { Get-Content -LiteralPath $report -Encoding UTF8 }
	if ($process.ExitCode -ne 0) { throw "配置保存测试失败 ($($process.ExitCode))" }
}
finally {
	Remove-Item -LiteralPath $work -Recurse -Force
}
