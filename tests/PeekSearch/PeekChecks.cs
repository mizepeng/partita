using System.Diagnostics;
using System.Text;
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
		Log.Init(AppPaths.DataDir);
		L.Init(Environment.GetCommandLineArgs().Contains("en") ? UiLanguage.English : UiLanguage.Chinese);
		var app = new Application { ShutdownMode = ShutdownMode.OnExplicitShutdown };
		SynchronizationContext.SetSynchronizationContext(new DispatcherSynchronizationContext(Dispatcher.CurrentDispatcher));
		app.Resources.MergedDictionaries.Add(new ResourceDictionary { Source = new Uri("/MyDesktop;component/Themes/FenceStyles.xaml", UriKind.Relative) });
		var settings = new AppSettings { HardwareAcceleration = false, DoubleClickToHide = false, DrawToCreate = false };
		typeof(AppSettings).GetProperty("GlassAutoCapture")?.SetValue(settings, false);
		var manager = new FenceManager(settings);
		manager.CheckSearch();
		manager.CheckFiles();
		manager.CheckInitials();
	}

	// 只看速览文件搜索的诊断行，核对条数和不含搜索词。
	static string[] SearchLog()
	{
		var file = Path.Combine(AppPaths.DataDir, "app.log");
		return File.Exists(file) ? File.ReadAllLines(file).Where(l => l.Contains("速览文件搜索")).ToArray() : [];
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
		Check(!SettingsStore.ReadFrom(file).UseExternalEverything && !Settings.UseExternalEverything, "bundled by default");
		Check(!SettingsStore.ReadFrom(file).FileSearchEnabled && !new AppSettings().FileSearchEnabled, "old settings keep desktop only");
		File.WriteAllText(file, "{\"Fences\":[],\"FileSearchTool\":\"Auto\",\"StartEverythingOnSearch\":true}");
		var legacy = SettingsStore.ReadFrom(file);
		Check(!legacy.FileSearchEnabled && !legacy.UseExternalEverything, "old provider preference must not authorize a search source");
		Settings.FileSearchEnabled = true;
		SettingsStore.SaveTo(Settings, file);
		Check(SettingsStore.ReadFrom(file).FileSearchEnabled, "startup stored");
		var panel = new SettingsWindow(this, true);
		var start = (CheckBox)panel.FindName("FileSearchBox");
		((CheckBox)panel.FindName("PeekSearchBox")).IsChecked = true;
		panel.LoadSearchForCheck();
		Check(start.IsChecked == true && start.IsEnabled, "file search setting");
		Settings.FileSearchEnabled = false;
		panel.LoadSearchForCheck();
		Check(start.IsChecked == false, "reset startup off");
		CheckFileSearchSwitch(panel, start);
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
	/// <summary>
	/// 开启本机文件搜索必须经过说明和管理员授权，任何一步没同意都不开启。索引服务是假的，不装卸真实服务。
	/// </summary>
	void CheckFileSearchSwitch(SettingsWindow panel, CheckBox box)
	{
		var service = EverythingIndexService.State.Restricted;
		var changes = new List<bool>();
		bool approve = false;
		panel.UseService(() => service, (install, _) =>
		{
			changes.Add(install);
			if (approve)
			{
				service = install ? EverythingIndexService.State.Installed : EverythingIndexService.State.Absent;
			}
			return Task.FromResult(approve);
		});
		var button = (Button)panel.FindName("SearchServiceButton");
		var status = (TextBlock)panel.FindName("SearchActual");
		// 点一下控件，在随后弹出的对话框里选第 choice 个按钮（负数表示直接关闭），返回对话框里的文字，没弹出就返回空
		string Click(System.Windows.Controls.Primitives.ButtonBase control, int choice)
		{
			string shown = "";
			var timer = new DispatcherTimer { Interval = TimeSpan.FromMilliseconds(40) };
			timer.Tick += (_, _) =>
			{
				if (Application.Current.Windows.OfType<MessageDialog>().FirstOrDefault(d => d.IsLoaded) is not { } dialog)
				{
					return;
				}
				timer.Stop();
				shown = string.Join("\n", ((Panel)dialog.FindName("MessagePanel")).Children.OfType<TextBlock>().Select(t => t.Text));
				var buttons = ((Panel)dialog.FindName("ButtonPanel")).Children.OfType<Button>().ToList();
				if (choice < 0)
				{
					dialog.Close();
				}
				else
				{
					buttons[choice].RaiseEvent(new RoutedEventArgs(Button.ClickEvent));
				}
			};
			timer.Start();
			if (control is CheckBox check)
			{
				check.IsChecked = check.IsChecked != true;
			}
			else if (control is RadioButton radio)
			{
				radio.IsChecked = true;
			}
			control.RaiseEvent(new RoutedEventArgs(System.Windows.Controls.Primitives.ButtonBase.ClickEvent));
			Until(() => !panel.SearchBusy);
			timer.Stop();
			return shown;
		}
		panel.ShowActivated = false;
		panel.Show();
		panel.LoadSearchForCheck();
		Until(() => !panel.SearchBusy);
		Check(Click(box, 0).Length > 0 && box.IsChecked == false && !Settings.FileSearchEnabled && changes.Count == 0, "blocked service explains and stays off");
		service = EverythingIndexService.State.Absent;
		panel.LoadSearchForCheck();
		Until(() => !panel.SearchBusy);
		Check(button.Visibility == Visibility.Collapsed && status.Text == L.SearchComponentMissing, "no service button before turning on");
		string consent = Click(box, 1);
		Check(consent.Length > 0 && box.IsChecked == false && !Settings.FileSearchEnabled && changes.Count == 0, "cancel stays off without elevation");
		Click(box, -1);
		Check(box.IsChecked == false && !Settings.FileSearchEnabled && changes.Count == 0, "closing the notice stays off");
		Click(box, 0);
		Check(changes.SequenceEqual([true]) && box.IsChecked == false && !Settings.FileSearchEnabled, "declined administrator approval stays off");
		approve = true;
		Click(box, 0);
		Check(changes.SequenceEqual([true, true]) && box.IsChecked == true && Settings.FileSearchEnabled, "approval turns on");
		Check(button.Visibility == Visibility.Visible && Equals(button.Content, L.SearchServiceRemove) && status.Text.StartsWith(L.SearchServiceStatus), "service can be removed");
		Check(Click(box, 0) == "" && box.IsChecked == false && !Settings.FileSearchEnabled && changes.Count == 2, "turning off keeps the service");
		// 旧版本只选了文件夹、没装服务的用户：继续可用，给一个改搜整台电脑的入口
		service = EverythingIndexService.State.Absent;
		Settings.FileSearchEnabled = true;
		panel.LoadSearchForCheck();
		Until(() => !panel.SearchBusy);
		Check(button.Visibility == Visibility.Visible && Equals(button.Content, L.SearchServiceUpgrade) && status.Text.StartsWith(L.SearchFolderStatus), "folder users can upgrade");
		Check(Click(button, 1) == consent && Settings.FileSearchEnabled && changes.Count == 2, "declined upgrade keeps folder search");
		Click(button, 0);
		Check(changes.Count == 3 && Settings.FileSearchEnabled && service == EverythingIndexService.State.Installed, "upgrade to whole PC");
		Click(button, 0);
		Check(changes.Count == 4 && !changes[3] && !Settings.FileSearchEnabled && box.IsChecked == false && button.Visibility == Visibility.Collapsed, "removing the service turns off");
		CheckExternalSwitch(panel, box, Click);
		Check(changes.Count == 4, "external transitions never install or remove a service");
		panel.Hide();
	}

	void CheckExternalSwitch(SettingsWindow panel, CheckBox box, Func<System.Windows.Controls.Primitives.ButtonBase, int, string> click)
	{
		// 从已关闭文件搜索的配置开始。外部探测只返回合成状态，不会寻找日常实例。
		int probes = 0, stops = 0;
		bool canStop = true;
		panel.UseExternalForCheck(_ =>
		{
			Interlocked.Increment(ref probes);
			return new ToolState(L.ExternalSearchMissing, Issue: ToolIssue.NotRunning);
		}, () =>
		{
			Interlocked.Increment(ref stops);
			return canStop;
		});
		var external = (RadioButton)panel.FindName("ExternalSearchRadio");
		var bundled = (RadioButton)panel.FindName("BundledSearchRadio");
		var refresh = (Button)panel.FindName("ExternalSearchRefreshButton");
		var service = (Button)panel.FindName("SearchServiceButton");
		var options = (Button)panel.FindName("SearchOptionsButton");
		var status = (TextBlock)panel.FindName("SearchActual");
		Check(bundled.IsChecked == true && external.IsEnabled, "bundled initially selected, external can be preselected");
		Check(click(external, 0) == "" && Settings.UseExternalEverything && !Settings.FileSearchEnabled && box.IsChecked == false, "select without enabling");
		Check(click(box, 0) == "" && Settings.FileSearchEnabled && box.IsChecked == true, "external enables without elevation");
		Check(service.Visibility != Visibility.Visible && (!options.IsEnabled || options.Visibility != Visibility.Visible), "no bundled controls for external");
		int before = probes;
		Check(refresh.IsEnabled && refresh.Visibility == Visibility.Visible && click(refresh, 0) == "" && probes > before, "external manual refresh");
		Check(status.Text.Contains(L.ExternalSearchMissing) && status.Text.Contains(L.SearchDesktopFallback), "missing external displays fallback");
		before = probes;
		Settings.PrivacyMode = true;
		panel.RefreshFileSearch();
		Until(() => !panel.SearchBusy);
		Check(!refresh.IsEnabled && probes == before && status.Text == L.SearchPrivacyPaused, "privacy skips external settings detection");
		Settings.PrivacyMode = false;
		panel.RefreshFileSearch();
		Until(() => !panel.SearchBusy);
		var file = Path.Combine(AppPaths.DataDir, "external-options.json");
		SettingsStore.SaveTo(Settings, file);
		var saved = SettingsStore.ReadFrom(file);
		Check(saved.UseExternalEverything && saved.FileSearchEnabled && !saved.ResumeBundledFolderSearch, "external preference persisted");
		Check(click(bundled, 1).Length > 0 && Settings.UseExternalEverything && external.IsChecked == true && Settings.FileSearchEnabled,
				"canceling service consent preserves active external choice");
		Check(click(box, 0) == "" && !Settings.FileSearchEnabled && Settings.UseExternalEverything && stops == 0, "disabling external never stops a client");
		Check(click(bundled, 0) == "" && !Settings.UseExternalEverything && !Settings.FileSearchEnabled, "return to bundled while disabled");

		// 模拟旧版只索引指定文件夹的授权。只写入本轮专属的数据目录，不使用用户的索引、服务或客户端。
		Check(AppPaths.IsCustomDataDir && BundledEverything.Config.StartsWith(AppPaths.DataDir) && !File.Exists(BundledEverything.Config), "private folder fixture");
		Directory.CreateDirectory(BundledEverything.Data);
		File.WriteAllText(BundledEverything.Config, "[Everything]\r\nauto_include_fixed_volumes=0\r\n");
		try
		{
			Settings.FileSearchEnabled = true;
			panel.LoadSearchForCheck();
			Until(() => !panel.SearchBusy);
			Check(click(external, 0) == "" && stops == 1 && Settings.UseExternalEverything && Settings.ResumeBundledFolderSearch, "switch from folder index");
			SettingsStore.SaveTo(Settings, file);
			Check(SettingsStore.ReadFrom(file).ResumeBundledFolderSearch, "legacy folder authorization persisted across restart");
			Check(click(bundled, 0) == "" && !Settings.UseExternalEverything && Settings.FileSearchEnabled, "resume folder index without elevation");
			canStop = false;
			Check(click(external, 0).Length > 0 && stops == 2 && !Settings.UseExternalEverything && Settings.FileSearchEnabled && bundled.IsChecked == true,
					"failure to stop bundled client restores bundled mode");
			canStop = true;
			Check(click(external, 0) == "" && stops == 3 && Settings.ResumeBundledFolderSearch, "remember folder mode on retry");
			Check(click(box, 0) == "" && !Settings.ResumeBundledFolderSearch && !Settings.FileSearchEnabled, "explicit disabling clears folder authorization");
			Check(click(box, 0) == "" && click(bundled, 1).Length > 0 && Settings.UseExternalEverything, "stale config cannot bypass consent");
			Check(click(box, 0) == "" && click(bundled, 0) == "" && !Settings.UseExternalEverything && !Settings.FileSearchEnabled, "restore disabled state");
		}
		finally
		{
			File.Delete(BundledEverything.Config);
		}
	}

	void CheckInitials()
	{
		const string title = "Internet Download Manager";
		Check(SearchInitials.Find(title, "idm", out bool full)?.SequenceEqual([0, 9, 18]) == true && full, "IDM word initials");
		Check(SearchInitials.Find("InternetDownloadManager", "IDM", out full) != null && full, "camel case");
		Check(SearchInitials.Find("Visual-Studio_Code", "vsC", out full) != null && full, "separators");
		Check(SearchInitials.Find("IndexDream", "idm", out _) == null && SearchInitials.Find("random", "rdm", out _) == null, "not a subsequence");
		Check(SearchInitials.Find("Windows Media Player Legacy", "wmp", out full) != null && !full, "partial initials");
		Reject(() => SearchInitials.ApplicationQuery("a|b"));
		var command = BundledEverything.Command();
		Check(command.FileName == BundledEverything.Executable && command.ArgumentList.Contains("-startup") && command.ArgumentList.Contains("-first-instance")
				&& !command.UseShellExecute && command.CreateNoWindow && command.WindowStyle == ProcessWindowStyle.Hidden, "quiet startup");
		Check(command.ArgumentList.Contains(BundledEverything.Instance) && command.ArgumentList.Contains(BundledEverything.Config)
				&& BundledEverything.Config.StartsWith(AppPaths.DataDir) && BundledEverything.Instance.StartsWith("PartitaTest"), "private index and instance");
		Check(EverythingIndexService.Inspect() == EverythingIndexService.State.Restricted, "cannot install services for custom test profiles");
		Check(!EverythingIndexService.IsOurs("\"C:\\Other\\Everything.exe\" -svc"), "do not touch external service");
		Check(EverythingIndexService.IsOurs("\"" + BundledEverything.Executable + "\" -svc -instance PartitaSearch"), "own service executable");
		foreach (bool install in new[] { true, false })
		{
			var action = EverythingIndexService.Command(install);
			Check(action.FileName == BundledEverything.Executable && action.Verb == "runas" && action.UseShellExecute
					&& action.ArgumentList.SequenceEqual(["-instance", "PartitaSearch", install ? "-install-service" : "-uninstall-service"]), "service command only");
		}
		// 卷列表按原生格式写：每项加双引号，反斜杠再转义一次。第三个卷模拟可移动卷。
		string[] guids = [@"\\?\Volume{0000000a-0000-0000-0000-000000000000}", @"\\?\Volume{0000000b-0000-0000-0000-000000000000}",
				@"\\?\Volume{0000000c-0000-0000-0000-000000000000}"];
		string volumeLine = "ntfs_volume_guids=" + string.Join(",", guids.Select(g => "\"" + g.Replace(@"\", @"\\") + "\""));
		bool Removable(string volume) => volume == guids[2];
		var ini = new List<string> { "[Everything]", "exclude_folders=keep", "auto_include_fixed_volumes=1", "auto_include_removable_volumes=0",
				volumeLine, "ntfs_volume_includes=1,1,0", "folders=keep" };
		EverythingIndexService.ApplyMode(ini, false, Removable);
		Check(ini.Contains("auto_include_fixed_volumes=0") && ini.Contains("ntfs_volume_includes=0,0,0") && ini.Contains("folders=keep")
				&& ini.Contains("exclude_folders=keep"), "normal mode excludes listed volumes");
		EverythingIndexService.ApplyMode(ini, true, Removable);
		Check(ini.Contains("auto_include_fixed_volumes=1") && ini.Contains("ntfs_volume_includes=1,1,0") && ini.Contains(volumeLine)
				&& ini.Contains("folders=keep") && ini.Contains("exclude_folders=keep"), "off and on restores fixed volumes, keeps folders and exclusions");
		// 2026-12-19 实机的坏状态：已是快速模式，但各卷都不包含。再执行一次开启也要恢复。
		ini[ini.FindIndex(l => l.StartsWith("ntfs_volume_includes="))] = "ntfs_volume_includes=0,0,0";
		EverythingIndexService.ApplyMode(ini, true, Removable);
		Check(ini.Contains("ntfs_volume_includes=1,1,0") && ini.Count(l => l.StartsWith("auto_include_fixed_volumes=")) == 1, "repair excluded volumes");
		ini[ini.FindIndex(l => l.StartsWith("auto_include_removable_volumes="))] = "auto_include_removable_volumes=1";
		EverythingIndexService.ApplyMode(ini, false, Removable);
		EverythingIndexService.ApplyMode(ini, true, Removable);
		Check(ini.Contains("ntfs_volume_includes=1,1,1"), "removable volumes follow the native auto include option");
		var unknown = new List<string> { "[Everything]", volumeLine, "ntfs_volume_includes=0,0,0" };
		EverythingIndexService.ApplyMode(unknown, true);
		Check(unknown[1] == "auto_include_fixed_volumes=1" && unknown.Contains("ntfs_volume_includes=1,1,1"), "offline volumes are restored like fixed volumes");
		BundledEverything.Initialize();
		var originalIni = File.ReadAllText(BundledEverything.Config);
		Check(originalIni.Contains("show_tray_icon=0") && originalIni.Contains("auto_include_fixed_volumes=1")
				&& originalIni.Contains("auto_include_removable_volumes=0") && !originalIni.Contains("folders="), "first config covers the whole PC");
		File.WriteAllText(BundledEverything.Config, originalIni += "exclude_folders=keep\r\n");
		BundledEverything.Initialize();
		Check(File.ReadAllText(BundledEverything.Config) == originalIni, "preserve managed settings");
		// 旧版本只选了文件夹的配置改搜整台电脑：初始配置没有卷列表，客户端运行后写的是空列表（2026-12-19 用独立实例实测）。
		var first = new List<string> { "[Everything]", "show_tray_icon=0", "auto_include_fixed_volumes=0", @"folders=""C:\\Names""", "folder_monitor_changes=1" };
		EverythingIndexService.ApplyMode(first, true, Removable);
		Check(first.Contains("auto_include_fixed_volumes=1") && !first.Any(l => l.StartsWith("ntfs_volume_includes=")) && first.Contains("show_tray_icon=0")
				&& first.Any(l => l.StartsWith("folders=\"")), "first enable without volume lines");
		first.AddRange(["ntfs_volume_guids=", "ntfs_volume_includes="]);
		EverythingIndexService.ApplyMode(first, false, Removable);
		EverythingIndexService.ApplyMode(first, true, Removable);
		Check(first.Contains("ntfs_volume_includes=") && first.Contains("auto_include_fixed_volumes=1"), "empty volume list stays empty");
		Reject(() => EverythingIndexService.ApplyMode(["auto_include_fixed_volumes=0"], true, Removable));
		Check(EverythingSearch.Readiness(0, CancellationToken.None) == ToolIssue.NoResponse, "missing window is reported as no response");
		Check(!FileSearch.TrustedExternal(BundledEverything.Executable), "the bundled executable cannot be selected as external");
		Check(!FileSearch.TrustedExternal(Sample("untrusted", "Everything.exe")), "a matching filename does not establish trust");
		SearchWindow.Entry Icon(string name)
		{
			var item = FenceItem.Create(new DesktopEntry("::" + name, name, false, false, default));
			return new(item, L.SearchSourceDesktop, PrivacyArea.DesktopIcons);
		}
		var exact = Icon("IDM");
		var similar = Icon("IDM installation");
		var acronym = Icon(title);
		var others = Icon("IndexDream");
		var rows = SearchRanking.Desktop([others, similar, acronym, exact], "idm", "idm");
		Check(rows.SequenceEqual([exact, acronym, similar]), "exact, acronym then prefix");
		var caption = new SearchCaption { DataContext = new SearchWindow.Row { Entry = acronym, Query = "idm" } };
		var runs = caption.Inlines.OfType<System.Windows.Documents.Run>().ToList();
		string colored = string.Concat(runs.Where(r => r.FontWeight == FontWeights.SemiBold).Select(r => r.Text));
		Check(string.Concat(runs.Select(r => r.Text)) == title && colored == "IDM", $"three highlighted letters: [{caption.Text}], [{colored}], {runs.Count}");
		caption.DataContext = new SearchWindow.Row { Entry = exact, Query = "" };
		Check(caption.Text == "IDM" && !caption.Inlines.OfType<System.Windows.Documents.Run>().Any(r => r.FontWeight == FontWeights.SemiBold), "no stale highlights");
		string file = Sample("names", title + ".lnk");
		var scope = SearchProtection.Create([], CancellationToken.None)!;
		Check(SearchRanking.Files(new SearchBatch([new(file, null)]), "idm", [], scope, CancellationToken.None).Single().Path == file, "shortcut match");
		Check(SearchRanking.Files(new SearchBatch([new(file, null)]), "idm", [file], scope, CancellationToken.None).Count == 0, "shortcut deduplication");

		int starts = 0;
		var startup = new EverythingStartup((_, _) => new ToolState("absent", Executable: "fixture"), (_, _) =>
		{
			Interlocked.Increment(ref starts);
			return false;
		});
		var view = new SearchWindow(_ => throw new InvalidOperationException(), this, startup) { ShowActivated = false, Topmost = false };
		_searchWindow = view;
		view.Show();
		view.RefreshEntries([acronym]);
		var input = (TextBox)view.FindName("QueryBox");
		var list = (ListBox)view.FindName("ResultsList");
		input.Text = "idm";
		Check((list.SelectedItem as SearchWindow.Row)?.Entry == acronym, "IDM desktop without file search");
		view.PrepareColdStart();
		input.Text = "IDM";
		Pump(190);
		Check(starts == 0, "off does not launch");
		Settings.FileSearchEnabled = true;
		input.Text = "";
		input.Text = "i";
		Pump(190);
		input.Text = "id";
		input.Text = "";
		Pump(190);
		Check(starts == 0, "empty, single letter, canceled");
		Settings.PrivacyMode = true;
		input.Text = "idm";
		Pump(190);
		Check(starts == 0, "privacy");
		Settings.PrivacyMode = false;
		input.Text = "id";
		input.Text = "idm";
		Until(() => !view.Waiting);
		Check(starts == 1 && (list.SelectedItem as SearchWindow.Row)?.Entry == acronym, "one launch and local fallback");
		input.Text = "idma";
		Pump(190);
		Check(starts == 1, "no repeated attempt");
		Check(SearchLog().Count(l => l.Contains("冷启动未成功") && l.Contains("启动组件失败")) == 1, "cold start failure logged once");
		view.Close();

		// 用第一次探测失败模拟后台进程已启动、索引仍在准备中的情况。
		int probes = 0;
		var slow = new EverythingStartup((install, _) =>
		{
			if (install)
			{
				return new ToolState("installed", Executable: "fixture");
			}
			if (Interlocked.Increment(ref probes) == 1)
			{
				throw new IOException();
			}
			return new ToolState("not ready", Issue: ToolIssue.Loading);
		}, (_, _) => { Interlocked.Increment(ref starts); return true; });
		var delayed = new SearchWindow(_ => throw new InvalidOperationException(), this, slow) { ShowActivated = false, Topmost = false };
		_searchWindow = delayed;
		delayed.Show();
		delayed.PrepareColdStart();
		var query = (TextBox)delayed.FindName("QueryBox");
		query.Text = "id";
		Until(() => !delayed.Waiting);
		query.Text = "idm";
		Until(() => !delayed.Waiting);
		Check(starts == 2 && probes == 2, "slow index: check again without launching twice");
		Check(SearchLog().Count(l => l.Contains("冷启动出错") && l.Contains("检测出错")) == 1 && SearchLog().Count(l => l.Contains("仍不可用") && l.Contains("索引数据库未加载")) == 1,
				"startup error and later probe logged once each");
		Check(SearchLog().All(l => !l.Contains("idm", StringComparison.OrdinalIgnoreCase) && !l.Contains("报告") && !l.Contains(AppPaths.DataDir)),
				"diagnostics contain no query or path");
		delayed.Close();
		Settings.FileSearchEnabled = false;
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
		CheckWindow(hidden);
	}

	void CheckWindow(string hidden)
	{
		using var process = Process.GetCurrentProcess();
		using var mock = new HwndSource(new HwndSourceParameters("PeekCheck") { ParentWindow = -3, WindowStyle = 0 });
		var endpoint = new SearchEndpoint(process.Id, process.StartTime.ToFileTimeUtc(), mock.Handle);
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
		Action? delayedReply = null;
		bool valid = false;
		bool stale = false;
		// 索引数据库加载好了没有
		bool loaded = true;
		mock.AddHook((nint h, int msg, nint w, nint p, ref bool handled) =>
		{
			if (msg == 0x400)
			{
				handled = true;
				return (int)w == 1 ? 4 : (int)w == 401 && !loaded ? 0 : 1;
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
			else
			{
				delayedReply = () => Reply(w, h, id, EncodeReply(paths));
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
		Check(SearchLog().Count(l => l.Contains("查询超过 500 ms")) == 1, "query timeout logged");
		ignore = false;
		input.Text = "";
		input.Text = "报告";
		Until(() => !view.Waiting);
		view.TabForCheck();
		Check((list.SelectedItem as SearchWindow.Row)?.File != null, "recovered");
		Settings.PrivacyMode = true;
		view.CheckSearchScope();
		Check(Rows().All(r => r.File == null) && list.SelectedItem == null, "privacy clears selected file");
		view.OpenForCheck();
		input.Text = "报告3";
		Pump(190);
		Check(calls == 3 && opens == 0, "no query or activation in privacy mode");
		Settings.PrivacyMode = false;
		view.UseMock(endpoint);
		input.Text = "报告2";
		view.Dismiss();
		Pump(220);
		Check(calls == 3 && opens == 0 && list.Items.Count == 0, "dismiss");
		view.Close();

		// 组件已在运行但索引数据库未加载：不再启动一次，一直等到就绪，自动搜现在的文字；中间换了文字就重新等。
		loaded = false;
		int installs = 0, probes = 0, launches = 0;
		var running = new EverythingStartup((install, _) =>
		{
			if (install)
			{
				Interlocked.Increment(ref installs);
			}
			else
			{
				Interlocked.Increment(ref probes);
			}
			// 冷启动检查时数据库未加载，之后的检查模拟保存数据库时暂时无响应，日志原因与后面的用例区分开。
			return loaded ? new ToolState("ready", endpoint, Control: endpoint)
					: new ToolState("not ready", Control: endpoint, Issue: install ? ToolIssue.Loading : ToolIssue.NoResponse);
		}, (_, _) =>
		{
			Interlocked.Increment(ref launches);
			return true;
		});
		var pending = new SearchWindow(_ => opens++, this, running) { ShowActivated = false, Topmost = false };
		_searchWindow = pending;
		pending.Show();
		// 走真实的会话开始：打开速览时先检测一次，此时组件未就绪。
		pending.RefreshEntries(entries);
		Until(() => pending.Detected);
		Check(installs == 0 && probes == 1, "session detection");
		var box = (TextBox)pending.FindName("QueryBox");
		var found = (ListBox)pending.FindName("ResultsList");
		int Files() => found.Items.Cast<SearchWindow.Row>().Count(r => r.File != null);
		box.Text = "报告";
		Pump(900);
		Check(pending.Waiting && installs == 1 && probes == 1 && launches == 0 && calls == 3 && Files() == 0,
				$"running but loading: wait without launching installs={installs} probes={probes}");
		box.Text = "";
		box.Text = "报告";
		Pump(900);
		Check(pending.Waiting && installs == 1 && probes == 2 && launches == 0 && calls == 3 && Files() == 0,
				$"still not ready: wait again after input installs={installs} probes={probes}");
		loaded = true;
		Until(() => !pending.Waiting);
		Check(installs == 1 && probes == 3 && launches == 0 && calls == 4 && valid && Files() == 4,
				$"loaded later: files appear without another input installs={installs} probes={probes} calls={calls} files={Files()}");
		Check(SearchLog().Count(l => l.Contains("冷启动未成功") && l.Contains("索引数据库未加载") && l.Contains("继续等它就绪")) == 1
				&& SearchLog().Count(l => l.Contains("仍不可用") && l.Contains("组件无响应")) == 1, "running but not ready logged once each");

		// 在同一个速览窗口切换来源。探测器只返回当前进程的模拟窗口，即使跑在线程池也不会查询个人索引。
		int externalProbes = 0;
		bool externalReady = false;
		bool staleEndpoint = false;
		pending.UseExternalForCheck(_ =>
		{
			Interlocked.Increment(ref externalProbes);
			if (staleEndpoint)
			{
				return new ToolState(L.ExternalSearchReady, endpoint with { Started = 0 });
			}
			return externalReady ? new ToolState(L.ExternalSearchReady, endpoint) : new ToolState(L.ExternalSearchMissing, Issue: ToolIssue.NotRunning);
		});
		Settings.UseExternalEverything = true;
		pending.RefreshEntries(entries);
		Check(Files() == 0, "source change discards bundled results immediately");
		Until(() => pending.Detected);
		void QueryExternal()
		{
			box.Text = "";
			box.Text = "报告";
			Until(() => !pending.QueryActive);
		}
		QueryExternal();
		Check(externalProbes > 0 && calls == 4 && Files() == 0 && found.Items.Count == 8, "external missing, only desktop matches");
		var notice = (TextBlock)pending.FindName("MoreText");
		Check(notice.Visibility == Visibility.Visible && notice.Text == L.ExternalSearchFallback, "explain external fallback in Peek");
		externalReady = true;
		QueryExternal();
		Check(notice.Text != L.ExternalSearchFallback, "clear fallback when the external instance recovers");
		Check(calls == 5 && valid && Files() == 4 && found.Items.Cast<SearchWindow.Row>().Any(r => r.IsFileGroup && r.Provider == L.ExternalSearch),
				"external becomes ready in the same session");
		pending.ExpandForCheck();
		Check(Files() == paths.Length && found.Items.Cast<SearchWindow.Row>().All(r => r.File?.Path != hidden), "external filters protected and duplicate paths");
		// 上次发现的客户端退出，不能再向复用同一窗口或进程号的新程序发查询。
		staleEndpoint = true;
		pending.RefreshEntries(entries);
		Until(() => pending.Detected);
		staleEndpoint = externalReady = false;
		int beforeExit = externalProbes;
		QueryExternal();
		Check(externalProbes > beforeExit && calls == 5 && Files() == 0 && notice.Text == L.ExternalSearchFallback, "expired client is rechecked before query");
		externalReady = true;
		QueryExternal();
		Check(Files() == 4 && calls == 6, "restarted client reattaches on next input");
		Settings.PrivacyMode = true;
		pending.CheckSearchScope();
		Check(Files() == 0, "privacy removes external results");
		int beforePrivacy = externalProbes;
		box.Text = "报告2";
		Pump(190);
		Check(calls == 6 && externalProbes == beforePrivacy && opens == 0, "no external query or detection during privacy");
		Settings.PrivacyMode = false;
		box.Text = "";
		pending.RefreshEntries(entries);
		Until(() => pending.Detected);

		// 外部查询已发出而回复尚未到达，切回内置后再回送旧消息，不应恢复旧结果。
		ignore = true;
		delayedReply = null;
		box.Text = "报告";
		Until(() => delayedReply != null);
		Check(pending.QueryActive && probes == 3 && installs == 1 && launches == 0, "external never probes or launches bundled client");
		Settings.UseExternalEverything = false;
		loaded = false;
		pending.RefreshEntries(entries);
		Until(() => pending.Detected);
		delayedReply!();
		Pump(80);
		Check(Files() == 0 && !pending.QueryActive && calls == 7 && probes == 4, "late external response ignored after returning to bundled");
		pending.Close();
		Settings.FileSearchEnabled = false;
	}

}
}
namespace MyDesktop.Views
{
	internal partial class SettingsWindow
	{
		internal void LoadSearchForCheck() => LoadFileSearch();

		internal bool SearchBusy => _fileScan != null || _fileAction != null;

		internal void UseService(Func<EverythingIndexService.State> inspect, Func<bool, CancellationToken, Task<bool>> change) =>
				(_inspectService, _changeService) = (inspect, change);

		internal void UseExternalForCheck(Func<CancellationToken, ToolState> probe, Func<bool> stop) =>
				(_detectExternal, _stopBundled) = (probe, stop);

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

		internal void UseExternalForCheck(Func<CancellationToken, ToolState> probe) => _detectExternal = probe;

		internal void PrepareColdStart()
		{
			StopSession();
			_enabled = true;
			_session = new();
			_paths = _manager.ProtectedSearchPaths();
			_detection = Task.FromResult<SearchEndpoint?>(null);
		}

		internal void UseMock(SearchEndpoint endpoint)
		{
			StopSession();
			_manager.Settings.FileSearchEnabled = true;
			_enabled = true;
			_session = new();
			_paths = _manager.ProtectedSearchPaths();
			_detection = Task.FromResult<SearchEndpoint?>(endpoint);
		}

		internal void TabForCheck() => SwitchGroup();
		internal void ExpandForCheck() => ExpandGroup_Click(new Button { DataContext = ResultsList.Items.Cast<Row>().First(r => r.IsFileGroup) }, new());
		internal bool Waiting => _waiting;
		internal bool QueryActive => _query != null;
		internal bool Detected => _detection is { IsCompleted: true };
	}
}
