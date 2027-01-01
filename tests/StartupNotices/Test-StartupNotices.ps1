# 启动时的通知要等启动动画播完再弹：pwsh -NoProfile -File tests/StartupNotices/Test-StartupNotices.ps1
# 整个进程都在新建的非输入桌面里运行，任务栏是替身，程序发出的通知由它接住，不会出现在用户的桌面上。不接管桌面图标，也不碰正式配置。
param([string[]]$Languages = @('zh', 'en'))
$ErrorActionPreference = 'Stop'
# 有人在用电脑，让着前台的程序
(Get-Process -Id $PID).PriorityClass = 'BelowNormal'
$root = (Resolve-Path (Join-Path $PSScriptRoot '..\..')).Path
$output = Join-Path $root 'artifacts\startup-notices'
$build = Join-Path $output 'harness'
$targets = Join-Path $PSScriptRoot 'Harness.targets'
$project = Join-Path $root 'src\MyDesktop\MyDesktop.csproj'
# 通知都要经过排队的那一处，不然启动动画播放时照样弹不出来
$direct = @(Get-ChildItem -LiteralPath (Join-Path $root 'src\MyDesktop') -Recurse -Filter *.cs | Select-String -Pattern '\.ShowBalloon\(')
if ($direct.Count -ne 1) { throw "直接弹通知的应该只有一处，实际 $($direct.Count) 处：$(($direct | ForEach-Object { "$($_.Filename):$($_.LineNumber)" }) -join '、')" }
dotnet build $project -c Release "-p:CustomAfterMicrosoftCommonTargets=$targets" "-p:StartupObject=MyDesktop.Services.FenceManager" `
		"-p:OutDir=$build\" "-p:IntermediateOutputPath=$build\obj\" -p:NuGetAudit=false -v:q --nologo
if ($LASTEXITCODE) { throw '启动通知测试编译失败' }
$runs = foreach ($language in $Languages) {
	$work = Join-Path ([IO.Path]::GetTempPath()) "partita-startup-notices-$([guid]::NewGuid().ToString('N'))"
	$report = Join-Path $output "result-$language.log"
	if (Test-Path -LiteralPath $report) { Remove-Item -LiteralPath $report }
	New-Item -ItemType Directory -Path $work | Out-Null
	$process = Start-Process -FilePath (Join-Path $build 'MyDesktop.exe') -WorkingDirectory $build -WindowStyle Hidden `
			-ArgumentList "`"$work`"", "`"$report`"", $language -PassThru
	[pscustomobject]@{ Language = $language; Work = $work; Report = $report; Process = $process }
}
$failed = @()
foreach ($run in $runs) {
	try {
		if (-not $run.Process.WaitForExit(180000)) { $run.Process.Kill($true); $failed += "$($run.Language)（超时）" }
		elseif ($run.Process.ExitCode -ne 0) { $failed += "$($run.Language)（$($run.Process.ExitCode)）" }
		if (Test-Path -LiteralPath $run.Report) { Get-Content -LiteralPath $run.Report -Encoding UTF8 }
	}
	finally {
		Remove-Item -LiteralPath $run.Work -Recurse -Force
	}
}
if ($failed) { throw "启动通知测试失败 $($failed -join '、')" }
