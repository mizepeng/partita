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
				ExplorerShell.WithFile(app, path, item => found = item.Path);
				Check(found == path, $"property target: {found} != {path}");
			}
			try
			{
				ExplorerShell.WithFile(app, Path.Combine(AppPaths.DataDir, "missing.txt"), _ => throw new InvalidOperationException("wrong item"));
				throw new InvalidOperationException("missing item accepted");
			}
			catch (IOException)
			{
				// 找不到原项目时应在执行命令前回退。
			}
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
		Check(Route(computer, "properties") == null && Route(virtualPath, "properties") == null && Route(Virtual("unknown"), "open") == null, "namespace fallback");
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
