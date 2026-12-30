# 试用 Rust 版的后台测试：pwsh -NoProfile -File tests/RustTrial/Test-RustTrial.ps1
# 不联网，不建新证书，不接管桌面，也不碰正式配置。预览版用系统自带的 csc 编译的小程序代替，下载来源在进程里模拟。
# 只读写 %TEMP% 里新建的目录，结束时删掉。中文、英文各跑一遍，截图和结果日志在 artifacts/rust-trial。
$ErrorActionPreference = 'Stop'
$root = (Resolve-Path (Join-Path $PSScriptRoot '..\..')).Path
$output = Join-Path $root 'artifacts\rust-trial'
$build = Join-Path $output 'harness'
$targets = Join-Path $PSScriptRoot 'Harness.targets'
$project = Join-Path $root 'src\MyDesktop\MyDesktop.csproj'
$work = Join-Path ([IO.Path]::GetTempPath()) "partita-rust-trial-$([guid]::NewGuid().ToString('N'))"
dotnet build $project -c Release "-p:CustomAfterMicrosoftCommonTargets=$targets" "-p:StartupObject=MyDesktop.Tests.RustTrialChecks" `
		"-p:OutDir=$build\" "-p:IntermediateOutputPath=$build\obj\" -p:NuGetAudit=false -v:q --nologo
if ($LASTEXITCODE) { throw '试用 Rust 版的测试编译失败' }
New-Item -ItemType Directory -Path $work | Out-Null
try {
	Get-ChildItem -LiteralPath $output -File | Remove-Item
	$csc = Join-Path $env:SystemRoot 'Microsoft.NET\Framework64\v4.0.30319\csc.exe'
	$source = Join-Path $PSScriptRoot 'StandIn.cs'
	foreach ($standIn in @(@('stand-in.exe'), @('other.exe', '-define:OTHER'))) {
		& $csc -nologo -target:winexe -codepage:65001 "-out:$(Join-Path $work $standIn[0])" @($standIn | Select-Object -Skip 1) $source
		if ($LASTEXITCODE) { throw "代替预览版的 $($standIn[0]) 编译失败" }
	}
	foreach ($lang in 'zh', 'en') {
		$report = Join-Path $output "result-$lang.log"
		$process = Start-Process -FilePath (Join-Path $build 'MyDesktop.exe') -WorkingDirectory $build -WindowStyle Hidden -ArgumentList "`"$work`"", $lang, "`"$output`"" -PassThru
		if (-not $process.WaitForExit(120000)) { $process.Kill(); throw "试用 Rust 版的测试超时 $lang" }
		if (Test-Path -LiteralPath $report) { Get-Content -LiteralPath $report -Encoding UTF8 }
		if ($process.ExitCode -ne 0) { throw "试用 Rust 版的测试失败 $lang ($($process.ExitCode))" }
	}
	Write-Host "截图：$output"
}
finally {
	Remove-Item -LiteralPath $work -Recurse -Force
}
