using System.ComponentModel;
using System.Diagnostics;
using System.Reflection;
using System.Runtime.InteropServices;
using System.Text;
using System.Text.RegularExpressions;
using System.Windows;
using System.Windows.Controls;
using System.Windows.Media;
using System.Windows.Media.Imaging;
using System.Windows.Threading;
using MyDesktop.Core;
using MyDesktop.Models;
using MyDesktop.Views;
using static MyDesktop.Native.NativeMethods;

namespace MyDesktop.Services
{

// 仅在测试构建中编入。整个进程连同它启动的替身都在自己新建的隐藏桌面里，用户的桌面上什么都没有，也看不到用户自己的 Everything。
internal sealed partial class FenceManager
{
	static readonly List<string> Failures = [];
	static int _passed;
	static string _output = "";
	static string _language = "";

	[StructLayout(LayoutKind.Sequential, CharSet = CharSet.Unicode)]
	struct StartupInfo
	{
		public int Size;
		public string? Reserved;
		public string? Desktop;
		public string? Title;
		public int X, Y, Width, Height, Columns, Rows, Fill, Flags;
		public short Show, Extra;
		public nint ExtraData, Input, Output, Error;
	}

	[StructLayout(LayoutKind.Sequential)]
	struct ProcessInfo
	{
		public nint Process, Thread;
		public int ProcessId, ThreadId;
	}

	[DllImport("user32", CharSet = CharSet.Unicode, SetLastError = true)]
	static extern nint CreateDesktop(string name, nint device, nint mode, uint flags, uint access, nint security);

	[DllImport("kernel32", CharSet = CharSet.Unicode, SetLastError = true, EntryPoint = "CreateProcessW")]
	static extern bool CreateProcess(string? program, StringBuilder command, nint process, nint thread, bool inherit, uint flags, nint environment, string? folder,
			ref StartupInfo startup, out ProcessInfo info);

	[DllImport("kernel32")]
	static extern uint WaitForSingleObject(nint handle, uint time);

	[DllImport("kernel32")]
	static extern bool GetExitCodeProcess(nint process, out int code);

	[DllImport("kernel32")]
	static extern bool TerminateProcess(nint process, int code);

	/// <summary>
	/// 参数：语言、放结果的文件夹、样本文件夹（可以是空的）、只跑哪一个场景（可以没有）。先在隐藏桌面里再启动一次自己，替身才会也在那里。
	/// </summary>
	[STAThread]
	static int Main(string[] args)
	{
		if (args[0] != "--inside")
		{
			var desktop = "PartitaIndex" + Guid.NewGuid().ToString("N");
			if (CreateDesktop(desktop, 0, 0, 0, 0x10000000, 0) == 0)
			{
				return 3;
			}
			var startup = new StartupInfo { Size = Marshal.SizeOf<StartupInfo>(), Desktop = @"WinSta0\" + desktop };
			var command = new StringBuilder($"\"{Environment.ProcessPath}\" --inside " + string.Join(" ", args.Select(a => $"\"{a}\"")));
			if (!CreateProcess(null, command, 0, 0, false, 0x08000000, 0, AppContext.BaseDirectory, ref startup, out var info))
			{
				return 4;
			}
			if (WaitForSingleObject(info.Process, 170000) != 0)
			{
				TerminateProcess(info.Process, 5);
				return 5;
			}
			GetExitCodeProcess(info.Process, out int code);
			return code;
		}
		(_language, _output) = (args[1], args[2]);
		if (args.Length > 4 && args[3] == "--time")
		{
			return Measure(args[4]);
		}
		var data = Directory.CreateDirectory(Path.Combine(_output, "data-" + _language)).FullName;
		AppPaths.UseDataDir(data);
		Log.Init(data);
		L.Init(_language == "en" ? UiLanguage.English : UiLanguage.Chinese);
		var app = new Application { ShutdownMode = ShutdownMode.OnExplicitShutdown };
		SynchronizationContext.SetSynchronizationContext(new DispatcherSynchronizationContext(Dispatcher.CurrentDispatcher));
		app.Resources.MergedDictionaries.Add(new ResourceDictionary { Source = new Uri("/MyDesktop;component/Themes/FenceStyles.xaml", UriKind.Relative) });
		var settings = new AppSettings { HardwareAcceleration = false, DoubleClickToHide = false, DrawToCreate = false, GlassAutoCapture = false, FileSearchEnabled = true };
		try
		{
			new FenceManager(settings).CheckAll(args.Length > 3 && args[3] != "" ? args[3] : null, args.Length > 4 ? args[4] : null);
		}
		catch (Exception ex)
		{
			Failures.Add("检查自己出错：" + ex);
		}
		finally
		{
			KillStandIns();
		}
		File.WriteAllLines(Path.Combine(_output, $"result-{_language}.log"),
				[.. Failures.Select(f => "不符：" + f), $"{_language}：{_passed} 项符合，{Failures.Count} 项不符"]);
		return Failures.Count == 0 ? 0 : 1;
	}

	static void Check(bool ok, string what, object? got = null)
	{
		if (ok)
		{
			_passed++;
		}
		else
		{
			Failures.Add(what + (got == null ? "" : "。实际：" + got));
		}
	}

	#region 替身和日志

	static string Folder => BundledEverything.Data;

	static string Index => Path.ChangeExtension(BundledEverything.Config, "db");

	static string LogFile => Path.Combine(AppPaths.DataDir, "app.log");

	static int _logged;

	/// <summary>
	/// 这次检查自己放的程序里，正在运行的替身。电脑上真的 Everything 不在这个文件夹里，一概不碰。中英文各用一份文件夹，互不影响。
	/// </summary>
	static IEnumerable<(Process Process, string File)> StandIns()
	{
		foreach (var process in Process.GetProcessesByName("Everything"))
		{
			string? file = null;
			try
			{
				file = process.MainModule?.FileName;
			}
			catch (Exception ex) when (ex is Win32Exception or InvalidOperationException)
			{
			}
			if (file?.StartsWith(AppContext.BaseDirectory, StringComparison.OrdinalIgnoreCase) == true)
			{
				yield return (process, file);
			}
		}
	}

	static void KillStandIns()
	{
		foreach (var (process, _) in StandIns())
		{
			process.Kill();
			process.WaitForExit(2000);
		}
	}

	/// <summary>
	/// 从头来：没有组件在运行，没有旧文件，就像格律刚打开。
	/// </summary>
	static void Fresh(params string[] options)
	{
		KillStandIns();
		if (Directory.Exists(Folder))
		{
			foreach (var file in Directory.GetFiles(Folder))
			{
				File.SetAttributes(file, FileAttributes.Normal);
				File.Delete(file);
			}
		}
		Directory.CreateDirectory(Folder);
		File.WriteAllText(BundledEverything.Config, "[Everything]\r\n");
		File.WriteAllLines(Path.Combine(Folder, "文件.txt"), [Real("年终报告.txt"), Real("会议记录.txt")]);
		Behave(options);
		Reopen();
	}

	/// <summary>
	/// 搜到的文件要真的在，不在的不显示。
	/// </summary>
	static string Real(string name)
	{
		var file = Path.Combine(Directory.CreateDirectory(Path.Combine(AppPaths.DataDir, "资料")).FullName, name);
		File.WriteAllText(file, "");
		return file;
	}

	static void Behave(params string[] options) => File.WriteAllLines(Path.Combine(Folder, "替身.txt"), options);

	/// <summary>
	/// 像重新打开了格律：跟着进程的记号都清掉。
	/// </summary>
	static void Reopen()
	{
		foreach (var field in typeof(BundledEverything).GetFields(BindingFlags.Static | BindingFlags.NonPublic).Where(f => !f.IsInitOnly && !f.IsLiteral))
		{
			field.SetValue(null, field.FieldType.IsValueType ? Activator.CreateInstance(field.FieldType) : null);
		}
		_logged = ReadLog().Length;
	}

	static string[] ReadLog()
	{
		if (!File.Exists(LogFile))
		{
			return [];
		}
		using var reader = new StreamReader(new FileStream(LogFile, FileMode.Open, FileAccess.Read, FileShare.ReadWrite));
		return reader.ReadToEnd().Split('\n', StringSplitOptions.RemoveEmptyEntries).Select(l => l.Trim()).ToArray();
	}

	/// <summary>
	/// 这一段里和索引有关的日志，去掉时间。
	/// </summary>
	static List<string> Logged() => ReadLog().Skip(_logged).Select(l => l[(l.IndexOf(']') + 2)..]).Where(l => l.Contains("索引") && !l.StartsWith("速览文件搜索")).ToList();

	static string[] Done() => File.Exists(Path.Combine(Folder, "替身.log")) ? File.ReadAllLines(Path.Combine(Folder, "替身.log")) : [];

	static string[] Started() => Done().Where(l => l.StartsWith("启动")).ToArray();

	static string Join(IEnumerable<string> lines) => "[" + string.Join(" | ", lines) + "]";

	static Process? Component() => StandIns().FirstOrDefault(p => p.File.Equals(BundledEverything.Executable, StringComparison.OrdinalIgnoreCase)).Process;

	/// <summary>
	/// 做一份索引，结构和真的一样。<paramref name="lost"/> 是末尾有多少个字节断电时没写进去，<paramref name="sorted"/> 是有没有排序表。
	/// </summary>
	static byte[] Sample(int files, int lost, bool sorted = true)
	{
		using var buffer = new MemoryStream();
		using var writer = new BinaryWriter(buffer);
		writer.Write("ESDb"u8);
		writer.Write([(byte)0x14, 0, 7, 1]);
		writer.Write(sorted ? 0x2505 : 5);
		writer.Write(1);
		writer.Write(files);
		for (int i = 0; i < files; i++)
		{
			writer.Write(Encoding.ASCII.GetBytes($"{i:00000000}.txt"));
		}
		for (int i = files - 1; i >= 0 && sorted; i--)
		{
			writer.Write(i);
		}
		var data = buffer.ToArray();
		data.AsSpan(data.Length - Math.Min(lost, data.Length)).Clear();
		return data;
	}

	static string Broken(byte[] data) => $"排序表里有 1024 个零，文件 {data.Length} 字节";

	#endregion

	#region 速览

	TextBox _box = null!;
	SearchWindow _view = null!;

	void Open(params string[] icons)
	{
		_view?.Close();
		_view = new SearchWindow(_ => throw new InvalidOperationException(), this) { ShowActivated = false, Topmost = false };
		_searchWindow = _view;
		_view.Show();
		_box = (TextBox)_view.FindName("QueryBox");
		_view.RefreshEntries([.. icons.Select(name => new SearchWindow.Entry(FenceItem.Create(new DesktopEntry("::" + name, name, false, false, default)), L.SearchSourceDesktop,
				PrivacyArea.DesktopIcons))]);
	}

	List<SearchWindow.Row> Rows() => ((ListBox)_view.FindName("ResultsList")).Items.Cast<SearchWindow.Row>().ToList();

	int Files() => Rows().Count(r => r.File != null);

	int Icons() => Rows().Count(r => r.Entry != null);

	string Large() => _view.FindName("NoResultText") is TextBlock { IsVisible: true } text ? text.Text : "";

	string Small() => _view.FindName("MoreText") is TextBlock { IsVisible: true } text ? text.Text : "";

	static void Pump(int milliseconds)
	{
		var frame = new DispatcherFrame();
		var timer = new DispatcherTimer { Interval = TimeSpan.FromMilliseconds(milliseconds) };
		timer.Tick += (_, _) => { timer.Stop(); frame.Continue = false; };
		timer.Start();
		Dispatcher.PushFrame(frame);
	}

	static bool Until(Func<bool> condition, int milliseconds)
	{
		var watch = Stopwatch.StartNew();
		while (!condition())
		{
			if (watch.ElapsedMilliseconds > milliseconds)
			{
				return false;
			}
			Pump(20);
		}
		return true;
	}

	/// <summary>
	/// 存一张速览的图，文字要用眼睛看一遍。
	/// </summary>
	void Picture(string name)
	{
		_view.UpdateLayout();
		var visual = new DrawingVisual();
		using (var context = visual.RenderOpen())
		{
			var area = new Rect(0, 0, _view.ActualWidth, _view.ActualHeight);
			context.DrawRectangle(Brushes.SteelBlue, null, area);
			context.DrawRectangle(new VisualBrush((Visual)_view.Content) { Stretch = Stretch.None }, null, area);
		}
		var bitmap = new RenderTargetBitmap((int)(_view.ActualWidth * 2), (int)(_view.ActualHeight * 2), 192, 192, PixelFormats.Pbgra32);
		bitmap.Render(visual);
		var encoder = new PngBitmapEncoder();
		encoder.Frames.Add(BitmapFrame.Create(bitmap));
		using var file = File.Create(Path.Combine(_output, $"{name}-{_language}.png"));
		encoder.Save(file);
	}

	#endregion

	static string Building => _language == "en" ? "Building the file index. Files will appear when it’s ready." : "正在建立文件索引，完成后会自动显示文件";

	void CheckAll(string? samples, string? only)
	{
		// 有新文字的两种语言都跑，别的和语言没有关系，分给两路，同时跑快一些
		(string Name, Action Run)[] checks = [("坏索引自动重建", CheckRebuild), ("读得慢的好索引", CheckSlow), ("第一次建", CheckFirst)];
		checks = _language == "zh" ? [("认坏", () => CheckDamage(samples)), .. checks, ("建的时候换文字、关掉", CheckWaiting), ("只重建一次", CheckOnce)]
				: [.. checks, ("删不掉", CheckHeld), ("弹错误框", CheckBox), ("退出", CheckStop), ("用户自己装的", CheckExternal)];
		foreach (var (name, run) in checks.Where(c => only == null || c.Name == only))
		{
			try
			{
				run();
			}
			catch (Exception ex)
			{
				Failures.Add($"「{name}」没有做完：{ex}");
			}
		}
		_view?.Close();
	}

	#region 认坏

	static readonly MethodInfo? Finder = typeof(FenceManager).Assembly.GetType("MyDesktop.Core.SearchIndex")?.GetMethod("Damage");

	static string? Damage(string file) => (string?)(Finder ?? throw new MissingMethodException("还没有认坏的判断")).Invoke(null, [file]);

	static void CheckDamage(string? samples)
	{
		Fresh();
		string? Of(byte[] data)
		{
			File.WriteAllBytes(Index, data);
			return Damage(Index);
		}
		void Same(string? got, string? wanted, string what) => Check(got == wanted, what, got ?? "没坏");
		Same(Damage(Index), null, "没有索引时不算坏");
		foreach (int files in new[] { 0, 1, 2, 3, 20000, 40000 })
		{
			Same(Of(Sample(files, 0)), null, $"{files} 个文件的好索引");
			Same(Of(Sample(files, 0, sorted: false)), null, $"{files} 个文件、没有排序表的好索引");
		}
		Same(Of([.. Sample(0, 0), .. new byte[30]]), null, "没装索引服务、一个文件都没有");
		var whole = Sample(20000, 0);
		var data = whole.ToArray();
		data.AsSpan(200, 9000).Clear();
		Same(Of(data), null, "前面的名字里有很多零");
		foreach (var (lost, zeros) in new[] { (8, 2), (4096, 1024), (80000, 20000), (85000, 20000), (whole.Length - 20, 20000) })
		{
			Same(Of(Sample(20000, lost)), $"排序表里有 {zeros} 个零，文件 {whole.Length} 字节", $"末尾丢了 {lost} 个字节");
		}
		// 坏的读进来以后加了新文件再存回去，末尾已经不是零
		data = [.. Sample(20000, 4096), .. BitConverter.GetBytes(20000)];
		BitConverter.GetBytes(20001).CopyTo(data, 16);
		Same(Of(data), $"排序表里有 1024 个零，文件 {data.Length} 字节", "坏的又存回去过");
		var plain = Sample(20000, 255, sorted: false);
		Same(Of(plain), null, "没有排序表，末尾 255 个零");
		foreach (var (lost, zeros) in new[] { (256, 256), (300, 300), (4096, 4096), (9000, 4096) })
		{
			Same(Of(Sample(20000, lost, sorted: false)), $"末尾有 {zeros} 个零，文件 {plain.Length} 字节", $"没有排序表，末尾 {lost} 个零");
		}
		// 组件自己认得出的，都交给它
		Same(Of([]), null, "空文件");
		Same(Of(whole[..19]), null, "只有半个开头");
		Same(Of(new byte[9000]), null, "全是零");
		Same(Of([.. "XXXX"u8, .. Sample(20000, 4096)[4..]]), null, "开头不对");
		Same(Of([.. "BZh9"u8, .. new byte[9000]]), null, "压缩过的");
		Same(Of(whole[..70000]), null, "只剩一截");
		data = Sample(20000, 0);
		BitConverter.GetBytes(uint.MaxValue).CopyTo(data, 16);
		Same(Of(data), null, "文件数大得不合理");
		// 组件退出时可能还没有存完
		File.WriteAllBytes(Index, Sample(20000, 4096));
		using (new FileStream(Index, FileMode.Open, FileAccess.Write, FileShare.ReadWrite | FileShare.Delete))
		{
			Same(Damage(Index), null, "正在被写");
		}
		using (new FileStream(Index, FileMode.Open, FileAccess.Read, FileShare.None))
		{
			Same(Damage(Index), null, "读不了");
		}
		using (new FileStream(Index, FileMode.Open, FileAccess.Read, FileShare.ReadWrite | FileShare.Delete))
		{
			Check(Damage(Index) != null, "别人只是在读，照样认得出");
		}
		Check(Damage(Index) != null, "放开以后认得出");
		if (samples != null)
		{
			// 真的样本：脚本再拿参照实现的结果来对
			File.WriteAllLines(Path.Combine(_output, $"samples-{_language}.txt"), Directory.GetFiles(samples, "*.db").Order(StringComparer.Ordinal)
					.Select(f => Path.GetFileName(f) + "\t" + (Damage(f) is { } found ? "坏 " + found : "好")));
		}
	}

	#endregion

	void CheckRebuild()
	{
		// 两种坏法，都要自己重建，不用再打字
		foreach (var (sorted, what) in new[] { (true, "排序表里有 1024 个零"), (false, "末尾有 4096 个零") })
		{
			Fresh("建=1500");
			var bad = Sample(20000, 4096, sorted);
			File.WriteAllBytes(Index, bad);
			var settings = File.ReadAllText(BundledEverything.Config);
			Open();
			var watch = Stopwatch.StartNew();
			_box.Text = "报告";
			Check(Until(() => Large() == Building, 1400), $"{what}：刚删掉就写正在建立文件索引", Large());
			long shown = watch.ElapsedMilliseconds;
			if (sorted)
			{
				Picture("01-正在建，没有别的结果");
			}
			Check(Until(() => Files() == 1, 6000), $"{what}：建好以后自动显示文件", $"{Files()} 个文件，{Large()}");
			Check(Large() == "" && Small() == "", $"{what}：显示文件以后不再写在建");
			Check(Join(Started()) == "[启动 没有索引]", $"{what}：启动组件以前就删掉了，只启动一次", Join(Started()));
			var logged = Logged();
			Check(logged.Count == 2 && logged[0] == $"搜索索引坏了：{what}，文件 {bad.Length} 字节。已删掉，重新建立", $"{what}：日志", Join(logged));
			Check(logged.Count == 2 && Regex.IsMatch(logged[1], @"^搜索索引重建好了，用了 [12]\.\d 秒$"), $"{what}：建好了的日志", Join(logged));
			Check(File.ReadAllText(BundledEverything.Config) == settings, $"{what}：配置没动");
			Check(BundledEverything.Stop() && File.ReadAllBytes(Index).SequenceEqual(Sample(2000, 0)), $"{what}：退出时存下好的索引");
			// 好的索引下次照常用，不再重建
			Reopen();
			Open();
			_box.Text = "报告";
			Check(Until(() => Files() == 1, 4000) && Started()[^1] == "启动 好索引" && Logged().Count == 0, $"{what}：下次打开直接用好的索引", Join(Done()));
			BundledEverything.Stop();
		}
		// 建的时候关掉速览，建好以后再打开：不知道什么时候好的，不写用了多久
		Fresh("建=1500");
		File.WriteAllBytes(Index, Sample(20000, 4096));
		Open();
		_box.Text = "报告";
		Until(() => Started().Length == 1, 3000);
		Pump(300);
		_view.Dismiss();
		Pump(2500);
		Open();
		_box.Text = "报告";
		Check(Until(() => Files() == 1, 4000), "关掉再打开，能搜到");
		Check(Logged().LastOrDefault() == "搜索索引重建好了", "不知道什么时候好的，不写用了多久", Join(Logged()));
	}

	void CheckSlow()
	{
		Fresh("读=5000");
		var good = Sample(20000, 0);
		File.WriteAllBytes(Index, good);
		Open();
		var watch = Stopwatch.StartNew();
		_box.Text = "报告";
		Check(Until(() => Started().Length == 1 && Large() == L.SearchingFiles, 2000), "有索引时先写正在搜索", Large());
		Pump(1500);
		Check(Large() == L.SearchingFiles, "不到 3.5 秒还是正在搜索", Large());
		Check(Until(() => Large() == Building, 3500) && watch.ElapsedMilliseconds >= 3400, "过了 3.5 秒换成正在建立", $"{watch.ElapsedMilliseconds} 毫秒 {Large()}");
		// 换了文字不重新算 3.5 秒
		_box.Text = "会议";
		Check(Large() == Building, "换了文字马上还是正在建立", Large());
		Pump(600);
		Check(Large() == Building, "换了文字过一会儿还是正在建立", Large());
		Check(Until(() => Files() == 1, 4000), "读好以后自动显示");
		Check(Join(Started()) == "[启动 好索引]" && Logged().Count == 0 && File.ReadAllBytes(Index).SequenceEqual(good), "好的索引没有动", Join(Logged()));
		BundledEverything.Stop();
	}

	void CheckFirst()
	{
		Fresh("建=1800");
		// 桌面上有 8 个图标也对得上，文件到了只放得下 7 个，选中的是最后一个
		Open([.. Enumerable.Range(1, 8).Select(i => $"报告{i}")]);
		_box.Text = "报告";
		Check(Until(() => Small() == Building, 1500), "搜到桌面图标时写在下面", $"{Small()} / {Large()}");
		Check(Icons() == 8 && Large() == "", "建的时候桌面图标全列出来", Icons());
		var list = (ListBox)_view.FindName("ResultsList");
		list.SelectedIndex = 7;
		var chosen = ((SearchWindow.Row)list.SelectedItem).Entry;
		Picture("02-正在建，有桌面图标");
		Check(Until(() => Files() == 1, 5000), "第一次建好以后自动显示");
		Check(Small() != Building && Rows().Count(r => r.Header != null) == 2, "文件到了分成两组", Join(Rows().Select(r => r.Header ?? r.Entry?.Item.DisplayName ?? r.FileName!)));
		Check(Icons() == 8 && list.SelectedItem is SearchWindow.Row row && row.Entry == chosen, "文件到了不收起选中的那一个", Icons());
		Picture("03-建好了");
		Check(Logged().Count == 0, "第一次建不算重建，不写日志", Join(Logged()));
		BundledEverything.Stop();
	}

	void CheckWaiting()
	{
		Fresh("建=2500");
		Open();
		_box.Text = "报告";
		Check(Until(() => Large() == Building, 1500), "正在建");
		Pump(300);
		_box.Text = "会议";
		// 一直是这一句，中间不闪回正在搜索
		for (int i = 0; i < 20; i++)
		{
			if (Large() != Building)
			{
				Check(false, $"换了文字接着写正在建（第 {i * 30} 毫秒）", Large());
				break;
			}
			Pump(30);
		}
		Check(Until(() => Files() == 1, 5000) && Rows().First(r => r.File != null).FileName == "会议记录.txt", "只显示现在的文字");
		Check(Join(Done().Where(l => l.StartsWith("查"))) == "[查 会议]", "以前的文字没有交出去", Join(Done()));
		BundledEverything.Stop();

		Fresh("建=2500");
		Open();
		_box.Text = "报告";
		Until(() => Large() == Building, 1500);
		_view.Dismiss();
		Pump(3500);
		Check(!Done().Any(l => l.StartsWith("查")) && Component() != null, "关掉速览就不等了，组件接着建", Join(Done()));
		BundledEverything.Stop();

		// 关掉速览再打开，还没建好时马上就说，不再启动一次
		Fresh("建=3500");
		Open();
		_box.Text = "报告";
		Until(() => Large() == Building, 1500);
		_view.Dismiss();
		Open();
		_box.Text = "报告";
		Check(Until(() => Large() == Building, 900), "再打开马上写正在建", Large());
		Check(Until(() => Files() == 1, 6000) && Started().Length == 1, "建好以后自动显示，只启动一次", Join(Done()));
		BundledEverything.Stop();

		// 组件自己没了就不再等，不会一直写正在建
		Fresh("建=60000");
		Open();
		_box.Text = "报告";
		Until(() => Large() == Building, 1500);
		Pump(3000);
		Component()?.Kill();
		Check(Until(() => Large() != Building && Large() != L.SearchingFiles, 2000), "组件没了就不再等", Large());
	}

	void CheckOnce()
	{
		Fresh("建=100", "存=坏", "文件数=20000");
		var bad = Sample(20000, 4096);
		File.WriteAllBytes(Index, bad);
		Open();
		_box.Text = "报告";
		Check(Until(() => Files() == 1, 5000), "第一次重建好了");
		Check(BundledEverything.Stop(), "退出");
		_logged = ReadLog().Length;
		for (int i = 0; i < 2; i++)
		{
			Open("报告");
			_box.Text = "报告";
			Check(Until(() => Component() == null && !_view.Waiting && Icons() == 1, 4000), $"又坏了就不再启动，只搜桌面图标（第 {i + 1} 次）", Join(Started()));
			Pump(400);
		}
		Check(Started().Length == 1, "一共只启动过一次", Join(Started()));
		Check(Join(Logged()) == $"[搜索索引重建以后还是坏的，这次不再启动搜索组件：{Broken(bad)}]", "不再启动的日志只写一次", Join(Logged()));
		// 文件没有了也不启动
		File.Delete(Index);
		Open("报告");
		_box.Text = "报告";
		Pump(900);
		Check(Started().Length == 1, "文件没有了也不再启动", Join(Started()));
		// 下次打开格律可以再试
		File.WriteAllBytes(Index, bad);
		Reopen();
		Open();
		_box.Text = "报告";
		Check(Until(() => Files() == 1, 5000) && Started().Length == 2, "重新打开格律可以再试一次", Join(Started()));
		BundledEverything.Stop();
	}

	void CheckHeld()
	{
		var bad = Sample(20000, 4096);
		// 一会儿就放开的，等它放开再删
		Fresh("建=100");
		File.WriteAllBytes(Index, bad);
		var held = new FileStream(Index, FileMode.Open, FileAccess.Read, FileShare.Read);
		Open();
		_box.Text = "报告";
		Pump(700);
		held.Dispose();
		Check(Until(() => Files() == 1, 5000) && Join(Started()) == "[启动 没有索引]", "占着一会儿就放开，等到能删", Join(Started()));
		BundledEverything.Stop();

		// 一直不放开，叫组件不要读它
		Fresh("建=100");
		File.WriteAllBytes(Index, bad);
		using (new FileStream(Index, FileMode.Open, FileAccess.Read, FileShare.ReadWrite))
		{
			Open();
			_box.Text = "报告";
			Check(Until(() => Files() == 1, 7000), "删不掉也能重建", Large());
			Check(Join(Started()) == "[启动 坏索引 reindex]", "删不掉时带 -reindex", Join(Started()));
			string reason = new Win32Exception(32).Message + " (os error 32)";
			var logged = Logged();
			Check(logged.Count == 3 && logged[0] == $"坏的搜索索引删不掉（{reason}），改用 -reindex 重建" && logged[1] == $"搜索索引坏了：{Broken(bad)}。不读它，重新建立",
					"删不掉的日志", Join(logged));
			Check(!logged.Any(l => l.Contains(Folder)), "日志里没有路径");
		}
		Check(BundledEverything.Stop(), "退出");
		Reopen();
		Open();
		_box.Text = "报告";
		Check(Until(() => Files() == 1, 4000) && Started()[^1] == "启动 好索引", "平常启动不带 -reindex", Join(Started()));
		BundledEverything.Stop();
	}

	/// <summary>
	/// 用户自己装的那一份：另一个文件夹里的程序，默认实例名，也弹着一样的错误框。
	/// </summary>
	static Process Another(bool box)
	{
		var folder = Directory.CreateDirectory(Path.Combine(AppContext.BaseDirectory, "用户的")).FullName;
		foreach (var file in Directory.GetFiles(folder))
		{
			File.Delete(file);
		}
		var program = Path.Combine(folder, "Everything.exe");
		File.Copy(BundledEverything.Executable, program, true);
		File.WriteAllLines(Path.Combine(folder, "文件.txt"), [Real("用户的报告.txt")]);
		if (box)
		{
			File.WriteAllText(Path.Combine(folder, "弹框.txt"), "1");
		}
		var process = Process.Start(new ProcessStartInfo(program) { WorkingDirectory = folder, UseShellExecute = false, CreateNoWindow = true })!;
		Until(() => FindWindowEx(0, 0, "EVERYTHING_TASKBAR_NOTIFICATION", null) != 0 && (!box || Box(process.Id)), 5000);
		return process;
	}

	static bool Box(int pid)
	{
		for (nint window = 0; (window = FindWindowEx(0, window, "#32770", null)) != 0;)
		{
			GetWindowThreadProcessId(window, out uint owner);
			if (owner == pid && FindWindowEx(window, 0, "Static", null) != 0)
			{
				return true;
			}
		}
		return false;
	}

	void StartWithBox(int after = 1)
	{
		File.WriteAllText(Path.Combine(Folder, "弹框.txt"), after.ToString());
		BundledEverything.Start(BundledEverything.Executable, CancellationToken.None);
		Until(() => Component() is { } process && (after > 1 || Box(process.Id)), 5000);
	}

	void CheckBox()
	{
		const string found = "搜索索引坏了：搜索组件报告数据库损坏，已结束它。已删掉，重新建立";
		// 已经卡在框上了
		Fresh("建=1200");
		using var user = Another(box: true);
		File.WriteAllBytes(Index, Sample(20000, 0));
		StartWithBox();
		int stuck = Component()?.Id ?? 0;
		Open();
		_box.Text = "报告";
		Check(Until(() => Large() == Building, 2500), "弹了框：结束以后写正在建", Large());
		Check(Until(() => Files() == 1, 6000), "弹了框：重建好自动显示", $"{Large()} {Join(Done())}");
		Check(Component() is { } now && now.Id != stuck, "弹了框：换了一个进程");
		Check(Logged() is [found, _] && Logged()[1].StartsWith("搜索索引重建好了，用了 "), "弹了框的日志", Join(Logged()));
		Check(!user.HasExited && Box(user.Id), "用户自己装的也弹着一样的框，没有动它");
		// 同一次里又弹：不再重建，也不再启动，文件已经没有了也一样
		Check(BundledEverything.Stop(), "退出");
		_logged = ReadLog().Length;
		StartWithBox();
		int before = Started().Length;
		for (int i = 0; i < 2; i++)
		{
			Open("报告");
			_box.Text = "报告";
			Check(Until(() => Component() == null && !_view.Waiting && Icons() == 1, 4000), "又弹了框：结束它，只搜桌面图标", Join(Done()));
			Pump(400);
		}
		Check(Started().Length == before && Join(Logged()) == "[搜索索引重建以后还是坏的，这次不再启动搜索组件：搜索组件报告数据库损坏，已结束它]", "又弹了框的日志",
				$"{Join(Logged())} {Join(Done())}");

		// 等的时候才弹，不用再打字
		Fresh("建=800", "读=60000");
		using var third = Another(box: true);
		File.WriteAllBytes(Index, Sample(20000, 0));
		File.WriteAllText(Path.Combine(Folder, "弹框.txt"), "1500");
		Open();
		_box.Text = "报告";
		Check(Until(() => Files() == 1, 9000) && Join(Started()) == "[启动 好索引 | 启动 没有索引]", "等的时候弹了框，自己重建", $"{Large()} {Join(Done())}");
		Check(!third.HasExited, "还是没有动用户自己装的");
		BundledEverything.Stop();

		// 弹的是别的框，只是在等，不能结束它
		Fresh("读=2500", "弹框删索引=0", "弹框文字=Everything is updating.");
		File.WriteAllBytes(Index, Sample(20000, 0));
		StartWithBox();
		// 用户自己装的正弹着「索引坏了」，也不能算到这一个头上
		using var last = Another(box: true);
		int other = Component()?.Id ?? 0;
		Open();
		_box.Text = "报告";
		Pump(1500);
		Check(other != 0 && Component()?.Id == other && Logged().Count == 0, "弹的是别的框，不动它", Join(Logged()));
		KillStandIns();
	}

	void CheckStop()
	{
		// 卡在框上的马上结束，不白等 2 秒
		Fresh();
		using var user = Another(box: true);
		File.WriteAllBytes(Index, Sample(20000, 0));
		StartWithBox();
		var watch = Stopwatch.StartNew();
		bool stopped = BundledEverything.Stop();
		Check(stopped && Component() == null && watch.ElapsedMilliseconds < 1000, "卡在框上时退得掉", $"{stopped} {watch.ElapsedMilliseconds} 毫秒");
		Check(Join(Logged()) == "[搜索组件卡在索引损坏的错误框上，结束它]", "退出时卡住的日志", Join(Logged()));
		Check(!user.HasExited && Box(user.Id), "退出时也没有动用户自己装的");
		Check(BundledEverything.Start(BundledEverything.Executable, CancellationToken.None), "之后还能启动，不算用掉重建的那一次");
		Until(() => FindWindowEx(0, 0, BundledEverything.WindowClass, null) != 0, 3000);
		BundledEverything.Stop();

		// 写进磁盘：只读的文件打不开，正好看出对哪个文件做过
		string denied = "搜索索引没能写进磁盘：" + new Win32Exception(5).Message + " (os error 5)";
		foreach (var (which, count) in new[] { ("", 0), ("索引", 1), ("配置", 1) })
		{
			Fresh("只读=" + which);
			BundledEverything.Start(BundledEverything.Executable, CancellationToken.None);
			Until(() => FindWindowEx(0, 0, BundledEverything.WindowClass, null) != 0, 3000);
			Check(BundledEverything.Stop(), "写不进磁盘也照常退出：" + which);
			Check(Logged().Count(l => l == denied) == count && Logged().Count == count, $"退出以后把索引和配置写进磁盘（{which}只读）", Join(Logged()));
		}
		// 没有确认退出，不做。两个文件先都写不进去，做过就会有日志
		Fresh("退出慢=2600");
		File.WriteAllBytes(Index, Sample(2000, 0));
		BundledEverything.Start(BundledEverything.Executable, CancellationToken.None);
		Until(() => FindWindowEx(0, 0, BundledEverything.WindowClass, null) != 0, 3000);
		string[] both = [Index, BundledEverything.Config];
		Array.ForEach(both, file => File.SetAttributes(file, FileAttributes.ReadOnly));
		Check(!BundledEverything.Stop() && Logged().Count == 0, "没有确认退出就不写", Join(Logged()));
		Array.ForEach(both, file => File.SetAttributes(file, FileAttributes.Normal));
		Until(() => Component() == null, 3000);
	}

	void CheckExternal()
	{
		// 用户自己装的正在用，旁边格律自己的索引是坏的：什么都不碰
		Settings.UseExternalEverything = true;
		try
		{
			foreach (bool box in new[] { false, true })
			{
				Fresh();
				using var user = Another(box);
				var bad = Sample(20000, 4096);
				File.WriteAllBytes(Index, bad);
				var written = File.GetLastWriteTimeUtc(Index);
				Open("报告");
				// 真的要核对签名，这里只换掉核对，状态照实填
				_view.UseExternalForCheck(token =>
				{
					nint window = FindWindowEx(0, 0, "EVERYTHING_TASKBAR_NOTIFICATION", null);
					var issue = EverythingSearch.Readiness(window, token);
					return issue == ToolIssue.None ? new("好", new SearchEndpoint(user.Id, user.StartTime.ToFileTimeUtc(), window)) : new("忙", Issue: issue);
				});
				_box.Text = "";
				_box.Text = "报告";
				if (box)
				{
					Check(Until(() => Small() == L.ExternalSearchFallback, 3000), "用户自己装的卡住了：照旧说暂不可用，不说正在建", Small());
				}
				else
				{
					Check(Until(() => Files() == 1, 3000), "用户自己装的照常搜", Small());
				}
				Pump(600);
				Check(!user.HasExited && Box(user.Id) == box, "用户自己装的没有被结束");
				Check(Started().Length == 0 && Logged().Count == 0 && File.ReadAllBytes(Index).SequenceEqual(bad) && File.GetLastWriteTimeUtc(Index) == written,
						"用外部的时候，不查、不删、不启动自带的", Join(Logged()));
				// 退出格律也只找自己的
				Check(BundledEverything.Stop() && !user.HasExited, "退出时不动用户自己装的");
			}
		}
		finally
		{
			Settings.UseExternalEverything = false;
		}
	}

	#region 量时间

	/// <summary>
	/// 量三件事：查一份索引、把刚存好的写进磁盘、核对组件文件。每份新写的先绕过系统缓存，第一次读就是从磁盘读。
	/// </summary>
	static int Measure(string folder)
	{
		var lines = new List<string>();
		var flush = typeof(FenceManager).Assembly.GetType("MyDesktop.Core.SearchIndex")!.GetMethod("Flush")!;
		_ = Damage(Path.Combine(folder, "没有.db"));
		foreach (var (files, name) in new[] { (110_000, "11 万个文件"), (1_000_000, "100 万个文件"), (5_000_000, "500 万个文件") })
		{
			var file = Path.Combine(folder, "大索引.db");
			// 真的索引平均每个文件约 67 个字节
			long size = files * 67L + 20;
			using (var stream = new FileStream(file, FileMode.Create, FileAccess.Write, FileShare.None, 1 << 20))
			{
				stream.Write(Sample(0, 0)[..16]);
				stream.Write(BitConverter.GetBytes(files));
				var block = new byte[1 << 20];
				new Random(1).NextBytes(block);
				for (long left = size - 20 - 4L * files; left > 0; left -= block.Length)
				{
					stream.Write(block, 0, (int)Math.Min(left, block.Length));
				}
				for (int i = files - 1; i >= 0; i--)
				{
					stream.Write(BitConverter.GetBytes(i));
				}
			}
			var watch = Stopwatch.StartNew();
			flush.Invoke(null, [file]);
			double written = watch.Elapsed.TotalMilliseconds;
			watch.Restart();
			flush.Invoke(null, [file]);
			double again = watch.Elapsed.TotalMilliseconds;
			// 用不经过缓存的方式打开一次，系统会扔掉这个文件的缓存
			using (File.OpenHandle(file, FileMode.Open, FileAccess.Read, FileShare.Read, (FileOptions)0x20000000))
			{
			}
			watch.Restart();
			var found = Damage(file);
			double cold = watch.Elapsed.TotalMilliseconds;
			var warm = Enumerable.Range(0, 5).Select(_ =>
			{
				watch.Restart();
				Damage(file);
				return watch.Elapsed.TotalMilliseconds;
			}).Min();
			lines.Add($"{name}，{size / 1e6:0} MB：查第一次 {cold:0.0} 毫秒，再查 {warm:0.0} 毫秒，结果 {found ?? "没坏"}；写进磁盘 {written:0.0} 毫秒，已经写好的再来一次 {again:0.0} 毫秒");
			File.Delete(file);
		}
		File.WriteAllLines(Path.Combine(_output, "time.log"), lines);
		return 0;
	}

	#endregion
}
}
namespace MyDesktop.Views
{
	internal partial class SearchWindow
	{
		internal bool Waiting => _waiting;

		internal void UseExternalForCheck(Func<CancellationToken, ToolState> probe) => _detectExternal = probe;
	}
}
