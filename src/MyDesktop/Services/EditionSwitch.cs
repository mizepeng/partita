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
/// 换成 Rust 版的进度，设置「关于」页按它显示。
/// </summary>
internal enum EditionSwitchStatus
{
	/// <summary>
	/// 没在换。附带的一句话说明上次的结果：还没有发布、暂停提供、已取消等，这些都不是出错。
	/// </summary>
	Idle,
	/// <summary>
	/// 正在取 Rust 版的更新清单。
	/// </summary>
	Checking,
	/// <summary>
	/// 正在下载 Rust 版的安装包。
	/// </summary>
	Downloading,
	Verifying,
	/// <summary>
	/// 正在备好和自己同一版本的经典版安装包，换回来时用。
	/// </summary>
	KeepingClassic,
	BackingUp,
	/// <summary>
	/// 安装程序已经启动，或者正在等系统的管理员确认。它会先让本程序退出。
	/// </summary>
	Installing,
	Failed,
}

/// <summary>
/// 从经典版换成 Rust 版：取签名清单，用户同意后下载并核对安装包，备好换回来用的经典版安装包，整套备份配置，再启动安装程序。
/// 安装程序让本程序退出之前，任何一步没成都留在经典版，一切照常。
/// 地址、清单、签名、文件夹和交接步骤的约定见 docs/dev/requirements/20270101-rust-release/contract.md，两边要一起改。
/// </summary>
internal sealed class EditionSwitch
{
	const int MaxManifestBytes = 512 * 1024;
	const int MaxRecalled = 100;
	const Edition Target = Edition.Rust;

	/// <summary>
	/// 清单里的 Rust 版。
	/// </summary>
	/// <param name="Recalled">这一版已经召回，还没有修好的版本，暂停提供。</param>
	public sealed record Package(Version Version, long Size, string Sha256, bool Recalled);

	/// <summary>
	/// 从哪里下载、凭什么相信、怎样安装。平时只用 Official，后台测试换成自己的。
	/// </summary>
	/// <param name="Mirror">镜像的基址，没有配置时为 null，只用 GitHub。</param>
	/// <param name="GitHub">GitHub 发行版附件的基址，后面接标签和文件名。</param>
	/// <param name="Key">核对清单签名的公钥。</param>
	/// <param name="IsSigned">安装包是不是由发布者签名。</param>
	/// <param name="Install">启动安装程序并返回退出码，能返回就说明没有装成。</param>
	internal sealed record Origin(HttpClient Http, string? Mirror, string GitHub, Func<RSA?> Key, Func<string, bool> IsSigned, Func<string, Task<int>> Install);

	static Origin Official => new(Updater.Http, string.IsNullOrEmpty(Updater.MirrorBase) ? null : Updater.MirrorBase, $"https://github.com/{Updater.Repo}/releases/download",
			Updater.Publisher.GetRSAPublicKey, Updater.IsSignedByPublisher, file => InstallerRun.RunAsync(file, InstallerRun.SwitchArguments));

	/// <summary>
	/// Rust 版明确还没有发布，不是出错。
	/// </summary>
	sealed class NotReleasedException(Exception? inner) : Exception("还没有发布 Rust 版", inner);

	/// <summary>
	/// 两种安装包都放在这里，两个版本共用，卸载时删掉。用 --data 启动的实例放在自己的数据目录里，互不影响。
	/// </summary>
	internal static string Folder => Path.Combine(AppPaths.IsCustomDataDir ? AppPaths.DataDir
			: Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.LocalApplicationData), "MyDesktop"), "Switch");

	readonly FenceManager _manager;
	readonly Origin _origin;
	CancellationTokenSource? _cancel;

	public EditionSwitch(FenceManager manager, Origin? origin = null)
	{
		_manager = manager;
		_origin = origin ?? Official;
	}

	public EditionSwitchStatus Status { get; private set; }

	/// <summary>
	/// 正在换的 Rust 版。
	/// </summary>
	public Package? Current { get; private set; }

	/// <summary>
	/// 下载进度，0～1。
	/// </summary>
	public double Progress { get; private set; }

	/// <summary>
	/// Failed 时是原因，Idle 时是附带的一句话，没有时为 null。
	/// </summary>
	public string? Message { get; private set; }

	/// <summary>
	/// 状态变了（在界面线程上发出）。
	/// </summary>
	public event Action? StateChanged;

	public bool IsBusy => Status is not (EditionSwitchStatus.Idle or EditionSwitchStatus.Failed);

	/// <summary>
	/// 开始备份以后就不能取消了：接下来马上启动安装程序。
	/// </summary>
	public bool CanCancel => Status is EditionSwitchStatus.Checking or EditionSwitchStatus.Downloading or EditionSwitchStatus.Verifying or EditionSwitchStatus.KeepingClassic;

	void SetState(EditionSwitchStatus status, string? message = null)
	{
		Status = status;
		Message = message;
		StateChanged?.Invoke();
	}

	public void Cancel()
	{
		if (CanCancel)
		{
			_cancel?.Cancel();
		}
	}

	/// <summary>
	/// 失败。设置窗口关着时（比如下载期间关掉了）另在通知区提示。
	/// </summary>
	void Fail(string reason)
	{
		SetState(EditionSwitchStatus.Failed, reason);
		if (!_manager.IsSettingsOpen)
		{
			_manager.ShowNotification(L.SwitchLabel, reason, () => _manager.ShowSettingsPage(SettingsPage.About));
		}
	}

	/// <summary>
	/// 换成 Rust 版。confirm 在取到版本以后、下载之前调用，不同意就什么都不做。
	/// 装成的话本程序在等安装程序结束时就会退出，能返回都是没有换成。
	/// </summary>
	public async Task BeginAsync(Func<Package, bool> confirm)
	{
		if (IsBusy || _manager.RustTrial.IsBusy || _manager.Updater.IsInstalling)
		{
			return;
		}
		using var cancel = new CancellationTokenSource();
		_cancel = cancel;
		try
		{
			Current = null;
			SetState(EditionSwitchStatus.Checking);
			var (package, fromMirror) = await FindAsync(cancel.Token);
			Current = package;
			if (package.Recalled)
			{
				Log.Info($"Rust 版 {package.Version.ToString(3)} 已经召回，暂停提供");
				SetState(EditionSwitchStatus.Idle, L.SwitchPaused);
				return;
			}
			SetState(EditionSwitchStatus.Idle);
			if (!confirm(package))
			{
				return;
			}
			var file = Path.Combine(Folder, Editions.InstallerName(Target, package.Version));
			await PrepareAsync(Target, package.Version, package, file, fromMirror, cancel.Token);
			await KeepClassicAsync(cancel.Token);
			cancel.Token.ThrowIfCancellationRequested();
			await BackUpAndInstallAsync(package, file);
		}
		catch (OperationCanceledException) when (cancel.IsCancellationRequested)
		{
			Log.Info("取消了换成 Rust 版");
			SetState(EditionSwitchStatus.Idle, L.SwitchCanceled);
		}
		catch (NotReleasedException ex)
		{
			Log.Info($"还没有发布 Rust 版：{ex.InnerException?.Message}");
			SetState(EditionSwitchStatus.Idle, L.SwitchNotReleased);
		}
		catch (Exception ex)
		{
			Log.Warn("换成 Rust 版失败，留在经典版", ex);
			Fail(ex is InvalidDataException or CryptographicException ? L.SwitchSignatureFailed : L.SwitchFailed(ex.Message));
		}
		finally
		{
			_cancel = null;
		}
	}

	/// <summary>
	/// 备好换回来用的安装包，用和自己同一版本的。没备好就不换，免得换过去以后回不来。
	/// </summary>
	async Task KeepClassicAsync(CancellationToken token)
	{
		SetState(EditionSwitchStatus.KeepingClassic);
		try
		{
			await PrepareAsync(Editions.Mine, Updater.CurrentVersion, null, Path.Combine(Folder, Editions.InstallerName(Editions.Mine, Updater.CurrentVersion)), true, token);
		}
		catch (Exception ex) when (!token.IsCancellationRequested)
		{
			var reason = ex is InvalidDataException or CryptographicException ? L.UpdateSignatureFailed : ex.Message;
			throw new IOException(L.SwitchClassicMissing(Updater.CurrentVersion.ToString(3), reason), ex);
		}
	}

	/// <summary>
	/// 存好设置、整套备份好才启动安装程序，有一样不成就不换。没有换成的话删掉这份备份，它和现在的设置一样。
	/// </summary>
	async Task BackUpAndInstallAsync(Package package, string file)
	{
		SetState(EditionSwitchStatus.BackingUp);
		try
		{
			_manager.SaveForSwitch();
		}
		catch (Exception ex)
		{
			throw new IOException(L.SwitchSettingsUnsaved(AppPaths.SettingsFile, FileReplace.IsHeld(ex) ? null : ex.Message), ex);
		}
		SwitchBackup.Entry backup;
		try
		{
			backup = SwitchBackup.Create(SettingsStore.ToBytes(_manager.Settings), Editions.Mine, Updater.CurrentVersion.ToString(3), Target, package.Version.ToString(3));
		}
		catch (Exception ex)
		{
			throw new IOException(L.SwitchBackupFailed(ex.Message), ex);
		}
		int code;
		try
		{
			// 一直占着直到安装程序结束，核对以后别的程序就改不了它了
			using var held = File.OpenRead(file);
			if (!await Task.Run(() => Verify(Target, package.Version, package, file)))
			{
				throw new InvalidDataException("启动之前再核对一次，安装包变了");
			}
			Log.Info($"开始换成 Rust 版 {package.Version.ToString(3)}");
			SetState(EditionSwitchStatus.Installing);
			code = await _origin.Install(file);
		}
		catch
		{
			SwitchBackup.Delete(backup);
			throw;
		}
		SwitchBackup.Delete(backup);
		if (code == InstallerRun.Declined)
		{
			Log.Info("在管理员确认里取消了换成 Rust 版");
			SetState(EditionSwitchStatus.Idle, L.SwitchDeclined);
			return;
		}
		Log.Warn($"安装程序以 {code} 结束，没有换成 Rust 版 {package.Version.ToString(3)}");
		Fail(L.InstallerExited(code));
	}

	/// <summary>
	/// 依次试镜像和 GitHub 的清单。都没取到时分清是没通过核对、还没有发布，还是连不上。
	/// </summary>
	async Task<(Package Package, bool FromMirror)> FindAsync(CancellationToken token)
	{
		Exception? invalid = null, missing = null, last = null;
		foreach (var (url, mirror) in new[] { ($"{_origin.Mirror}/releases/rust/latest.json", true), ($"{_origin.GitHub}/rust/latest.json", false) })
		{
			if (mirror && _origin.Mirror == null)
			{
				continue;
			}
			try
			{
				using var timeout = CancellationTokenSource.CreateLinkedTokenSource(token);
				timeout.CancelAfter(TimeSpan.FromSeconds(15));
				using var request = new HttpRequestMessage(HttpMethod.Get, url);
				request.Headers.CacheControl = new() { NoCache = true };
				using var response = await _origin.Http.SendAsync(request, HttpCompletionOption.ResponseHeadersRead, timeout.Token);
				response.EnsureSuccessStatusCode();
				await response.Content.LoadIntoBufferAsync(MaxManifestBytes, timeout.Token);
				var package = ParseManifest(await response.Content.ReadAsByteArrayAsync(timeout.Token), _origin.Key());
				Log.Info($"从 {url} 取到 Rust 版 {package.Version.ToString(3)}（{package.Size} 字节）");
				return (package, mirror);
			}
			catch (Exception ex) when (!token.IsCancellationRequested)
			{
				Log.Warn($"从 {url} 取不到 Rust 版的清单", ex);
				if (ex is InvalidDataException or CryptographicException)
				{
					invalid ??= ex;
				}
				// 镜像没有开放匿名读取时，文件不存在也回答 403
				else if (ex is HttpRequestException { StatusCode: HttpStatusCode.NotFound or HttpStatusCode.Forbidden })
				{
					missing ??= ex;
				}
				last = ex is OperationCanceledException ? new TimeoutException(L.RustTrialTimeout, ex) : ex;
			}
		}
		throw invalid ?? (missing != null ? new NotReleasedException(missing) : last!);
	}

	/// <summary>
	/// 清单由发布脚本用安装包的证书签名。它只说版本、大小、摘要和召回的版本，不能指定下载地址和文件名。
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
				var recalled = root.GetProperty("recalled").EnumerateArray().Select(item => item.GetString()).ToList();
				var changes = root.GetProperty("changelog").GetString();
				var signature = Convert.FromBase64String(root.GetProperty("signature").GetString() ?? string.Empty);
				if (Editions.ParseNumber(number) is not { } version || Editions.Of(version) != Target || size is <= 0 or > Updater.MaxInstallerBytes
						|| hash is not { Length: 64 } || !hash.All(char.IsAsciiHexDigitLower) || string.IsNullOrWhiteSpace(changes) || changes.Contains('\r')
						|| !IsRecalledList(recalled, version))
				{
					throw new InvalidDataException("Rust 版的清单字段无效");
				}
				// 开头和经典版、试用版的清单都不同，互相不能冒充
				var payload = string.Create(CultureInfo.InvariantCulture, $"Partita/rust/v1\n{number}\n{size}\n{hash}\n{string.Join(',', recalled)}\n{changes}");
				if (key == null || !key.VerifyData(Encoding.UTF8.GetBytes(payload), signature, HashAlgorithmName.SHA256, RSASignaturePadding.Pkcs1))
				{
					throw new InvalidDataException("Rust 版的清单签名无效");
				}
				return new Package(version, size, hash, recalled.Contains(number));
			}
			catch (Exception ex) when (ex is JsonException or KeyNotFoundException or FormatException or InvalidOperationException)
			{
				throw new InvalidDataException("Rust 版的清单格式无效", ex);
			}
		}
	}

	/// <summary>
	/// 从小到大，不重复，都不高于清单的版本。
	/// </summary>
	static bool IsRecalledList(List<string?> recalled, Version newest)
	{
		if (recalled.Count > MaxRecalled)
		{
			return false;
		}
		Version? previous = null;
		foreach (var item in recalled)
		{
			if (Editions.ParseNumber(item) is not { } version || Editions.Of(version) != Target || version > newest || (previous != null && version <= previous))
			{
				return false;
			}
			previous = version;
		}
		return true;
	}

	/// <summary>
	/// 安装包的地址由程序自己拼，先镜像后 GitHub。
	/// </summary>
	IEnumerable<(string Url, bool Mirror)> Locations(Edition edition, Version version, bool useMirror)
	{
		var number = version.ToString(3);
		var name = Editions.InstallerName(edition, version);
		var (folder, tag) = edition switch
		{
			Edition.Classic => (number, $"v{number}"),
			Edition.Rust => ($"rust/{number}", $"rust-v{number}"),
		};
		if (useMirror && _origin.Mirror != null)
		{
			yield return ($"{_origin.Mirror}/releases/{folder}/{name}", true);
		}
		yield return ($"{_origin.GitHub}/{tag}/{name}", false);
	}

	/// <summary>
	/// 准备好一个安装包。下载过的先核对，没变就直接用。同一种只留刚核对过的这一份。
	/// </summary>
	/// <param name="package">清单里的大小和摘要。备用的经典版安装包没有清单可以对照，为 null。</param>
	async Task PrepareAsync(Edition edition, Version version, Package? package, string file, bool useMirror, CancellationToken token)
	{
		var (downloading, verifying) = package == null ? (EditionSwitchStatus.KeepingClassic, EditionSwitchStatus.KeepingClassic)
				: (EditionSwitchStatus.Downloading, EditionSwitchStatus.Verifying);

		async Task<bool> VerifyAsync()
		{
			SetState(verifying);
			bool valid = await Task.Run(() => Verify(edition, version, package, file), token);
			token.ThrowIfCancellationRequested();
			if (!valid)
			{
				Updater.TryDelete(file);
			}
			return valid;
		}

		if (!File.Exists(file) || !await VerifyAsync())
		{
			Exception? last = null;
			bool ready = false;
			foreach (var (url, mirror) in Locations(edition, version, useMirror))
			{
				Progress = 0;
				SetState(downloading);
				try
				{
					await Updater.DownloadAsync(_origin.Http, url, package?.Size, file, value =>
					{
						Progress = value;
						StateChanged?.Invoke();
					}, token, mirror);
					if (!await VerifyAsync())
					{
						throw new InvalidDataException("下载的安装包没有通过核对");
					}
					ready = true;
					break;
				}
				catch (Exception ex) when (!token.IsCancellationRequested)
				{
					Log.Warn($"从 {url} 下载安装包失败", ex);
					// 没通过核对的优先说，免得被后一个位置的「找不到」盖住
					last = last is InvalidDataException ? last : ex is OperationCanceledException ? new TimeoutException(L.RustTrialTimeout, ex) : ex;
				}
			}
			if (!ready)
			{
				throw last!;
			}
		}
		foreach (var other in Directory.EnumerateFiles(Folder, Editions.InstallerPrefix(edition) + "*.exe").Where(f => !PathUtil.AreEqual(f, file)))
		{
			Updater.TryDelete(other);
		}
	}

	bool Verify(Edition edition, Version version, Package? package, string file)
	{
		using var stream = File.OpenRead(file);
		if (package != null && (stream.Length != package.Size || Convert.ToHexStringLower(SHA256.HashData(stream)) != package.Sha256))
		{
			return false;
		}
		return _origin.IsSigned(file) && Updater.IsInstaller(file, edition, version);
	}
}
