# 安装包和预览版共用的部分。要先定好 $here（prototypes\rust-desktop），并在那里运行。

function Get-RustVersion {
	$version = [regex]::Match([IO.File]::ReadAllText((Join-Path $here 'Cargo.toml')), '(?m)^version = "(\d+\.\d+\.\d+)"').Groups[1].Value
	if (-not $version) { throw 'Cargo.toml 的版本号必须是 X.Y.Z' }
	return $version
}

# 编进程序里的库都要附上许可，只在编译时用到的不用。
function Write-Licenses([string]$To) {
	$linked = & cargo tree --locked --edges normal,no-proc-macro --target x86_64-pc-windows-msvc --prefix none --format '{p}'
	if ($LASTEXITCODE) { throw '列不出用到的库' }
	$names = $linked | ForEach-Object { ($_ -split ' ')[0] } | Sort-Object -Unique | Where-Object { $_ -ne 'rust-desktop' }
	$packages = (& cargo metadata --locked --format-version 1 --filter-platform x86_64-pc-windows-msvc | ConvertFrom-Json).packages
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
