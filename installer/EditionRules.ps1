# 经典版和 Rust 版的发布规则：版本号、安装包名称、产品名称、签名证书和 GitHub 的 latest。两边的打包和发布脚本都用这一份，不要各写一份。
# 约定见 docs/dev/requirements/20270101-rust-release/contract.md。InstallerFiles.ps1 会加载它，Windows PowerShell 5.1 和 PowerShell 7 都能用。
$publisherThumbprint = (Get-FileHash -LiteralPath (Join-Path $PSScriptRoot 'MyDesktop.cer') -Algorithm SHA1).Hash

function Get-EditionRule([ValidateSet('classic', 'rust')][string]$Edition) {
	if ($Edition -eq 'classic') {
		return @{ Name = '经典版'; Version = '^1\.(0|[1-9]\d*)\.(0|[1-9]\d*)\z'; Product = 'Partita'; Online = 'Partita-Setup'; Tag = 'v' }
	}
	return @{ Name = 'Rust 版'; Version = '^([2-9]|[1-9]\d+)\.(0|[1-9]\d*)\.(0|[1-9]\d*)\z'; Product = 'Partita Rust'; Online = 'Partita-Rust-Setup'; Tag = 'rust-v' }
}

# 主版本号就能分出是哪一版：1 是经典版，2 和以上是 Rust 版。
function Assert-EditionVersion([string]$Edition, [string]$Version) {
	$rule = Get-EditionRule $Edition
	if ($Version -notmatch $rule.Version) { throw "$($rule.Name)的版本号不对：$Version（经典版是 1.x.y，Rust 版是 2.0.0 以上）" }
}

# 签名证书、产品名称和版本，在线包和离线包都用。
function Assert-EditionFile([string]$Edition, [string]$Path, [string]$Version) {
	$rule = Get-EditionRule $Edition
	$signature = Get-AuthenticodeSignature -LiteralPath $Path
	if ($signature.Status -ne 'Valid' -or $signature.SignerCertificate.Thumbprint -ne $publisherThumbprint) {
		throw "安装包签名无效或证书不符：$Path（$($signature.Status)）"
	}
	$info = (Get-Item -LiteralPath $Path).VersionInfo
	if ("$($info.ProductName)".Trim() -cne $rule.Product) { throw "不是$($rule.Name)的安装包：$Path（产品名称是 $($info.ProductName)，应为 $($rule.Product)）" }
	if ("$($info.ProductVersion)".Trim() -cne $Version) { throw "安装包版本不符：$Path（$($info.ProductVersion) / $Version）" }
}

# 更新清单只能指着这一版自己的在线安装包。
function Assert-EditionInstaller([string]$Edition, [string]$Path, [string]$Version) {
	$rule = Get-EditionRule $Edition
	Assert-EditionVersion $Edition $Version
	if ((Split-Path $Path -Leaf) -cne "$($rule.Online)-$Version.exe") { throw "$($rule.Name)的更新清单只接受 $($rule.Online)-$Version.exe，现在是 $(Split-Path $Path -Leaf)" }
	Assert-EditionFile $Edition $Path $Version
}

# GitHub 的 latest 任何时候都必须是经典版：经典版的自动更新和官网都看它。返回它的版本号。
function Assert-ClassicLatest($Release) {
	$tag = "$($Release.tag_name)"
	if ($Release.draft -or $Release.prerelease -or -not $tag.StartsWith('v') -or $tag.Substring(1) -notmatch (Get-EditionRule classic).Version) {
		throw "GitHub 的 latest 必须是经典版 v1.x.y，现在是「$tag」。请先在 GitHub 上把最新的经典版重新设为 latest"
	}
	return [version]$tag.Substring(1)
}
