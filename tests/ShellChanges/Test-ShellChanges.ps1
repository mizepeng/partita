# 角标变化通知的后台测试：pwsh -NoProfile -File tests/ShellChanges/Test-ShellChanges.ps1
# 整个进程都在新建的非输入桌面里运行，映射的文件夹是 %TEMP% 里新建的，资源管理器是替身。只发角标通知，传不到用户的桌面，也不碰正式配置。
param([string[]]$Languages = @('zh', 'en'))
$ErrorActionPreference = 'Stop'
# 有人在用电脑，让着前台的程序
(Get-Process -Id $PID).PriorityClass = 'BelowNormal'
$root = (Resolve-Path (Join-Path $PSScriptRoot '..\..')).Path
$output = Join-Path $root 'artifacts\shell-changes'
$build = Join-Path $output 'harness'
$targets = Join-Path $PSScriptRoot 'Harness.targets'
$project = Join-Path $root 'src\MyDesktop\MyDesktop.csproj'
dotnet build $project -c Release "-p:CustomAfterMicrosoftCommonTargets=$targets" "-p:StartupObject=MyDesktop.Services.FenceManager" `
		"-p:OutDir=$build\" "-p:IntermediateOutputPath=$build\obj\" -p:NuGetAudit=false -v:q --nologo
if ($LASTEXITCODE) { throw '角标通知测试编译失败' }
$failed = @()
foreach ($language in $Languages) {
	$work = Join-Path ([IO.Path]::GetTempPath()) "partita-shell-changes-$([guid]::NewGuid().ToString('N'))"
	$report = Join-Path $output "result-$language.log"
	if (Test-Path -LiteralPath $report) { Remove-Item -LiteralPath $report }
	New-Item -ItemType Directory -Path $work | Out-Null
	try {
		$process = Start-Process -FilePath (Join-Path $build 'MyDesktop.exe') -WorkingDirectory $build -WindowStyle Hidden `
				-ArgumentList "`"$work`"", "`"$report`"", $language -PassThru
		if (-not $process.WaitForExit(320000)) { $process.Kill($true); throw "角标通知测试超时 $language" }
		if (Test-Path -LiteralPath $report) { Get-Content -LiteralPath $report -Encoding UTF8 }
		if ($process.ExitCode -ne 0) { $failed += "$language ($($process.ExitCode))" }
	}
	finally {
		Remove-Item -LiteralPath $work -Recurse -Force
	}
}
if ($failed) { throw "角标通知测试失败 $($failed -join '、')" }
