<#
.SYNOPSIS
	做 Rust 预览版：正式版「关于」页的「试用 Rust 版」下载的就是它。默认只在本机生成文件，不上传。
.DESCRIPTION
	要用 PowerShell 7.4，并先让 cargo 在 PATH 里：
	pwsh -NoProfile -File installer\Build-Preview.ps1
	结果在仓库的 artifacts\rust-preview\<版本>：
	- Partita-Rust-Preview-X.Y.Z.exe：单个程序，用 installer\MyDesktop.cer 对应的证书签名。产品名称写「Rust 预览版」，正式版据此认出它，免得把同一张证书签的别的程序当成预览版。
	- manifest.json：版本、大小和 SHA-256，用同一张证书签名。约定见正式版的 Services\RustTrial.cs。
	- Rust-licenses.txt：用到的开源库的许可。

	-Unsigned 不签名，只用来看打包有没有问题，正式版不认。
	-PulseExtension 用现成的 Pulse 预览扩展，不给就用仓库里原来的脚本现做。

	-Publish 只能在用户明确要求发布以后用。要求工作区干净，并且和远端的 main 是同一个提交，公开的代码和程序才对得上。
	放到 GitHub 上固定的预发布 rust-preview 里，不影响正式版的 latest，再放到 OSS 的 releases/rust-preview/。正式版先从 OSS 下载，不行再用 GitHub。
	两边都是先传程序，匿名下载核对过，最后才换清单，中断了重新运行就行。
	OSS 用正式发布的那套配置（见 docs/dev/setup-and-release.md），桶策略要允许匿名读取 releases/rust-preview/*。
	已经放出去的版本不覆盖，内容变了就先改 Cargo.toml 的 [package.metadata.preview]。它不影响安装版，[package] 的版本号不要动。
#>
#Requires -Version 7.4
param(
	[switch]$Unsigned,
	[switch]$Publish,
	[string]$PulseExtension
)
$ErrorActionPreference = 'Stop'
$here = Split-Path $PSScriptRoot -Parent
$root = (Resolve-Path (Join-Path $here '..\..')).Path
$original = Join-Path $root 'installer'
. (Join-Path $original 'InstallerFiles.ps1')
. (Join-Path $original 'PreviewBundle.ps1')
. (Join-Path $PSScriptRoot 'Common.ps1')
$product = 'Rust 预览版'
$repo = 'mizepeng/partita'
$tag = 'rust-preview'
$sha256 = [Security.Cryptography.HashAlgorithmName]::SHA256
$padding = [Security.Cryptography.RSASignaturePadding]::Pkcs1

function Get-Payload($Manifest) {
	return ,([Text.Encoding]::UTF8.GetBytes("Partita/rust-preview/v1`n$($Manifest.version)`n$($Manifest.size)`n$($Manifest.sha256)"))
}

# 正式版下载以后怎么核对，这里就怎么核对。
function Assert-Preview([string]$Program, [string]$ManifestFile) {
	$manifest = Get-Content -LiteralPath $ManifestFile -Raw | ConvertFrom-Json
	$signature = Get-AuthenticodeSignature -LiteralPath $Program
	if ($signature.Status -ne 'Valid' -or $signature.SignerCertificate.Thumbprint -ne $publisherThumbprint) { throw "程序的签名或证书不符：$($signature.Status)" }
	if ($manifest.version -cne $version -or $manifest.size -ne (Get-Item -LiteralPath $Program).Length -or
			$manifest.sha256 -cne (Get-FileHash -LiteralPath $Program).Hash.ToLowerInvariant()) { throw '清单和程序对不上' }
	$certificate = [Security.Cryptography.X509Certificates.X509Certificate2]::new((Join-Path $original 'MyDesktop.cer'))
	$key = [Security.Cryptography.X509Certificates.RSACertificateExtensions]::GetRSAPublicKey($certificate)
	try {
		if (-not $key.VerifyData((Get-Payload $manifest), [Convert]::FromBase64String($manifest.signature), $sha256, $padding)) { throw '清单的签名不对' }
	}
	finally {
		$key.Dispose()
		$certificate.Dispose()
	}
}

function Invoke-Gh {
	$text = & gh @args
	if ($LASTEXITCODE) { throw "gh $($args[0]) $($args[1]) 失败" }
	return $text
}

# 发布的程序要能从公开的代码里重新编译出来。
function Assert-PublicSource {
	if (& git -C $root status --porcelain) { throw '工作区有没提交的改动，不能发布' }
	$commit = & git -C $root rev-parse HEAD
	$remote = ((& git -C $root ls-remote origin refs/heads/main) -split '\s')[0]
	if ($LASTEXITCODE -or $commit -cne $remote) { throw "当前提交 $commit 不是远端的 main（$remote），不能发布" }
	return $commit
}

# 像用户那样匿名下载一遍再核对。
function Get-PublicFile([string]$Url, [string]$To) {
	Invoke-WebRequest $Url -OutFile $To -Headers @{ 'Cache-Control' = 'no-cache' } -MaximumRetryCount 5 -RetryIntervalSec 5
}

# 沿用正式发布的配置和上传函数。放在函数里加载，免得改掉这里的变量。
function Use-Mirror([scriptblock]$Action) {
	. (Join-Path $original 'Publish-FreeEdition.ps1')
	$mirror = Get-MirrorConfig
	# Invoke-OssObject 按它拼出 releases/rust-preview/<文件名>。
	$version = $tag = 'rust-preview'
	& $Action
}

# 在动任何东西以前先确认 OSS 放得上去，用户也读得到。
function Assert-Mirror {
	if (-not (Get-Command ossutil -ErrorAction SilentlyContinue)) { throw '找不到 ossutil，请先加载正式发布的环境' }
	Use-Mirror {
		$response = Invoke-WebRequest "$($mirror.Base)/releases/$tag/manifest.json" -SkipHttpErrorCheck
		if ($response.StatusCode -notin 200, 404) { throw "匿名读不到 OSS 的 releases/$tag/（$($response.StatusCode)），请先在桶策略里放行" }
		Invoke-OssObject 'manifest.json' | Out-Null
	}
}

function Publish-Mirror([string[]]$Files) {
	$program, $null, $manifest = $Files
	Use-Mirror {
		$name = Split-Path $program -Leaf
		$check = New-Item -ItemType Directory -Path (Join-Path $staging 'mirror')
		if (-not (Invoke-OssObject $name)) { Invoke-OssObject $name $program | Out-Null }
		Get-PublicFile "$($mirror.Base)/releases/$tag/$name" (Join-Path $check $name)
		if ((Get-FileHash -LiteralPath (Join-Path $check $name)).Hash -ne (Get-FileHash -LiteralPath $program).Hash) { throw "OSS 上已有内容不同的 $name，请先改 Cargo.toml 里试用版的版本号" }
		# 清单每次都要换，也不能缓存。不回显工具输出，避免把鉴权失败的内容写进日志。
		& ossutil api put-object @($mirror.Options) --key "releases/$tag/manifest.json" --body "file://$manifest" --content-type 'application/json; charset=utf-8' --cache-control no-store 2>&1 | Out-Null
		if ($LASTEXITCODE) { throw '换 OSS 上的清单失败' }
		Get-PublicFile "$($mirror.Base)/releases/$tag/manifest.json" (Join-Path $check 'manifest.json')
	}
	Assert-Preview (Join-Path $staging "mirror\$(Split-Path $program -Leaf)") (Join-Path $staging 'mirror\manifest.json')
	Write-Host 'OSS 也已放好，匿名下载核对通过'
}

function Publish-Preview([string]$Commit, [string[]]$Files) {
	$releases = Invoke-Gh api "repos/$repo/releases?per_page=100" --paginate --slurp | ConvertFrom-Json | ForEach-Object { $_ }
	$release = $releases | Where-Object tag_name -CEQ $tag
	if (-not $release) {
		$notes = "这里放正式版「关于」页里「试用 Rust 版」下载的程序，请从那里打开，不用自己下载。`n`nUsed by 'Try the Rust version' on the About page. Please start it from there."
		Invoke-Gh release create $tag --repo $repo --prerelease --latest=false --target $Commit --title 'Rust 预览版' --notes $notes | Out-Host
		$release = Invoke-Gh api "repos/$repo/releases/tags/$tag" | ConvertFrom-Json
	}
	if (-not $release.prerelease -or $release.draft) { throw "$tag 不是已经公开的预发布，请先看看它的状态" }
	$program, $licenses, $manifest = $Files
	$there = $release.assets | Where-Object name -CEQ (Split-Path $program -Leaf)
	if ($there -and $there.digest -cne "sha256:$((Get-FileHash -LiteralPath $program).Hash.ToLowerInvariant())") {
		throw "$version 已经放出去了，内容和这次的不同。请先改 Cargo.toml 里试用版的版本号"
	}
	if (-not $there) { Invoke-Gh release upload $tag $program --repo $repo | Out-Host }
	Invoke-Gh release upload $tag $licenses --repo $repo --clobber | Out-Host
	Invoke-Gh release upload $tag $manifest --repo $repo --clobber | Out-Host
	$check = New-Item -ItemType Directory -Path (Join-Path $staging 'check')
	foreach ($file in $program, $manifest) {
		$name = Split-Path $file -Leaf
		Get-PublicFile "https://github.com/$repo/releases/download/$tag/$name" (Join-Path $check $name)
	}
	Assert-Preview (Join-Path $check (Split-Path $program -Leaf)) (Join-Path $check (Split-Path $manifest -Leaf))
	Write-Host "已放到 https://github.com/$repo/releases/tag/$tag，匿名下载核对通过"
}

if ($Unsigned -and $Publish) { throw '没签名的不能发布' }
$version = Get-PreviewVersion
$commit = if ($Publish) { Assert-PublicSource }
$certificate = $null
if (-not $Unsigned) {
	$certificate = Get-Item -LiteralPath "Cert:\CurrentUser\My\$publisherThumbprint" -ErrorAction SilentlyContinue
	if (-not $certificate -or -not $certificate.HasPrivateKey -or $certificate.NotAfter -le (Get-Date)) { throw '找不到与 installer\MyDesktop.cer 一致且有效的代码签名证书，无法打包' }
}
$output = Join-Path $root "artifacts\rust-preview\$version$($Unsigned ? '-未签名' : '')"
$name = "Partita-Rust-Preview-$version.exe"
$files = $name, 'Rust-licenses.txt', 'manifest.json' | ForEach-Object { Join-Path $output $_ }
$staging = Join-Path $root "artifacts\rust-preview-$([guid]::NewGuid())"
New-Item -ItemType Directory -Force $output, $staging | Out-Null
$before = 'PARTITA_PULSE_EXT', 'PARTITA_PRODUCT', 'PARTITA_VERSION' | ForEach-Object { @{ Name = $_; Value = [Environment]::GetEnvironmentVariable($_) } }
Push-Location $here
try {
	# 重新编译和签名出来的程序不会一模一样，验收过的这一份要原样发布。
	$record = Join-Path $output 'build.json'
	$source = & git -C $root rev-parse 'HEAD:prototypes/rust-desktop'
	$made = if (Test-Path -LiteralPath $record) { Get-Content -LiteralPath $record -Raw | ConvertFrom-Json }
	if ($Publish) {
		if (-not $made -or $made.source -cne $source -or $made.changed) { throw '要发布的源码还没有打好验收过的预览版，先不带 -Publish 运行一次' }
		Assert-Preview $files[0] $files[2]
		Assert-Mirror
		Publish-Preview $commit $files
		Publish-Mirror $files
		return
	}
	$extension = if ($PulseExtension) { (Resolve-Path -LiteralPath $PulseExtension).Path } else { (Resolve-Path -LiteralPath (New-PreviewBundle)).Path }
	($env:PARTITA_PULSE_EXT, $env:PARTITA_PRODUCT, $env:PARTITA_VERSION) = ($extension, $product, $version)
	& cargo build --release --locked
	if ($LASTEXITCODE) { throw '编译失败' }
	$program = Join-Path $staging $name
	Copy-Item -LiteralPath (Join-Path $here 'target\release\rust-desktop.exe') -Destination $program
	Assert-PreviewBundle $program $extension
	$info = (Get-Item -LiteralPath $program).VersionInfo
	if ($info.ProductVersion -cne $version -or $info.ProductName -cne $product) { throw "程序的版本信息不符：$($info.ProductName) $($info.ProductVersion)" }
	Write-Licenses (Join-Path $staging 'Rust-licenses.txt')
	if ($certificate) {
		$signature = Set-AuthenticodeSignature -LiteralPath $program -Certificate $certificate -HashAlgorithm SHA256
		if ($signature.Status -ne 'Valid') { throw "签名失败：$($signature.StatusMessage)" }
	}
	$manifest = [ordered]@{ version = $version; size = (Get-Item -LiteralPath $program).Length; sha256 = (Get-FileHash -LiteralPath $program).Hash.ToLowerInvariant(); signature = '' }
	if ($certificate) {
		# 调用 Windows 证书存储签名，不导出私钥。
		$key = [Security.Cryptography.X509Certificates.RSACertificateExtensions]::GetRSAPrivateKey($certificate)
		try { $manifest.signature = [Convert]::ToBase64String($key.SignData((Get-Payload $manifest), $sha256, $padding)) }
		finally { $key.Dispose() }
	}
	$written = Join-Path $staging 'manifest.json'
	[IO.File]::WriteAllText($written, ($manifest | ConvertTo-Json) + "`n")
	if ($certificate) { Assert-Preview $program $written }
	$changed = [bool](& git -C $root status --porcelain -- prototypes/rust-desktop)
	[IO.File]::WriteAllText((Join-Path $staging 'build.json'), ([ordered]@{ source = $source; changed = $changed; sha256 = $manifest.sha256 } | ConvertTo-Json) + "`n")
	Get-ChildItem -LiteralPath $staging -File | Copy-Item -Destination $output -Force
	Write-Host "$($files[0])  $($manifest.size) 字节  SHA-256 $($manifest.sha256)"
}
finally {
	Pop-Location
	foreach ($one in $before) { [Environment]::SetEnvironmentVariable($one.Name, $one.Value) }
	if ((Split-Path $staging -Parent) -eq (Join-Path $root 'artifacts')) { Remove-Item -LiteralPath $staging -Recurse -Force }
}
