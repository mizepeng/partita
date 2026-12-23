#requires -Version 7.4
<#
.SYNOPSIS
	生成赞助版激活码：ECDSA P-256 离线签名，私钥只在发布机上，程序用内置公钥验签（见 src/MyDesktop/Core/SponsorCode.cs）。
.DESCRIPTION
	由开发者本人在自己的终端运行，需要 PowerShell 7（Windows PowerShell 5.1 导不出 PKCS#8）。
	pwsh -NoProfile -File tools/New-SponsorCodes.ps1 -Init
		生成 k1、k2 两对密钥，私钥用口令加密保存（AES-256-CBC，PBKDF2-SHA256 60 万次），打印两行公钥，
		原样填进 src/MyDesktop/Assets/sponsor-keys.txt。已有密钥时拒绝覆盖。
	pwsh -NoProfile -File tools/New-SponsorCodes.ps1 -Batch 1 -Count 1000 [-Key k1] [-Note 爱发电第1批] [-ChunkSize 100]
		用指定密钥生成一批码，序号 1 到 Count；每个码都用公钥验一遍再写文件，写进 codes\b0001-k1.txt（每行一个），
		登记 ledger.csv。批次号已用过时拒绝。-ChunkSize 另外按条数拆成 part 文件，供随机回复分次粘贴。终端不打印码。
	pwsh -NoProfile -File tools/New-SponsorCodes.ps1 -Batch 9000 -Count 1 -Note 商店版老用户
		手动批次（9000 起）可以反复运行：第一次从 1 号开始，以后接着台账里的最后一号往下编，新码追加在同一个码文件末尾。
	pwsh -NoProfile -File tools/New-SponsorCodes.ps1 -PublicKeys
		再次打印公钥和指纹。
	pwsh -NoProfile -File tools/New-SponsorCodes.ps1 -Decode <码>
		不用私钥，显示码的密钥、批次和序号并验签，给出拉黑名单 src/MyDesktop/Assets/sponsor-revoked.txt 里要加的一行。

	批次号：爱发电销售批次从 1 起递增，每个只能生成一次；手动发放的从 9000 起（9000 = 商店版老用户），同一批次可以接着编号。
	开发和测试只用测试密钥和临时目录。
	目录默认 %LOCALAPPDATA%\Programs\PartitaRelease\sponsor\，可用 -Dir 改；目录在 Git 工作区里时拒绝运行，防止私钥和码进仓库。
	私钥、口令和码都不打印、不写日志；-Passphrase 只给自动测试用，平时在提示时输入。
#>
[CmdletBinding(DefaultParameterSetName = 'Usage')]
param(
	[Parameter(Mandatory, ParameterSetName = 'Init')]
	[switch]$Init,
	[Parameter(Mandatory, ParameterSetName = 'Batch')]
	[ValidateRange(1, 65535)]
	[int]$Batch,
	[Parameter(Mandatory, ParameterSetName = 'Batch')]
	[ValidateRange(1, 65535)]
	[int]$Count,
	[Parameter(ParameterSetName = 'Batch')]
	[ValidateSet('k1', 'k2')]
	[string]$Key = 'k1',
	[Parameter(ParameterSetName = 'Batch')]
	[string]$Note = '',
	[Parameter(ParameterSetName = 'Batch')]
	[ValidateRange(1, 65535)]
	[int]$ChunkSize,
	[Parameter(Mandatory, ParameterSetName = 'PublicKeys')]
	[switch]$PublicKeys,
	[Parameter(Mandatory, ParameterSetName = 'Decode')]
	[string]$Decode,
	[string]$Dir = (Join-Path $env:LOCALAPPDATA 'Programs\PartitaRelease\sponsor'),
	[securestring]$Passphrase
)
$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest

# 和程序里的 SponsorCodeVerifier 一致：格式 1，Crockford Base32，112 个符号，显示时加 PARTITA- 前缀、每 8 个一组
$Alphabet = '0123456789ABCDEFGHJKMNPQRSTVWXYZ'
$Prefix = 'PARTITA'
$SymbolCount = 112
$ByteCount = 70
$HeaderLength = 6
$SignaturePrefix = [Text.Encoding]::ASCII.GetBytes("Partita/sponsor-code/v1`n")
$Iterations = 600000
# 从这个批次号起是手动发放的，同一批次可以分多次生成，序号接着往下编
$ManualBatchStart = 9000
$MaxSerial = 65535
# 码文件是纯 ASCII；台账的备注可能有中文，按 UTF-8 追加（表头带 BOM，Excel 直接打开不乱码）
$Utf8 = [Text.UTF8Encoding]::new($false)

function Assert-OutsideGit([string]$Path) {
	$current = $Path
	while ($current) {
		if (Test-Path -LiteralPath (Join-Path $current '.git')) {
			throw "目录 $Path 在 Git 工作区（$current）里，私钥和码不能放进仓库，请用 -Dir 指定仓库外的目录"
		}
		$current = Split-Path -Parent $current
	}
}

function Get-Secret([string]$Prompt, [switch]$Twice) {
	if ($Passphrase) {
		return [Net.NetworkCredential]::new('', $Passphrase).Password
	}
	$first = [Net.NetworkCredential]::new('', (Read-Host -AsSecureString $Prompt)).Password
	if ($Twice) {
		$second = [Net.NetworkCredential]::new('', (Read-Host -AsSecureString '再输入一次')).Password
		if ($first -cne $second) { throw '两次输入的口令不一样' }
	}
	return $first
}

function ConvertTo-Symbols([byte[]]$Data) {
	$builder = [Text.StringBuilder]::new($SymbolCount)
	$buffer = 0
	$bits = 0
	foreach ($value in $Data) {
		$buffer = (($buffer -shl 8) -bor $value) -band 0xFFFF
		$bits += 8
		while ($bits -ge 5) {
			$bits -= 5
			[void]$builder.Append($Alphabet[($buffer -shr $bits) -band 31])
		}
	}
	if ($bits -ne 0) { throw '码的长度不是 5 位的整数倍' }
	return $builder.ToString()
}

function ConvertFrom-Symbols([string]$Symbols) {
	if ($Symbols.Length -ne $SymbolCount) { return $null }
	$data = [byte[]]::new($ByteCount)
	$index = 0
	$buffer = 0
	$bits = 0
	foreach ($symbol in $Symbols.ToCharArray()) {
		$value = $Alphabet.IndexOf($symbol)
		if ($value -lt 0) { return $null }
		$buffer = (($buffer -shl 5) -bor $value) -band 0xFFFF
		$bits += 5
		if ($bits -ge 8) {
			$bits -= 8
			$data[$index++] = ($buffer -shr $bits) -band 0xFF
		}
	}
	return $data
}

function Format-Code([string]$Symbols) {
	$groups = for ($i = 0; $i -lt $Symbols.Length; $i += 8) { $Symbols.Substring($i, 8) }
	return "$Prefix-$($groups -join '-')"
}

function Get-SignedMessage([byte[]]$Data) {
	return [byte[]]($SignaturePrefix + $Data[0..($HeaderLength - 1)])
}

function New-Code([Security.Cryptography.ECDsa]$Signer, [int]$KeyId, [int]$BatchNumber, [int]$Serial) {
	[byte[]]$header = 1, $KeyId, ($BatchNumber -shr 8), ($BatchNumber -band 0xFF), ($Serial -shr 8), ($Serial -band 0xFF)
	$signature = $Signer.SignData([byte[]]($SignaturePrefix + $header), [Security.Cryptography.HashAlgorithmName]::SHA256)
	if ($signature.Length -ne $ByteCount - $HeaderLength) { throw "签名长度 $($signature.Length) 不对" }
	return ConvertTo-Symbols ([byte[]]($header + $signature))
}

function Read-Code([string]$Data) {
	$symbols = ($Data.ToUpperInvariant() -replace '[^0-9A-Z]', '')
	if ($symbols.StartsWith($Prefix)) { $symbols = $symbols.Substring($Prefix.Length) }
	$symbols = $symbols.Replace('O', '0').Replace('I', '1').Replace('L', '1')
	$bytes = ConvertFrom-Symbols $symbols
	if (-not $bytes) { throw "不是完整的激活码：去掉前缀和分隔后应为 $SymbolCount 个有效字符，实际 $($symbols.Length) 个" }
	return $bytes
}

function Test-Code([byte[]]$Data, [hashtable]$Verifiers) {
	$keyId = $Data[1]
	if ($Data[0] -ne 1 -or -not $Verifiers.ContainsKey([int]$keyId)) { return $false }
	$signature = [byte[]]$Data[$HeaderLength..($ByteCount - 1)]
	return $Verifiers[[int]$keyId].VerifyData((Get-SignedMessage $Data), $signature, [Security.Cryptography.HashAlgorithmName]::SHA256)
}

function Get-Fingerprint([byte[]]$PublicKey) {
	return [Convert]::ToHexString([Security.Cryptography.SHA256]::HashData($PublicKey)).Substring(0, 16).ToLowerInvariant()
}

function Read-PublicKeys([string]$File) {
	if (-not (Test-Path -LiteralPath $File)) { throw "找不到公钥文件 $File，请先运行 -Init" }
	$keys = @{}
	foreach ($line in Get-Content -LiteralPath $File) {
		$text = ($line -replace '#.*$', '').Trim()
		if ($text -match '^(\d+)\s+([A-Za-z0-9+/=]+)$') {
			$keys[[int]$Matches[1]] = [Convert]::FromBase64String($Matches[2])
		}
	}
	return $keys
}

function New-Verifiers([hashtable]$PublicKeys) {
	$verifiers = @{}
	foreach ($id in $PublicKeys.Keys) {
		$verifier = [Security.Cryptography.ECDsa]::Create()
		$read = 0
		$verifier.ImportSubjectPublicKeyInfo($PublicKeys[$id], [ref]$read)
		$verifiers[$id] = $verifier
	}
	return $verifiers
}

function Write-AsciiLines([string]$File, [string[]]$Lines, [switch]$Overwrite) {
	$temp = "$File.tmp"
	[IO.File]::WriteAllText($temp, (($Lines -join "`n") + "`n"), $Utf8)
	Move-Item -LiteralPath $temp -Destination $File -Force:$Overwrite
}

function ConvertTo-CsvField([string]$Value) {
	return '"' + $Value.Replace('"', '""') + '"'
}

$Dir = [IO.Path]::GetFullPath($Dir)
Assert-OutsideGit $Dir
$keysDir = Join-Path $Dir 'keys'
$codesDir = Join-Path $Dir 'codes'
$publicFile = Join-Path $keysDir 'public-keys.txt'
$ledger = Join-Path $Dir 'ledger.csv'

switch ($PSCmdlet.ParameterSetName) {
	'Usage' {
		throw '请指定 -Init、-Batch <批次> -Count <数量>、-PublicKeys 或 -Decode <码>，用法见脚本开头'
	}
	'Init' {
		$privateFiles = 1, 2 | ForEach-Object { Join-Path $keysDir "sponsor-k$_.p8" }
		foreach ($file in @($privateFiles) + $publicFile) {
			if (Test-Path -LiteralPath $file) { throw "$file 已存在，不覆盖已有密钥" }
		}
		$secret = Get-Secret '给私钥设一个口令（至少 12 个字符，建议存进密码管理器）' -Twice
		if ($secret.Length -lt 12) { throw '口令至少 12 个字符' }
		New-Item -ItemType Directory -Force -Path $keysDir, $codesDir | Out-Null
		$pbe = [Security.Cryptography.PbeParameters]::new([Security.Cryptography.PbeEncryptionAlgorithm]::Aes256Cbc,
				[Security.Cryptography.HashAlgorithmName]::SHA256, $Iterations)
		$lines = [Collections.Generic.List[string]]::new()
		$lines.Add('# 赞助版激活码公钥（不是机密），两行原样填进 src/MyDesktop/Assets/sponsor-keys.txt')
		foreach ($id in 1, 2) {
			$signer = [Security.Cryptography.ECDsa]::Create([Security.Cryptography.ECCurve+NamedCurves]::nistP256)
			$encrypted = $signer.ExportEncryptedPkcs8PrivateKey($secret, $pbe)
			$publicKey = $signer.ExportSubjectPublicKeyInfo()
			# 先确认用口令读得回来、读回来的是同一把，再落盘
			$check = [Security.Cryptography.ECDsa]::Create()
			$read = 0
			$check.ImportEncryptedPkcs8PrivateKey($secret, $encrypted, [ref]$read)
			if ([Convert]::ToBase64String($check.ExportSubjectPublicKeyInfo()) -ne [Convert]::ToBase64String($publicKey)) { throw '私钥读回校验失败' }
			[IO.File]::WriteAllBytes($privateFiles[$id - 1], $encrypted)
			$lines.Add("$id $([Convert]::ToBase64String($publicKey))  # k$id sha256:$(Get-Fingerprint $publicKey)")
			$signer.Dispose()
			$check.Dispose()
		}
		Write-AsciiLines $publicFile $lines
		if (-not (Test-Path -LiteralPath $ledger)) {
			[IO.File]::WriteAllText($ledger, "batch,key,first,last,count,createdAt,note`n", [Text.UTF8Encoding]::new($true))
		}
		Write-Host "已生成 k1、k2，私钥在 $keysDir（加密保存，请另外备份这个目录和口令）"
		Write-Host '把下面两行发给开发会话，或原样填进 src/MyDesktop/Assets/sponsor-keys.txt：'
		$lines | Select-Object -Skip 1 | ForEach-Object { Write-Host $_ }
	}
	'PublicKeys' {
		$keys = Read-PublicKeys $publicFile
		foreach ($id in $keys.Keys | Sort-Object) {
			Write-Host "$id $([Convert]::ToBase64String($keys[$id]))  # k$id sha256:$(Get-Fingerprint $keys[$id])"
		}
	}
	'Decode' {
		$data = Read-Code $Decode
		$batchNumber = ([int]$data[2] -shl 8) -bor $data[3]
		$serial = ([int]$data[4] -shl 8) -bor $data[5]
		$keys = Read-PublicKeys $publicFile
		$valid = Test-Code $data (New-Verifiers $keys)
		Write-Host "格式 $($data[0])，密钥 k$($data[1])，批次 $batchNumber，第 $serial 号，签名$(if ($valid) { '有效' } else { '无效（不是这里的密钥签的，或者码被改过）' })"
		if ($valid) {
			Write-Host "停用这个码：在 src/MyDesktop/Assets/sponsor-revoked.txt 加一行 $batchNumber/$serial"
		}
	}
	'Batch' {
		$keyId = [int]$Key.Substring(1)
		$privateFile = Join-Path $keysDir "sponsor-k$keyId.p8"
		if (-not (Test-Path -LiteralPath $privateFile)) { throw "找不到私钥 $privateFile，请先运行 -Init" }
		if (-not (Test-Path -LiteralPath $ledger)) { throw "找不到台账 $ledger，请先运行 -Init" }
		$used = @(Import-Csv -LiteralPath $ledger | Where-Object { [int]$_.batch -eq $Batch })
		$manual = $Batch -ge $ManualBatchStart
		if ($used -and -not $manual) { throw "批次 $Batch 已经生成过（$($used[0].key)，$($used[0].createdAt)），换一个批次号" }
		if ($manual -and $ChunkSize) { throw "手动批次（$ManualBatchStart 起）不分段，去掉 -ChunkSize" }
		# 手动批次接着编号：不分密钥，取这一批登记过的最大序号，保证（批次, 序号）不重复
		$first = 1
		foreach ($row in $used) { $first = [Math]::Max($first, [int]$row.last + 1) }
		$last = $first + $Count - 1
		if ($last -gt $MaxSerial) { throw "批次 $Batch 只能编到第 $MaxSerial 号，这次要编到第 $last 号，换一个批次号" }
		$name = 'b{0:D4}-k{1}' -f $Batch, $keyId
		$codeFile = Join-Path $codesDir "$name.txt"
		if (-not $used -and (Test-Path -LiteralPath $codeFile)) { throw "$codeFile 已存在" }
		if (Get-ChildItem -LiteralPath $codesDir -Filter "$name-part*.txt" -ErrorAction SilentlyContinue) { throw "$codesDir 里已有 $name 的分段文件" }
		$keys = Read-PublicKeys $publicFile
		if (-not $keys.ContainsKey($keyId)) { throw "公钥文件里没有 k$keyId" }
		$verifiers = New-Verifiers $keys
		$secret = Get-Secret "输入私钥口令（k$keyId）"
		$signer = [Security.Cryptography.ECDsa]::Create()
		$read = 0
		try { $signer.ImportEncryptedPkcs8PrivateKey($secret, [IO.File]::ReadAllBytes($privateFile), [ref]$read) }
		catch [Security.Cryptography.CryptographicException] { throw '口令不对，或私钥文件损坏' }
		if ([Convert]::ToBase64String($signer.ExportSubjectPublicKeyInfo()) -ne [Convert]::ToBase64String($keys[$keyId])) {
			throw "私钥和公钥文件里的 k$keyId 对不上"
		}
		$codes = [string[]]::new($Count)
		$seen = [Collections.Generic.HashSet[string]]::new()
		for ($serial = $first; $serial -le $last; $serial++) {
			$symbols = New-Code $signer $keyId $Batch $serial
			# 用公钥按程序同样的规则读回来再验一遍，任何一个不过就整批不写
			$data = Read-Code (Format-Code $symbols)
			$readBatch = ([int]$data[2] -shl 8) -bor $data[3]
			$readSerial = ([int]$data[4] -shl 8) -bor $data[5]
			if (-not (Test-Code $data $verifiers) -or $data[1] -ne $keyId -or $readBatch -ne $Batch -or $readSerial -ne $serial) {
				throw "第 $serial 号自检没有通过，整批作废，没有写任何文件"
			}
			if (-not $seen.Add($symbols)) { throw "第 $serial 号和前面的码重复，整批作废" }
			$codes[$serial - $first] = Format-Code $symbols
		}
		$signer.Dispose()
		# 先登记台账再写码文件：台账写不进去（例如正被 Excel 打开）时什么都不留下，不会出现没登记的码，下次也就不会编出重复的序号
		$row = @($Batch, "k$keyId", $first, $last, $Count, (Get-Date).ToUniversalTime().ToString('yyyy-MM-ddTHH:mm:ssZ'), $Note) | ForEach-Object { ConvertTo-CsvField ([string]$_) }
		[IO.File]::AppendAllText($ledger, ($row -join ',') + "`n", $Utf8)
		$existing = @(if (Test-Path -LiteralPath $codeFile) { Get-Content -LiteralPath $codeFile | Where-Object { $_ } })
		Write-AsciiLines $codeFile ($existing + $codes) -Overwrite:($used.Count -gt 0)
		$parts = @()
		if ($ChunkSize -and $ChunkSize -lt $Count) {
			$width = [Math]::Max(2, ([string][Math]::Ceiling($Count / $ChunkSize)).Length)
			for ($start = 0; $start -lt $Count; $start += $ChunkSize) {
				$part = Join-Path $codesDir ("$name-part{0}.txt" -f ([string]($parts.Count + 1)).PadLeft($width, '0'))
				Write-AsciiLines $part $codes[$start..([Math]::Min($start + $ChunkSize, $Count) - 1)]
				$parts += $part
			}
		}
		Write-Host "已生成批次 $Batch（k$keyId）第 $first 到第 $last 号，共 $Count 个，全部自检通过"
		Write-Host "码文件：$codeFile"
		if ($manual) {
			Write-Host "这次的码在文件最后 $Count 行，复制到剪贴板："
			Write-Host "Get-Content -LiteralPath '$codeFile' -Tail $Count | Set-Clipboard"
		}
		foreach ($part in $parts) { Write-Host "分段：$part" }
		Write-Host "台账：$ledger"
	}
}
