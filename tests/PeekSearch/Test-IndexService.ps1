# 默认只读预检。明确指定 -Execute 且已经具有管理员权限时，才验证真实的专属服务。
# 不启动格律、搜索窗口或索引客户端，不请求提权，不调用用户已安装的 Everything。
param([switch]$Execute)

$ErrorActionPreference = 'Stop'
$root = (Resolve-Path (Join-Path $PSScriptRoot '..\..')).Path
$archive = Join-Path $root 'artifacts\Everything\1.4.1.1032\Everything-1.4.1.1032.x64.zip'
$archiveHash = '698DF475EC44E638F66F1B6A32D28FEA613CEC78D3B6310E6ABE53431EEB940C'
$programHash = 'F191F756996A14A11E5445FA7103D302EFD510CF2FBF920E6C0C8ED51D512E36'
$instance = 'PartitaSearch'
$serviceName = 'Everything (PartitaSearch)'
$registryPath = 'HKLM:\SYSTEM\CurrentControlSet\Services\Everything (PartitaSearch)'
$elevated = ([Security.Principal.WindowsPrincipal][Security.Principal.WindowsIdentity]::GetCurrent()).IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)
if (![Environment]::Is64BitProcess) { throw '请用 64 位 Windows PowerShell 运行' }
if ($Execute -and !$elevated) { throw '需要管理员授权，当前未执行任何服务操作' }

function Get-IndexCheckServices {
	Get-CimInstance -ClassName Win32_Service -Filter "Name LIKE 'Everything%' OR Name LIKE '%PartitaSearch%'"
}

function Get-ExistingIndexState {
	# 只比较既有服务的身份、启动方式和运行状态。客户端按 PID 与启动时间比较，不读取索引、搜索词和设置。
	$services = @(Get-IndexCheckServices | Where-Object { $_.Name -notlike '*PartitaSearch*' } | Sort-Object Name |
		Select-Object Name, State, ProcessId, StartMode, PathName)
	$clients = @(Get-Process -Name Everything -ErrorAction SilentlyContinue |
		Where-Object { $_.SessionId -gt 0 } | Sort-Object Id | Select-Object Id, SessionId, StartTime)
	[pscustomobject]@{ Services = $services; Clients = $clients } | ConvertTo-Json -Compress -Depth 4
}

function Assert-IndexCheckVacant {
	if ((Test-Path -LiteralPath $registryPath) -or (Get-IndexCheckServices | Where-Object { $_.Name -like '*PartitaSearch*' -or $_.PathName -like '*PartitaSearch*' })) {
		throw '专属服务名已被占用，保留现有服务并停止验证'
	}
	$existing = Get-CimInstance -ClassName Win32_Process -Filter "Name='Everything.exe'" |
		Where-Object { $_.CommandLine -match '(?i)PartitaSearch' }
	if ($existing) { throw '已有格律专属客户端或服务进程，停止验证' }
}

function Assert-IndexCheckBinary([string]$Path) {
	if ((Get-FileHash -LiteralPath $Path -Algorithm SHA256).Hash -ne $programHash) { throw '专属测试程序摘要不符' }
	$signature = Get-AuthenticodeSignature -LiteralPath $Path
	if ($signature.Status -ne 'Valid' -or $signature.SignerCertificate.GetNameInfo('SimpleName',$false) -ne 'voidtools PTY LTD' -or
			(Get-Item -LiteralPath $Path).VersionInfo.FileVersion -ne '1.4.1.1032') { throw '专属测试程序签名或版本不符' }
}

function Invoke-IndexCheckCommand([bool]$Install) {
	# 固定命名实例和目标，只向刚解出的已验签程序发送官方服务管理命令。
	Assert-IndexCheckBinary $exe
	$action = if ($Install) { '-install-service' } else { '-uninstall-service' }
	$p = Start-Process -FilePath $exe -WorkingDirectory $temp -ArgumentList @('-instance', 'PartitaSearch', $action) -WindowStyle Hidden -PassThru
	if (!$p.WaitForExit(30000)) { throw "服务管理进程超时：$action" }
	if ($p.ExitCode -ne 0) { throw "服务管理返回错误：$action $($p.ExitCode)" }
}

function Get-OwnedIndexService {
	# 只认可本次生成的随机目录、确切的程序路径和服务模式，禁止仅凭名称移除服务。
	$prefix = '"' + $exe + '" '
	$matchesPath = @(Get-IndexCheckServices | Where-Object {
		$_.PathName -and $_.PathName.StartsWith($prefix,[StringComparison]::OrdinalIgnoreCase) -and ($_.PathName.Split(' ') -contains '-svc')
	})
	if ($matchesPath.Count -gt 1) { throw '测试目录出现多个服务，不能确定归属' }
	if ($matchesPath.Count -eq 1) {
		if ($matchesPath[0].Name -notlike '*PartitaSearch*') { throw '新服务未使用专属名称，拒绝操作其他服务' }
		return $matchesPath[0]
	}
}

Assert-IndexCheckVacant
$before = Get-ExistingIndexState
Add-Type -AssemblyName System.IO.Compression
Add-Type -AssemblyName System.IO.Compression.FileSystem
$inputFile = [IO.File]::OpenRead($archive)
try {
	if ((Get-FileHash -InputStream $inputFile -Algorithm SHA256).Hash -ne $archiveHash) { throw '官方压缩包摘要不符' }
	$inputFile.Position = 0
	$zip = [IO.Compression.ZipArchive]::new($inputFile,[IO.Compression.ZipArchiveMode]::Read,$true)
	try {
		$entry = $zip.GetEntry('everything.exe')
		$stream = $entry.Open()
		try {
			if ((Get-FileHash -InputStream $stream -Algorithm SHA256).Hash -ne $programHash) { throw '程序摘要不符' }
		}
		finally { $stream.Dispose() }
		if (!$Execute) {
			"PRECHECK OK | elevated=$elevated | archive=1.4.1.1032 | slot=free | no service changes"
			return
		}
		# 只在系统保护的 Program Files 下建立临时目录，禁止将用户可写目录注册为服务。
		$parent = [Environment]::GetFolderPath([Environment+SpecialFolder]::ProgramFiles)
		$temp = Join-Path $parent ('Partita-IndexCheck-' + [guid]::NewGuid().ToString('N'))
		if ((Test-Path -LiteralPath $temp) -or (Get-Item -LiteralPath $parent).LinkType) { throw '临时目录不安全' }
		New-Item -Path $temp -ItemType Directory -ErrorAction Stop | Out-Null
		$exe = Join-Path $temp 'Everything.exe'
		[IO.Compression.ZipFileExtensions]::ExtractToFile($entry, $exe)
	}
	finally { $zip.Dispose() }
}
finally { $inputFile.Dispose() }

$report = [ordered]@{
	Utc = [DateTime]::UtcNow.ToString('o'); Instance = $instance; Name = $null; Installed = $false; Running = $false
	Pid = 0; SessionZero = $false; ImageVerified = $false; ExistingDuring = $false; Removed = $false; ExistingAfter = $false
	Passed = $false; Error = ''; Cleanup = ''
}
$attempted = $false
try {
	Assert-IndexCheckBinary $exe
	Assert-IndexCheckVacant
	$attempted = $true
	Invoke-IndexCheckCommand $true
	$watch = [Diagnostics.Stopwatch]::StartNew()
	do {
		$owned = Get-OwnedIndexService
		if ($owned -and $owned.State -eq 'Running' -and $owned.ProcessId -gt 0) { break }
		Start-Sleep -Milliseconds 200
	} while ($watch.Elapsed.TotalSeconds -lt 15)
	if (!$owned) { throw '未找到属于本次测试的专属服务' }
	$report.Name = $owned.Name
	$report.Installed = $owned.Name -eq $serviceName -and (Test-Path -LiteralPath $registryPath)
	$report.Running = $owned.State -eq 'Running' -and $owned.ProcessId -gt 0
	$report.Pid = $owned.ProcessId
	$report.ExistingDuring = (Get-ExistingIndexState) -ceq $before
	if (!$report.Installed -or !$report.Running) { throw '专属服务名或运行状态不符' }
	$running = Get-Process -Id $owned.ProcessId -ErrorAction Stop
	$report.SessionZero = $running.SessionId -eq 0
	$report.ImageVerified = $running.Path -eq $exe -and (Get-ItemProperty -LiteralPath $registryPath -Name ImagePath).ImagePath -eq $owned.PathName
	if (!$report.ImageVerified -or !$report.SessionZero -or !$report.ExistingDuring) { throw '服务身份或用户已有进程状态不符' }
}
catch { $report.Error = $_.Exception.Message }
finally {
	try {
		if ($attempted) {
			$ours = Get-OwnedIndexService
			if ($ours) {
				Invoke-IndexCheckCommand $false
			}
			$watch = [Diagnostics.Stopwatch]::StartNew()
			do {
				$remaining = @(Get-IndexCheckServices | Where-Object { $_.Name -eq $serviceName -or $_.PathName -like "*$temp*" })
				$stillRunning = Get-Process -Name Everything -ErrorAction SilentlyContinue | Where-Object { $_.Path -eq $exe }
				if (!$remaining -and !$stillRunning -and !(Test-Path -LiteralPath $registryPath)) { $report.Removed = $true; break }
				Start-Sleep -Milliseconds 250
			} while ($watch.Elapsed.TotalSeconds -lt 15)
			if (!$report.Removed) { throw "无法确认已卸载，保留本次目录 $temp" }
		}
		if ((Split-Path $temp -Parent) -eq $parent -and (Split-Path $temp -Leaf) -match '^Partita-IndexCheck-[a-f0-9]{32}$' -and
				!(Get-Item -LiteralPath $temp).LinkType -and (Get-FileHash -LiteralPath $exe).Hash -eq $programHash) {
			Remove-Item -LiteralPath $exe
			[IO.Directory]::Delete($temp, $false)
		}
	}
	catch { $report.Cleanup = $_.Exception.Message }
	$report.ExistingAfter = (Get-ExistingIndexState) -ceq $before
	$report.Passed = $report.Installed -and $report.Running -and $report.ImageVerified -and $report.SessionZero -and
			$report.ExistingDuring -and $report.ExistingAfter -and $report.Removed -and !$report.Error -and !$report.Cleanup
	$result = $report | ConvertTo-Json
	$record = Join-Path $root ('artifacts\Everything\1.4.1.1032\index-service-' + [guid]::NewGuid().ToString('N') + '.json')
	$writer = [IO.File]::Open($record, [IO.FileMode]::CreateNew, [IO.FileAccess]::Write, [IO.FileShare]::None)
	try {
		$bytes = [Text.Encoding]::UTF8.GetBytes($result)
		$writer.Write($bytes, 0, $bytes.Length)
	}
	finally { $writer.Dispose() }
	$result
}
if (!$report.Passed) { throw '快速索引服务验证未通过，检查报告中的 Error 和 Cleanup' }
