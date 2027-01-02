using System;
using System.Collections.Generic;
using System.Diagnostics;
using System.IO;
using System.Linq;
using System.Runtime.InteropServices;
using System.Text;
using System.Threading;

// 代替 Everything 的小程序，由 Test-SearchIndex.ps1 用系统自带的 csc 编译，只能用 C# 5 的写法。真的遇到坏索引会弹错误框、响提示音，本机不能用。
// 怎么表现写在数据目录的「替身.txt」里，一行一个，没写的用默认值。做过什么记在「替身.log」里。
internal static class StandIn
{
	const uint Timer = 0x113, CopyData = 0x4A, User = 0x400, App = 0x8000;

	delegate IntPtr WindowProc(IntPtr window, uint message, IntPtr wparam, IntPtr lparam);

	[StructLayout(LayoutKind.Sequential, CharSet = CharSet.Unicode)]
	struct WindowClass
	{
		public uint Style;
		public WindowProc Proc;
		public int ClassExtra, WindowExtra;
		public IntPtr Instance, Icon, Cursor, Background;
		public string Menu, Name;
	}

	[StructLayout(LayoutKind.Sequential)]
	struct Message
	{
		public IntPtr Window;
		public uint Id;
		public IntPtr Wparam, Lparam;
		public uint Time;
		public int X, Y;
	}

	[StructLayout(LayoutKind.Sequential)]
	struct Data
	{
		public IntPtr Id;
		public int Size;
		public IntPtr Pointer;
	}

	[DllImport("user32", CharSet = CharSet.Unicode, EntryPoint = "RegisterClassW")]
	static extern ushort RegisterClass(ref WindowClass value);

	[DllImport("user32", CharSet = CharSet.Unicode, EntryPoint = "CreateWindowExW")]
	static extern IntPtr CreateWindow(uint extra, string name, string title, uint style, int x, int y, int width, int height, IntPtr parent, IntPtr menu,
			IntPtr instance, IntPtr data);

	[DllImport("user32", EntryPoint = "DefWindowProcW")]
	static extern IntPtr DefWindowProc(IntPtr window, uint message, IntPtr wparam, IntPtr lparam);

	[DllImport("user32", EntryPoint = "GetMessageW")]
	static extern int GetMessage(out Message message, IntPtr window, uint first, uint last);

	[DllImport("user32", EntryPoint = "DispatchMessageW")]
	static extern IntPtr DispatchMessage(ref Message message);

	[DllImport("user32", EntryPoint = "PostMessageW")]
	static extern bool PostMessage(IntPtr window, uint message, IntPtr wparam, IntPtr lparam);

	[DllImport("user32", EntryPoint = "SendMessageTimeoutW")]
	static extern IntPtr SendMessage(IntPtr window, uint message, IntPtr wparam, ref Data data, uint flags, uint timeout, out IntPtr result);

	[DllImport("user32")]
	static extern IntPtr SetTimer(IntPtr window, IntPtr id, uint elapse, IntPtr proc);

	[DllImport("user32")]
	static extern void PostQuitMessage(int code);

	static readonly WindowProc Procedure = Answer;
	static readonly Dictionary<string, string> Options = new Dictionary<string, string>();
	static readonly Stopwatch Running = Stopwatch.StartNew();
	static readonly Queue<byte[]> Queries = new Queue<byte[]>();
	static string _folder = "", _index = "";
	static IntPtr _window;
	static bool _named = true, _stuck;
	static int _ready;

	static int Main(string[] args)
	{
		Func<string, string> value = name => args.SkipWhile(a => a != name).Skip(1).FirstOrDefault();
		_index = value("-db") ?? "";
		_folder = _index == "" ? Environment.CurrentDirectory : Path.GetDirectoryName(_index);
		var options = Path.Combine(_folder, "替身.txt");
		foreach (var line in File.Exists(options) ? File.ReadAllLines(options) : new string[0])
		{
			Options[line.Split('=')[0]] = line.Substring(line.IndexOf('=') + 1);
		}
		bool reindex = args.Contains("-reindex");
		var old = File.Exists(_index) ? File.ReadAllBytes(_index) : null;
		bool bad = old != null && Bad(old);
		Log("启动 " + (old == null ? "没有索引" : bad ? "坏索引" : "好索引") + (reindex ? " reindex" : ""));
		bool build = old == null || reindex;
		_ready = Number(build ? "建" : "读", 100);
		// 坏的照样读进来，只是文件都没有名字
		_named = build || !bad;
		var type = new WindowClass { Proc = Procedure, Name = "EVERYTHING_TASKBAR_NOTIFICATION" + (value("-instance") == null ? "" : "_(" + value("-instance") + ")") };
		RegisterClass(ref type);
		_window = CreateWindow(0, type.Name, "", 0, 0, 0, 0, 0, IntPtr.Zero, IntPtr.Zero, IntPtr.Zero, IntPtr.Zero);
		// 弹一次就删掉这个文件，重新启动以后不再弹
		var box = Path.Combine(_folder, "弹框.txt");
		if (File.Exists(box))
		{
			SetTimer(_window, (IntPtr)2, uint.Parse(File.ReadAllText(box)), IntPtr.Zero);
			File.Delete(box);
		}
		// 万一没人管，两分钟以后自己退出
		SetTimer(_window, (IntPtr)1, 120000, IntPtr.Zero);
		Message message;
		while (GetMessage(out message, IntPtr.Zero, 0, 0) > 0)
		{
			DispatchMessage(ref message);
		}
		Save();
		return 0;
	}

	static IntPtr Answer(IntPtr window, uint message, IntPtr wparam, IntPtr lparam)
	{
		switch (message)
		{
			case User:
				switch ((int)wparam)
				{
					case 0:
					case 2:
						return (IntPtr)1;
					case 1:
						return (IntPtr)4;
					case 401:
						return (IntPtr)(!_stuck && Running.ElapsedMilliseconds >= _ready ? 1 : 0);
					case 4:
						// 卡在错误框上的收不到退出要求
						if (!_stuck)
						{
							PostQuitMessage(0);
						}
						return IntPtr.Zero;
				}
				return IntPtr.Zero;
			case Timer:
				if ((int)wparam == 2)
				{
					if (!_stuck)
					{
						ShowError();
					}
					return IntPtr.Zero;
				}
				Log("没人管，自己退出");
				Environment.Exit(2);
				return IntPtr.Zero;
			case CopyData:
				var data = (Data)Marshal.PtrToStructure(lparam, typeof(Data));
				var packet = new byte[data.Size];
				Marshal.Copy(data.Pointer, packet, 0, packet.Length);
				Queries.Enqueue(packet);
				// 真的也是先收下，再另外发回来
				PostMessage(window, App, IntPtr.Zero, IntPtr.Zero);
				return (IntPtr)1;
			case App:
				Reply(Queries.Dequeue());
				return IntPtr.Zero;
		}
		return DefWindowProc(window, message, wparam, lparam);
	}

	/// <summary>
	/// 类名和文字与系统的消息框一样，但不是 MessageBox，不会响。真的那个弹框时已经自己删掉了索引。
	/// </summary>
	static void ShowError()
	{
		_stuck = true;
		if (_index != "" && Option("弹框删索引", "1") == "1")
		{
			File.Delete(_index);
		}
		var dialog = CreateWindow(0, "#32770", "Everything", 0x90C00000, 100, 100, 460, 180, IntPtr.Zero, IntPtr.Zero, IntPtr.Zero, IntPtr.Zero);
		CreateWindow(0, "Static", Option("弹框文字", "Everything database is corrupt.\nPlease restart Everything to rebuild the database."), 0x50000000, 10, 10, 420, 60,
				dialog, IntPtr.Zero, IntPtr.Zero, IntPtr.Zero);
		Log("弹框");
	}

	static void Reply(byte[] packet)
	{
		var text = Encoding.Unicode.GetString(packet, 28, packet.Length - 30);
		// 按首字母查程序的那一次不算
		bool plain = text.StartsWith("file:\"");
		var word = plain ? text.Substring(6).TrimEnd('"') : "";
		if (plain)
		{
			Log("查 " + word);
		}
		var names = Path.Combine(_folder, "文件.txt");
		var found = plain && _named && File.Exists(names)
				? File.ReadAllLines(names).Where(n => Path.GetFileName(n).IndexOf(word, StringComparison.OrdinalIgnoreCase) >= 0).Take(32).ToArray() : new string[0];
		var buffer = new MemoryStream();
		var writer = new BinaryWriter(buffer);
		foreach (var number in new[] { found.Length, found.Length, 0, 68, 1 })
		{
			writer.Write(number);
		}
		int offset = 20 + 8 * found.Length;
		foreach (var name in found)
		{
			writer.Write(0);
			writer.Write(offset);
			offset += 14 + 2 * name.Length;
		}
		foreach (var name in found)
		{
			writer.Write(name.Length);
			writer.Write(Encoding.Unicode.GetBytes(name + "\0"));
			writer.Write(DateTime.UtcNow.ToFileTimeUtc());
		}
		var bytes = buffer.ToArray();
		var memory = Marshal.AllocHGlobal(bytes.Length);
		Marshal.Copy(bytes, 0, memory, bytes.Length);
		var data = new Data { Id = (IntPtr)BitConverter.ToInt32(packet, 4), Size = bytes.Length, Pointer = memory };
		IntPtr result;
		SendMessage((IntPtr)BitConverter.ToInt32(packet, 0), CopyData, _window, ref data, 2, 500, out result);
		Marshal.FreeHGlobal(memory);
	}

	/// <summary>
	/// 退出时直接在原文件上从头写。「存」写成「坏」时，存的是断电弄坏的那种。
	/// </summary>
	static void Save()
	{
		Thread.Sleep(Number("退出慢", 0));
		if (_index != "")
		{
			File.WriteAllBytes(_index, Sample(Number("文件数", 2000), Option("存", "好") == "坏" ? 4096 : 0));
			if (Option("只读", "") != "")
			{
				File.SetAttributes(Option("只读", "") == "索引" ? _index : Path.ChangeExtension(_index, "ini"), FileAttributes.ReadOnly);
			}
		}
		Log("退出");
	}

	static byte[] Sample(int files, int lost)
	{
		var buffer = new MemoryStream();
		var writer = new BinaryWriter(buffer);
		writer.Write(Encoding.ASCII.GetBytes("ESDb"));
		writer.Write(new byte[] { 0x14, 0, 7, 1 });
		writer.Write(0x2505);
		writer.Write(1);
		writer.Write(files);
		for (int i = 0; i < files; i++)
		{
			writer.Write(Encoding.ASCII.GetBytes(i.ToString("D8") + ".txt"));
		}
		for (int i = files - 1; i >= 0; i--)
		{
			writer.Write(i);
		}
		var data = buffer.ToArray();
		Array.Clear(data, data.Length - lost, lost);
		return data;
	}

	static bool Bad(byte[] data)
	{
		return data.Length > 300 && data.Skip(data.Length - 300).Count(b => b == 0) > 295;
	}

	static string Option(string name, string other)
	{
		string value;
		return Options.TryGetValue(name, out value) ? value : other;
	}

	static int Number(string name, int other)
	{
		return int.Parse(Option(name, other.ToString()));
	}

	static void Log(string text)
	{
		File.AppendAllText(Path.Combine(_folder, "替身.log"), text + "\n");
	}
}
