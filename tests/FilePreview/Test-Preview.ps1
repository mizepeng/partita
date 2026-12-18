# 运行隔离的内置预览测试，不运行常规入口、不切换用户桌面。
param([switch] $Measure)
$ErrorActionPreference = 'Stop'
if ($Measure) { $env:PARTITA_PREVIEW_BENCH = '1' }
$root = (Resolve-Path (Join-Path $PSScriptRoot '..\..')).Path
$output = Join-Path $root 'artifacts\preview\harness'
$targets = Join-Path $PSScriptRoot 'Harness.targets'
$project = Join-Path $root 'src\MyDesktop\MyDesktop.csproj'
# 程序不带 Windows SDK 投影，预览改为手写 WinRT 调用。测试用投影的 MediaComposition 生成 mp4 测试文件，只在测试构建加回投影
dotnet build $project "-p:CustomAfterMicrosoftCommonTargets=$targets" "-p:StartupObject=MyDesktop.Tests.PreviewTests" `
		"-p:OutDir=$output" "-p:IntermediateOutputPath=$output/obj/" -p:IncludeWindowsSDKRefFrameworkReferences=true -p:NuGetAudit=false -v:q --nologo
if ($LASTEXITCODE) { throw '预览测试编译失败' }
foreach ($lang in 'zh', 'en') {
	$report = Join-Path $output "test-$lang.log"
	$process = Start-Process -FilePath (Join-Path $output 'MyDesktop.exe') -ArgumentList @(('"'+ $output + '"'), $lang) `
			-WorkingDirectory $output -WindowStyle Hidden -PassThru
	if (-not $process.WaitForExit(120000)) { throw '预览测试超时' }
	if (Test-Path -LiteralPath $report) { Get-Content -LiteralPath $report -Encoding UTF8 }
	if ($process.ExitCode -ne 0) { throw "预览测试失败 $lang ($($process.ExitCode))" }
}
