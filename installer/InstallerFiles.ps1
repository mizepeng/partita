# 构建、重试、发布前共用相同的版本、签名者和安装包清单规则。
# 每版只发在线包和离线包。原先过渡期内另附的 MyDesktop-Setup- 旧名副本（供 1.17.0 及以前版本自动更新）2026-12-18 起停发，
# 那些旧版本从此收不到自动更新（Max 定）。
$project = Join-Path $PSScriptRoot '..\src\MyDesktop\MyDesktop.csproj'
# 两个版本的名称和证书规则，$publisherThumbprint 也在里面。
. (Join-Path $PSScriptRoot 'EditionRules.ps1')

function Get-InstallerVersion {
	$version = ([xml][IO.File]::ReadAllText($project)).Project.PropertyGroup.Version
	if ($version -notmatch '^\d+\.\d+\.\d+$') { throw 'csproj 版本号必须是 X.Y.Z' }
	Assert-EditionVersion classic $version
	return $version
}

# 正式构建和发布总是在线包、离线包两个；-OnlineOnly 只用于默认只打在线包的测试构建。
function Get-InstallerFiles([string]$Directory, [string]$Version, [string]$Suffix = '', [switch]$OnlineOnly) {
	$onlineHash = $null
	$prefixes = if ($OnlineOnly) { @('Partita-Setup') } else { @('Partita-Setup', 'Partita-Offline') }
	foreach ($prefix in $prefixes) {
		$file = Get-Item -LiteralPath (Join-Path $Directory "$prefix-$Version$Suffix.exe")
		Assert-EditionFile classic $file.FullName $Version
		$hash = (Get-FileHash -LiteralPath $file.FullName -Algorithm SHA256).Hash.ToLowerInvariant()
		if ($prefix -eq 'Partita-Setup') { $onlineHash = $hash }
		if ($prefix -eq 'Partita-Offline' -and $hash -eq $onlineHash) { throw '离线包与在线包相同' }
		[pscustomobject]@{ Name = $file.Name; Path = $file.FullName; Hash = $hash; Size = $file.Length }
	}
}

# 删掉上次编译留下的启动程序，打包时一定重新生成：只有程序集或 SDK 的模板变了，增量编译才会重做它，上次用别的参数编译过就会留着旧的标记。
# 不整个清掉 obj：右键菜单扩展会跟着重打，同一个版本号内容却不同，已经装过的电脑上装不上。
function Clear-AppHost([string]$Intermediate) {
	if (Test-Path -LiteralPath $Intermediate) {
		Get-ChildItem -LiteralPath $Intermediate -Recurse -File -Filter apphost.exe | Remove-Item -Force
	}
}

# 启动程序不能带 CET 影子堆栈的标记，原因见 MyDesktop.csproj 的 CETCompat。标记在程序头调试目录的第 20 类（扩展的 DLL 特征），第 1 位是 1 就是带着。
function Assert-ShadowStackOff([string]$Program) {
	$image = [IO.File]::ReadAllBytes($Program)
	$header = [BitConverter]::ToInt32($image, 0x3C)
	$optional = $header + 24
	if ([BitConverter]::ToUInt32($image, $header) -ne 0x4550 -or [BitConverter]::ToUInt16($image, $optional) -ne 0x20B) { throw "不是 64 位程序：$Program" }
	# 数据目录的第 7 项是调试目录，里面每条 28 字节
	$address = [BitConverter]::ToUInt32($image, $optional + 112 + 6 * 8)
	$size = [BitConverter]::ToUInt32($image, $optional + 112 + 6 * 8 + 4)
	if (-not $size) { throw "程序头里没有调试目录，看不出有没有 CET 标记：$Program" }
	$section = $optional + [BitConverter]::ToUInt16($image, $header + 20)
	$start = -1
	for ($i = 0; $i -lt [BitConverter]::ToUInt16($image, $header + 6); $i++) {
		$base = [BitConverter]::ToUInt32($image, $section + $i * 40 + 12)
		$length = [BitConverter]::ToUInt32($image, $section + $i * 40 + 16)
		if ($address -ge $base -and $address -lt $base + $length) { $start = $address - $base + [BitConverter]::ToUInt32($image, $section + $i * 40 + 20) }
	}
	if ($start -lt 0) { throw "程序头里的调试目录不对：$Program" }
	for ($entry = $start; $entry -lt $start + $size; $entry += 28) {
		if ([BitConverter]::ToUInt32($image, $entry + 12) -eq 20 -and ([BitConverter]::ToUInt32($image, [BitConverter]::ToUInt32($image, $entry + 24)) -band 1)) {
			throw "启动程序带着 CET 影子堆栈的标记，较旧的 Windows 10 上会一打开就崩溃：$Program"
		}
	}
}

# 安装包里实际装进去的程序，必须就是 $Program 这一份，并且没有带 CET 标记。$Manifest 是 Inno 编译安装包时写的清单，列着每个打进去的文件和 SHA-256。
# 安装程序先放到临时目录运行一次的，和最后装上的，是清单里的同一条。
function Assert-PackedProgram([string]$Manifest, [string]$Program) {
	$packed = @(Import-Csv -LiteralPath $Manifest -Delimiter "`t" | Where-Object { (Split-Path $_.SourceFilename -Leaf) -eq 'MyDesktop.exe' })
	if ($packed.Count -ne 1) { throw "安装包里应该只有一份 MyDesktop.exe，现在有 $($packed.Count) 份" }
	if ($packed[0].SHA256Sum -ne (Get-FileHash -LiteralPath $Program -Algorithm SHA256).Hash) { throw "安装包里的程序和核对过的不是同一份：$Program" }
	Assert-ShadowStackOff $Program
	Write-Host "已核对安装包里的程序没有 CET 标记，SHA-256 $($packed[0].SHA256Sum)"
}

function Assert-DownloadBase([string]$Base) {
	if ($Base -cnotmatch '^https://[a-zA-Z0-9-]+(\.[a-zA-Z0-9-]+)+(/[a-zA-Z0-9_-][a-zA-Z0-9._-]*)*$') {
		throw '请配置 PARTITA_DOWNLOAD_BASE，使用不带签名参数的公开 HTTPS 基址'
	}
}
