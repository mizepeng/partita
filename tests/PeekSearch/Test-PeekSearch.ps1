# 只在非活动桌面运行。模拟窗口消息和本机 HTTP 接口，不启动真实搜索工具。
$ErrorActionPreference = 'Stop'
$root = (Resolve-Path (Join-Path $PSScriptRoot '..\..')).Path
$folder = Join-Path $root 'artifacts\peek-search\checks'
$targets = Join-Path $PSScriptRoot 'Harness.targets'
$project = Join-Path $root 'src\MyDesktop\MyDesktop.csproj'
dotnet build $project -c Debug -t:CoreBuild "-p:CustomAfterMicrosoftCommonTargets=$targets" "-p:StartupObject=MyDesktop.Services.FenceManager" `
		"-p:OutDir=$folder/out/" "-p:IntermediateOutputPath=$folder/obj/" -p:NuGetAudit=false -v:q --nologo
if ($LASTEXITCODE) { throw '速览回归编译失败' }
$out = Join-Path $folder 'out'
foreach ($lang in 'zh', 'en') {
	$process = Start-Process -FilePath (Join-Path $out 'MyDesktop.exe') -ArgumentList $lang -WorkingDirectory $out -WindowStyle Hidden -PassThru
	if (-not $process.WaitForExit(30000)) { throw "速览回归超时 $lang" }
	Get-Content -LiteralPath (Join-Path $out 'result.log') -Encoding UTF8
	if ($process.ExitCode -ne 0) { throw "速览回归失败 $lang ($($process.ExitCode))" }
}
