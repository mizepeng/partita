# 构建、重试、发布前共用相同的版本、签名者和安装包清单规则。
# 每版只发在线包和离线包。原先过渡期内另附的 MyDesktop-Setup- 旧名副本（供 1.17.0 及以前版本自动更新）2026-12-18 起停发，
# 那些旧版本从此收不到自动更新（Max 定）。
$project = Join-Path $PSScriptRoot '..\src\MyDesktop\MyDesktop.csproj'
$publisherThumbprint = (Get-FileHash -LiteralPath (Join-Path $PSScriptRoot 'MyDesktop.cer') -Algorithm SHA1).Hash

function Get-InstallerVersion {
	$version = ([xml][IO.File]::ReadAllText($project)).Project.PropertyGroup.Version
	if ($version -notmatch '^\d+\.\d+\.\d+$') { throw 'csproj 版本号必须是 X.Y.Z' }
	return $version
}

# 正式构建和发布总是在线包、离线包两个；-OnlineOnly 只用于默认只打在线包的测试构建。
function Get-InstallerFiles([string]$Directory, [string]$Version, [string]$Suffix = '', [switch]$OnlineOnly) {
	$onlineHash = $null
	$prefixes = if ($OnlineOnly) { @('Partita-Setup') } else { @('Partita-Setup', 'Partita-Offline') }
	foreach ($prefix in $prefixes) {
		$file = Get-Item -LiteralPath (Join-Path $Directory "$prefix-$Version$Suffix.exe")
		$signature = Get-AuthenticodeSignature -LiteralPath $file.FullName
		if ($signature.Status -ne 'Valid' -or $signature.SignerCertificate.Thumbprint -ne $publisherThumbprint) {
			throw "安装包签名无效或证书不符：$file（$($signature.Status)）"
		}
		if ($file.VersionInfo.ProductVersion.Trim() -ne $Version) { throw "安装包版本不符：$file ($($file.VersionInfo.ProductVersion) / $Version)" }
		$hash = (Get-FileHash -LiteralPath $file.FullName -Algorithm SHA256).Hash.ToLowerInvariant()
		if ($prefix -eq 'Partita-Setup') { $onlineHash = $hash }
		if ($prefix -eq 'Partita-Offline' -and $hash -eq $onlineHash) { throw '离线包与在线包相同' }
		[pscustomobject]@{ Name = $file.Name; Path = $file.FullName; Hash = $hash; Size = $file.Length }
	}
}

function Assert-DownloadBase([string]$Base) {
	if ($Base -cnotmatch '^https://[a-zA-Z0-9-]+(\.[a-zA-Z0-9-]+)+(/[a-zA-Z0-9_-][a-zA-Z0-9._-]*)*$') {
		throw '请配置 PARTITA_DOWNLOAD_BASE，使用不带签名参数的公开 HTTPS 基址'
	}
}
