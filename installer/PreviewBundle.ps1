# 免费版与赞助版共用。预览扩展只随程序分发，不在安装格律时修改 Pulse。
function New-PreviewBundle {
	$source = Join-Path $PSScriptRoot '..\src\PulsePreview\Build-PulsePreview.ps1'
	& pwsh.exe -NoProfile -File $source | Out-Host
	if ($LASTEXITCODE) { throw '构建格律预览扩展失败' }
	$package = Join-Path $PSScriptRoot '..\artifacts\PulsePreview\Partita.PulsePreview.pulse-ext'
	if (!(Test-Path -LiteralPath $package -PathType Leaf)) { throw '找不到格律预览扩展' }
	return $package
}

function Assert-PreviewBundle([string]$Application, [string]$Package) {
	# 两个发行入口都未压缩程序集。按字节核对完整扩展，避免漏嵌或增量构建带入上一版。
	$encoding = [Text.Encoding]::GetEncoding(28591)
	$image = $encoding.GetString([IO.File]::ReadAllBytes($Application))
	$payload = $encoding.GetString([IO.File]::ReadAllBytes($Package))
	if (!$payload.Length -or $image.IndexOf($payload, [StringComparison]::Ordinal) -lt 0) {
		throw "程序未嵌入本次构建的 Pulse 预览扩展：$Application"
	}
	Write-Host "已核对内嵌 Pulse 扩展 SHA-256 $((Get-FileHash -LiteralPath $Package -Algorithm SHA256).Hash)"
}
