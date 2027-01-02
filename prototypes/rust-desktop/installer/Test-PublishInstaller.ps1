#requires -Version 7.4
<#
.SYNOPSIS
	在 Build-Installer.ps1 之后离线演练格律 Rust 版的发布。GitHub、OSS 和下载都换成本进程里的替身，不连网，不读 OSS 凭据，不碰 Git 和正式的安装包目录。
.DESCRIPTION
	pwsh -NoProfile -File prototypes\rust-desktop\installer\Test-PublishInstaller.ps1
	-Keep 把演练出来的清单另存一份，可以交给单元测试 reads_what_the_publish_script_signs 核对。
#>
param([string]$Keep)
$ErrorActionPreference = 'Stop'
. (Join-Path $PSScriptRoot 'Publish-Installer.ps1') -Publish
$directory = Join-Path $root "artifacts/rust-rehearsal-$([guid]::NewGuid())"
$receipt = Join-Path $directory 'build.json'
New-Item -ItemType Directory $directory | Out-Null
$tested = Join-Path $root "artifacts/rust-installer/$($rule.Online)-$version-测试.exe"
if (-not (Test-Path -LiteralPath $tested)) { throw '离线演练要用签名的测试包，请先运行 Build-Installer.ps1' }
$package = Join-Path $directory $installer
Copy-Item -LiteralPath $tested -Destination $package
$hash = (Get-FileHash -LiteralPath $package).Hash.ToLowerInvariant()
$sha = '1' * 40
$base = 'https://downloads.example.org/partita'
@{ commit = $sha; hash = $hash; downloadBase = $base } | ConvertTo-Json | Set-Content -LiteralPath $receipt
$page = "## 本版更新`r`n- 新增：甲`n- 修复：乙`r`n`r`n## 主要功能`r`n- 丙"
$classic = [pscustomobject]@{ tag_name = 'v1.29.0'; name = 'v1.29.0'; id = 1; draft = $false; prerelease = $false; target_commitish = $sha; published_at = '2027-01-01T00:00:00Z'; body = $page
	assets = @([pscustomobject]@{ id = 11; name = 'Partita-Setup-1.29.0.exe'; size = 5; state = 'uploaded'; digest = "sha256:$('0' * 64)" }) }
# events 依次记下每次对外的写入。steal 是哪一次写入以后 latest 被抢走，抢走的是 thief。
$mock = @{ release = $null; channel = $null; package = $null; pointer = $null; latest = $classic; public = $null; events = [Collections.Generic.List[string]]::new()
	fail = ''; steal = ''; thief = $null; next = 100; wait = $false }

function Assert-Condition($Value, $Message) {
	if (-not $Value) { throw $Message }
}

function Assert-Failure([string]$Expected, [scriptblock]$Action = { Invoke-RustRelease }) {
	try { & $Action | Out-Null }
	catch {
		if ($_.Exception.Message -notlike "*$Expected*") { throw }
		Write-Host "已拦截：$Expected"
		return
	}
	throw "没有拦截：$Expected"
}

function Add-Event([string]$What) {
	$mock.events.Add($What)
	if ($mock.steal -ceq $What) { $mock.latest = $mock.thief }
}

# 意外调用外部工具也要报错。
function pwsh { throw '禁止实际构建正式包' }
function gh { throw '禁止实际调用 gh' }
function curl.exe { throw '禁止实际下载' }
function Invoke-RestMethod { throw '禁止真实请求' }
function Start-Sleep { if (-not $mock.wait) { throw '演练不应进入线上轮询' } }
function ossutil {
	if ("$args" -ne 'version') { throw '禁止真实上传' }
	$global:LASTEXITCODE = 0
	return '2.4.1'
}

function Get-MirrorConfig { return @{ Base = $base } }
function Get-MainCommit { return $sha }
function Get-ExistingRelease { return $mock.release }
function Get-RustChannel { return $mock.channel }

function Invoke-ReleaseApi($Route, $Method = 'GET', $Payload) {
	switch -Wildcard ($Route) {
		'' { return @{ permissions = @{ push = $true } } }
		'actions/workflows/build.yml/*' { return @{ workflow_runs = @(@{ conclusion = 'success'; head_sha = $sha }) } }
		'git/matching-refs/*' {
			if ($mock.release -and -not $mock.release.draft) { return @{ ref = "refs/tags/$tag"; object = @{ sha = $sha } } }
			return
		}
		'releases/latest' { return $mock.latest }
		'releases' {
			Assert-Condition ($Method -eq 'POST' -and $Payload.make_latest -ceq 'false') '创建时没有写明不当 latest'
			$made = [pscustomobject]@{ id = $mock.next++; tag_name = $Payload.tag_name; draft = $Payload.draft; prerelease = $Payload.prerelease; assets = @(); target_commitish = $Payload.target_commitish; body = $Payload.body }
			if ($Payload.tag_name -ceq 'rust') {
				Assert-Condition ($Payload.prerelease -and -not $mock.channel) '固定标签必须是预发布，只建一次'
				$mock.channel = $made
				Add-Event '建预发布'
			}
			else {
				Assert-Condition ($Payload.draft -and -not $Payload.prerelease -and -not $mock.release -and $Payload.tag_name -ceq "rust-v$version") '没有先建唯一的草稿'
				$mock.release = $made
				Add-Event '建草稿'
			}
			return $made
		}
		'releases/assets/*' {
			$id = [int]($Route -split '/')[-1]
			foreach ($owner in $mock.release, $mock.channel) {
				$asset = $owner.assets | Where-Object id -EQ $id
				if (-not $asset) { continue }
				if ($Method -eq 'DELETE') {
					$owner.assets = @($owner.assets | Where-Object id -NE $id)
					Add-Event "删 $($asset.name)"
				}
				elseif ($Method -eq 'PATCH') {
					Assert-Condition ($owner.tag_name -ceq 'rust' -and $Payload.name -ceq 'latest.json' -and -not @($owner.assets | Where-Object name -CEQ 'latest.json').Count) '改名时旧清单还在'
					$asset.name = $Payload.name
					Add-Event '换 GitHub 清单'
				}
				return $asset
			}
			throw "没有这个附件：$id"
		}
		'releases/1' {
			if ($Method -eq 'PATCH') {
				Assert-Condition ($Payload.Count -eq 1 -and $Payload.body) '改经典版的发行页只能带正文'
				Assert-Condition ($mock.pointer -and -not $mock.release.draft) '两处的清单还没有换好就改了经典版的发行页'
				$classic.body = $Payload.body
				if ($mock.fail -eq 'page') { $classic.assets[0].size++ }
				Add-Event '改经典版发行页'
			}
			# 每次给一份新的，和真的接口一样。
			return $classic | ConvertTo-Json -Depth 4 | ConvertFrom-Json
		}
		'releases/*' {
			$owner = @($mock.release, $mock.channel) | Where-Object { $_ -and $_.id -eq [int]($Route -split '/')[-1] }
			if ($Method -eq 'PATCH') {
				Assert-Condition ($owner.tag_name -ceq "rust-v$version" -and $Payload.make_latest -ceq 'false' -and -not $Payload.draft) '公开时没有写明不当 latest'
				Assert-Condition (@($owner.assets).Count -eq 1 -and $mock.package) '半成品公开了'
				$owner.draft = $false
				Add-Event '公开'
			}
			return $owner
		}
		default { throw "未知模拟 API：$Route" }
	}
}

function New-Asset([string]$Path) {
	return [pscustomobject]@{ name = Split-Path $Path -Leaf; id = $mock.next++; size = (Get-Item -LiteralPath $Path).Length; state = 'uploaded'; digest = "sha256:$((Get-FileHash -LiteralPath $Path).Hash.ToLowerInvariant())"; text = $(if ($Path -like '*.json') { Get-Content -LiteralPath $Path -Raw }) }
}

function Send-ReleaseAsset($File) {
	if ($mock.fail -eq 'github') { throw '模拟 GitHub 中断' }
	Assert-Condition (-not @($mock.release.assets).Count) '重复上传 GitHub'
	$mock.release.assets += New-Asset $File.Path
	Add-Event '传安装包到 GitHub'
}

function Send-ChannelAsset($Path) {
	Assert-Condition (-not $mock.release.draft -and $mock.package) '清单换得太早'
	if ($mock.fail -eq 'channel') { throw '模拟更新清单上传中断' }
	$mock.channel.assets += New-Asset $Path
	Add-Event '传清单到 GitHub'
}

function Invoke-RustObject($Name, $Upload, [switch]$Replace) {
	if ($Name -ceq 'latest.json') {
		if ($Upload) {
			Assert-Condition (@($mock.channel.assets | Where-Object name -CEQ 'latest.json').Count -eq 1) '镜像的清单换在了 GitHub 前面'
			Assert-Condition ($Replace.IsPresent -eq [bool]$mock.pointer) '覆盖标志错误'
			if ($mock.fail -eq 'pointer') { throw '模拟镜像清单中断' }
			$mock.pointer = Get-Content -LiteralPath $Upload -Raw
			Add-Event '换镜像清单'
		}
		return [bool]$mock.pointer
	}
	Assert-Condition ($Name -ceq $installer) '误传别的文件'
	if ($Upload) {
		if ($mock.fail -eq 'oss') { throw '模拟 OSS 中断' }
		Assert-Condition (-not $mock.package) '重复 PUT'
		$mock.package = $Upload
		Add-Event '传安装包到镜像'
	}
	return [bool]$mock.package
}

function Save-ReleaseDownload($Url, $Destination, $AssetId) {
	$source = $package
	if ($Url.StartsWith($base)) {
		Assert-Condition ($Url -ceq "$base/releases/rust/$version/$installer" -and $mock.package) '镜像路径错误'
		$source = $mock.package
	}
	elseif (-not $AssetId) { Assert-Condition ($Url -ceq "https://github.com/$repo/releases/download/rust-v$version/$installer" -and -not $mock.release.draft) 'GitHub 路径错误' }
	Copy-Item -LiteralPath $source -Destination $Destination
	if ($mock.fail -eq 'digest') { Add-Content -LiteralPath $Destination 'bad' }
}

function Get-PublicJson($Url) {
	if ($Url -ceq "$base/releases/rust/latest.json") { return $mock.pointer | ConvertFrom-Json }
	if ($Url -ceq "https://github.com/$repo/releases/download/rust/latest.json") { return ($mock.channel.assets | Where-Object name -CEQ 'latest.json').text | ConvertFrom-Json }
	if ($Url -ceq "https://api.github.com/repos/$repo/releases/latest") { return $mock.public ?? $mock.latest }
	throw "未知的公开地址：$Url"
}

function Invoke-WebRequest($Uri) {
	Assert-Condition ($Uri -ceq "$base/releases/rust/latest.json") '未知的公开地址'
	return @{ StatusCode = $(if ($mock.fail -eq 'denied') { 403 } else { 404 }) }
}

function New-FakeInstaller([string]$Name, [string]$Product, [string]$FileVersion, [switch]$Unsigned) {
	$path = Join-Path $fakes $Name
	$code = "[assembly: System.Reflection.AssemblyProduct(`"$Product`")] " +
			"[assembly: System.Reflection.AssemblyInformationalVersion(`"$FileVersion`")] class P { static void Main() { } }"
	# 命令写进脚本文件再运行：直接编码在命令行里，安全软件会当成可疑程序弹窗。Windows PowerShell 要有 BOM 才读得对中文。
	$script = Join-Path $fakes 'make.ps1'
	[IO.File]::WriteAllText($script, "Add-Type -TypeDefinition '$code' -OutputAssembly '$path' -OutputType ConsoleApplication`n", [Text.UTF8Encoding]::new($true))
	# 只有 Windows PowerShell 的编译器会写进产品名称和版本。
	& (Join-Path $env:SystemRoot 'System32/WindowsPowerShell/v1.0/powershell.exe') -NoProfile -NonInteractive -ExecutionPolicy Bypass -File $script | Out-Null
	Assert-Condition (Test-Path -LiteralPath $path) "没有生成冒充的安装包：$Name"
	if (-not $Unsigned) { Set-AuthenticodeSignature -LiteralPath $path -Certificate (Get-Item -LiteralPath "Cert:\CurrentUser\My\$publisherThumbprint") -HashAlgorithm SHA256 | Out-Null }
	return $path
}

# 用别的安装包顶替准备发布的那一份，记录也改成它的摘要，只剩规则来拦。
function Assert-Swapped([string]$Fake, [string]$Expected) {
	Copy-Item -LiteralPath $Fake -Destination $package -Force
	@{ commit = $sha; hash = (Get-FileHash -LiteralPath $package).Hash.ToLowerInvariant(); downloadBase = $base } | ConvertTo-Json | Set-Content -LiteralPath $receipt
	Assert-Failure $Expected
}

# 经典版的发行页最上面应该有的那一行。
function Get-Link([string]$Number) {
	return "> 这是**经典版**。另有占用内存更少、不用另外装 .NET 的 **Rust 版**：[查看 Rust 版 $Number](https://github.com/mizepeng/partita/releases/tag/rust-v$Number)"
}

# 一份签过名的清单，字段可以改。
function New-OnlineManifest([string]$Number, [string[]]$Recalled) {
	$changelog = '# 更新日志'
	$before = $version, $settings.Recalled
	($script:version, $settings.Recalled) = ($Number, $Recalled)
	try { return New-RustManifest 5 ('0' * 64) | ConvertTo-Json -Compress }
	finally { ($script:version, $settings.Recalled) = $before }
}

try {
	Write-Host '以下均为本地模拟，未连接真实 GitHub、OSS 或官网。'
	$writes = { $mock.events.Count }

	# 版本号。
	foreach ($bad in '1.99.0', '0.1.1', '2.0', '2.00.1') { Assert-Failure '版本号不对' { Assert-EditionVersion rust $bad } }
	foreach ($bad in '1.28.0', '0.1.1') {
		Assert-Failure '版本号不对' { Assert-RustManifest ([pscustomobject]@{ version = $bad; size = 1; sha256 = '0' * 64; recalled = @(); changelog = 'x'; signature = 'x' }) }
	}

	# 安装包：产品名称、版本、签名、摘要。冒充的用原证书签名，只在这里用，用完就删。
	$fakes = Join-Path $directory 'fakes'
	New-Item -ItemType Directory $fakes | Out-Null
	try {
		Assert-Swapped (New-FakeInstaller 'classic.exe' 'Partita' $version) '不是Rust 版的安装包'
		Assert-Swapped (New-FakeInstaller 'preview.exe' 'Rust 预览版' $version) '不是Rust 版的安装包'
		Assert-Swapped (New-FakeInstaller 'old.exe' 'Partita Rust' '2.9.9') '安装包版本不符'
		Assert-Swapped (New-FakeInstaller 'unsigned.exe' 'Partita Rust' $version -Unsigned) '签名无效'
		Assert-Failure '只接受 Partita-Rust-Setup' { Assert-EditionInstaller rust $tested $version }
	}
	finally { Remove-Item -LiteralPath $fakes -Recurse -Force }
	Copy-Item -LiteralPath $tested -Destination $package -Force
	Assert-Failure '摘要不符'
	@{ commit = $sha; hash = $hash; downloadBase = $base } | ConvertTo-Json | Set-Content -LiteralPath $receipt
	Assert-Condition ((& $writes) -eq 0) '安装包不对时不应有任何写入'

	# 开始以前 latest 就不是经典版。
	foreach ($taken in 'rust-v2.0.0', 'v2.0.0', 'rust-preview-0.1.1') {
		$mock.latest = @{ tag_name = $taken; id = 9; draft = $false; prerelease = $false }
		Assert-Failure 'latest 必须是经典版'
	}
	$mock.latest = $classic
	$mock.fail = 'denied'
	Assert-Failure '匿名读取权限'
	$mock.fail = ''

	# 线上的清单更新，或者召回过的版本少了。
	$mock.pointer = New-OnlineManifest '2.9.9' @()
	Assert-Failure '不能退回'
	$mock.pointer = New-OnlineManifest $version @($version)
	Assert-Failure '召回过的版本不能去掉'
	$mock.pointer = New-OnlineManifest $version @()
	Assert-Failure '尚未公开的版本'
	$broken = New-OnlineManifest '2.0.0' @() | ConvertFrom-Json
	$broken.size = 6
	$mock.pointer = $broken | ConvertTo-Json -Compress
	Assert-Failure '签名错误'
	$mock.pointer = $null
	foreach ($bad in @('2.0.1', '2.0.0'), @('2.0.0', '2.0.0'), @('3.0.0', '3.0.0')) { Assert-Failure '从小到大' { New-OnlineManifest '2.5.0' $bad } }
	Assert-Failure '版本号不对' { New-OnlineManifest '2.5.0' @('1.28.0') }

	# 不带 -Publish 什么都不写。
	$Publish = $false
	Invoke-RustRelease
	$Publish = $true
	Assert-Condition ((& $writes) -eq 0) '只读预检有写入'

	# 中途 latest 被抢走：被这一版、被别的程序、被同时发布的经典版。每次都要停在那一步。
	$rust = @{ tag_name = "rust-v$version"; id = 100; draft = $false; prerelease = $false }
	$mock.steal = '建草稿'; $mock.thief = $rust
	Assert-Failure '创建草稿 以后 GitHub 的 latest 被换掉了'
	Assert-Condition (-not $mock.package -and -not @($mock.release.assets).Count) 'latest 被抢走以后还在上传'
	$mock.latest = $classic
	$mock.steal = '传安装包到 GitHub'; $mock.thief = @{ tag_name = 'v1.30.0'; id = 7; draft = $false; prerelease = $false }
	Assert-Failure '从 v1.29.0 变成了 v1.30.0'
	$mock.latest = $classic
	$mock.steal = ''

	# 各处中断以后接着做。
	$mock.release.assets = @()
	$mock.fail = 'github'
	Assert-Failure '模拟 GitHub 中断'
	$mock.release.target_commitish = '2' * 40
	Assert-Failure '目标或类型不符'
	$mock.release.target_commitish = $sha
	$mock.release.assets = @([pscustomobject]@{ name = $installer; id = 99; size = 0; state = 'starter'; digest = $null })
	$mock.fail = 'digest'
	Assert-Failure 'SHA-256 不符'
	$mock.release.assets[0].digest = 'sha256:bad'
	Assert-Failure '同名异包'
	$mock.release.assets[0].digest = "sha256:$hash"
	$mock.fail = 'oss'
	Assert-Failure '模拟 OSS 中断'
	Assert-Condition ($mock.release.draft -and -not $mock.package -and -not $mock.channel) '中断以后的状态不对'
	$mock.fail = ''

	# 公开的那一下 latest 被抢走：清单不能换，已经装了的收不到这一版。
	$mock.steal = '公开'; $mock.thief = $rust
	Assert-Failure '公开发行版 以后 GitHub 的 latest 被换掉了'
	Assert-Condition (-not $mock.release.draft -and -not $mock.channel -and -not $mock.pointer) 'latest 被抢走以后还在换清单'
	$mock.latest = $classic
	$mock.steal = ''
	$mock.fail = 'channel'
	Assert-Failure '模拟更新清单上传中断'
	$mock.fail = 'pointer'
	Assert-Failure '模拟镜像清单中断'
	Assert-Condition (@($mock.channel.assets).Count -eq 1 -and -not $mock.pointer) 'GitHub 的清单应该先换好'
	Assert-Condition ($classic.body -ceq $page) '清单没有换好时不应改经典版的发行页'
	# 读到的是乱码，写回去就把线上的页面弄坏了。
	$mock.fail = ''
	$classic.body = [Text.Encoding]::GetEncoding(936).GetString([Text.Encoding]::UTF8.GetBytes($page))
	Assert-Failure '发行说明不完整，没有改'
	$classic.body = $page
	Invoke-RustRelease
	Assert-Condition ($mock.release.body.StartsWith("> 这是 **Rust 版**。大家一直在用的**经典版**在这里：[查看经典版最新版本](https://github.com/mizepeng/partita/releases/latest)`n`n## 本版更新`n- ")) 'Rust 版的正文没有指向经典版'
	Assert-Condition ($classic.body -ceq "$(Get-Link $version)`r`n`r`n$page") '经典版的发行页没有补上指向这一版的那一行，或者动了别的'
	$done = & $writes
	Invoke-RustRelease
	Assert-Condition ((& $writes) -eq $done) '重跑时有重复的写入'
	$all = $mock.events -join '、'
	foreach ($once in '建草稿', '公开', '建预发布', '换 GitHub 清单', '换镜像清单', '传安装包到镜像', '改经典版发行页') { Assert-Condition (@($mock.events | Where-Object { $_ -ceq $once }).Count -eq 1) "应该只做一次：$once（$all）" }
	$online = $mock.pointer | ConvertFrom-Json
	Assert-Condition ($online.version -ceq $version -and $online.sha256 -ceq $hash -and @($online.recalled).Count -eq 0) '清单内容不对'
	if ($Keep) { [IO.File]::WriteAllText($Keep, $mock.pointer) }

	# 经典版的发行页指着旧版本时只换那一行。改完发现附件也变了、latest 被抢走，都要报出来。
	$classic.body = "$(Get-Link '1.9.9')`r`n`r`n$page"
	Invoke-RustRelease
	Assert-Condition ($classic.body -ceq "$(Get-Link $version)`r`n`r`n$page") '经典版的发行页没有换成这一版，或者动了别的'
	$classic.body = $page
	$mock.fail = 'page'
	Assert-Failure '改完和预期的不一样'
	$mock.fail = ''
	$classic.body = $page
	$mock.steal = '改经典版发行页'; $mock.thief = $rust
	Assert-Failure '更新经典版发行页 以后 GitHub 的 latest 被换掉了'
	$mock.latest = $classic
	$mock.steal = ''

	# 做完以后匿名再看一次，latest 已经变了要报出来。
	$mock.wait = $true
	$mock.public = $rust
	Assert-Failure 'latest 必须是经典版'
	$mock.public = $null
	$mock.wait = $false

	# 召回：同一版换一份清单，安装包不动。不加 -ManifestOnly 时不许换。
	$settings.Recalled = @($version)
	Assert-Failure '请用 -ManifestOnly'
	$ManifestOnly = $true
	$classic.body = $page
	Invoke-RustRelease
	Assert-Condition ($classic.body -ceq $page) '只换清单时不应改经典版的发行页'
	$online = $mock.pointer | ConvertFrom-Json
	Assert-Condition ($online.version -ceq $version -and $online.sha256 -ceq $hash -and @($online.recalled) -contains $version) '召回没有写进清单'
	Assert-Condition (@($mock.channel.assets).Count -eq 1 -and $mock.channel.assets[0].text -ceq $mock.pointer) '两处的清单不一样'
	$settings.Recalled = @()
	Assert-Failure '召回过的版本不能去掉'
	$mock.release.draft = $true
	Assert-Failure '还没有发布，不能只换清单'
	$ManifestOnly = $false
	Write-Host "离线演练通过，依次写入：$all"
}
finally {
	Remove-Item -LiteralPath $directory -Recurse -Force
}
