# 经典版换成 Rust 版的后台测试：pwsh -NoProfile -File tests/EditionSwitch/Test-EditionSwitch.ps1
# 不联网，不建新证书，不接管桌面，不碰正式配置，也不安装任何东西。安装包用系统自带的 csc 编译的小程序代替，下载来源在进程里模拟。
# 只读写 %TEMP% 里新建的目录，结束时删掉。中文、英文同时各跑一遍，截图和结果日志在 artifacts/edition-switch。
$ErrorActionPreference = 'Stop'
$root = (Resolve-Path (Join-Path $PSScriptRoot '..\..')).Path
$output = Join-Path $root 'artifacts\edition-switch'
$build = Join-Path $output 'harness'
$targets = Join-Path $PSScriptRoot 'Harness.targets'
$project = Join-Path $root 'src\MyDesktop\MyDesktop.csproj'
$work = Join-Path ([IO.Path]::GetTempPath()) "partita-edition-switch-$([guid]::NewGuid().ToString('N'))"
dotnet build $project -c Release "-p:CustomAfterMicrosoftCommonTargets=$targets" "-p:StartupObject=MyDesktop.Tests.EditionSwitchChecks" `
		"-p:OutDir=$build\" "-p:IntermediateOutputPath=$build\obj\" -p:NuGetAudit=false -v:q --nologo
if ($LASTEXITCODE) { throw '换版本的测试编译失败' }
New-Item -ItemType Directory -Path $work | Out-Null
try {
	Get-ChildItem -LiteralPath $output -File | Remove-Item
	$csc = Join-Path $env:SystemRoot 'Microsoft.NET\Framework64\v4.0.30319\csc.exe'
	$source = Join-Path $PSScriptRoot 'StandIn.cs'
	$version = ([xml][IO.File]::ReadAllText($project)).Project.PropertyGroup.Version | Where-Object { $_ }
	foreach ($standIn in @(@('rust', 'Partita Rust', '2.0.0'), @('classic', 'Partita', $version), @('preview', 'Rust 预览版', '2.0.0'))) {
		$info = Join-Path $work "$($standIn[0]).cs"
		[IO.File]::WriteAllText($info, @"
[assembly: System.Reflection.AssemblyProduct("$($standIn[1])")]
[assembly: System.Reflection.AssemblyVersion("$($standIn[2]).0")]
[assembly: System.Reflection.AssemblyInformationalVersion("$($standIn[2])")]
"@)
		& $csc -nologo -target:winexe -codepage:65001 "-out:$(Join-Path $work "$($standIn[0]).exe")" $source $info
		if ($LASTEXITCODE) { throw "代替安装包的 $($standIn[0]) 编译失败" }
		# 补到和真的安装包差不多大，截图里的大小才像样。程序后面多出来的内容不影响运行和版本信息
		$stream = [IO.File]::OpenWrite((Join-Path $work "$($standIn[0]).exe"))
		$stream.SetLength(5MB)
		$stream.Dispose()
	}
	$running = foreach ($lang in 'zh', 'en') {
		@{
			Lang = $lang
			Process = Start-Process -FilePath (Join-Path $build 'MyDesktop.exe') -WorkingDirectory $build -WindowStyle Hidden `
					-ArgumentList "`"$work`"", $lang, "`"$output`"" -PassThru
		}
	}
	$failed = foreach ($run in $running) {
		if (-not $run.Process.WaitForExit(90000)) { $run.Process.Kill(); "$($run.Lang) 超时" }
		elseif ($run.Process.ExitCode -ne 0) { "$($run.Lang) 没有通过（$($run.Process.ExitCode)）" }
		$report = Join-Path $output "result-$($run.Lang).log"
		if (Test-Path -LiteralPath $report) { Get-Content -LiteralPath $report -Encoding UTF8 | Out-Host }
	}
	if ($failed) { throw "换版本的测试失败：$($failed -join '，')" }
	Write-Host "截图：$output"
}
finally {
	Remove-Item -LiteralPath $work -Recurse -Force
}
