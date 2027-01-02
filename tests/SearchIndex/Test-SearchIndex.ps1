# 断电弄坏的搜索索引自己重建：pwsh -NoProfile -File tests/SearchIndex/Test-SearchIndex.ps1
# 不启动真的 Everything（遇到坏索引会弹错误框、响提示音），由系统自带的 csc 编译的小程序代替。全部在新建的隐藏桌面里，不接管桌面，不碰正式配置。
# -Source    另一份源码的根目录，例如改之前的，用来确认检查抓得出问题
# -Samples   放着真的索引（*.db）的文件夹，只读。连同 -Rule 参照实现 rule.py 一起给时，逐个核对两边的判断一样
# -Only      只跑一个场景，写它的名字，例如「弹错误框」。改到一半时用
# -Time      只量时间：查索引、写进磁盘各要多久。量的时候旁边不要跑别的
param([string]$Source, [string]$Samples, [string]$Rule, [string]$Only, [switch]$Time)

$ErrorActionPreference = 'Stop'
$root = (Resolve-Path (Join-Path $PSScriptRoot '..\..')).Path
$Source = if ($Source) { (Resolve-Path -LiteralPath $Source).Path } else { $root }
$output = Join-Path $root 'artifacts\search-index'
$work = Join-Path $output 'work'
if (Test-Path -LiteralPath $work) { Remove-Item -LiteralPath $work -Recurse -Force }
New-Item -ItemType Directory -Path $work | Out-Null
Get-ChildItem -LiteralPath $output -File | Remove-Item

# 替身没有官方的签名和摘要，只放过核对程序文件这一处，别的都照原来的
$program = [IO.File]::ReadAllText((Join-Path $Source 'src\MyDesktop\Core\BundledEverything.cs'))
$verify = 'return File.Exists(Executable) && Matches(Executable, ProgramHash)'
if ($program.IndexOf($verify) -lt 0 -or $program.IndexOf($verify) -ne $program.LastIndexOf($verify)) { throw 'BundledEverything.cs 里核对程序文件的写法变了，检查也要跟着改' }
[IO.File]::WriteAllText((Join-Path $work 'BundledEverything.cs'), $program.Replace($verify, 'return File.Exists(Executable) || Matches(Executable, ProgramHash)'))

$build = Join-Path $work 'build'
dotnet build (Join-Path $Source 'src\MyDesktop\MyDesktop.csproj') -c Release "-p:CustomAfterMicrosoftCommonTargets=$(Join-Path $PSScriptRoot 'Harness.targets')" `
		'-p:StartupObject=MyDesktop.Services.FenceManager' "-p:IndexChecksWork=$work" "-p:OutDir=$build\" "-p:IntermediateOutputPath=$work\obj\" -p:NuGetAudit=false -v:q --nologo
if ($LASTEXITCODE) { throw '搜索索引的检查编译失败' }
$component = Join-Path $build 'Components\Everything'
New-Item -ItemType Directory -Path $component | Out-Null
$csc = Join-Path $env:SystemRoot 'Microsoft.NET\Framework64\v4.0.30319\csc.exe'
& $csc -nologo -target:winexe -codepage:65001 "-out:$(Join-Path $component 'Everything.exe')" (Join-Path $PSScriptRoot 'StandIn.cs')
if ($LASTEXITCODE) { throw '代替组件的小程序编译失败' }

if ($Time) {
	$process = Start-Process -FilePath (Join-Path $build 'MyDesktop.exe') -ArgumentList 'zh', "`"$output`"", '--time', "`"$work`"" -WindowStyle Hidden -PassThru
	if (-not $process.WaitForExit(180000)) { $process.Kill(); throw '量时间超时' }
	if ($process.ExitCode) { throw "量时间出错（$($process.ExitCode)）" }
	Get-Content -LiteralPath (Join-Path $output 'time.log') -Encoding UTF8
	return
}

# 中英文各用一份程序，同时跑
$running = foreach ($lang in 'zh', 'en') {
	$folder = Join-Path $work $lang
	Copy-Item -LiteralPath $build -Destination $folder -Recurse
	$arguments = @($lang, "`"$output`"", "`"$(if ($Samples) { (Resolve-Path -LiteralPath $Samples).Path })`"") + @(if ($Only) { "`"$Only`"" })
	@{ Lang = $lang; Process = Start-Process -FilePath (Join-Path $folder 'MyDesktop.exe') -ArgumentList $arguments -WindowStyle Hidden -PassThru }
}
$failed = foreach ($run in $running) {
	if (-not $run.Process.WaitForExit(180000)) { $run.Process.Kill(); "$($run.Lang) 超时" }
	elseif ($run.Process.ExitCode) { "$($run.Lang) 没有通过（$($run.Process.ExitCode)）" }
	$report = Join-Path $output "result-$($run.Lang).log"
	if (Test-Path -LiteralPath $report) { Get-Content -LiteralPath $report -Encoding UTF8 | Out-Host }
}
if ($Samples -and $Rule -and -not $failed) {
	$files = Get-ChildItem -LiteralPath $Samples -Filter '*.db' | Sort-Object Name
	[Console]::OutputEncoding = [Text.Encoding]::UTF8
	# 参照实现一行一个：坏或者好、原因、大小、文件名
	$said = @(python -I -X utf8 $Rule $files.FullName)
	$wanted = @{}
	for ($i = 0; $i -lt $files.Count; $i++) { $wanted[$files[$i].Name] = ($said[$i] -replace " $($files[$i].Length) .*$", '').Trim() }
	$different = foreach ($line in Get-Content -LiteralPath (Join-Path $output 'samples-zh.txt') -Encoding UTF8) {
		$name, $found = $line -split "`t"
		$found = $found -replace '，文件.*$', ''
		if ($found -ne $wanted[$name]) { "$name：这里说「$found」，参照实现说「$($wanted[$name])」" }
	}
	if ($different) { $failed = @($different) } else { Write-Host "$($files.Count) 份真的索引，判断和参照实现一样" }
}
if ($failed) { throw "搜索索引的检查失败：$($failed -join '，')" }
Write-Host "截图和结果：$output"
