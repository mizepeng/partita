# 构建、重试、发布前共用相同的版本、签名者和旧名前缀规则。
$project = Join-Path $PSScriptRoot '..\src\MyDesktop\MyDesktop.csproj'
$publisherThumbprint = (Get-FileHash -LiteralPath (Join-Path $PSScriptRoot 'MyDesktop.cer') -Algorithm SHA1).Hash
$legacyNameUntil = [datetime]'2027-03-01'
$withLegacy = (Get-Date).Date -le $legacyNameUntil

function Get-InstallerVersion {
	$version = ([xml][IO.File]::ReadAllText($project)).Project.PropertyGroup.Version
	if ($version -notmatch '^\d+\.\d+\.\d+$') { throw 'csproj 版本号必须是 X.Y.Z' }
	return $version
}

function Get-InstallerFiles([string]$Directory, [string]$Version, [string]$Suffix = '') {
	$prefixes = @('Partita-Setup', 'Partita-Offline')
	if ($withLegacy) { $prefixes += 'MyDesktop-Setup' }
	$onlineHash = $null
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
		if ($prefix -eq 'MyDesktop-Setup' -and $hash -ne $onlineHash) { throw '旧名包与在线包不一致' }
		[pscustomobject]@{ Name = $file.Name; Path = $file.FullName; Hash = $hash; Size = $file.Length; Mirror = $prefix -ne 'MyDesktop-Setup' }
	}
}

function Assert-DownloadBase([string]$Base) {
	if ($Base -cnotmatch '^https://[a-zA-Z0-9-]+(\.[a-zA-Z0-9-]+)+(/[a-zA-Z0-9_-][a-zA-Z0-9._-]*)*$') {
		throw '请配置 PARTITA_DOWNLOAD_BASE，使用不带签名参数的公开 HTTPS 基址'
	}
}
