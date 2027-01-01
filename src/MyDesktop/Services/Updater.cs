using System.Diagnostics;
using System.Net;
using System.Net.Http;
using System.Reflection;
using System.Runtime.InteropServices;
using System.Security.Cryptography;
using System.Security.Cryptography.X509Certificates;
using System.Text;
using System.Text.Json;
using System.Windows.Threading;
using MyDesktop.Core;
using MyDesktop.Views;

namespace MyDesktop.Services;

/// <summary>
/// 更新的状态，设置「关于」页按它显示。
/// </summary>
internal enum UpdateStatus
{
	/// <summary>
	/// 没在检查：显示上次检查的时间（跳过某个版本后另有提示）。
	/// </summary>
	Idle,
	/// <summary>
	/// 手动检查中（后台的自动检查不显示这个状态）。
	/// </summary>
	Checking,
	UpToDate,
	/// <summary>
	/// 有新版本，等用户点「立即更新」或「跳过此版本」。
	/// </summary>
	Available,
	Downloading,
	/// <summary>
	/// 下载完了，正在核对签名。
	/// </summary>
	Verifying,
	/// <summary>
	/// 已启动安装程序（或正在等系统的管理员确认），安装程序会让本程序退出。
	/// </summary>
	Installing,
	/// <summary>
	/// 检查、下载、校验或启动安装失败；Latest 不为空时是下载这一版时失败的，可以再点「立即更新」重试。
	/// </summary>
	Failed,
}

/// <summary>
/// 自动更新：优先从 OSS 读取签名清单和下载在线安装包，失败后用 GitHub，校验后静默安装。
/// 安装程序会先让正在运行的本程序正常退出，装完再以原来的用户身份重新启动它（安装包参数 /autoupdate=1）。
/// 启动约 1 分钟后检查一次，之后每天一次；也可以在托盘菜单和设置里手动检查。
/// 不弹对话框：随程序一直存活，维护检查和下载的状态（Status 等），设置「关于」页订阅 StateChanged 显示；关掉设置窗口只是退订，下载照常进行。
/// 自动检查发现新版本时只在通知区提示，点通知和托盘「检查更新…」都是打开「关于」页并手动检查一次。
/// </summary>
internal sealed class Updater
{
	/// <summary>
	/// GitHub 仓库。2026-12 由 mizepeng/my-desktop 改名而来，旧地址 GitHub 会自动跳转。
	/// </summary>
	internal const string Repo = "mizepeng/partita";
	const string LatestReleaseApi = $"https://api.github.com/repos/{Repo}/releases/latest";
	const string ReleasesApi = $"https://api.github.com/repos/{Repo}/releases?per_page=30";
	const string ReleasesPage = $"https://github.com/{Repo}/releases/latest";
	const string TagPageBase = $"https://github.com/{Repo}/releases/tag/";
	/// <summary>
	/// 发行版页面跳转后的地址里标签前的一段。只认这一段、不认仓库名：
	/// 1.16.3 及以前的版本写死了 /mizepeng/my-desktop/releases/tag/，仓库改名后跳转到新名字就对不上，只能退回 GitHub 接口。
	/// </summary>
	const string TagPathMarker = "/releases/tag/";
	const string DownloadBase = $"https://github.com/{Repo}/releases/download/";
	const string ChangelogAtTag = $"https://raw.githubusercontent.com/{Repo}/{{0}}/docs/CHANGELOG.md";
	/// <summary>
	/// 安装包文件名的前缀，按优先顺序找。1.17.0 及以前的版本只有 MyDesktop-Setup-；之后的版本叫 Partita-Setup-。
	/// 之后曾每版另发一份内容相同的 MyDesktop-Setup- 给只认这个名字的旧版本自动更新，2026-12-18 起停发。
	/// 保留旧前缀，读 1.17.0 及以前的发行版时仍要用到。
	/// </summary>
	static readonly string[] InstallerPrefixes = ["Partita-Setup-", "MyDesktop-Setup-"];
	const int CERT_E_UNTRUSTEDROOT = unchecked((int)0x800B0109);

	static readonly TimeSpan StartupDelay = TimeSpan.FromMinutes(1);
	static readonly TimeSpan CheckInterval = TimeSpan.FromDays(1);
	internal static readonly HttpClient Http = CreateClient();

	/// <summary>
	/// 发行版安装包与 OSS 清单共用的签名证书，取自随程序嵌入的 installer/MyDesktop.cer。
	/// </summary>
	internal static readonly X509Certificate2 Publisher = LoadPublisher();
	internal static readonly string? MirrorBase = typeof(Updater).Assembly.GetCustomAttributes<AssemblyMetadataAttribute>()
			.FirstOrDefault(attribute => attribute.Key == "PartitaDownloadBase")?.Value;
	const int MaxManifestBytes = 512 * 1024;
	/// <summary>
	/// 没有发布记录可以对照大小时，安装包最多这么大。
	/// </summary>
	internal const long MaxInstallerBytes = 200L * 1024 * 1024;

	/// <summary>
	/// 下载的安装包放在临时目录的这个文件夹里。
	/// </summary>
	static string DownloadFolder => Path.Combine(Path.GetTempPath(), "MyDesktop-Update");

	readonly FenceManager _manager;
	readonly DispatcherTimer _timer;
	// 正在进行的手动、自动检查：连点手动检查合并成一次，手动检查遇到后台检查时等它结束再按手动的策略查一次
	Task _manualCheck = Task.CompletedTask;
	Task _autoCheck = Task.CompletedTask;
	// 显示着的新版本是不是手动检查得到的：后台检查的结果在点「立即更新」时先按手动策略重查一次再下载
	bool _releaseFromManual;
	CancellationTokenSource? _downloadCancel;

	/// <summary>
	/// 一个发行版。Notes 为 null 表示这次取不到发行说明（更新日志和 GitHub 接口都没读到），不同于发行说明本身为空；
	/// 英文界面有意不取发行说明（见 ShowsNotes），Notes 为空字符串。
	/// </summary>
	public sealed record Release(Version Version, string Tag, string? Notes, string AssetName, string AssetUrl, long AssetSize, string? Sha256 = null, string? BackupUrl = null)
	{
		public string PageUrl => $"{TagPageBase}{Tag}";
	}

	public Updater(FenceManager manager)
	{
		_manager = manager;
		_timer = new DispatcherTimer { Interval = StartupDelay };
		_timer.Tick += (_, _) =>
		{
			// 每次启动 1 分钟后都检查一次；之后每小时看一次距上次检查是否已满一天
			bool startup = _timer.Interval == StartupDelay;
			_timer.Interval = TimeSpan.FromHours(1);
			if (startup && !IsBusy)
			{
				CleanDownloads();
			}
			var last = _manager.Settings.LastUpdateCheck;
			if (_manager.Settings.AutoCheckUpdates && (startup || last == null || DateTime.Now - last.Value >= CheckInterval))
			{
				_ = CheckAsync(false);
			}
		};
	}

	/// <summary>
	/// 当前程序的版本（主、次、修订三段）。
	/// </summary>
	public static Version CurrentVersion => Normalize(typeof(App).Assembly.GetName().Version ?? new Version(0, 0, 0));

	/// <summary>
	/// 是否取、显示发行说明：发行说明和更新日志只有中文，英文界面不为它们额外请求，「关于」页只给「Release notes (Chinese)」按钮打开发行版页面。
	/// </summary>
	public static bool ShowsNotes => L.Current == UiLanguage.Chinese;

	public UpdateStatus Status { get; private set; }

	/// <summary>
	/// 发现的新版本（Available、Downloading、Verifying、Installing，以及下载这一版时失败的 Failed）；其余为 null。
	/// </summary>
	public Release? Latest { get; private set; }

	/// <summary>
	/// 下载进度，0～1。
	/// </summary>
	public double Progress { get; private set; }

	/// <summary>
	/// Failed 时是失败的原因，其余状态下是附带的一句提示（已跳过某版本、已取消下载等），没有时为 null。
	/// </summary>
	public string? Message { get; private set; }

	/// <summary>
	/// 状态变了（在界面线程上发出）。
	/// </summary>
	public event Action? StateChanged;

	/// <summary>
	/// 正在下载、校验或启动安装：这期间不再检查，以免盖掉进度，也不能换成 Rust 版。
	/// </summary>
	public bool IsInstalling => Status is UpdateStatus.Downloading or UpdateStatus.Verifying or UpdateStatus.Installing;

	bool IsBusy => IsInstalling || !_manualCheck.IsCompleted || !_autoCheck.IsCompleted;

	public void Start() => _timer.Start();

	public void Stop() => _timer.Stop();

	void SetState(UpdateStatus status, Release? latest, string? message = null)
	{
		Status = status;
		Latest = latest;
		Message = message;
		StateChanged?.Invoke();
	}

	/// <summary>
	/// 检查新版本。手动检查在「关于」页显示检查中、已是最新、失败或发现新版本，正在检查时再点合并成一次；
	/// 自动检查不显示过程，只在有新版本、且没被跳过时在通知区提示。正在下载、安装时都不检查。
	/// </summary>
	public Task CheckAsync(bool manual)
	{
		if (IsInstalling)
		{
			return Task.CompletedTask;
		}
		if (manual)
		{
			if (_manualCheck.IsCompleted)
			{
				_manualCheck = CheckManuallyAsync();
			}
			return _manualCheck;
		}
		if (!_manualCheck.IsCompleted || !_autoCheck.IsCompleted)
		{
			return Task.CompletedTask;
		}
		_autoCheck = CheckInBackgroundAsync();
		return _autoCheck;
	}

	async Task CheckManuallyAsync()
	{
		SetState(UpdateStatus.Checking, null);
		// 后台检查还没结束时等它结束，再按手动的策略实际查一次：自动检查不为「页面跳转可能滞后」多问接口
		await _autoCheck;
		Release? release;
		try
		{
			release = await FetchLatestAsync(Http, MirrorBase, true);
		}
		catch (Exception ex)
		{
			Log.Warn("检查更新失败", ex);
			Fail(L.UpdateCheckFailed(ex.Message), null);
			return;
		}
		RecordCheck();
		if (release == null || release.Version <= CurrentVersion)
		{
			Log.Info($"手动检查更新：已是最新版本 {CurrentVersion.ToString(3)}");
			SetState(UpdateStatus.UpToDate, null);
			return;
		}
		// 手动检查不管是否跳过过这个版本
		Log.Info($"手动检查更新：发现新版本 {release.Tag}");
		_releaseFromManual = true;
		SetState(UpdateStatus.Available, release);
	}

	async Task CheckInBackgroundAsync()
	{
		Release? release;
		try
		{
			release = await FetchLatestAsync(Http, MirrorBase, false);
		}
		catch (Exception ex)
		{
			Log.Warn("自动检查更新失败", ex);
			return;
		}
		RecordCheck();
		if (release == null || release.Version <= CurrentVersion || string.Equals(release.Tag, _manager.Settings.SkippedVersion, StringComparison.OrdinalIgnoreCase))
		{
			// 「关于」页空闲时显示的上次检查时间变了
			if (Status == UpdateStatus.Idle)
			{
				StateChanged?.Invoke();
			}
			return;
		}
		Log.Info($"自动检查更新：发现新版本 {release.Tag}");
		// 用户正在看手动检查的结果、或正在下载时（等后台检查期间开始的），不拿后台结果盖掉
		if (Status is UpdateStatus.Idle or UpdateStatus.UpToDate or UpdateStatus.Failed)
		{
			_releaseFromManual = false;
			SetState(UpdateStatus.Available, release);
		}
		// 点通知时打开「关于」页重新检查一次，不用这次的结果：通知可能隔了很久才点，这期间接口限流多半已经恢复、也可能又发了新版本
		_manager.ShowNotification(L.UpdateNotificationTitle(release.Version.ToString(3)), L.UpdateNotificationBody(CurrentVersion.ToString(3)), _manager.ShowUpdateInSettings);
	}

	void RecordCheck()
	{
		_manager.Settings.LastUpdateCheck = DateTime.Now;
		_manager.SaveSoon();
	}

	/// <summary>
	/// 失败：设置窗口关着时（比如下载期间关掉了）另在通知区提示，点开进「关于」页看原因、重试。
	/// </summary>
	void Fail(string reason, Release? release)
	{
		SetState(UpdateStatus.Failed, release, reason);
		if (!_manager.IsSettingsOpen)
		{
			_manager.ShowNotification(L.UpdateFailedTitle, L.UpdateFailedBody(reason), () => _manager.ShowSettingsPage(SettingsPage.About));
		}
	}

	/// <summary>
	/// 「立即更新」：显示的是后台检查的结果时，先按手动策略重查，同一版本才下载；查到更新的版本就换成它的说明，等用户再点一次。
	/// </summary>
	public async Task InstallAsync()
	{
		if (Latest is not Release release || Status is not (UpdateStatus.Available or UpdateStatus.Failed) || _manager.EditionSwitch.IsBusy)
		{
			return;
		}
		if (!_releaseFromManual)
		{
			await CheckAsync(true);
			if (Status != UpdateStatus.Available || Latest is not Release checkedRelease || checkedRelease.Version != release.Version)
			{
				return;
			}
			release = checkedRelease;
		}
		await DownloadAndInstallAsync(release);
	}

	/// <summary>
	/// 「跳过此版本」：自动检查不再提示这个版本，回到空闲。
	/// </summary>
	public void Skip()
	{
		if (Latest is not Release release || Status is not (UpdateStatus.Available or UpdateStatus.Failed))
		{
			return;
		}
		_manager.Settings.SkippedVersion = release.Tag;
		_manager.SaveSoon();
		Log.Info($"跳过版本 {release.Tag}");
		SetState(UpdateStatus.Idle, null, L.UpdateSkipped(release.Tag));
	}

	/// <summary>
	/// 「取消」：只有点它才停止下载（关掉设置窗口不停）。
	/// </summary>
	public void CancelDownload() => _downloadCancel?.Cancel();

	public static void OpenReleasesPage() => OpenPage(ReleasesPage);

	public static void OpenPage(Release release) => OpenPage(release.PageUrl);

	/// <summary>
	/// 两种检查共用 OSS 优先策略。清单不可用时，保留 GitHub 页面、接口和手动复核这三条原有路径。
	/// </summary>
	static async Task<Release?> FetchLatestAsync(HttpClient http, string? mirrorBase, bool manual)
	{
		if (!string.IsNullOrEmpty(mirrorBase))
		{
			try
			{
				return await FetchMirrorAsync(http, mirrorBase);
			}
			catch (Exception ex) when (ex is HttpRequestException or OperationCanceledException or IOException or InvalidDataException
					or JsonException or FormatException or InvalidOperationException or KeyNotFoundException or CryptographicException)
			{
				Log.Warn("OSS 更新清单不可用，改用 GitHub", ex);
			}
		}
		return await FetchGitHubAsync(http, manual);
	}

	static async Task<Release> FetchMirrorAsync(HttpClient http, string mirrorBase)
	{
		using var timeout = new CancellationTokenSource(TimeSpan.FromSeconds(6));
		using var request = new HttpRequestMessage(HttpMethod.Get, $"{mirrorBase}/releases/latest.json");
		request.Headers.CacheControl = new() { NoCache = true };
		request.Headers.Accept.ParseAdd("application/json");
		using var response = await http.SendAsync(request, HttpCompletionOption.ResponseHeadersRead, timeout.Token);
		response.EnsureSuccessStatusCode();
		await response.Content.LoadIntoBufferAsync(MaxManifestBytes, timeout.Token);
		using var json = JsonDocument.Parse(await response.Content.ReadAsByteArrayAsync(timeout.Token));
		var root = json.RootElement;
		var number = root.GetProperty("version").GetString();
		var size = root.GetProperty("size").GetInt64();
		var hash = root.GetProperty("sha256").GetString();
		var changes = root.GetProperty("changelog").GetString();
		var signature = Convert.FromBase64String(root.GetProperty("signature").GetString() ?? string.Empty);
		if (Editions.ParseNumber(number) is not { } version || Editions.Of(version) != Editions.Mine || version < CurrentVersion
				|| size <= 0 || hash is not { Length: 64 } || !hash.All(Uri.IsHexDigit) || string.IsNullOrWhiteSpace(changes))
		{
			throw new InvalidDataException("OSS 清单字段无效、不是经典版或版本低于当前版本");
		}
		// 签名字段顺序和换行与发布脚本一致，不依赖 JSON 的排版或属性顺序。清单不能指定下载域名和文件路径。
		var payload = FormattableString.Invariant($"Partita/updates/v1\n{number}\n{size}\n{hash}\n{changes}");
		using var rsa = Publisher.GetRSAPublicKey();
		if (rsa == null || !rsa.VerifyData(Encoding.UTF8.GetBytes(payload), signature, HashAlgorithmName.SHA256, RSASignaturePadding.Pkcs1))
		{
			throw new InvalidDataException("OSS 清单签名无效");
		}
		var tag = $"v{number}";
		var name = $"Partita-Setup-{number}.exe";
		var notes = ShowsNotes && version > CurrentVersion ? NotesFromChangelog(changes, tag, version) : string.Empty;
		if (notes == null)
		{
			throw new InvalidDataException("OSS 清单没有本版更新日志");
		}
		Log.Info($"从 OSS 取到最新版本 {tag}，在线安装包 {name}");
		return new Release(version, tag, notes, name, $"{mirrorBase}/releases/{number}/{name}", size, hash, $"{DownloadBase}{tag}/{name}");
	}

	/// <summary>
	/// GitHub 先走发行版页面加更新日志，失败时退回接口。手动检查时页面版本可能滞后，再向接口核对。
	/// </summary>
	static async Task<Release?> FetchGitHubAsync(HttpClient http, bool manual)
	{
		Release page;
		try
		{
			page = await FetchLatestFromPageAsync(http);
		}
		catch (Exception ex) when (ex is HttpRequestException or TaskCanceledException or InvalidOperationException)
		{
			Log.Warn("从发行版页面取最新版本失败，改用 GitHub 接口", ex);
			return await FetchLatestFromApiAsync(http);
		}
		bool pageMayLag = manual && page.Version <= CurrentVersion;
		if (page.Notes != null && !pageMayLag)
		{
			return page;
		}
		try
		{
			var api = await FetchLatestFromApiAsync(http);
			if (api != null && api.Version >= page.Version)
			{
				if (api.Version > page.Version)
				{
					Log.Info($"GitHub 接口给出的最新版本 {api.Tag} 比发行版页面（{page.Tag}）新，页面的跳转还没更新，以接口为准");
				}
				return api;
			}
			Log.Warn($"GitHub 接口给出的最新版本（{api?.Tag ?? "无"}）比发行版页面（{page.Tag}）旧，以页面为准");
		}
		catch (Exception ex) when (ex is HttpRequestException or TaskCanceledException or InvalidOperationException or JsonException or KeyNotFoundException)
		{
			Log.Warn("向 GitHub 接口核对最新版本、补取发行说明失败，以发行版页面为准", ex);
		}
		return page;
	}

	/// <summary>
	/// 备用路径：GitHub 接口 api.github.com，匿名时同一 IP 每小时只有 60 次，公司网、校园网等共用出口的用户容易碰到限流，限流时抛异常。
	/// </summary>
	static async Task<Release?> FetchLatestFromApiAsync(HttpClient http)
	{
		using var response = await http.GetAsync(LatestReleaseApi);
		if (IsRateLimited(response))
		{
			throw new InvalidOperationException(L.GitHubRateLimited(DescribeRateLimit(response)));
		}
		response.EnsureSuccessStatusCode();
		using var json = JsonDocument.Parse(await response.Content.ReadAsStringAsync());
		var root = json.RootElement;
		var tag = root.GetProperty("tag_name").GetString() ?? string.Empty;
		// Rust 版的发行版不会是 latest，万一是也不能当成经典版的更新
		if (!Version.TryParse(tag.TrimStart('v', 'V'), out var version) || Editions.Of(version) != Editions.Mine)
		{
			Log.Warn($"GitHub 最新的发行版 {tag} 不是经典版，不当成更新");
			return null;
		}
		var assets = root.GetProperty("assets").EnumerateArray().ToList();
		// 按 InstallerPrefixes 的顺序找：有新名字的安装包就取它，没有时取旧名字的
		foreach (var prefix in InstallerPrefixes)
		{
			foreach (var asset in assets)
			{
				var name = asset.GetProperty("name").GetString() ?? string.Empty;
				if (name.Equals($"{prefix}{Normalize(version).ToString(3)}.exe", StringComparison.OrdinalIgnoreCase))
				{
					var notes = ShowsNotes && root.TryGetProperty("body", out var body) ? FormatNotes(body.GetString() ?? string.Empty) : string.Empty;
					if (ShowsNotes && Normalize(version) > CurrentVersion)
					{
						notes = await NotesSinceAsync(http, Normalize(version), notes);
					}
					Log.Info($"从 GitHub 接口取到最新版本 {tag}，安装包 {name}");
					var digest = asset.TryGetProperty("digest", out var value) ? value.GetString() : null;
					var hash = digest?.StartsWith("sha256:", StringComparison.OrdinalIgnoreCase) == true ? digest[7..] : null;
					return new Release(Normalize(version), tag, notes, name, asset.GetProperty("browser_download_url").GetString() ?? string.Empty,
							asset.GetProperty("size").GetInt64(), hash);
				}
			}
		}
		return null;
	}

	/// <summary>
	/// 主路径：不走 api.github.com，没有匿名接口每小时 60 次的限制。
	/// 版本号取自发行版页面 /releases/latest 跳转到的 /releases/tag/vX.Y.Z，安装包地址按发布时的固定命名（Build-Installer.ps1 输出的 Partita-Setup-X.Y.Z.exe，
	/// 之前的版本只有 MyDesktop-Setup-X.Y.Z.exe）拼出来，按 InstallerPrefixes 的顺序用 HEAD 请求确认安装包存在并取得大小。
	/// 发行说明读该标签下的 docs/CHANGELOG.md（见 NotesFromChangelogAsync），取不到时 Notes 为 null；
	/// 下载后照常核对签名证书。版本号或安装包对不上时抛异常，由 FetchGitHubAsync 退回 GitHub 接口。
	/// </summary>
	static async Task<Release> FetchLatestFromPageAsync(HttpClient http)
	{
		using var pageRequest = new HttpRequestMessage(HttpMethod.Head, ReleasesPage);
		using var page = await http.SendAsync(pageRequest);
		page.EnsureSuccessStatusCode();
		// HttpClient 自动跟随跳转，RequestUri 是最终到达的地址
		var final = page.RequestMessage?.RequestUri;
		var path = final?.AbsolutePath ?? string.Empty;
		var marker = path.IndexOf(TagPathMarker, StringComparison.OrdinalIgnoreCase);
		var tag = marker >= 0 ? Uri.UnescapeDataString(path[(marker + TagPathMarker.Length)..]) : string.Empty;
		if (!Version.TryParse(tag.TrimStart('v', 'V'), out var parsed) || Editions.Of(parsed) != Editions.Mine)
		{
			throw new InvalidOperationException($"发行版页面跳转到了意料之外的地址：{final}");
		}
		var version = Normalize(parsed);
		// 按 InstallerPrefixes 的顺序试：这一版有新名字的安装包就取它，没有时（1.17.0 及以前）取旧名字的
		(string Name, string Url, long Size)? found = null;
		var misses = new List<string>();
		foreach (var prefix in InstallerPrefixes)
		{
			var candidate = $"{prefix}{version.ToString(3)}.exe";
			var candidateUrl = $"{DownloadBase}{tag}/{candidate}";
			using var assetRequest = new HttpRequestMessage(HttpMethod.Head, candidateUrl);
			using var asset = await http.SendAsync(assetRequest);
			if (asset.IsSuccessStatusCode)
			{
				found = (candidate, candidateUrl, asset.Content.Headers.ContentLength ?? throw new InvalidOperationException($"取不到 {tag} 安装包 {candidate} 的大小"));
				break;
			}
			misses.Add($"{candidate}（{(int)asset.StatusCode} {asset.ReasonPhrase}）");
		}
		if (found is not (string name, string url, long size))
		{
			throw new InvalidOperationException($"{tag} 的安装包不存在或无法访问：{string.Join("、", misses)}");
		}
		// 不比当前版本新时用不到发行说明，不去读，免得把「没有比当前更新的条目」误记成读不到更新日志；英文界面也不读（见 ShowsNotes）
		bool newer = version > CurrentVersion;
		var notes = newer && ShowsNotes ? await NotesFromChangelogAsync(http, tag, version) : string.Empty;
		Log.Info($"从发行版页面取到最新版本 {tag}，安装包 {url}（{size} 字节），"
				+ (!newer ? "不比当前版本新" : !ShowsNotes ? "英文界面不取发行说明" : notes == null ? "发行说明需到发行版页面查看" : "发行说明取自该标签的更新日志"));
		return new Release(version, tag, notes, name, url, size);
	}

	/// <summary>
	/// 主路径的发行说明：读该标签下的 docs/CHANGELOG.md（raw.githubusercontent.com 不占 api.github.com 的匿名额度）。
	/// 发行说明的「本版更新」就是更新日志里这一版的条目，所以内容一致；隔了几个版本时和 NotesSinceAsync 一样列出当前版本之后的每一版。
	/// 取不到或格式对不上时记日志、返回 null，对话框照常提示到发行版页面查看，不耽误更新。
	/// </summary>
	static async Task<string?> NotesFromChangelogAsync(HttpClient http, string tag, Version latest)
	{
		try
		{
			var markdown = await http.GetStringAsync(string.Format(ChangelogAtTag, Uri.EscapeDataString(tag)));
			return NotesFromChangelog(markdown, tag, latest);
		}
		catch (Exception ex) when (ex is HttpRequestException or TaskCanceledException)
		{
			Log.Warn($"读取 {tag} 的更新日志失败，发行说明需到发行版页面查看", ex);
			return null;
		}
	}

	static string? NotesFromChangelog(string markdown, string tag, Version latest)
	{
		var sections = new List<(Version Version, List<string> Lines)>();
		List<string>? current = null;
		foreach (var line in markdown.Replace("\r", string.Empty).Split('\n'))
		{
			if (line.StartsWith("## ", StringComparison.Ordinal))
			{
				// 每一版的标题形如「## 1.12.0（2026-11-21）」
				var head = line[3..];
				int end = head.IndexOf('（');
				current = null;
				if (Version.TryParse((end > 0 ? head[..end] : head).Trim(), out var parsed))
				{
					var version = Normalize(parsed);
					if (version > CurrentVersion && version <= latest)
					{
						current = [];
						sections.Add((version, current));
					}
				}
				continue;
			}
			current?.Add(line);
		}
		if (!sections.Any(x => x.Version == latest))
		{
			Log.Warn($"{tag} 的更新日志里没有 {latest.ToString(3)} 这一版，发行说明需到发行版页面查看");
			return null;
		}
		var formatted = sections.OrderByDescending(x => x.Version)
				.Select(x => (x.Version, Notes: FormatNotes("## 本版更新\n" + string.Join("\n", x.Lines))))
				.ToList();
		return formatted.Count == 1
				? formatted[0].Notes
				: string.Join("\n\n", formatted.Select(x => $"# {x.Version.ToString(3)} 版\n{x.Notes}"));
	}

	/// <summary>
	/// 匿名接口额度用完时 GitHub 返回 403（rate limit exceeded）或 429。
	/// </summary>
	static bool IsRateLimited(HttpResponseMessage response) => response.StatusCode is HttpStatusCode.Forbidden or HttpStatusCode.TooManyRequests;

	/// <summary>
	/// 写明限流的状态码和额度恢复时间（取自 X-RateLimit-Reset）；手动检查失败时会显示给用户。
	/// </summary>
	static string DescribeRateLimit(HttpResponseMessage response)
	{
		var text = $"{(int)response.StatusCode} {response.ReasonPhrase}";
		if (response.Headers.TryGetValues("X-RateLimit-Reset", out var values) && long.TryParse(values.FirstOrDefault(), out var reset))
		{
			text += L.RateLimitResetsAt(DateTimeOffset.FromUnixTimeSeconds(reset).LocalDateTime);
		}
		return text;
	}

	/// <summary>
	/// 隔了好几个版本没更新时，把当前版本之后每一版的「本版更新」都列出来（新的在前，每一版前面一行版本号）；
	/// 只差一个版本时和原来一样只列这一版。只是多给的信息，取不到时记日志、退回只列最新一版，不耽误更新。
	/// </summary>
	static async Task<string> NotesSinceAsync(HttpClient http, Version latest, string latestNotes)
	{
		try
		{
			using var response = await http.GetAsync(ReleasesApi);
			response.EnsureSuccessStatusCode();
			using var json = JsonDocument.Parse(await response.Content.ReadAsStringAsync());
			var sections = new List<(Version Version, string Notes)>();
			foreach (var item in json.RootElement.EnumerateArray())
			{
				if (item.GetProperty("draft").GetBoolean() || item.GetProperty("prerelease").GetBoolean()
						|| !Version.TryParse((item.GetProperty("tag_name").GetString() ?? string.Empty).TrimStart('v', 'V'), out var parsed))
				{
					continue;
				}
				var version = Normalize(parsed);
				if (version > CurrentVersion && version <= latest)
				{
					sections.Add((version, item.TryGetProperty("body", out var body) ? FormatNotes(body.GetString() ?? string.Empty) : string.Empty));
				}
			}
			if (sections.Count <= 1)
			{
				return latestNotes;
			}
			return string.Join("\n\n", sections.OrderByDescending(x => x.Version).Select(x => $"# {x.Version.ToString(3)} 版\n{x.Notes}"));
		}
		catch (Exception ex) when (ex is HttpRequestException or TaskCanceledException or JsonException or KeyNotFoundException or InvalidOperationException)
		{
			Log.Warn("读取历次发行说明失败，只列最新一版的更新内容", ex);
			return latestNotes;
		}
	}

	/// <summary>
	/// 发行说明是 Markdown：只取「本版更新」一节（没有时取开头几行），去掉 Markdown 记号，免得对话框太长。
	/// </summary>
	static string FormatNotes(string markdown)
	{
		var lines = markdown.Replace("\r", string.Empty).Split('\n');
		int start = Array.FindIndex(lines, l => l.TrimStart('#', ' ').StartsWith("本版更新", StringComparison.Ordinal));
		var picked = start >= 0
				? lines.Skip(start + 1).TakeWhile(l => !l.StartsWith('#'))
				: lines.Where(l => !l.StartsWith('#')).Take(8);
		var text = new StringBuilder();
		// 按条目的种类（「新增：…」冒号前的部分）分组：每组前加小标题、条目去掉种类前缀，组与组之间加分隔线（见 MessageDialog.Separator）
		string? kind = null;
		foreach (var line in picked.Where(l => l.Trim().Length > 0).Take(12))
		{
			var plain = line.Trim().Replace("**", string.Empty).Replace("`", string.Empty);
			if (!plain.StartsWith("- ", StringComparison.Ordinal))
			{
				text.AppendLine(plain);
				continue;
			}
			var item = plain[2..];
			int colon = item.IndexOf('：');
			if (colon > 0 && KindTitle(item[..colon]) is string title)
			{
				var itemKind = item[..colon];
				if (itemKind != kind)
				{
					if (kind != null)
					{
						text.AppendLine(MessageDialog.Separator);
					}
					text.AppendLine("## " + title);
					kind = itemKind;
				}
				item = item[(colon + 1)..];
			}
			text.AppendLine("• " + item);
		}
		return text.ToString().TrimEnd();
	}

	/// <summary>
	/// 更新日志里条目的种类在更新窗口里的小标题；不是这几种时返回 null，那一条照原样列出。
	/// </summary>
	static string? KindTitle(string kind) => kind switch
	{
		"新增" => "新增功能",
		"改进" => "功能改进",
		"修复" => "问题修复",
		_ => null,
	};

	async Task DownloadAndInstallAsync(Release release)
	{
		var file = Path.Combine(DownloadFolder, release.AssetName);
		using var cancel = new CancellationTokenSource();
		_downloadCancel = cancel;
		try
		{
			await PrepareInstallerAsync(Http, release, file, status =>
			{
				Progress = 0;
				SetState(status, release);
			}, value =>
			{
				Progress = value;
				StateChanged?.Invoke();
			}, cancel.Token);
		}
		catch (OperationCanceledException) when (cancel.IsCancellationRequested)
		{
			Log.Info($"取消下载更新 {release.Tag}");
			_releaseFromManual = true;
			SetState(UpdateStatus.Available, release, L.UpdateDownloadCanceled);
			return;
		}
		catch (InvalidDataException ex)
		{
			Log.Warn("安装包大小、版本、摘要或签名未通过校验", ex);
			Fail(L.UpdateSignatureFailed, release);
			return;
		}
		catch (Exception ex)
		{
			Log.Warn("下载更新失败", ex);
			Fail(L.UpdateDownloadFailed(ex.Message), release);
			return;
		}
		finally
		{
			_downloadCancel = null;
		}
		await RunInstallerAsync(release, file);
	}

	async Task RunInstallerAsync(Release release, string file)
	{
		SetState(UpdateStatus.Installing, release, L.UpdateConfirmInstaller);
		try
		{
			// 安装程序需要管理员权限，系统会弹出确认；它会先让本程序正常退出，装完再重新启动。等到它结束说明没有装成
			int code = await InstallerRun.RunAsync(file, InstallerRun.UpdateArguments, () =>
			{
				Log.Info($"开始安装更新 {release.Tag}");
				SetState(UpdateStatus.Installing, release, L.UpdateInstallerStarted);
			});
			if (code == InstallerRun.Declined)
			{
				// 用户在管理员确认里点了「否」：退回可以再点「立即更新」的状态，下载好的安装包留着
				Log.Info($"在管理员确认里取消了安装更新 {release.Tag}");
				_releaseFromManual = true;
				SetState(UpdateStatus.Available, release, L.UpdateInstallCanceled);
				return;
			}
			Log.Warn($"安装程序以 {code} 结束，没有装上 {release.Tag}");
			Fail(L.InstallerExited(code), release);
		}
		catch (Exception ex)
		{
			Log.Warn("启动安装程序失败", ex);
			Fail(L.UpdateInstallerFailed(ex.Message), release);
		}
	}

	/// <summary>
	/// 管理员确认时取消过的包也要重新校验。镜像失败时只换下载地址，始终锁定用户确认的版本和签名清单的摘要。
	/// </summary>
	static async Task PrepareInstallerAsync(HttpClient http, Release release, string file, Action<UpdateStatus> setStatus, Action<double> progress, CancellationToken token)
	{
		async Task<bool> VerifyAsync()
		{
			setStatus(UpdateStatus.Verifying);
			bool valid = await Task.Run(() => VerifyInstaller(release, file), token);
			token.ThrowIfCancellationRequested();
			if (!valid)
			{
				TryDelete(file);
			}
			return valid;
		}

		if (File.Exists(file) && await VerifyAsync())
		{
			return;
		}
		bool mirror = release.BackupUrl != null;
		var url = release.AssetUrl;
		while (true)
		{
			token.ThrowIfCancellationRequested();
			setStatus(UpdateStatus.Downloading);
			try
			{
				await DownloadAsync(http, url, release.AssetSize, file, progress, token, mirror);
				if (!await VerifyAsync())
				{
					throw new InvalidDataException("更新包校验失败");
				}
				return;
			}
			catch (Exception ex) when (mirror && !token.IsCancellationRequested
					&& ex is HttpRequestException or OperationCanceledException or InvalidDataException or IOException or CryptographicException)
			{
				Log.Warn($"OSS 下载或校验失败，改从 GitHub 下载 {release.Tag}", ex);
				mirror = false;
				url = release.BackupUrl!;
			}
		}
	}

	static bool VerifyInstaller(Release release, string file)
	{
		using var stream = File.OpenRead(file);
		if (stream.Length != release.AssetSize || (release.Sha256 != null
				&& !string.Equals(Convert.ToHexString(SHA256.HashData(stream)), release.Sha256, StringComparison.OrdinalIgnoreCase)))
		{
			return false;
		}
		return IsSignedByPublisher(file) && IsInstaller(file, Editions.Mine, release.Version);
	}

	/// <summary>
	/// 版本信息里的产品名称和版本号是不是这一版的安装包。
	/// </summary>
	internal static bool IsInstaller(string file, Edition edition, Version version)
	{
		var info = FileVersionInfo.GetVersionInfo(file);
		return info.ProductName?.Trim() == Editions.ProductName(edition) && info.ProductVersion?.Trim() == version.ToString(3);
	}

	/// <summary>
	/// 先下载成 .part，大小对上才改成正式的名字。expected 为 null 表示没有发布记录可以对照，以服务器说的大小为准。
	/// </summary>
	internal static async Task DownloadAsync(HttpClient http, string url, long? expected, string file, Action<double> progress, CancellationToken token, bool mirror)
	{
		Directory.CreateDirectory(Path.GetDirectoryName(file)!);
		var partial = file + ".part";
		// ResponseHeadersRead 收到响应头后，HttpClient.Timeout 不再约束响应体。单独限制每次读取的等待时间。
		using var timeout = CancellationTokenSource.CreateLinkedTokenSource(token);
		var idle = TimeSpan.FromSeconds(mirror ? 15 : 60);
		timeout.CancelAfter(idle);
		try
		{
			using var response = await http.GetAsync(url, HttpCompletionOption.ResponseHeadersRead, timeout.Token);
			response.EnsureSuccessStatusCode();
			var length = response.Content.Headers.ContentLength;
			long total = expected ?? length ?? 0;
			if (total <= 0 || (length != null && length != total) || (expected == null && total > MaxInstallerBytes))
			{
				throw new InvalidDataException("安装包大小与发布记录不符");
			}
			await using var source = await response.Content.ReadAsStreamAsync(timeout.Token);
			await using (var target = File.Create(partial))
			{
				var buffer = new byte[81920];
				long received = 0;
				int read;
				while (true)
				{
					timeout.CancelAfter(idle);
					read = await source.ReadAsync(buffer, timeout.Token);
					if (read == 0)
					{
						break;
					}
					received += read;
					if (received > total)
					{
						throw new InvalidDataException("安装包超过预期大小");
					}
					await target.WriteAsync(buffer.AsMemory(0, read), token);
					progress((double)received / total);
				}
				if (received != total)
				{
					throw new InvalidDataException("安装包下载不完整");
				}
			}
			token.ThrowIfCancellationRequested();
			File.Move(partial, file, true);
		}
		finally
		{
			TryDelete(partial);
		}
	}

	/// <summary>
	/// 安装包必须由 MyDesktop 签名证书签名：系统核对签名完好（证书是自签名的，「根证书不受信任」也算完好），
	/// 并且签名证书正是随程序带着的那一张，防止下载到被替换或篡改的安装包。
	/// </summary>
	internal static bool IsSignedByPublisher(string file)
	{
		int result = WinTrust.Verify(file);
		if (result != 0 && result != CERT_E_UNTRUSTEDROOT)
		{
			Log.Warn($"安装包签名无效：0x{result:X8}");
			return false;
		}
		try
		{
			// 取签名者证书没有不过时的替代 API（X509CertificateLoader 不能从已签名文件中读取）；签名本身已由 WinVerifyTrust 核对
#pragma warning disable SYSLIB0057
			using var signer = new X509Certificate2(X509Certificate.CreateFromSignedFile(file));
#pragma warning restore SYSLIB0057
			return string.Equals(signer.Thumbprint, Publisher.Thumbprint, StringComparison.OrdinalIgnoreCase);
		}
		catch (CryptographicException)
		{
			return false;
		}
	}

	static X509Certificate2 LoadPublisher()
	{
		using var stream = typeof(Updater).Assembly.GetManifestResourceStream("MyDesktop.cer")!;
		using var memory = new MemoryStream();
		stream.CopyTo(memory);
		return X509CertificateLoader.LoadCertificate(memory.ToArray());
	}

	static void OpenPage(string url)
	{
		try
		{
			Process.Start(new ProcessStartInfo(url) { UseShellExecute = true })?.Dispose();
		}
		catch (Exception ex)
		{
			Log.Warn("打开发行版页面失败", ex);
		}
	}

	/// <summary>
	/// 删掉以前下载的安装包，装完更新后它们就没用了；安装程序还没退出时删不掉，下次启动再删。
	/// </summary>
	static void CleanDownloads()
	{
		try
		{
			if (Directory.Exists(DownloadFolder))
			{
				Directory.Delete(DownloadFolder, true);
			}
		}
		catch (Exception ex) when (ex is IOException or UnauthorizedAccessException)
		{
			Log.Warn("清理下载的安装包失败，下次启动再试", ex);
		}
	}

	internal static void TryDelete(string file)
	{
		try
		{
			File.Delete(file);
		}
		catch (Exception ex) when (ex is IOException or UnauthorizedAccessException)
		{
			Log.Warn("清理临时安装包失败", ex);
		}
	}

	/// <summary>
	/// 只比较主、次、修订三段，发行版标签 v1.0.2 与程序版本 1.0.2.0 视为相同。
	/// </summary>
	static Version Normalize(Version version) => new(version.Major, version.Minor, Math.Max(version.Build, 0));

	static HttpClient CreateClient()
	{
		// 默认走系统代理；GitHub 的接口要求带 User-Agent
		var client = new HttpClient { Timeout = TimeSpan.FromMinutes(10) };
		client.DefaultRequestHeaders.UserAgent.ParseAdd($"MyDesktop/{CurrentVersion.ToString(3)}");
		client.DefaultRequestHeaders.Accept.ParseAdd("application/vnd.github+json");
		return client;
	}

	/// <summary>
	/// 调用 WinVerifyTrust 核对文件的 Authenticode 签名，不检查吊销（不联网）。
	/// </summary>
	internal static class WinTrust
	{
		static readonly Guid GenericVerifyV2 = new("00AAC56B-CD44-11D0-8CC2-00C04FC295EE");
		const uint WTD_UI_NONE = 2;
		const uint WTD_REVOKE_NONE = 0;
		const uint WTD_CHOICE_FILE = 1;
		const uint WTD_STATEACTION_IGNORE = 0;
		const uint WTD_CACHE_ONLY_URL_RETRIEVAL = 0x1000;

		[StructLayout(LayoutKind.Sequential, CharSet = CharSet.Unicode)]
		struct WINTRUST_FILE_INFO
		{
			public uint cbStruct;
			public string pcwszFilePath;
			public IntPtr hFile;
			public IntPtr pgKnownSubject;
		}

		[StructLayout(LayoutKind.Sequential)]
		struct WINTRUST_DATA
		{
			public uint cbStruct;
			public IntPtr pPolicyCallbackData;
			public IntPtr pSIPClientData;
			public uint dwUIChoice;
			public uint fdwRevocationChecks;
			public uint dwUnionChoice;
			public IntPtr pFile;
			public uint dwStateAction;
			public IntPtr hWVTStateData;
			public IntPtr pwszURLReference;
			public uint dwProvFlags;
			public uint dwUIContext;
			public IntPtr pSignatureSettings;
		}

		[DllImport("wintrust.dll", CharSet = CharSet.Unicode)]
		static extern int WinVerifyTrust(IntPtr hwnd, ref Guid action, ref WINTRUST_DATA data);

		public static int Verify(string file)
		{
			var fileInfo = new WINTRUST_FILE_INFO { cbStruct = (uint)Marshal.SizeOf<WINTRUST_FILE_INFO>(), pcwszFilePath = file };
			var filePointer = Marshal.AllocHGlobal(Marshal.SizeOf<WINTRUST_FILE_INFO>());
			try
			{
				Marshal.StructureToPtr(fileInfo, filePointer, false);
				var data = new WINTRUST_DATA
				{
					cbStruct = (uint)Marshal.SizeOf<WINTRUST_DATA>(),
					dwUIChoice = WTD_UI_NONE,
					fdwRevocationChecks = WTD_REVOKE_NONE,
					dwUnionChoice = WTD_CHOICE_FILE,
					pFile = filePointer,
					dwStateAction = WTD_STATEACTION_IGNORE,
					dwProvFlags = WTD_CACHE_ONLY_URL_RETRIEVAL,
				};
				var action = GenericVerifyV2;
				return WinVerifyTrust(IntPtr.Zero, ref action, ref data);
			}
			finally
			{
				Marshal.DestroyStructure<WINTRUST_FILE_INFO>(filePointer);
				Marshal.FreeHGlobal(filePointer);
			}
		}
	}
}
