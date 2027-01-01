# 经典版和 Rust 版来回读写 settings.json 的后台测试：pwsh -NoProfile -File tests/SettingsRoundTrip/Test-SettingsRoundTrip.ps1
# 不建窗口，不接管桌面，也不碰正式配置。Rust 一侧在 artifacts 里的副本上编译，不改 Rust 源码目录。
# 结果里「不符」是经典版的错；「待补」是 Rust 一侧还没有按约定做到，平时只列出来，加 -Strict 时也算失败。
# -RustSource 换成别的工作区里的 prototypes\rust-desktop，可以测还没有合并的 Rust 代码；-ClassicOnly 只测经典版。
param(
	[string]$RustSource = (Join-Path $PSScriptRoot '..\..\prototypes\rust-desktop'),
	[switch]$ClassicOnly,
	[switch]$Strict
)
$ErrorActionPreference = 'Stop'
$root = (Resolve-Path (Join-Path $PSScriptRoot '..\..')).Path
$rust = (Resolve-Path -LiteralPath $RustSource).Path
$output = Join-Path $root 'artifacts\settings-round-trip'
$build = Join-Path $output 'harness'
$work = Join-Path $output 'work'
$targets = Join-Path $PSScriptRoot 'Harness.targets'
$project = Join-Path $root 'src\MyDesktop\MyDesktop.csproj'
$fixture = Join-Path $rust 'fixtures\settings-full.json'

function Invoke-Checks([string]$Mode) {
	$report = Join-Path $output "result-$Mode.log"
	$arguments = @($Mode, $work, $fixture, $report) | ForEach-Object { "`"$_`"" }
	$process = Start-Process -FilePath (Join-Path $build 'MyDesktop.exe') -WorkingDirectory $build -WindowStyle Hidden -ArgumentList $arguments -PassThru
	if (-not $process.WaitForExit(120000)) { $process.Kill(); throw "配置来回读写的测试超时 $Mode" }
	if (Test-Path -LiteralPath $report) { Get-Content -LiteralPath $report -Encoding UTF8 }
	if ($process.ExitCode -eq 3 -and -not $Strict) { return }
	if ($process.ExitCode -ne 0) { throw "配置来回读写的测试失败 $Mode ($($process.ExitCode))" }
}

dotnet build $project -c Release "-p:CustomAfterMicrosoftCommonTargets=$targets" "-p:StartupObject=MyDesktop.Tests.SettingsRoundTripChecks" `
		"-p:OutDir=$build\" "-p:IntermediateOutputPath=$build\obj\" -p:NuGetAudit=false -v:q --nologo
if ($LASTEXITCODE) { throw '配置来回读写的测试编译失败' }
if (Test-Path -LiteralPath $work) { Remove-Item -LiteralPath $work -Recurse }
Get-ChildItem -LiteralPath $output -File -Filter 'result-*.log' | Remove-Item
New-Item -ItemType Directory -Path $work | Out-Null
Invoke-Checks 'classic'
if ($ClassicOnly) { return }

$cargo = (Get-Command cargo -ErrorAction SilentlyContinue)?.Source
if (-not $cargo) { throw '找不到 cargo，先把它加进 PATH，或者用 -ClassicOnly 只测经典版' }
# 副本保持同样的相对位置，Rust 源码要用到仓库里的着色器、拼音表、致谢名单和证书。留着副本和编译结果，下次只编改过的
$copy = Join-Path $output 'rust'
$repository = Split-Path (Split-Path $rust)
foreach ($folder in 'prototypes\rust-desktop', 'src\MyDesktop\Assets', 'docs', 'installer') {
	$source = if ($folder -like 'prototypes*') { $rust } else { Join-Path $repository $folder }
	robocopy $source (Join-Path $copy $folder) /MIR /XD target artifacts /NFL /NDL /NJH /NJS /NP | Out-Null
	if ($LASTEXITCODE -ge 8) { throw "复制 $source 失败" }
}
$manifest = Join-Path $copy 'prototypes\rust-desktop\Cargo.toml'
$module = Join-Path $copy 'prototypes\rust-desktop\src\settings\mod.rs'
[IO.File]::AppendAllText($module, [IO.File]::ReadAllText((Join-Path $PSScriptRoot 'round_trip.rs')))
$env:CARGO_TARGET_DIR = Join-Path $output 'target'
$env:PARTITA_ROUND_TRIP_IN = Join-Path $work 'classic'
$env:PARTITA_ROUND_TRIP_OUT = Join-Path $work 'rust'
try {
	# 在副本的目录里运行，cargo 才读得到 .cargo\config.toml
	Push-Location (Split-Path $manifest)
	& $cargo test --quiet --locked round_trip::rewrite
	if ($LASTEXITCODE) { throw 'Rust 一侧编译或运行失败' }
}
finally {
	Pop-Location
	Remove-Item Env:\CARGO_TARGET_DIR, Env:\PARTITA_ROUND_TRIP_IN, Env:\PARTITA_ROUND_TRIP_OUT
}
Invoke-Checks 'both'
