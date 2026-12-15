<#
.SYNOPSIS
	打商店版（赞助版）MSIX：自带 .NET 运行时发布程序，用 Windows SDK 的 makeappx 打包；默认用 MyDesktop 证书签名供本机旁加载测试，-Store 打提交到 Partner Center 的上传包。
.DESCRIPTION
	在仓库根目录运行：powershell -ExecutionPolicy Bypass -File installer\Build-StorePackage.ps1
	输出 dist\商店版\MyDesktop-<版本>-<方案>.msix。清单是 installer\Store\AppxManifest.xml，包标识写的是商店分配的值。
	默认打本机测试包：包标识换成 Name=MyDesktop、Publisher=CN=MyDesktop（旁加载要求 Publisher 和签名证书的主题一致），用 CN=MyDesktop 证书签名。
	-Store 打上传包 MyDesktop-<版本>-<方案>-商店上传.msix：保留商店分配的包标识、不签名，提交后由商店签名；不需要签名证书。
	测试包和商店包标识不同，系统当成两个应用；两个包的右键菜单 COM 类相同，不能同时装，装其中一个前先卸掉另一个。
	-AutoStart 选开机自启方案（2026-12 实测后定为方案 B）：
		ScheduledTask  默认：删掉清单里的启动任务，程序用计划任务跳板、经应用别名启动（方案 B，见 src\MyDesktop\Core\AutoStart.cs），实测开机后约 25 秒接管完成
		StartupTask    备用：保留清单里的启动任务（方案 A），资源管理器把它排在所有 Run 项之后启动，实测约 50 秒；上架审核不接受计划任务时改用
	图标按 MSIX 的要求生成各尺寸（Square44x44Logo 的缩放与 targetsize、不加底板的 altform-unplated，Square150x150Logo，StoreLogo），用 makepri 生成 resources.pri。
	需要 Windows 10/11 SDK（makeappx、makepri、signtool）和当前用户证书存储里的 CN=MyDesktop 代码签名证书（导入方法见 src\MyDesktop\ShellExtension\Pack-DesktopMenu.ps1）。
	旁加载前要信任签名证书，以管理员身份运行一次（免费版的安装程序也会信任它，卸载免费版时会把它删掉）：
		Import-Certificate -FilePath installer\MyDesktop.cer -CertStoreLocation Cert:\LocalMachine\TrustedPeople
	安装：Add-AppxPackage <msix 路径>；卸载测试包：Get-AppxPackage MyDesktop | Remove-AppxPackage；卸载商店包：Get-AppxPackage A93170CA.MyDesktop | Remove-AppxPackage
#>
param(
	[ValidateSet('StartupTask', 'ScheduledTask')]
	[string]$AutoStart = 'ScheduledTask',
	[switch]$Store
)
$ErrorActionPreference = 'Stop'
$root = Split-Path $PSScriptRoot -Parent
# 中英双语不齐（XAML 写死中文、缺译文、resw 缺键等）时不打包
& (Join-Path $root 'tools\Check-I18n.ps1')
$output = Join-Path $root 'dist\商店版'
$staging = Join-Path $output '暂存'
if (Test-Path $staging) {
	Remove-Item $staging -Recurse -Force
}

$sdkBin = Join-Path ${env:ProgramFiles(x86)} 'Windows Kits\10\bin'
$sdk = Get-ChildItem $sdkBin -Directory -ErrorAction SilentlyContinue |
		Where-Object { $_.Name -match '^10\.[\d.]+$' -and (Test-Path (Join-Path $_.FullName 'x64\makeappx.exe')) -and (Test-Path (Join-Path $_.FullName 'x64\makepri.exe')) -and (Test-Path (Join-Path $_.FullName 'x64\signtool.exe')) } |
		Sort-Object { [Version]$_.Name } -Descending |
		Select-Object -First 1
if (-not $sdk) { throw "没有在 $sdkBin 下找到 Windows SDK 的 makeappx.exe、makepri.exe 和 signtool.exe，请先安装 Windows SDK" }
$makeappx = Join-Path $sdk.FullName 'x64\makeappx.exe'
$makepri = Join-Path $sdk.FullName 'x64\makepri.exe'
$signtool = Join-Path $sdk.FullName 'x64\signtool.exe'

if (-not $Store) {
	$cert = Get-ChildItem Cert:\CurrentUser\My -CodeSigningCert |
			Where-Object { $_.Subject -eq 'CN=MyDesktop' -and $_.HasPrivateKey -and $_.NotAfter -gt (Get-Date) } |
			Sort-Object NotAfter -Descending |
			Select-Object -First 1
	if (-not $cert) { throw '没有找到 CN=MyDesktop 代码签名证书，导入方法见 src\MyDesktop\ShellExtension\Pack-DesktopMenu.ps1' }
}

. (Join-Path $PSScriptRoot 'PreviewBundle.ps1')
$previewBundle = New-PreviewBundle
# 自带运行时，用户不用另装 .NET；不打成单文件，包里的文件由系统直接读取，不用解压
dotnet publish (Join-Path $root 'src\MyDesktop\MyDesktop.csproj') -c Release -r win-x64 --self-contained true -p:BundlePulsePreview=true -o $staging -nologo -v q
if ($LASTEXITCODE -ne 0) { throw '发布失败' }
Assert-PreviewBundle (Join-Path $staging 'MyDesktop.dll') $previewBundle
# 免费版的右键菜单扩展包由 csproj 在生成后附带；商店版的菜单在主包清单里，不能带上它
$menuPackage = Join-Path $staging 'MyDesktop.DesktopMenu.msix'
if (Test-Path $menuPackage) {
	Remove-Item $menuPackage
}

# 运行时随包发布，版本不能低于免费版安装程序要求的版本（MyDesktop.iss 的 RuntimeVersion，程序里的 FenceManager.MinimumRuntime 与它同步），
# 否则程序启动后会提示用户去更新运行时，而商店版的用户没法自己更新包里的运行时
$iss = Get-Content (Join-Path $PSScriptRoot 'MyDesktop.iss') -Raw -Encoding UTF8
$minimum = [Version]([regex]::Match($iss, '#define RuntimeVersion "([\d.]+)"').Groups[1].Value)
$runtimeConfig = Get-Content (Join-Path $staging 'MyDesktop.runtimeconfig.json') -Raw -Encoding UTF8 | ConvertFrom-Json
$runtime = [Version](@($runtimeConfig.runtimeOptions.includedFrameworks | Where-Object name -eq 'Microsoft.NETCore.App')[0].version)
if ($runtime -lt $minimum) { throw "随包发布的 .NET 运行时 $runtime 低于 $minimum，请先更新 .NET SDK" }

$version = [Version](Get-Item (Join-Path $staging 'MyDesktop.exe')).VersionInfo.FileVersion
# 包版本四段数字；商店要求第四段为 0
$packageVersion = "$($version.ToString(3)).0"

$manifest = New-Object Xml.XmlDocument
$manifest.PreserveWhitespace = $true
$manifest.Load((Join-Path $PSScriptRoot 'Store\AppxManifest.xml'))
$ns = New-Object Xml.XmlNamespaceManager $manifest.NameTable
$ns.AddNamespace('m', 'http://schemas.microsoft.com/appx/manifest/foundation/windows10')
$ns.AddNamespace('desktop', 'http://schemas.microsoft.com/appx/manifest/desktop/windows10')
$identity = $manifest.SelectSingleNode('/m:Package/m:Identity', $ns)
$identity.SetAttribute('Version', $packageVersion)
if (-not $Store) {
	# 旁加载测试包换成证书对应的标识；Name 也换回原型用的 MyDesktop，已装的测试包可以直接覆盖安装
	$identity.SetAttribute('Name', 'MyDesktop')
	$identity.SetAttribute('Publisher', 'CN=MyDesktop')
}
if ($AutoStart -eq 'ScheduledTask') {
	$startupTask = $manifest.SelectSingleNode("//desktop:Extension[@Category='windows.startupTask']", $ns)
	if (-not $startupTask) { throw '清单里没有找到启动任务（windows.startupTask）' }
	[void]$startupTask.ParentNode.RemoveChild($startupTask)
}
$writer = New-Object IO.StreamWriter((Join-Path $staging 'AppxManifest.xml'), $false, (New-Object Text.UTF8Encoding $false))
try {
	$manifest.Save($writer)
}
finally {
	$writer.Dispose()
}

# 各尺寸图标。任务栏、开始菜单按 targetsize 取 Square44x44Logo，带 altform-unplated（浅色任务栏 altform-lightunplated）的不加底板、按原大显示；
# 这几个尺寸直接用 app.ico 里同样大小的帧，和免费版的程序图标一模一样；其余按缩放比例从 256 的 app.png 高质量缩放
Add-Type -AssemblyName PresentationCore, System.Drawing
$assets = Join-Path $staging 'Assets'
New-Item -ItemType Directory $assets | Out-Null
$icon = New-Object Windows.Media.Imaging.IconBitmapDecoder ([Uri](Join-Path $root 'src\MyDesktop\Assets\app.ico')),
		([Windows.Media.Imaging.BitmapCreateOptions]::PreservePixelFormat), ([Windows.Media.Imaging.BitmapCacheOption]::OnLoad)
foreach ($size in 16, 20, 24, 32, 40, 48, 64, 256) {
	$frame = $icon.Frames | Where-Object { $_.PixelWidth -eq $size } | Select-Object -First 1
	if (-not $frame) { throw "app.ico 里没有 ${size}×${size} 的帧" }
	foreach ($suffix in '', '_altform-unplated', '_altform-lightunplated') {
		$encoder = New-Object Windows.Media.Imaging.PngBitmapEncoder
		$encoder.Frames.Add($frame)
		$stream = [IO.File]::Create((Join-Path $assets "Square44x44Logo.targetsize-$size$suffix.png"))
		try {
			$encoder.Save($stream)
		}
		finally {
			$stream.Dispose()
		}
	}
}
$png = [Drawing.Image]::FromFile((Join-Path $root 'src\MyDesktop\Assets\app.png'))
try {
	$scaled = @(
		@{ Name = 'Square44x44Logo'; Base = 44; Scales = 100, 125, 150, 200, 400 },
		@{ Name = 'Square150x150Logo'; Base = 150; Scales = 100, 125, 150, 200 },
		@{ Name = 'StoreLogo'; Base = 50; Scales = 100, 125, 150, 200, 400 }
	)
	foreach ($logo in $scaled) {
		foreach ($scale in $logo.Scales) {
			# 半像素进位（StoreLogo 125% 是 63）：PowerShell 默认的四舍六入五成双会得到 62
			$size = [int][math]::Round($logo.Base * $scale / 100, [MidpointRounding]::AwayFromZero)
			$bitmap = New-Object Drawing.Bitmap $size, $size, ([Drawing.Imaging.PixelFormat]::Format32bppArgb)
			$graphics = [Drawing.Graphics]::FromImage($bitmap)
			$attributes = New-Object Drawing.Imaging.ImageAttributes
			try {
				$graphics.InterpolationMode = [Drawing.Drawing2D.InterpolationMode]::HighQualityBicubic
				$graphics.PixelOffsetMode = [Drawing.Drawing2D.PixelOffsetMode]::HighQuality
				$graphics.CompositingMode = [Drawing.Drawing2D.CompositingMode]::SourceCopy
				# 边缘按镜像取样，缩放后图标边上不出现半透明的灰边
				$attributes.SetWrapMode([Drawing.Drawing2D.WrapMode]::TileFlipXY)
				$graphics.DrawImage($png, (New-Object Drawing.Rectangle 0, 0, $size, $size), 0, 0, $png.Width, $png.Height, [Drawing.GraphicsUnit]::Pixel, $attributes)
				$bitmap.Save((Join-Path $assets "$($logo.Name).scale-$scale.png"), [Drawing.Imaging.ImageFormat]::Png)
			}
			finally {
				$attributes.Dispose()
				$graphics.Dispose()
				$bitmap.Dispose()
			}
		}
	}
}
finally {
	$png.Dispose()
}

# resources.pri：清单里不带限定的图标名（Assets\Square44x44Logo.png）由它按文件名里的 scale、targetsize、altform 选用，
# ms-resource: 引用的显示名、说明按目录名的语言取自 installer\Store\Strings\<语言>\Resources.resw。
# 只索引图标和这些文字：发布目录里的运行时文件（如 zh-Hans 卫星程序集目录）会被当成语言限定的资源
$priRoot = Join-Path $output 'pri'
if (Test-Path $priRoot) {
	Remove-Item $priRoot -Recurse -Force
}
New-Item -ItemType Directory $priRoot | Out-Null
Copy-Item $assets $priRoot -Recurse
Copy-Item (Join-Path $PSScriptRoot 'Store\Strings') $priRoot -Recurse
$priConfig = Join-Path $output 'priconfig.xml'
# 默认语言英文，和清单 Resources 的第一种一致
& $makepri createconfig /cf $priConfig /dq en-US /pv 10.0.0 /o | Out-Null
if ($LASTEXITCODE -ne 0) { throw '生成 priconfig.xml 失败（makepri）' }
# 默认配置会按语言、缩放比例拆出 resources.scale-*.pri 这类资源包（给应用包集用），单个包要全部放进 resources.pri
$config = New-Object Xml.XmlDocument
$config.Load($priConfig)
$packaging = $config.SelectSingleNode('/resources/packaging')
if ($packaging) {
	[void]$packaging.ParentNode.RemoveChild($packaging)
}
$config.Save($priConfig)
& $makepri new /pr $priRoot /cf $priConfig /mn (Join-Path $staging 'AppxManifest.xml') /of (Join-Path $staging 'resources.pri') /o | Out-Null
if ($LASTEXITCODE -ne 0) { throw '生成 resources.pri 失败（makepri）' }
Remove-Item $priRoot -Recurse -Force
Remove-Item $priConfig

$label = if ($AutoStart -eq 'StartupTask') { '启动任务' } else { '计划任务' }
$suffix = if ($Store) { '-商店上传' } else { '' }
$package = Join-Path $output "MyDesktop-$($version.ToString(3))-$label$suffix.msix"
& $makeappx pack /d $staging /p $package /o | Out-Null
if ($LASTEXITCODE -ne 0) { throw '打包失败（makeappx）' }
if ($Store) {
	# 上传包不签名：商店收到后用 Publisher 对应的证书签名
	if ((Get-AuthenticodeSignature $package).Status -ne 'NotSigned') { throw '上传包不应带签名' }
}
else {
	& $signtool sign /q /fd SHA256 /s My /sha1 $cert.Thumbprint $package
	if ($LASTEXITCODE -ne 0) { throw '签名失败（signtool）' }
	$signer = (Get-AuthenticodeSignature $package).SignerCertificate
	if (-not $signer -or $signer.Thumbprint -ne $cert.Thumbprint) { throw '包的签名不是 CN=MyDesktop 证书' }
}
Remove-Item $staging -Recurse -Force

Write-Host "商店版包：$package"
Write-Host "包标识：$($identity.GetAttribute('Name'))，$($identity.GetAttribute('Publisher'))，包版本：$packageVersion，开机自启：$AutoStart，.NET 运行时：$runtime，大小：$([math]::Round((Get-Item $package).Length / 1MB, 1)) MB"
if ($Store) {
	Write-Host "未签名，提交到 Partner Center 后由商店签名（Windows SDK $($sdk.Name)）"
}
else {
	Write-Host "签名证书：$($signer.Subject) $($signer.Thumbprint)（Windows SDK $($sdk.Name)）"
}
