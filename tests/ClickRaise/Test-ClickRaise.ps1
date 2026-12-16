# 在非激活私有桌面上运行 #39 置顶回归，不启动常规应用入口。
$ErrorActionPreference = 'Stop'
$root = (Resolve-Path (Join-Path $PSScriptRoot '..\..')).Path
$output = Join-Path $root 'artifacts\click-raise\checks'
$targets = Join-Path $PSScriptRoot 'Harness.targets'
$project = Join-Path $root 'src\MyDesktop\MyDesktop.csproj'
dotnet build $project -c Release "-p:CustomAfterMicrosoftCommonTargets=$targets" "-p:StartupObject=MyDesktop.Services.FenceManager" `
		"-p:OutDir=$output" "-p:IntermediateOutputPath=$output/obj/" -p:NuGetAudit=false -v:q --nologo
if ($LASTEXITCODE) { throw '点击置顶回归编译失败' }
$process = Start-Process -FilePath (Join-Path $output 'MyDesktop.exe') -WorkingDirectory $output -WindowStyle Hidden -PassThru
if (-not $process.WaitForExit(45000)) { throw '点击置顶回归超时' }
Get-Content -LiteralPath (Join-Path $output 'result.log') -Encoding UTF8
if ($process.ExitCode -ne 0) { throw "点击置顶回归失败 ($($process.ExitCode))" }
