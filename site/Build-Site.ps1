<#
.SYNOPSIS
	组装 MyDesktop 官网，可选在本机预览。

.DESCRIPTION
	官网是 site/ 目录下手写的静态页面（HTML、CSS、原生 JS），没有框架，也没有构建工具。
	本脚本把这些页面和仓库里的内容一起放进输出目录，网站里的内容都只有一份来源：
	  - docs/CHANGELOG.md、docs/THANKS.md 复制到 data/，页面用 JS 读出来显示；
	  - 最新正式版 Release 的版本号、发布时间、安装包地址、大小和 SHA-256 用 gh 读出，写进 data/release.json；
	  - Rust 版发布以后，再读它的更新清单和发行版写进 data/release.json 的 rust，复制 docs/CHANGELOG-Rust.md，页面变成两版并列；
	  - 程序图标 src/MyDesktop/Assets/app.png、app.ico 复制成 assets/img/app.png、favicon.ico。
	GitHub Actions（.github/workflows/site.yml）和本机预览用的都是这个脚本，两边组装出来的网站一样。

	本机预览（要先用 gh auth login 登录过 GitHub）：
	  powershell -ExecutionPolicy Bypass -File site/Build-Site.ps1 -Serve
	然后打开 http://localhost:8080/ ，按 Ctrl+C 停止。输出目录默认是 artifacts/site（已被 git 忽略）。
	预览时页面直接读 site/ 里的文件，改完刷新就能看到；更新日志、致谢和版本信息要重新运行脚本才会更新。

	上线（由开发者本人操作，只需做一次）：
	  1. 把含 site/ 和 .github/workflows/site.yml 的提交合进 main 并推送；
	  2. 打开 GitHub 仓库的 Settings → Pages，Build and deployment 的 Source 选「GitHub Actions」；
	  3. 在 Actions 页手动运行一次「官网」工作流，完成后网址是 https://mizepeng.github.io/partita/ 。
	之后每次发布 Release，或者推送到 main 的提交改了 site/、更新日志、致谢、程序图标，网站都会自动重新部署。

	两个版本：经典版来自 releases/latest，Rust 版来自固定标签 rust 的 latest.json，约定见 docs/dev/requirements/20270101-rust-release/contract.md。
	  - 还没有发布时，页面和只有经典版时一样。页面里 <!-- if rust --> 到 <!-- end --> 之间的内容在组装时就去掉了；
	  - 已经发布过，清单却读不到或者没有通过核对，就报错停下。没有新的网站包，线上的页面保持原样，不会把 Rust 版撤下；
	  - 发布 Rust 版时，GitHub 先通知发布、后换清单，所以会等清单跟上，最多等 RustWait 秒；
	  - 只换清单（召回）不会触发部署，要手动运行一次「官网」工作流；
	  - 推荐哪一版，只改 site/assets/site.js 里 SITE 的 recommended。
	离线检查和预览发布后的样子用 tools/Test-Site.ps1。

	中英双语：中文页面在 site/ 根目录，英文页面在 site/en/ 下，两边一一对应，改一边要同步另一边；
	脚本里的界面文字用 T(中文, 英文) 同时写在 site/assets/site.js 里，英文用词以程序的英文界面（src/MyDesktop/Core/L*.cs）为准。
	更新日志和致谢名单只有中文，英文页面照原文显示。

	国内下载由 installer/Publish-FreeEdition.ps1 验证并写入发行说明，Actions 无需配置 OSS 凭据。旧版不显示不存在的包。
	官网不影响自动更新：自动更新读的是 GitHub 发行版和 docs/CHANGELOG.md，网站只读不改；docs/CHANGELOG.md 不能挪位置。
#>
param(
	# 输出目录，默认是仓库下的 artifacts/site
	[string]$Out = (Join-Path (Split-Path $PSScriptRoot -Parent) 'artifacts/site'),
	# 组装完在本机起一个静态文件服务器预览
	[switch]$Serve,
	[int]$Port = 8080,
	# 只用这一份经典版发行版 JSON，不联网，当作 Rust 版还没有发布
	[string]$ReleaseFile,
	# Rust 版已经公开、清单还没有跟上时最多等多少秒
	[int]$RustWait = 300,
	# 离线检查用：所有地址改成从这个替身服务读取，例如 http://localhost:8123
	[string]$StandIn
)

$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest

$repoRoot = Split-Path $PSScriptRoot -Parent
$repoName = 'mizepeng/partita'
$siteUrl = 'https://mizepeng.github.io/partita'
. (Join-Path $repoRoot 'installer/EditionRules.ps1')
$Out = $ExecutionContext.SessionState.Path.GetUnresolvedProviderPathFromPSPath($Out)

# 输出目录会被整个清空重建，不能指到仓库或 site 目录本身
foreach ($forbidden in @($repoRoot, $PSScriptRoot)) {
	if ($Out.TrimEnd('\', '/') -eq $forbidden.TrimEnd('\', '/')) {
		throw "输出目录不能是 $forbidden"
	}
}
if (Test-Path $Out) {
	Remove-Item $Out -Recurse -Force
}
New-Item -ItemType Directory -Force $Out | Out-Null

# 2. 更新日志和致谢名单，原样复制，由页面上的 JS 解析
$dataDir = Join-Path $Out 'data'
New-Item -ItemType Directory -Force $dataDir | Out-Null
Copy-Item (Join-Path $repoRoot 'docs/CHANGELOG.md') $dataDir
Copy-Item (Join-Path $repoRoot 'docs/THANKS.md') $dataDir

# 3. 程序图标
$imgDir = Join-Path $Out 'assets/img'
New-Item -ItemType Directory -Force $imgDir | Out-Null
Copy-Item (Join-Path $repoRoot 'src/MyDesktop/Assets/app.png') (Join-Path $imgDir 'app.png')
Copy-Item (Join-Path $repoRoot 'src/MyDesktop/Assets/app.ico') (Join-Path $Out 'favicon.ico')

# 4. 两个版本的发行版
Add-Type -AssemblyName System.Net.Http
$http = [Net.Http.HttpClient]::new()
$http.Timeout = [TimeSpan]::FromSeconds(30)
$http.DefaultRequestHeaders.CacheControl = [Net.Http.Headers.CacheControlHeaderValue]@{ NoCache = $true }

function Write-Notice([string]$Text) {
	if ($env:GITHUB_ACTIONS) { Write-Host "::warning::$Text" }
	else { Write-Warning $Text }
}

# 匿名读一个地址。Status 是 0 表示没有得到能用的回答：连不上、超时，或者对方说自己出错、请求太多。这几种先重试两次。
function Read-Web([string]$Url) {
	$address = if ($StandIn) { $StandIn.TrimEnd('/') + $Url.Substring('https:/'.Length) } else { $Url }
	for ($try = 1; ; $try++) {
		try {
			$response = $http.GetAsync($address).GetAwaiter().GetResult()
			try {
				$status = [int]$response.StatusCode
				if ($status -eq 200) {
					return @{ Status = 200; Text = [Text.Encoding]::UTF8.GetString($response.Content.ReadAsByteArrayAsync().GetAwaiter().GetResult()) }
				}
			}
			finally {
				$response.Dispose()
			}
			$problem = "HTTP $status"
			if ($status -in 403, 404) { return @{ Status = $status; Text = $problem } }
		}
		catch {
			$problem = $_.Exception.GetBaseException().Message
		}
		if ($try -ge 3) { return @{ Status = 0; Text = $problem } }
		Start-Sleep -Seconds $(if ($StandIn) { 0 } else { 3 * $try })
	}
}

function Read-Api([string]$Route) {
	if ($StandIn) {
		$answer = Read-Web "https://api.github.com/repos/$repoName/$Route"
		if ($answer.Status -ne 200) { throw "读取 GitHub 的 $Route 失败：$($answer.Text)" }
		$json = $answer.Text
	}
	else {
		$json = gh api --hostname github.com "repos/$repoName/$Route"
		if ($LASTEXITCODE -ne 0) { throw "读取 GitHub 的 $Route 失败，请核对 gh 身份" }
	}
	$value = ($json -join [Environment]::NewLine) | ConvertFrom-Json
	return $value
}

function Format-Time($Value) {
	if ($Value -isnot [datetime]) { return $Value }
	return $Value.ToUniversalTime().ToString("yyyy-MM-dd'T'HH:mm:ss'Z'", [Globalization.CultureInfo]::InvariantCulture)
}

# Folder 是镜像上 releases/ 下面的文件夹，经典版是空的，Rust 版是 rust/。
function Get-DownloadInfo($Release, [string]$Prefix, [string]$Version, [string]$Folder = '') {
	$assets = @($Release.assets | Where-Object { $_.name -like "$Prefix-*.exe" })
	if (-not $assets.Count) { return $null }
	$name = "$Prefix-$Version.exe"
	$asset = $assets[0]
	$url = "https://github.com/$repoName/releases/download/$($Release.tag_name)/$name"
	if ($assets.Count -ne 1 -or $asset.name -cne $name -or $asset.state -ne 'uploaded' -or $asset.size -le 0 -or
			$asset.browser_download_url -cne $url -or $asset.digest -notmatch '^sha256:([0-9a-f]{64})$') {
		throw "$($Release.tag_name) 的 $Prefix 安装包或 SHA-256 不正确"
	}
	$hash = $Matches[1]
	# 只接受发布入口写进正文、版本和文件名都匹配本版附件的 HTTPS 直链，两端文件相同由发布入口下载核对。旧版没有国内直链，退回 GitHub。
	$mirror = $null
	$object = [regex]::Escape("/releases/$Folder$Version/$name")
	$pattern = '\[国内下载\]\((https://[a-zA-Z0-9.-]+(?:/[a-zA-Z0-9_-][a-zA-Z0-9._-]*)*' + $object + ')\) · \[GitHub\]\('
	$pattern += [regex]::Escape($url) + '\)'
	if ($Release.body -cmatch $pattern) { $mirror = $Matches[1] }
	return [ordered]@{ name = $name; size = $asset.size; url = $url; sha256 = $hash; mirror = $mirror }
}

# 程序怎么核对清单，这里就怎么核对。
function ConvertTo-RustManifest([string]$Json) {
	if ([Text.Encoding]::UTF8.GetByteCount($Json) -gt 512KB) { throw '超过 512 KiB' }
	$manifest = $Json | ConvertFrom-Json
	foreach ($name in 'version', 'size', 'sha256', 'recalled', 'changelog', 'signature') {
		if ($manifest -isnot [pscustomobject] -or -not $manifest.PSObject.Properties[$name] -or $null -eq $manifest.$name) { throw "缺少 $name" }
	}
	Assert-EditionVersion rust $manifest.version
	if ($manifest.size -isnot [int] -and $manifest.size -isnot [long] -or $manifest.size -lt 1 -or $manifest.size -gt 200MB) { throw 'size 不对' }
	if ($manifest.sha256 -cnotmatch '^[0-9a-f]{64}\z') { throw 'sha256 不对' }
	if (-not "$($manifest.changelog)".Trim() -or $manifest.changelog.Contains("`r")) { throw 'changelog 不对' }
	$last = [version]'0.0.0'
	foreach ($one in @($manifest.recalled)) {
		Assert-EditionVersion rust $one
		if ([version]$one -le $last -or [version]$one -gt [version]$manifest.version) { throw 'recalled 的次序不对' }
		$last = [version]$one
	}
	$text = "Partita/rust/v1`n$($manifest.version)`n$($manifest.size)`n$($manifest.sha256)`n$(@($manifest.recalled) -join ',')`n$($manifest.changelog)"
	$certificate = [Security.Cryptography.X509Certificates.X509Certificate2]::new([IO.File]::ReadAllBytes((Join-Path $repoRoot 'installer/MyDesktop.cer')))
	$key = [Security.Cryptography.X509Certificates.RSACertificateExtensions]::GetRSAPublicKey($certificate)
	try {
		if (-not $key.VerifyData([Text.Encoding]::UTF8.GetBytes($text), [Convert]::FromBase64String($manifest.signature),
				[Security.Cryptography.HashAlgorithmName]::SHA256, [Security.Cryptography.RSASignaturePadding]::Pkcs1)) { throw '签名不对' }
	}
	finally {
		$key.Dispose()
		$certificate.Dispose()
	}
	return $manifest
}

# 先读 GitHub 的，不行再读镜像的。都没有能用的清单时，State 是 invalid（没有通过核对）、missing（明确回答没有）或 offline（都连不上）。
function Read-RustManifest([string]$Mirror) {
	$state = 'offline'
	$problems = @()
	$addresses = @("https://github.com/$repoName/releases/download/rust/latest.json")
	if ($Mirror) { $addresses += "$Mirror/releases/rust/latest.json" }
	foreach ($address in $addresses) {
		$answer = Read-Web $address
		if ($answer.Status -ne 200) {
			$problems += "$address 读不到（$($answer.Text)）"
			if ($answer.Status -and $state -eq 'offline') { $state = 'missing' }
			continue
		}
		try {
			return @{ State = 'ready'; Manifest = (ConvertTo-RustManifest $answer.Text); Problem = $problems -join '；' }
		}
		catch {
			$problems += "$address 没有通过核对（$($_.Exception.Message)）"
			$state = 'invalid'
		}
	}
	return @{ State = $state; Manifest = $null; Problem = $problems -join '；' }
}

# 线上的网站现在有没有 Rust 版。读不到就不能判断，要停下。
function Test-RustOnline {
	$answer = Read-Web "$siteUrl/data/release.json"
	if ($answer.Status -eq 404) { return $false }
	if ($answer.Status -ne 200) { throw "读不到线上的网站，不能确定它有没有 Rust 版：$($answer.Text)" }
	$online = $answer.Text | ConvertFrom-Json
	return [bool]$online.PSObject.Properties['rust']
}

# 返回 Rust 版的清单，还没有发布时返回空。公开 rust-vX.Y.Z 时才会有这个标签，用它判断是不是已经发布过、清单有没有跟上。
function Get-RustManifest([string]$Mirror) {
	$rule = Get-EditionRule rust
	$prefix = "refs/tags/$($rule.Tag)"
	$newest = Read-Api "git/matching-refs/tags/$($rule.Tag)" | ForEach-Object { $_.ref.Substring($prefix.Length) } |
		Where-Object { $_ -match $rule.Version } | Sort-Object { [version]$_ } | Select-Object -Last 1
	$watch = [Diagnostics.Stopwatch]::StartNew()
	while ($true) {
		$found = Read-RustManifest $Mirror
		if ($found.Problem) { Write-Host "Rust 版的清单：$($found.Problem)" }
		$behind = $newest -and (-not $found.Manifest -or [version]$found.Manifest.version -lt [version]$newest)
		if (-not $behind -or $found.State -eq 'invalid' -or $watch.Elapsed.TotalSeconds -ge $RustWait) { break }
		Write-Host "Rust 版 $newest 已经公开，清单还没有跟上，过一会儿再读"
		Start-Sleep -Seconds $(if ($StandIn) { 1 } else { 15 })
	}
	if ($found.State -eq 'invalid') { throw "Rust 版的清单没有通过核对，没有组装网站。$($found.Problem)" }
	if ($found.Manifest) {
		if ($behind) { Write-Notice "Rust 版 $newest 已经公开，清单还是 $($found.Manifest.version)，网站先显示 $($found.Manifest.version)" }
		return $found.Manifest
	}
	if (-not $newest) {
		Write-Host 'Rust 版还没有发布，只显示经典版'
		return $null
	}
	if ($found.State -eq 'missing' -and -not (Test-RustOnline)) {
		Write-Notice "Rust 版 $newest 已经公开，但还没有清单，网站先只显示经典版。清单放好以后请重新运行「官网」工作流"
		return $null
	}
	throw "Rust 版已经发布过，现在却读不到清单，没有组装网站，线上的页面保持原样。$($found.Problem)"
}

function Get-RustInfo([string]$Mirror) {
	$manifest = Get-RustManifest $Mirror
	if (-not $manifest) { return $null }
	$rule = Get-EditionRule rust
	$tag = "$($rule.Tag)$($manifest.version)"
	$release = Read-Api "releases/tags/$tag"
	if ($release.draft -or $release.prerelease -or $release.tag_name -cne $tag) { throw "Rust 版的清单是 $($manifest.version)，发行版 $tag 却不对" }
	$paused = @($manifest.recalled) -ccontains $manifest.version
	$installer = $null
	if (-not $paused) {
		$installer = Get-DownloadInfo $release $rule.Online $manifest.version 'rust/'
		if (-not $installer -or $installer.size -ne $manifest.size -or $installer.sha256 -cne $manifest.sha256) { throw "$tag 的安装包和清单里的不一样" }
	}
	return [ordered]@{
		version = $manifest.version
		tag = $tag
		publishedAt = Format-Time $release.published_at
		url = $release.html_url
		# 最新的一版也召回了，暂停提供
		paused = $paused
		recalled = @($manifest.recalled)
		# 仓库里没有 Rust 版的更新日志时是空的
		changelog = $null
		installer = $installer
	}
}

# 经典版和它的自动更新共用 releases/latest。-ReleaseFile 接受同格式 JSON，供离线测试。
if ($ReleaseFile) { $release = [IO.File]::ReadAllText((Resolve-Path -LiteralPath $ReleaseFile).Path) | ConvertFrom-Json }
else { $release = Read-Api 'releases/latest' }
if ($release.draft -or $release.prerelease -or $release.tag_name -cnotmatch '^v(\d+\.\d+\.\d+)$') {
	throw '需要正式版 vX.Y.Z'
}
$version = $Matches[1]
$installer = Get-DownloadInfo $release 'Partita-Setup' $version
if (-not $installer) { $installer = Get-DownloadInfo $release 'MyDesktop-Setup' $version }
if (-not $installer) { throw '最新正式版缺少在线安装包' }
$info = [ordered]@{
	version = $version
	tag = $release.tag_name
	publishedAt = Format-Time $release.published_at
	url = $release.html_url
	installer = $installer
	offline = Get-DownloadInfo $release 'Partita-Offline' $version
}
$rust = $null
if (-not $ReleaseFile) {
	# 镜像的地址只写在发行说明里
	$mirror = if ($installer.mirror) { $installer.mirror.Substring(0, $installer.mirror.Length - "/releases/$version/$($installer.name)".Length) } else { '' }
	$rust = Get-RustInfo $mirror
}
if ($rust) {
	$log = Join-Path $repoRoot 'docs/CHANGELOG-Rust.md'
	if (Test-Path -LiteralPath $log) {
		Copy-Item -LiteralPath $log $dataDir
		$rust.changelog = Split-Path $log -Leaf
	}
	$info.rust = $rust
}
[IO.File]::WriteAllText((Join-Path $dataDir 'release.json'), ($info | ConvertTo-Json -Depth 4), [Text.UTF8Encoding]::new($false))

# 5. 手写的页面和素材（脚本本身不放进网站）
$conditions = @{
	'rust' = [bool]$rust
	'rust-paused' = [bool]($rust -and $rust.paused)
	'rust-changelog' = [bool]($rust -and $rust.changelog)
}

# 页面里单独成行的 <!-- if 条件 -->、<!-- else -->、<!-- end --> 按 $conditions 取舍，可以嵌套。条件不成立的内容不会出现在网站里。
function Expand-Page([string]$Path) {
	$kept = [Collections.Generic.List[string]]::new()
	# 每一层是这一段要不要留下，外层不要的里面也都不要
	$stack = [Collections.Generic.Stack[bool]]::new()
	$stack.Push($true)
	$outer = [Collections.Generic.Stack[bool]]::new()
	foreach ($line in [IO.File]::ReadAllText($Path) -split "`n") {
		if ($line -cnotmatch '^\s*<!-- (?:if (?<name>[a-z-]+)|(?<mark>else|end)) -->\s*$') {
			if ($stack.Peek()) { $kept.Add($line) }
			continue
		}
		if ($Matches.ContainsKey('name')) {
			$name = $Matches.name
			if (-not $conditions.ContainsKey($name)) { throw "$Path 里有不认识的条件：$name" }
			$outer.Push($stack.Peek())
			$stack.Push($stack.Peek() -and $conditions[$name])
			continue
		}
		if (-not $outer.Count) { throw "$Path 里的 $($Matches.mark) 没有对应的 if" }
		$shown = $stack.Pop()
		if ($Matches.mark -eq 'else') { $stack.Push($outer.Peek() -and -not $shown) }
		else { $outer.Pop() | Out-Null }
	}
	if ($outer.Count) { throw "$Path 里的 if 没有写 end" }
	return $kept -join "`n"
}

Get-ChildItem $PSScriptRoot -Recurse -File | Where-Object { $_.Extension -ne '.ps1' } | ForEach-Object {
	$relative = $_.FullName.Substring($PSScriptRoot.Length + 1)
	$target = Join-Path $Out $relative
	New-Item -ItemType Directory -Force (Split-Path $target -Parent) | Out-Null
	if ($_.Extension -eq '.html') { [IO.File]::WriteAllText($target, (Expand-Page $_.FullName), [Text.UTF8Encoding]::new($false)) }
	else { Copy-Item $_.FullName $target }
}

$summary = "经典版 $($release.tag_name)"
if ($rust) { $summary += "，Rust 版 $($rust.version)" + $(if ($rust.paused) { '，暂停提供' }) }
Write-Host "官网已组装到 $Out（$summary）"

if (-not $Serve) {
	return
}

# 本机预览：最简单的静态文件服务器，支持视频需要的 Range 请求
$types = @{
	'.html' = 'text/html; charset=utf-8'
	'.css' = 'text/css; charset=utf-8'
	'.js' = 'text/javascript; charset=utf-8'
	'.json' = 'application/json; charset=utf-8'
	'.md' = 'text/markdown; charset=utf-8'
	'.png' = 'image/png'
	'.jpg' = 'image/jpeg'
	'.ico' = 'image/x-icon'
	'.svg' = 'image/svg+xml'
	'.mp4' = 'video/mp4'
}
$rootFull = [IO.Path]::GetFullPath($Out).TrimEnd('\', '/')
$siteFull = [IO.Path]::GetFullPath($PSScriptRoot).TrimEnd('\', '/')
$listener = [Net.HttpListener]::new()
$listener.Prefixes.Add("http://localhost:$Port/")
$listener.Start()
Write-Host "预览地址：http://localhost:$Port/ （按 Ctrl+C 停止）"
try {
	while ($listener.IsListening) {
		$pending = $listener.GetContextAsync()
		# 分段等待，好让 Ctrl+C 能及时停下
		while (-not $pending.Wait(500)) { }
		$context = $pending.Result
		$request = $context.Request
		$response = $context.Response
		try {
			$urlPath = [Uri]::UnescapeDataString($request.Url.AbsolutePath)
			# 先找 site/ 里的文件，改了页面刷新就能看到；data/、图标这些组装时才生成的文件再到输出目录里找
			$path = $null
			foreach ($root in @($siteFull, $rootFull)) {
				$candidate = [IO.Path]::GetFullPath((Join-Path $root $urlPath.TrimStart('/')))
				if ($candidate.StartsWith($root, [StringComparison]::OrdinalIgnoreCase) -and $candidate -notlike '*.ps1' -and (Test-Path $candidate)) {
					$path = $candidate
					break
				}
			}
			if (-not $path) {
				$response.StatusCode = 404
				continue
			}
			if (Test-Path $path -PathType Container) {
				if (-not $urlPath.EndsWith('/')) {
					# 目录不带斜杠时跳转，页面里的相对路径才对
					$response.Redirect($urlPath + '/')
					continue
				}
				$path = Join-Path $path 'index.html'
			}
			if (-not (Test-Path $path -PathType Leaf)) {
				$response.StatusCode = 404
				continue
			}
			$ext = [IO.Path]::GetExtension($path).ToLowerInvariant()
			$response.ContentType = if ($types.ContainsKey($ext)) { $types[$ext] } else { 'application/octet-stream' }
			$response.Headers['Cache-Control'] = 'no-cache'
			$response.Headers['Accept-Ranges'] = 'bytes'
			# 页面里的条件也要展开，改完刷新才能看到真正的样子
			$stream = if ($ext -eq '.html') { [IO.MemoryStream]::new([Text.Encoding]::UTF8.GetBytes((Expand-Page $path))) } else { [IO.File]::OpenRead($path) }
			try {
				$length = $stream.Length
				$start = 0
				$end = $length - 1
				$range = $request.Headers['Range']
				if ($range -match '^bytes=(\d*)-(\d*)$') {
					if ($Matches[1] -ne '') {
						$start = [long]$Matches[1]
						if ($Matches[2] -ne '') {
							$end = [Math]::Min([long]$Matches[2], $length - 1)
						}
					}
					else {
						$start = [Math]::Max($length - [long]$Matches[2], 0)
					}
					$response.StatusCode = 206
					$response.Headers['Content-Range'] = "bytes $start-$end/$length"
				}
				$count = $end - $start + 1
				$response.ContentLength64 = $count
				if ($request.HttpMethod -ne 'HEAD') {
					$stream.Seek($start, 'Begin') | Out-Null
					$buffer = New-Object byte[] 65536
					$remaining = $count
					while ($remaining -gt 0) {
						$read = $stream.Read($buffer, 0, [int][Math]::Min($buffer.Length, $remaining))
						if ($read -le 0) {
							break
						}
						$response.OutputStream.Write($buffer, 0, $read)
						$remaining -= $read
					}
				}
			}
			finally {
				$stream.Dispose()
			}
		}
		catch [Net.HttpListenerException] {
			# 浏览器中途取消请求（比如视频跳转），连接已断开，不用处理
		}
		finally {
			$response.Close()
		}
	}
}
finally {
	$listener.Stop()
}
