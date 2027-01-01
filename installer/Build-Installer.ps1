<#
.SYNOPSIS
	按同一个版本打签名的免费版在线包和离线包；测试构建默认只打在线包。
.DESCRIPTION
	powershell -NoProfile -ExecutionPolicy Bypass -File installer\Build-Installer.ps1 -Test
	测试包在 dist\测试，文件名加 -测试；-Label <场景> 再加场景名，并保留其他测试包。不加 -Test 则输出到 dist\发布。
	-Test 平常只打在线包，不准备运行时。改了离线包相关内容（运行时打包、离线安装逻辑等）、要单独测离线包或做离线演练时加 -IncludeOffline，
	两个包都打。正式构建（不加 -Test）总是打两个包。
	Partita-Setup-X.Y.Z.exe 仍供自动更新，Partita-Offline-X.Y.Z.exe 内置原版微软 Windows x64 .NET Desktop Runtime。
	2026-12-18 起不再附带 MyDesktop-Setup-X.Y.Z.exe 旧名副本，1.17.0 及以前版本收不到自动更新（见 InstallerFiles.ps1）。
	首次下载微软安装程序和同版许可归档，缓存到 artifacts\runtime，后续每次校验。固定版本、哈希见 MyDesktop.iss。
	微软运行时随应用分发，保留安装程序、许可和第三方声明。离线包静默安装须先阅读并接受许可，加 /AcceptDotNetLicense=1。
	https://github.com/dotnet/core/blob/main/license-information-windows.md
	https://dotnet.microsoft.com/en-us/dotnet_library_license.htm

	离线演练：打好测试包后用 pwsh -NoProfile -File tools/Test-FreeEditionRelease.ps1，结果在 artifacts/rehearsal-*。
	发布机一次配置（仅发布需要，构建和官网不接触 OSS 凭据）：
	- 发布和演练使用 PowerShell 7.4+，签名打包由 Windows PowerShell 5.1 执行。
	- gh 已登录且能管理 mizepeng/partita 的 Release，ossutil v2 的本地命名 profile 默认 partita-release，
	  可用 PARTITA_OSS_PROFILE 改名。凭据只由本人交给官方工具，不写进脚本、参数、仓库、Actions、日志或网页。
	- 环境变量 PARTITA_OSS_BUCKET、PARTITA_OSS_REGION（如 cn-hangzhou）、PARTITA_OSS_ENDPOINT（https:// 域名）、
	  PARTITA_OSS_CNAME（自定义上传域名填 true，默认 false）、PARTITA_DOWNLOAD_BASE（匿名下载 HTTPS 基址，可含路径前缀）。
	- 用从未启用版本控制的桶（已开启或暂停时禁止覆盖请求头无效）。只需 releases/* 上的 oss:GetObject、oss:PutObject。
	  不设对象 ACL、标签或 KMS。下载域名需允许匿名读取两种安装包和 releases/latest.json。受默认公网限制时上传端也要绑定自定义域名。
	- 仅在明确授权发版、完成 release 技能中的版本、日志、致谢提交推送后，从干净且与远端一致的 main 运行：
	  pwsh -NoProfile -File installer/Publish-FreeEdition.ps1 -Publish
	  不传 -Publish 只做只读预检。由脚本构建、核验、创建草稿、上传、发布并等待官网。不要再单独运行 gh release create。
	- 中断时保留 artifacts/releases 下的签名包和校验记录，原命令重跑。只补缺失附件，不覆盖不同内容，不重新发布已发布版本。
	  已发布但官网未刷新时可在原命令后加 -RedeploySite 重新触发 site.yml。冲突时核对提交、草稿和摘要，勿删除版本或强行覆盖。
	  GitHub 上传中断留下的空 starter 仅在本次草稿内清理。OSS 不删除对象或覆盖版本包，只有 releases/latest.json 会在发版成功后更新。
	  客户端从 PARTITA_DOWNLOAD_BASE 读取签名清单，未配置时只用 GitHub。清单禁用 CDN 缓存，不应同时在多台机器发布。
#>
param(
	[switch]$Test,
	[ValidatePattern('^[^\\/:*?"<>|\x00-\x1F]+$')]
	[string]$Label,
	[switch]$IncludeOffline,
	[string]$DownloadBase = $env:PARTITA_DOWNLOAD_BASE
)
$ErrorActionPreference = 'Stop'
$root = Split-Path $PSScriptRoot -Parent
. (Join-Path $PSScriptRoot 'InstallerFiles.ps1')
$iss = Join-Path $PSScriptRoot 'MyDesktop.iss'
$definitions = [IO.File]::ReadAllText($iss)

function Get-InstallerDefine([string]$Name) {
	if ($definitions -cnotmatch "(?m)^#define $Name \x22([^\x22\r\n]+)\x22\r?$") {
		throw "找不到安装程序常量 $Name"
	}
	return $Matches[1]
}

function Assert-RuntimeFile($Path, $Algorithm, $Hash) {
	if ((Get-FileHash -LiteralPath $Path -Algorithm $Algorithm).Hash -ne $Hash) {
		throw "运行时文件 $Algorithm 不符：$Path"
	}
	if ($Path.EndsWith('.exe')) {
		$signature = Get-AuthenticodeSignature -LiteralPath $Path
		if ($signature.Status -ne 'Valid' -or $signature.SignerCertificate.Subject -notmatch '(^|, )O=Microsoft Corporation(,|$)') {
			throw "微软签名校验失败：$Path"
		}
	}
}

function Get-RuntimeFile($Relative, $Algorithm, $Hash) {
	$name = Split-Path $Relative -Leaf
	$file = Join-Path $cache $name
	if (Test-Path -LiteralPath $file) {
		try {
			Assert-RuntimeFile $file $Algorithm $Hash
			return $file
		}
		catch {
			Write-Warning "缓存校验失败，将重新下载 $name"
		}
	}
	$temp = Join-Path $cache "$([guid]::NewGuid())-$name"
	try {
		& curl.exe --disable --fail --silent --show-error --location --proto '=https' --retry 2 --max-time 600 --output $temp "$runtimeRoot/$Relative"
		if ($LASTEXITCODE -ne 0) { throw "下载失败：$name" }
		Assert-RuntimeFile $temp $Algorithm $Hash
		Move-Item -LiteralPath $temp -Destination $file -Force
		return $file
	}
	finally {
		if (Test-Path -LiteralPath $temp) { Remove-Item -LiteralPath $temp }
	}
}

function Copy-OfflineRuntime {
	$runtime = Get-InstallerDefine RuntimeVersion
	$runtimeRoot = Get-InstallerDefine RuntimeRoot
	$runtimeHash = Get-InstallerDefine RuntimeSha256
	$noticesHash = Get-InstallerDefine NoticesSha512
	$cache = Join-Path $root "artifacts\runtime\$runtime"
	New-Item -ItemType Directory -Force $cache | Out-Null
	$name = "windowsdesktop-runtime-$runtime-win-x64.exe"
	$source = Get-RuntimeFile "WindowsDesktop/$runtime/$name" SHA256 $runtimeHash
	$bundle = Join-Path $staging $name
	Copy-Item -LiteralPath $source -Destination $bundle
	Assert-RuntimeFile $bundle SHA256 $runtimeHash

	# WindowsDesktop 的 zip 只有桌面扩展，许可和声明随同版基础运行时提供。只取这两份文件。
	$archive = Get-RuntimeFile "Runtime/$runtime/dotnet-runtime-$runtime-win-x64.zip" SHA512 $noticesHash
	Add-Type -AssemblyName System.IO.Compression.FileSystem
	$zip = [IO.Compression.ZipFile]::OpenRead($archive)
	try {
		foreach ($notice in 'LICENSE.txt', 'ThirdPartyNotices.txt') {
			[IO.Compression.ZipFileExtensions]::ExtractToFile($zip.GetEntry($notice), (Join-Path $staging $notice))
		}
	}
	finally {
		$zip.Dispose()
	}
}

if ($Label -and -not $Test) { throw '-Label 只适用于测试包' }
if ($IncludeOffline -and -not $Test) { throw '-IncludeOffline 只适用于测试包，正式构建总是打两个包' }
$onlineOnly = $Test -and -not $IncludeOffline
$downloadOption = @()
if ($DownloadBase) {
	$DownloadBase = $DownloadBase.TrimEnd('/')
	Assert-DownloadBase $DownloadBase
	$downloadOption += "-p:PartitaDownloadBase=$DownloadBase"
}
& (Join-Path $root 'tools\Check-I18n.ps1')
# 赞助版激活码的验签公钥（tools\New-SponsorCodes.ps1 -Init 生成后填进来）：正式包缺 k1、k2 就停下，
# 否则发出去的程序认不了任何激活码；测试包只提醒
$sponsorKeys = @{}
foreach ($line in Get-Content -LiteralPath (Join-Path $root 'src\MyDesktop\Assets\sponsor-keys.txt') -Encoding UTF8) {
	$text = ($line -replace '#.*$', '').Trim()
	if ($text -match '^(\d+)\s+([A-Za-z0-9+/=]+)$') {
		try { $sponsorKeys[[int]$Matches[1]] = [Convert]::FromBase64String($Matches[2]).Length -eq 91 } catch { }
	}
}
if (-not ($sponsorKeys[1] -and $sponsorKeys[2])) {
	if (-not $Test) { throw 'src\MyDesktop\Assets\sponsor-keys.txt 里还没有赞助版公钥 k1、k2，正式包认不了激活码' }
	Write-Warning '测试包里没有赞助版公钥 k1、k2，激活码都会被判为无效'
}
$version = Get-InstallerVersion
$cert = Get-Item -LiteralPath "Cert:\CurrentUser\My\$publisherThumbprint" -ErrorAction SilentlyContinue
if (-not $cert -or -not $cert.HasPrivateKey -or $cert.NotAfter -le (Get-Date)) {
	throw '找不到与 installer\MyDesktop.cer 一致且有效的代码签名证书，无法打包'
}
$iscc = Join-Path $env:LOCALAPPDATA 'Programs\Inno Setup 6\ISCC.exe'
if (-not (Test-Path $iscc)) { $iscc = Join-Path ([Environment]::GetFolderPath('ProgramFilesX86')) 'Inno Setup 6\ISCC.exe' }
$output = if ($Test) { Join-Path $root 'dist\测试' } else { Join-Path $root 'dist\发布' }
$suffix = if ($Label) { "-测试-$Label" } elseif ($Test) { '-测试' } else { '' }
. (Join-Path $PSScriptRoot 'PreviewBundle.ps1')
. (Join-Path $PSScriptRoot 'EverythingBundle.ps1')
$previewBundle = New-PreviewBundle
$staging = Join-Path $root "artifacts\installer-$([guid]::NewGuid())"
New-Item -ItemType Directory $staging | Out-Null
try {
	if (-not $onlineOnly) { Copy-OfflineRuntime }
	Clear-AppHost (Join-Path (Split-Path $project -Parent) 'obj\Release')
	dotnet publish $project -c Release -r win-x64 --self-contained false -p:PublishSingleFile=true -p:BundlePulsePreview=true @downloadOption -o $staging -nologo -v q
	if ($LASTEXITCODE -ne 0) { throw '发布程序失败' }
	Copy-EverythingBundle $staging
	Assert-PreviewBundle (Join-Path $staging 'MyDesktop.exe') $previewBundle
	$menu = Get-AuthenticodeSignature -LiteralPath (Join-Path $staging 'MyDesktop.DesktopMenu.msix')
	if ($menu.Status -ne 'Valid' -or $menu.SignerCertificate.Thumbprint -ne $publisherThumbprint) { throw '右键菜单扩展包签名或证书不符' }
	$exe = Get-Item (Join-Path $staging 'MyDesktop.exe')
	if (([version]$exe.VersionInfo.FileVersion).ToString(3) -ne $version) { throw '程序版本不符' }
	Assert-ShadowStackOff $exe.FullName

	$kinds = if ($onlineOnly) { @('Setup') } else { @('Setup', 'Offline') }
	foreach ($kind in $kinds) {
		$name = "Partita-$kind-$version$suffix"
		$packed = Join-Path $staging "$name.txt"
		$options = @('/Q', "/DPublishFrom=$staging", "/DManifest=$packed", "/O$staging", "/F$name")
		if ($kind -eq 'Offline') { $options += '/DOffline=1' }
		& $iscc @options $iss
		if ($LASTEXITCODE -ne 0) { throw "编译安装包失败：$name" }
		Assert-PackedProgram $packed $exe.FullName
		Set-AuthenticodeSignature -LiteralPath (Join-Path $staging "$name.exe") -Certificate $cert -HashAlgorithm SHA256 | Out-Null
	}
	$files = Get-InstallerFiles $staging $version $suffix -OnlineOnly:$onlineOnly
	New-Item -ItemType Directory -Force $output | Out-Null
	foreach ($file in $files) {
		Copy-Item -LiteralPath $file.Path -Destination $output -Force
		Write-Host "$($file.Name)  SHA-256 $($file.Hash)"
	}
	# 不带场景名时清掉同目录的旧测试包；带场景名时只清同一场景名的。只打在线包时，同名的旧离线包也一并清掉，免得被当成这次的产物。
	# 仍匹配 MyDesktop-Setup-，顺带清掉停发前留在输出目录的旧名副本
	Get-ChildItem -LiteralPath $output -File | Where-Object {
		$_.Name -match '^(Partita-(Setup|Offline)|MyDesktop-Setup)-[\d.]+(-测试.*)?\.exe$' -and $_.Name -notin $files.Name -and
				(-not $Label -or $_.Name -match ('^[A-Za-z-]+-[\d.]+' + [regex]::Escape($suffix) + '\.exe$'))
	} | Remove-Item
	Write-Host "输出目录：$output，签名证书：$publisherThumbprint"
}
finally {
	$resolved = (Resolve-Path -LiteralPath $staging).Path
	if ($resolved -eq $staging -and (Split-Path $resolved -Parent) -eq (Join-Path $root 'artifacts')) {
		Remove-Item -LiteralPath $resolved -Recurse -Force
	}
}
