using System.Runtime.InteropServices;
using System.Runtime.InteropServices.ComTypes;
using System.Windows.Input;
using MyDesktop.Core;
using MyDesktop.Native;
using MyDesktop.Views;
using static MyDesktop.Native.NativeMethods;

namespace MyDesktop.Services;

internal sealed partial class FenceManager
{
	// 记录传给自动化接口的参数，不调用真实的 ShellExecute。
	internal sealed class ShellRecorder
	{
		public (string File, object Arguments, string Directory, object Verb, int Show) Last;

		public void ShellExecute(string file, object arguments, string directory, object verb, int show)
				=> Last = (file, arguments, directory, verb, show);
	}

	/// <summary>
	/// 在非激活桌面上构造真实菜单和临时快捷方式。只解析对象，不执行任何菜单命令或接触用户的资源管理器视图。
	/// </summary>
	static void CheckShellCommands()
	{
		static void Check(bool ok, string message)
		{
			if (!ok)
			{
				throw new InvalidOperationException(message);
			}
		}

		Check(ItemOps.ShellShortcut(Key.Enter, ModifierKeys.Alt) == DesktopKey.Properties, "Alt+Enter");
		Check(ItemOps.ShellShortcut(Key.Enter, ModifierKeys.None) == null, "plain Enter still opens");
		Check(ItemOps.ShellShortcut(Key.Apps, ModifierKeys.None) == DesktopKey.ContextMenu, "menu key");
		Check(ItemOps.ShellShortcut(Key.F10, ModifierKeys.Shift) == DesktopKey.ContextMenu, "Shift+F10");
		Check(ItemOps.ShellShortcut(Key.F10, ModifierKeys.None) == null && ItemOps.ShellShortcut(Key.Space, ModifierKeys.None) == null, "F10 and preview");
		using var watcher = new DesktopMouseWatcher(System.Windows.Threading.Dispatcher.CurrentDispatcher, () => true);
		Check(!watcher.IsRepeat(DesktopKey.Properties, VK_RETURN) && watcher.IsRepeat(DesktopKey.Open, VK_RETURN), "release Alt before Enter");
		Check(!watcher.IsRepeat(DesktopKey.ContextMenu, VK_F10) && watcher.IsRepeat(DesktopKey.ContextMenu, VK_F10), "held Shift+F10");
		Check(!watcher.IsRepeat(DesktopKey.ContextMenu, VK_APPS) && watcher.IsRepeat(DesktopKey.ContextMenu, VK_APPS), "independent menu key");
		Check(!watcher.IsRepeat(DesktopKey.Preview, VK_SPACE) && watcher.IsRepeat(DesktopKey.Preview, VK_SPACE), "held preview key");
		Check(!watcher.IsRepeat(DesktopKey.Up, VK_UP) && !watcher.IsRepeat(DesktopKey.Up, VK_UP), "arrow keys repeat");

		var menu = CreatePopupMenu();
		var child = CreatePopupMenu();
		try
		{
			const uint popup = 0x10;
			Check(InsertMenu(menu, 0, MF_BYPOSITION, 1, "open"), "root menu");
			Check(InsertMenu(child, 0, MF_BYPOSITION, 2, "open"), "child command");
			Check(InsertMenu(menu, 1, MF_BYPOSITION | popup, (nuint)child, "open with"), "attach submenu");
			child = 0;
			Check(ShellContextMenu.IsTopLevelCommand(menu, 1) && !ShellContextMenu.IsTopLevelCommand(menu, 2), "do not redirect submenu commands");
		}
		finally
		{
			DestroyMenu(menu);
			if (child != 0)
			{
				DestroyMenu(child);
			}
		}

		var folder = Directory.CreateDirectory(Path.Combine(AppPaths.DataDir, "同名 目录"));
		var file = Path.Combine(AppPaths.DataDir, "报告;第二版.txt");
		File.WriteAllText(file, "probe");
		string Link(string name, string target)
		{
			var link = (IShellLinkW)new ShellLink();
			try
			{
				link.SetPath(target);
				((IPersistFile)link).Save(name, true);
				return name;
			}
			finally
			{
				Marshal.ReleaseComObject(link);
			}
		}

		var shortcut = Link(folder.FullName + ".lnk", file);
		var broken = Link(Path.Combine(AppPaths.DataDir, "broken.lnk"), Path.Combine(AppPaths.DataDir, "missing.txt"));
		var app = Activator.CreateInstance(Type.GetTypeFromProgID("Shell.Application", true)!)!;
		try
		{
			// CheckLaunch 在系统提供「设置」应用时用真实的应用 PIDL 创建了此快捷方式。
			var store = Path.Combine(AppPaths.DataDir, "store.lnk");
			foreach (var path in new[] { folder.FullName, file, shortcut, broken, store })
			{
				if (path == store && !File.Exists(path))
				{
					continue;
				}
				string? found = null;
				ExplorerShell.WithPropertyItem(app, path, false, item => found = item.Path);
				Check(found == path, $"property target: {found} != {path}");
			}
			var missing = Path.Combine(AppPaths.DataDir, "missing.txt");
			ExplorerShell.WithPropertyItem(app, missing, false, _ => throw new InvalidOperationException("missing item accepted"));
			foreach (var key in new[] { "::{20D04FE0-3AEA-1069-A2D8-08002B30309D}", "::{645FF040-5081-101B-9F08-00AA002F954E}", folder.FullName })
			{
				string? found = null;
				ExplorerShell.WithPropertyItem(app, key, true, item => found = item.Path);
				Check(found == key, $"folder self: {found} != {key}");
			}

			string AddFile(string leaf)
			{
				var path = Path.Combine(folder.FullName, leaf);
				File.WriteAllText(path, "probe");
				return path;
			}
			var one = AddFile("一.txt");
			var two = AddFile("two files.txt");
			var third = AddFile("third.txt");
			var sub = Directory.CreateDirectory(Path.Combine(folder.FullName, "sub")).FullName;
			bool MatchesIn(string directory, params string[] paths)
			{
				int calls = 0;
				ExplorerShell.WithSelection(app, directory, paths, items =>
				{
					Check((int)items.Count == paths.Length, "snapshot size");
					calls++;
				});
				Check(calls <= 1, "only one combined property sheet");
				return calls == 1;
			}
			bool Matches(params string[] paths) => MatchesIn(folder.FullName, paths);

			// 两个目录与视频、压缩包混选。部分系统按完整名称筛选时会遗漏以中文结尾的目录。
			var mods = Directory.CreateDirectory(Path.Combine(sub, "mods")).FullName;
			var chinese = Directory.CreateDirectory(Path.Combine(sub, "格律文件预览测试")).FullName;
			var video = Path.Combine(sub, "示例视频.mp4");
			var archive = Path.Combine(sub, "示例压缩包.zip");
			File.WriteAllText(video, "probe");
			File.WriteAllText(archive, "probe");
			Check(MatchesIn(sub, mods, chinese, video, archive), "all visible items including Chinese folder");
			Check(MatchesIn(sub, mods, chinese, video), "exact subset including Chinese folder");
			Check(MatchesIn(sub, archive, chinese, mods), "mixed selection in different order");
			var similar = Directory.CreateDirectory(Path.Combine(sub, "格律文件预览测甲")).FullName;
			Check(!MatchesIn(sub, mods, Path.Combine(sub, "格律文件预览测乙"), archive), "never substitute another folder with the same prefix");
			Check(MatchesIn(sub, mods, chinese, similar, video, archive), "both similar names selected");
			Check(ExplorerShell.SelectionDirectory([one, two]) == folder.FullName, "local selection");
			Check(ExplorerShell.SelectionDirectory([one, file]) == null && ExplorerShell.SelectionDirectory([one, one]) == null, "mixed folders and duplicates");
			Check(ExplorerShell.SelectionDirectory([@"\\server\share\a", @"\\server\share\b"]) == null, "avoid network enumeration");
			Check(ExplorerShell.SelectionDirectory(Enumerable.Range(0, 65).Select(i => Path.Combine(folder.FullName, $"{i}.txt")).ToArray()) == null, "large selection");
			Check(Matches(two, one) && Matches(sub, third), "exact subset, file and directory");
			Check(!Matches(one, Path.Combine(folder.FullName, "TWO FILES.TXT")), "preserve exact file name casing");
			Check(!Matches(one, Path.Combine(folder.FullName, "missing.txt")) && !Matches(two, two), "missing or duplicate item");
			var link = Link(Path.Combine(folder.FullName, "also.lnk"), one);
			var special = AddFile("一.txt;two files.txt");
			Check(!Matches(special, one) && !Matches(link, third), "ambiguous filters cannot change the selected items");
			Check(Matches(one, two, third, link, special, sub), "complete folder with shortcut and semicolon");
			Check(!Matches(one, two, third, link, special, Path.Combine(folder.FullName, "wrong")), "same count but wrong object");

			var first = FenceItem.Create(new FileInfo(one));
			var second = FenceItem.Create(new FileInfo(two));
			var other = FenceItem.Create(new FileInfo(file));
			using var complete = ItemOps.CreateMenuSet([first, second], false);
			Check(complete?.Count == 2, "complete native PIDL set");
			Check(ItemOps.CreateMenuSet([first, first], false) == null && ItemOps.CreateMenuSet([first, other], false) == null, "invalid mapped selection");
			var absent = FenceItem.Create(new DesktopEntry(Path.Combine(folder.FullName, "missing", "item.txt"), "missing", true, false, default));
			Check(ItemOps.CreateMenuSet([first, absent], false) == null, "missing parent");
			var gone = FenceItem.Create(new DesktopEntry(Path.Combine(folder.FullName, "gone.txt"), "gone", true, false, default));
			Check(ExplorerShell.SelectionDirectory([one, gone.FullPath]) == null, "no partial automation selection");
			using var incomplete = ItemOps.CreateMenuSet([first, gone], false);
			Check(incomplete == null, "never invoke a multi-selection command with just one remaining PIDL");
			Check(!ItemOps.TryFolderProperties(folder.FullName, "open", 0) && !ItemOps.TryFolderProperties(folder.FullName, "properties", ModifierKeys.Control),
					"background commands stay with the site");
			Check(!ItemOps.TryMenuCommand([first, second], "properties", ModifierKeys.Shift) && !ItemOps.TryMenuCommand([first, second], "open", 0),
					"modified properties and bulk open preserve the original context");
		}
		finally
		{
			Marshal.ReleaseComObject(app);
		}

		var document = FenceItem.Create(new FileInfo(file));
		var linkItem = FenceItem.Create(new FileInfo(shortcut));
		var directory = FenceItem.Create(folder);
		var program = FenceItem.Create(new FileInfo(Environment.ProcessPath!));
		static FenceItem Virtual(string key) => FenceItem.Create(new DesktopEntry(key, key, false, true, default));
		var computer = Virtual("::{20D04FE0-3AEA-1069-A2D8-08002B30309D}");
		var virtualPath = Virtual(folder.FullName);
		static string? Route(FenceItem item, string verb) => ItemOps.MenuPath([item], verb, ModifierKeys.None);
		Check(Route(linkItem, "properties") == shortcut && Route(linkItem, "open") == shortcut, "shortcut must not become its target");
		Check(Route(document, "properties") == file && Route(document, "open") == file, "single file");
		Check(Route(directory, "properties") == folder.FullName && Route(directory, "open") == folder.FullName + "\\", "distinguish directory and shortcut");
		Check(Route(computer, "open") == "shell:" + computer.FullPath && Route(virtualPath, "open") == folder.FullName + "\\", "virtual open");
		Check(Route(computer, "properties") == computer.FullPath && Route(virtualPath, "properties") == null && Route(Virtual("unknown"), "open") == null, "namespace fallback");
		var recycle = Virtual("::{645FF040-5081-101B-9F08-00AA002F954E}");
		Check(Route(recycle, "properties") == recycle.FullPath && Route(Virtual("::{00000000-0000-0000-0000-000000000000}"), "properties") == null, "exact namespace IDs");
		Check(Route(program, "runas") == program.FullPath && Route(linkItem, "runas") == shortcut, "explicit runas");
		Check(Route(document, "runas") == null && Route(directory, "runas") == null && Route(computer, "runas") == null, "runas restrictions");
		foreach (string verb in new[] { "open", "properties", "runas" })
		{
			Check(ItemOps.MenuPath([], verb, ModifierKeys.None) == null && ItemOps.MenuPath([program, linkItem], verb, ModifierKeys.None) == null, $"selection: {verb}");
			Check(ItemOps.MenuPath([program], verb, ModifierKeys.Control) == null && ItemOps.MenuPath([program], verb, ModifierKeys.Shift) == null, $"modifiers: {verb}");
		}
		foreach (string verb in new[] { "rename", "openas", "opennewwindow", "opencontaining", "runasuser", "delete", "sendto", "", "third-party" })
		{
			Check(Route(program, verb) == null, $"preserve original command: {verb}");
		}

		var recorder = new ShellRecorder();
		ExplorerShell.Execute(recorder, shortcut, "--test", AppPaths.DataDir, null);
		Check(recorder.Last.File == shortcut && Equals(recorder.Last.Arguments, "--test") && recorder.Last.Verb == Type.Missing, "default verb and arguments");
		foreach (var verb in new[] { "open", "runas" })
		{
			ExplorerShell.Execute(recorder, shortcut, null, AppPaths.DataDir, verb);
			Check(recorder.Last.File == shortcut && recorder.Last.Arguments == Type.Missing && Equals(recorder.Last.Verb, verb)
					&& recorder.Last.Directory == AppPaths.DataDir && recorder.Last.Show == 1, $"explicit {verb} with original shortcut");
		}

		// false 会在原菜单执行一次。命令发出之后即使代理失联也不能再次打开或提权。
		foreach (var verb in new[] { "open", "runas", "properties" })
		{
			int prepared = 0;
			Check(!ItemOps.TryDispatch(verb, shortcut, _ => { }, () => prepared++) && prepared == 0, $"unmatched selection: {verb}");
			var disconnected = new COMException("disconnected", unchecked((int)0x80010108));
			Check(!ItemOps.TryDispatch(verb, shortcut, _ => throw disconnected, () => prepared++) && prepared == 0, $"fallback before {verb}");
			Check(ItemOps.TryDispatch(verb, shortcut, sent =>
			{
				sent();
				throw disconnected;
			}, () => prepared++) && prepared == 1, $"no retry after {verb}");
			Check(ItemOps.TryDispatch(verb, shortcut, _ => throw new System.ComponentModel.Win32Exception(1223)), $"Win32 cancel {verb}");
			Check(ItemOps.TryDispatch(verb, shortcut, _ => throw new COMException("cancelled", unchecked((int)0x800704C7))), $"COM cancel {verb}");
			Check(ItemOps.TryDispatch(verb, shortcut, sent => sent()), $"success {verb}");
		}
	}
}
