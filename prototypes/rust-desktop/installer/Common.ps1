# 安装包、发布和预览版共用的部分。要先定好 $here（prototypes\rust-desktop），并在那里运行。

# Cargo.toml 里 [package.metadata.<名称>] 那一节的内容。
function Get-MetadataSection([string]$Name) {
	$text = [IO.File]::ReadAllText((Join-Path $here 'Cargo.toml')).Replace("`r", '')
	return [regex]::Match($text, "(?m)^\[package\.metadata\.$Name\]\n(?<body>(?:(?!\[)[^\n]*\n)*)").Groups['body'].Value
}

# 试用版的版本号。1 和以上的主版本号是经典版和 Rust 安装版的，试用版只能是 0。
function Get-PreviewVersion {
	$version = [regex]::Match((Get-MetadataSection preview), '(?m)^version = "(0\.\d+\.\d+)"$').Groups[1].Value
	if (-not $version) { throw 'Cargo.toml 里试用版的版本号必须是 0.Y.Z' }
	return $version
}

# 安装版的版本号和召回过的版本，和试用版的各编各的号。
function Get-InstallerSettings {
	$section = Get-MetadataSection installer
	$version = [regex]::Match($section, '(?m)^version = "([^"]*)"$').Groups[1].Value
	$recalled = [regex]::Match($section, '(?m)^recalled = \[([^\]]*)\]$')
	if (-not $recalled.Success) { throw 'Cargo.toml 里没有写召回过哪些版本' }
	$list = @($recalled.Groups[1].Value -split ',' | ForEach-Object { $_.Trim().Trim('"') } | Where-Object { $_ })
	Assert-EditionVersion rust $version
	return @{ Version = $version; Recalled = $list }
}

# 经典版和 Rust 版共用的规则在仓库的 installer\EditionRules.ps1，由 InstallerFiles.ps1 带进来。
function Assert-EditionRules {
	if (-not (Get-Command Assert-EditionInstaller -ErrorAction SilentlyContinue)) { throw '缺少 installer\EditionRules.ps1，请先合入经典版那一侧（需求 20270101-rust-release）' }
}

# 编进程序里的库都要附上许可，只在编译时用到的不用。
function Write-Licenses([string]$To) {
	$linked = & cargo tree --locked --edges normal,no-proc-macro --target x86_64-pc-windows-msvc --prefix none --format '{p}'
	if ($LASTEXITCODE) { throw '列不出用到的库' }
	$names = $linked | ForEach-Object { ($_ -split ' ')[0] } | Sort-Object -Unique | Where-Object { $_ -ne 'rust-desktop' }
	# cargo 一律输出 UTF-8。没有控制台窗口时默认按系统代码页读，遇到中文系统不认的字，JSON 就坏了。
	$encoding = [Console]::OutputEncoding
	[Console]::OutputEncoding = [Text.UTF8Encoding]::new()
	try { $packages = (& cargo metadata --locked --format-version 1 --filter-platform x86_64-pc-windows-msvc | ConvertFrom-Json).packages }
	finally { [Console]::OutputEncoding = $encoding }
	$used = $packages | Where-Object name -In $names
	if (-not $used -or $LASTEXITCODE) { throw '读不出用到的库' }
	$texts = [ordered]@{}
	foreach ($package in $used) {
		$folder = Split-Path $package.manifest_path -Parent
		# 都是 MIT 和 Apache-2.0 任选，取 MIT。
		$file = Get-ChildItem -LiteralPath $folder -File | Where-Object Name -Match '^licen[sc]e([-.]mit)?(\.(txt|md))?$' | Select-Object -First 1
		if ($package.license -notmatch '\bMIT\b' -or -not $file) { throw "$($package.name) 的许可是 $($package.license)，要人工看过再分发" }
		$text = [IO.File]::ReadAllText($file.FullName).Replace("`r", '').Trim()
		if (-not $texts.Contains($text)) { $texts[$text] = [Collections.Generic.List[string]]::new() }
		$texts[$text].Add("$($package.name) $($package.version)  $($package.repository)")
	}
	$library = Join-Path (& rustc --print sysroot) 'share\doc\rust\licenses\MIT.txt'
	$text = [IO.File]::ReadAllText($library).Replace("`r", '').Trim()
	$all = @("格律使用了下面这些开源库。`nPartita uses the following open source libraries.") + ($texts.Keys | ForEach-Object { ($texts[$_] -join "`n") + "`n`n" + $_ })
	$all += "Rust standard library  https://github.com/rust-lang/rust`nCopyright (c) The Rust Project Contributors`n`n$text"
	New-Item -ItemType Directory -Force (Split-Path $To -Parent) | Out-Null
	[IO.File]::WriteAllText($To, ($all -join "`n`n$('-' * 80)`n`n") + "`n")
	Write-Host "已附上 $(@($used).Count) 个库和标准库的许可"
}
