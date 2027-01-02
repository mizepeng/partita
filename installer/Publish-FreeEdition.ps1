#requires -Version 7.4
<#
.SYNOPSIS
	免费版预检和发布。配置、入口及失败恢复见 Build-Installer.ps1 开头。
.DESCRIPTION
	不带 -Publish 时只读。-Publish 只能在明确获准发版后使用。GitHub 草稿和发布记录按版本、提交、签名包摘要绑定。
	PS 7.4 起原生命令标准输出重定向保留二进制数据，供 gh api 下载未公开的草稿附件。
	发布前验证两种下载源，最后一次 PATCH 才把完整草稿设为 latest。发布后复核下载、切换签名清单并验证官网，重试不修改公开发行版。
#>
[CmdletBinding()]
param(
	[switch]$Publish,
	[switch]$RedeploySite
)
$ErrorActionPreference = 'Stop'
$root = Split-Path $PSScriptRoot -Parent
. (Join-Path $PSScriptRoot 'InstallerFiles.ps1')
$repo = 'mizepeng/partita'
$site = 'https://mizepeng.github.io/partita'
$version = Get-InstallerVersion
$tag = "v$version"
$directory = Join-Path $root "artifacts/releases/$version"
$receipt = Join-Path $directory 'build.json'

function Get-MirrorConfig {
	$bucket = $env:PARTITA_OSS_BUCKET
	$region = $env:PARTITA_OSS_REGION
	$endpoint = "$env:PARTITA_OSS_ENDPOINT".TrimEnd('/')
	$base = "$env:PARTITA_DOWNLOAD_BASE".TrimEnd('/')
	$profile = $env:PARTITA_OSS_PROFILE ?? 'partita-release'
	$cname = $env:PARTITA_OSS_CNAME ?? 'false'
	if ($bucket -cnotmatch '^[a-z0-9][a-z0-9-]{1,61}[a-z0-9]$') { throw '请配置 PARTITA_OSS_BUCKET' }
	if ($region -cnotmatch '^[a-z0-9]+(-[a-z0-9]+)+$') { throw '请配置 PARTITA_OSS_REGION，如 cn-hangzhou' }
	if ($profile -cnotmatch '^[a-zA-Z0-9][a-zA-Z0-9_.-]*$') { throw 'PARTITA_OSS_PROFILE 格式不对' }
	if ($cname -notin 'true','false') { throw 'PARTITA_OSS_CNAME 只能是 true 或 false' }
	if ($endpoint -notmatch '^https://[a-z0-9-]+(\.[a-z0-9-]+)+$') { throw '请配置 PARTITA_OSS_ENDPOINT，使用 HTTPS 域名' }
	Assert-DownloadBase $base
	$style = if ($cname -eq 'true') { 'cname' } else { 'virtual' }
	return @{
		Base = $base
		Options = @('--profile', $profile, '--region', $region, '--endpoint', $endpoint, '--addressing-style', $style,
			'--bucket', $bucket, '--ignore-env-var', '--loglevel', 'off', '--language', 'en', '--retry-times', '2')
	}
}

function Invoke-OssObject([string]$Name, [string]$Upload, [switch]$ReplaceManifest) {
	$isManifest = $Name -ceq 'latest.json'
	$key = if ($isManifest) { 'releases/latest.json' } else { "releases/$version/$Name" }
	$options = $mirror.Options + @('--key', $key)
	# 取一个字节而非 HEAD，只有 GET 的错误体能区分 NoSuchKey、NoSuchBucket 和错误域名返回的 404。
	if ($Upload) {
		$action = 'put-object'
		$options += @('--body', "file://$Upload")
		if (-not ($isManifest -and $ReplaceManifest)) { $options += '--forbid-overwrite=true' }
		if ($isManifest) {
			$options += @('--content-type', 'application/json; charset=utf-8', '--cache-control', 'no-store')
		}
		else {
			$options += @('--content-type', 'application/octet-stream', '--content-disposition', "attachment;filename=$Name")
		}
	}
	else {
		$action = 'get-object'
		$options += @('--range', 'bytes=0-0')
	}
	# 不回显工具输出，避免把鉴权失败时的诊断内容写入发布日志。
	$result = (& ossutil api $action @options 2>&1 | Out-String)
	if ($LASTEXITCODE -eq 0) { return $true }
	if (-not $Upload -and $result -match 'Http Status Code:\s*404\b' -and $result -match 'Error Code:\s*NoSuchKey\b') { return $false }
	$code = if ($result -match 'Error Code:\s*([A-Za-z]+)\b') { $Matches[1] } else { '请核对本机 profile、域名和权限' }
	throw "OSS $action 失败 ($code)，停止发布：$key"
}

function Get-ManifestPayload($Manifest) {
	# 客户端按相同顺序拼接并验签。签名不依赖 JSON 属性顺序、缩进或转义方式。
	$text = "Partita/updates/v1`n$($Manifest.version)`n$($Manifest.size)`n$($Manifest.sha256)`n$($Manifest.changelog)"
	return ,([Text.Encoding]::UTF8.GetBytes($text))
}

function Assert-Manifest($Manifest) {
	Assert-EditionVersion classic $Manifest.version
	if ($Manifest.sha256 -cnotmatch '^[a-f0-9]{64}$' -or
			$Manifest.size -le 0 -or -not $Manifest.changelog -or -not $Manifest.signature) { throw '更新清单字段错误' }
	$cert = [Security.Cryptography.X509Certificates.X509Certificate2]::new((Join-Path $PSScriptRoot 'MyDesktop.cer'))
	$key = [Security.Cryptography.X509Certificates.RSACertificateExtensions]::GetRSAPublicKey($cert)
	try {
		$signature = [Convert]::FromBase64String($Manifest.signature)
		$valid = $key.VerifyData((Get-ManifestPayload $Manifest), $signature,
				[Security.Cryptography.HashAlgorithmName]::SHA256, [Security.Cryptography.RSASignaturePadding]::Pkcs1)
		if (-not $valid) { throw '更新清单签名错误' }
	}
	finally {
		$key.Dispose()
		$cert.Dispose()
	}
}

function New-UpdateManifest($Online) {
	# 所有经典版用户都按这份清单更新，只能是经典版自己的安装包，Rust 版的一律不收。
	Assert-EditionInstaller classic $Online.Path $version
	if ($Online.Name -cne (Split-Path $Online.Path -Leaf) -or $Online.Size -ne (Get-Item -LiteralPath $Online.Path).Length -or
			$Online.Hash -cne (Get-FileHash -LiteralPath $Online.Path -Algorithm SHA256).Hash.ToLowerInvariant()) { throw '更新清单里的大小或摘要和在线包不符' }
	$manifest = [ordered]@{
		version = $version
		size = $Online.Size
		sha256 = $Online.Hash
		changelog = [IO.File]::ReadAllText((Join-Path $root 'docs/CHANGELOG.md')).Replace("`r", '')
	}
	# 与安装包共用原证书，调用 Windows 证书存储签名，不导出私钥。
	$cert = Get-Item -LiteralPath "Cert:\CurrentUser\My\$publisherThumbprint"
	$key = [Security.Cryptography.X509Certificates.RSACertificateExtensions]::GetRSAPrivateKey($cert)
	try {
		$manifest.signature = [Convert]::ToBase64String($key.SignData((Get-ManifestPayload $manifest),
				[Security.Cryptography.HashAlgorithmName]::SHA256, [Security.Cryptography.RSASignaturePadding]::Pkcs1))
	}
	finally {
		$key.Dispose()
		$cert.Dispose()
	}
	$json = $manifest | ConvertTo-Json -Compress
	if ([Text.Encoding]::UTF8.GetByteCount($json) -gt 512KB) { throw '更新清单超出客户端的 512 KiB 限制' }
	Assert-Manifest ($json | ConvertFrom-Json)
	[IO.File]::WriteAllText((Join-Path $directory 'update-manifest.json'), $json)
	return $manifest
}

function Get-CurrentManifest {
	if (-not (Invoke-OssObject 'latest.json')) {
		# 首次发布时也检查匿名地址。读权限未放开通常返回 403，不能等正式发布后才发现。
		$response = Invoke-WebRequest -Uri "$($mirror.Base)/releases/latest.json" -SkipHttpErrorCheck -ConnectionTimeoutSeconds 15 -OperationTimeoutSeconds 30
		if ($response.StatusCode -ne 404) { throw "请核对 releases/latest.json 的匿名读取权限和缓存，公开地址返回 $($response.StatusCode)" }
		return $null
	}
	$current = Get-PublicJson "$($mirror.Base)/releases/latest.json"
	Assert-Manifest $current
	if ([version]$current.version -gt [version]$version) { throw 'OSS 清单已有更高版本，禁止回退' }
	return $current
}

function Publish-UpdateManifest($Release) {
	# 仅清单可替换。在客户端可见的 GitHub 发行版和两端下载都核对完后，才通过一次 PUT 切换。
	$current = Get-CurrentManifest
	if ($current.version -ceq $version) {
		if ($current.signature -cne $manifest.signature) { throw 'OSS 已有同版本不同内容的更新清单' }
		Write-Host '更新清单已是本版，跳过重复写入'
		return
	}
	Assert-ReleaseTarget $Release
	$path = Join-Path $directory 'update-manifest.json'
	Invoke-OssObject 'latest.json' $path -ReplaceManifest:([bool]$current) | Out-Null
	Wait-PublicCheck 'OSS 公开更新清单签名及内容' 6 {
		$published = Get-PublicJson "$($mirror.Base)/releases/latest.json"
		Assert-Manifest $published
		if ($published.signature -cne $manifest.signature) { throw '公开更新清单尚未切换到本版' }
	}
}

# gh 输出 UTF-8，中文系统上默认按 GBK 读，正文会变成乱码。Rust 版的脚本要把读到的经典版正文改一行写回去，读错就会把线上的页面写坏。
function Invoke-GitHub([string[]]$Options, [string]$Json) {
	$encoding = [Console]::OutputEncoding
	[Console]::OutputEncoding = [Text.UTF8Encoding]::new($false)
	try {
		if ($Json) { $Json | & gh @Options } else { & gh @Options }
	}
	finally { [Console]::OutputEncoding = $encoding }
}

function Invoke-ReleaseApi([string]$Route, [string]$Method = 'GET', $Payload = $null) {
	$resource = "repos/$repo/$Route".TrimEnd('/')
	$options = @('api', '--hostname', 'github.com', $resource, '--method', $Method)
	if ($Payload) {
		$options += @('--input', '-')
		$json = Invoke-GitHub $options ($Payload | ConvertTo-Json -Depth 6 -Compress)
	}
	else {
		$json = Invoke-GitHub $options
	}
	if ($LASTEXITCODE -ne 0) { throw "GitHub 请求失败：$Method $Route" }
	if ($json) { return ($json -join [Environment]::NewLine) | ConvertFrom-Json }
}

function Get-AllReleases {
	# 按标签查询的 REST 接口看不到未发布草稿。带写权限分页查列表，网络故障不能当成版本不存在。
	$json = Invoke-GitHub @('api', '--hostname', 'github.com', "repos/$repo/releases?per_page=100", '--paginate', '--slurp')
	if ($LASTEXITCODE -ne 0) { throw '读取 GitHub 发行版和草稿失败' }
	$pages = ($json -join [Environment]::NewLine) | ConvertFrom-Json -NoEnumerate
	foreach ($page in $pages) { $page }
}

function Get-ExistingRelease {
	$found = @(Get-AllReleases | Where-Object tag_name -eq $tag)
	if ($found.Count -gt 1) { throw "存在多个 $tag 草稿或发行版，停止发布" }
	if ($found.Count) { return $found[0] }
}

# 最新的正式 Rust 版的版本号，还没有时是空的。固定标签 rust 是预发布，不算。
function Get-LatestRust {
	$rust = Get-EditionRule rust
	$numbers = foreach ($one in Get-AllReleases) {
		if ($one.draft -or $one.prerelease -or "$($one.tag_name)" -cnotlike "$($rust.Tag)*") { continue }
		$number = $one.tag_name.Substring($rust.Tag.Length)
		if ($number -match $rust.Version) { [version]$number }
	}
	return "$($numbers | Sort-Object | Select-Object -Last 1)"
}

# 经典版发行页最上面指向 Rust 版的那一行，有就换掉，没有就补上，别的一个字都不动。
function Set-RustLink([string]$Body, [string]$Number) {
	$line = "> 这是**经典版**。另有占用内存更少、不用另外装 .NET 的 **Rust 版**：[查看 Rust 版 $Number](https://github.com/$repo/releases/tag/rust-v$Number)"
	$old = [regex]::Match($Body, '\A> 这是\*\*经典版\*\*。[^\r\n]*')
	if ($old.Success) { return $line + $Body.Substring($old.Length) }
	$newline = if ($Body.Contains("`r`n")) { "`r`n" } else { "`n" }
	return $line + $newline + $newline + $Body
}

# 只比正文有没有别的不同。那一行会随 Rust 版发新版变，版本不一样不算。
function Test-SameNotes([string]$Left, [string]$Right) {
	$texts = foreach ($one in $Left, $Right) { (Set-RustLink $one '').Replace("`r", '').Trim() }
	return $texts[0] -ceq $texts[1]
}

function Get-MainCommit {
	$branch = git -C $root branch --show-current
	if ($LASTEXITCODE -or $branch -ne 'main') { throw '免费版只能从 main 发布' }
	$status = git -C $root status --porcelain
	if ($LASTEXITCODE -or $status) { throw '请先核对 main 未提交的改动' }
	$head = git -C $root rev-parse HEAD
	if ($LASTEXITCODE -or $head -notmatch '^[a-f0-9]{40}$') { throw '本地提交无效' }
	$origin = git -C $root rev-parse origin/main
	if ($LASTEXITCODE -or $origin -ne $head -or (Invoke-ReleaseApi 'commits/main').sha -ne $head) {
		throw 'HEAD、origin/main 与 GitHub 上的 main 不一致'
	}
	return $head
}

function Assert-ReleaseTarget($Release) {
	$latest = Invoke-ReleaseApi 'releases/latest'
	$latestVersion = Assert-ClassicLatest $latest
	$refs = @(Invoke-ReleaseApi "git/matching-refs/tags/$tag" | Where-Object ref -eq "refs/tags/$tag")
	if ($Release -and -not $Release.draft) {
		if ($latest.id -ne $Release.id -or $refs.Count -ne 1 -or $refs[0].object.sha -ne $commit) {
			throw '已发布版本或标签与发布提交不一致，拒绝重发或回退 latest'
		}
	}
	elseif ($refs.Count -or $latestVersion -ge [version]$version) {
		throw '标签已存在或待发版本未高于 latest，拒绝覆盖'
	}
	if ($Release -and ($Release.prerelease -or $Release.tag_name -cne $tag -or $Release.target_commitish -ne $commit)) {
		throw '发行版目标或类型不符，拒绝修改'
	}
}

function Get-Changes {
	$log = [IO.File]::ReadAllText((Join-Path $root 'docs/CHANGELOG.md')).Replace("`r", '')
	$section = ($log -split '(?m)^## ', 3)[1]
	if ($section -notmatch ('^' + [regex]::Escape($version) + '（\d{4}-\d{2}-\d{2}）\n(?<changes>[\s\S]+)')) {
		throw '更新日志首版与项目版本不一致'
	}
	$changes = $Matches.changes.Trim()
	if (-not $changes.StartsWith('- ') -or $changes.Contains([char]0xfffd)) { throw '本版更新为空或有乱码' }
	return $changes
}

function Get-ReleaseNotes($Files) {
	# 保留历次发行说明的主要功能。重跑时最新正式版可能已是本版本，两个模板都要能读。
	$previous = (Invoke-ReleaseApi 'releases/latest').body
	$match = [regex]::Match($previous, '(?ms)^## 主要功能\r?\n(.+?)(?=^安装包 SHA-256|^## |\z)')
	if (-not $match.Success) { throw '没有找到上版发行说明的主要功能，请核对发行说明模板' }
	$features = $match.Groups[1].Value.Trim()
	$lines = @('## 本版更新', $changes, '', '## 下载安装', '',
		'两种安装包装好后功能完全一样，任选一个，下载后双击安装。已装旧版的直接覆盖安装，分区和设置都会保留。', '',
		'| 安装包 | 适合谁 | 区别 | 下载 |', '| --- | --- | --- | --- |')
	# site/Build-Site.ps1 从正文里按「[国内下载](…) · [GitHub](…)」匹配镜像地址，改这里的格式要同步改那边。
	foreach ($file in $Files) {
		$about = if ($file.Name -ceq "Partita-Setup-$version.exe") {
			'**在线安装包**', '大多数人，电脑能正常上网', '体积小。电脑上缺少 .NET 10 桌面运行时时，安装过程中会自动从微软下载（约 60 MB）'
		}
		else {
			'**离线安装包**', '内网或不能上网的电脑，以及在线包下载运行时失败的情况', '体积大。已带好运行时，安装时不用联网'
		}
		$size = ($file.Size / 1MB).ToString('0.0', [Globalization.CultureInfo]::InvariantCulture)
		$links = "[国内下载]($($mirror.Base)/releases/$version/$($file.Name)) · [GitHub](https://github.com/$repo/releases/download/$tag/$($file.Name))"
		$lines += "| $($about[0])（$size MB） | $($about[1]) | $($about[2]) | $links |"
	}
	$lines += @('', '「国内下载」和「GitHub」的文件相同，GitHub 打不开或下载慢时选「国内下载」。')
	$lines += @('', '- 安装时会将格律加入桌面右键菜单，还可以选择开机自动启动。',
		'- 1.18.0 及以后的版本会自动提示更新，1.17.0 及更早版本需要手动安装这一次。',
		'- 如果出现「Windows 已保护你的电脑」，确认安装包来自官网或本页后，点「更多信息」→「仍要运行」。',
		'- 如果提示「安装程序无法创建目录」，右键安装包选「以管理员身份运行」。',
		'- 支持 Windows 11（64 位）。Windows 10 22H2（64 位）在虚拟机里测过安装和常用功能，不保证每台电脑都兼容。',
		'- 卸载时在「设置 → 应用 → 已安装的应用」里找到「格律 经典版」（英文版 Windows 上叫「Partita Classic」）。',
		'', "[官网]($site/) · [安装常见问题]($site/faq/)", '', '## 主要功能', $features)
	$text = $lines -join [Environment]::NewLine
	$rust = Get-LatestRust
	if ($rust) { return Set-RustLink $text $rust }
	return $text
}

function Get-SignedBuild($Release) {
	if (-not (Test-Path -LiteralPath $receipt)) {
		if ($Release) { throw '同版已存在但无本机签名包记录，请找回原构建。不会给旧版重打或追加附件' }
		# 用 Windows PowerShell 启动 dotnet，避免 MSBuild 子进程继承 pwsh 的模块路径、找不到 Cert: 驱动器。
		& powershell.exe -NoProfile -ExecutionPolicy Bypass -File (Join-Path $PSScriptRoot 'Build-Installer.ps1') -DownloadBase $mirror.Base | Out-Host
		if ($LASTEXITCODE -ne 0) { throw '免费版签名构建失败，停止发布' }
		if ((Get-MainCommit) -ne $commit) { throw '构建期间 main 已改变' }
		$built = Get-InstallerFiles (Join-Path $root 'dist/发布') $version
		foreach ($file in $built) { Copy-Item -LiteralPath $file.Path -Destination $directory }
		$record = @{ commit = $commit; hashes = $built.Hash; downloadBase = $mirror.Base }
		$record | ConvertTo-Json | Set-Content -LiteralPath "$receipt.tmp" -Encoding utf8
		Move-Item -LiteralPath "$receipt.tmp" -Destination $receipt
	}
	$record = Get-Content -LiteralPath $receipt -Raw | ConvertFrom-Json
	if ($record.downloadBase -cne $mirror.Base) { throw '构建时嵌入的下载基址与当前配置不符，不复用此包' }
	# 停发旧名副本前的批次（legacy 为真）还带 MyDesktop-Setup-，只能在它自己的发布提交上用当时的脚本续发。
	# 那些批次绑定的提交都不含本脚本，下面的提交核对本来也会拦下，这里给出明确原因
	if ($record.legacy) { throw '该批次由停发旧名副本前的脚本构建，请在其发布提交上用当时的脚本续发' }
	if ($record.commit -ne $commit) { throw '同版已绑定其他提交，不能混用签名包' }
	$files = Get-InstallerFiles $directory $version
	if (($files.Hash -join ',') -ne ($record.hashes -join ',')) { throw '签名包与首次构建的摘要不符' }
	return $files
}

function Test-EmptyUpload($Asset) {
	return $Asset.state -eq 'starter' -and $Asset.size -eq 0 -and -not $Asset.digest
}

function Assert-ReleaseAssets($Release, [switch]$Complete) {
	if ($Release.tag_name -cne $tag -or $Release.target_commitish -ne $commit -or $Release.prerelease -or -not (Test-SameNotes $Release.body $notes)) {
		throw 'GitHub 草稿或发行说明与本次构建不符'
	}
	foreach ($asset in $Release.assets) {
		$file = $files | Where-Object Name -CEQ $asset.name
		if ($file -and $Release.draft -and -not $Complete -and (Test-EmptyUpload $asset)) { continue }
		if (-not $file -or $asset.state -ne 'uploaded' -or $asset.size -ne $file.Size -or $asset.digest -ne "sha256:$($file.Hash)") {
			throw "GitHub 已有同名异包、未完成或未知附件，不覆盖：$($asset.name)"
		}
	}
	if ($Complete -or -not $Release.draft) {
		foreach ($file in $files) {
			if (@($Release.assets | Where-Object name -CEQ $file.Name).Count -ne 1) { throw "GitHub 附件缺失或重复：$($file.Name)" }
		}
	}
}

function Save-ReleaseDownload($Url, $Destination, $AssetId) {
	if ($AssetId) {
		& gh api --hostname github.com "repos/$repo/releases/assets/$AssetId" -H 'Accept: application/octet-stream' > $Destination
		if ($LASTEXITCODE) { throw "草稿附件下载失败：$AssetId" }
	}
	else {
		& curl.exe --disable --fail --silent --location --proto '=https' --max-time 600 --retry 2 --output $Destination $Url
		if ($LASTEXITCODE) { throw "公开下载失败：$Url" }
	}
}

function Assert-Download($File, $Url, $AssetId = $null) {
	$temp = Join-Path $directory "$([guid]::NewGuid()).partial"
	try {
		Save-ReleaseDownload $Url $temp $AssetId
		if ((Get-Item -LiteralPath $temp).Length -ne $File.Size -or (Get-FileHash -LiteralPath $temp).Hash -ne $File.Hash) {
			throw "下载大小或 SHA-256 不符，禁止覆盖：$Url"
		}
		Write-Host "下载校验通过 $Url  $($File.Hash)"
	}
	finally {
		if (Test-Path -LiteralPath $temp) { Remove-Item -LiteralPath $temp }
	}
}

function Send-ReleaseAsset($File) {
	# 由 gh 解析上传地址，不允许 --clobber。
	& gh release upload $tag $File.Path --repo "github.com/$repo"
	if ($LASTEXITCODE) { throw "GitHub 草稿上传中断：$($File.Name)，原命令可重试" }
}

function Invoke-DraftPublish($Release) {
	if (-not $Release) {
		$payload = @{ tag_name = $tag; target_commitish = $commit; name = $tag; body = $notes; draft = $true; prerelease = $false }
		$Release = Invoke-ReleaseApi 'releases' POST $payload
		Set-Content -LiteralPath (Join-Path $directory 'draft.id') -Value $Release.id
	}
	$route = "releases/$($Release.id)"
	if ($Release.draft -and $Release.body.Replace("`r", '').Trim() -cne $notes.Replace("`r", '').Trim()) {
		# 草稿建好以后 Rust 版又发了新版。别的都核对过一样，只换指向它的那一行。
		Assert-ReleaseAssets $Release
		$Release = Invoke-ReleaseApi $route PATCH @{ body = $notes }
	}
	foreach ($file in $files) {
		if (-not $Release.draft) { throw '草稿已被外部发布，停止上传' }
		Assert-ReleaseAssets $Release
		$existing = $Release.assets | Where-Object name -CEQ $file.Name
		if ($existing -and (Test-EmptyUpload $existing)) {
			# GitHub 502 可能留下零字节占位。仅清理本机构建创建的草稿中、同名且复查仍为空的失败上传。
			$ownedId = Get-Content -LiteralPath (Join-Path $directory 'draft.id')
			$assetRoute = "releases/assets/$($existing.id)"
			$current = Invoke-ReleaseApi $assetRoute
			if ($ownedId -ne $Release.id -or $current.name -cne $file.Name -or -not (Test-EmptyUpload $current) -or -not (Invoke-ReleaseApi $route).draft) {
				throw '草稿空附件的归属或状态已变化，停止重试'
			}
			Invoke-ReleaseApi $assetRoute DELETE | Out-Null
			$existing = $null
		}
		if (-not $existing) {
			Send-ReleaseAsset $file
			$Release = Invoke-ReleaseApi $route
		}
	}
	Assert-ReleaseAssets $Release -Complete
	foreach ($asset in $Release.assets) {
		$file = $files | Where-Object Name -CEQ $asset.name
		Assert-Download $file "GitHub 草稿/$($file.Name)" $asset.id
	}
	# 同名对象只能复用，既不覆盖也不删除。新对象采用单次 PUT，上传后从最终下载域名完整读回。
	foreach ($file in $files) {
		if (-not (Invoke-OssObject $file.Name)) { Invoke-OssObject $file.Name $file.Path | Out-Null }
		Assert-Download $file "$($mirror.Base)/releases/$version/$($file.Name)"
	}
	$Release = Invoke-ReleaseApi $route
	if (-not $Release.draft -or (Get-MainCommit) -ne $commit) { throw '发布前草稿或 main 已改变' }
	Assert-ReleaseTarget $Release
	Assert-ReleaseAssets $Release -Complete
	$published = Invoke-ReleaseApi $route PATCH @{ draft = $false; make_latest = 'true' }
	if ($published.draft -or $published.id -ne $Release.id) { throw '未能确认发布结果，请重跑复核' }
	return $published
}

function Get-PublicJson($Url) {
	return Invoke-RestMethod -Uri $Url -ConnectionTimeoutSeconds 15 -OperationTimeoutSeconds 30 -Headers @{ 'Cache-Control' = 'no-cache' }
}

function Wait-PublicCheck($Description, [int]$Attempts, [scriptblock]$Check) {
	for ($i = 1; $i -le $Attempts; $i++) {
		try {
			& $Check
			Write-Host "$Description 通过"
			return
		}
		catch {
			if ($i -eq $Attempts) { throw "$Description 失败。已发布，勿重新创建 Release。$($_.Exception.Message)" }
			Start-Sleep -Seconds 10
		}
	}
}

function Test-PublishedRelease($Release) {
	Wait-PublicCheck '匿名 latest 和标签' 12 {
		$public = Get-PublicJson "https://api.github.com/repos/$repo/releases/latest"
		Assert-ClassicLatest $public | Out-Null
		if ($public.id -ne $Release.id) { throw '匿名 latest 尚未更新' }
		Assert-ReleaseAssets $public -Complete
		if ((Invoke-ReleaseApi "git/ref/tags/$tag").object.sha -ne $commit) { throw '标签没有指向发版提交' }
	}
	foreach ($file in $files) {
		Assert-Download $file "https://github.com/$repo/releases/download/$tag/$($file.Name)"
	}
	Publish-UpdateManifest $Release
	if ($RedeploySite) {
		Invoke-ReleaseApi 'actions/workflows/site.yml/dispatches' POST @{ ref = 'main' } | Out-Null
	}
	Wait-PublicCheck '中英文官网和下载地址' 60 {
		$info = Get-PublicJson "$site/data/release.json"
		if ($info.tag -cne $tag) { throw '官网版本未更新' }
		foreach ($item in 'installer','offline') {
			$asset = $info.$item
			$file = $files | Where-Object Name -CEQ $asset.name
			$expected = if ($item -eq 'installer') { "Partita-Setup-$version.exe" } else { "Partita-Offline-$version.exe" }
			if ($asset.name -cne $expected -or -not $file -or $asset.sha256 -ne $file.Hash -or $asset.size -ne $file.Size -or
					$asset.url -cne "https://github.com/$repo/releases/download/$tag/$($file.Name)" -or
					$asset.mirror -cne "$($mirror.Base)/releases/$version/$($file.Name)") { throw "官网 $item 下载信息不符" }
		}
		foreach ($page in "$site/","$site/en/") {
			$html = Invoke-WebRequest -Uri $page -ConnectionTimeoutSeconds 15 -OperationTimeoutSeconds 30
			if ($html.Content -notmatch 'data-package="offline"' -or $html.Content -notmatch 'data-package="installer"') { throw "下载区未更新：$page" }
		}
	}
	# 等官网的这段时间 Rust 版也可能在发布，最后再匿名看一次，latest 必须还是这一版经典版。
	Wait-PublicCheck 'GitHub latest 仍是经典版' 3 {
		$public = Get-PublicJson "https://api.github.com/repos/$repo/releases/latest"
		Assert-ClassicLatest $public | Out-Null
		if ($public.id -ne $Release.id) { throw "latest 已经变成 $($public.tag_name)" }
	}
}

function Invoke-FreeEditionRelease {
	$mirror = Get-MirrorConfig
	if ($RedeploySite -and -not $Publish) { throw '-RedeploySite 需要 -Publish' }
	if (-not (Get-Command ossutil -ErrorAction SilentlyContinue)) { throw '请先安装官方 ossutil v2 并加入 PATH' }
	$toolVersion = & ossutil version
	if ($LASTEXITCODE -or "$toolVersion" -notmatch '\b2\.\d+\.\d+') { throw '发布需要官方 ossutil v2' }
	$commit = Get-MainCommit
	if (-not (Invoke-ReleaseApi '').permissions.push) { throw 'gh 需要发行版写权限' }
	$changes = Get-Changes
	$release = Get-ExistingRelease
	Assert-ReleaseTarget $release
	if ($release -and -not (Test-Path -LiteralPath $receipt)) {
		throw '同版草稿或发行版已存在，缺少本地构建记录，不重打、不补发旧版'
	}
	if (-not $release -or $release.draft) {
		# 刚推送版本提交时工作流可能尚在排队，正式发布自动等待。
		for ($i = 0; $i -lt 60; $i++) {
			$build = Invoke-ReleaseApi "actions/workflows/build.yml/runs?branch=main&event=push&head_sha=$commit"
			$run = $build.workflow_runs | Select-Object -First 1
			if ($run.conclusion -eq 'success' -and $run.head_sha -eq $commit) { break }
			if (-not $Publish -or $run.status -eq 'completed' -or $i -eq 59) { throw '该提交的 main 编译检查尚未通过' }
			Start-Sleep -Seconds 10
		}
	}
	$current = Get-CurrentManifest
	if ($current.version -ceq $version -and (-not $release -or $release.draft)) { throw 'OSS 清单已指向尚未公开的版本，停止发布' }
	$exists = @{}
	foreach ($name in "Partita-Setup-$version.exe","Partita-Offline-$version.exe") {
		$exists[$name] = Invoke-OssObject $name
		if ($exists[$name] -and -not (Test-Path -LiteralPath $receipt)) { throw "镜像已有同名对象，无本机签名包记录：$name" }
	}
	if (-not $Publish) {
		Write-Host "$tag 只读预检通过。写入权限和实际下载将在正式发布时验证。"
		return
	}
	New-Item -ItemType Directory -Force $directory | Out-Null
	$lock = [IO.File]::Open((Join-Path $directory 'publish.lock'), 'OpenOrCreate', 'ReadWrite', 'None')
	try {
		$files = Get-SignedBuild $release
		$manifest = New-UpdateManifest ($files | Where-Object Name -CEQ "Partita-Setup-$version.exe")
		if ($current.version -ceq $version -and $current.signature -cne $manifest.signature) { throw 'OSS 已有同版本不同内容的更新清单' }
		$notes = Get-ReleaseNotes $files
		$notesPath = Join-Path $directory 'notes.md'
		[IO.File]::WriteAllText($notesPath, $notes)
		if ([IO.File]::ReadAllText($notesPath) -cne $notes -or $notes -cnotmatch '\A(> 这是\*\*经典版\*\*。[^\r\n]*\r?\n\r?\n)?## 本版更新\r?\n' -or
				($files | Where-Object { -not $notes.Contains("$($mirror.Base)/releases/$version/$($_.Name)") })) {
			throw '发行说明校验失败'
		}
		if ((Get-MainCommit) -ne $commit) { throw '预检后 main 已改变' }
		Write-Host $notes
		$release = Get-ExistingRelease
		Assert-ReleaseTarget $release
		if ($release) { Assert-ReleaseAssets $release }
		foreach ($file in $files) {
			if ($exists[$file.Name]) { Assert-Download $file "$($mirror.Base)/releases/$version/$($file.Name)" }
		}
		if ($release -and -not $release.draft) {
			Write-Host "$tag 已发布，只复核并补齐缺失镜像"
			foreach ($file in $files) {
				if (-not $exists[$file.Name]) {
					Invoke-OssObject $file.Name $file.Path | Out-Null
					Assert-Download $file "$($mirror.Base)/releases/$version/$($file.Name)"
				}
			}
		}
		else {
			$release = Invoke-DraftPublish $release
		}
		Test-PublishedRelease $release
		Write-Host "免费版发布复核通过 https://github.com/$repo/releases/tag/$tag"
	}
	finally {
		$lock.Dispose()
	}
}

# 允许本地测试只加载函数，替换网络边界。
if ($MyInvocation.InvocationName -ne '.') { Invoke-FreeEditionRelease }
