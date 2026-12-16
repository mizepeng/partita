using System.Runtime.InteropServices;
using System.Text;
using MyDesktop.Native;
using static MyDesktop.Native.NativeMethods;

namespace MyDesktop.Core;

/// <summary>
/// 只向已就绪的格律插件发送路径。Pulse 自带的定位和文件关联入口都会改变主窗口。
/// </summary>
internal static class PulsePreview
{
	// 与 src/PulsePreview/Protocol.h 中的消息窗口和协议版本保持一致。
	const string ReceiverClass = "Partita.PulsePreview.v1";
	const int PreviewData = 0x5050_0001;
	static readonly IntPtr MessageOnly = new(-3);
	static readonly object Gate = new();
	static string? _pending;
	static bool _sending;

	public static bool IsReady => FindReceiver(out _) != IntPtr.Zero;

	static IntPtr FindReceiver(out uint pid)
	{
		var window = FindWindowEx(MessageOnly, IntPtr.Zero, ReceiverClass, null);
		pid = 0;
		if (window == IntPtr.Zero || GetWindowThreadProcessId(window, out pid) == 0)
		{
			return IntPtr.Zero;
		}
		using var process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid);
		int size = 1024;
		var image = new StringBuilder(size);
		if (process.IsInvalid || !QueryFullProcessImageName(process, 0, image, ref size))
		{
			return IntPtr.Zero;
		}
		return string.Equals(Path.GetFileName(image.ToString()), "pulse.exe", StringComparison.OrdinalIgnoreCase) ? window : IntPtr.Zero;
	}

	// 宿主忙时只保留最新选区，避免并发发送让旧请求盖住新文件。
	public static void Enqueue(string path)
	{
		lock (Gate)
		{
			_pending = path;
			if (_sending)
			{
				return;
			}
			_sending = true;
		}
		_ = Task.Run(Drain);
	}

	static void Drain()
	{
		while (true)
		{
			string path;
			lock (Gate)
			{
				if (_pending == null)
				{
					_sending = false;
					return;
				}
				path = _pending;
				_pending = null;
			}
			try
			{
				if (!Send(path))
				{
					Log.Warn("Pulse 预览插件未就绪、拒绝请求或响应超时");
				}
			}
			catch (Exception ex)
			{
				Log.Warn("发送 Pulse 预览请求失败", ex);
			}
		}
	}

	static bool Send(string path)
	{
		var window = FindReceiver(out uint pid);
		if (window == IntPtr.Zero || !Path.IsPathFullyQualified(path) || path.Length > 32767 || path.Contains('\0'))
		{
			return false;
		}
		var buffer = Marshal.StringToHGlobalUni(path);
		try
		{
			var data = new COPYDATASTRUCT { dwData = new IntPtr(PreviewData), cbData = path.Length * sizeof(char), lpData = buffer };
			// 浮层由 Pulse 激活并处理空格和 Esc。超时也不重发，避免同一文件被重复打开。
			AllowSetForegroundWindow((int)pid);
			return SendCopyDataTimeout(window, WM_COPYDATA, IntPtr.Zero, ref data, SMTO_ABORTIFHUNG, 800, out var result) != IntPtr.Zero && result == new IntPtr(1);
		}
		finally
		{
			Marshal.FreeHGlobal(buffer);
		}
	}
}
