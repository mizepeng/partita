<#
.SYNOPSIS
	打发行版安装包：发布程序、编译安装包、用 MyDesktop 证书给安装包签名，dist\发布 目录只留下安装包。
.DESCRIPTION
	在仓库根目录运行：powershell -ExecutionPolicy Bypass -File installer\Build-Installer.ps1
	输出已签名的安装包 Partita-Setup-<版本>.exe，给人下载，官网、README、发行说明都指向它。
	过渡期（到下面 $legacyNameUntil 这一天为止，自动判断，不用加参数）另外输出一份内容完全相同的 MyDesktop-Setup-<版本>.exe（签名一次再复制，
	Authenticode 签名在文件内容里，和文件名无关），给旧版本自动更新：1.17.0 及以前的版本只按这个前缀找安装包、而且只看最新版，
	过渡期内每版都发这一份，没及时打开程序的老用户也能更新到认新名字的版本；之后的版本先找 Partita-Setup-、找不到再找 MyDesktop-Setup-
	（src\MyDesktop\Services\Updater.cs 的 InstallerPrefixes）。过渡期内 dist\发布 里留这两个文件，发 Release 时两个都上传；过了截止日期只有 Partita-Setup-。
	打测试包加 -Test：输出 dist\测试\Partita-Setup-<版本>-测试.exe（过渡期内另有同样内容的 MyDesktop-Setup-<版本>-测试.exe，和正式包走同一套流程，装前一个就行），
	不动 dist\发布 里的正式包，dist\测试 里只留这一次打的；个别情况要同时留几个测试包测不同场景时再加 -Label <场景>，文件名都加上 -<场景>，不删别的测试包。
	签名证书取当前用户证书存储中主题为 CN=MyDesktop、带私钥且未过期的代码签名证书（换电脑时的导入方法见 src\MyDesktop\ShellExtension\Pack-DesktopMenu.ps1）。
	程序的自动更新只接受这张证书签名的安装包，发行版附件必须用本脚本生成。
#>
param(
	[switch]$Test,
	[string]$Label
)
$ErrorActionPreference = 'Stop'
# 过渡期的最后一天：这一天及以前打的包另附 MyDesktop-Setup-，之后只有 Partita-Setup-。要延长就改这个日期（Max 2026-12-08 定过渡期，截止日期暂定）
$legacyNameUntil = [datetime]'2027-03-01'
$withLegacy = (Get-Date).Date -le $legacyNameUntil
$root = Split-Path $PSScriptRoot -Parent
# 中英双语不齐（XAML 写死中文、缺译文、安装程序的 CustomMessages 缺键等）时不打包
& (Join-Path $root 'tools\Check-I18n.ps1')
$dist = Join-Path $root 'dist'
# 正式包放 dist\发布，程序直接发布到该目录，打完只留安装包；测试包放 dist\测试，程序先发布到它下面的暂存目录，打完删掉
$output = if ($Test) { Join-Path $dist '测试' } else { Join-Path $dist '发布' }
$staging = if ($Test) { Join-Path $output '暂存' } else { $output }

dotnet publish (Join-Path $root 'src\MyDesktop\MyDesktop.csproj') -c Release -r win-x64 --self-contained false -p:PublishSingleFile=true -o $staging -nologo -v q
if ($LASTEXITCODE -ne 0) { throw '发布失败' }

$version = [Version](Get-Item (Join-Path $staging 'MyDesktop.exe')).VersionInfo.FileVersion
# 编译出 Partita-Setup，过渡期内签名后再复制成 MyDesktop-Setup，见开头说明
$suffix = if ($Test) { '-测试' } else { '' }
if ($Test -and $Label) { $suffix += "-$Label" }
$name = "Partita-Setup-$($version.ToString(3))$suffix"
$legacyName = "MyDesktop-Setup-$($version.ToString(3))$suffix"
$iscc = Join-Path $env:LOCALAPPDATA 'Programs\Inno Setup 6\ISCC.exe'
if (-not (Test-Path $iscc)) { $iscc = Join-Path ${env:ProgramFiles(x86)} 'Inno Setup 6\ISCC.exe' }
& $iscc /Q "/DPublishFrom=$staging" "/O$output" "/F$name" (Join-Path $PSScriptRoot 'MyDesktop.iss')
if ($LASTEXITCODE -ne 0) { throw '编译安装包失败' }

$setup = Join-Path $output "$name.exe"
$cert = Get-ChildItem Cert:\CurrentUser\My -CodeSigningCert |
		Where-Object { $_.Subject -eq 'CN=MyDesktop' -and $_.HasPrivateKey -and $_.NotAfter -gt (Get-Date) } |
		Sort-Object NotAfter -Descending |
		Select-Object -First 1
if (-not $cert) { throw '没有找到 CN=MyDesktop 代码签名证书，安装包未签名，自动更新会拒绝它' }
# 自签名证书在本机不受信任，状态会是 UnknownError，签名本身已写入；以读出的签名者为准
Set-AuthenticodeSignature -FilePath $setup -Certificate $cert -HashAlgorithm SHA256 | Out-Null
$files = @($setup)
if ($withLegacy) {
	$legacySetup = Join-Path $output "$legacyName.exe"
	Copy-Item $setup $legacySetup -Force
	$files += $legacySetup
}
# 每份都核对签名者，过渡期的两份内容也必须完全相同
foreach ($file in $files) {
	$signer = (Get-AuthenticodeSignature $file).SignerCertificate
	if (-not $signer -or $signer.Thumbprint -ne $cert.Thumbprint) { throw "安装包签名失败：$file" }
}
$hash = (Get-FileHash $setup -Algorithm SHA256).Hash
if ($withLegacy -and (Get-FileHash $legacySetup -Algorithm SHA256).Hash -ne $hash) { throw "复制出的 $legacyName.exe 和 $name.exe 内容不同" }

if ($Test) {
	Remove-Item $staging -Recurse -Force
}
# 正式包、测试包各只留这一次打的；加了 -Label 的测试包是特意留几个测不同场景，不删别的
if (-not ($Test -and $Label)) {
	Get-ChildItem $output -File | Where-Object { $_.FullName -notin $files } | Remove-Item
}
Write-Host "安装包：$setup"
if ($withLegacy) {
	Write-Host "过渡期（到 $($legacyNameUntil.ToString('yyyy-MM-dd'))）给旧版本自动更新的同一安装包：$legacySetup。发 Release 时两个都要上传"
}
Write-Host "签名证书：$($signer.Subject) $($signer.Thumbprint)"
Write-Host "SHA-256：$hash"
