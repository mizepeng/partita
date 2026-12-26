<#
.SYNOPSIS
	用独立入口在非输入桌面验证设置搜索。结果和窗口截图保存在 artifacts/settings-search 下。
#>
$ErrorActionPreference = 'Stop'
$root = (Resolve-Path (Join-Path $PSScriptRoot '..\..')).Path
$output = Join-Path $root 'artifacts\settings-search'
$build = Join-Path $output 'harness'
$targets = Join-Path $PSScriptRoot 'Harness.targets'
$project = Join-Path $root 'src\MyDesktop\MyDesktop.csproj'
dotnet build $project -c Release "-p:CustomAfterMicrosoftCommonTargets=$targets" '-p:StartupObject=MyDesktop.Tests.SettingsSearchChecks' `
		"-p:OutDir=$build\" "-p:IntermediateOutputPath=$build\obj\" -p:NuGetAudit=false -p:UseAppHost=false -v:q --nologo
if ($LASTEXITCODE) { throw '设置搜索测试编译失败' }

foreach ($lang in 'zh', 'en') {
	$report = Join-Path $output "result-$lang.log"
	[IO.File]::WriteAllText($report, '')
	$process = Start-Process -FilePath 'dotnet' -ArgumentList @('MyDesktop.dll', $lang, "`"$output`"") -WorkingDirectory $build -WindowStyle Hidden -PassThru
	if (-not $process.WaitForExit(90000)) {
		$process.Kill()
		throw "设置搜索测试超时 $lang"
	}
	Get-Content -LiteralPath $report -Encoding UTF8
	if ($process.ExitCode -ne 0 -or -not (Select-String -Path $report -Pattern '^PASS ' -Quiet)) {
		throw "设置搜索测试失败 $lang ($($process.ExitCode))"
	}
}
