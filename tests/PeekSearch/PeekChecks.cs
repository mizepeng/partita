using System.Diagnostics;
using System.Net;
using System.Net.Sockets;
using System.Text;
using System.Text.Json;
using System.Windows.Media;
using System.Windows.Media.Imaging;
using System.Windows.Controls;
using System.Reflection;
using System.Runtime.InteropServices;
using System.Windows;
using System.Windows.Interop;
using System.Windows.Threading;
using MyDesktop.Core;
using MyDesktop.Models;
using MyDesktop.Native;
using MyDesktop.Views;
using static MyDesktop.Native.NativeMethods;

namespace MyDesktop.Services
{

// 仅在测试构建中编入，使用实际分区和原生窗口消息，不启动桌面接管或全局钩子。
internal sealed partial class FenceManager
{
	[DllImport("user32", CharSet = CharSet.Unicode, SetLastError = true)]
	static extern IntPtr CreateDesktop(string name, IntPtr device, IntPtr mode, uint flags, uint access, IntPtr security);

	[DllImport("user32", SetLastError = true)]
	static extern bool SetThreadDesktop(IntPtr desktop);

	[DllImport("user32")]
	static extern bool CloseDesktop(IntPtr desktop);

	[STAThread]
	static int Main()
	{
		string id = $"PeekSearch-{Guid.NewGuid():N}";
		var desktop = CreateDesktop(id, 0, 0, 0, 0x01ff, 0);
		string report = Path.Combine(AppContext.BaseDirectory, "result.log");
		int result = 1;
		var thread = new Thread(() =>
		{
			try
			{
				if (desktop == 0 || !SetThreadDesktop(desktop))
				{
					throw new System.ComponentModel.Win32Exception(Marshal.GetLastWin32Error());
				}
				RunPrivateChecks(id);
				File.WriteAllText(report, $"PASS {id} {checks} checks {L.Current}");
				result = 0;
			}
			catch (Exception ex)
			{
				File.WriteAllText(report, ex.ToString());
			}
		});
		thread.SetApartmentState(ApartmentState.STA);
		thread.Start();
		thread.Join();
		CloseDesktop(desktop);
		return result;
	}

	static int checks;

	static void RunPrivateChecks(string id)
	{
		AppPaths.UseDataDir(Directory.CreateDirectory(Path.Combine(AppContext.BaseDirectory, id)).FullName);
		L.Init(Environment.GetCommandLineArgs().Contains("en") ? UiLanguage.English : UiLanguage.Chinese);
		var app = new Application { ShutdownMode = ShutdownMode.OnExplicitShutdown };
		SynchronizationContext.SetSynchronizationContext(new DispatcherSynchronizationContext(Dispatcher.CurrentDispatcher));
		app.Resources.MergedDictionaries.Add(new ResourceDictionary { Source = new Uri("/MyDesktop;component/Themes/FenceStyles.xaml", UriKind.Relative) });
		var settings = new AppSettings { HardwareAcceleration = false, DoubleClickToHide = false, DrawToCreate = false };
		typeof(AppSettings).GetProperty("GlassAutoCapture")?.SetValue(settings, false);
		var manager = new FenceManager(settings);
		Check(settings.FileSearchTool == FileSearch.Auto && FileSearch.Choices(FileSearch.Auto).SequenceEqual(["Everything", "Listary"]), "auto");
		Check(FileSearch.Choices("unknown").Length == 0 && FileSearch.Choices(FileSearch.Desktop).Length == 0, "desktop only");
		settings.FileSearchTool = FileSearch.Desktop;
		manager.CheckSearch();
		manager.CheckFiles();
	}

	static void Check(bool ok, string label)
	{
		if (!ok)
		{
			throw new Exception(label);
		}
		checks++;
	}

	void CheckSearch()
	{
		var file = Path.Combine(AppPaths.DataDir, "config.json");
		File.WriteAllText(file, "{\"Fences\":[]}");
		Check(!SettingsStore.ReadFrom(file).PeekSearchLockedZones && !Settings.PeekSearchLockedZones, "old config");
		Check(SettingsStore.ReadFrom(file).FileSearchTool == FileSearch.Auto, "old settings use auto");
		foreach (var choice in new[] { FileSearch.Everything, FileSearch.Listary, FileSearch.Desktop })
		{
			Settings.FileSearchTool = choice;
			SettingsStore.SaveTo(Settings, file);
			Check(SettingsStore.ReadFrom(file).FileSearchTool == choice && FileSearch.Choices(choice).Length <= 1, "manual selection");
		}
		var panel = new SettingsWindow(this, true);
		var toggle = (CheckBox)panel.FindName("PeekSearchLockedBox");
		var master = (CheckBox)panel.FindName("PeekSearchBox");
		master.IsChecked = false;
		Check(!toggle.IsEnabled, "disabled");
		master.IsChecked = true;
		Check(toggle.IsEnabled, "enabled");
		Check(((TextBlock)((StackPanel)toggle.Content).Children[0]).Text == L.PeekSearchLockedLabel, "label");
		void Toggle(bool val)
		{
			toggle.IsChecked = val;
			toggle.RaiseEvent(new RoutedEventArgs(CheckBox.ClickEvent));
			Check(Settings.PeekSearchLockedZones == val, "click value");
		}
		Toggle(true);
		SettingsStore.SaveTo(Settings, file);
		Check(SettingsStore.ReadFrom(file).PeekSearchLockedZones, "saved on");
		Toggle(false);
		SettingsStore.SaveTo(Settings, file);
		Check(!SettingsStore.ReadFrom(file).PeekSearchLockedZones, "saved off");
		(FenceWindow, FenceItem) Add(string title, bool password, bool portal = false)
		{
			var model = new FenceSettings { Title = title, PasswordLocked = password, IsPortal = portal, Locked = !password };
			if (portal)
			{
				model.FolderPath = Directory.CreateDirectory(Path.Combine(AppPaths.DataDir, title)).FullName;
			}
			Settings.Fences.Add(model);
			var zone = new FenceWindow(this, model);
			var path = Path.Combine(AppPaths.DataDir, title + ".txt");
			File.WriteAllText(path, "sample");
			var item = FenceItem.Create(new FileInfo(path));
			((IList<FenceItem>)zone.Items).Add(item);
			_windows.Add(zone);
			return (zone, item);
		}
		var (plain, visible) = Add("普通", false);
		var (privateZone, secret) = Add("私人", true);
		Add("映射", false, true);
		Add("保护映射", true, true);
		Check(SearchEntries().Single().Item == visible, "defaults exclude locked");
		toggle.IsChecked = true;
		toggle.RaiseEvent(new RoutedEventArgs(CheckBox.ClickEvent));
		Check(!Settings.PeekSearchLockedZones && toggle.IsChecked == false, "authentication unavailable");
		typeof(FenceWindow).GetField("_unlocked", BindingFlags.Instance | BindingFlags.NonPublic)!.SetValue(privateZone, true);
		Check(!privateZone.IsLockedAway && SearchEntries().Count == 1, "temporarily unlocked off");
		privateZone.Relock();
		SetPeekSearchLockedZones(true);
		Check(privateZone.IsLockedAway && SearchEntries().Count == 2, "on locked and portal exclusions");
		UsageStats.Add(secret.FullPath);
		int openCount = 0;
		_searchWindow = new SearchWindow(item => openCount++, this) { ShowActivated = false, Topmost = false };
		_searchWindow.Show();
		var input = (TextBox)_searchWindow.FindName("QueryBox");
		var list = (ListBox)_searchWindow.FindName("ResultsList");
		bool Has(FenceItem item) => list.Items.Cast<SearchWindow.Row>().Any(r => r.Entry?.Item == item);
		RefreshPeekSearch();
		Check(Has(visible) && !Has(secret), "empty query hides locked across frequent and all");
		input.Text = "私人";
		Check(Has(secret) && !Has(visible), "Chinese");
		input.Text = "sr";
		Check(Has(secret), "pinyin");
		input.Text = "   ";
		Check(!Has(secret) && Has(visible), "whitespace");
		input.Text = "私人";
		SetPeekSearchLockedZones(false);
		Check(!Has(secret) && list.SelectedItem == null && input.Text == "私人", "immediate removal");
		_searchWindow.OpenForCheck();
		Check(openCount == 0, "stale enter");
		input.Text = "普通";
		Check(Has(visible), "regular locked position is searchable");
		plain.Model.PasswordLocked = true;
		RefreshPeekSearch();
		Check(!Has(visible) && list.SelectedItem == null, "locking");
		plain.Model.PasswordLocked = false;
		RefreshPeekSearch();
		Check(Has(visible), "unlocking");
		input.Text = "";
		input.Text = "普通";
		SetPeekSearchLockedZones(true);
		Check((list.SelectedItem as SearchWindow.Row)?.Entry?.Item == visible, "preserve valid selection");
		input.Text = "私人";
		_searchWindow.OpenForCheck();
		Check(openCount == 1, "intentional open callback");
		_searchWindow.Close();
	}
	static string Sample(string folder, string name)
	{
		var dir = Directory.CreateDirectory(Path.Combine(AppPaths.DataDir, folder));
		var path = Path.Combine(dir.FullName, name);
		File.WriteAllText(path, "test");
		return path;
	}

	static byte[] EncodeReply(string[] paths)
	{
		using var buffer = new MemoryStream();
		using var writer = new BinaryWriter(buffer, Encoding.Unicode);
		writer.Write(paths.Length);
		writer.Write(paths.Length);
		writer.Write(0);
		writer.Write(68);
		writer.Write(1);
		int offset = 20 + 8 * paths.Length;
		foreach (var path in paths)
		{
			writer.Write(0);
			writer.Write(offset);
			offset += 14 + 2 * path.Length;
		}
		foreach (var path in paths)
		{
			writer.Write(path.Length);
			writer.Write(Encoding.Unicode.GetBytes(path + "\0"));
			writer.Write(DateTime.UnixEpoch.ToFileTimeUtc());
		}
		return buffer.ToArray();
	}

	static bool Reply(nint target, nint sender, int id, byte[] bytes)
	{
		nint memory = Marshal.AllocHGlobal(bytes.Length);
		try
		{
			Marshal.Copy(bytes, 0, memory, bytes.Length);
			var data = new COPYDATASTRUCT { dwData = id, cbData = bytes.Length, lpData = memory };
			return SendCopyDataTimeout(target, WM_COPYDATA, sender, ref data, 2, 100, out var ok) != 0 && ok != 0;
		}
		finally
		{
			Marshal.FreeHGlobal(memory);
		}
	}

	static void Pump(int milliseconds)
	{
		var frame = new DispatcherFrame();
		var timer = new DispatcherTimer { Interval = TimeSpan.FromMilliseconds(milliseconds) };
		timer.Tick += (_, _) => { timer.Stop(); frame.Continue = false; };
		timer.Start();
		Dispatcher.PushFrame(frame);
	}

	static void Until(Func<bool> condition)
	{
		var watch = Stopwatch.StartNew();
		while (!condition() && watch.ElapsedMilliseconds < 3000)
		{
			Pump(10);
		}
		Check(condition(), "timed out");
	}

	static void Reject(Action decode)
	{
		try
		{
			decode();
		}
		catch
		{
			checks++;
			return;
		}
		throw new Exception("accepted invalid reply");
	}

	void CheckListary(string path)
	{
		using var timer = new CancellationTokenSource(4000);
		var token = timer.Token;
		using var listener = new TcpListener(IPAddress.Loopback, 0);
		listener.Start();
		int port = ((IPEndPoint)listener.LocalEndpoint).Port;
		using var process = Process.GetCurrentProcess();
		var endpoint = new SearchEndpoint(FileSearch.Listary, process.Id, process.StartTime.ToFileTimeUtc(), 0, port);
		Check(endpoint.Alive(), $"listener {port} vs {ListarySearch.ListeningPort(process.Id)}");
		var server = Task.Run(async () =>
		{
			using var client = await listener.AcceptTcpClientAsync(token);
			using var stream = client.GetStream();
			var bytes = new List<byte>();
			while (bytes.Count < 16384)
			{
				var value = stream.ReadByte();
				if (value < 0)
				{
					throw new EndOfStreamException();
				}
				bytes.Add((byte)value);
				if (bytes.TakeLast(4).SequenceEqual("\r\n\r\n"u8.ToArray()))
				{
					break;
				}
			}
			var headers = Encoding.ASCII.GetString(bytes.ToArray());
			int length = int.Parse(headers.Split("\r\n").Single(x => x.StartsWith("Content-Length:")).Split(':')[1]);
			var content = new byte[length];
			await stream.ReadExactlyAsync(content, token);
			using var json = JsonDocument.Parse(content);
			var body = json.RootElement;
			bool matches = headers.StartsWith("POST /api/v1/search HTTP/1.1") && headers.Contains("Content-Type: application/json")
					&& body.GetProperty("query").GetString() == "报告 甲" && body.GetProperty("limit").GetInt32() == 32 && body.GetProperty("types")[0].GetString() == "file";
			var results = new[]
			{
				new { name = Path.GetFileName(path), path, type = "file", modified_at = "2026-12-01T09:00:00+08:00" },
				new { name = "dir", path = "C:\\dir", type = "folder", modified_at = "" },
			};
			var reply = JsonSerializer.SerializeToUtf8Bytes(new { ok = true, data = new { query = "报告 甲", offset = 0, results, total = 5 } });
			await stream.WriteAsync(Encoding.ASCII.GetBytes($"HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {reply.Length}\r\n\r\n"), token);
			await stream.WriteAsync(reply, token);
			return matches;
		});
		var view = new SearchWindow(_ => throw new InvalidOperationException(), this) { ShowActivated = false, Topmost = false };
		_searchWindow = view;
		view.Show();
		view.RefreshEntries([]);
		view.UseMock(endpoint);
		var input = (TextBox)view.FindName("QueryBox");
		var list = (ListBox)view.FindName("ResultsList");
		input.Text = "报告 甲";
		view.OpenForCheck();
		Until(() => !view.Waiting);
		var selected = (list.SelectedItem as SearchWindow.Row)?.File;
		Check(server.GetAwaiter().GetResult() && selected?.Path == path && selected.Modified?.Hour == 1, "Listary POST and dates");
		Check(list.Items.Count == 2 && list.Items[0] is SearchWindow.Row { Provider: FileSearch.Listary }, "only Listary files");
		Check(((TextBlock)view.FindName("MoreText")).Visibility == Visibility.Visible, "truncation");
		view.Dismiss();
		view.Close();
		listener.Stop();
		Check(!endpoint.Alive(), "listener disappeared");
		Reject(() => ListarySearch.Decode("{\"ok\":false}"u8.ToArray(), "test"));
		Reject(() => ListarySearch.Decode("invalid"u8.ToArray(), "test"));
	}

	void CheckFiles()
	{
		Check(FileSearch.CanQuery("报告 甲") && !FileSearch.CanQuery("a ") && !FileSearch.CanQuery("*.doc") && !FileSearch.CanQuery("ab:") && !FileSearch.CanQuery("👋"), "literal");
		Check(SearchRanking.Split(10, 10) == (4, 4) && SearchRanking.Split(2, 12) == (2, 6) && SearchRanking.Split(10, 1) == (7, 1)
				&& SearchRanking.Split(0, 12) == (0, 8), "slots");
		string older = Sample("a", "报告 甲.txt"), newer = Sample("b", "报告 甲.txt");
		string hidden = Sample("private", "报告 甲.txt"), adjacent = Sample("private2", "报告 甲.txt");
		string desktop = Sample("desk", "报告 甲.txt");
		var token = CancellationToken.None;
		var scope = SearchProtection.Create([Path.GetDirectoryName(hidden)!], token)!;
		Check(scope != null && !scope.Allows(hidden) && scope.Allows(adjacent) && !scope.Allows(Path.GetDirectoryName(older)!), "subtree");
		Check(SearchProtection.Create([@"\\example\folder"], token) == null && !scope!.Allows(@"C:\..\invalid"), "unsafe path");
		var now = DateTime.UtcNow;
		var batch = new SearchBatch([new(older, now.AddDays(-1)), new(newer, now), new(hidden, now), new(older, null), new(desktop, now)]);
		var sorted = SearchRanking.Files(batch, "报告 甲", [desktop], scope!, token);
		Check(sorted.Count == 2 && sorted[0].Path == newer, "date, protection and deduplication");
		batch.Files.Add(new(adjacent, null));
		Check(SearchRanking.Files(batch, "报告 甲", [desktop], scope!, token)[0].Path == older, "missing timestamp");
		batch.Files.RemoveAt(batch.Files.Count - 1);
		FileSearchUsage.Add(older);
		Check(SearchRanking.Files(batch, "报告 甲", [desktop], scope!, token)[0].Path == older, "usage before timestamp");
		var history = Path.Combine(AppPaths.DataDir, "file-search.json");
		Check(!File.ReadAllText(history).Contains("PeekSearch-") && FileSearchUsage.Get(older.ToUpperInvariant(), now) > 0, "hashed");
		File.WriteAllText(history + ".tmp", "test");
		Check(FileSearchUsage.Clear() && FileSearchUsage.Get(older, now) == 0 && !File.Exists(history) && !File.Exists(history + ".tmp"), "clear");
		var bad = EncodeReply([older]);
		Array.Fill(bad, (byte)255, 24, 4);
		Reject(() => EverythingSearch.Decode(bad));
		Reject(() => EverythingSearch.Decode(new byte[12]));
		Check(EverythingSearch.Decode(EncodeReply([older])).Files.Single().Modified == DateTime.UnixEpoch, "FILETIME");
		string exact = Sample("names", "报告"), stem = Sample("names", "报告.txt"), prefix = Sample("names", "报告书.txt");
		FileSearchUsage.Add(prefix);
		var names = new SearchBatch([new(prefix, now), new(stem, null), new(exact, null)]);
		Check(SearchRanking.Files(names, "报告", [], scope!, token).Select(f => f.Path).SequenceEqual([exact, stem, prefix]), "exact before usage");
		var icons = names.Files.Select(f => new SearchWindow.Entry(FenceItem.Create(new FileInfo(f.Path)), "test", PrivacyArea.DesktopIcons)).ToList();
		UsageStats.Add(prefix);
		Check(SearchRanking.Desktop(icons, "报告", "报告").First().Item.FullPath == exact, "desktop exact first");
		var numeric = new SearchBatch([new(Sample("names", "报告10.txt"), null), new(Sample("names", "报告2.txt"), null)]);
		Check(SearchRanking.Files(numeric, "报告", [], scope!, token)[0].Path.EndsWith("2.txt"), "natural order");
		CheckListary(older);
		CheckWindow(hidden);
		if (Environment.GetEnvironmentVariable("PARTITA_SIGNED_FIXTURES") is { } dir)
		{
			foreach (string name in new[] { "Everything-1.4.1.1032", "Everything-1.5.0.1424b", "Listary-7.1.0.51" })
			{
				Check(FileSearch.Trusted(Path.Combine(dir, name + ".bin"), name.Split('-')[0], out var version) && version.Major > 0, "signature " + name);
			}
		}
	}

	void CheckWindow(string hidden)
	{
		using var process = Process.GetCurrentProcess();
		using var mock = new HwndSource(new HwndSourceParameters("PeekCheck") { ParentWindow = -3, WindowStyle = 0 });
		var endpoint = new SearchEndpoint(FileSearch.Everything, process.Id, process.StartTime.ToFileTimeUtc(), mock.Handle, 0);
		string[] names = ["报告.pdf", "报告模板.docx", "报告摘要.txt", "报告附件.xlsx", "项目报告.pdf", "季度报告.docx", "需求报告.pdf", "回归报告.txt", "年度报告.xlsx", "调研报告.pdf", "设计报告.pdf"];
		string[] folders = [@"工作文档\项目归档", @"文档\模板", @"工作文档\会议记录", @"财务\2026"];
		var paths = names.Select((name, i) => Sample(folders[i % folders.Length], name)).ToArray();
		var entries = new List<SearchWindow.Entry>();
		for (int i = 0; i < 10; i++)
		{
			string[] titles = ["报告草稿", "报告提纲", "本周报告", "进度报告"];
			var item = FenceItem.Create(new FileInfo(Sample("icons", (i < titles.Length ? titles[i] : $"专项报告 {i}") + ".txt")));
			var icon = new SHFILEINFO();
			if (SHGetFileInfo("sample.txt", 128, ref icon, (uint)Marshal.SizeOf<SHFILEINFO>(), SHGFI_ICON | SHGFI_USEFILEATTRIBUTES) != 0 && icon.hIcon != 0)
			{
				try
				{
					item.Icon = Imaging.CreateBitmapSourceFromHIcon(icon.hIcon, Int32Rect.Empty, BitmapSizeOptions.FromEmptyOptions());
				}
				finally
				{
					DestroyIcon(icon.hIcon);
				}
			}
			entries.Add(new(item, i % 2 == 0 ? L.SearchSourceDesktop : L.SearchSourceFence("工作"), PrivacyArea.DesktopIcons));
		}
		Settings.Fences.Add(new FenceSettings { IsPortal = true, PasswordLocked = true, FolderPath = Path.GetDirectoryName(hidden)! });
		int calls = 0;
		bool ignore = false;
		bool valid = false;
		bool stale = false;
		mock.AddHook((nint h, int msg, nint w, nint p, ref bool handled) =>
		{
			if (msg == 0x400)
			{
				handled = true;
				return (int)w == 1 ? 4 : 1;
			}
			if (msg != WM_COPYDATA)
			{
				return 0;
			}
			handled = true;
			var copy = Marshal.PtrToStructure<COPYDATASTRUCT>(p);
			var bytes = new byte[copy.cbData];
			Marshal.Copy(copy.lpData, bytes, 0, bytes.Length);
			int id = BitConverter.ToInt32(bytes, 4);
			calls++;
			valid = copy.dwData == 18 && BitConverter.ToInt32(bytes) == (int)w && BitConverter.ToInt32(bytes, 16) == 32
					&& Encoding.Unicode.GetString(bytes, 28, bytes.Length - 28) == "file:\"报告\"\0";
			if (!ignore)
			{
				var data = EncodeReply([..paths, hidden, entries[0].Item.FullPath]);
				stale = !Reply(w, h, id - 1, data);
				Reply(w, h, id, data);
			}
			return 1;
		});
		Check(EverythingSearch.Ready(mock.Handle, CancellationToken.None), "version and readiness");
		Check(SearchProtection.Create(ProtectedSearchPaths(), CancellationToken.None) != null, "valid fixture");
		using (var receiver = new EverythingSearch())
		using (var timer = new CancellationTokenSource(2000))
		{
			var query = receiver.QueryAsync(endpoint, "报告", timer.Token);
			Until(() => query.IsCompleted);
			Check(query.GetAwaiter().GetResult().Files.Count == paths.Length + 2 && valid && stale, "QUERY2W response");
			calls = 0;
		}
		int opens = 0;
		var view = new SearchWindow(_ => opens++, this) { ShowActivated = false, Topmost = false };
		_searchWindow = view;
		view.Show();
		view.RefreshEntries(entries);
		view.UseMock(endpoint);
		var input = (TextBox)view.FindName("QueryBox");
		var list = (ListBox)view.FindName("ResultsList");
		List<SearchWindow.Row> Rows() => list.Items.Cast<SearchWindow.Row>().ToList();
		input.Text = "报";
		Pump(180);
		Check(calls == 0 && Rows().Count == 8, "single character");
		input.Text = "报告";
		input.Text = "报告2";
		input.Text = "报告";
		Check(Rows().Count == 4 && view.Waiting, "initial four");
		list.SelectedIndex = 2;
		var selected = ((SearchWindow.Row)list.SelectedItem).Entry;
		Until(() => !view.Waiting);
		Check(calls == 1 && valid && stale && Rows().Count(r => r.File != null) == 4 && Rows().Count(r => r.Entry != null) == 4,
				$"4+4 and wire format calls={calls} valid={valid} stale={stale} rows={Rows().Count}");
		Check((list.SelectedItem as SearchWindow.Row)?.Entry == selected, "stable selection");
		view.UpdateLayout();
		Check(view.ActualWidth > 400 && view.ActualHeight > 350, "layout");
		var bitmap = new RenderTargetBitmap((int)view.ActualWidth, (int)view.ActualHeight, 96, 96, PixelFormats.Pbgra32);
		bitmap.Render(view);
		var encoder = new PngBitmapEncoder();
		encoder.Frames.Add(BitmapFrame.Create(bitmap));
		using (var output = File.Create(Path.Combine(AppContext.BaseDirectory, $"peek-{L.Current}.png")))
		{
			encoder.Save(output);
		}
		view.TabForCheck();
		Check((list.SelectedItem as SearchWindow.Row)?.File != null, "Tab");
		view.TabForCheck();
		Check((list.SelectedItem as SearchWindow.Row)?.Entry == selected, "Tab back");
		view.ExpandForCheck();
		Check(Rows().Count(r => r.File != null) == 11 && Rows().All(r => r.File?.Path != hidden), "expanded protection");
		view.TabForCheck();
		input.Text = "";
		Check(Rows().All(r => r.File == null), "clear");
		ignore = true;
		input.Text = "报告";
		Until(() => !view.Waiting);
		Check(calls == 2 && Rows().Count == 8 && Rows().All(r => r.File == null), "timeout fallback");
		ignore = false;
		input.Text = "";
		input.Text = "报告";
		Until(() => !view.Waiting);
		view.TabForCheck();
		Check((list.SelectedItem as SearchWindow.Row)?.File != null, "recovered");
		Settings.FileSearchTool = FileSearch.Everything;
		view.SelectMockForCheck();
		Settings.PrivacyMode = true;
		view.CheckSearchScope();
		Check(Rows().All(r => r.File == null) && list.SelectedItem == null, "privacy clears selected file");
		view.OpenForCheck();
		input.Text = "报告3";
		Pump(190);
		Check(calls == 3 && opens == 0, "no query or activation in privacy mode");
		Settings.FileSearchTool = FileSearch.Desktop;
		Settings.PrivacyMode = false;
		view.UseMock(endpoint);
		input.Text = "报告2";
		view.Dismiss();
		Pump(220);
		Check(calls == 3 && opens == 0 && list.Items.Count == 0, "dismiss");
		view.Close();
	}

}
}
namespace MyDesktop.Views
{
	internal partial class SettingsWindow
	{
		internal SettingsWindow(MyDesktop.Services.FenceManager manager, bool isolated)
		{
			_manager = manager;
			_restartReasons = [];
			_rules = [];
			InitializeComponent();
		}
	}
	internal partial class SearchWindow
	{
		internal void OpenForCheck() => OpenSelected();

		internal void UseMock(SearchEndpoint endpoint)
		{
			StopSession();
			_choice = FileSearch.Desktop;
			_session = new();
			_paths = _manager.ProtectedSearchPaths();
			_detection = Task.FromResult<SearchEndpoint?>(endpoint);
		}

		internal void SelectMockForCheck() => _choice = FileSearch.Everything;
		internal void TabForCheck() => SwitchGroup();
		internal void ExpandForCheck() => ExpandGroup_Click(new Button { DataContext = ResultsList.Items.Cast<Row>().First(r => r.IsFileGroup) }, new());
		internal bool Waiting => _waiting;
	}
}
