#requires -Version 7.4
<#
.SYNOPSIS
	格律 Rust 版的预检和发布。不带 -Publish 时只读，什么都不上传。
.DESCRIPTION
	约定见 docs/dev/requirements/20270101-rust-release/contract.md 第 2、8 节。先让 cargo 在 PATH 里，OSS 用经典版发布的那套配置（见 docs/dev/setup-and-release.md）：
	pwsh -NoProfile -File prototypes\rust-desktop\installer\Publish-Installer.ps1

	-Publish 只能在明确获准发版以后用。从 main 发布，版本号和召回过的版本写在 Cargo.toml 的 [package.metadata.installer]，更新日志是 docs/CHANGELOG-Rust.md。
	GitHub 发行版的标签是 rust-vX.Y.Z，更新清单放在固定标签 rust 的预发布里，镜像放在 releases/rust/。桶策略要允许匿名读取 releases/rust/*。
	先传安装包，两处都能匿名下载、核对通过，再换清单，GitHub 的先换，镜像的后换。中断了用原命令重试，已经公开的不改。

	GitHub 的 latest 永远是经典版。开始前记下是哪一个，每动一次 GitHub 都核对它没有变，变了立即停下。
	最后把它的发行页最上面指向 Rust 版的那一行换成这一版，只换这一行。

	-ManifestOnly 只重新签发清单，安装包不变：已经发布的版本出了严重问题、修好的还没有时，把它写进 recalled 再用。
#>
[CmdletBinding()]
param(
	[switch]$Publish,
	[switch]$ManifestOnly
)
$ErrorActionPreference = 'Stop'
$here = Split-Path $PSScriptRoot -Parent
# 读写 GitHub、OSS 和核对下载的函数和经典版共用，只加载，不运行。它会定下经典版的 $version、$tag 和目录，接着换成 Rust 版的。
. (Join-Path $here '..\..\installer\Publish-FreeEdition.ps1') -Publish:$Publish
. (Join-Path $PSScriptRoot 'Common.ps1')
Assert-EditionRules
$rule = Get-EditionRule rust
$settings = Get-InstallerSettings
$version = $settings.Version
$tag = "$($rule.Tag)$version"
$installer = "$($rule.Online)-$version.exe"
$channel = 'rust'
$directory = Join-Path $root "artifacts/rust-releases/$version"
$receipt = Join-Path $directory 'build.json'
# GitHub 换附件时先传这个名字，核对过再改名，没有清单的时间最短。
$staged = 'latest.next.json'

# 经典版的清单和安装包在同一个桶里，这里只能动 Rust 版自己的文件夹。
function Invoke-RustObject([string]$Name, [string]$Upload, [switch]$Replace) {
	$key = if ($Name -ceq 'latest.json') { 'releases/rust/latest.json' } elseif ($Name -ceq $installer) { "releases/rust/$version/$Name" } else { throw "不是 Rust 版要放的文件：$Name" }
	$options = $mirror.Options + @('--key', $key)
	if ($Upload) {
		$action = 'put-object'
		$options += @('--body', "file://$Upload")
		if (-not ($Replace -and $Name -ceq 'latest.json')) { $options += '--forbid-overwrite=true' }
		if ($Name -ceq 'latest.json') { $options += @('--content-type', 'application/json; charset=utf-8', '--cache-control', 'no-store') }
		else { $options += @('--content-type', 'application/octet-stream', '--content-disposition', "attachment;filename=$Name") }
	}
	else {
		$action = 'get-object'
		$options += @('--range', 'bytes=0-0')
	}
	# 不回显工具的输出，里面可能有鉴权的细节。
	$result = (& ossutil api $action @options 2>&1 | Out-String)
	if ($LASTEXITCODE -eq 0) { return $true }
	if (-not $Upload -and $result -match 'Http Status Code:\s*404\b' -and $result -match 'Error Code:\s*NoSuchKey\b') { return $false }
	$code = if ($result -match 'Error Code:\s*([A-Za-z]+)\b') { $Matches[1] } else { '请核对本机 profile、域名和权限' }
	throw "OSS $action 失败 ($code)，停止发布：$key"
}

function Get-RustPayload($Manifest) {
	$text = "Partita/rust/v1`n$($Manifest.version)`n$($Manifest.size)`n$($Manifest.sha256)`n$(@($Manifest.recalled) -join ',')`n$($Manifest.changelog)"
	return ,([Text.Encoding]::UTF8.GetBytes($text))
}

# 程序怎么核对，这里就怎么核对。
function Assert-RustManifest($Manifest) {
	Assert-EditionVersion rust $Manifest.version
	if ($Manifest.sha256 -cnotmatch '^[a-f0-9]{64}$' -or $Manifest.size -le 0 -or $Manifest.size -gt 200MB -or -not "$($Manifest.changelog)".Trim() -or
			$Manifest.changelog.Contains("`r") -or -not $Manifest.signature) { throw 'Rust 版的更新清单字段错误' }
	if ($null -eq $Manifest.recalled) { throw 'Rust 版的更新清单没有写召回过哪些版本' }
	$recalled = @($Manifest.recalled)
	if ($recalled.Count -gt 100) { throw '召回的版本太多' }
	$last = $null
	foreach ($one in $recalled) {
		Assert-EditionVersion rust $one
		if (($last -and [version]$one -le $last) -or [version]$one -gt [version]$Manifest.version) { throw "召回的版本要从小到大、不重复，都不高于清单的版本：$($recalled -join '、')" }
		$last = [version]$one
	}
	$certificate = [Security.Cryptography.X509Certificates.X509Certificate2]::new((Join-Path $root 'installer/MyDesktop.cer'))
	$key = [Security.Cryptography.X509Certificates.RSACertificateExtensions]::GetRSAPublicKey($certificate)
	try {
		if (-not $key.VerifyData((Get-RustPayload $Manifest), [Convert]::FromBase64String($Manifest.signature),
				[Security.Cryptography.HashAlgorithmName]::SHA256, [Security.Cryptography.RSASignaturePadding]::Pkcs1)) { throw 'Rust 版的更新清单签名错误' }
	}
	finally {
		$key.Dispose()
		$certificate.Dispose()
	}
}

function New-RustManifest([long]$Size, [string]$Hash) {
	$made = [ordered]@{
		version = $version
		size = $Size
		sha256 = $Hash
		recalled = @($settings.Recalled)
		changelog = $changelog
	}
	# 调用 Windows 证书存储签名，不导出私钥。
	$certificate = Get-Item -LiteralPath "Cert:\CurrentUser\My\$publisherThumbprint"
	$key = [Security.Cryptography.X509Certificates.RSACertificateExtensions]::GetRSAPrivateKey($certificate)
	try {
		$made.signature = [Convert]::ToBase64String($key.SignData((Get-RustPayload $made),
				[Security.Cryptography.HashAlgorithmName]::SHA256, [Security.Cryptography.RSASignaturePadding]::Pkcs1))
	}
	finally {
		$key.Dispose()
		$certificate.Dispose()
	}
	$json = $made | ConvertTo-Json -Compress
	if ([Text.Encoding]::UTF8.GetByteCount($json) -gt 512KB) { throw '更新清单超出客户端的 512 KiB 限制' }
	Assert-RustManifest ($json | ConvertFrom-Json)
	foreach ($name in 'latest.json', $staged) { [IO.File]::WriteAllText((Join-Path $directory $name), $json) }
	return $made
}

# 记下的是开始前的 latest，之后不论哪一步，只要不是它就停下。
function Assert-LatestKept([string]$Step) {
	$now = Invoke-ReleaseApi 'releases/latest'
	try { Assert-ClassicLatest $now | Out-Null }
	catch { throw "$Step 以后 GitHub 的 latest 被换掉了，已停下。$($_.Exception.Message)" }
	if ($now.id -ne $kept.id) { throw "$Step 以后 GitHub 的 latest 从 $($kept.tag_name) 变成了 $($now.tag_name)，已停下。是不是同时在发布经典版" }
}

function Get-RustChanges {
	$section = ($changelog -split '(?m)^## ', 3)[1]
	if ($section -notmatch ('^' + [regex]::Escape($version) + '（\d{4}-\d{2}-\d{2}）\n(?<changes>[\s\S]+)')) { throw 'docs/CHANGELOG-Rust.md 的第一版和 Cargo.toml 里的安装版版本号不一致' }
	$changes = $Matches.changes.Trim()
	if (-not $changes.StartsWith('- ') -or $changes.Contains([char]0xfffd)) { throw '本版更新为空或有乱码' }
	return $changes
}

function Get-RustNotes($File) {
	$size = ($File.Size / 1MB).ToString('0.0', [Globalization.CultureInfo]::InvariantCulture)
	$links = "[国内下载]($($mirror.Base)/releases/rust/$version/$($File.Name)) · [GitHub](https://github.com/$repo/releases/download/$tag/$($File.Name))"
	return (@("> 这是 **Rust 版**。大家一直在用的**经典版**在这里：[查看经典版最新版本](https://github.com/$repo/releases/latest)", '',
		'## 本版更新', $changes, '', '## 下载安装', '',
		"**格律 Rust 版安装包**（$size MB）：$links", '',
		'这是用 Rust 重写的格律，功能和经典版保持同步，占用内存更少。电脑上不用另外装运行时，一个安装包就够。', '',
		'- 和经典版装在同一个位置，同一时间只有一个版本。分区、设置和赞助版激活码都接着用。',
		'- 已经装了经典版的，在「设置 → 关于」点「换成 Rust 版」更方便，换之前会自动备份。直接运行这个安装包也可以。',
		'- 随时可以在「设置 → 关于」换回经典版，分区和设置都会保留。',
		'- 如果出现「Windows 已保护你的电脑」，确认安装包来自官网或本页后，点「更多信息」→「仍要运行」。',
		'- 支持 Windows 11（64 位）。Windows 10 22H2（64 位）在虚拟机里测过安装和常用功能，不保证每台电脑都兼容。',
		'- 卸载时在「设置 → 应用 → 已安装的应用」里找到「格律 Rust 版」（英文版 Windows 上叫「Partita Rust」）。',
		'', "[官网]($site/) · [安装常见问题]($site/faq/) · [经典版](https://github.com/$repo/releases/latest)") -join "`n")
}

function Get-RustBuild($Release) {
	if (-not (Test-Path -LiteralPath $receipt)) {
		if ($Release) { throw '同版已存在但无本机签名包记录，请找回原构建。不会重打或追加附件' }
		& pwsh -NoProfile -File (Join-Path $PSScriptRoot 'Build-Installer.ps1') -Release -DownloadBase $mirror.Base | Out-Host
		if ($LASTEXITCODE) { throw 'Rust 版签名构建失败，停止发布' }
		if ((Get-MainCommit) -ne $commit) { throw '构建期间 main 已改变' }
		$made = Join-Path $root "artifacts/rust-installer/$installer"
		Assert-EditionInstaller rust $made $version
		Copy-Item -LiteralPath $made -Destination $directory
		@{ commit = $commit; hash = (Get-FileHash -LiteralPath $made).Hash.ToLowerInvariant(); downloadBase = $mirror.Base } | ConvertTo-Json | Set-Content -LiteralPath "$receipt.tmp" -Encoding utf8
		Move-Item -LiteralPath "$receipt.tmp" -Destination $receipt
	}
	$record = Get-Content -LiteralPath $receipt -Raw | ConvertFrom-Json
	if ($record.downloadBase -cne $mirror.Base) { throw '构建时嵌入的下载基址与当前配置不符，不复用此包' }
	if ($record.commit -ne $commit) { throw '同版已绑定其他提交，不能混用签名包' }
	$path = Join-Path $directory $installer
	Assert-EditionInstaller rust $path $version
	$hash = (Get-FileHash -LiteralPath $path).Hash.ToLowerInvariant()
	if ($hash -cne $record.hash) { throw '签名包与首次构建的摘要不符' }
	return [pscustomobject]@{ Name = $installer; Path = $path; Size = (Get-Item -LiteralPath $path).Length; Hash = $hash }
}

function Assert-RustTarget($Release) {
	$refs = @(Invoke-ReleaseApi "git/matching-refs/tags/$tag" | Where-Object ref -eq "refs/tags/$tag")
	if ($Release -and -not $Release.draft) {
		if ($refs.Count -ne 1 -or $refs[0].object.sha -ne $commit) { throw '已发布的标签与发布提交不一致，拒绝重发' }
	}
	elseif ($refs.Count) { throw '标签已存在，拒绝覆盖' }
	if ($Release -and ($Release.prerelease -or $Release.tag_name -cne $tag -or $Release.target_commitish -ne $commit)) { throw '发行版目标或类型不符，拒绝修改' }
}

function Assert-RustAssets($Release, [switch]$Complete) {
	if ($Release.tag_name -cne $tag -or $Release.target_commitish -ne $commit -or $Release.prerelease -or
			$Release.body.Replace("`r", '').Trim() -cne $notes.Trim()) { throw 'GitHub 草稿或发行说明与本次构建不符' }
	foreach ($asset in $Release.assets) {
		if ($asset.name -ceq $file.Name -and $Release.draft -and -not $Complete -and (Test-EmptyUpload $asset)) { continue }
		if ($asset.name -cne $file.Name -or $asset.state -ne 'uploaded' -or $asset.size -ne $file.Size -or $asset.digest -ne "sha256:$($file.Hash)") {
			throw "GitHub 已有同名异包、未完成或未知附件，不覆盖：$($asset.name)"
		}
	}
	if (($Complete -or -not $Release.draft) -and @($Release.assets).Count -ne 1) { throw 'GitHub 附件缺失或重复' }
}

function Invoke-RustDraft($Release) {
	if (-not $Release) {
		$payload = @{ tag_name = $tag; target_commitish = $commit; name = "$($rule.Name) $version"; body = $notes; draft = $true; prerelease = $false; make_latest = 'false' }
		$Release = Invoke-ReleaseApi 'releases' POST $payload
		Set-Content -LiteralPath (Join-Path $directory 'draft.id') -Value $Release.id
		Assert-LatestKept '创建草稿'
	}
	$route = "releases/$($Release.id)"
	if (-not $Release.draft) { throw '草稿已被外部发布，停止上传' }
	Assert-RustAssets $Release
	$existing = $Release.assets | Where-Object name -CEQ $file.Name
	if ($existing -and (Test-EmptyUpload $existing)) {
		# 上传中断可能留下零字节占位。只清理本机构建创建的草稿里复查仍为空的那个。
		$assetRoute = "releases/assets/$($existing.id)"
		$current = Invoke-ReleaseApi $assetRoute
		if ((Get-Content -LiteralPath (Join-Path $directory 'draft.id')) -ne $Release.id -or $current.name -cne $file.Name -or -not (Test-EmptyUpload $current) -or
				-not (Invoke-ReleaseApi $route).draft) { throw '草稿空附件的归属或状态已变化，停止重试' }
		Invoke-ReleaseApi $assetRoute DELETE | Out-Null
		$existing = $null
	}
	if (-not $existing) {
		Send-ReleaseAsset $file
		$Release = Invoke-ReleaseApi $route
		Assert-LatestKept '上传安装包'
	}
	Assert-RustAssets $Release -Complete
	Assert-Download $file "GitHub 草稿/$($file.Name)" $Release.assets[0].id
	Publish-RustMirror
	$Release = Invoke-ReleaseApi $route
	if (-not $Release.draft -or (Get-MainCommit) -ne $commit) { throw '发布前草稿或 main 已改变' }
	Assert-RustTarget $Release
	Assert-RustAssets $Release -Complete
	Assert-LatestKept '公开之前'
	$published = Invoke-ReleaseApi $route PATCH @{ draft = $false; make_latest = 'false' }
	Assert-LatestKept '公开发行版'
	if ($published.draft -or $published.id -ne $Release.id) { throw '未能确认发布结果，请重跑复核' }
	return $published
}

# 同名的只复用，不覆盖。传上去以后从公开的地址完整读回来核对。
function Publish-RustMirror {
	if (-not (Invoke-RustObject $file.Name)) { Invoke-RustObject $file.Name $file.Path | Out-Null }
	Assert-Download $file "$($mirror.Base)/releases/rust/$version/$($file.Name)"
}

# 两处现在的清单，没有的是空的。已经有更高的版本，或者少了召回过的，都不能换。
function Get-RustManifests {
	$found = @{ github = $null; mirror = $null }
	$address = "https://github.com/$repo/releases/download/$channel/latest.json"
	$found.channel = Get-RustChannel
	if (@($found.channel.assets | Where-Object name -CEQ 'latest.json').Count) { $found.github = Get-PublicJson $address }
	if (Invoke-RustObject 'latest.json') { $found.mirror = Get-PublicJson "$($mirror.Base)/releases/rust/latest.json" }
	else {
		# 没开放匿名读取通常返回 403，不能等到发布以后才发现。
		$response = Invoke-WebRequest -Uri "$($mirror.Base)/releases/rust/latest.json" -SkipHttpErrorCheck -ConnectionTimeoutSeconds 15 -OperationTimeoutSeconds 30
		if ($response.StatusCode -ne 404) { throw "请核对 releases/rust/* 的匿名读取权限和缓存，公开地址返回 $($response.StatusCode)" }
	}
	foreach ($where in 'github', 'mirror') {
		$current = $found[$where]
		if (-not $current) { continue }
		Assert-RustManifest $current
		if ([version]$current.version -gt [version]$version) { throw "$where 上的 Rust 版清单已经是 $($current.version)，不能退回 $version" }
		$lost = @($current.recalled | Where-Object { $_ -notin $settings.Recalled })
		if ($lost) { throw "召回过的版本不能去掉：$($lost -join '、')" }
	}
	return $found
}

function Get-RustChannel {
	$all = @(Get-AllReleases | Where-Object tag_name -CEQ $channel)
	if ($all.Count -gt 1) { throw "存在多个 $channel 发行版，停止发布" }
	if ($all.Count -and -not $all[0].prerelease) { throw "固定标签 $channel 必须是预发布，请先在 GitHub 上改回来" }
	if ($all.Count) { return $all[0] }
}

function Send-ChannelAsset([string]$Path) {
	& gh release upload $channel $Path --repo "github.com/$repo"
	if ($LASTEXITCODE) { throw '更新清单上传中断，原命令可重试' }
}

function Assert-SameManifest($Current) {
	Assert-RustManifest $Current
	if ($Current.signature -cne $manifest.signature) { throw '公开的更新清单还没有换成这一份' }
}

function Publish-RustManifest($Current) {
	foreach ($where in 'github', 'mirror') {
		$old = $Current[$where]
		if ($old -and $old.version -ceq $version -and $old.signature -cne $manifest.signature -and -not $ManifestOnly) { throw "$where 上已有同版本不同内容的更新清单，要改召回或者更新日志请用 -ManifestOnly" }
	}
	if ($Current.github.signature -cne $manifest.signature) {
		$release = $Current.channel
		if (-not $release) {
			$release = Invoke-ReleaseApi 'releases' POST @{
				tag_name = $channel; target_commitish = $commit; name = '格律 Rust 版的更新清单'; draft = $false; prerelease = $true; make_latest = 'false'
				body = "格律 Rust 版的自动更新读取这里的 latest.json，不用手动下载。安装包在 $($rule.Tag)X.Y.Z 的发行版里。"
			}
			Assert-LatestKept "创建预发布 $channel"
		}
		foreach ($asset in @($release.assets | Where-Object name -CEQ $staged)) { Invoke-ReleaseApi "releases/assets/$($asset.id)" DELETE | Out-Null }
		Send-ChannelAsset (Join-Path $directory $staged)
		$release = Invoke-ReleaseApi "releases/$($release.id)"
		$next = $release.assets | Where-Object name -CEQ $staged
		$hash = (Get-FileHash -LiteralPath (Join-Path $directory $staged)).Hash.ToLowerInvariant()
		if (-not $next -or $next.digest -ne "sha256:$hash") { throw '传上去的更新清单和本机的不一样，没有换' }
		foreach ($asset in @($release.assets | Where-Object name -CEQ 'latest.json')) { Invoke-ReleaseApi "releases/assets/$($asset.id)" DELETE | Out-Null }
		Invoke-ReleaseApi "releases/assets/$($next.id)" PATCH @{ name = 'latest.json' } | Out-Null
		Assert-LatestKept '更换 GitHub 上的清单'
	}
	Wait-PublicCheck 'GitHub 上公开的清单' 12 { Assert-SameManifest (Get-PublicJson "https://github.com/$repo/releases/download/$channel/latest.json") }
	if ($Current.mirror.signature -cne $manifest.signature) {
		Invoke-RustObject 'latest.json' (Join-Path $directory 'latest.json') -Replace:([bool]$Current.mirror) | Out-Null
	}
	Wait-PublicCheck '镜像上公开的清单' 6 { Assert-SameManifest (Get-PublicJson "$($mirror.Base)/releases/rust/latest.json") }
}

# 发行页上除了正文以外的东西，用来核对改正文时没有动到别的。
function Get-PageFacts($Release) {
	$assets = @($Release.assets | Sort-Object id | ForEach-Object { "$($_.id) $($_.name) $($_.size) $($_.state) $($_.digest)" })
	return (@($Release.id, $Release.tag_name, $Release.name, $Release.target_commitish, $Release.draft, $Release.prerelease, $Release.published_at) + $assets) -join "`n"
}

# 经典版的发行页指着的是它发布时最新的 Rust 版，以后只发 Rust 版时由这里换成新的。
function Update-ClassicPage {
	$route = "releases/$($kept.id)"
	$before = Invoke-ReleaseApi $route
	# 读到的正文不对就不能写回去。
	if ("$($before.body)" -cnotmatch '(?m)^## 本版更新' -or $before.body.Contains([char]0xfffd)) { throw "读到的 $($kept.tag_name) 发行说明不完整，没有改。Rust 版已经发布好，查明原因后重跑原命令" }
	$body = Set-RustLink $before.body $version
	if ($before.body -ceq $body) {
		Write-Host "$($kept.tag_name) 的发行页已经指向这一版"
		return
	}
	# 留一份改之前的，万一写坏了能改回去。
	[IO.File]::WriteAllText((Join-Path $directory "$($kept.tag_name)-before.md"), $before.body)
	Invoke-ReleaseApi $route PATCH @{ body = $body } | Out-Null
	Assert-LatestKept '更新经典版发行页'
	$after = Invoke-ReleaseApi $route
	if ($after.body.Replace("`r", '').Trim() -cne $body.Replace("`r", '').Trim() -or (Get-PageFacts $after) -cne (Get-PageFacts $before)) {
		throw "$($kept.tag_name) 的发行页改完和预期的不一样，请人工核对。改之前的正文在 $directory"
	}
	Write-Host "$($kept.tag_name) 的发行页已改为指向 $tag，别的没有变"
}

function Assert-PublicLatest {
	Wait-PublicCheck '匿名看到的 latest 仍是经典版' 3 {
		$public = Get-PublicJson "https://api.github.com/repos/$repo/releases/latest"
		Assert-ClassicLatest $public | Out-Null
		if ($public.id -ne $kept.id) { throw "latest 已经变成 $($public.tag_name)" }
	}
}

function Invoke-RustRelease {
	$mirror = Get-MirrorConfig
	if (-not (Get-Command ossutil -ErrorAction SilentlyContinue)) { throw '请先安装官方 ossutil v2 并加入 PATH' }
	$toolVersion = & ossutil version
	if ($LASTEXITCODE -or "$toolVersion" -notmatch '\b2\.\d+\.\d+') { throw '发布需要官方 ossutil v2' }
	$commit = Get-MainCommit
	if (-not (Invoke-ReleaseApi '').permissions.push) { throw 'gh 需要发行版写权限' }
	$changelog = [IO.File]::ReadAllText((Join-Path $root 'docs/CHANGELOG-Rust.md')).Replace("`r", '')
	$changes = Get-RustChanges
	$kept = Invoke-ReleaseApi 'releases/latest'
	Assert-ClassicLatest $kept | Out-Null
	$release = Get-ExistingRelease
	if ($ManifestOnly) {
		if (-not $release -or $release.draft) { throw "$tag 还没有发布，不能只换清单" }
	}
	else {
		Assert-RustTarget $release
		if ($release -and -not (Test-Path -LiteralPath $receipt)) { throw '同版草稿或发行版已存在，缺少本地构建记录，不重打、不补发' }
		if (-not $release -or $release.draft) {
			if ($version -in $settings.Recalled) { throw "$version 已经被召回，不能发布" }
			# 刚推送版本提交时检查可能还在排队，正式发布自动等待。
			for ($i = 0; $i -lt 60; $i++) {
				$run = (Invoke-ReleaseApi "actions/workflows/build.yml/runs?branch=main&event=push&head_sha=$commit").workflow_runs | Select-Object -First 1
				if ($run.conclusion -eq 'success' -and $run.head_sha -eq $commit) { break }
				if (-not $Publish -or $run.status -eq 'completed' -or $i -eq 59) { throw '该提交的 main 编译检查尚未通过' }
				Start-Sleep -Seconds 10
			}
		}
	}
	$current = Get-RustManifests
	$public = $release -and -not $release.draft
	if (-not $public -and ($current.github.version -ceq $version -or $current.mirror.version -ceq $version)) { throw '更新清单已指向尚未公开的版本，停止发布' }
	$exists = Invoke-RustObject $installer
	if ($exists -and -not $ManifestOnly -and -not (Test-Path -LiteralPath $receipt)) { throw "镜像已有同名对象，无本机签名包记录：$installer" }
	if (-not $Publish) {
		Write-Host "$tag 只读预检通过，什么都没有上传。写入权限和实际下载在正式发布时验证。"
		return
	}
	New-Item -ItemType Directory -Force $directory | Out-Null
	$lock = [IO.File]::Open((Join-Path $directory 'publish.lock'), 'OpenOrCreate', 'ReadWrite', 'None')
	try {
		if ($ManifestOnly) {
			$asset = $release.assets | Where-Object name -CEQ $installer
			if (@($release.assets).Count -ne 1 -or -not $asset -or $asset.digest -notmatch '^sha256:([a-f0-9]{64})$') { throw "$tag 的附件不对，不能只换清单" }
			$file = [pscustomobject]@{ Name = $installer; Size = $asset.size; Hash = $Matches[1] }
			$manifest = New-RustManifest $file.Size $file.Hash
		}
		else {
			$file = Get-RustBuild $release
			$manifest = New-RustManifest $file.Size $file.Hash
			$notes = Get-RustNotes $file
			[IO.File]::WriteAllText((Join-Path $directory 'notes.md'), $notes)
			Write-Host $notes
			if ((Get-MainCommit) -ne $commit) { throw '预检后 main 已改变' }
			$release = Get-ExistingRelease
			Assert-RustTarget $release
			if ($release -and -not $release.draft) {
				Assert-RustAssets $release -Complete
				Write-Host "$tag 已发布，只复核并补齐镜像和清单"
				Publish-RustMirror
			}
			else { $release = Invoke-RustDraft $release }
		}
		# 两处都能匿名下载、核对通过才换清单。
		Wait-PublicCheck 'GitHub 公开下载' 6 { Assert-Download $file "https://github.com/$repo/releases/download/$tag/$($file.Name)" }
		Assert-Download $file "$($mirror.Base)/releases/rust/$version/$($file.Name)"
		Publish-RustManifest $current
		if (-not $ManifestOnly) { Update-ClassicPage }
		Assert-LatestKept '全部做完'
		Assert-PublicLatest
		Write-Host "Rust 版发布复核通过 https://github.com/$repo/releases/tag/$tag"
	}
	finally {
		$lock.Dispose()
	}
}

# 离线演练只加载函数，换掉对外的读写。
if ($MyInvocation.InvocationName -ne '.') { Invoke-RustRelease }
