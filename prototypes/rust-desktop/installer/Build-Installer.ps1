<#
.SYNOPSIS
	编译格律 Rust 版并打成安装包。只在本机生成文件，不安装、不上传、不发布。
.DESCRIPTION
	在 prototypes\rust-desktop 里运行，要用 PowerShell 7（预览扩展的构建脚本需要它），并先让 cargo 在 PATH 里：
	pwsh -NoProfile -File installer\Build-Installer.ps1
	结果是仓库的 artifacts\rust-installer\Partita-Rust-Setup-X.Y.Z-测试.exe，用 installer\MyDesktop.cer 对应的证书签名，自动更新只认这张。
	版本号在 Cargo.toml 的 [package.metadata.installer]，从 2.0.0 起。试用版的在 [package.metadata.preview]，两个互不影响。[package] 的固定不改。
	电脑上不用另外装什么，所以只有这一种安装包，不分在线和离线。

	-Release 只给 Publish-Installer.ps1 用，文件名不带「-测试」。
	-Unsigned 不签名，文件名加「-未签名」，只用来看打包有没有问题。这时右键菜单扩展包要用 -MenuPackage 指一个现成的。
	-MenuPackage、-PulseExtension 用现成的扩展包，不给就用仓库里原来的脚本现做。
	Everything 的便携组件由仓库的 installer\EverythingBundle.ps1 准备，第一次要下载。
#>
#Requires -Version 7
param(
	[switch]$Unsigned,
	[switch]$Release,
	[string]$MenuPackage,
	[string]$PulseExtension,
	[string]$DownloadBase = $env:PARTITA_DOWNLOAD_BASE
)
$ErrorActionPreference = 'Stop'
$here = Split-Path $PSScriptRoot -Parent
$root = (Resolve-Path (Join-Path $here '..\..')).Path
$original = Join-Path $root 'installer'
. (Join-Path $original 'InstallerFiles.ps1')
. (Join-Path $original 'PreviewBundle.ps1')
. (Join-Path $original 'EverythingBundle.ps1')
. (Join-Path $PSScriptRoot 'Common.ps1')
$iss = Join-Path $PSScriptRoot 'Partita.iss'

function Assert-Messages {
	# 安装界面的文字两种语言都要有。
	$found = @{}
	foreach ($line in [regex]::Matches([IO.File]::ReadAllText($iss), '(?m)^(en|chs)\.(\w+)=(.*?)\r?$')) {
		if (-not $line.Groups[3].Value.Trim()) { throw "安装界面的文字是空的：$($line.Value)" }
		$found[$line.Groups[2].Value] += @($line.Groups[1].Value)
	}
	$missing = $found.Keys | Where-Object { $found[$_].Count -ne 2 }
	if (-not $found.Count -or $missing) { throw "安装界面的文字缺一种语言：$missing" }
}

function Assert-MenuPackage([string]$File) {
	$signature = Get-AuthenticodeSignature -LiteralPath $File
	if ($signature.Status -ne 'Valid' -or $signature.SignerCertificate.Thumbprint -ne $publisherThumbprint) { throw "右键菜单扩展包签名或证书不符：$File" }
}

Assert-Messages
Assert-EditionRules
$version = (Get-InstallerSettings).Version
if ($Release -and $Unsigned) { throw '正式的安装包必须签名' }
$certificate = $null
if (-not $Unsigned) {
	$certificate = Get-Item -LiteralPath "Cert:\CurrentUser\My\$publisherThumbprint" -ErrorAction SilentlyContinue
	if (-not $certificate -or -not $certificate.HasPrivateKey -or $certificate.NotAfter -le (Get-Date)) { throw '找不到与 installer\MyDesktop.cer 一致且有效的代码签名证书，无法打包' }
}
elseif (-not $MenuPackage) { throw '-Unsigned 时要用 -MenuPackage 指一个现成的右键菜单扩展包' }
$places = @($env:LOCALAPPDATA + '\Programs'; [Environment]::GetFolderPath('ProgramFilesX86'))
$compiler = $places | ForEach-Object { Join-Path $_ 'Inno Setup 6\ISCC.exe' } | Where-Object { Test-Path -LiteralPath $_ } | Select-Object -First 1
if (-not $compiler) { throw '没有装 Inno Setup 6' }
if ($DownloadBase) {
	$DownloadBase = $DownloadBase.TrimEnd('/')
	Assert-DownloadBase $DownloadBase
}
$extension = if ($PulseExtension) { (Resolve-Path -LiteralPath $PulseExtension).Path } else { (Resolve-Path -LiteralPath (New-PreviewBundle)).Path }

$output = Join-Path $root 'artifacts\rust-installer'
$staging = Join-Path $root "artifacts\rust-installer-$([guid]::NewGuid())"
New-Item -ItemType Directory -Force $output, $staging | Out-Null
$before = 'PARTITA_PULSE_EXT', 'PARTITA_DOWNLOAD_BASE', 'PARTITA_PRODUCT', 'PARTITA_VERSION' | ForEach-Object { @{ Name = $_; Value = [Environment]::GetEnvironmentVariable($_) } }
Push-Location $here
try {
	$product = (Get-EditionRule rust).Product
	($env:PARTITA_PULSE_EXT, $env:PARTITA_DOWNLOAD_BASE, $env:PARTITA_PRODUCT, $env:PARTITA_VERSION) = ($extension, $DownloadBase, $product, $version)
	& cargo build --release --locked
	if ($LASTEXITCODE) { throw '编译失败' }
	$program = Join-Path $staging 'MyDesktop.exe'
	$built = if ($env:CARGO_TARGET_DIR) { $env:CARGO_TARGET_DIR } else { Join-Path $here 'target' }
	Copy-Item -LiteralPath (Join-Path $built 'release\rust-desktop.exe') -Destination $program
	Assert-PreviewBundle $program $extension
	$info = (Get-Item -LiteralPath $program).VersionInfo
	if ($info.ProductVersion -ne $version -or $info.ProductName -cne $product) { throw "程序的版本信息不符：$($info.ProductName) $($info.ProductVersion)" }

	$menu = Join-Path $staging 'MyDesktop.DesktopMenu.msix'
	if ($MenuPackage) { Copy-Item -LiteralPath $MenuPackage -Destination $menu }
	else { & powershell.exe -NoProfile -ExecutionPolicy Bypass -File (Join-Path $root 'src\MyDesktop\ShellExtension\Pack-DesktopMenu.ps1') -OutFile $menu -Version $version | Out-Host }
	Assert-MenuPackage $menu
	Copy-EverythingBundle $staging
	Write-Licenses (Join-Path $staging 'licenses\Rust.txt')

	$suffix = if ($Unsigned) { '-未签名' } elseif ($Release) { '' } else { '-测试' }
	$name = "$((Get-EditionRule rust).Online)-$version$suffix"
	& $compiler /Qp "/DPublishFrom=$staging" "/O$staging" "/F$name" $iss
	if ($LASTEXITCODE) { throw '编译安装包失败' }
	$made = Join-Path $staging "$name.exe"
	if ($certificate) {
		$signature = Set-AuthenticodeSignature -LiteralPath $made -Certificate $certificate -HashAlgorithm SHA256
		if ($signature.Status -ne 'Valid') { throw "签名失败：$($signature.StatusMessage)" }
		Assert-EditionFile rust $made $version
	}
	Copy-Item -LiteralPath $made -Destination $output -Force
	Write-Host "$output\$name.exe  $((Get-Item -LiteralPath $made).Length) 字节  SHA-256 $((Get-FileHash -LiteralPath $made).Hash)"
}
finally {
	Pop-Location
	foreach ($one in $before) { [Environment]::SetEnvironmentVariable($one.Name, $one.Value) }
	if ((Split-Path $staging -Parent) -eq (Join-Path $root 'artifacts')) { Remove-Item -LiteralPath $staging -Recurse -Force }
}
