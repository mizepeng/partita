using System.Reflection;
using System.Runtime.CompilerServices;
using System.Runtime.InteropServices;
using System.Windows;
using System.Windows.Threading;
using MyDesktop.Core;
using MyDesktop.Models;
using MyDesktop.Views;

namespace MyDesktop.Services;

/// <summary>
/// 自由摆放的格子记录（#46）：成员离开分区后格子要能再放东西，暂时读不到的文件不能丢位置。
/// 在新建的非输入桌面里运行，桌面文件夹和映射文件夹都是参数指定的临时目录里的替身，不接管真实桌面，不读写正式配置。
/// 由 Test-FreeCells.ps1 编译运行，参数是临时目录和结果日志。
/// </summary>
internal sealed partial class FenceManager
{
	[DllImport("user32", CharSet = CharSet.Unicode, SetLastError = true)]
	static extern IntPtr CreateDesktop(string name, IntPtr device, IntPtr mode, uint flags, uint access, IntPtr security);

	[DllImport("user32", SetLastError = true)]
	static extern bool SetThreadDesktop(IntPtr desktop);

	[DllImport("user32")]
	static extern bool CloseDesktop(IntPtr desktop);

	static readonly List<string> Lines = [];
	static int _failed;

	// 这一项测试的临时目录，其中 desk 是替身桌面
	string _work = string.Empty;

	string Desk => Path.Combine(_work, "desk");

	[STAThread]
	static int Main(string[] args)
	{
		if (args is not [var work, var report] || !Directory.Exists(work))
		{
			return 2;
		}
		var desktop = CreateDesktop($"FreeCells-{Guid.NewGuid():N}", 0, 0, 0, 0x01ff, 0);
		var thread = new Thread(() =>
		{
			try
			{
				if (desktop == 0 || !SetThreadDesktop(desktop))
				{
					throw new System.ComponentModel.Win32Exception(Marshal.GetLastWin32Error());
				}
				AppPaths.UseDataDir(Directory.CreateDirectory(Path.Combine(work, "data")).FullName);
				Log.Init(AppPaths.DataDir);
				L.Init(UiLanguage.Chinese);
				var app = new Application { ShutdownMode = ShutdownMode.OnExplicitShutdown };
				app.Resources.MergedDictionaries.Add(new ResourceDictionary { Source = new Uri("/MyDesktop;component/Themes/FenceStyles.xaml", UriKind.Relative) });
				RunAll(work);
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
		File.WriteAllLines(report, Lines);
		return _failed == 0 ? 0 : 1;
	}

	static void RunAll(string work)
	{
		(string Name, Action<FenceManager> Run)[] checks =
		[
			("删除后马上放进原来的格子", m => m.ReusesCell(passGrace: false)),
			("删除后过了宽限期再放进原来的格子", m => m.ReusesCell(passGrace: true)),
			("分区里的图标拖进空出来的格子（#45）", m => m.ReordersIntoCell()),
			("分区排满时从外面拖进空出来的格子（#45）", m => m.DropsIntoFullFence()),
			("旧版本留下的残留记录自动恢复", m => m.RecoversOldSettings()),
			("移到别处、移出分区、换到别的分区", m => m.LeavesFence()),
			("改名、撤销删除", m => m.RenamesAndUndoes()),
			("暂时读不到的成员保留位置", m => m.KeepsUnreadable()),
			("桌面所在的文件夹暂时断开", m => m.KeepsWhenDesktopOffline()),
			("暂时看不到的图标回来时格子已被占", m => m.ReturnsToTakenCell()),
			("映射分区：删除、移走、在外面改名后放进原来的格子", m => m.PortalReusesCell()),
			("映射分区：撤销删除、断开、隐藏文件保留位置", m => m.PortalKeepsUnreadable()),
			("映射分区：反复放进同一格再删除，记录不越积越多", m => m.PortalStaysSmall()),
			("映射分区：改成以前删掉的文件的名字", m => m.PortalRenamesToOldName()),
		];
		for (int i = 0; i < checks.Length; i++)
		{
			Lines.Add($"== {checks[i].Name}");
			var settings = new AppSettings { HardwareAcceleration = false, GlassAutoCapture = false, DefaultEffect = BackgroundEffect.Translucent, FlightAnimation = false };
			var manager = new FenceManager(settings) { _work = Directory.CreateDirectory(Path.Combine(work, $"case-{i}")).FullName };
			Directory.CreateDirectory(manager.Desk);
			manager.UseStandInDesktop();
			try
			{
				checks[i].Run(manager);
			}
			catch (Exception ex)
			{
				Check(false, $"意外的异常：{ex}");
			}
			foreach (var window in manager._windows.ToList())
			{
				manager._windows.Remove(window);
				window.CloseForReal();
			}
			manager._saveTimer.Stop();
		}
	}

	static void Check(bool passed, string what)
	{
		Lines.Add($"{(passed ? "通过" : "不符")}：{what}");
		if (!passed)
		{
			_failed++;
		}
	}

	static void CheckCell(FenceWindow window, string name, (int Column, int Row)? expected, string what)
	{
		var actual = window.CellOf(name);
		Check(actual == expected, $"{what}：{name} 应在 {Show(expected)}，实际在 {Show(actual)}");
	}

	static string Show((int Column, int Row)? cell) => cell is (int column, int row) ? $"第 {column} 列第 {row} 行" : "看不到的地方";

	static void SetField(object target, string name, object? value)
	{
		target.GetType().GetField(name, BindingFlags.Instance | BindingFlags.NonPublic)!.SetValue(target, value);
	}

	#region 替身桌面

	/// <summary>
	/// 只填桌面分区用得到的部分：不连资源管理器，不监视文件夹，桌面视图由 ReadDesktop 按临时目录生成。
	/// </summary>
	void UseStandInDesktop()
	{
		static DispatcherTimer Idle() => new() { Interval = TimeSpan.FromHours(1) };
		var items = (DesktopItems)RuntimeHelpers.GetUninitializedObject(typeof(DesktopItems));
		SetField(items, "_quickTimer", Idle());
		SetField(items, "_settleTimer", Idle());
		_takeover = (DesktopTakeover)RuntimeHelpers.GetUninitializedObject(typeof(DesktopTakeover));
		SetField(_takeover, "<Items>k__BackingField", items);
		SetField(_takeover, "_layoutTimer", Idle());
	}

	/// <summary>
	/// 重新读替身桌面，和资源管理器报告桌面变化时一样刷新分区、清理成员。
	/// </summary>
	/// <param name="unseen">文件还在、但这次的桌面视图里没有的名称（隐藏文件、桌面还没加载完）。</param>
	void ReadDesktop(params string[] unseen)
	{
		var files = Directory.Exists(Desk) ? Directory.GetFiles(Desk) : [];
		var entries = files.Where(f => !unseen.Contains(Path.GetFileName(f))).Order(StringComparer.Ordinal)
				.Select(f => new DesktopEntry(f, Path.GetFileName(f), true, false, default)).ToList();
		SetField(_takeover!.Items, "<Snapshot>k__BackingField", new DesktopSnapshot(true, new() { X = 100, Y = 100 }, 48, default, entries));
		OnDesktopItemsChanged();
		foreach (var window in _windows)
		{
			window.RefreshAndLayout();
		}
	}

	/// <summary>
	/// 找不到的成员都当作早就找不到了，再读一次桌面：等于过了清理前的宽限期。
	/// </summary>
	void PassGrace(params string[] unseen)
	{
		ReadDesktop(unseen);
		foreach (var key in _missingMembers.Keys.ToList())
		{
			_missingMembers[key] = DateTime.Now - TimeSpan.FromMinutes(1);
		}
		ReadDesktop(unseen);
	}

	string Put(string folder, string name)
	{
		var path = Path.Combine(Directory.CreateDirectory(Path.Combine(_work, folder)).FullName, name);
		File.WriteAllText(path, name);
		return path;
	}

	string[] PutAll(string folder, params string[] names) => names.Select(n => Put(folder, n)).ToArray();

	static FreeCell CellAt(string key, int column, int row) => new() { Key = key, Column = column, Row = row };

	/// <summary>
	/// 打开一个自由摆放的分区，宽度排得下 4 列。folder 不为空时是映射分区。
	/// </summary>
	FenceWindow Open(FenceSettings model)
	{
		model.View = FenceView.Icons;
		model.FreeLayout = true;
		model.Width = 430;
		model.Height = 260;
		if (!Settings.Fences.Contains(model))
		{
			Settings.Fences.Add(model);
		}
		var window = new FenceWindow(this, model) { Width = 430, Height = 260, ShowActivated = false };
		_windows.Add(window);
		window.OpenForFreeCells();
		return window;
	}

	FenceWindow OpenDesktopFence(params string[] names)
	{
		var members = PutAll("desk", names);
		ReadDesktop();
		var window = Open(new FenceSettings { Title = "桌面分区", Members = [.. members] });
		Check(window.FreeColumns == 4, $"分区排得下 4 列，实际 {window.FreeColumns} 列");
		return window;
	}

	FenceWindow OpenPortal(params string[] names)
	{
		PutAll("mapped", names);
		return Open(new FenceSettings { Title = "映射分区", IsPortal = true, FolderPath = Path.Combine(_work, "mapped") });
	}

	#endregion

	#region 桌面分区

	void ReusesCell(bool passGrace)
	{
		var window = OpenDesktopFence("a.txt", "b.txt", "c.txt");
		// 拖动一次，让每个图标的格子都记下来
		window.DragInside("c.txt", 3, 1);
		CheckCell(window, "a.txt", (0, 0), "删除之前");
		File.Delete(Path.Combine(Desk, "a.txt"));
		if (passGrace)
		{
			PassGrace();
			Check(!window.Model.Members.Contains(Path.Combine(Desk, "a.txt")), "删掉的文件不再是成员");
			Check(!window.Model.FreeCells.Any(c => c.Key.EndsWith("a.txt", StringComparison.Ordinal)), "删掉的文件没有留下格子记录");
		}
		else
		{
			ReadDesktop();
		}
		CheckCell(window, "a.txt", null, "删除之后");
		var added = Put("desk", "new.txt");
		ReadDesktop();
		window.DropFromDesktop([added], 0, 0);
		CheckCell(window, "new.txt", (0, 0), "从桌面拖进空出来的格子");
		CheckCell(window, "b.txt", (1, 0), "旁边的图标不动");
		CheckCell(window, "c.txt", (3, 1), "远处的图标不动");
		PassGrace();
		CheckCell(window, "new.txt", (0, 0), "清理之后还在原处");
	}

	void ReordersIntoCell()
	{
		var window = OpenDesktopFence("a.txt", "b.txt", "c.txt");
		window.DragInside("c.txt", 3, 1);
		File.Delete(Path.Combine(Desk, "a.txt"));
		PassGrace();
		window.DragInside("b.txt", 0, 0);
		CheckCell(window, "b.txt", (0, 0), "拖进空出来的格子，不弹回原来的位置");
	}

	void DropsIntoFullFence()
	{
		var names = Enumerable.Range(0, 16).Select(i => $"{(char)('a' + i)}.txt").ToArray();
		var window = OpenDesktopFence(names);
		window.DragInside("p.txt", 3, 3);
		File.Delete(Path.Combine(Desk, "a.txt"));
		PassGrace();
		var added = Put("desk", "new.txt");
		ReadDesktop();
		window.DropFromDesktop([added], 0, 0);
		CheckCell(window, "new.txt", (0, 0), "只有这一格是空的");
		Check(window.InView("new.txt"), "放进去以后不用滚动就看得到，不像消失了");
	}

	/// <summary>
	/// 按 issue 里的配置样子写一份 settings.json：FreeCells 里有已经不在 Members 里的文件。
	/// </summary>
	void RecoversOldSettings()
	{
		var kept = PutAll("desk", "a.txt", "b.txt");
		var gone = Path.Combine(Desk, "零件3ddddd.3mf");
		var old = new AppSettings
		{
			Fences =
			[
				new()
				{
					Title = "旧配置",
					FreeLayout = true,
					Members = [.. kept],
					CustomOrder = [gone, .. kept],
					Pinned = [gone, kept[1]],
					FreeCells = [CellAt(gone, 0, 0), CellAt(kept[0], 1, 0), CellAt(kept[1], 3, 2)],
				},
			],
		};
		var file = Path.Combine(_work, "old.json");
		SettingsStore.SaveTo(old, file);
		// 开机时桌面视图还没读到，分区先打开
		var window = Open(SettingsStore.ReadFrom(file).Fences[0]);
		Check(window.Model.FreeCells.Count == 3, "桌面还没加载完时什么都不清");
		ReadDesktop();
		CheckCell(window, "a.txt", (1, 0), "升级后其他图标不动");
		CheckCell(window, "b.txt", (3, 2), "升级后其他图标不动");
		Check(window.Model.FreeCells.Select(c => c.Key).SequenceEqual(kept), $"第一次读到桌面就清掉残留的格子，剩 {window.Model.FreeCells.Count} 条");
		Check(window.Model.CustomOrder.SequenceEqual(kept) && window.Model.Pinned.SequenceEqual([kept[1]]), "自定义顺序和置顶里的残留也清掉");
		SaveNow();
		Check(!File.ReadAllText(AppPaths.SettingsFile).Contains("零件", StringComparison.Ordinal)
				&& !File.ReadAllText(AppPaths.SettingsFile).Contains("3ddddd", StringComparison.Ordinal), "保存后的配置里没有残留");
		var added = Put("desk", "new.txt");
		ReadDesktop();
		window.DropFromDesktop([added], 0, 0);
		CheckCell(window, "new.txt", (0, 0), "升级后不用改配置就能放进去");
	}

	void LeavesFence()
	{
		var window = OpenDesktopFence("a.txt", "b.txt", "c.txt", "d.txt", "e.txt");
		window.DragInside("e.txt", 3, 2);
		var other = Open(new FenceSettings { Title = "规则分区" });
		var spare = PutAll("desk", "n1.txt", "n2.txt", "n3.txt");
		// 在资源管理器里移到别的文件夹
		File.Move(Path.Combine(Desk, "a.txt"), Path.Combine(Directory.CreateDirectory(Path.Combine(_work, "elsewhere")).FullName, "a.txt"));
		PassGrace();
		window.DropFromDesktop([spare[0]], 0, 0);
		CheckCell(window, "n1.txt", (0, 0), "移到别处后");
		// 拖回桌面
		AssignToFence(null, [Path.Combine(Desk, "b.txt")]);
		window.RefreshAndLayout();
		window.DropFromDesktop([spare[1]], 1, 0);
		CheckCell(window, "n2.txt", (1, 0), "移出分区后");
		// 整理规则归入、拖到另一个分区都走 AssignToFence
		AssignToFence(other, [Path.Combine(Desk, "c.txt")]);
		window.RefreshAndLayout();
		other.RefreshAndLayout();
		CheckCell(other, "c.txt", (0, 0), "归进另一个分区");
		window.DropFromDesktop([spare[2]], 2, 0);
		CheckCell(window, "n3.txt", (2, 0), "归进别的分区后");
		CheckCell(window, "e.txt", (3, 2), "其他图标不动");
		var members = window.Model.Members.ToHashSet(StringComparer.OrdinalIgnoreCase);
		Check(window.Model.FreeCells.All(c => members.Contains(c.Key)), "没有不属于成员的格子记录");
	}

	void RenamesAndUndoes()
	{
		var window = OpenDesktopFence("a.txt", "b.txt", "c.txt");
		window.DragInside("c.txt", 2, 1);
		// 在资源管理器里改名，由监视报告
		File.Move(Path.Combine(Desk, "b.txt"), Path.Combine(Desk, "r.txt"));
		OnItemRenamed(Path.Combine(Desk, "b.txt"), Path.Combine(Desk, "r.txt"));
		PassGrace();
		CheckCell(window, "r.txt", (1, 0), "改名后留在原处");
		window.DragInside("r.txt", 0, 2);
		window.DragInside("a.txt", 1, 0);
		CheckCell(window, "a.txt", (1, 0), "改名后再挪走，原来的格子能放");
		// 删除后在宽限期里撤销
		File.Delete(Path.Combine(Desk, "a.txt"));
		ReadDesktop();
		CheckCell(window, "a.txt", null, "删除之后");
		Put("desk", "a.txt");
		ReadDesktop();
		CheckCell(window, "a.txt", (1, 0), "马上撤销删除，回到原来的格子");
		// 删掉一个，马上把另一个改成它的名字
		File.Delete(Path.Combine(Desk, "a.txt"));
		ReadDesktop();
		File.Move(Path.Combine(Desk, "r.txt"), Path.Combine(Desk, "a.txt"));
		OnItemRenamed(Path.Combine(Desk, "r.txt"), Path.Combine(Desk, "a.txt"));
		ReadDesktop();
		CheckCell(window, "a.txt", (0, 2), "改成刚删掉的文件的名字，留在自己的格子");
	}

	#endregion

	#region 暂时读不到

	void KeepsUnreadable()
	{
		var window = OpenDesktopFence("a.txt", "b.txt", "c.txt");
		window.DragInside("c.txt", 3, 2);
		// 文件还在，只是桌面视图里没有：隐藏文件、桌面还没加载完
		PassGrace("a.txt", "c.txt");
		CheckCell(window, "c.txt", null, "桌面视图里没有");
		Check(window.Model.Members.Count == 3 && window.Model.FreeCells.Count == 3, "过了宽限期也不清成员和格子");
		window.DragInside("b.txt", 1, 1);
		PassGrace();
		CheckCell(window, "a.txt", (0, 0), "出现后回到原来的格子");
		CheckCell(window, "c.txt", (3, 2), "出现后回到原来的格子");
		CheckCell(window, "b.txt", (1, 1), "期间挪动的图标不受影响");
		// 被别的程序独占
		using (new FileStream(Path.Combine(Desk, "c.txt"), FileMode.Open, FileAccess.ReadWrite, FileShare.None))
		{
			PassGrace("c.txt");
			Check(window.Model.Members.Count == 3 && window.Model.FreeCells.Count == 3, "文件正在被占用时不清");
		}
		PassGrace();
		CheckCell(window, "c.txt", (3, 2), "占用结束后还在原处");
	}

	void KeepsWhenDesktopOffline()
	{
		var window = OpenDesktopFence("a.txt", "b.txt");
		window.DragInside("b.txt", 2, 2);
		// 桌面在网络位置或移动硬盘上，整个文件夹暂时读不到
		Directory.Move(Desk, Desk + "-offline");
		PassGrace();
		Check(window.Model.Members.Count == 2 && window.Model.FreeCells.Count == 2,
				$"文件夹断开时不清，剩 {window.Model.Members.Count} 个成员、{window.Model.FreeCells.Count} 条格子记录");
		Directory.Move(Desk + "-offline", Desk);
		PassGrace();
		CheckCell(window, "a.txt", (0, 0), "重新连上后");
		CheckCell(window, "b.txt", (2, 2), "重新连上后");
		// 接上以后真的删了，照常清理
		File.Delete(Path.Combine(Desk, "b.txt"));
		PassGrace();
		Check(window.Model.Members.Count == 1, "文件夹在、文件没了，照常清理");
	}

	void ReturnsToTakenCell()
	{
		var window = OpenDesktopFence("a.txt", "b.txt", "c.txt");
		window.DragInside("c.txt", 3, 1);
		ReadDesktop("a.txt");
		window.DragInside("b.txt", 0, 0);
		CheckCell(window, "b.txt", (0, 0), "看着是空的格子能放");
		ReadDesktop();
		CheckCell(window, "b.txt", (0, 0), "原来的图标回来，不把后放的挤走");
		CheckCell(window, "a.txt", (0, 2), "回来的图标接在最后面");
		ReadDesktop("a.txt");
		window.DragInside("b.txt", 2, 2);
		ReadDesktop();
		CheckCell(window, "a.txt", (0, 0), "格子又空出来了，回来时回到原处");
		CheckCell(window, "b.txt", (2, 2), "挪走的图标留在新位置");
	}

	#endregion

	#region 映射分区

	void PortalReusesCell()
	{
		var window = OpenPortal("a.txt", "b.txt", "c.txt", "d.txt");
		var folder = window.Model.FolderPath;
		window.DragInside("d.txt", 3, 2);
		var sources = PutAll("source", "n1.txt", "n2.txt", "n3.txt");
		File.Delete(Path.Combine(folder, "a.txt"));
		window.RefreshAndLayout();
		window.DropFiles([sources[0]], 0, 0);
		Check(File.Exists(Path.Combine(folder, "n1.txt")), "文件真的复制进来了");
		CheckCell(window, "n1.txt", (0, 0), "删除后");
		File.Move(Path.Combine(folder, "b.txt"), Path.Combine(_work, "b.txt"));
		window.RefreshAndLayout();
		window.DropFiles([sources[1]], 1, 0);
		CheckCell(window, "n2.txt", (1, 0), "移到别处后");
		File.Move(Path.Combine(folder, "c.txt"), Path.Combine(folder, "r.txt"));
		window.RefreshAndLayout();
		window.DropFiles([sources[2]], 2, 0);
		CheckCell(window, "n3.txt", (2, 0), "在资源管理器里改名后");
		CheckCell(window, "d.txt", (3, 2), "其他图标不动");
	}

	void PortalKeepsUnreadable()
	{
		var window = OpenPortal("a.txt", "b.txt", "c.txt");
		var folder = window.Model.FolderPath;
		window.DragInside("c.txt", 3, 2);
		var deleted = Path.Combine(folder, "a.txt");
		File.Delete(deleted);
		window.RefreshAndLayout();
		window.DragInside("b.txt", 1, 1);
		Put("mapped", "a.txt");
		window.RefreshAndLayout();
		CheckCell(window, "a.txt", (0, 0), "撤销删除，格子没给别人就回原处");
		// 网络位置、移动硬盘断开
		Directory.Move(folder, folder + "-offline");
		window.RefreshAndLayout();
		Check(window.Model.FreeCells.Count == 3, "文件夹断开时不清");
		Directory.Move(folder + "-offline", folder);
		window.RefreshAndLayout();
		CheckCell(window, "b.txt", (1, 1), "重新连上后");
		CheckCell(window, "c.txt", (3, 2), "重新连上后");
		// 隐藏文件不显示，格子看着是空的
		File.SetAttributes(deleted, FileAttributes.Hidden);
		window.RefreshAndLayout();
		window.DragInside("b.txt", 0, 0);
		CheckCell(window, "b.txt", (0, 0), "隐藏文件不占格子");
		File.SetAttributes(deleted, FileAttributes.Normal);
		window.RefreshAndLayout();
		CheckCell(window, "b.txt", (0, 0), "取消隐藏，不把后放的挤走");
		File.SetAttributes(deleted, FileAttributes.Hidden);
		window.RefreshAndLayout();
		window.DragInside("b.txt", 2, 1);
		File.SetAttributes(deleted, FileAttributes.Normal);
		window.RefreshAndLayout();
		CheckCell(window, "a.txt", (0, 0), "格子空出来后取消隐藏，回到原处");
	}

	void PortalStaysSmall()
	{
		var window = OpenPortal("a.txt", "b.txt");
		var folder = window.Model.FolderPath;
		window.DragInside("b.txt", 3, 1);
		for (int i = 0; i < 12; i++)
		{
			var source = Put("source", $"n{i:00}.txt");
			window.DropFiles([source], 1, 0);
			if (i == 11)
			{
				CheckCell(window, $"n{i:00}.txt", (1, 0), "第 12 次放进同一格");
			}
			File.Delete(Path.Combine(folder, $"n{i:00}.txt"));
			window.RefreshAndLayout();
		}
		Check(window.Model.FreeCells.Count <= 3, $"2 个图标加 1 条刚删掉的，实际 {window.Model.FreeCells.Count} 条记录");
	}

	void PortalRenamesToOldName()
	{
		var window = OpenPortal("a.txt", "b.txt", "c.txt");
		var folder = window.Model.FolderPath;
		window.DragInside("c.txt", 2, 1);
		File.Delete(Path.Combine(folder, "a.txt"));
		window.RefreshAndLayout();
		// 分区里改名时调用的就是这两步
		File.Move(Path.Combine(folder, "c.txt"), Path.Combine(folder, "a.txt"));
		window.Model.RenameKey("c.txt", "a.txt");
		window.RefreshAndLayout();
		CheckCell(window, "a.txt", (2, 1), "留在自己的格子，不跳到旧文件的位置");
	}

	#endregion
}
