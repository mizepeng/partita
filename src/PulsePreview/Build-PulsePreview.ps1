<#
.SYNOPSIS
	用 PowerShell 7.4+、Visual Studio x64 C++ 工具和 Windows SDK 构建格律的 Pulse 预览扩展。
.DESCRIPTION
	在根目录执行 pwsh -File src/PulsePreview/Build-PulsePreview.ps1。首次构建获取固定版本的两个公开头文件。
	输出在 artifacts/PulsePreview。将 .pulse-ext 作为本地扩展导入 Pulse，启用后重启 Pulse。
	格律的旧版本可选择自定义程序 Partita.PulsePreview.exe，保留默认参数 "{path}"。
	只构建，不修改本机 Pulse 配置。-Test 需要 .NET 10 SDK 和 PowerShell 7.6+，使用独立的模拟宿主，不启动 Pulse 或格律。
#>
#requires -Version 7.4
param([switch]$Test)
$ErrorActionPreference = 'Stop'
if ($Test -and [Environment]::Version.Major -lt 10) {
	throw '加载格律程序集进行测试需要运行在 .NET 10 或更高版本上的 PowerShell'
}
$root = Split-Path (Split-Path $PSScriptRoot -Parent) -Parent
$objectDir = Join-Path $PSScriptRoot 'obj'
$outDir = Join-Path $root 'artifacts/PulsePreview'
$include = Join-Path $objectDir 'pulse'
[IO.Directory]::CreateDirectory($include) | Out-Null
[IO.Directory]::CreateDirectory($outDir) | Out-Null

# Pulse v1.0.62 原生 SDK Preview 3。只依赖公开 ABI，升级时同时核对工作台的兼容性。
$revision = 'edaa34117f76188801e9a90c741924fea31804e3'
$headers = @{
	'abi.h' = 'B56BE7FD458C78B2BEFABCE385B0824590DF86EDFB3BC69A4C9DD98C05C9EF70'
	'workbench.h' = '29BCD75B909B3D63FBC8B471C82F8AACCE9015C3FB79F96D7C5458A3AE042BA6'
}
foreach ($header in $headers.Keys) {
	$file = Join-Path $include $header
	if (!(Test-Path -LiteralPath $file) -or (Get-FileHash -LiteralPath $file).Hash -ne $headers[$header]) {
		$uri = "https://raw.githubusercontent.com/jimmgreen/pulse/$revision/sdk/native/include/pulse/$header"
		Invoke-WebRequest -Uri $uri -OutFile $file -TimeoutSec 30
	}
	if ((Get-FileHash -LiteralPath $file).Hash -ne $headers[$header]) {
		throw "Pulse SDK 头文件校验失败 $header"
	}
}

if ($env:VSCMD_ARG_TGT_ARCH -ne 'x64' -or !(Get-Command cl.exe -ErrorAction SilentlyContinue)) {
	$vswhere = Join-Path ${env:ProgramFiles(x86)} 'Microsoft Visual Studio/Installer/vswhere.exe'
	$vs = & $vswhere -latest -products '*' -requires Microsoft.VisualStudio.Component.VC.Tools.x86.x64 -property installationPath
	if (!$vs) {
		throw '找不到 Visual Studio x64 C++ 生成工具'
	}
	Import-Module (Join-Path $vs 'Common7/Tools/Microsoft.VisualStudio.DevShell.dll')
	Enter-VsDevShell -VsInstallPath $vs -SkipAutomaticLocation -DevCmdArguments '-arch=x64 -host_arch=x64 -no_logo'
}

$library = 'Partita.PulsePreview.dll'
$helper = 'Partita.PulsePreview.exe'
Push-Location -LiteralPath $objectDir
try {
	$options = @('/nologo', '/std:c++20', '/EHsc', '/O2', '/utf-8', '/W4', '/WX', '/MT', '/DUNICODE', '/D_UNICODE', '/I.')
	& cl.exe @options /LD ../Plugin.cpp "/Fe:$library" user32.lib /link /Brepro
	if ($LASTEXITCODE) { throw '编译 Pulse 插件失败' }
	& cl.exe @options ../PreviewFile.cpp "/Fe:$helper" user32.lib shell32.lib /link /SUBSYSTEM:WINDOWS /Brepro
	if ($LASTEXITCODE) { throw '编译预览工具失败' }

	# 按 Pulse 的本地原生扩展格式 v2 绑定 DLL 与清单的 SHA-256。
	$binary = [IO.File]::ReadAllBytes((Join-Path $objectDir $library))
	$native = [ordered]@{ library = $library; sha256 = [Convert]::ToHexString([Security.Cryptography.SHA256]::HashData($binary)).ToLowerInvariant() }
	$manifest = [ordered]@{
		apiVersion = 1
		id = 'partita.preview'
		name = '格律预览 / Partita Preview'
		activation = 'startup'
		resources = @()
		native = [ordered]@{ version = 1; architecture = 'windows-x64' } + $native
	}
	$manifestBytes = [Text.Encoding]::UTF8.GetBytes(($manifest | ConvertTo-Json -Depth 5 -Compress))
	$metadata = [ordered]@{
		format = 'pulse-extension-local'
		formatVersion = 2
		apiVersion = $manifest.apiVersion
		id = $manifest.id
		manifestSha256 = [Convert]::ToHexString([Security.Cryptography.SHA256]::HashData($manifestBytes)).ToLowerInvariant()
		native = $native
	}
	$files = [ordered]@{
		'manifest.json' = $manifestBytes
		'package.json' = [Text.Encoding]::UTF8.GetBytes(($metadata | ConvertTo-Json -Depth 5 -Compress))
		$library = $binary
	}
	$package = Join-Path $outDir 'Partita.PulsePreview.pulse-ext'
	$stream = [IO.File]::Create($package)
	try {
		$archive = [IO.Compression.ZipArchive]::new($stream, 'Create')
		try {
			foreach ($name in $files.Keys) {
				$entry = $archive.CreateEntry($name)
				$entry.LastWriteTime = [DateTimeOffset]'2026-11-28T00:00:00Z'
				$content = $entry.Open()
				try { $content.Write($files[$name], 0, $files[$name].Length) } finally { $content.Dispose() }
			}
		} finally { $archive.Dispose() }
	} finally { $stream.Dispose() }
	Copy-Item -LiteralPath $helper -Destination $outDir -Force
	if ($Test) {
		# MSBuild 内的桌面菜单打包使用 Windows PowerShell 5.1，避免它优先加载当前 pwsh 的证书模块。
		$previousModules = $env:PSModulePath
		try {
			$env:PSModulePath = "$env:SystemRoot\System32\WindowsPowerShell\v1.0\Modules;$previousModules"
			& dotnet build (Join-Path $root 'src/MyDesktop/MyDesktop.csproj') -c Release --nologo -p:BundlePulsePreview=true -p:NuGetAudit=false -v:q
			if ($LASTEXITCODE) { throw '编译格律失败' }
		} finally { $env:PSModulePath = $previousModules }
		& cl.exe @options ../../../tests/PulsePreview/TestHost.cpp /Fe:pulse.exe user32.lib /link /Brepro
		if ($LASTEXITCODE) { throw '编译模拟宿主失败' }
		& (Join-Path $root 'tests/PulsePreview/Test-Preview.ps1') -Package $package
	}
	Compress-Archive -LiteralPath @($package, (Join-Path $outDir $helper)) -DestinationPath (Join-Path $outDir 'Partita.PulsePreview.zip') -Force
	Write-Output "输出目录 $outDir"
} finally {
	Pop-Location
}
