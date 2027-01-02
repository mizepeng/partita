#requires -Version 7.4
<#
.SYNOPSIS
	在 Build-Installer.ps1 -Test -IncludeOffline 之后离线演练免费版发布（发布要两个包，-Test 默认只打在线包）。用原证书签名本地演练清单，不访问 OSS 凭据、网络、Git 或正式包目录。
#>
$ErrorActionPreference = 'Stop'
. (Join-Path $PSScriptRoot '../installer/Publish-FreeEdition.ps1') -Publish
$directory = Join-Path $root "artifacts/rehearsal-$([guid]::NewGuid())"
$receipt = Join-Path $directory 'build.json'
New-Item -ItemType Directory $directory | Out-Null
if (-not (Test-Path -LiteralPath (Join-Path $root "dist/测试/Partita-Offline-$version-测试.exe"))) {
	throw '离线演练需要在线包和离线包，请先运行 Build-Installer.ps1 -Test -IncludeOffline'
}
$testFiles = Get-InstallerFiles (Join-Path $root 'dist/测试') $version '-测试'
foreach ($file in $testFiles) {
	Copy-Item -LiteralPath $file.Path -Destination (Join-Path $directory $file.Name.Replace('-测试', ''))
}
$sha = '1' * 40
$base = 'https://downloads.example.org/partita'
@{ commit = $sha; hashes = $testFiles.Hash; downloadBase = $base } | ConvertTo-Json | Set-Content -LiteralPath $receipt
$mock = @{ release = $null; objects = @{}; patch = 0; create = 0; uploads = 0; puts = 0; site = $null; fail = ''; pointer = $null; switches = 0
	latest = 'v1.0.0'; public = $null; wait = $false; rust = @(); relinks = 0
}

function Assert-Condition($Value, $Message) {
	if (-not $Value) { throw $Message }
}

function Assert-Failure([string]$Expected, [scriptblock]$Action = { Invoke-FreeEditionRelease }) {
	try { & $Action | Out-Null }
	catch {
		if ($_.Exception.Message -notlike "*$Expected*") { throw }
		Write-Host "已拦截：$Expected"
		return
	}
	throw "没有拦截：$Expected"
}

# 所有外部读写均改成本进程的模拟服务。意外调用外部工具也要报错。
function powershell.exe { throw '禁止实际构建正式包' }
function gh { throw '禁止实际调用 gh' }
function curl.exe { throw '禁止实际下载' }
function Invoke-RestMethod { throw '禁止真实请求' }
function Start-Sleep { if (-not $mock.wait) { throw '测试不应进入线上轮询' } }
function ossutil {
	if ("$args" -ne 'version') { throw '禁止真实上传' }
	$global:LASTEXITCODE = 0
	return '2.4.1'
}

function Get-MirrorConfig { return @{ Base = $base } }
function Get-MainCommit { return $sha }
# 只有列出全部发行版会走到这里。和真的接口一样分成几页。
function Invoke-GitHub($Options) {
	Assert-Condition ("$Options" -ceq "api --hostname github.com repos/$repo/releases?per_page=100 --paginate --slurp") '演练不应走到别的 GitHub 请求'
	$global:LASTEXITCODE = 0
	return ConvertTo-Json -Depth 6 -Compress @(@($mock.rust), @($mock.release | Where-Object { $_ }))
}
function Invoke-ReleaseApi($Route, $Method, $Payload) {
	switch -Wildcard ($Route) {
		'' { return @{ permissions = @{ push = $true } } }
		'actions/workflows/build.yml/*' { return @{ workflow_runs = @(@{ conclusion = 'success'; head_sha = $sha }) } }
		'git/matching-refs/*' {
			if ($mock.patch) { return @{ ref = "refs/tags/$tag"; object = @{ sha = $sha } } }
			return
		}
		'git/ref/*' { return @{ object = @{ sha = $sha } } }
		'releases/latest' {
			if ($mock.patch) { return $mock.release }
			return @{ tag_name = $mock.latest; id = 1; body = '## 主要功能' + [Environment]::NewLine + '- 自动更新' }
		}
		'releases' {
			Assert-Condition ($Payload.draft -and -not $mock.release -and $Method -eq 'POST') '未先创建唯一草稿'
			$mock.create++
			$mock.release = [pscustomobject]@{
				id = 2; tag_name = $Payload.tag_name; draft = $true; prerelease = $false; assets = @()
				target_commitish = $Payload.target_commitish; body = $Payload.body
				published_at = '2026-12-13T00:00:00Z'; html_url = "https://github.com/$repo/releases/tag/$tag"
			}
			return $mock.release
		}
		'releases/assets/99' {
			if ($Method -eq 'DELETE') {
				$mock.release.assets = @($mock.release.assets | Where-Object id -ne 99)
				return
			}
			return $mock.release.assets | Where-Object id -eq 99
		}
		'releases/2' {
			if ($Method -eq 'PATCH' -and $Payload.body) {
				Assert-Condition ($mock.release.draft -and $Payload.Count -eq 1) '只能改草稿的正文，别的不能带'
				$mock.release.body = $Payload.body
				$mock.relinks++
			}
			elseif ($Method -eq 'PATCH') {
				Assert-Condition ($mock.objects.Count -eq 2 -and $mock.release.assets.Count -eq $testFiles.Count -and $Payload.make_latest -eq 'true') '半成品进入 latest'
				$mock.patch++
				$mock.release.draft = $false
				$mock.release | ConvertTo-Json -Depth 5 | Set-Content -LiteralPath "$directory/release.json"
				& (Join-Path $root 'site/Build-Site.ps1') -ReleaseFile "$directory/release.json" -Out "$directory/site"
				$mock.site = Get-Content -LiteralPath "$directory/site/data/release.json" -Raw | ConvertFrom-Json
			}
			return $mock.release
		}
		default { throw "未知模拟 API：$Route" }
	}
}

function Send-ReleaseAsset($File) {
	if ($mock.fail -eq 'github' -and $File.Name -like '*Offline*') { throw '模拟 GitHub 中断' }
	Assert-Condition ($File.Name -notin $mock.release.assets.name) '重复上传 GitHub'
	$mock.uploads++
	$mock.release.assets += [pscustomobject]@{
		name = $File.Name; id = $mock.uploads; size = $File.Size; state = 'uploaded'; digest = "sha256:$($File.Hash)"
		browser_download_url = "https://github.com/$repo/releases/download/$tag/$($File.Name)"
	}
}

function Invoke-OssObject($Name, $Upload, [switch]$ReplaceManifest) {
	if ($Name -ceq 'latest.json') {
		if ($Upload) {
			Assert-Condition ($mock.patch -eq 1 -and -not $mock.release.draft -and $mock.objects.Count -eq 2) '清单切换太早'
			Assert-Condition ($ReplaceManifest.IsPresent -eq [bool]$mock.pointer) '覆盖标志错误'
			if ($mock.fail -eq 'manifest') { throw '模拟清单上传中断' }
			$mock.pointer = Get-Content -LiteralPath $Upload -Raw | ConvertFrom-Json
			$mock.switches++
		}
		return [bool]$mock.pointer
	}
	Assert-Condition ($Name.StartsWith('Partita-')) '误传旧名包'
	if ($Upload) {
		if ($mock.fail -eq 'oss' -and $Name -like '*Offline*') { throw '模拟 OSS 中断' }
		Assert-Condition (-not $mock.objects.ContainsKey($Name)) '重复 PUT'
		$mock.objects[$Name] = $Upload
		$mock.puts++
	}
	return $mock.objects.ContainsKey($Name)
}

function Save-ReleaseDownload($Url, $Destination, $AssetId) {
	$name = Split-Path $Url -Leaf
	if ($Url.StartsWith($base)) {
		Assert-Condition ($Url -ceq "$base/releases/$version/$name") '镜像路径错误'
		$source = $mock.objects[$name]
	}
	else {
		Assert-Condition ($name -in $mock.release.assets.name) '附件尚未上传'
		$source = Join-Path $directory $name
	}
	Copy-Item -LiteralPath $source -Destination $Destination
	if ($mock.fail -eq 'digest' -and $AssetId) { Add-Content -LiteralPath $Destination 'bad' }
}

function Get-PublicJson($Url) {
	if ($Url -eq "$base/releases/latest.json") { return $mock.pointer }
	if ($Url -eq "$site/data/release.json") {
		# 等官网的时候，别的发布把 latest 抢走了。
		if ($mock.fail -eq 'taken') { $mock.public = @{ id = 3; tag_name = 'rust-v2.0.0'; draft = $false; prerelease = $false } }
		return $mock.site
	}
	if ($mock.public) { return $mock.public }
	return $mock.release
}

function Invoke-WebRequest($Uri) {
	if ($Uri -eq "$base/releases/latest.json") {
		return @{ StatusCode = $(if ($mock.fail -eq 'denied') { 403 } else { 404 }) }
	}
	$path = if ($Uri -eq "$site/en/") { 'en/index.html' } else { 'index.html' }
	return @{ Content = Get-Content -Raw -LiteralPath "$directory/site/$path" }
}

# 正文第一行指向哪一个 Rust 版，没有这一行时是空的。下面空一行才是「本版更新」。
function Get-Linked([string]$Body) {
	$pattern = '\A> 这是\*\*经典版\*\*。另有占用内存更少、不用另外装 \.NET 的 \*\*Rust 版\*\*：\[查看 Rust 版 (?<shown>[\d.]+)\]\(https://github\.com/mizepeng/partita/releases/tag/rust-v\k<shown>\)\r?\n\r?\n## 本版更新\r?\n'
	return [regex]::Match($Body, $pattern).Groups['shown'].Value
}

function New-RustRelease([string]$Name, [switch]$Draft, [switch]$Prerelease) {
	return [pscustomobject]@{ tag_name = $Name; draft = [bool]$Draft; prerelease = [bool]$Prerelease }
}

Write-Host '以下均为本地模拟，未连接真实 GitHub、OSS 或官网。'
# 版本号决定是哪一版：经典版 1.x，Rust 版 2.0.0 以上。
foreach ($good in @('classic', '1.28.0'), @('classic', '1.0.0'), @('rust', '2.0.0'), @('rust', '10.3.1')) { Assert-EditionVersion @good }
foreach ($bad in @('classic', '2.0.0'), @('classic', '0.9.0'), @('classic', '10.0.0'), @('classic', '1.28'), @('classic', '1.028.0'), @('classic', "1.28.0`n"),
		@('rust', '1.99.0'), @('rust', '0.1.1'), @('rust', '2.0')) {
	Assert-Failure '版本号不对' { Assert-EditionVersion @bad }
}
# 经典版的更新清单只收经典版的在线包。冒充的文件用原证书签名，只在这里用，用完就删。
$fakes = Join-Path $directory 'fakes'
New-Item -ItemType Directory $fakes | Out-Null
# 只有 Windows PowerShell 的编译器会写进产品名称和版本，所以写成脚本交给它运行。不要用 -EncodedCommand 传，会被安全软件拦下。
$compiler = Join-Path $fakes 'New-FakeInstaller.ps1'
Set-Content -LiteralPath $compiler -Encoding utf8BOM -Value @'
param([string]$Path, [string]$Product, [string]$FileVersion)
$ProgressPreference = 'SilentlyContinue'
$code = "[assembly: System.Reflection.AssemblyProduct(`"$Product`")] " +
		"[assembly: System.Reflection.AssemblyInformationalVersion(`"$FileVersion`")] class P { static void Main() { } }"
Add-Type -TypeDefinition $code -OutputAssembly $Path -OutputType ConsoleApplication
'@
function New-FakeInstaller([string]$Name, [string]$Product, [string]$FileVersion, [switch]$Unsigned) {
	$path = Join-Path $fakes $Name
	& (Join-Path $env:SystemRoot 'System32/WindowsPowerShell/v1.0/powershell.exe') -NoProfile -NonInteractive -ExecutionPolicy Bypass -File $compiler `
			-Path $path -Product $Product -FileVersion $FileVersion | Out-Null
	Assert-Condition (Test-Path -LiteralPath $path) "没有生成冒充的安装包：$Name"
	if (-not $Unsigned) {
		Set-AuthenticodeSignature -LiteralPath $path -Certificate (Get-Item -LiteralPath "Cert:\CurrentUser\My\$publisherThumbprint") -HashAlgorithm SHA256 | Out-Null
	}
	return [pscustomobject]@{
		Name = $Name; Path = $path; Size = (Get-Item -LiteralPath $path).Length
		Hash = (Get-FileHash -LiteralPath $path -Algorithm SHA256).Hash.ToLowerInvariant()
	}
}
try {
	$rust = New-FakeInstaller 'Partita-Rust-Setup-2.0.0.exe' 'Partita Rust' '2.0.0'
	Assert-Failure '只接受 Partita-Setup' { New-UpdateManifest $rust }
	Assert-EditionInstaller rust $rust.Path '2.0.0'
	Write-Host 'Rust 版的安装包按 Rust 版的规则通过'
	$fake = New-FakeInstaller "Partita-Setup-$version.exe" 'Partita Rust' $version
	Assert-Failure '不是经典版的安装包' { New-UpdateManifest $fake }
	$renamed = [pscustomobject]@{ Name = "Partita-Setup-$version.exe"; Path = $rust.Path; Size = $rust.Size; Hash = $rust.Hash }
	Assert-Failure '只接受 Partita-Setup' { New-UpdateManifest $renamed }
	Remove-Item -LiteralPath $fake.Path
	$old = New-FakeInstaller "Partita-Setup-$version.exe" 'Partita' '1.0.0'
	Assert-Failure '安装包版本不符' { New-UpdateManifest $old }
	Remove-Item -LiteralPath $old.Path
	$unsigned = New-FakeInstaller "Partita-Setup-$version.exe" 'Partita' $version -Unsigned
	Assert-Failure '签名无效' { New-UpdateManifest $unsigned }
	$real = Get-Item -LiteralPath (Join-Path $directory "Partita-Setup-$version.exe")
	$wrong = [pscustomobject]@{ Name = $real.Name; Path = $real.FullName; Size = $real.Length; Hash = '0' * 64 }
	Assert-Failure '大小或摘要' { New-UpdateManifest $wrong }
	# 整个流程里换掉在线包，同样停在创建草稿之前。
	$keep = Join-Path $directory 'keep.exe'
	Move-Item -LiteralPath $real.FullName -Destination $keep
	$fake = New-FakeInstaller 'swap.exe' 'Partita Rust' $version
	Copy-Item -LiteralPath $fake.Path -Destination $real.FullName
	Assert-Failure '不是经典版的安装包'
	Move-Item -LiteralPath $keep -Destination $real.FullName -Force
}
finally {
	Remove-Item -LiteralPath $fakes -Recurse -Force
}
# 签名没有问题，但版本是 Rust 版的清单，经典版也不认。
Assert-Failure '版本号不对' { Assert-Manifest ([pscustomobject]@{ version = '2.0.0'; size = 1; sha256 = '0' * 64; changelog = 'x'; signature = 'x' }) }
# 发布前 latest 已经不是经典版，不能在这个状态上继续发。
foreach ($taken in 'rust-v2.0.0', 'v2.0.0', 'rust-preview-0.1.1') {
	$mock.latest = $taken
	Assert-Failure 'latest 必须是经典版'
}
$mock.latest = 'v1.0.0'
Assert-Condition ($mock.create -eq 0 -and $mock.puts -eq 0) '拦下以后不应创建草稿或写入镜像'
$mock.fail = 'denied'
Assert-Failure '匿名读取权限'
Assert-Condition ($mock.create -eq 0 -and $mock.puts -eq 0) '预检失败时不应创建草稿或写入镜像'
# 还没有正式的 Rust 版时，正文直接从「本版更新」开始。有了就指向版本号最大的那一个，草稿、预发布和固定标签都不算。
$mock.rust = @((New-RustRelease 'rust' -Prerelease), (New-RustRelease 'rust-v2.0.0' -Draft), (New-RustRelease 'rust-preview-0.1.1'))
$mirror = Get-MirrorConfig
$changes = Get-Changes
Assert-Condition ((Get-ReleaseNotes $testFiles).StartsWith('## 本版更新')) '没有 Rust 版时不应有指向它的那一行'
$mock.rust = @((New-RustRelease 'rust' -Prerelease), (New-RustRelease 'rust-v2.0.9'), (New-RustRelease 'rust-v2.0.10'), (New-RustRelease 'rust-v2.0.2'),
	(New-RustRelease 'rust-v2.1.0' -Prerelease), (New-RustRelease 'rust-v3.0.0' -Draft), (New-RustRelease 'rust-v1.9.0'))
$mock.fail = 'github'
Assert-Failure '模拟 GitHub 中断'
Assert-Condition ((Get-Linked $mock.release.body) -ceq '2.0.10') '正文没有指向最新的正式 Rust 版'
# 草稿建好以后 Rust 版又发了新版，续发时只换那一行。正文别处不一样的仍要拦下。
$drafted = $mock.release.body
$mock.rust += New-RustRelease 'rust-v2.1.1'
$mock.release.body = $drafted + '多出来的'
Assert-Failure '发行说明与本次构建不符'
Assert-Condition (-not $mock.relinks) '正文对不上时不应改草稿'
$mock.release.body = $drafted
Assert-Failure '模拟 GitHub 中断'
Assert-Condition ($mock.relinks -eq 1 -and $mock.release.body -ceq $drafted.Replace('2.0.10', '2.1.1')) '续发时没有换成新的 Rust 版，或者动了别的'
$mock.release.target_commitish = '2' * 40
Assert-Failure '目标或类型不符'
$mock.release.target_commitish = $sha
$mock.release.assets[0].digest = 'sha256:bad'
Assert-Failure '同名异包'
$mock.release.assets[0].digest = "sha256:$($testFiles[0].Hash)"
$mock.release.assets += [pscustomobject]@{ name = "Partita-Offline-$version.exe"; state = 'starter'; size = 0; id = 99 }
$mock.fail = 'digest'
Assert-Failure 'SHA-256 不符'
$mock.fail = 'oss'
Assert-Failure '模拟 OSS 中断'
Assert-Condition ($mock.patch -eq 0 -and $mock.release.draft -and $mock.objects.Count -eq 1) '上传中断后状态不符'
$online = "Partita-Setup-$version.exe"
$mock.objects[$online] = $receipt
Assert-Failure 'SHA-256 不符'
$mock.objects[$online] = Join-Path $directory $online
$mock.fail = 'manifest'
Assert-Failure '模拟清单上传中断'
Assert-Condition ($mock.patch -eq 1 -and -not $mock.pointer) '发布中断后清单状态错误'
$mock.fail = ''
Invoke-FreeEditionRelease
# 公开以后那一行归 Rust 版的脚本改。两边的版本不一样时照样能复核，不改线上的。
$mock.rust += New-RustRelease 'rust-v2.2.0'
Invoke-FreeEditionRelease
Assert-Condition ($mock.relinks -eq 1 -and (Get-Linked $mock.release.body) -ceq '2.1.1') '复核时不应改已经公开的正文'
Assert-Condition ($mock.switches -eq 1 -and $mock.pointer.sha256 -ceq $testFiles[0].Hash) '清单重复上传或摘要不符'
# 发布后 latest 被别的版本抢走，要报出来。一种是一直不对，一种是等官网的时候才变。
$mock.wait = $true
$mock.public = @{ id = 3; tag_name = 'rust-v2.0.0'; draft = $false; prerelease = $false }
Assert-Failure 'latest 必须是经典版'
$mock.public = $null
$mock.fail = 'taken'
Assert-Failure 'latest 必须是经典版'
$mock.public = $null
$mock.fail = ''
$mock.wait = $false
$mock.pointer.size++
Assert-Failure '更新清单签名错误'
$mock.pointer.size--
Assert-Condition ($mock.create -eq 1 -and $mock.patch -eq 1 -and $mock.uploads -eq $testFiles.Count -and $mock.puts -eq 2) '重复发布或上传'
$mock.objects.Remove($online)
Invoke-FreeEditionRelease
Assert-Condition ($mock.patch -eq 1 -and $mock.puts -eq 3) '补齐缺失镜像失败'
$mock.release.assets = @($mock.release.assets | Where-Object name -NotLike '*Offline*')
Assert-Failure '附件缺失'
$mock.release.body = '旧版本'
$mock.release | ConvertTo-Json -Depth 5 | Set-Content -LiteralPath "$directory/old.json"
& (Join-Path $root 'site/Build-Site.ps1') -ReleaseFile "$directory/old.json" -Out "$directory/old"
$old = Get-Content -LiteralPath "$directory/old/data/release.json" -Raw | ConvertFrom-Json
Assert-Condition (-not $old.offline -and -not $old.installer.mirror -and $old.installer.name -eq $online) '旧版下载回退失败'
# 更早的发行版只有旧前缀，仍应能组装官网。
$legacy = "MyDesktop-Setup-$version.exe"
$mock.release.assets = @($mock.release.assets[0])
$mock.release.assets[0].name = $legacy
$mock.release.assets[0].browser_download_url = "https://github.com/$repo/releases/download/$tag/$legacy"
$mock.release | ConvertTo-Json -Depth 5 | Set-Content -LiteralPath "$directory/legacy.json"
& (Join-Path $root 'site/Build-Site.ps1') -ReleaseFile "$directory/legacy.json" -Out "$directory/legacy"
$old = Get-Content -LiteralPath "$directory/legacy/data/release.json" -Raw | ConvertFrom-Json
Assert-Condition ($old.installer.name -eq $legacy -and -not $old.offline) '旧名前缀回退失败'
# 只发在线包和离线包，测试包目录里也不能再有旧名副本。
Assert-Condition (@($testFiles).Count -eq 2 -and -not (Get-ChildItem -LiteralPath (Join-Path $root 'dist/测试') -Filter 'MyDesktop-Setup-*')) '安装包清单不应包含旧名副本'
Assert-Condition (-not (Get-Content -LiteralPath (Join-Path $directory 'notes.md') -Raw).Contains('MyDesktop-Setup')) '发行说明不应提到旧名副本'
# 停发前构建的批次（legacy 为真）不能用本脚本续发。
$commit = $sha
$mirror = Get-MirrorConfig
$record = Get-Content -LiteralPath $receipt -Raw | ConvertFrom-Json
$record | Add-Member legacy $true
$record | ConvertTo-Json | Set-Content -LiteralPath $receipt
try {
	Get-SignedBuild $mock.release | Out-Null
	throw '没有拦截：旧名副本批次'
}
catch {
	if ($_.Exception.Message -notlike '*停发旧名副本前*') { throw }
	Write-Host '已拦截：旧名副本批次'
}
Write-Host "离线演练通过。官网和测试数据在 $directory"
