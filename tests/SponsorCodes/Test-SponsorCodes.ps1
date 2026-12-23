#requires -Version 7.4
<#
.SYNOPSIS
	赞助版激活码的离线测试，不联网、不接管桌面、不碰真实密钥目录。
.DESCRIPTION
	pwsh -NoProfile -File tests/SponsorCodes/Test-SponsorCodes.ps1
	1. 在 %TEMP% 的新目录里用 tools/New-SponsorCodes.ps1 生成测试密钥、1000 个销售批次的码和 3 个 k2 手动批次的码，检查手动批次接着编号、脚本的拒绝条件和输出。
	2. 编译只含测试入口的 MyDesktop（SponsorCodeChecks），在测试自己的非输入桌面上按中文、英文各跑一遍：
	   验签、容错读码、拉黑名单、激活文件、「关于」页激活卡片的各个状态，以及赞助版卡片（card-* 是各种宽度、主题和缩放下的静止图，card-frame-* 是动效过程，activating-* 是刚激活时的过渡）。截图和结果日志在 artifacts/sponsor-codes。
	   加 -ClipFrames 再把官网演示片段逐帧画到 clip-zh 和 clip-en（30 帧每秒），用 ffmpeg 合成，封面用最后一帧：
	   ffmpeg -framerate 30 -i clip-zh/%04d.png -c:v libx264 -preset slow -crf 14 -x264-params aq-mode=3 -pix_fmt yuv420p -movflags +faststart sponsor.mp4
	3. 无论成败，最后删除临时目录（测试私钥、测试码和测试数据目录都在里面）。
#>
param([switch]$ClipFrames)
$ErrorActionPreference = 'Stop'
$root = (Resolve-Path (Join-Path $PSScriptRoot '..\..')).Path
$output = Join-Path $root 'artifacts\sponsor-codes'
$build = Join-Path $output 'harness'
$work = Join-Path ([IO.Path]::GetTempPath()) "partita-sponsor-test-$([guid]::NewGuid().ToString('N'))"
$script = Join-Path $root 'tools\New-SponsorCodes.ps1'
# 只用于这次测试的临时口令和临时密钥，测试结束随目录一起删除
$passphrase = ConvertTo-SecureString "test-only-$([guid]::NewGuid().ToString('N'))" -AsPlainText -Force

function Assert-Condition($Value, [string]$Message) {
	if (-not $Value) { throw "脚本检查失败：$Message" }
}

function Invoke-Codes([hashtable]$Arguments) {
	$text = & $script @Arguments -Dir $work *>&1 | ForEach-Object { "$_" }
	# 终端输出里不能出现码（码都以 PARTITA-04 开头）
	Assert-Condition (-not ($text -match 'PARTITA-04')) "输出里出现了码：$($Arguments.Keys -join ',')"
	return $text
}

function Assert-Refused([hashtable]$Arguments, [string]$Expected) {
	$refused = $false
	try { Invoke-Codes $Arguments | Out-Null }
	catch {
		if ($_.Exception.Message -notlike "*$Expected*") { throw }
		$refused = $true
	}
	Assert-Condition $refused "应拒绝：$Expected"
}

try {
	New-Item -ItemType Directory -Path $work | Out-Null
	New-Item -ItemType Directory -Force -Path $output | Out-Null
	Get-ChildItem -LiteralPath $output -File | Remove-Item
	Get-ChildItem -LiteralPath $output -Directory -Filter 'clip-*' | Remove-Item -Recurse

	$init = Invoke-Codes @{ Init = $true; Passphrase = $passphrase }
	Assert-Condition (@($init | Where-Object { $_ -match '^[12] [A-Za-z0-9+/=]{124}  # k[12] sha256:[0-9a-f]{16}$' }).Count -eq 2) 'Init 打印两行公钥'
	Invoke-Codes @{ Batch = 1; Count = 1000; ChunkSize = 100; Note = '测试销售批次'; Passphrase = $passphrase } | Out-Null
	Invoke-Codes @{ Batch = 9000; Count = 3; Key = 'k2'; Note = '测试手动批次'; Passphrase = $passphrase } | Out-Null
	$codes = Get-Content -LiteralPath (Join-Path $work 'codes\b0001-k1.txt')
	$parts = @(Get-ChildItem -LiteralPath (Join-Path $work 'codes') -Filter 'b0001-k1-part*.txt' | Sort-Object Name)
	Assert-Condition ($codes.Count -eq 1000 -and $parts.Count -eq 10) "码文件 $($codes.Count) 行，分段 $($parts.Count) 个"
	Assert-Condition ((($parts | ForEach-Object { Get-Content -LiteralPath $_.FullName }) -join "`n") -eq ($codes -join "`n")) '分段合起来和整批一致'
	$bytes = [IO.File]::ReadAllBytes((Join-Path $work 'codes\b0001-k1.txt'))
	Assert-Condition (-not ($bytes -contains 13) -and $bytes[-1] -eq 10 -and -not ($bytes | Where-Object { $_ -gt 127 })) '码文件是 ASCII、LF、末尾换行'
	$ledger = @(Import-Csv -LiteralPath (Join-Path $work 'ledger.csv'))
	Assert-Condition ($ledger.Count -eq 2 -and $ledger[0].batch -eq '1' -and $ledger[0].count -eq '1000' -and $ledger[1].key -eq 'k2' -and $ledger[1].note -eq '测试手动批次') '台账两行'

	Assert-Refused @{ Batch = 1; Count = 5; Passphrase = $passphrase } '已经生成过'

	# 手动批次接着编号：换密钥也不重号，新码追加在码文件末尾，台账每次一行
	$manualFile = Join-Path $work 'codes\b9000-k1.txt'
	Invoke-Codes @{ Batch = 9000; Count = 1; Note = '测试接着编号'; Passphrase = $passphrase } | Out-Null
	$firstManual = @(Get-Content -LiteralPath $manualFile)
	$appended = Invoke-Codes @{ Batch = 9000; Count = 2; Note = '测试接着编号'; Passphrase = $passphrase }
	$manual = @(Get-Content -LiteralPath $manualFile)
	Assert-Condition (($appended -join "`n") -match '第 5 到第 6 号，共 2 个' -and ($appended -join "`n") -match '-Tail 2 \| Set-Clipboard') '接着编号的输出'
	Assert-Condition ($firstManual.Count -eq 1 -and $manual.Count -eq 3 -and $manual[0] -ceq $firstManual[0]) '新码追加在末尾，旧码不变'
	foreach ($i in 0..2) {
		Assert-Condition ((Invoke-Codes @{ Decode = $manual[$i] }) -join "`n" -match "密钥 k1，批次 9000，第 $($i + 4) 号，签名有效") "手动批次第 $($i + 4) 号"
	}
	$ledgerFile = Join-Path $work 'ledger.csv'
	$ranges = @(Import-Csv -LiteralPath $ledgerFile | Where-Object batch -EQ '9000' | ForEach-Object { "$($_.key):$($_.first)-$($_.last)/$($_.count)" }) -join ' '
	Assert-Condition ($ranges -eq 'k2:1-3/3 k1:4-4/1 k1:5-6/2') "手动批次的台账：$ranges"
	Assert-Refused @{ Batch = 9000; Count = 65535; Passphrase = $passphrase } '只能编到第 65535 号'
	Assert-Refused @{ Batch = 9000; Count = 2; ChunkSize = 1; Passphrase = $passphrase } '不分段'
	# 台账被别的程序占着写不进去时，码文件不能变
	$lock = [IO.File]::Open($ledgerFile, [IO.FileMode]::Open, [IO.FileAccess]::Read, [IO.FileShare]::Read)
	try { Assert-Refused @{ Batch = 9000; Count = 1; Passphrase = $passphrase } 'ledger.csv' }
	finally { $lock.Dispose() }
	Assert-Condition ((Get-Content -LiteralPath $manualFile -Raw) -ceq (($manual -join "`n") + "`n")) '台账写不进去时码文件不变'
	# 发出去的码从文件里删掉后，照样按台账接着编
	Clear-Content -LiteralPath $manualFile
	Invoke-Codes @{ Batch = 9000; Count = 1; Passphrase = $passphrase } | Out-Null
	$afterClear = @(Get-Content -LiteralPath $manualFile)
	Assert-Condition ($afterClear.Count -eq 1 -and (Invoke-Codes @{ Decode = $afterClear[0] }) -join "`n" -match '批次 9000，第 7 号，签名有效') '清空码文件后接着编号'
	Assert-Refused @{ Batch = 2; Count = 5; Passphrase = (ConvertTo-SecureString 'wrong-passphrase-0' -AsPlainText -Force) } '口令不对'
	Assert-Refused @{ Init = $true; Passphrase = $passphrase } '不覆盖已有密钥'
	$refused = $false
	try { & $script -Init -Dir (Join-Path $root 'artifacts\sponsor-in-repo') -Passphrase $passphrase *>&1 | Out-Null } catch { $refused = $_.Exception.Message -like '*Git 工作区*' }
	Assert-Condition ($refused -and -not (Test-Path -LiteralPath (Join-Path $root 'artifacts\sponsor-in-repo'))) '拒绝仓库里的目录，也不创建它'
	Assert-Condition (-not (Test-Path -LiteralPath (Join-Path $work 'codes\b0002-k1.txt'))) '口令错误时没有写码文件'
	$decoded = Invoke-Codes @{ Decode = $codes[255].ToLowerInvariant().Replace('-', ' ') }
	Assert-Condition (($decoded -join "`n") -match '密钥 k1，批次 1，第 256 号，签名有效' -and ($decoded -join "`n") -match '加一行 1/256') 'Decode 读出批次和序号'
	$tampered = $codes[0].Substring(0, 40) + $(if ($codes[0][40] -eq 'A') { 'B' } else { 'A' }) + $codes[0].Substring(41)
	Assert-Condition ((Invoke-Codes @{ Decode = $tampered }) -join "`n" -match '签名无效') 'Decode 发现篡改'
	Write-Host '生成脚本检查通过'

	# 「支持作者」的几个入口都走 Sponsor.OpenPage，商品网址在源码里只写一次，也不再经过官网
	$sources = Get-ChildItem -LiteralPath (Join-Path $root 'src\MyDesktop') -Recurse -File -Include *.cs, *.xaml | Where-Object FullName -NotMatch '\\(obj|bin)\\'
	$urls = @($sources | Select-String -SimpleMatch 'ifdian.net', 'afdian.', '#sponsor')
	Assert-Condition ($urls.Count -eq 1 -and $urls[0].Path -like '*\Core\Sponsor.cs') "赞助网址应只写在 Core/Sponsor.cs：$($urls -join '; ')"
	$entries = @($sources | Select-String -SimpleMatch 'Sponsor.OpenPage')
	Assert-Condition (($entries | Where-Object Line -Match 'menu\.Add\(L\.SupportAuthorMenu, Sponsor\.OpenPage\)').Count -eq 1) '托盘菜单的「支持作者」打开商品页'
	Assert-Condition (($entries | Where-Object Line -Match 'void (SupportAuthor|BuySponsor)_Click\(.*=> Sponsor\.OpenPage\(\)').Count -eq 2) '导航栏的「支持作者」和激活卡片的「购买赞助版」打开商品页'
	Write-Host "赞助入口检查通过：$($entries.Count) 个入口共用一个网址"

	$targets = Join-Path $PSScriptRoot 'Harness.targets'
	$project = Join-Path $root 'src\MyDesktop\MyDesktop.csproj'
	dotnet build $project -c Release "-p:CustomAfterMicrosoftCommonTargets=$targets" "-p:StartupObject=MyDesktop.Tests.SponsorCodeChecks" `
			"-p:OutDir=$build\" "-p:IntermediateOutputPath=$build\obj\" -p:NuGetAudit=false -v:q --nologo
	if ($LASTEXITCODE) { throw '赞助版测试编译失败' }
	foreach ($lang in 'zh', 'en') {
		$process = Start-Process -FilePath (Join-Path $build 'MyDesktop.exe') -ArgumentList @("`"$work`"", $lang, "`"$output`"", $(if ($ClipFrames) { 'clip' } else { 'checks' })) `
				-WorkingDirectory $build -WindowStyle Hidden -PassThru
		if (-not $process.WaitForExit(300000)) { $process.Kill(); throw "赞助版测试超时 $lang" }
		$report = Join-Path $output "result-$lang.log"
		if (Test-Path -LiteralPath $report) { Get-Content -LiteralPath $report -Encoding UTF8 }
		if ($process.ExitCode -ne 0) { throw "赞助版测试失败 $lang ($($process.ExitCode))" }
	}
	Write-Host "截图：$output"
}
finally {
	if (Test-Path -LiteralPath $work) { Remove-Item -LiteralPath $work -Recurse -Force }
	if (Test-Path -LiteralPath $work) { Write-Warning "临时目录没删掉，请手动删除：$work" } else { Write-Host '已删除临时目录（测试密钥和测试码）' }
}
