#requires -Version 7.4
<#
.SYNOPSIS
	离线检查官网：用替身服务代替 GitHub、镜像和线上的网站，检查 Rust 版还没有发布、已经发布、读取出错和被召回时组装出来的网站。

.DESCRIPTION
	不联网，不用 gh，也不读证书库。清单用当场生成的证书签名，只在内存里，网站从一份临时的仓库副本组装，里面换成这张证书。
	临时文件和各种情况下的网站都在 artifacts/site-test（已被 git 忽略），每次重新生成。

	检查：pwsh tools/Test-Site.ps1
	在浏览器里看发布后的样子：pwsh tools/Test-Site.ps1 -Preview released
#>
param(
	# 不做检查，只组装这一种情况并在本机预览：released 已经发布，paused 最新的一版被召回，unreleased 还没有发布
	[ValidateSet('', 'released', 'paused', 'unreleased')][string]$Preview = '',
	[int]$Port = 8080
)

$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest
$root = Split-Path $PSScriptRoot -Parent
$work = Join-Path $root 'artifacts/site-test'
$copy = Join-Path $work 'repo'
$repo = 'mizepeng/partita'
$mirror = 'https://downloads.example.org/partita'
$releases = "https://github.com/$repo/releases"
$api = "https://api.github.com/repos/$repo"
$githubManifest = "$releases/download/rust/latest.json"
$mirrorManifest = "$mirror/releases/rust/latest.json"
$online = 'https://mizepeng.github.io/partita/data/release.json'

if (Test-Path -LiteralPath $work) { Remove-Item -LiteralPath $work -Recurse -Force }
foreach ($one in 'docs/CHANGELOG.md', 'docs/THANKS.md', 'installer/EditionRules.ps1', 'src/MyDesktop/Assets/app.png', 'src/MyDesktop/Assets/app.ico') {
	New-Item -ItemType Directory -Force (Split-Path (Join-Path $copy $one) -Parent) | Out-Null
	Copy-Item -LiteralPath (Join-Path $root $one) -Destination (Join-Path $copy $one)
}
Copy-Item -LiteralPath (Join-Path $root 'site') -Destination $copy -Recurse
$key = [Security.Cryptography.RSA]::Create(2048)
$request = [Security.Cryptography.X509Certificates.CertificateRequest]::new('CN=Site test', $key,
	[Security.Cryptography.HashAlgorithmName]::SHA256, [Security.Cryptography.RSASignaturePadding]::Pkcs1)
$certificate = $request.CreateSelfSigned([DateTimeOffset]::Now.AddDays(-1), [DateTimeOffset]::Now.AddDays(1))
[IO.File]::WriteAllBytes((Join-Path $copy 'installer/MyDesktop.cer'), $certificate.Export('Cert'))
$rustLog = Join-Path $copy 'docs/CHANGELOG-Rust.md'
$sampleLog = @'
# 格律 Rust 版更新日志

## 2.0.1（2027-02-03）

- 修复：示例，这一条只在已经有 2.0.1 时显示

## 2.0.0（2027-02-01）

- 新增：格律 Rust 版第一个正式版，用 Rust 重写，功能和经典版保持同步，占用内存更少，电脑上不用另外安装 .NET
- 新增：在「设置 → 备份」里可以恢复换版本前的设置
'@.Replace("`r", '')

# 替身服务：地址对着一组回答，每次请求用掉一个，最后一个一直留着。没有写的地址回答 404。
$answers = [hashtable]::Synchronized(@{})
$asked = [Collections.Concurrent.ConcurrentQueue[string]]::new()
$probe = [Net.Sockets.TcpListener]::new([Net.IPAddress]::Loopback, 0)
$probe.Start()
$standIn = "http://localhost:$($probe.LocalEndpoint.Port)"
$probe.Stop()
$listener = [Net.HttpListener]::new()
$listener.Prefixes.Add("$standIn/")
$listener.Start()
$server = Start-ThreadJob {
	$listener, $answers, $asked = $using:listener, $using:answers, $using:asked
	while ($listener.IsListening) {
		try { $context = $listener.GetContext() }
		catch { break }
		$url = 'https:/' + $context.Request.Url.PathAndQuery
		$asked.Enqueue($url)
		$list = $answers[$url]
		$answer = if (-not $list) { @{ Status = 404; Body = '{}' } } else { $list[0] }
		if ($list -and $list.Count -gt 1) { $list.RemoveAt(0) }
		$context.Response.StatusCode = $answer.Status
		$bytes = [Text.Encoding]::UTF8.GetBytes($answer.Body)
		$context.Response.OutputStream.Write($bytes, 0, $bytes.Length)
		$context.Response.Close()
	}
}

function Set-Answer([string]$Url, [object[]]$List) {
	$made = [Collections.Generic.List[object]]::new()
	foreach ($one in $List) {
		if ($one -is [int]) { $made.Add(@{ Status = $one; Body = '{}' }) }
		elseif ($one -is [string]) { $made.Add(@{ Status = 200; Body = $one }) }
		else { $made.Add(@{ Status = 200; Body = (ConvertTo-Json $one -Depth 6) }) }
	}
	$answers[$Url] = $made
}

function New-Asset([string]$Tag, [string]$Name, [long]$Size) {
	$hash = [Convert]::ToHexString([Security.Cryptography.SHA256]::HashData([Text.Encoding]::UTF8.GetBytes($Name))).ToLowerInvariant()
	return [ordered]@{ name = $Name; size = $Size; state = 'uploaded'; digest = "sha256:$hash"; browser_download_url = "$releases/download/$Tag/$Name" }
}

function New-Release([string]$Tag, [string]$Folder, [string]$Time, [object[]]$Assets) {
	$lines = $Assets | ForEach-Object { "[国内下载]($mirror/releases/$Folder/$($_.name)) · [GitHub]($($_.browser_download_url))" }
	return [ordered]@{ tag_name = $Tag; draft = $false; prerelease = $false; published_at = $Time; html_url = "$releases/tag/$Tag"; body = $lines -join "`n"; assets = @($Assets) }
}

function New-Manifest([string]$Version, [string[]]$Recalled = @(), [string]$Hash = '', [switch]$BadSignature) {
	$asset = New-Asset "rust-v$Version" "Partita-Rust-Setup-$Version.exe" 9876543
	if (-not $Hash) { $Hash = $asset.digest.Substring(7) }
	$made = [ordered]@{ version = $Version; size = $asset.size; sha256 = $Hash; recalled = @($Recalled); changelog = $sampleLog }
	$text = "Partita/rust/v1`n$Version`n$($made.size)`n$($made.sha256)`n$($made.recalled -join ',')`n$sampleLog"
	if ($BadSignature) { $text += '改过' }
	$made.signature = [Convert]::ToBase64String($key.SignData([Text.Encoding]::UTF8.GetBytes($text),
			[Security.Cryptography.HashAlgorithmName]::SHA256, [Security.Cryptography.RSASignaturePadding]::Pkcs1))
	return $made
}

# Tags 是已经公开的 Rust 版。没有另外写的清单都回答 404。
function Reset-StandIn([string[]]$Tags = @()) {
	$answers.Clear()
	$asked.Clear()
	$files = (New-Asset 'v1.28.0' 'Partita-Setup-1.28.0.exe' 4832912), (New-Asset 'v1.28.0' 'Partita-Offline-1.28.0.exe' 64886104)
	$classic = New-Release 'v1.28.0' '1.28.0' '2027-02-01T02:00:00Z' $files
	$classic | ConvertTo-Json -Depth 6 | Set-Content -LiteralPath (Join-Path $work 'classic.json')
	Set-Answer "$api/releases/latest" $classic
	Set-Answer "$api/git/matching-refs/tags/rust-v" (ConvertTo-Json @($Tags | ForEach-Object { @{ ref = "refs/tags/rust-v$_" } }) -AsArray)
	foreach ($one in $Tags) {
		Set-Answer "$api/releases/tags/rust-v$one" (New-Release "rust-v$one" "rust/$one" '2027-02-01T03:00:00Z' (New-Asset "rust-v$one" "Partita-Rust-Setup-$one.exe" 9876543))
	}
	[IO.File]::WriteAllText($rustLog, $sampleLog)
}

function Build-Site([string]$Name, [hashtable]$More = @{ StandIn = $standIn; RustWait = 1 }) {
	$out = Join-Path $work $Name
	# 6 是提示，3 是警告，只留到要查的时候
	$script:said = & (Join-Path $copy 'site/Build-Site.ps1') -Out $out @More 3>&1 6>&1 | Out-String
	return $out
}

function Assert-True($Value, [string]$Message) {
	if (-not $Value) { throw $Message }
}

function Assert-Stopped([string]$Name, [string]$Expected) {
	try { Build-Site $Name | Out-Null }
	catch {
		Assert-True ($_.Exception.Message -like "*$Expected*") "${Name}：停下的原因不对：$($_.Exception.Message)"
		Write-Host "通过：$Name，停下了，没有网站包可以部署"
		return
	}
	throw "${Name}：应该停下，却组装出来了"
}

# 所有页面都没有剩下条件标记，站内的链接和锚点都对得上。
function Assert-Pages([string]$Out) {
	$pages = @{}
	foreach ($file in Get-ChildItem -LiteralPath $Out -Recurse -Filter '*.html') { $pages[$file.FullName] = [IO.File]::ReadAllText($file.FullName) }
	Assert-True ($pages.Count -eq 10) "页面数不对：$($pages.Count)"
	foreach ($page in $pages.Keys) {
		Assert-True ($pages[$page] -cnotmatch '<!-- (if|else|end)') "$page 里留下了条件标记"
		foreach ($match in [regex]::Matches($pages[$page], '\b(?:href|src|poster)="([^"]*)"')) {
			$link = $match.Groups[1].Value
			if ($link -match '^(https?:|#$)') { continue }
			$anchor = if ($link.Contains('#')) { $link.Substring($link.IndexOf('#') + 1) } else { '' }
			$path = ($link -split '[?#]')[0]
			$target = if ($path) { [IO.Path]::GetFullPath((Join-Path (Split-Path $page -Parent) $path)) } else { $page }
			if ((Test-Path -LiteralPath $target -PathType Container)) { $target = Join-Path $target 'index.html' }
			Assert-True (Test-Path -LiteralPath $target -PathType Leaf) "$page 里的链接打不开：$link"
			if ($anchor) { Assert-True ($pages[$target] -match "\bid=""$([regex]::Escape($anchor))""") "$page 里的锚点不存在：$link" }
		}
	}
}

# 期望的版本是空的，表示网站里不能有 Rust 版。
function Assert-Site([string]$Name, [string]$Version = '', [switch]$Paused) {
	$out = Build-Site $Name
	Assert-Pages $out
	$info = Get-Content -LiteralPath (Join-Path $out 'data/release.json') -Raw | ConvertFrom-Json
	Assert-True ($info.version -ceq '1.28.0' -and $info.installer.mirror -and $info.offline.mirror) "${Name}：经典版的信息不对"
	$home1, $home2 = 'index.html', 'en/index.html' | ForEach-Object { [IO.File]::ReadAllText((Join-Path $out $_)) }
	if (-not $Version) {
		Assert-True (-not $info.PSObject.Properties['rust'] -and -not (Test-Path (Join-Path $out 'data/CHANGELOG-Rust.md'))) "${Name}：不应该有 Rust 版的信息"
		foreach ($text in $home1, $home2) { Assert-True ($text -cnotmatch 'Rust') "${Name}：首页提到了 Rust 版" }
	}
	else {
		Assert-True ($info.rust.version -ceq $Version -and $info.rust.paused -eq [bool]$Paused -and [bool]$info.rust.installer -ne [bool]$Paused) "${Name}：Rust 版的信息不对"
		if (-not $Paused) {
			Assert-True ($info.rust.installer.mirror -ceq "$mirror/releases/rust/$Version/Partita-Rust-Setup-$Version.exe" -and
				$info.rust.installer.url -ceq "$releases/download/rust-v$Version/Partita-Rust-Setup-$Version.exe") "${Name}：Rust 版的下载地址不对"
		}
		foreach ($text in $home1, $home2) {
			Assert-True ($text -match 'data-edition="rust"') "${Name}：首页没有 Rust 版"
			Assert-True (($text -match 'class="edition-paused"') -eq [bool]$Paused) "${Name}：暂停提供的说明不对"
		}
	}
	Write-Host "通过：$Name$(if ($Version) { "，Rust 版 $Version$(if ($Paused) { ' 暂停提供' })" } else { '，只有经典版' })"
	return $info
}

try {
	if ($Preview) {
		Reset-StandIn $(if ($Preview -ne 'unreleased') { '2.0.0' } else { @() })
		if ($Preview -ne 'unreleased') { Set-Answer $githubManifest (New-Manifest '2.0.0' $(if ($Preview -eq 'paused') { '2.0.0' } else { @() })) }
		& (Join-Path $copy 'site/Build-Site.ps1') -Out (Join-Path $work $Preview) -StandIn $standIn -Serve -Port $Port
		return
	}

	Reset-StandIn
	Set-Answer $mirrorManifest 403
	$null = Assert-Site '还没有发布'
	Assert-True (-not ($asked -match 'github.io')) '还没有发布时不用看线上的网站'
	Reset-StandIn
	Set-Answer $githubManifest 500
	Set-Answer $mirrorManifest 500
	$null = Assert-Site '还没有发布，清单都连不上'
	Build-Site '只用本地的发行版文件' @{ ReleaseFile = (Join-Path $work 'classic.json') } | Out-Null
	foreach ($file in Get-ChildItem -LiteralPath (Join-Path $work '还没有发布') -Recurse -File) {
		$other = $file.FullName.Replace('还没有发布', '只用本地的发行版文件')
		Assert-True ((Get-FileHash -LiteralPath $file.FullName).Hash -eq (Get-FileHash -LiteralPath $other).Hash) "两种方式组装的网站不一样：$other"
	}
	Write-Host '通过：-ReleaseFile 不联网，和还没有发布时的网站相同'

	Reset-StandIn '2.0.0'
	Set-Answer $githubManifest (New-Manifest '2.0.0')
	$info = Assert-Site '已经发布' '2.0.0'
	Assert-True ($info.rust.changelog -ceq 'CHANGELOG-Rust.md' -and $info.rust.publishedAt -is [datetime]) '更新日志或发布时间不对'
	Assert-True (-not ($asked -contains $mirrorManifest)) 'GitHub 的清单能用时不用读镜像'
	# 本机预览用的是 Windows PowerShell 5.1，线上用的是 PowerShell 7，两边要一样
	$old = Join-Path $work '已经发布，用 5.1 组装'
	$said = & powershell.exe -NoProfile -ExecutionPolicy Bypass -File (Join-Path $copy 'site/Build-Site.ps1') -Out $old -StandIn $standIn 2>&1 | Out-String
	Assert-True ($LASTEXITCODE -eq 0) "Windows PowerShell 5.1 组装失败：$said"
	$made = Get-Content -LiteralPath (Join-Path $old 'data/release.json') -Raw | ConvertFrom-Json | ConvertTo-Json -Depth 6
	Assert-True ($made -ceq ($info | ConvertTo-Json -Depth 6)) 'Windows PowerShell 5.1 组装的版本信息不一样'
	foreach ($one in Get-ChildItem -LiteralPath $old -Recurse -Filter '*.html') {
		$other = $one.FullName.Replace($old, (Join-Path $work '已经发布'))
		Assert-True ((Get-FileHash -LiteralPath $one.FullName).Hash -eq (Get-FileHash -LiteralPath $other).Hash) "Windows PowerShell 5.1 组装的页面不一样：$other"
	}
	Write-Host '通过：Windows PowerShell 5.1 组装的网站相同'
	Remove-Item -LiteralPath $rustLog
	$info = Assert-Site '已经发布，没有更新日志' '2.0.0'
	Assert-True (-not $info.rust.changelog) '没有更新日志时要写空'

	Reset-StandIn '2.0.0'
	Set-Answer $githubManifest (New-Manifest '2.0.0' '2.0.0')
	$null = Assert-Site '最新的一版被召回' '2.0.0' -Paused
	Reset-StandIn '2.0.0', '2.0.1'
	Set-Answer $githubManifest (New-Manifest '2.0.1' '2.0.0')
	$info = Assert-Site '召回以后有了修好的版本' '2.0.1'
	Assert-True ($info.rust.recalled -contains '2.0.0') '召回过的版本没有写进网站'

	# 一处有问题，用另一处的
	Reset-StandIn '2.0.0'
	Set-Answer $githubManifest 500
	Set-Answer $mirrorManifest (New-Manifest '2.0.0')
	$null = Assert-Site 'GitHub 的清单读不到，用镜像的' '2.0.0'
	Set-Answer $githubManifest (New-Manifest '2.0.0' -BadSignature)
	$null = Assert-Site 'GitHub 的清单签名不对，用镜像的' '2.0.0'

	# 发布时先公开、后换清单
	Reset-StandIn '2.0.0'
	Set-Answer $githubManifest 404, 404, (New-Manifest '2.0.0')
	Set-Answer $mirrorManifest 403
	$build = @{ StandIn = $standIn; RustWait = 20 }
	$out = Build-Site '等清单跟上' $build
	Assert-True ((Get-Content -LiteralPath (Join-Path $out 'data/release.json') -Raw | ConvertFrom-Json).rust.version -ceq '2.0.0') '没有等到清单'
	Write-Host '通过：公开以后清单才放上去，等到了再组装'
	Reset-StandIn '2.0.0', '2.0.1'
	Set-Answer $githubManifest (New-Manifest '2.0.0')
	$null = Assert-Site '新版公开了，清单一直没有换' '2.0.0'
	Assert-True ($said -match '清单还是 2.0.0') '没有提醒清单落后'

	# 已经发布过，读不到清单
	Reset-StandIn '2.0.0'
	Set-Answer $online 404
	$null = Assert-Site '第一次公开了，还没有清单'
	Assert-True ($said -match '还没有清单') '没有提醒还没有清单'
	Set-Answer $online @{ version = '1.28.0'; rust = @{ version = '2.0.0' } }
	Assert-Stopped '线上已经有 Rust 版，清单却是 404' '线上的页面保持原样'
	Set-Answer $online 500
	Assert-Stopped '清单是 404，线上的网站也读不到' '不能确定'
	Set-Answer $githubManifest 500
	Set-Answer $mirrorManifest 500
	Assert-Stopped '清单都连不上' '线上的页面保持原样'
	Set-Answer $mirrorManifest (New-Manifest '2.0.0' -BadSignature)
	Assert-Stopped '清单的签名不对' '没有通过核对'
	Set-Answer $githubManifest (New-Manifest '2.0.0' -Hash ('a' * 64))
	Assert-Stopped '清单和发行版的安装包不一样' '和清单里的不一样'
	Set-Answer $githubManifest (New-Manifest '2.0.0')
	Set-Answer "$api/releases/tags/rust-v2.0.0" 404
	Assert-Stopped '清单指着的发行版不存在' '失败'
	Write-Host "官网检查全部通过，各种情况下的网站在 $work"
}
finally {
	$listener.Stop()
	$server | Stop-Job -PassThru | Remove-Job -Force
	$certificate.Dispose()
	$key.Dispose()
}
