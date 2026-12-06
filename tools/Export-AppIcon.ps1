<#
.SYNOPSIS
	把 docs\dev\brand 里的图标 SVG 源稿导出成程序图标 src\MyDesktop\Assets\app.ico 和 app.png。
.DESCRIPTION
	在仓库根目录运行：powershell -ExecutionPolicy Bypass -File tools\Export-AppIcon.ps1
	规范见 docs\dev\brand.md：16、20、24、32 的帧各用按像素对齐的 app-<尺寸>.svg 原尺寸栅格化，不从大图缩小；40、48、64、256 的帧和 app.png 用 app-256.svg。
	栅格化交给系统自带的 Edge（无头模式）：页面把每份 SVG 画到等大的画布上，导出 PNG，经 --dump-dom 读回；不用另装 SVG 库。
	ico 和原来一样 8 帧、32 位色：64 及以下存 BMP，256 存 PNG。
	-OutDir 指定输出目录（默认 src\MyDesktop\Assets），先导到别处看效果时用。
#>
param(
	[string]$OutDir
)
$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName System.Drawing
$root = Split-Path $PSScriptRoot -Parent
$brand = Join-Path $root 'docs\dev\brand'
if (-not $OutDir) {
	$OutDir = Join-Path $root 'src\MyDesktop\Assets'
}
$OutDir = [IO.Path]::GetFullPath($OutDir)
[IO.Directory]::CreateDirectory($OutDir) | Out-Null

$edge = @(
	"${env:ProgramFiles(x86)}\Microsoft\Edge\Application\msedge.exe",
	"$env:ProgramFiles\Microsoft\Edge\Application\msedge.exe"
) | Where-Object { Test-Path $_ } | Select-Object -First 1
if (-not $edge) {
	throw '找不到 Edge（msedge.exe），无法栅格化 SVG'
}

# 每一帧的尺寸和源稿
$sizes = 16, 20, 24, 32, 40, 48, 64, 256
$sources = @{ 16 = 'app-16.svg'; 20 = 'app-20.svg'; 24 = 'app-24.svg'; 32 = 'app-32.svg' }
$jobs = foreach ($size in $sizes) {
	$file = $sources[$size]
	if (-not $file) {
		$file = 'app-256.svg'
	}
	$svg = [IO.File]::ReadAllText((Join-Path $brand $file), [Text.Encoding]::UTF8)
	# 写上目标尺寸，浏览器按这个尺寸栅格化，而不是先画成别的大小再缩放
	$svg = ([regex]'<svg ').Replace($svg, "<svg width=`"$size`" height=`"$size`" ", 1)
	@{ size = $size; svg = $svg }
}
$json = ConvertTo-Json -InputObject @($jobs) -Compress -Depth 3
$html = @"
<!DOCTYPE html>
<html><head><meta charset="utf-8"></head><body><pre id="out"></pre><script>
const jobs = $json;
(async () => {
	const result = {};
	try {
		for (const job of jobs) {
			const img = new Image();
			img.src = 'data:image/svg+xml;charset=utf-8,' + encodeURIComponent(job.svg);
			await img.decode();
			const canvas = document.createElement('canvas');
			canvas.width = canvas.height = job.size;
			canvas.getContext('2d').drawImage(img, 0, 0, job.size, job.size);
			result[job.size] = canvas.toDataURL('image/png').split(',')[1];
		}
	} catch (e) {
		result.error = String(e);
	}
	document.getElementById('out').textContent = 'BEGIN' + JSON.stringify(result) + 'END';
})();
</script></body></html>
"@

$work = Join-Path ([IO.Path]::GetTempPath()) ("export-appicon-" + [guid]::NewGuid().ToString('N'))
[IO.Directory]::CreateDirectory($work) | Out-Null
try {
	$page = Join-Path $work 'render.html'
	[IO.File]::WriteAllText($page, $html, (New-Object Text.UTF8Encoding $false))
	# 单独的用户目录：Edge 已经开着时也起一个独立的无头实例，不把任务交给正在用的浏览器
	$edgeArgs = @('--headless=new', '--disable-gpu', '--no-first-run', "--user-data-dir=$work\profile", '--virtual-time-budget=10000', '--dump-dom', ([Uri]$page).AbsoluteUri)
	# Edge 往标准错误写日志，Windows PowerShell 5.1 会把它当成错误记录；这里只看标准输出里的结果，结果不对下面会报错
	$ErrorActionPreference = 'Continue'
	$dom = & $edge @edgeArgs 2>$null | Out-String
	$ErrorActionPreference = 'Stop'
	$match = [regex]::Match($dom, 'BEGIN(.*?)END', 'Singleline')
	if (-not $match.Success) {
		throw "Edge 没有输出栅格化结果：$dom"
	}
	$result = $match.Groups[1].Value | ConvertFrom-Json
	if ($result.error) {
		throw "栅格化失败：$($result.error)"
	}

	$pngs = @{}
	foreach ($size in $sizes) {
		$pngs[$size] = [Convert]::FromBase64String($result."$size")
	}
	[IO.File]::WriteAllBytes((Join-Path $OutDir 'app.png'), $pngs[256])

	# ico：文件头 + 每帧一个目录项 + 各帧数据。64 及以下存 32 位 BMP（高度写两倍，像素自下而上，后接 1 位 AND 掩码），256 存 PNG
	$images = New-Object System.Collections.Generic.List[byte[]]
	foreach ($size in $sizes) {
		if ($size -ge 256) {
			$images.Add($pngs[$size])
			continue
		}
		$ms = New-Object IO.MemoryStream (, $pngs[$size])
		$bitmap = New-Object Drawing.Bitmap $ms
		try {
			$rect = New-Object Drawing.Rectangle 0, 0, $size, $size
			$data = $bitmap.LockBits($rect, [Drawing.Imaging.ImageLockMode]::ReadOnly, [Drawing.Imaging.PixelFormat]::Format32bppArgb)
			$pixels = New-Object byte[] ($size * $size * 4)
			for ($y = 0; $y -lt $size; $y++) {
				[Runtime.InteropServices.Marshal]::Copy([IntPtr]($data.Scan0.ToInt64() + $y * $data.Stride), $pixels, $y * $size * 4, $size * 4)
			}
			$bitmap.UnlockBits($data)
		} finally {
			$bitmap.Dispose()
			$ms.Dispose()
		}
		$maskStride = [int]([math]::Ceiling($size / 32.0) * 4)
		$out = New-Object IO.MemoryStream
		$writer = New-Object IO.BinaryWriter $out
		$writer.Write([int]40)
		$writer.Write([int]$size)
		$writer.Write([int]($size * 2))
		$writer.Write([int16]1)
		$writer.Write([int16]32)
		$writer.Write([int]0)
		$writer.Write([int]($size * $size * 4 + $maskStride * $size))
		$writer.Write([int]0)
		$writer.Write([int]0)
		$writer.Write([int]0)
		$writer.Write([int]0)
		for ($y = $size - 1; $y -ge 0; $y--) {
			$writer.Write($pixels, $y * $size * 4, $size * 4)
		}
		# AND 掩码：完全透明的像素置 1
		for ($y = $size - 1; $y -ge 0; $y--) {
			$row = New-Object byte[] $maskStride
			for ($x = 0; $x -lt $size; $x++) {
				if ($pixels[($y * $size + $x) * 4 + 3] -eq 0) {
					$row[[math]::Floor($x / 8)] = $row[[math]::Floor($x / 8)] -bor (0x80 -shr ($x % 8))
				}
			}
			$writer.Write($row)
		}
		$writer.Flush()
		$images.Add($out.ToArray())
		$writer.Dispose()
	}

	$ico = New-Object IO.MemoryStream
	$writer = New-Object IO.BinaryWriter $ico
	$writer.Write([int16]0)
	$writer.Write([int16]1)
	$writer.Write([int16]$sizes.Count)
	$offset = 6 + 16 * $sizes.Count
	$i = 0
	foreach ($size in $sizes) {
		# 宽高 256 在目录项里写 0
		$writer.Write([byte]($size % 256))
		$writer.Write([byte]($size % 256))
		$writer.Write([byte]0)
		$writer.Write([byte]0)
		$writer.Write([int16]1)
		$writer.Write([int16]32)
		$writer.Write([int]$images[$i].Length)
		$writer.Write([int]$offset)
		$offset += $images[$i].Length
		$i++
	}
	foreach ($image in $images) {
		$writer.Write($image)
	}
	$writer.Flush()
	[IO.File]::WriteAllBytes((Join-Path $OutDir 'app.ico'), $ico.ToArray())
	$writer.Dispose()
	Write-Host "已导出 $OutDir\app.ico（$($sizes.Count) 帧：$($sizes -join '、')）和 app.png"
} finally {
	Remove-Item -Recurse -Force $work -ErrorAction SilentlyContinue
}
