using System.Collections.Concurrent;
using System.Diagnostics;
using System.Globalization;
using System.Net;
using System.Net.Http;
using System.Reflection;
using System.Runtime.InteropServices;
using System.Security.Cryptography;
using System.Security.Cryptography.X509Certificates;
using System.Text;
using System.Text.Json;
using System.Windows;
using System.Windows.Controls;
using System.Windows.Controls.Primitives;
using System.Windows.Interop;
using System.Windows.Media;
using System.Windows.Media.Imaging;
using System.Windows.Threading;
using MyDesktop.Core;
using MyDesktop.Models;
using MyDesktop.Services;
using MyDesktop.Views;

namespace MyDesktop.Tests;

/// <summary>
/// 试用 Rust 版的后台测试：签名清单、下载和核对、各种失败、复制配置、打开和结束试用版、「关于」页的卡片。
/// 下载来源和签名用假的，不联网；预览版用小程序代替（StandIn.cs）；命令消息和进程名用测试自己的，关不掉真的试用版。
/// 窗口只建在测试自己的非输入桌面上，不接管桌面。由 Test-RustTrial.ps1 编译运行，参数是临时目录、界面语言（zh/en）和输出目录。
/// </summary>
internal static class RustTrialChecks
{
	[DllImport("user32", CharSet = CharSet.Unicode, SetLastError = true)]
	static extern IntPtr CreateDesktop(string name, IntPtr device, IntPtr mode, int flags, uint access, IntPtr security);

	[DllImport("user32", SetLastError = true)]
	static extern bool SetThreadDesktop(IntPtr desktop);

	[DllImport("user32")]
	static extern bool CloseDesktop(IntPtr desktop);

	[DllImport("user32", CharSet = CharSet.Unicode)]
	static extern int RegisterWindowMessage(string name);

	const string First = "https://first.test/rust-preview";
	const string Second = "https://second.test/rust-preview";
	const string Name = "Partita-Rust-Preview-0.1.0.exe";

	static readonly List<string> Lines = [];
	static readonly RSA Signer = RSA.Create(2048);
	static int _failed;
	static string _work = "";
	static string _output = "";
	static string _language = "";
	static byte[] _program = [];
	static byte[] _other = [];

	static string Folder => Path.Combine(AppPaths.DataDir, "RustTrial");

	static string Program => Path.Combine(Folder, Name);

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
		_program = File.ReadAllBytes(Path.Combine(work, "stand-in.exe"));
		_other = File.ReadAllBytes(Path.Combine(work, "other.exe"));
		Log.Init(Directory.CreateDirectory(Path.Combine(work, $"log-{language}")).FullName);
		var desktop = CreateDesktop($"RustTrial-{Guid.NewGuid():N}", IntPtr.Zero, IntPtr.Zero, 0, 0x01ff, IntPtr.Zero);
		var thread = new Thread(() =>
		{
			try
			{
				if (desktop == IntPtr.Zero || !SetThreadDesktop(desktop))
				{
					throw new System.ComponentModel.Win32Exception(Marshal.GetLastWin32Error());
				}
				L.Init(language == "en" ? UiLanguage.English : UiLanguage.Chinese);
				Run(desktop);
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

	static void Run(IntPtr desktop)
	{
		var app = new Application { ShutdownMode = ShutdownMode.OnExplicitShutdown };
		app.Resources.MergedDictionaries.Add(new ResourceDictionary { Source = new Uri("/MyDesktop;component/Themes/FenceStyles.xaml", UriKind.Relative) });
		app.Startup += async (_, _) =>
		{
			(string Name, Func<Task> Run)[] checks =
			[
				("签名清单", Manifests),
				("下载并打开", Downloads),
				("换下载位置", Fallbacks),
				("没通过就不打开", Refusals),
				("取消", Cancels),
				("复制配置", Copies),
				("打开试用版", Launches),
				("结束试用版", () => Ends(desktop)),
				("关于页的卡片", Cards),
			];
			for (int i = 0; i < checks.Length; i++)
			{
				AppPaths.UseDataDir(Directory.CreateDirectory(Path.Combine(_work, $"data-{_language}-{i}")).FullName);
				Lines.Add($"== {checks[i].Name}");
				try
				{
					await checks[i].Run();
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

	#region 假的下载来源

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

		public Server Release(string source, byte[] program, byte[]? manifest = null)
		{
			return Put($"{source}/manifest.json", manifest ?? Manifest("0.1.0", program)).Put($"{source}/{Name}", program);
		}

		protected override Task<HttpResponseMessage> SendAsync(HttpRequestMessage request, CancellationToken token)
		{
			var url = request.RequestUri!.ToString();
			Asked.Enqueue(url);
			return Answers.TryGetValue(url, out var answer) ? answer(token) : Task.FromResult(new HttpResponseMessage(HttpStatusCode.NotFound));
		}
	}

	/// <summary>
	/// 先给一部分，放行以后才给剩下的，用来停在下载到一半的时候。
	/// </summary>
	sealed class Halting(byte[] content, int ready, Task release) : Stream
	{
		int _position;

		public override async ValueTask<int> ReadAsync(Memory<byte> buffer, CancellationToken token = default)
		{
			if (_position == ready)
			{
				await release.WaitAsync(token);
			}
			int end = _position < ready ? ready : content.Length;
			int count = Math.Min(buffer.Length, end - _position);
			content.AsMemory(_position, count).CopyTo(buffer);
			_position += count;
			return count;
		}

		public override bool CanRead => true;

		public override bool CanSeek => false;

		public override bool CanWrite => false;

		public override long Length => throw new NotSupportedException();

		public override long Position { get => throw new NotSupportedException(); set => throw new NotSupportedException(); }

		public override void Flush()
		{
		}

		public override int Read(byte[] buffer, int offset, int count) => throw new NotSupportedException();

		public override long Seek(long offset, SeekOrigin origin) => throw new NotSupportedException();

		public override void SetLength(long value) => throw new NotSupportedException();

		public override void Write(byte[] buffer, int offset, int count) => throw new NotSupportedException();
	}

	static RSA PublicKey()
	{
		var key = RSA.Create();
		key.ImportParameters(Signer.ExportParameters(false));
		return key;
	}

	static byte[] Manifest(string version, byte[] program) => Manifest(version, program.Length, Convert.ToHexStringLower(SHA256.HashData(program)));

	static byte[] Manifest(string version, long size, string hash, string prefix = "Partita/rust-preview/v1", RSA? signer = null, string? signedVersion = null)
	{
		var payload = string.Create(CultureInfo.InvariantCulture, $"{prefix}\n{signedVersion ?? version}\n{size}\n{hash}");
		var signature = (signer ?? Signer).SignData(Encoding.UTF8.GetBytes(payload), HashAlgorithmName.SHA256, RSASignaturePadding.Pkcs1);
		return JsonSerializer.SerializeToUtf8Bytes(new { version, size, sha256 = hash, signature = Convert.ToBase64String(signature) });
	}

	/// <summary>
	/// 走一遍试用，记下经过的状态和最后的结果。
	/// </summary>
	sealed class Attempt
	{
		public readonly RustTrial Trial;
		public readonly List<RustTrialStatus> Steps = [];
		public readonly List<string> Started = [];
		public RustTrial.Package? Asked;

		public Attempt(Server server, Func<string, bool>? signed = null)
		{
			var manager = new FenceManager(new AppSettings { GlassAutoCapture = false, HardwareAcceleration = false });
			Trial = new RustTrial(manager, Origin(server, signed));
			Trial.StateChanged += () =>
			{
				if (Steps.Count == 0 || Steps[^1] != Trial.Status)
				{
					Steps.Add(Trial.Status);
				}
			};
		}

		public string Path => string.Join(' ', Steps);

		public async Task<Attempt> Run(bool agree = true)
		{
			await Trial.BeginAsync(package =>
			{
				Asked = package;
				return agree;
			}, Started.Add);
			return this;
		}
	}

	static RustTrial.Origin Origin(Server server, Func<string, bool>? signed = null) => new(new HttpClient(server), [First, Second], PublicKey, signed ?? (_ => true));

	/// <summary>
	/// 问过的地址，写成「1 清单」「2 程序」这样，方便核对。
	/// </summary>
	static string Requests(Server server)
	{
		return string.Join('、', server.Asked.Select(url => $"{(url.StartsWith(First, StringComparison.Ordinal) ? 1 : 2)} {(url.EndsWith("manifest.json", StringComparison.Ordinal) ? "清单" : "程序")}"));
	}

	#endregion

	static Task Manifests()
	{
		var hash = Convert.ToHexStringLower(SHA256.HashData(_program));
		var package = RustTrial.ParseManifest(Manifest("0.1.0", 1234, hash), PublicKey());
		Check(package == new RustTrial.Package(new Version(0, 1, 0), 1234, hash) && package.FileName == Name, $"签过名的清单读得出来：{package}");

		using var forger = RSA.Create(2048);
		var good = Encoding.UTF8.GetString(Manifest("0.1.0", 1234, hash));
		var bad = new (string What, byte[] Content)[]
		{
			("版本改过", Encoding.UTF8.GetBytes(good.Replace("0.1.0", "0.1.1"))),
			("大小改过", Encoding.UTF8.GetBytes(good.Replace("1234", "1235"))),
			("摘要改过", Encoding.UTF8.GetBytes(good.Replace(hash, new string('0', 64)))),
			("别的密钥签的", Manifest("0.1.0", 1234, hash, signer: forger)),
			("按正式版更新清单的开头签的", Manifest("0.1.0", 1234, hash, prefix: "Partita/updates/v1")),
			("版本只有两段", Manifest("0.1", 1234, hash)),
			("版本有四段", Manifest("0.1.0.0", 1234, hash)),
			("版本前面有零", Manifest("0.01.0", 1234, hash)),
			("版本里有路径", Manifest("../0.1.0", 1234, hash)),
			("大小是零", Manifest("0.1.0", 0, hash)),
			("大得不像话", Manifest("0.1.0", 201L * 1024 * 1024, hash)),
			("摘要短了", Manifest("0.1.0", 1234, hash[1..])),
			("摘要不是十六进制", Manifest("0.1.0", 1234, "g" + hash[1..])),
			("签名不是 Base64", Encoding.UTF8.GetBytes($$"""{"version":"0.1.0","size":1234,"sha256":"{{hash}}","signature":"!"}""")),
			("没有签名", Encoding.UTF8.GetBytes($$"""{"version":"0.1.0","size":1234,"sha256":"{{hash}}"}""")),
			("大小写成文字", Encoding.UTF8.GetBytes(good.Replace("1234", "\"1234\""))),
			("不是 JSON", "<html>"u8.ToArray()),
			("空的", []),
		};
		foreach (var (what, content) in bad)
		{
			Check(IsInvalid(() => RustTrial.ParseManifest(content, PublicKey())), $"拒绝清单：{what}");
		}
		Check(IsInvalid(() => RustTrial.ParseManifest(Manifest("0.1.0", 1234, hash), null)), "没有公钥时一律拒绝");
		Check(IsInvalid(() => RustTrial.ParseManifest(Manifest("0.1.0", 1234, hash), Updater.Publisher.GetRSAPublicKey())), "正式的公钥不认测试密钥签的清单");
		return Task.CompletedTask;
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

	static async Task Downloads()
	{
		var server = new Server().Release(First, _program);
		var old = Path.Combine(Directory.CreateDirectory(Folder).FullName, "Partita-Rust-Preview-0.0.9.exe");
		File.WriteAllText(old, "旧的一版");
		var run = await new Attempt(server).Run();
		Check(run.Path == "Checking Idle Downloading Verifying Starting", $"经过的状态：{run.Path}");
		Check(run.Asked == new RustTrial.Package(new Version(0, 1, 0), _program.Length, Convert.ToHexStringLower(SHA256.HashData(_program))), "下载前问的是清单里的这一版");
		Check(run.Started is [var file] && file == Program && File.ReadAllBytes(file).SequenceEqual(_program), "打开的是下载好的程序");
		Check(Requests(server) == "1 清单、1 程序", $"只用了第一个位置：{Requests(server)}");
		Check(!File.Exists(old) && !File.Exists(Program + ".part"), "旧的一版和下载到一半的文件都不留");
		Check(File.ReadAllText(Program + ".log") == "--trial-check 1\n".Replace(' ', '|'), "打开之前先让它自查");

		server.Asked.Clear();
		run = await new Attempt(server).Run();
		Check(run.Path == "Checking Idle Verifying Starting" && Requests(server) == "1 清单", $"下载过的不再下载：{run.Path}，{Requests(server)}");

		File.WriteAllBytes(Program, _other);
		server.Asked.Clear();
		run = await new Attempt(server).Run();
		Check(run.Started.Count == 1 && Requests(server) == "1 清单、1 程序" && File.ReadAllBytes(Program).SequenceEqual(_program), "本机的程序被改过就重新下载");

		File.Delete(Program);
		server.Asked.Clear();
		run = await new Attempt(server).Run(agree: false);
		Check(run.Path == "Checking Idle" && run.Trial.Message == null && run.Started.Count == 0 && Requests(server) == "1 清单" && !File.Exists(Program), "没同意就什么都不下载");
	}

	static async Task Fallbacks()
	{
		var server = new Server().Refuse($"{First}/manifest.json", HttpStatusCode.Forbidden).Release(Second, _program);
		var run = await new Attempt(server).Run();
		Check(run.Started.Count == 1 && Requests(server) == "1 清单、2 清单、2 程序", $"第一个位置没开放就用第二个：{Requests(server)}");

		File.Delete(Program);
		var broken = _program.ToArray();
		broken[^1] ^= 1;
		server = new Server().Release(First, broken, Manifest("0.1.0", _program)).Release(Second, _program);
		run = await new Attempt(server).Run();
		Check(run.Started.Count == 1 && Requests(server) == "1 清单、1 程序、2 程序", $"第一个位置的程序坏了就从第二个下载：{Requests(server)}");

		File.Delete(Program);
		server = new Server().Release(First, _program[..^10], Manifest("0.1.0", _program)).Release(Second, _program);
		run = await new Attempt(server).Run();
		Check(run.Started.Count == 1 && File.ReadAllBytes(Program).SequenceEqual(_program), "大小对不上也一样");

		File.Delete(Program);
		server = new Server().Put($"{First}/manifest.json", Manifest("0.1.0", _program.Length, new string('0', 64), signedVersion: "9.9.9")).Release(Second, _program);
		run = await new Attempt(server).Run();
		Check(run.Started.Count == 1 && Requests(server) == "1 清单、2 清单、2 程序", "第一个位置的清单签名不对，不从那里下载");
	}

	static async Task Refusals()
	{
		var run = await new Attempt(new Server()).Run();
		Check(Failed(run, L.RustTrialNotAvailable) && run.Asked == null, $"还没有放出试用版：{run.Trial.Message}");

		run = await new Attempt(new Server().Refuse($"{First}/manifest.json", HttpStatusCode.Forbidden).Refuse($"{Second}/manifest.json", HttpStatusCode.BadGateway)).Run();
		Check(run.Trial.Status == RustTrialStatus.Failed && run.Trial.Message!.Contains("502") && run.Started.Count == 0, $"服务器出错：{run.Trial.Message}");

		var broken = _program.ToArray();
		broken[^1] ^= 1;
		run = await new Attempt(new Server().Release(First, broken, Manifest("0.1.0", _program)).Release(Second, broken, Manifest("0.1.0", _program))).Run();
		Check(Failed(run, L.RustTrialSignatureFailed) && !File.Exists(Program), $"两处下载的都不对，删掉不打开：{run.Trial.Message}");

		run = await new Attempt(new Server().Release(First, _program), _ => false).Run();
		Check(Failed(run, L.RustTrialSignatureFailed) && !File.Exists(Program), "不是发布者签名的不打开");
		run = await new Attempt(new Server().Release(First, _program), Updater.IsSignedByPublisher).Run();
		Check(Failed(run, L.RustTrialSignatureFailed) && !File.Exists(Program), "真的签名检查也不认没签过名的程序");
		run = await new Attempt(new Server().Release(First, _other)).Run();
		Check(Failed(run, L.RustTrialSignatureFailed) && !File.Exists(Program), "同一个发布者的别的程序不当成试用版");
		run = await new Attempt(new Server().Put($"{First}/manifest.json", Manifest("0.2.0", _program)).Put($"{First}/{Name.Replace("0.1.0", "0.2.0")}", _program)).Run();
		Check(Failed(run, L.RustTrialSignatureFailed), "程序的版本和清单对不上不打开");

		run = await new Attempt(new Server().Put($"{First}/manifest.json", Manifest("0.1.0", _program))).Run();
		Check(run.Trial.Status == RustTrialStatus.Failed && run.Trial.Message!.Contains("404") && run.Trial.Message != L.RustTrialNotAvailable, $"有清单却没有程序时不说没有放出：{run.Trial.Message}");
		run = await new Attempt(new Server().Put($"{First}/manifest.json", Encoding.UTF8.GetBytes("{}"))).Run();
		Check(Failed(run, L.RustTrialSignatureFailed), "清单不对、第二个位置又没有时，说的是没通过核对");

		File.WriteAllText(Path.Combine(Folder, "refuse"), "");
		run = await new Attempt(new Server().Release(First, _program)).Run();
		Check(Failed(run, L.RustTrialUnsupported) && run.Path == "Checking Idle Downloading Verifying Failed", $"自查没通过不打开：{run.Trial.Message}");
	}

	static bool Failed(Attempt run, string message) => run.Trial.Status == RustTrialStatus.Failed && run.Trial.Message == message && run.Started.Count == 0 && !run.Trial.IsBusy;

	static async Task Cancels()
	{
		var server = new Server().Release(First, _program);
		server.Answers[$"{First}/manifest.json"] = async token =>
		{
			await Task.Delay(Timeout.Infinite, token);
			throw new UnreachableException();
		};
		var run = new Attempt(server);
		var task = run.Run();
		await run.Trial.BeginAsync(_ => throw new UnreachableException(), run.Started.Add);
		Check(run.Trial.Status == RustTrialStatus.Checking && server.Asked.Count == 1, "正在查找时再点一次没有作用");
		run.Trial.Cancel();
		await task;
		Check(run.Trial is { Status: RustTrialStatus.Idle, IsBusy: false } && run.Trial.Message == L.RustTrialCanceled && Requests(server) == "1 清单", "查找时能取消，不再试下一个位置");

		var never = new TaskCompletionSource();
		server = new Server().Release(First, _program).Release(Second, _program);
		server.Answers[$"{First}/{Name}"] = _ => Task.FromResult(Half(never.Task));
		run = new Attempt(server);
		task = run.Run();
		await Until(() => run.Trial.Progress > 0.4);
		Check(run.Trial.Status == RustTrialStatus.Downloading && File.Exists(Program + ".part"), $"下载到一半：{run.Trial.Progress:0.00}");
		run.Trial.Cancel();
		await task;
		Check(run.Trial.Status == RustTrialStatus.Idle && run.Trial.Message == L.RustTrialCanceled && Requests(server) == "1 清单、1 程序", "下载时能取消，不再试下一个位置");
		Check(!File.Exists(Program) && !File.Exists(Program + ".part") && run.Started.Count == 0, "下载到一半的文件不留");
	}

	static HttpResponseMessage Half(Task release)
	{
		var content = new StreamContent(new Halting(_program, _program.Length / 2, release));
		content.Headers.ContentLength = _program.Length;
		return new HttpResponseMessage(HttpStatusCode.OK) { Content = content };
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

	static Task Copies()
	{
		var from = AppPaths.DataDir;
		var to = RustTrial.DataFolder;
		Check(to == Path.Combine(from, "RustTrial", "data"), $"用 --data 启动时放在自己的数据目录里：{to}");
		string[] copied = ["settings.json", "shortcut-categories.json", "sponsor-license.json", "usage.json"];
		foreach (var name in copied)
		{
			File.WriteAllText(Path.Combine(from, name), name);
		}
		File.WriteAllText(Path.Combine(from, "app.log"), "日志不复制");
		RustTrial.CopyFiles(from, to);
		Check(Directory.GetFiles(to).Select(Path.GetFileName).Order().SequenceEqual(copied) && copied.All(name => File.ReadAllText(Path.Combine(to, name)) == name), "复制配置、分类、激活记录和打开次数，别的不复制");

		File.WriteAllText(Path.Combine(to, "settings.json"), "试用时改过");
		File.WriteAllText(Path.Combine(to, "settings.json.bak"), "上次试用的备份");
		File.WriteAllText(Path.Combine(to, "app.log"), "上次试用的日志");
		File.Delete(Path.Combine(from, "sponsor-license.json"));
		RustTrial.CopyFiles(from, to);
		Check(File.ReadAllText(Path.Combine(to, "settings.json")) == "settings.json" && !File.Exists(Path.Combine(to, "settings.json.bak")), "再试用时重新复制，上次改的和备份都不留");
		Check(!File.Exists(Path.Combine(to, "sponsor-license.json")) && File.Exists(Path.Combine(to, "app.log")), "正式版没有的也删掉，日志留着");
		Check(File.ReadAllText(Path.Combine(from, "settings.json")) == "settings.json", "正式版的配置没有动");
		return Task.CompletedTask;
	}

	static async Task Launches()
	{
		var data = Path.Combine(Folder, "data");
		string[] expected = ["--trial", Environment.ProcessPath!, AppPaths.DataDir, "--data", data, "--log", Path.Combine(data, "app.log")];
		Check(RustTrial.LaunchInfo(Program, null).ArgumentList.SequenceEqual(expected), "启动参数和约定的一样");
		Check(RustTrial.LaunchInfo(Program, "en").ArgumentList.SequenceEqual([.. expected, "--lang", "en"]), "用 --lang 指定的语言一起带过去");
		File.WriteAllText(AppPaths.SettingsFile, "{}");
		Directory.CreateDirectory(Folder);
		File.WriteAllBytes(Program, _program);
		RustTrial.Launch(Program, null);
		await Until(() => File.Exists(Program + ".log") && File.ReadAllText(Program + ".log").EndsWith('\n'));
		Check(File.ReadAllText(Program + ".log") == string.Join('|', expected) + "\n", "试用版收到的参数一个不差");
		Check(File.ReadAllText(Path.Combine(data, "settings.json")) == "{}", "打开之前复制好配置");
	}

	/// <summary>
	/// 在另一个线程上装成正在试用的 Rust 版：占住它的数据目录，听到退出命令后过一会儿放开。
	/// </summary>
	static async Task Ends(IntPtr desktop)
	{
		var id = Guid.NewGuid().ToString("N");
		var message = $"PartitaRustTest.{id}";
		var prefix = $"rust-trial-test-{id[..8]}-";
		var watch = Stopwatch.StartNew();
		RustTrial.EndRunning(message, prefix);
		Check(watch.ElapsedMilliseconds < 200, $"没有在试用时不用等：{watch.ElapsedMilliseconds} 毫秒");

		Directory.CreateDirectory(Folder);
		var stuck = Path.Combine(Folder, prefix + "0.1.0.exe");
		File.WriteAllBytes(stuck, _program);
		using var process = Process.Start(new ProcessStartInfo(stuck, "--wait") { UseShellExecute = false, CreateNoWindow = true })!;
		var ready = new TaskCompletionSource();
		int heard = 0;
		var name = (string)typeof(App).GetMethod("InstanceMutexName", BindingFlags.NonPublic | BindingFlags.Static, [typeof(string)])!.Invoke(null, [RustTrial.DataFolder])!;
		var thread = new Thread(() =>
		{
			SetThreadDesktop(desktop);
			using var mutex = new Mutex(true, name);
			using var window = new HwndSource(new HwndSourceParameters("RustTrialChecks") { WindowStyle = 0 });
			int command = RegisterWindowMessage(message);
			var dispatcher = Dispatcher.CurrentDispatcher;
			window.AddHook((IntPtr _, int msg, IntPtr wParam, IntPtr _, ref bool _) =>
			{
				if (msg == command && wParam == 7 && ++heard == 1)
				{
					dispatcher.InvokeAsync(async () =>
					{
						await Task.Delay(700);
						dispatcher.InvokeShutdown();
					});
				}
				return IntPtr.Zero;
			});
			ready.SetResult();
			Dispatcher.Run();
			mutex.ReleaseMutex();
		});
		thread.SetApartmentState(ApartmentState.STA);
		thread.Start();
		await ready.Task;
		Check(App.IsInstanceRunning(RustTrial.DataFolder) && !App.IsInstanceRunning(AppPaths.DataDir), "认得出正在试用，和正式版自己不混");
		watch.Restart();
		await Task.Run(() =>
		{
			SetThreadDesktop(desktop);
			RustTrial.EndRunning(message, prefix);
		});
		thread.Join();
		Check(heard > 0 && !App.IsInstanceRunning(RustTrial.DataFolder), $"送去退出命令，等它放开数据目录（{watch.ElapsedMilliseconds} 毫秒，听到 {heard} 次）");
		Check(process.WaitForExit(1000) && watch.ElapsedMilliseconds < 8000, "赖着不走的进程过几秒直接结束");
	}

	static async Task Cards()
	{
		var manager = new FenceManager(new AppSettings { GlassAutoCapture = false, HardwareAcceleration = false, DoubleClickToHide = false, DrawToCreate = false });
		var server = new Server().Release(First, _program);
		var find = new TaskCompletionSource();
		var download = new TaskCompletionSource();
		var manifest = server.Answers[$"{First}/manifest.json"];
		server.Answers[$"{First}/manifest.json"] = async token =>
		{
			await find.Task.WaitAsync(token);
			return await manifest(token);
		};
		server.Answers[$"{First}/{Name}"] = _ => Task.FromResult(Half(download.Task));
		typeof(FenceManager).GetField($"<{nameof(FenceManager.RustTrial)}>k__BackingField", BindingFlags.NonPublic | BindingFlags.Instance)!.SetValue(manager, new RustTrial(manager, Origin(server)));
		var window = new SettingsWindow(manager, trialOnly: true) { Height = 1000, ShowActivated = false, ShowInTaskbar = false };
		window.Show();
		// 平时由 FenceManager 打开设置窗口，这里让它也知道窗口开着，失败时才不去找托盘图标
		typeof(FenceManager).GetField("_settingsWindow", BindingFlags.NonPublic | BindingFlags.Instance)!.SetValue(manager, window);
		var button = Find<Button>(window, "RustTrialButton");
		var text = Find<TextBlock>(window, "RustTrialText");
		var bar = Find<ProgressBar>(window, "RustTrialBar");
		var trial = manager.RustTrial;
		await Task.Delay(300);
		Check(button.IsEnabled && !Shown(window, "RustTrialPanel"), "平时只有说明和按钮");
		await Capture(window, "about-idle");

		var started = new List<string>();
		var task = window.TryFromWindow(started.Add);
		await Until(() => trial.Status == RustTrialStatus.Checking);
		Check(!button.IsEnabled && Shown(window, "CancelRustTrialButton") && bar.IsIndeterminate && text.Text == L.RustTrialChecking, $"查找时：{text.Text}");
		await Capture(window, "about-checking");

		find.SetResult();
		await Until(() => Application.Current.Windows.OfType<MessageDialog>().Any(d => d.IsLoaded));
		var dialog = Application.Current.Windows.OfType<MessageDialog>().Single();
		Check(dialog.Title == L.RustTrialConsentTitle("0.1.0"), $"下载前先说明：{dialog.Title}");
		await Capture(dialog, "consent");
		var buttons = Descendants(dialog).OfType<Button>().Where(b => b.Content is string s && (s == L.RustTrialStart || s == L.Cancel)).ToList();
		Check(buttons is [{ IsDefault: true }, { IsCancel: true }] && server.Asked.Count == 1, "两个按钮：下载并试用、取消；没同意之前没有下载");
		buttons[0].RaiseEvent(new RoutedEventArgs(ButtonBase.ClickEvent));

		await Until(() => trial.Progress > 0.4);
		Check(!button.IsEnabled && Shown(window, "RustTrialBar") && !bar.IsIndeterminate && bar.Value is > 0.4 and < 0.6 && text.Text.StartsWith(L.RustTrialDownloading("0.1.0"), StringComparison.Ordinal), $"下载时：{text.Text}");
		await Capture(window, "about-downloading");

		download.SetResult();
		await task;
		Check(started.Count == 1 && trial.Status == RustTrialStatus.Starting && !Shown(window, "CancelRustTrialButton") && text.Text == L.RustTrialStarting, $"打开时：{text.Text}");
		await Capture(window, "about-starting");

		trial.ReportCrash();
		Check(button.IsEnabled && !Shown(window, "RustTrialBar") && text.Text == L.RustTrialCrashed, $"意外退出后回来：{text.Text}");
		await Capture(window, "about-crashed");
		foreach (var message in new[] { L.RustTrialNotAvailable, L.RustTrialUnsupported, L.RustTrialSignatureFailed, L.RustTrialFailed(L.RustTrialTimeout) })
		{
			typeof(RustTrial).GetMethod("SetState", BindingFlags.NonPublic | BindingFlags.Instance)!.Invoke(trial, [RustTrialStatus.Failed, message]);
			Check(button.IsEnabled && text.Text == message && !Shown(window, "CancelRustTrialButton"), $"失败时：{message}");
		}
		await Capture(window, "about-failed");
		window.Close();
		Check(typeof(RustTrial).GetField(nameof(RustTrial.StateChanged), BindingFlags.NonPublic | BindingFlags.Instance)!.GetValue(trial) == null, "关掉窗口后不再听状态");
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
