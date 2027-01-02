using System.Buffers.Binary;
using System.ComponentModel;
using System.Runtime.InteropServices;
using System.Text;
using Microsoft.Win32.SafeHandles;
using static MyDesktop.Native.NativeMethods;

namespace MyDesktop.Core;

/// <summary>
/// 内置搜索组件的索引文件：启动组件以前认出断电弄坏的，组件退出以后写进磁盘，还有组件自己报告索引坏了的错误框。
/// 和 Rust 版用同一套规则，两版换着用也一样。
/// <para>
/// 组件直接在原文件上从头写。断电时长度已经记下，没来得及写的那一段读出来是零，所以零总是从某处一直到末尾。
/// 空的、截断的、开头不对的和中间缺一块的，组件自己认得出，会直接重建。只有末尾是零、结构还读得通的骗得过它：
/// 它照样读进来，退出时再存回去，一直坏着，或者一有文件变化就弹错误框，卡在那里不退出。
/// </para>
/// </summary>
internal static class SearchIndex
{
	/// <summary>
	/// 开头有多长：格式在第 4 个字节，标志在第 8 个，文件数在第 16 个。
	/// </summary>
	const int HeaderSize = 20;

	/// <summary>
	/// 标志里的这几位是存了哪几张排序表。
	/// </summary>
	const uint Sorted = 0x7F00;

	/// <summary>
	/// 没有排序表时，末尾这么多个零才算坏。正常的最多只有几十个，没有文件的索引也一样。
	/// </summary>
	const int TailLimit = 256;

	/// <summary>
	/// 错误框里的一句，写死在组件里，不跟着系统语言变。
	/// </summary>
	const string Corrupt = "database is corrupt";

	static ReadOnlySpan<byte> Magic => "ESDb"u8;

	static ReadOnlySpan<byte> Version => [0x14, 0, 7, 1];

	/// <summary>
	/// 索引是断电时弄坏的就说坏在哪里，没坏时为空。只在组件没有运行时查。
	/// 认不出格式、读不了、正在被写的都当作没坏，交给组件自己认，免得好好的索引被重建。
	/// </summary>
	public static string? Damage(string file)
	{
		try
		{
			// 不许别人这时写它：组件退出时可能还没有存完，读到一半的会像是坏的
			using var handle = File.OpenHandle(file, FileMode.Open, FileAccess.Read, FileShare.Read | FileShare.Delete);
			long size = RandomAccess.GetLength(handle);
			var header = new byte[HeaderSize];
			if (Fill(handle, header, 0) < HeaderSize || !header.AsSpan(0, 4).SequenceEqual(Magic))
			{
				return null;
			}
			uint flags = BinaryPrimitives.ReadUInt32LittleEndian(header.AsSpan(8));
			long files = BinaryPrimitives.ReadUInt32LittleEndian(header.AsSpan(16));
			if (header.AsSpan(4, 4).SequenceEqual(Version) && (flags & Sorted) != 0 && files >= 2 && size >= HeaderSize + 4 * files)
			{
				// 最后是一张排序表，每个文件的编号正好出现一次。坏的读进来又存回去，中间可能插进了新文件，所以不能只看末尾
				long zeros = CountZeros(handle, size - 4 * files);
				return zeros > 1 ? $"排序表里有 {zeros} 个零，文件 {size} 字节" : null;
			}
			var tail = new byte[Math.Min(size, 4096)];
			int read = Fill(handle, tail, size - tail.Length);
			int empty = read - tail.AsSpan(0, read).TrimEnd((byte)0).Length;
			return empty >= TailLimit ? $"末尾有 {empty} 个零，文件 {size} 字节" : null;
		}
		catch
		{
			return null;
		}
	}

	/// <summary>
	/// 从 <paramref name="position"/> 到末尾，按 32 位的数算有几个零。分块读，文件再多也不多占内存。
	/// </summary>
	static long CountZeros(SafeFileHandle handle, long position)
	{
		var block = new byte[1 << 16];
		long zeros = 0;
		int read;
		do
		{
			read = Fill(handle, block, position);
			position += read;
			zeros += MemoryMarshal.Cast<byte, int>(block.AsSpan(0, read)).Count(0);
		}
		while (read == block.Length);
		return zeros;
	}

	static int Fill(SafeFileHandle handle, byte[] block, long position)
	{
		int filled = 0;
		while (filled < block.Length && RandomAccess.Read(handle, block.AsSpan(filled), position + filled) is > 0 and var read)
		{
			filled += read;
		}
		return filled;
	}

	/// <summary>
	/// 把组件刚存好的一个文件写进磁盘，断电也不会丢。只在确认组件已经退出以后调用。没有这个文件不算错，别的错误只写日志。
	/// </summary>
	public static void Flush(string file)
	{
		try
		{
			using var handle = File.OpenHandle(file, FileMode.Open, FileAccess.Write, FileShare.ReadWrite | FileShare.Delete);
			RandomAccess.FlushToDisk(handle);
		}
		catch (Exception ex) when (ex is FileNotFoundException or DirectoryNotFoundException)
		{
		}
		catch (Exception ex)
		{
			Log.Warn("搜索索引没能写进磁盘：" + Reason(ex));
		}
	}

	/// <summary>
	/// 写进日志的原因。异常自己的说明带着路径，这里只用系统的说明和错误编号，写法和 Rust 版一样。
	/// </summary>
	public static string Reason(Exception error) => (error.HResult & 0xffff0000) == 0x80070000
			? $"{new Win32Exception(error.HResult & 0xffff).Message} (os error {error.HResult & 0xffff})" : error.GetType().Name;

	/// <summary>
	/// 这个进程正弹着「索引坏了」的错误框。它这时不再回应，也退不出。
	/// 不管框看不看得见：启动组件时要求隐藏窗口，它的第一个框可能跟着一起隐藏了。框里的那句话就够认出来。
	/// </summary>
	public static bool Reported(int process)
	{
		bool found = false;
		var text = new StringBuilder(512);
		EnumWindows((window, _) =>
		{
			GetWindowThreadProcessId(window, out uint owner);
			if (owner == process && GetClassName(window) == "#32770")
			{
				EnumChildWindows(window, (child, _) =>
				{
					GetWindowText(child, text, text.Capacity);
					found |= text.ToString().Contains(Corrupt, StringComparison.Ordinal);
					return !found;
				}, 0);
			}
			return !found;
		}, 0);
		return found;
	}
}
