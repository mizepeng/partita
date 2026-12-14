# 由 Build-PulsePreview.ps1 -Test 调用，仅运行编译出的模拟宿主，测试完成后它自行退出。
param([Parameter(Mandatory)] [string]$Package)
$ErrorActionPreference = 'Stop'
$root = Split-Path (Split-Path $PSScriptRoot -Parent) -Parent
$obj = Join-Path $root 'src/PulsePreview/obj'
$helper = Join-Path (Split-Path $Package -Parent) 'Partita.PulsePreview.exe'
$library = Join-Path $obj 'Partita.PulsePreview.dll'
$zip = [IO.Compression.ZipFile]::OpenRead($Package)
try {
	if ($zip.Entries.Count -ne 3) { throw '扩展包文件数量错误' }
	$files = @{}
	foreach ($entry in $zip.Entries) {
		$content = $entry.Open()
		try {
			$buffer = [IO.MemoryStream]::new()
			$content.CopyTo($buffer)
			$files[$entry.FullName] = $buffer.ToArray()
		} finally { $content.Dispose() }
	}
	$manifest = [Text.Encoding]::UTF8.GetString($files['manifest.json']) | ConvertFrom-Json
	$metadata = [Text.Encoding]::UTF8.GetString($files['package.json']) | ConvertFrom-Json
	$hash = [Convert]::ToHexString([Security.Cryptography.SHA256]::HashData($files[$manifest.native.library]))
	if ($manifest.activation -ne 'startup' -or $metadata.formatVersion -ne 2 -or $metadata.id -ne $manifest.id -or
			$metadata.manifestSha256 -ne [Convert]::ToHexString([Security.Cryptography.SHA256]::HashData($files['manifest.json'])) -or
			$manifest.native.sha256 -ne $hash -or $metadata.native.sha256 -ne $hash -or (Get-FileHash -LiteralPath $library).Hash -ne $hash) {
		throw '扩展包清单或 DLL 校验失败'
	}
} finally { $zip.Dispose() }

# 加载格律实际程序集，覆盖从选区过滤到插件回调的完整路径，不执行应用入口。
$app = [Reflection.Assembly]::LoadFrom((Join-Path $root 'src/MyDesktop/bin/Release/net10.0-windows10.0.19041.0/MyDesktop.dll'))
$app.GetType('MyDesktop.Core.L')::Init(0)
$preview = $app.GetType('MyDesktop.Core.FilePreview')
$settings = [Activator]::CreateInstance($app.GetType('MyDesktop.Models.AppSettings'))
$settings.PreviewTool = 'Pulse'
$item = $app.GetType('MyDesktop.Views.FenceItem')
$ctor = $item.GetConstructors([Reflection.BindingFlags]'NonPublic, Instance')[0]
$items = [Array]::CreateInstance($item, 3)
$folder = Join-Path $obj '预览 test 空格'
[IO.Directory]::CreateDirectory($folder) | Out-Null
$sample = Join-Path $folder 'A & B (测试) 🎵.txt'
[IO.File]::WriteAllText($sample, 'test')
$items[0] = $ctor.Invoke([object[]]@('::{virtual}'))
$items[1] = $ctor.Invoke([object[]]@([string]$sample))
$items[2] = $ctor.Invoke([object[]]@([string]$folder))
if ($app.GetType('MyDesktop.Core.PulsePreview')::IsReady) { throw '已有插件在运行，停止测试以免影响真实窗口' }
function Read-PreviewHostLine {
	return $mock.StandardOutput.ReadLineAsync().WaitAsync([TimeSpan]::FromSeconds(5)).GetAwaiter().GetResult()
}

function Invoke-PreviewSelection {
	$tool = $preview::ResolveForPreview($settings.PreviewTool)
	if ($null -eq $tool) { return $false }
	return $preview::DispatchExternal($settings, $tool, $items).GetAwaiter().GetResult()
}

$before = $preview::DetectAll($true) | Where-Object { $_.Provider -eq 'Pulse' }
if (!$before -or $before.Installed -ne [bool]$before.SetupHint -or (Invoke-PreviewSelection)) {
	throw '未连接插件时应按安装状态显示设置提示，并放行空格'
}

$start = [Diagnostics.ProcessStartInfo]::new((Join-Path $obj 'pulse.exe'))
$start.ArgumentList.Add($library)
$start.WorkingDirectory = $obj
$start.UseShellExecute = $false
$start.CreateNoWindow = $true
$start.RedirectStandardOutput = $true
$start.StandardOutputEncoding = [Text.Encoding]::UTF8
$mock = [Diagnostics.Process]::Start($start)
try {
	if ((Read-PreviewHostLine) -ne 'ready') { throw "模拟宿主启动或输入校验失败 $($mock.ExitCode)" }
	$detected = $preview::DetectAll($true)
	$pulse = $detected | Where-Object { $_.Provider -eq 'Pulse' }
	if (!$pulse.Installed -or !$pulse.Running -or $pulse.SetupHint -or $preview::ResolveAuto($detected).Provider -eq 'Pulse') { throw '插件检测或自动选择错误' }
	$preview::ConfigureHook($settings.PreviewTool, $null)
	if (!$preview::ResolveForPreview($settings.PreviewTool)) { throw '已连接插件未就绪' }
	Start-Sleep -Milliseconds 2200
	if (!$preview::CanPreviewFromHook()) { throw '桌面停留两秒后首次空格被忽略' }
	if (!(Invoke-PreviewSelection) -or (Read-PreviewHostLine) -cne $sample) { throw '多选或中文路径预览失败' }
	for ($i = 0; $i -lt 10; ++$i) {
		if (!(Invoke-PreviewSelection)) { throw '连续预览请求失败' }
	}
	$items[1] = $ctor.Invoke([object[]]@([string](Join-Path $folder 'missing')))
	if (!(Invoke-PreviewSelection) -or (Read-PreviewHostLine) -cne $folder) { throw '连续切换到文件夹预览失败' }
	$legacy = [Diagnostics.ProcessStartInfo]::new($helper)
	$legacy.UseShellExecute = $false
	$legacy.CreateNoWindow = $true
	$legacy.ArgumentList.Add($sample)
	$client = [Diagnostics.Process]::Start($legacy)
	if (!$client.WaitForExit(4000) -or $client.ExitCode -or (Read-PreviewHostLine) -cne $sample) { throw '自定义程序调用失败' }
	if (!$mock.WaitForExit(4000) -or $mock.ExitCode -or (Invoke-PreviewSelection)) { throw '插件退出后预览状态异常' }
	if ($preview::CanPreviewFromHook()) { throw '插件已断开，仍拦截桌面空格' }
	$preview::ConfigureHook('None', $null)
	$after = $preview::DetectAll($false) | Where-Object { $_.Provider -eq 'Pulse' }
	if ($after.Installed -ne $before.Installed -or $after.SetupHint -ne $before.SetupHint) { throw '插件退出后未恢复原来的安装状态' }
	Write-Output '通过：扩展包、SDK 版本、输入校验、宿主拒绝、插件启停、自动选择、选区过滤、中文及空格路径、连续切换、文件夹和自定义程序。'
} finally {
	$mock.Dispose()
}
