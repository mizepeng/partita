using System.Runtime.InteropServices;
using System.Windows.Input;
using MyDesktop.Native;
using static MyDesktop.Native.NativeMethods;

namespace MyDesktop.Services;

internal sealed partial class FenceManager
{
	// 仅记录传给菜单接口的参数，不加载第三方扩展，也不显示菜单或执行真实命令。
	class MenuRecorder : IContextMenu, IContextMenu2
	{
		public int Messages;
		public int Queries;
		public int Invocations;
		public string Verb = "open";
		public nuint QueriedOffset;
		public CMINVOKECOMMANDINFOEX Last;
		public string? Directory;

		public int QueryContextMenu(IntPtr menu, uint indexMenu, uint idCmdFirst, uint idCmdLast, uint flags) => throw new NotSupportedException();

		public int InvokeCommand(ref CMINVOKECOMMANDINFOEX info)
		{
			Invocations++;
			Last = info;
			Directory = Marshal.PtrToStringUni(info.lpDirectoryW);
			return 0;
		}

		public int GetCommandString(nuint idCmd, uint type, IntPtr reserved, IntPtr name, uint cchMax)
		{
			Queries++;
			QueriedOffset = idCmd;
			var text = (Verb + '\0').ToCharArray();
			Marshal.Copy(text, 0, name, Math.Min(text.Length, (int)cchMax));
			return 0;
		}

		public int HandleMenuMsg(uint msg, IntPtr wParam, IntPtr lParam)
		{
			Messages++;
			return 0;
		}
	}

	sealed class MenuRecorder3 : MenuRecorder, IContextMenu3
	{
		public int HandleMenuMsg2(uint msg, IntPtr wParam, IntPtr lParam, out IntPtr result)
		{
			Messages++;
			result = 0x20001;
			return msg == WM_MENUCHAR ? 0 : 1;
		}
	}

	static void CheckExtensionCommands()
	{
		static void Check(bool ok, string message)
		{
			if (!ok)
			{
				throw new InvalidOperationException(message);
			}
		}

		var outer = new MenuRecorder();
		var inner = new MenuRecorder3();
		bool Forward(int owner, int msg, int wp, out IntPtr result) => ShellContextMenu.TryHandleMenuMessage(owner, msg, wp, 0, out result);
		int selected = ShellContextMenu.TrackMenu(11, outer, () =>
		{
			Check(!Forward(22, WM_INITMENUPOPUP, 1, out _) && !Forward(11, WM_DRAWITEM, 5, out _) && outer.Messages == 0, "foreign owner and control");
			Check(Forward(11, WM_INITMENUPOPUP, 1, out var result) && result == 0, "initialize submenu");
			try
			{
				ShellContextMenu.TrackMenu(22, inner, () =>
				{
					Check(!Forward(11, WM_DRAWITEM, 0, out _), "suspend outer menu");
					Check(Forward(22, WM_MENUCHAR, 'a', out var value) && value == 0x20001, "IContextMenu3 result");
					Check(!Forward(22, WM_DRAWITEM, 0, out _) && inner.Messages == 2, "do not dispatch an unhandled message twice");
					throw new OperationCanceledException();
				});
			}
			catch (OperationCanceledException)
			{
				// 内层意外结束后，外层仍能接收自己的绘制消息。
			}
			Check(Forward(11, WM_MEASUREITEM, 0, out result) && result == 1 && outer.Messages == 2, "restore outer menu");
			return 42;
		});
		Check(selected == 42 && !Forward(11, WM_INITMENUPOPUP, 0, out _), "release menu");

		var menu = CreatePopupMenu();
		var child = CreatePopupMenu();
		try
		{
			const uint popup = 0x10;
			Check(InsertMenu(menu, 0, MF_BYPOSITION, 1, "open") && InsertMenu(child, 0, MF_BYPOSITION, 0x7fff, "open"), "menu commands");
			Check(InsertMenu(menu, 1, MF_BYPOSITION | popup, (nuint)child, "open with"), "submenu");
			child = 0;
			var point = new POINT(-250, 300);
			const ModifierKeys keys = ModifierKeys.Shift | ModifierKeys.Control;
			const string folder = @"C:\当前目录";
			int handled = 0;
			void Dispatch(int id) => ShellContextMenu.DispatchCommand(11, outer, menu, id, point, keys, folder, (verb, modifiers) =>
			{
				handled++;
				Check(modifiers == keys, "modifiers");
				return verb == "open";
			});

			Dispatch(0);
			Dispatch(0x8000);
			Check(outer.Invocations == 0 && outer.Queries == 0, "cancel and custom command");
			Dispatch(0x7fff);
			var info = outer.Last;
			Check(outer.Invocations == 1 && outer.Queries == 0 && info.lpVerb == 0x7ffe && info.lpVerbW == 0x7ffe, "submenu uses original offset");
			Check(info.hwnd == 11 && info.fMask == 0x70004000 && info.ptInvoke.Equals(point) && outer.Directory == folder, "preserve invocation context");
			Dispatch(1);
			Check(outer.QueriedOffset == 0 && handled == 1 && outer.Invocations == 1, "consume root command once");
			outer.Verb = "opencontaining";
			Dispatch(1);
			Check(handled == 2 && outer.Invocations == 2 && outer.Last.lpVerb == 0, "extension fallback at offset zero");
			outer.Verb = new string('x', 256);
			Dispatch(1);
			Check(handled == 2 && outer.Invocations == 3, "unterminated verb must not be intercepted");
		}
		finally
		{
			DestroyMenu(menu);
			if (child != 0)
			{
				DestroyMenu(child);
			}
		}
	}
}
