# 随免费版分发原版 Everything 便携程序、语言包和完整许可。构建只取文件，不启动程序或注册服务。
# 升级时同步核对 Core/BundledEverything.cs 的文件摘要。官方压缩包摘要见 https://www.voidtools.com/Everything-1.4.1.1032.sha256
function Copy-EverythingBundle([string]$Destination) {
	$version = '1.4.1.1032'
	$archive = "Everything-$version.x64.zip"
	$cache = Join-Path $PSScriptRoot "..\artifacts\Everything\$version"
	$target = Join-Path $Destination 'Components\Everything'
	[IO.Directory]::CreateDirectory($cache) | Out-Null
	[IO.Directory]::CreateDirectory($target) | Out-Null
	$downloads = @{
		$archive = '698DF475EC44E638F66F1B6A32D28FEA613CEC78D3B6310E6ABE53431EEB940C'
		'License.txt' = 'C13D19ADCBFD5D07E9512DE9DF99956A3423399ED1FADC5FD33186697AD8DF2F'
	}
	foreach ($name in $downloads.Keys) {
		$file = Join-Path $cache $name
		if ((Test-Path -LiteralPath $file) -and (Get-FileHash -LiteralPath $file).Hash -eq $downloads[$name]) { continue }
		$temp = Join-Path $cache "$([guid]::NewGuid())-$name"
		try {
			& curl.exe --disable --fail --silent --show-error --location --proto '=https' --retry 2 --max-time 120 --output $temp "https://www.voidtools.com/$name"
			if ($LASTEXITCODE -ne 0 -or (Get-FileHash -LiteralPath $temp).Hash -ne $downloads[$name]) { throw "Everything 下载或摘要核对失败：$name" }
			Move-Item -LiteralPath $temp -Destination $file -Force
		}
		finally {
			if (Test-Path -LiteralPath $temp) { Remove-Item -LiteralPath $temp }
		}
	}
	Add-Type -AssemblyName System.IO.Compression.FileSystem
	$contents = @{
		'everything.exe' = 'F191F756996A14A11E5445FA7103D302EFD510CF2FBF920E6C0C8ED51D512E36'
		'Everything.lng' = '84E0AE09A9E268424CE85A85135C704C534FF60F92E150413B9DF05A88979BE7'
	}
	$zip = [IO.Compression.ZipFile]::OpenRead((Join-Path $cache $archive))
	try {
		foreach ($name in $contents.Keys) {
			$file = Join-Path $target $name
			[IO.Compression.ZipFileExtensions]::ExtractToFile($zip.GetEntry($name), $file)
			if ((Get-FileHash -LiteralPath $file).Hash -ne $contents[$name]) { throw "Everything 组件摘要错误：$name" }
		}
	}
	finally { $zip.Dispose() }
	$exe = Join-Path $target 'Everything.exe'
	$sign = Get-AuthenticodeSignature -LiteralPath $exe
	if ($sign.Status -ne 'Valid' -or $sign.SignerCertificate.GetNameInfo('SimpleName', $false) -ne 'voidtools PTY LTD' -or
			(Get-Item -LiteralPath $exe).VersionInfo.FileVersion -ne $version) {
		throw 'Everything 组件签名、发布者或版本不符'
	}
	Copy-Item -LiteralPath (Join-Path $cache 'License.txt') -Destination $target
	if ((Get-FileHash -LiteralPath (Join-Path $target 'License.txt')).Hash -ne $downloads['License.txt']) { throw 'Everything 许可文件摘要错误' }
	Write-Host "已核对 Everything $version x64 便携版、语言包及许可"
}
