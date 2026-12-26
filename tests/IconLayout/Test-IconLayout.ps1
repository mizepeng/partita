# 只在新建的非输入桌面里运行，使用独立的数据目录，不调用程序的接管入口。
$ErrorActionPreference = 'Stop'
$root = (Resolve-Path (Join-Path $PSScriptRoot '..\..')).Path
$output = Join-Path $root 'artifacts\icon-layout'
$targets = Join-Path $PSScriptRoot 'Harness.targets'
$project = Join-Path $root 'src\MyDesktop\MyDesktop.csproj'
dotnet build $project -c Release "-p:CustomAfterMicrosoftCommonTargets=$targets" "-p:StartupObject=MyDesktop.Services.FenceManager" `
		"-p:OutDir=$output" "-p:IntermediateOutputPath=$output/obj/" -p:NuGetAudit=false -v:q --nologo
if ($LASTEXITCODE) { throw '图标布局回归编译失败' }
foreach ($language in 'Chinese', 'English') {
	$process = Start-Process -FilePath (Join-Path $output 'MyDesktop.exe') -WorkingDirectory $output -WindowStyle Hidden -ArgumentList $language -PassThru
	if (-not $process.WaitForExit(45000)) { throw "图标布局回归超时 ($language)" }
	Get-Content -LiteralPath (Join-Path $output "$language.log") -Encoding UTF8
	if ($process.ExitCode -ne 0) { throw "图标布局回归失败 ($language)" }
}
