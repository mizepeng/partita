using System.Collections.Concurrent;
using System.Diagnostics;
using System.Globalization;
using System.IO.Pipelines;
using System.Net;
using System.Net.Http;
using System.Reflection;
using System.Runtime.InteropServices;
using System.Security.Cryptography;
using System.Text;
using System.Text.Json;
using System.Text.Json.Nodes;
using System.Windows;
using System.Windows.Controls;
using System.Windows.Controls.Primitives;
using System.Windows.Media;
using System.Windows.Media.Imaging;
using System.Windows.Threading;
using MyDesktop.Core;
using MyDesktop.Models;
using MyDesktop.Services;
using MyDesktop.Views;

namespace MyDesktop.Tests;

/// <summary>
/// 经典版换成 Rust 版的后台测试：签名清单、下载和核对、备用安装包、备份、启动安装程序、各种没成的情况、换回来以后的第一次启动、恢复换版本前的设置。
/// 下载来源和签名用假的，不联网；安装包用小程序代替（StandIn.cs），不安装任何东西。
/// 窗口只建在测试自己的非输入桌面上，不接管桌面。由 Test-EditionSwitch.ps1 编译运行，参数是临时目录、界面语言（zh/en）和输出目录。
/// </summary>
internal static class EditionSwitchChecks
{
	[DllImport("user32", CharSet = CharSet.Unicode, SetLastError = true)]
	static extern IntPtr CreateDesktop(string name, IntPtr device, IntPtr mode, int flags, uint access, IntPtr security);

	[DllImport("user32", SetLastError = true)]
	static extern bool SetThreadDesktop(IntPtr desktop);

	[DllImport("user32")]
	static extern bool CloseDesktop(IntPtr desktop);

	const string Mirror = "https://mirror.test/partita";
	const string GitHub = "https://github.test/download";
	const string MirrorList = $"{Mirror}/releases/rust/latest.json";
	const string GitHubList = $"{GitHub}/rust/latest.json";
	const string RustName = "Partita-Rust-Setup-2.0.0.exe";
	const string MirrorRust = $"{Mirror}/releases/rust/2.0.0/{RustName}";
	const string GitHubRust = $"{GitHub}/rust-v2.0.0/{RustName}";
	static readonly string Current = Updater.CurrentVersion.ToString(3);
	static readonly string ClassicName = $"Partita-Setup-{Current}.exe";
	static readonly string MirrorClassic = $"{Mirror}/releases/{Current}/{ClassicName}";
	static readonly string GitHubClassic = $"{GitHub}/v{Current}/{ClassicName}";

	static readonly List<string> Lines = [];
	static readonly RSA Signer = RSA.Create(2048);
	static int _failed;
	static string _work = "";
	static string _output = "";
	static string _language = "";
	static byte[] _rust = [];
	static byte[] _classic = [];
	static byte[] _preview = [];

	static string Folder => Path.Combine(AppPaths.DataDir, "Switch");

	static string RustFile => Path.Combine(Folder, RustName);

	static string ClassicFile => Path.Combine(Folder, ClassicName);

	static string Backups => Path.Combine(AppPaths.DataDir, "backups");

	[STAThread]
	static int Main(string[] args)
	{
		if (args is not [var work, var language, var output] || !Directory.Exists(work))
		{
			return 2;
		}
		_work = work;
		_language = language;
		_output = Directory.CreateDirectory(output).FullName;
		_rust = File.ReadAllBytes(Path.Combine(work, "rust.exe"));
		_classic = File.ReadAllBytes(Path.Combine(work, "classic.exe"));
		_preview = File.ReadAllBytes(Path.Combine(work, "preview.exe"));
		Log.Init(Directory.CreateDirectory(Path.Combine(work, $"log-{language}")).FullName);
		var desktop = CreateDesktop($"EditionSwitch-{Guid.NewGuid():N}", IntPtr.Zero, IntPtr.Zero, 0, 0x01ff, IntPtr.Zero);
		var thread = new Thread(() =>
		{
			try
			{
				if (desktop == IntPtr.Zero || !SetThreadDesktop(desktop))
				{
					throw new System.ComponentModel.Win32Exception(Marshal.GetLastWin32Error());
				}
				L.Init(language == "en" ? UiLanguage.English : UiLanguage.Chinese);
				Run();
			}
			catch (Exception ex)
			{
				Check(false, $"意外的异常：{ex}");
			}
		});
		thread.SetApartmentState(ApartmentState.STA);
		thread.Start();
		thread.Join();
		CloseDesktop(desktop);
		Lines.Add(_failed == 0 ? "全部通过" : $"不符 {_failed} 项");
		File.WriteAllLines(Path.Combine(_output, $"result-{language}.log"), Lines);
		return _failed == 0 ? 0 : 1;
	}

	static void Run()
	{
		var app = new Application { ShutdownMode = ShutdownMode.OnExplicitShutdown };
		app.Resources.MergedDictionaries.Add(new ResourceDictionary { Source = new Uri("/MyDesktop;component/Themes/FenceStyles.xaml", UriKind.Relative) });
		app.Startup += async (_, _) =>
		{
			(string Name, Func<Task> Run)[] checks =
			[
				("两版的编号和上次运行的版本", Numbers),
				("签名清单", Manifests),
				("换过去的每一步", Steps),
				("换下载位置", Fallbacks),
				("还没有发布、暂停提供、连不上", NotAvailable),
				("没通过就留在经典版", Refusals),
				("取消", Cancels),
				("启动安装程序和它的退出码", Installers),
				("自动更新点「否」、只认经典版", Updates),
				("设置存不进去就不换", Unsaved),
				("换版本前的备份", BackupFiles),
				("备份写坏、被占着、时间不对", BackupTroubles),
				("启动时配置文件被占着", BusySettings),
				("换回来以后的第一次启动", Arrivals),
				("恢复换版本前的设置", Restores),
				("关于页的卡片", Cards),
			];
			for (int i = 0; i < checks.Length; i++)
			{
				AppPaths.UseDataDir(Directory.CreateDirectory(Path.Combine(_work, $"data-{_language}-{i}")).FullName);
				Lines.Add($"== {checks[i].Name}");
				try
				{
					// 卡住的一项不拖住后面的
					await checks[i].Run().WaitAsync(TimeSpan.FromSeconds(30));
				}
				catch (Exception ex)
				{
					Check(false, $"意外的异常：{ex}");
				}
			}
			app.Shutdown();
		};
		app.Run();
	}

	static void Check(bool passed, string what)
	{
		Lines.Add($"{(passed ? "通过" : "不符")}：{what}");
		if (!passed)
		{
			_failed++;
		}
	}

	#region 假的下载来源和安装程序

	/// <summary>
	/// 按地址给出准备好的内容，记下问过哪些地址。没准备的地址是 404。
	/// </summary>
	sealed class Server : HttpMessageHandler
	{
		public readonly Dictionary<string, Func<CancellationToken, Task<HttpResponseMessage>>> Answers = [];
		public readonly ConcurrentQueue<string> Asked = new();

		public Server Put(string url, byte[] content)
		{
			Answers[url] = _ => Task.FromResult(new HttpResponseMessage(HttpStatusCode.OK) { Content = new ByteArrayContent(content) });
			return this;
		}

		public Server Refuse(string url, HttpStatusCode code)
		{
			Answers[url] = _ => Task.FromResult(new HttpResponseMessage(code));
			return this;
		}

		public Server Break(string url)
		{
			Answers[url] = _ => throw new HttpRequestException("连不上");
			return this;
		}

		/// <summary>
		/// 两处都发布好了。
		/// </summary>
		public Server Release(byte[]? list = null)
		{
			list ??= Manifest();
			return Put(MirrorList, list).Put(GitHubList, list).Put(MirrorRust, _rust).Put(GitHubRust, _rust).Put(MirrorClassic, _classic).Put(GitHubClassic, _classic);
		}

		protected override Task<HttpResponseMessage> SendAsync(HttpRequestMessage request, CancellationToken token)
		{
			var url = request.RequestUri!.ToString();
			Asked.Enqueue(url);
			return Answers.TryGetValue(url, out var answer) ? answer(token) : Task.FromResult(new HttpResponseMessage(HttpStatusCode.NotFound));
		}

		/// <summary>
		/// 问过的地址，写成「镜像清单」「GitHub Rust」这样，方便核对。
		/// </summary>
		public string Requests => string.Join('、', Asked.Select(url => (url.StartsWith(Mirror, StringComparison.Ordinal) ? "镜像" : "GitHub")
				+ (url.EndsWith("latest.json", StringComparison.Ordinal) ? "清单" : url.EndsWith(RustName, StringComparison.Ordinal) ? "Rust" : "经典")));
	}

	/// <summary>
	/// 先给一半，放行以后才给剩下的，用来停在下载到一半的时候。
	/// </summary>
	static Func<CancellationToken, Task<HttpResponseMessage>> Half(byte[] program, Task release)
	{
		return token =>
		{
			var pipe = new Pipe(new PipeOptions(pauseWriterThreshold: 0));
			_ = Task.Run(async () =>
			{
				await pipe.Writer.WriteAsync(program.AsMemory(0, program.Length / 2));
				await release;
				await pipe.Writer.WriteAsync(program.AsMemory(program.Length / 2));
				await pipe.Writer.CompleteAsync();
			}, token);
			var content = new StreamContent(pipe.Reader.AsStream());
			content.Headers.ContentLength = program.Length;
			return Task.FromResult(new HttpResponseMessage(HttpStatusCode.OK) { Content = content });
		};
	}

	static RSA PublicKey()
	{
		var key = RSA.Create();
		key.ImportParameters(Signer.ExportParameters(false));
		return key;
	}

	static string Hash(byte[] content) => Convert.ToHexStringLower(SHA256.HashData(content));

	static byte[] Manifest(string version = "2.0.0", long? size = null, string? hash = null, string[]? recalled = null, string changes = "## 2.0.0（2027-02-01）\n- 新增：第一版",
			string prefix = "Partita/rust/v1", RSA? signer = null)
	{
		recalled ??= [];
		var length = size ?? _rust.Length;
		var sha256 = hash ?? Hash(_rust);
		var payload = string.Create(CultureInfo.InvariantCulture, $"{prefix}\n{version}\n{length}\n{sha256}\n{string.Join(',', recalled)}\n{changes}");
		var signature = (signer ?? Signer).SignData(Encoding.UTF8.GetBytes(payload), HashAlgorithmName.SHA256, RSASignaturePadding.Pkcs1);
		return JsonSerializer.SerializeToUtf8Bytes(new { version, size = length, sha256, recalled, changelog = changes, signature = Convert.ToBase64String(signature) });
	}

	static AppSettings NewSettings() => new() { GlassAutoCapture = false, HardwareAcceleration = false, DoubleClickToHide = false, DrawToCreate = false, LastRunVersion = Current };

	/// <summary>
	/// 走一遍换版本，记下经过的状态、启动安装程序时的情形和最后的结果。
	/// </summary>
	sealed class Attempt
	{
		public readonly FenceManager Manager = new(NewSettings());
		public readonly EditionSwitch Switch;
		public readonly List<EditionSwitchStatus> Steps = [];
		public readonly List<string> Installed = [];
		public EditionSwitch.Package? Asked;
		public SwitchBackup.Entry? BackupAtInstall;

		public Attempt(Server server, Func<string, bool>? signed = null, Func<string, Task<int>>? install = null)
		{
			Switch = new EditionSwitch(Manager, Origin(server, signed, async file =>
			{
				Installed.Add(file);
				BackupAtInstall = SwitchBackup.List().FirstOrDefault();
				return install == null ? InstallerRun.Declined : await install(file);
			}));
			Switch.StateChanged += () =>
			{
				if (Steps.Count == 0 || Steps[^1] != Switch.Status)
				{
					Steps.Add(Switch.Status);
				}
			};
		}

		public string Path => string.Join(' ', Steps);

		public async Task<Attempt> Run(bool agree = true)
		{
			await Switch.BeginAsync(package =>
			{
				Asked = package;
				return agree;
			});
			return this;
		}

		/// <summary>
		/// 留在经典版：没有启动安装程序，没有留下备份，能再点一次。
		/// </summary>
		public bool Stayed(EditionSwitchStatus status, string message)
		{
			return Switch.Status == status && Switch.Message == message && !Switch.IsBusy && Installed.Count == 0 && SwitchBackup.List().Count == 0;
		}
	}

	static EditionSwitch.Origin Origin(Server server, Func<string, bool>? signed, Func<string, Task<int>> install)
	{
		return new(new HttpClient(server), Mirror, GitHub, PublicKey, signed ?? (_ => true), install);
	}

	static async Task Until(Func<bool> condition)
	{
		var deadline = DateTime.UtcNow.AddSeconds(10);
		while (!condition())
		{
			if (DateTime.UtcNow > deadline)
			{
				throw new TimeoutException("等了 10 秒没有等到");
			}
			await Task.Delay(20);
		}
	}

	static T Private<T>(object target, string method, params object?[] arguments)
	{
		return (T)target.GetType().GetMethod(method, BindingFlags.NonPublic | BindingFlags.Instance)!.Invoke(target, arguments)!;
	}

	#endregion

	static Task Numbers()
	{
		var mine = Updater.CurrentVersion;
		Check(Editions.Of(mine) == Editions.Mine && Editions.Of(new(1, 99, 0)) == Edition.Classic
						&& Editions.Of(new(2, 0, 0)) == Edition.Rust && Editions.Of(new(3, 1, 0)) == Edition.Rust,
				$"主版本号 1 是经典版，2 和以上是 Rust 版，本程序是 {mine}");
		Check(Editions.ParseNumber("2.0.1") == new Version(2, 0, 1)
						&& new[] { "2.0", "2.0.1.0", "2.00.1", " 2.0.1", "v2.0.1", "", null }.All(text => Editions.ParseNumber(text) == null),
				"只认三段、没有多余的零的版本号");
		Check(FileVersionInfo.GetVersionInfo(Environment.ProcessPath!).ProductName == Editions.ProductName(Edition.Classic), "本程序的产品名称和约定的一样");
		(string? Last, bool First, bool Upgraded, bool Switched, string What)[] cases =
		[
			("2.0.0", false, false, true, "从 Rust 版换回来，不说已更新"),
			("2.5.3", false, false, true, "从更新的 Rust 版换回来也一样"),
			("1.0.3", false, true, false, "从旧的经典版更新"),
			(Current, false, false, false, "同一版再次启动"),
			("1.999.0", false, false, false, "装回旧的经典版不说已更新"),
			(null, false, true, false, "1.0.2 及以前没有记录，算更新"),
			(null, true, false, false, "第一次使用什么都不说"),
		];
		foreach (var (last, first, upgraded, switched, what) in cases)
		{
			Check(FenceManager.CompareLastRun(last, mine, first) == (upgraded, switched), $"{what}（上次 {last ?? "没有"}）");
		}
		return Task.CompletedTask;
	}

	static Task Manifests()
	{
		var hash = Hash(_rust);
		var package = EditionSwitch.ParseManifest(Manifest("2.0.1", 5, hash, ["2.0.0"]), PublicKey());
		Check(package == new EditionSwitch.Package(new(2, 0, 1), 5, hash, false), $"签过名的清单读得出来：{package}");
		Check(EditionSwitch.ParseManifest(Manifest("2.0.1", 5, hash, ["2.0.0", "2.0.1"]), PublicKey()).Recalled, "这一版自己也在召回的名单里");

		using var forger = RSA.Create(2048);
		var good = Encoding.UTF8.GetString(Manifest("2.0.1", 1234, hash, ["2.0.0"]));
		var bad = new (string What, byte[] Content)[]
		{
			("版本改过", Encoding.UTF8.GetBytes(good.Replace("\"2.0.1\"", "\"2.0.2\""))),
			("大小改过", Encoding.UTF8.GetBytes(good.Replace("1234", "1235"))),
			("摘要改过", Encoding.UTF8.GetBytes(good.Replace(hash, new string('0', 64)))),
			("召回的版本被拿掉", Encoding.UTF8.GetBytes(good.Replace("[\"2.0.0\"]", "[]"))),
			("更新日志改过", Encoding.UTF8.GetBytes(good.Replace("2027-02-01", "2027-02-02"))),
			("别的密钥签的", Manifest(signer: forger)),
			("按经典版清单的开头签的", Manifest(prefix: "Partita/updates/v1")),
			("按试用版清单的开头签的", Manifest(prefix: "Partita/rust-preview/v1")),
			("版本是经典版的", Manifest("1.99.0")),
			("版本只有两段", Manifest("2.0")),
			("版本前面有零", Manifest("2.00.0")),
			("版本里有路径", Manifest("../2.0.0")),
			("大小是零", Manifest(size: 0)),
			("大得不像话", Manifest(size: 200L * 1024 * 1024 + 1)),
			("摘要短了", Manifest(hash: hash[1..])),
			("摘要是大写", Manifest(hash: hash.ToUpperInvariant())),
			("更新日志是空的", Manifest(changes: " ")),
			("更新日志里有回车符", Manifest(changes: "## 2.0.0\r\n- 新增")),
			("召回的版本比这一版新", Manifest(recalled: ["2.0.1"])),
			("召回的版本没有按顺序", Manifest("2.0.5", recalled: ["2.0.2", "2.0.1"])),
			("召回的版本重复", Manifest("2.0.5", recalled: ["2.0.2", "2.0.2"])),
			("召回的版本是经典版", Manifest(recalled: ["1.28.0"])),
			("召回的版本太多", Manifest("2.200.0", recalled: [.. Enumerable.Range(0, 101).Select(i => $"2.{i}.0")])),
			("没有召回的名单", Without(good, "recalled")),
			("没有更新日志", Without(good, "changelog")),
			("没有签名", Without(good, "signature")),
			("签名不是 Base64", Encoding.UTF8.GetBytes(good[..good.IndexOf("\"signature\"", StringComparison.Ordinal)] + "\"signature\":\"!\"}")),
			("大小写成文字", Encoding.UTF8.GetBytes(good.Replace("1234", "\"1234\""))),
			("不是 JSON", "<html>"u8.ToArray()),
			("空的", []),
		};
		foreach (var (what, content) in bad)
		{
			Check(IsInvalid(() => EditionSwitch.ParseManifest(content, PublicKey())), $"拒绝清单：{what}");
		}
		Check(IsInvalid(() => EditionSwitch.ParseManifest(Manifest(), null)), "没有公钥时一律拒绝");
		return Task.CompletedTask;
	}

	static byte[] Without(string manifest, string field)
	{
		var node = JsonNode.Parse(manifest)!.AsObject();
		node.Remove(field);
		return Encoding.UTF8.GetBytes(node.ToJsonString());
	}

	static bool IsInvalid(Action action)
	{
		try
		{
			action();
			return false;
		}
		catch (InvalidDataException)
		{
			return true;
		}
	}

	static async Task Steps()
	{
		Directory.CreateDirectory(Folder);
		string[] old = ["Partita-Rust-Setup-1.9.9.exe", "Partita-Setup-1.0.0.exe"];
		foreach (var name in old)
		{
			File.WriteAllText(Path.Combine(Folder, name), "旧的一份");
		}
		File.WriteAllText(Path.Combine(AppPaths.DataDir, "sponsor-license.json"), "激活码");
		var server = new Server().Release();
		var run = new Attempt(server);
		run.Manager.Settings.Fences.Add(new FenceSettings { Title = "还没存盘的分区" });
		await run.Run();
		Check(run.Path == "Checking Idle Downloading Verifying KeepingClassic BackingUp Installing Idle", $"经过的状态：{run.Path}");
		Check(run.Asked == new EditionSwitch.Package(new(2, 0, 0), _rust.Length, Hash(_rust), false), "下载前问的是清单里的这一版");
		Check(server.Requests == "镜像清单、镜像Rust、镜像经典", $"都从镜像下载，先 Rust 版再备用的经典版：{server.Requests}");
		Check(run.Installed is [var file] && file == RustFile && File.ReadAllBytes(file).SequenceEqual(_rust), "启动的是核对过的 Rust 版安装包");
		Check(File.ReadAllBytes(ClassicFile).SequenceEqual(_classic), "备好了和自己同一版本的经典版安装包");
		Check(Directory.GetFiles(Folder).Select(Path.GetFileName).Order().SequenceEqual([RustName, ClassicName]), "同一种安装包只留这一份，没有下载到一半的文件");
		Check(run.BackupAtInstall is { From: Edition.Classic, To: Edition.Rust, ToVersion: "2.0.0" } backup && backup.FromVersion == Current
				&& backup.Files.Select(item => item.Name).SequenceEqual(["settings.json", "sponsor-license.json"]), "启动安装程序之前已经整套备份");
		Check(SettingsStore.Load(out _).Fences is [{ Title: "还没存盘的分区" }], "启动之前把现在的设置存了盘，Rust 版读到的是最新的");
		Check(run.Switch is { Status: EditionSwitchStatus.Idle, IsBusy: false } && run.Switch.Message == L.SwitchDeclined && SwitchBackup.List().Count == 0,
				"管理员确认点「否」：留在经典版，刚写的备份不留");

		server.Asked.Clear();
		run = await new Attempt(server).Run();
		Check(server.Requests == "镜像清单" && run.Installed.Count == 1, $"再点一次时，核对过的安装包直接用：{server.Requests}");
		File.WriteAllBytes(RustFile, _preview);
		File.WriteAllBytes(ClassicFile, _rust);
		server.Asked.Clear();
		run = await new Attempt(server).Run();
		Check(server.Requests == "镜像清单、镜像Rust、镜像经典" && File.ReadAllBytes(RustFile).SequenceEqual(_rust) && File.ReadAllBytes(ClassicFile).SequenceEqual(_classic),
				"留着的安装包被换过就重新下载");

		Directory.Delete(Folder, true);
		server.Asked.Clear();
		run = await new Attempt(server).Run(agree: false);
		Check(run.Path == "Checking Idle" && run.Switch.Message == null && run.Installed.Count == 0 && server.Requests == "镜像清单" && !Directory.Exists(Folder), "没同意就什么都不下载");
	}

	static async Task Fallbacks()
	{
		var server = new Server().Release().Refuse(MirrorList, HttpStatusCode.Forbidden);
		var run = await new Attempt(server).Run();
		Check(run.Installed.Count == 1 && server.Requests == "镜像清单、GitHub清单、GitHubRust、镜像经典", $"镜像没开放 Rust 版时从 GitHub 下载，经典版仍用镜像：{server.Requests}");

		Directory.Delete(Folder, true);
		var broken = _rust.ToArray();
		broken[^1] ^= 1;
		server = new Server().Release().Put(MirrorRust, broken).Put(MirrorClassic, _preview);
		run = await new Attempt(server).Run();
		Check(run.Installed.Count == 1 && server.Requests == "镜像清单、镜像Rust、GitHubRust、镜像经典、GitHub经典", $"镜像上的文件不对就从 GitHub 下载：{server.Requests}");
		Check(File.ReadAllBytes(RustFile).SequenceEqual(_rust) && File.ReadAllBytes(ClassicFile).SequenceEqual(_classic), "留下的两个安装包都是好的");

		Directory.Delete(Folder, true);
		server = new Server().Release().Put(MirrorList, Manifest(prefix: "Partita/updates/v1"));
		run = await new Attempt(server).Run();
		Check(run.Installed.Count == 1 && server.Requests.StartsWith("镜像清单、GitHub清单、GitHubRust", StringComparison.Ordinal), $"镜像的清单签名不对就用 GitHub 的：{server.Requests}");
	}

	static async Task NotAvailable()
	{
		var run = await new Attempt(new Server()).Run();
		Check(run.Stayed(EditionSwitchStatus.Idle, L.SwitchNotReleased) && run.Asked == null, $"两处都没有：{run.Switch.Message}");
		run = await new Attempt(new Server().Refuse(MirrorList, HttpStatusCode.Forbidden)).Run();
		Check(run.Stayed(EditionSwitchStatus.Idle, L.SwitchNotReleased), "镜像没开放匿名读取（403）、GitHub 没有，也是还没有发布");
		run = await new Attempt(new Server().Break(GitHubList)).Run();
		Check(run.Stayed(EditionSwitchStatus.Idle, L.SwitchNotReleased), "镜像明确没有、GitHub 连不上，也是还没有发布");
		run = await new Attempt(new Server().Break(MirrorList).Break(GitHubList)).Run();
		Check(run.Stayed(EditionSwitchStatus.Failed, L.SwitchFailed("连不上")), $"都连不上不说没有发布：{run.Switch.Message}");
		run = await new Attempt(new Server().Put(MirrorList, "{}"u8.ToArray())).Run();
		Check(run.Stayed(EditionSwitchStatus.Failed, L.SwitchSignatureFailed), $"有清单但是不对：{run.Switch.Message}");

		var server = new Server().Release(Manifest(recalled: ["2.0.0"]));
		run = await new Attempt(server).Run();
		Check(run.Stayed(EditionSwitchStatus.Idle, L.SwitchPaused) && run.Asked == null && server.Requests == "镜像清单", $"最新的一版已经召回：{run.Switch.Message}");
		Check(!Directory.Exists(Folder) && !Directory.Exists(Backups), "以上都没有下载，也没有备份");
	}

	static async Task Refusals()
	{
		var settings = Path.Combine(AppPaths.DataDir, "settings.json");
		File.WriteAllText(settings, "{\"Fences\":[]}");
		async Task Refused(Server server, string message, string what, Func<string, bool>? signed = null)
		{
			var run = await new Attempt(server, signed).Run();
			Check(run.Stayed(EditionSwitchStatus.Failed, message) && File.ReadAllText(settings) == "{\"Fences\":[]}", $"{what}：{run.Switch.Message}");
		}
		var broken = _rust.ToArray();
		broken[^1] ^= 1;
		await Refused(new Server().Release().Put(MirrorRust, broken).Put(GitHubRust, broken), L.SwitchSignatureFailed, "两处下载的都不对");
		Check(!File.Exists(RustFile), "没通过核对的安装包不留");
		await Refused(new Server().Release().Refuse(MirrorRust, HttpStatusCode.NotFound).Break(GitHubRust), L.SwitchFailed("连不上"), "有清单却下载不了，不说还没有发布");
		await Refused(new Server().Release(), L.SwitchSignatureFailed, "不是发布者签名的", _ => false);
		await Refused(new Server().Release(), L.SwitchSignatureFailed, "真的签名检查也不认没签过名的", Updater.IsSignedByPublisher);
		foreach (var (other, what) in new[] { (_classic, "清单指着经典版的安装包"), (_preview, "清单指着试用版") })
		{
			await Refused(new Server().Release(Manifest(size: other.Length, hash: Hash(other))).Put(MirrorRust, other).Put(GitHubRust, other), L.SwitchSignatureFailed, what);
		}
		var next = Manifest("2.0.1");
		await Refused(new Server().Put(MirrorList, next).Put(MirrorRust.Replace("2.0.0", "2.0.1"), _rust), L.SwitchSignatureFailed, "安装包的版本和清单对不上");

		await Refused(new Server().Release().Refuse(MirrorClassic, HttpStatusCode.NotFound).Break(GitHubClassic), L.SwitchFailed(L.SwitchClassicMissing(Current, "连不上")),
				"备不好换回来用的经典版就不换");
		await Refused(new Server().Release().Put(MirrorClassic, _rust).Put(GitHubClassic, _rust), L.SwitchFailed(L.SwitchClassicMissing(Current, L.UpdateSignatureFailed)),
				"备用的安装包其实是 Rust 版");

		File.WriteAllText(Backups, "占住备份文件夹的名字");
		var run = await new Attempt(new Server().Release()).Run();
		Check(run.Switch is { Status: EditionSwitchStatus.Failed, IsBusy: false } && run.Installed.Count == 0
						&& run.Path.EndsWith("BackingUp Failed", StringComparison.Ordinal), $"备份不了就不换：{run.Switch.Message}");
		File.Delete(Backups);
	}

	static async Task Cancels()
	{
		foreach (var (url, status, requests) in new[]
		{
			(MirrorList, EditionSwitchStatus.Checking, "镜像清单"), (MirrorRust, EditionSwitchStatus.Downloading, "镜像清单、镜像Rust"),
			(MirrorClassic, EditionSwitchStatus.KeepingClassic, "镜像清单、镜像Rust、镜像经典"),
		})
		{
			var server = new Server().Release();
			server.Answers[url] = async token =>
			{
				await Task.Delay(Timeout.Infinite, token);
				throw new UnreachableException();
			};
			var run = new Attempt(server);
			var task = run.Run();
			await Until(() => server.Asked.Contains(url));
			Check(run.Switch.Status == status && run.Switch.CanCancel, $"停在 {status} 时能取消");
			await run.Switch.BeginAsync(_ => throw new UnreachableException());
			run.Switch.Cancel();
			await task;
			Check(run.Stayed(EditionSwitchStatus.Idle, L.SwitchCanceled) && server.Requests == requests, $"取消以后留在经典版，不再试别的位置：{server.Requests}");
		}

		var never = new TaskCompletionSource();
		var half = new Server().Release();
		half.Answers[MirrorRust] = Half(_rust, never.Task);
		File.Delete(RustFile);
		var stopped = new Attempt(half);
		var running = stopped.Run();
		await Until(() => stopped.Switch.Progress > 0.4);
		Check(File.Exists(RustFile + ".part"), $"下载到一半：{stopped.Switch.Progress:0.00}");
		stopped.Switch.Cancel();
		await running;
		never.SetResult();
		Check(stopped.Stayed(EditionSwitchStatus.Idle, L.SwitchCanceled) && !File.Exists(RustFile) && !File.Exists(RustFile + ".part"), "下载到一半的文件不留");
	}

	/// <summary>
	/// 真的启动代替安装包的小程序，核对参数和各种退出码。
	/// </summary>
	static async Task Installers()
	{
		Task<int> Install(string file) => InstallerRun.RunAsync(file, InstallerRun.SwitchArguments);
		var server = new Server().Release();
		foreach (var (code, status, message) in new[]
		{
			(2, EditionSwitchStatus.Idle, L.SwitchDeclined), (7, EditionSwitchStatus.Failed, L.InstallerExited(7)), (0, EditionSwitchStatus.Failed, L.InstallerExited(0)),
		})
		{
			File.WriteAllText(Path.Combine(Directory.CreateDirectory(Folder).FullName, "exit-code"), code.ToString(CultureInfo.InvariantCulture));
			var run = await new Attempt(server, install: Install).Run();
			Check(run.Switch.Status == status && run.Switch.Message == message && SwitchBackup.List().Count == 0, $"安装程序以 {code} 结束：{run.Switch.Message}");
		}
		var line = "/VERYSILENT /SUPPRESSMSGBOXES /NORESTART /autoupdate=1 /LOG";
		Check(File.ReadAllLines(RustFile + ".log") is [var first, _, _] && first == line, "启动参数和约定的一样");

		var broken = await new Attempt(server, install: _ => throw new IOException("打不开")).Run();
		Check(broken.Switch.Status == EditionSwitchStatus.Failed && broken.Switch.Message == L.SwitchFailed("打不开") && SwitchBackup.List().Count == 0,
				$"安装程序启动不了：{broken.Switch.Message}");

		var locked = false;
		var held = await new Attempt(server, install: file =>
		{
			try
			{
				File.Delete(file);
			}
			catch (IOException)
			{
				locked = true;
			}
			return Task.FromResult(InstallerRun.Declined);
		}).Run();
		Check(locked && File.Exists(RustFile) && held.Switch.Status == EditionSwitchStatus.Idle, "等管理员确认时，核对过的安装包不能被换掉");
	}

	static async Task Updates()
	{
		var manager = new FenceManager(NewSettings());
		typeof(FenceManager).GetField("_settingsWindow", BindingFlags.NonPublic | BindingFlags.Instance)!.SetValue(manager,
				System.Runtime.CompilerServices.RuntimeHelpers.GetUninitializedObject(typeof(SettingsWindow)));
		var release = new Updater.Release(new(1, 99, 0), "v1.99.0", "", "Partita-Setup-1.99.0.exe", "", 1);
		var file = Path.Combine(AppPaths.DataDir, "update.exe");
		File.WriteAllBytes(file, _classic);
		foreach (var (code, status, message) in new[] { (2, UpdateStatus.Available, L.UpdateInstallCanceled), (5, UpdateStatus.Failed, L.InstallerExited(5)) })
		{
			File.WriteAllText(Path.Combine(AppPaths.DataDir, "exit-code"), code.ToString(CultureInfo.InvariantCulture));
			await Private<Task>(manager.Updater, "RunInstallerAsync", release, file);
			Check(manager.Updater.Status == status && manager.Updater.Message == message && manager.Updater.Latest == release && !manager.Updater.IsInstalling,
					$"更新的安装程序以 {code} 结束，还能再点「立即更新」：{manager.Updater.Message}");
		}
		Check(File.ReadAllLines(file + ".log") is ["/VERYSILENT /SUPPRESSMSGBOXES /NORESTART /autoupdate=1", _], "自动更新的启动参数没有变");

		var rust = Path.Combine(AppPaths.DataDir, "rust.exe");
		File.WriteAllBytes(rust, _rust);
		Check(Updater.IsInstaller(file, Edition.Classic, Updater.CurrentVersion) && !Updater.IsInstaller(rust, Edition.Classic, new(2, 0, 0))
						&& Updater.IsInstaller(rust, Edition.Rust, new(2, 0, 0)),
				"自动更新按产品名称只认经典版的安装包");
		foreach (var (tag, expected) in new[] { ("rust-v2.0.0", false), ("v2.0.0", false), ("v1.99.0", true) })
		{
			var find = typeof(Updater).GetMethod("FetchGitHubAsync", BindingFlags.NonPublic | BindingFlags.Static)!;
			var found = await (Task<Updater.Release?>)find.Invoke(null, [new HttpClient(new LatestPage(tag)), false])!;
			Check((found != null) == expected, $"GitHub 的 latest 是 {tag} 时{(expected ? "当成更新" : "不当成更新")}");
		}
	}

	/// <summary>
	/// 假的 GitHub：latest 跳转到指定的标签，里面的安装包都在。
	/// </summary>
	sealed class LatestPage(string tag) : HttpMessageHandler
	{
		protected override Task<HttpResponseMessage> SendAsync(HttpRequestMessage request, CancellationToken token)
		{
			var url = request.RequestUri!.ToString();
			var response = new HttpResponseMessage(HttpStatusCode.OK) { Content = new ByteArrayContent(new byte[5]), RequestMessage = request };
			if (url.EndsWith("/releases/latest", StringComparison.Ordinal) && !url.Contains("api.github.com", StringComparison.Ordinal))
			{
				response.RequestMessage = new HttpRequestMessage(HttpMethod.Head, $"https://github.com/{Updater.Repo}/releases/tag/{tag}");
			}
			else if (url.Contains("api.github.com", StringComparison.Ordinal))
			{
				var number = tag[(tag.IndexOf('v') + 1)..];
				var name = $"Partita-Setup-{number}.exe";
				var assets = new[] { new { name, browser_download_url = url, size = 5 } };
				response.Content = new StringContent(JsonSerializer.Serialize(new { tag_name = tag, body = "", assets }));
			}
			return Task.FromResult(response);
		}
	}

	static async Task BackupFiles()
	{
		string[] others = ["shortcut-categories.json", "sponsor-license.json", "usage.json", "file-search.json"];
		foreach (var name in others.Append("app.log"))
		{
			File.WriteAllText(Path.Combine(AppPaths.DataDir, name), $"{name} 的内容");
		}
		var settings = NewSettings();
		settings.Fences.Add(new FenceSettings { Title = "工作" });
		var content = SettingsStore.ToBytes(settings);
		var entry = SwitchBackup.Create(content, Edition.Classic, Current, Edition.Rust, "2.0.0");
		Check(Path.GetFileName(entry.Folder) is { Length: 26 } folder && folder.EndsWith("-Switch", StringComparison.Ordinal)
						&& Path.GetDirectoryName(entry.Folder) == Backups, $"文件夹的名字：{Path.GetFileName(entry.Folder)}");
		Check(Directory.GetFiles(entry.Folder).Select(Path.GetFileName).Order().SequenceEqual(others.Append("settings.json").Append("switch.json").Order()), "该备份的都在，日志不备份");
		var manifest = JsonNode.Parse(File.ReadAllText(Path.Combine(entry.Folder, "switch.json")))!;
		Check((int)manifest["format"]! == 1 && (string)manifest["from"]! == "classic" && (string)manifest["fromVersion"]! == Current
						&& (string)manifest["to"]! == "rust" && (string)manifest["toVersion"]! == "2.0.0"
				&& DateTimeOffset.TryParse((string)manifest["time"]!, out _) && manifest["files"]!.AsArray() is { Count: 5 } files && (string)files[0]!["name"]! == "settings.json"
				&& (long)files[0]!["size"]! == content.Length && (string)files[0]!["sha256"]! == Hash(content), "switch.json 的写法和约定的一样");
		Check(SwitchBackup.Read(entry).Settings.Fences is [{ Title: "工作" }], "读得回来");
		Check(SettingsBackup.List().Count == 0, "平时的备份列表里不出现");
		Check(SwitchBackup.List() is [var listed] && listed.Text == L.SwitchBackupText(Edition.Classic, Current, Edition.Rust, "2.0.0"), $"列出来写着：{entry.Text}");

		File.WriteAllText(Path.Combine(entry.Folder, "usage.json"), "改过");
		Check(IsInvalid(() => SwitchBackup.Read(entry)), "有一个文件被改过就不恢复");
		foreach (var (what, change) in new (string, Action<JsonObject>)[]
		{
			("格式编号不认识", node => node["format"] = 2), ("没有配置文件", node => node["files"]!.AsArray().RemoveAt(0)), ("文件名带路径", node => node["files"]![1]!["name"] = "..\\settings.json"),
			("代号不认识", node => node["from"] = "other"), ("没有文件清单", node => node.Remove("files")),
		})
		{
			var changed = manifest.DeepClone().AsObject();
			change(changed);
			File.WriteAllText(Path.Combine(entry.Folder, "switch.json"), changed.ToJsonString());
			Check(SwitchBackup.List().Count == 0, $"不列出：{what}");
		}
		manifest["later"] = "以后加的字段";
		File.WriteAllText(Path.Combine(entry.Folder, "switch.json"), manifest.ToJsonString());
		Check(SwitchBackup.List().Count == 1, "多出来的字段不影响");

		Directory.CreateDirectory(Path.Combine(Backups, "20270101-000000-000-Switch.partial"));
		File.WriteAllText(Path.Combine(Backups, "20270101-000000-000-Manual.json"), "{}");
		for (int i = 0; i < 6; i++)
		{
			SwitchBackup.Create(content, Edition.Classic, Current, Edition.Rust, $"2.0.{i + 1}");
			await Task.Delay(5);
		}
		Check(SwitchBackup.List().Select(item => item.ToVersion).SequenceEqual(["2.0.6", "2.0.5", "2.0.4", "2.0.3", "2.0.2"]), "只留最近 5 份，新的在前");
		Check(Directory.GetDirectories(Backups).Length == 5 && SettingsBackup.List().Count == 1, "没写完的清掉，平时的备份不动");

		File.WriteAllText(Path.Combine(AppPaths.DataDir, "usage.json"), "占用");
		using (File.Open(Path.Combine(AppPaths.DataDir, "usage.json"), FileMode.Open, FileAccess.Read, FileShare.None))
		{
			bool refused = false;
			try
			{
				SwitchBackup.Create(content, Edition.Classic, Current, Edition.Rust, "2.0.9");
			}
			catch (IOException)
			{
				refused = true;
			}
			Check(refused && Directory.GetDirectories(Backups).Length == 5, "有一个文件读不出来就算没备份，不留下一半的");
		}
	}

	/// <summary>
	/// 换过去的那一版读的是磁盘上的设置，存不进去就要停下，说明原因。
	/// </summary>
	static async Task Unsaved()
	{
		var file = AppPaths.SettingsFile;
		var old = NewSettings();
		old.Fences.Add(new FenceSettings { Title = "磁盘上的" });
		SettingsStore.Save(old);
		var server = new Server().Release();
		async Task<Attempt> Try()
		{
			var attempt = new Attempt(server);
			attempt.Manager.Settings.Fences.Add(new FenceSettings { Title = "刚改的" });
			attempt.Manager.SaveSoon();
			return await attempt.Run();
		}
		DispatcherTimer Saving(Attempt attempt)
		{
			return (DispatcherTimer)typeof(FenceManager).GetField("_saveTimer", BindingFlags.NonPublic | BindingFlags.Instance)!.GetValue(attempt.Manager)!;
		}
		string Title() => SettingsStore.ReadFrom(file).Fences.Single().Title;
		var blocked = L.SwitchFailed(L.SwitchSettingsUnsaved(file, null));
		// 设置窗口关着时用通知说明，系统最多显示 255 个字符，文件在哪里写在最后，不能被截掉
		var notice = L.SwitchFailed(L.SwitchSettingsUnsaved(@"C:\Users\firstname.lastname\AppData\Roaming\MyDesktop\settings.json", null));
		Check(notice.Length <= 255, $"通知放得下：{notice.Length} 个字符");

		File.SetAttributes(file, FileAttributes.ReadOnly);
		var clock = Stopwatch.StartNew();
		var fixedFile = await Try();
		Check(fixedFile.Stayed(EditionSwitchStatus.Failed, blocked) && Title() == "磁盘上的" && !Directory.Exists(Backups), $"只读：{fixedFile.Switch.Message}");
		Check(Saving(fixedFile).IsEnabled, "没存进去的改动还等着再存");
		// 下面换别的情况，不让它半路存一次
		Saving(fixedFile).Stop();
		File.SetAttributes(file, FileAttributes.Normal);

		using (File.Open(file, FileMode.Open, FileAccess.Read, FileShare.Read))
		{
			clock.Restart();
			var held = await Try();
			Saving(held).Stop();
			Check(held.Stayed(EditionSwitchStatus.Failed, blocked) && Title() == "磁盘上的" && !Directory.Exists(Backups),
					$"一直被占着，也是同样的说明，用了 {clock.Elapsed.TotalSeconds:0.0} 秒");
			Check(clock.Elapsed.TotalSeconds is > 1.9 and < 15, "等了 2 秒才停下");
		}

		var busy = File.Open(file, FileMode.Open, FileAccess.Read, FileShare.Read);
		Release(busy, 400);
		var waited = await Try();
		Check(waited.Installed.Count == 1 && Title() == "刚改的" && waited.BackupAtInstall != null, "被占着一会儿就放开的，等一下照样换，存的是刚改的");

		File.Delete(file);
		Directory.CreateDirectory(file);
		var other = await Try();
		Check(other.Switch.Status == EditionSwitchStatus.Failed && other.Installed.Count == 0 && other.Switch.Message!.Contains(file, StringComparison.Ordinal),
				$"别的原因：{other.Switch.Message}");
	}

	/// <summary>
	/// 过一会儿在别的线程里放开文件，模拟杀毒、索引、网盘。
	/// </summary>
	static void Release(FileStream held, int delay) => _ = Task.Run(async () =>
	{
		await Task.Delay(delay);
		held.Dispose();
	});

	static Task BackupTroubles()
	{
		string[] others = ["shortcut-categories.json", "sponsor-license.json", "usage.json", "file-search.json"];
		foreach (var name in others)
		{
			File.WriteAllText(Path.Combine(AppPaths.DataDir, name), $"{name} 的内容");
		}
		var content = SettingsStore.ToBytes(NewSettings());
		SwitchBackup.Entry Make(Action<string>? written = null, Func<DateTimeOffset>? clock = null)
		{
			return SwitchBackup.Create(content, Edition.Classic, Current, Edition.Rust, "2.0.0", written, clock);
		}
		string? Fails(Action<string>? written = null, Func<DateTimeOffset>? clock = null)
		{
			try
			{
				Make(written, clock);
				return null;
			}
			catch (Exception ex)
			{
				return ex.Message;
			}
		}
		string[] Left() => Directory.GetFileSystemEntries(Backups).Select(Path.GetFileName).OfType<string>().ToArray();

		var good = Make();
		var only = new[] { Path.GetFileName(good.Folder) };
		string[] all = ["settings.json", .. others, "switch.json"];
		foreach (var name in all)
		{
			Action<string> On(Action<string> spoil) => path =>
			{
				if (Path.GetFileName(path) == name)
				{
					spoil(path);
				}
			};
			var changed = Fails(On(path =>
			{
				var bytes = File.ReadAllBytes(path);
				bytes[0] ^= 1;
				File.WriteAllBytes(path, bytes);
			}));
			Check(changed == L.SwitchBackupMismatch(name) && Left().SequenceEqual(only), $"写完就变了：{changed}");
			Check(Fails(On(path => File.WriteAllText(path, ""))) == L.SwitchBackupMismatch(name) && Fails(On(File.Delete)) != null && Left().SequenceEqual(only),
					$"{name} 只剩空的、没了，都停下");
			// 改好名以后传来的是整个文件夹
			var late = Fails(path =>
			{
				if (Directory.Exists(path))
				{
					File.WriteAllText(Path.Combine(path, name), "{}");
				}
			});
			Check(late == (name == "switch.json" ? L.SwitchBackupMismatch(name) : L.SwitchBackupDamaged(name)) && Left().SequenceEqual(only), $"改好名以后才变的：{late}");
		}
		Check(Fails(path =>
		{
			if (Path.GetFileName(path) == others[0])
			{
				Directory.CreateDirectory(Path.Combine(Path.GetDirectoryName(path)!, others[2]));
			}
		}) != null && Left().SequenceEqual(only), "中间有一个写不进去就停下，磁盘满了也是这样");
		Check(SwitchBackup.Read(good).Files.Count == 5, "原来的那份一直好好的");

		// 杀毒、索引那样开着一个文件：允许别人读、写、删除，整个文件夹仍然改不了名
		FileStream? held = null;
		Action<string> Hold(int delay) => path =>
		{
			if (Path.GetFileName(path) == "switch.json")
			{
				held = File.Open(path, FileMode.Open, FileAccess.Read, FileShare.ReadWrite | FileShare.Delete);
				var folder = Path.GetDirectoryName(path)!;
				var refused = false;
				try
				{
					Directory.Move(folder, folder + "别的");
				}
				catch (IOException)
				{
					refused = true;
				}
				Check(refused, "文件夹确实改不了名，不是白等");
				Release(held, delay);
			}
		};
		Thread.Sleep(5);
		var second = Make(Hold(400));
		Check(SwitchBackup.Read(second).Files.Count == 5 && Left().Length == 2, "被占着一会儿，等它放开就写好了");
		Check(Fails(Hold(3500)) != null && SwitchBackup.List().Count == 2, "一直占着就停下");
		held!.Dispose();

		// 名字被文件夹占着：不是没有，是读不出来
		File.Delete(Path.Combine(AppPaths.DataDir, "usage.json"));
		Directory.CreateDirectory(Path.Combine(AppPaths.DataDir, "usage.json"));
		Check(Fails() != null && SwitchBackup.List().Count == 2, "读不了的文件不当作没有，停下");
		Directory.Delete(Path.Combine(AppPaths.DataDir, "usage.json"));
		Check(Make().Files.Count == 4, "确实没有的才不放");

		Directory.Delete(Backups, true);
		for (int i = 1; i <= 6; i++)
		{
			var later = i;
			Make(clock: () => new DateTimeOffset(2099, 1, later, 0, 0, 0, TimeSpan.FromHours(8)));
		}
		Check(SwitchBackup.List().Count == 5, "六份里留最近 5 份");
		var newest = Make();
		Check(SwitchBackup.Read(newest).Files.Count == 4 && SwitchBackup.List().Count == 5 && SwitchBackup.List()[^1].Folder == newest.Folder, "系统时间往回拨过，刚写的这一份也留下");

		var moment = new DateTimeOffset(2027, 1, 1, 0, 0, 0, TimeSpan.FromHours(8));
		var (done, doing) = (Path.Combine(Backups, "20270101-000000-000-Switch"), Path.Combine(Backups, "20270101-000000-001-Switch.partial"));
		foreach (var folder in new[] { done, doing })
		{
			File.WriteAllText(Path.Combine(Directory.CreateDirectory(folder).FullName, "settings.json"), "先写的");
		}
		int ticks = 0;
		string? seen = null;
		var next = Make(path => seen ??= File.ReadAllText(Path.Combine(done, "settings.json")) + File.ReadAllText(Path.Combine(doing, "settings.json")),
				() => moment.AddMilliseconds(ticks++ / 2));
		Check(Path.GetFileName(next.Folder) == "20270101-000000-002-Switch" && seen == "先写的先写的", "同一毫秒已经有一份，写完没写完都不动，换下一毫秒");
		var stuck = Fails(clock: () => moment);
		Check(stuck != null && File.ReadAllText(Path.Combine(done, "settings.json")) == "先写的", $"时间一直不走就停下：{stuck}");
		return Task.CompletedTask;
	}

	/// <summary>
	/// 刚启动时别的程序正占着配置文件，不能当成坏了，拿上一版盖掉。
	/// </summary>
	static Task BusySettings()
	{
		var file = AppPaths.SettingsFile;
		void Save(string title)
		{
			var settings = NewSettings();
			settings.Fences.Add(new FenceSettings { Title = title });
			SettingsStore.Save(settings);
		}
		bool Kept() => Directory.GetFiles(AppPaths.DataDir, "*.broken-*").Length == 0;
		Save("上一版");
		Save("最新的");
		Release(File.Open(file, FileMode.Open, FileAccess.Read, FileShare.None), 400);
		var loaded = SettingsStore.Load(out var first);
		Check(loaded.Fences is [{ Title: "最新的" }] && !first && Kept() && SettingsStore.ReadFrom(file).Fences is [{ Title: "最新的" }], "配置文件被占着一会儿，等它放开再读，没有当成坏了");
		using (File.Open(file, FileMode.Open, FileAccess.Read, FileShare.None))
		{
			Check(SettingsStore.Load(out _).Fences is [{ Title: "上一版" }], "一直占着就先用上一版，不变成空的默认设置");
		}
		Check(SettingsStore.ReadFrom(file).Fences is [{ Title: "最新的" }], "磁盘上最新的没有被盖掉");
		Save("最新的");
		File.WriteAllText(file, "坏了");
		var clock = Stopwatch.StartNew();
		Check(SettingsStore.Load(out _).Fences is [{ Title: "最新的" }] && !Kept() && clock.Elapsed.TotalSeconds < 1, "真的坏了还是马上用上一版恢复，不等");
		return Task.CompletedTask;
	}

	static Task Arrivals()
	{
		var settings = NewSettings();
		settings.LastRunVersion = "2.0.0";
		SettingsStore.Save(settings);
		var saved = File.ReadAllBytes(AppPaths.SettingsFile);
		SwitchBackup.KeepOnArrival(null);
		SwitchBackup.KeepOnArrival("1.27.1");
		SwitchBackup.KeepOnArrival("不是版本号");
		Check(SwitchBackup.List().Count == 0, "不是从 Rust 版过来的不备份");
		SwitchBackup.KeepOnArrival("2.0.0");
		Check(SwitchBackup.List() is [{ From: Edition.Rust, FromVersion: "2.0.0", To: Edition.Classic } added] && added.ToVersion == Current
				&& File.ReadAllBytes(Path.Combine(added.Folder, "settings.json")).SequenceEqual(saved), "自己装安装包换回来的，补一份磁盘上原来的配置");
		SwitchBackup.KeepOnArrival("2.0.0");
		Check(SwitchBackup.List().Count == 1, "已经有对应的备份就不再补");
		Thread.Sleep(5);
		SwitchBackup.Create(saved, Edition.Classic, Current, Edition.Rust, "2.0.0");
		SwitchBackup.KeepOnArrival("2.0.0");
		Check(SwitchBackup.List().Count == 3, "最近一份是换过去时的，也要补");
		Directory.Delete(Backups, true);
		File.WriteAllText(Backups, "占住备份文件夹的名字");
		SwitchBackup.KeepOnArrival("2.0.0");
		Check(File.Exists(Backups), "补不上也照常启动");
		return Task.CompletedTask;
	}

	static async Task Restores()
	{
		string Data(string name) => Path.Combine(AppPaths.DataDir, name);
		File.WriteAllText(Data("shortcut-categories.json"), "那时的分类表");
		File.WriteAllText(Data("sponsor-license.json"), "那时的激活码");
		File.WriteAllText(Data("usage.json"), "那时的次数");
		var before = NewSettings();
		before.LastRunVersion = "1.20.0";
		before.Fences.Add(new FenceSettings { Title = "换之前" });
		SwitchBackup.Create(SettingsStore.ToBytes(before), Edition.Classic, Current, Edition.Rust, "2.0.0");
		File.WriteAllText(Data("shortcut-categories.json"), "现在的分类表");
		File.WriteAllText(Data("usage.json"), "现在的次数");
		File.Delete(Data("sponsor-license.json"));

		var manager = new FenceManager(NewSettings());
		manager.Settings.Fences.Add(new FenceSettings { Title = "现在" });
		(AppSettings Settings, Action? Others)? restarted = null;
		manager.RestartWith = (settings, others) => restarted = (settings, others);
		var window = new SettingsWindow(manager, SettingsPage.Backup) { Height = 760, ShowActivated = false, ShowInTaskbar = false };
		window.Show();
		await Task.Delay(300);
		var list = Find<ItemsControl>(window, "SwitchBackupList");
		Check(Shown(window, "SwitchBackupPanel") && list.Items.Count == 1, "备份页列出换版本前的设置");
		await Capture(window, "backup-page");
		var restore = Descendants(list).OfType<Button>().Single(b => b.Content is string text && text == L.Restore);

		async Task Answer(Button click, string button, string capture)
		{
			_ = window.Dispatcher.InvokeAsync(() => click.RaiseEvent(new RoutedEventArgs(ButtonBase.ClickEvent)));
			await Until(() => Application.Current.Windows.OfType<MessageDialog>().Any(d => d.IsLoaded));
			var dialog = Application.Current.Windows.OfType<MessageDialog>().Single();
			await Capture(dialog, capture);
			Descendants(dialog).OfType<Button>().Single(b => b.Content is string text && text == button).RaiseEvent(new RoutedEventArgs(ButtonBase.ClickEvent));
			await Until(() => !Application.Current.Windows.OfType<MessageDialog>().Any());
		}

		await Answer(restore, L.Cancel, "restore-confirm");
		Check(restarted == null && SettingsBackup.List().Count == 0, "取消就什么都不做");
		await Answer(restore, L.RestoreAndRestart, "restore-confirm");
		Check(restarted is { } first && first.Settings.Fences is [{ Title: "换之前" }] && first.Settings.LastRunVersion == Current, "恢复的是换之前的设置，版本记录保持现在的，不会误报");
		Check(SettingsBackup.List() is [{ Reason: BackupReason.Restore } kept] && SettingsStore.ReadFrom(kept.File).Fences is [{ Title: "现在" }], "现在的设置先自动备份一份");
		Check(File.ReadAllText(Data("shortcut-categories.json")) == "现在的分类表", "退出之前不动别的文件");
		restarted!.Value.Others!();
		Check(File.ReadAllText(Data("shortcut-categories.json")) == "那时的分类表" && File.ReadAllText(Data("shortcut-categories.json.bak")) == "现在的分类表", "分类表换回那时的，现在的留作 .bak");
		Check(File.ReadAllText(Data("usage.json")) == "现在的次数" && File.ReadAllText(Data("sponsor-license.json")) == "那时的激活码", "次数保持现在的，没有了的激活码放回去");

		restarted = null;
		File.WriteAllText(Path.Combine(SwitchBackup.List()[0].Folder, "settings.json"), "{\"Fences\":[]}");
		await Answer(restore, L.Ok, "restore-damaged");
		Check(restarted == null && SettingsBackup.List().Count == 1, "备份被改过就不恢复，说明原因");

		// 平时的备份里记着那时的版本，恢复以后也不能误报
		var file = Data("old.json");
		var old = NewSettings();
		old.LastRunVersion = "2.0.0";
		SettingsStore.SaveTo(old, file);
		_ = window.Dispatcher.InvokeAsync(() => manager.RestoreSettings(file));
		await Until(() => Application.Current.Windows.OfType<MessageDialog>().Any(d => d.IsLoaded));
		Descendants(Application.Current.Windows.OfType<MessageDialog>().Single()).OfType<Button>().Single(b => b.IsDefault).RaiseEvent(new RoutedEventArgs(ButtonBase.ClickEvent));
		await Until(() => restarted != null);
		Check(restarted!.Value.Settings.LastRunVersion == Current, "恢复平时的备份也保持现在的版本记录");

		Descendants(list).OfType<Button>().First(b => !Equals(b.Content, L.Restore)).RaiseEvent(new RoutedEventArgs(ButtonBase.ClickEvent));
		Check(SwitchBackup.List().Count == 0 && !Shown(window, "SwitchBackupPanel"), "删掉以后这一栏收起来");
		window.Close();
	}

	static async Task Cards()
	{
		var manager = new FenceManager(NewSettings());
		var server = new Server();
		var rust = new TaskCompletionSource();
		var classic = new TaskCompletionSource();
		var install = new TaskCompletionSource<int>();
		var change = new EditionSwitch(manager, Origin(server, null, _ => install.Task));
		typeof(FenceManager).GetField($"<{nameof(FenceManager.EditionSwitch)}>k__BackingField", BindingFlags.NonPublic | BindingFlags.Instance)!.SetValue(manager, change);
		var window = new SettingsWindow(manager, SettingsPage.About) { Height = 1000, ShowActivated = false, ShowInTaskbar = false };
		window.Show();
		// 平时由 FenceManager 打开设置窗口，这里让它也知道窗口开着，失败时才不去找托盘图标
		typeof(FenceManager).GetField("_settingsWindow", BindingFlags.NonPublic | BindingFlags.Instance)!.SetValue(manager, window);
		var button = Find<Button>(window, "SwitchButton");
		var trial = Find<Button>(window, "RustTrialButton");
		var text = Find<TextBlock>(window, "SwitchText");
		var bar = Find<ProgressBar>(window, "SwitchBar");
		await Task.Delay(300);
		Check(button.IsEnabled && trial.IsEnabled && !Shown(window, "SwitchPanel") && !Shown(window, "RustTrialPanel"), "平时只有说明和两个按钮");
		await Capture(window, "about-idle");

		await window.SwitchFromWindow();
		Check(button.IsEnabled && trial.IsEnabled && text.Text == L.SwitchNotReleased && !Shown(window, "SwitchBar")
						&& !Shown(window, "CancelSwitchButton"), $"还没有发布时：{text.Text}");
		await Capture(window, "about-not-released");

		server.Release();
		// 晚一点才回答，免得说明对话框直接在这里弹出来，下面的检查走不到
		var list = server.Answers[MirrorList];
		server.Answers[MirrorList] = async token =>
		{
			await Task.Delay(50, token);
			return await list(token);
		};
		server.Answers[MirrorRust] = Half(_rust, rust.Task);
		server.Answers[MirrorClassic] = Half(_classic, classic.Task);
		var task = window.SwitchFromWindow();
		await Until(() => Application.Current.Windows.OfType<MessageDialog>().Any(d => d.IsLoaded));
		var dialog = Application.Current.Windows.OfType<MessageDialog>().Single();
		Check(dialog.Title == L.SwitchConsentTitle("2.0.0"), $"下载前先说明：{dialog.Title}");
		await Capture(dialog, "consent");
		var buttons = Descendants(dialog).OfType<Button>().Where(b => b.Content is string s && (s == L.SwitchStart || s == L.Cancel)).ToList();
		Check(buttons is [{ IsDefault: true }, { IsCancel: true }] && !server.Asked.Contains(MirrorRust), "两个按钮：下载并更换、取消；没同意之前没有下载");
		buttons[0].RaiseEvent(new RoutedEventArgs(ButtonBase.ClickEvent));

		await Until(() => change.Progress > 0.4);
		Check(!button.IsEnabled && !trial.IsEnabled && Shown(window, "CancelSwitchButton") && !bar.IsIndeterminate && bar.Value is > 0.4 and < 0.6
				&& text.Text.StartsWith(L.SwitchDownloading("2.0.0"), StringComparison.Ordinal), $"下载时两个按钮都点不了：{text.Text}");
		await Capture(window, "about-downloading");
		rust.SetResult();
		await Until(() => change.Status == EditionSwitchStatus.KeepingClassic && change.Progress > 0.4);
		Check(text.Text == L.SwitchKeepingClassic(Current) && Shown(window, "CancelSwitchButton"), $"备好换回来用的安装包：{text.Text}");
		await Capture(window, "about-keeping");
		classic.SetResult();
		await Until(() => change.Status == EditionSwitchStatus.Installing);
		Check(text.Text == L.SwitchInstalling && bar.IsIndeterminate && !Shown(window, "CancelSwitchButton") && !button.IsEnabled, $"等管理员确认时不能取消：{text.Text}");
		await Capture(window, "about-installing");
		install.SetResult(InstallerRun.Declined);
		await task;
		Check(button.IsEnabled && trial.IsEnabled && text.Text == L.SwitchDeclined && !Shown(window, "SwitchBar"), $"点「否」以后：{text.Text}");
		await Capture(window, "about-declined");

		foreach (var (status, message) in new[]
		{
			(EditionSwitchStatus.Idle, L.SwitchPaused), (EditionSwitchStatus.Failed, L.SwitchSignatureFailed),
			(EditionSwitchStatus.Failed, L.SwitchFailed(L.SwitchBackupFailed("磁盘空间不足。"))),
			(EditionSwitchStatus.Failed, L.InstallerExited(7)), (EditionSwitchStatus.Failed, L.SwitchFailed(L.SwitchClassicMissing(Current, L.RustTrialTimeout))),
		})
		{
			typeof(EditionSwitch).GetMethod("SetState", BindingFlags.NonPublic | BindingFlags.Instance)!.Invoke(change, [status, message]);
			Check(button.IsEnabled && text.Text == message && !Shown(window, "CancelSwitchButton"), $"说明：{message}");
		}
		await Capture(window, "about-failed");
		var unsaved = L.SwitchFailed(L.SwitchSettingsUnsaved(AppPaths.SettingsFile, null));
		typeof(EditionSwitch).GetMethod("SetState", BindingFlags.NonPublic | BindingFlags.Instance)!.Invoke(change, [EditionSwitchStatus.Failed, unsaved]);
		Check(button.IsEnabled && text.Text == unsaved && !Shown(window, "CancelSwitchButton"), $"说明：{unsaved}");
		await Capture(window, "about-unsaved");

		var release = new Updater.Release(new(1, 99, 0), "v1.99.0", "", "Partita-Setup-1.99.0.exe", "", 1);
		typeof(Updater).GetMethod("SetState", BindingFlags.NonPublic | BindingFlags.Instance)!.Invoke(manager.Updater, [UpdateStatus.Downloading, release, null]);
		Check(!button.IsEnabled && !trial.IsEnabled, "自动更新正在下载时，两个按钮都点不了");
		await change.BeginAsync(_ => throw new UnreachableException());
		typeof(Updater).GetMethod("SetState", BindingFlags.NonPublic | BindingFlags.Instance)!.Invoke(manager.Updater, [UpdateStatus.Available, release, null]);
		Check(button.IsEnabled && trial.IsEnabled, "更新停下来以后又能点了");
		window.Close();
		Check(typeof(EditionSwitch).GetField(nameof(EditionSwitch.StateChanged), BindingFlags.NonPublic | BindingFlags.Instance)!.GetValue(change) == null, "关掉窗口后不再听状态");
	}

	static T Find<T>(Window window, string name) where T : class => (T)window.FindName(name);

	static bool Shown(Window window, string name) => Find<UIElement>(window, name).Visibility == Visibility.Visible;

	static IEnumerable<DependencyObject> Descendants(DependencyObject root)
	{
		for (int i = 0; i < VisualTreeHelper.GetChildrenCount(root); i++)
		{
			var child = VisualTreeHelper.GetChild(root, i);
			yield return child;
			foreach (var inner in Descendants(child))
			{
				yield return inner;
			}
		}
	}

	/// <summary>
	/// 窗口背景是系统材质，截出来是透明的，所以先垫一层跟系统深浅色一致的底色。
	/// </summary>
	static async Task Capture(Window window, string name)
	{
		await Task.Delay(200);
		window.UpdateLayout();
		var size = new Size((int)window.ActualWidth, (int)window.ActualHeight);
		var content = new RenderTargetBitmap((int)size.Width * 2, (int)size.Height * 2, 192, 192, PixelFormats.Pbgra32);
		content.Render(window);
		var visual = new DrawingVisual();
		using (var dc = visual.RenderOpen())
		{
			dc.DrawRectangle(SystemTheme.IsDark() ? new SolidColorBrush(Color.FromRgb(0x20, 0x20, 0x20)) : Brushes.White, null, new Rect(size));
			dc.DrawImage(content, new Rect(size));
		}
		var bitmap = new RenderTargetBitmap((int)size.Width * 2, (int)size.Height * 2, 192, 192, PixelFormats.Pbgra32);
		bitmap.Render(visual);
		var encoder = new PngBitmapEncoder();
		encoder.Frames.Add(BitmapFrame.Create(bitmap));
		using var output = File.Create(Path.Combine(_output, $"{name}-{_language}.png"));
		encoder.Save(output);
	}
}
