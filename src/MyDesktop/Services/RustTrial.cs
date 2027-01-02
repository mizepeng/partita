using System.Diagnostics;
using System.Globalization;
using System.Net;
using System.Net.Http;
using System.Security.Cryptography;
using System.Security.Cryptography.X509Certificates;
using System.Text;
using System.Text.Json;
using MyDesktop.Core;
using MyDesktop.Views;

namespace MyDesktop.Services;

/// <summary>
/// 试用 Rust 版的进度，设置「关于」页按它显示。
/// </summary>
internal enum RustTrialStatus
{
	Idle,
	/// <summary>
	/// 正在取试用版的信息。
	/// </summary>
	Checking,
	Downloading,
	/// <summary>
	/// 核对下载的程序，并让它自查能不能在这台电脑上运行。
	/// </summary>
	Verifying,
	/// <summary>
	/// 正在退出本程序、打开试用版。
	/// </summary>
	Starting,
	Failed,
}

/// <summary>
/// 试用 Rust 版：下载签过名的单个程序，不安装，复制一份现在的配置给它用，本程序退出后由它接管桌面。
/// 试用结束或崩溃时，它的桌面助手恢复系统图标、再用 EndedArgument 打开本程序；重启电脑后打开的也是本程序。
/// 试用期间打开本程序，会先让试用版退出（EndRunning）。
/// 参数、环境和退出的约定与 Rust 版 src/trial.rs 一致，两边要一起改。
/// </summary>
internal sealed class RustTrial
{
	/// <summary>
	/// 试用版把本程序开回来时带的参数，后面是 ok 或 CrashedValue。
	/// </summary>
	public const string EndedArgument = "--trial-ended";
	public const string CrashedValue = "crashed";

	const string TrialArgument = "--trial";
	const string CheckArgument = "--trial-check";
	/// <summary>
	/// 约定的版本，和试用版的对不上时它的自查不通过。
	/// </summary>
	const string Agreement = "1";
	/// <summary>
	/// 试用版听的命令消息。编号和 AppCommand 相同，名字不同，平常互相听不到。
	/// </summary>
	const string MessageName = "PartitaRust.Command";
	/// <summary>
	/// 写在程序版本信息里的产品名称，防止把同一张证书签的别的程序当成试用版。
	/// </summary>
	internal const string ProductName = "Rust 预览版";
	internal const string FilePrefix = "Partita-Rust-Preview-";
	const string ManifestName = "manifest.json";
	const int MaxManifestBytes = 16 * 1024;
	const long MaxProgramBytes = 200L * 1024 * 1024;

	/// <summary>
	/// 试用版在 GitHub 上放在同一个预发布里，不影响正式版的 latest。
	/// </summary>
	const string GitHubBase = $"https://github.com/{Updater.Repo}/releases/download/rust-preview";

	/// <summary>
	/// 从 0.1.0 起的三段版本号，和正式版的版本无关。
	/// </summary>
	public sealed record Package(Version Version, long Size, string Sha256)
	{
		public string FileName => $"{FilePrefix}{Version.ToString(3)}.exe";
	}

	/// <summary>
	/// 从哪里下载、凭什么相信。平时只用 Official，后台测试换成自己的。
	/// </summary>
	/// <param name="Sources">按顺序试的下载位置，清单和程序在同一个地址下面。</param>
	/// <param name="Key">核对清单签名的公钥。</param>
	/// <param name="IsSigned">程序是不是由发布者签名。</param>
	internal sealed record Origin(HttpClient Http, IReadOnlyList<string> Sources, Func<RSA?> Key, Func<string, bool> IsSigned);

	static Origin Official => new(Updater.Http, string.IsNullOrEmpty(Updater.MirrorBase) ? [GitHubBase] : [$"{Updater.MirrorBase}/releases/rust-preview", GitHubBase],
			Updater.Publisher.GetRSAPublicKey, Updater.IsSignedByPublisher);

	/// <summary>
	/// 程序和它用的配置都放在这里。用 --data 启动的实例放在自己的数据目录里，互不影响。
	/// </summary>
	static string Folder => Path.Combine(AppPaths.IsCustomDataDir ? AppPaths.DataDir
			: Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.LocalApplicationData), "MyDesktop"), "RustTrial");

	internal static string DataFolder => Path.Combine(Folder, "data");

	/// <summary>
	/// 每次试用都重新复制的配置：分区和设置、快捷方式分类、激活记录、图标打开次数。
	/// </summary>
	static readonly string[] CopiedFiles = [AppPaths.SettingsFileName, "shortcut-categories.json", SponsorLicense.FileName, "usage.json"];

	readonly FenceManager _manager;
	readonly Origin _origin;
	CancellationTokenSource? _cancel;

	public RustTrial(FenceManager manager, Origin? origin = null)
	{
		_manager = manager;
		_origin = origin ?? Official;
	}

	public RustTrialStatus Status { get; private set; }

	/// <summary>
	/// 正在下载、核对的试用版。
	/// </summary>
	public Package? Current { get; private set; }

	/// <summary>
	/// 下载进度，0～1。
	/// </summary>
	public double Progress { get; private set; }

	/// <summary>
	/// Failed 时是原因，Idle 时是附带的一句提示，没有时为 null。
	/// </summary>
	public string? Message { get; private set; }

	/// <summary>
	/// 状态变了（在界面线程上发出）。
	/// </summary>
	public event Action? StateChanged;

	public bool IsBusy => Status is RustTrialStatus.Checking or RustTrialStatus.Downloading or RustTrialStatus.Verifying or RustTrialStatus.Starting;

	void SetState(RustTrialStatus status, string? message = null)
	{
		Status = status;
		Message = message;
		StateChanged?.Invoke();
	}

	public void Cancel() => _cancel?.Cancel();

	/// <summary>
	/// 试用版意外退出，本程序刚被它的桌面助手打开：在通知区说明，「关于」页也留着这句话。
	/// </summary>
	public void ReportCrash()
	{
		SetState(RustTrialStatus.Failed, L.RustTrialCrashed);
		Notify(L.RustTrialCrashed);
	}

	/// <summary>
	/// 失败。设置窗口关着时（比如下载期间关掉了）另在通知区提示。
	/// </summary>
	void Fail(string reason)
	{
		SetState(RustTrialStatus.Failed, reason);
		if (!_manager.IsSettingsOpen)
		{
			Notify(reason);
		}
	}

	void Notify(string text) => _manager.ShowNotification(L.RustTrialLabel, text, () => _manager.ShowSettingsPage(SettingsPage.About));

	/// <summary>
	/// 取最新的试用版，confirm 同意后下载、核对，再由 start 退出本程序并打开它。没通过的话什么都不改，本程序照常运行。
	/// </summary>
	public async Task BeginAsync(Func<Package, bool> confirm, Action<string> start)
	{
		if (IsBusy || _manager.EditionSwitch.IsBusy || _manager.Updater.IsInstalling)
		{
			return;
		}
		using var cancel = new CancellationTokenSource();
		_cancel = cancel;
		try
		{
			Current = null;
			SetState(RustTrialStatus.Checking);
			var (package, source) = await FindAsync(cancel.Token);
			Current = package;
			SetState(RustTrialStatus.Idle);
			if (!confirm(package))
			{
				return;
			}
			var file = Path.Combine(Folder, package.FileName);
			await PrepareAsync(package, _origin.Sources.SkipWhile(s => s != source), file, cancel.Token);
			SetState(RustTrialStatus.Starting);
			Log.Info($"开始试用 Rust 版 {package.Version.ToString(3)}");
			start(file);
		}
		catch (OperationCanceledException) when (cancel.IsCancellationRequested)
		{
			Log.Info("取消了试用 Rust 版");
			SetState(RustTrialStatus.Idle, L.RustTrialCanceled);
		}
		catch (HttpRequestException ex) when (ex.StatusCode == HttpStatusCode.NotFound && Current == null)
		{
			Log.Warn("没有找到 Rust 版的试用程序", ex);
			Fail(L.RustTrialNotAvailable);
		}
		catch (PlatformNotSupportedException ex)
		{
			Log.Warn("Rust 版的自查没有通过", ex);
			Fail(L.RustTrialUnsupported);
		}
		catch (Exception ex)
		{
			Log.Warn("准备试用 Rust 版失败", ex);
			Fail(ex is InvalidDataException or CryptographicException ? L.RustTrialSignatureFailed : L.RustTrialFailed(ex.Message));
		}
		finally
		{
			_cancel = null;
		}
	}

	/// <summary>
	/// 依次试各个位置的签名清单，都取不到时抛出 Remember 留下的错误。
	/// </summary>
	async Task<(Package Package, string Source)> FindAsync(CancellationToken token)
	{
		Exception? last = null;
		foreach (var source in _origin.Sources)
		{
			try
			{
				using var timeout = CancellationTokenSource.CreateLinkedTokenSource(token);
				timeout.CancelAfter(TimeSpan.FromSeconds(15));
				using var request = new HttpRequestMessage(HttpMethod.Get, $"{source}/{ManifestName}");
				request.Headers.CacheControl = new() { NoCache = true };
				using var response = await _origin.Http.SendAsync(request, HttpCompletionOption.ResponseHeadersRead, timeout.Token);
				response.EnsureSuccessStatusCode();
				await response.Content.LoadIntoBufferAsync(MaxManifestBytes, timeout.Token);
				var package = ParseManifest(await response.Content.ReadAsByteArrayAsync(timeout.Token), _origin.Key());
				Log.Info($"从 {source} 取到 Rust 版 {package.Version.ToString(3)}（{package.Size} 字节）");
				return (package, source);
			}
			catch (Exception ex) when (!token.IsCancellationRequested)
			{
				Log.Warn($"从 {source} 取不到 Rust 版的清单", ex);
				last = Remember(last, ex);
			}
		}
		throw last!;
	}

	/// <summary>
	/// 几个位置都不行时说哪个原因：没通过核对的优先，免得被后一个位置的「找不到」盖住，其余的说最后一个。
	/// </summary>
	static Exception Remember(Exception? last, Exception ex) => last is InvalidDataException ? last : ex is OperationCanceledException ? new TimeoutException(L.RustTrialTimeout, ex) : ex;

	/// <summary>
	/// 清单由发布脚本用安装包的证书签名。它只说版本、大小和摘要，不能指定下载地址和文件名。
	/// </summary>
	internal static Package ParseManifest(byte[] content, RSA? key)
	{
		using (key)
		{
			try
			{
				using var json = JsonDocument.Parse(content);
				var root = json.RootElement;
				var number = root.GetProperty("version").GetString();
				var size = root.GetProperty("size").GetInt64();
				var hash = root.GetProperty("sha256").GetString();
				var signature = Convert.FromBase64String(root.GetProperty("signature").GetString() ?? string.Empty);
				if (!Version.TryParse(number, out var version) || version.Build < 0 || version.ToString(3) != number
						|| size is <= 0 or > MaxProgramBytes || hash is not { Length: 64 } || !hash.All(Uri.IsHexDigit))
				{
					throw new InvalidDataException("Rust 版的清单字段无效");
				}
				// 开头和正式版的更新清单不同，两种清单不能互相冒充。
				var payload = string.Create(CultureInfo.InvariantCulture, $"Partita/rust-preview/v1\n{number}\n{size}\n{hash}");
				if (key == null || !key.VerifyData(Encoding.UTF8.GetBytes(payload), signature, HashAlgorithmName.SHA256, RSASignaturePadding.Pkcs1))
				{
					throw new InvalidDataException("Rust 版的清单签名无效");
				}
				return new Package(version, size, hash);
			}
			catch (Exception ex) when (ex is JsonException or KeyNotFoundException or FormatException or InvalidOperationException)
			{
				throw new InvalidDataException("Rust 版的清单格式无效", ex);
			}
		}
	}

	/// <summary>
	/// 下载过的先核对，没变就直接用。最后一定让它自查一次。
	/// </summary>
	async Task PrepareAsync(Package package, IEnumerable<string> sources, string file, CancellationToken token)
	{
		if (!File.Exists(file) || !await VerifyAsync(package, file, token))
		{
			await DownloadAsync(package, sources, file, token);
		}
		SetState(RustTrialStatus.Verifying);
		if (!await CheckAsync(file, token))
		{
			throw new PlatformNotSupportedException("试用版在这台电脑上启动不了，或者约定的版本不同");
		}
	}

	async Task DownloadAsync(Package package, IEnumerable<string> sources, string file, CancellationToken token)
	{
		Exception? last = null;
		foreach (var source in sources)
		{
			Progress = 0;
			SetState(RustTrialStatus.Downloading);
			try
			{
				await Updater.DownloadAsync(_origin.Http, $"{source}/{package.FileName}", package.Size, file, value =>
				{
					Progress = value;
					StateChanged?.Invoke();
				}, token, source != GitHubBase);
				if (await VerifyAsync(package, file, token))
				{
					DeleteOthers(file);
					return;
				}
				Updater.TryDelete(file);
				throw new InvalidDataException("下载的 Rust 版没有通过校验");
			}
			catch (Exception ex) when (!token.IsCancellationRequested)
			{
				Log.Warn($"从 {source} 下载 Rust 版失败", ex);
				last = Remember(last, ex);
			}
		}
		throw last!;
	}

	async Task<bool> VerifyAsync(Package package, string file, CancellationToken token)
	{
		SetState(RustTrialStatus.Verifying);
		bool valid = await Task.Run(() => Verify(package, file), token);
		token.ThrowIfCancellationRequested();
		return valid;
	}

	bool Verify(Package package, string file)
	{
		using var stream = File.OpenRead(file);
		return stream.Length == package.Size && string.Equals(Convert.ToHexString(SHA256.HashData(stream)), package.Sha256, StringComparison.OrdinalIgnoreCase)
				&& _origin.IsSigned(file) && IsPreview(FileVersionInfo.GetVersionInfo(file), package.Version);
	}

	static bool IsPreview(FileVersionInfo info, Version version) => info.ProductName?.Trim() == ProductName && info.ProductVersion?.Trim() == version.ToString(3);

	/// <summary>
	/// 只留正在用的这一版。删不掉的（还在运行）下次再删。
	/// </summary>
	static void DeleteOthers(string file)
	{
		foreach (var other in Directory.EnumerateFiles(Path.GetDirectoryName(file)!, FilePrefix + "*.exe").Where(f => !PathUtil.AreEqual(f, file)))
		{
			Updater.TryDelete(other);
		}
	}

	/// <summary>
	/// 退出本程序之前先看试用版在这台电脑上能不能运行：它建一次显卡设备就退出，不显示窗口。
	/// </summary>
	static async Task<bool> CheckAsync(string file, CancellationToken token)
	{
		var info = new ProcessStartInfo(file) { UseShellExecute = false, CreateNoWindow = true };
		info.ArgumentList.Add(CheckArgument);
		info.ArgumentList.Add(Agreement);
		using var process = Process.Start(info)!;
		using var timeout = CancellationTokenSource.CreateLinkedTokenSource(token);
		timeout.CancelAfter(TimeSpan.FromSeconds(20));
		try
		{
			await process.WaitForExitAsync(timeout.Token);
		}
		catch (OperationCanceledException)
		{
			process.Kill();
			token.ThrowIfCancellationRequested();
			Log.Warn("Rust 版的自查 20 秒没有结束");
			return false;
		}
		return process.ExitCode == 0;
	}

	/// <summary>
	/// 复制配置、打开试用版。要在本程序保存好配置、恢复系统图标以后调用，随后马上退出，试用版会等本程序退出再接管桌面。
	/// </summary>
	internal static void Launch(string file, string? language)
	{
		CopyFiles(AppPaths.DataDir, DataFolder);
		Process.Start(LaunchInfo(file, language))!.Dispose();
	}

	internal static ProcessStartInfo LaunchInfo(string file, string? language)
	{
		var info = new ProcessStartInfo(file) { UseShellExecute = false, WorkingDirectory = Path.GetDirectoryName(file) };
		string[] arguments = [TrialArgument, Environment.ProcessPath!, AppPaths.DataDir, "--data", DataFolder, "--log", Path.Combine(DataFolder, "app.log")];
		foreach (var argument in language == null ? arguments : [.. arguments, "--lang", language])
		{
			info.ArgumentList.Add(argument);
		}
		return info;
	}

	/// <summary>
	/// 上次试用时改的设置不留，正式版没有的文件也删掉。
	/// </summary>
	internal static void CopyFiles(string from, string to)
	{
		Directory.CreateDirectory(to);
		foreach (var name in CopiedFiles)
		{
			var (source, target) = (Path.Combine(from, name), Path.Combine(to, name));
			if (File.Exists(source))
			{
				File.Copy(source, target, true);
			}
			else
			{
				File.Delete(target);
			}
		}
		// 读不出 settings.json 时会从备份恢复，上次试用留下的不能用
		File.Delete(Path.Combine(to, AppPaths.SettingsFileName + ".bak"));
	}

	/// <summary>
	/// 正在试用时让它退出，等它恢复桌面图标、各个进程都结束。本程序已经占住单实例互斥体，它不会再打开一个。
	/// </summary>
	/// <param name="message">命令消息的名字，后台测试换成自己的，免得关掉真的试用版。</param>
	/// <param name="prefix">试用版进程名的开头，同上。</param>
	internal static void EndRunning(string message = MessageName, string prefix = FilePrefix)
	{
		if (!App.IsInstanceRunning(DataFolder))
		{
			return;
		}
		Log.Info("正在试用 Rust 版，先让它退出");
		var deadline = DateTime.UtcNow.AddSeconds(20);
		while (App.IsInstanceRunning(DataFolder) && DateTime.UtcNow < deadline)
		{
			// 它刚启动时还没有接收命令的窗口，隔一会儿再送一次
			AppCommands.Broadcast(AppCommand.Exit, message);
			Thread.Sleep(300);
		}
		int killed = 0;
		using var self = Process.GetCurrentProcess();
		deadline = DateTime.UtcNow.AddSeconds(3);
		foreach (var process in Process.GetProcesses())
		{
			using (process)
			{
				try
				{
					if (!process.ProcessName.StartsWith(prefix, StringComparison.OrdinalIgnoreCase) || process.SessionId != self.SessionId)
					{
						continue;
					}
					var remaining = deadline - DateTime.UtcNow;
					if (remaining <= TimeSpan.Zero || !process.WaitForExit(remaining))
					{
						process.Kill();
						process.WaitForExit(TimeSpan.FromSeconds(2));
						killed++;
					}
				}
				catch (Exception)
				{
					// 进程已经退出，或没有权限访问
				}
			}
		}
		Log.Info(killed == 0 ? "试用版已经退出" : $"试用版没有自己退出，直接结束了 {killed} 个进程");
	}
}
