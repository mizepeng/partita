<#
.SYNOPSIS
	检查界面文字的中英双语是否齐全：打安装包、商店包时由 Build-Installer.ps1、Build-StorePackage.ps1 先调用，也可以单独运行。
.DESCRIPTION
	在仓库根目录运行：powershell -ExecutionPolicy Bypass -File tools\Check-I18n.ps1
	硬门槛（不通过就抛异常，打包脚本随之中止）：
		1. XAML 里注释以外不能有中文：界面文字一律写进 src\MyDesktop\Core\L.*.cs，XAML 用 {x:Static core:L.Xxx} 引用；
		2. L.*.cs 里 T(中文, 英文)、Pick(语言, 中文, 英文) 的任一侧不能是空字符串，写在一行里的英文一侧不能含中文；
		3. 商店清单的 en-US、zh-CN 两份 Resources.resw 键要一致、值不能空；安装程序 MyDesktop.iss 的 [CustomMessages] 每个键 en、chs 都要有、值不能空。
	只出报告、不拦截：C# 里 L.*.cs 以外含中文的字符串，排除日志 Log.*、诊断文件和标了 i18n-ignore 的，人工确认不是漏改的界面文字。
	默认只报数量和所在文件，加 -Report 逐条列出。
	标识、数据类的中文（计划任务名、更新日志的解析关键字、内置类别名等）在上一行写注释 // i18n-ignore（文档注释里写也行），跳过紧接着的那条语句。
#>
param(
	[switch]$Report
)
$ErrorActionPreference = 'Stop'
$root = Split-Path $PSScriptRoot -Parent
$src = Join-Path $root 'src\MyDesktop'
# 中文字符、全角标点（「」、（）、：等）
$cjk = '[　-〿一-鿿＀-￯]'
$failures = New-Object System.Collections.Generic.List[string]

function Read-Utf8([string]$path) {
	return [IO.File]::ReadAllText($path, [Text.Encoding]::UTF8)
}

function Get-RelativePath([string]$path) {
	return $path.Substring($root.Length + 1)
}

function Get-SourceFiles([string]$filter) {
	return Get-ChildItem $src -Recurse -Filter $filter | Where-Object { $_.FullName -notmatch '\\(bin|obj)\\' }
}

# 1. XAML 注释以外的中文：注释换成同样多的换行，行号不变
foreach ($file in Get-SourceFiles '*.xaml') {
	$text = Read-Utf8 $file.FullName
	$stripped = [regex]::Replace($text, '<!--.*?-->', [Text.RegularExpressions.MatchEvaluator] { param($m) [regex]::Replace($m.Value, '[^\n]', '') }, 'Singleline')
	$lines = $stripped -split "`n"
	for ($i = 0; $i -lt $lines.Count; $i++) {
		if ($lines[$i] -match $cjk) {
			$failures.Add("$(Get-RelativePath $file.FullName):$($i + 1)：XAML 里写死了中文，改成 L 里的文字：$($lines[$i].Trim())")
		}
	}
}

# 2. L 的空译文、英文一侧含中文
$lFiles = Get-ChildItem (Join-Path $src 'Core') -Filter '*.cs' | Where-Object { $_.Name -match '^L(\.\w+)?\.cs$' }
if (-not $lFiles) { throw "没有在 $src\Core 下找到 L.*.cs" }
# 一个字符串字面量（可带 $ 前缀）；插值里再套引号的不认，那种写法跳过不查
$literal = '\$?"(?:[^"\\]|\\.)*"'
foreach ($file in $lFiles) {
	$lines = (Read-Utf8 $file.FullName) -split "`n"
	for ($i = 0; $i -lt $lines.Count; $i++) {
		$line = $lines[$i]
		$where = "$(Get-RelativePath $file.FullName):$($i + 1)"
		if ($line -match '\b(?:T|Pick)\(\s*(?:\w+\s*,\s*)?\$?""\s*,' -or $line -match ',\s*\$?""\s*\)') {
			$failures.Add("$where：有一侧是空字符串：$($line.Trim())")
		}
		$m = [regex]::Match($line, "\b(?:T|Pick)\(\s*(?:\w+\s*,\s*)?$literal\s*,\s*($literal)\s*\)")
		if ($m.Success -and $m.Groups[1].Value -match $cjk) {
			$failures.Add("$where：英文一侧含中文：$($line.Trim())")
		}
	}
}

# 3. 商店清单的两份 resw、安装程序的 CustomMessages
$strings = Join-Path $root 'installer\Store\Strings'
$resw = @{}
foreach ($language in 'en-US', 'zh-CN') {
	$path = Join-Path $strings "$language\Resources.resw"
	if (-not (Test-Path $path)) { throw "缺少商店清单的文字资源：$path" }
	$entries = @{}
	foreach ($data in ([xml](Read-Utf8 $path)).root.data) {
		$entries[$data.name] = [string]$data.value
		if ([string]::IsNullOrWhiteSpace($data.value)) {
			$failures.Add("$(Get-RelativePath $path)：$($data.name) 的值是空的")
		}
	}
	$resw[$language] = $entries
}
foreach ($key in $resw['en-US'].Keys) {
	if (-not $resw['zh-CN'].ContainsKey($key)) { $failures.Add("installer\Store\Strings\zh-CN\Resources.resw：缺少 $key（en-US 里有）") }
}
foreach ($key in $resw['zh-CN'].Keys) {
	if (-not $resw['en-US'].ContainsKey($key)) { $failures.Add("installer\Store\Strings\en-US\Resources.resw：缺少 $key（zh-CN 里有）") }
}

$iss = Read-Utf8 (Join-Path $root 'installer\MyDesktop.iss')
$section = [regex]::Match($iss, '(?ms)^\[CustomMessages\]\s*$(.*?)(?=^\[|\z)')
if (-not $section.Success) { throw 'installer\MyDesktop.iss 里没有 [CustomMessages] 一节' }
$messages = @{ en = @{}; chs = @{} }
foreach ($m in [regex]::Matches($section.Groups[1].Value, '(?m)^(en|chs)\.(\w+)=(.*?)\r?$')) {
	$messages[$m.Groups[1].Value][$m.Groups[2].Value] = $m.Groups[3].Value
	if ([string]::IsNullOrWhiteSpace($m.Groups[3].Value)) {
		$failures.Add("installer\MyDesktop.iss：$($m.Groups[1].Value).$($m.Groups[2].Value) 的值是空的")
	}
}
foreach ($pair in @(@('en', 'chs'), @('chs', 'en'))) {
	foreach ($key in $messages[$pair[0]].Keys) {
		if (-not $messages[$pair[1]].ContainsKey($key)) { $failures.Add("installer\MyDesktop.iss：[CustomMessages] 缺少 $($pair[1]).$key（$($pair[0]) 里有）") }
	}
}

# 4. 报告：L 以外含中文的 C# 字符串。日志语句、i18n-ignore 之后的那条语句整条跳过，按括号配平找语句的结尾
$diagnostics = @('Core\DesktopDiagnostics.cs', 'Core\StartupTimeline.cs', 'Core\DesktopHost.cs', 'Services\DesktopTakeover.cs')
$findings = New-Object System.Collections.Generic.List[string]
foreach ($file in Get-SourceFiles '*.cs') {
	$relative = $file.FullName.Substring($src.Length + 1)
	if ($lFiles.FullName -contains $file.FullName -or $diagnostics -contains $relative) {
		continue
	}
	$lines = (Read-Utf8 $file.FullName) -split "`n"
	$skip = $false
	$depth = 0
	for ($i = 0; $i -lt $lines.Count; $i++) {
		$trimmed = $lines[$i].Trim()
		if ($trimmed.StartsWith('//')) {
			if ($trimmed -match 'i18n-ignore') {
				$skip = $true
				$depth = 0
			}
			continue
		}
		if (-not $skip -and $trimmed -match '\bLog\.(Info|Warn|Error|Debug)\(') {
			$skip = $true
			$depth = 0
		}
		if ($skip) {
			$depth += ([regex]::Matches($trimmed, '[\(\[\{]')).Count - ([regex]::Matches($trimmed, '[\)\]\}]')).Count
			if ($depth -le 0 -and $trimmed -match '[;\}\]]$') {
				$skip = $false
			}
			continue
		}
		foreach ($m in [regex]::Matches($trimmed, $literal)) {
			if ($m.Value -match $cjk) {
				$findings.Add("src\MyDesktop\$relative`:$($i + 1)：$trimmed")
				break
			}
		}
	}
}

if ($findings.Count -gt 0) {
	if ($Report) {
		Write-Host "L 以外含中文的 C# 字符串（$($findings.Count) 处，逐条确认是日志、诊断、内部异常或标识，不是漏改的界面文字）："
		$findings | ForEach-Object { Write-Host "  $_" }
	}
	else {
		Write-Host "提示：L 以外另有 $($findings.Count) 处 C# 字符串含中文（多为内部异常和标识），加 -Report 逐条查看"
	}
}
if ($failures.Count -gt 0) {
	$failures | ForEach-Object { Write-Host $_ -ForegroundColor Red }
	throw "双语检查没通过：$($failures.Count) 处"
}
Write-Host '双语检查通过'
