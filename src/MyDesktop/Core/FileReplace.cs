using System.Buffers.Binary;
using System.Runtime.InteropServices;
using System.Text;
using Microsoft.Win32.SafeHandles;

namespace MyDesktop.Core;

/// <summary>
/// 用写好的临时文件换掉正式文件，换的过程中正式文件一直都在，读到的不是旧的就是新的。
/// </summary>
internal static class FileReplace
{
	const uint Delete = 0x00010000;
	const uint Synchronize = 0x00100000;
	const uint OpenReparsePoint = 0x00200000;

	/// <summary>
	/// FILE_INFO_BY_HANDLE_CLASS.FileRenameInfoEx。
	/// </summary>
	const int FileRenameInfoEx = 22;

	/// <summary>
	/// FILE_RENAME_FLAG_REPLACE_IF_EXISTS | FILE_RENAME_FLAG_POSIX_SEMANTICS。
	/// </summary>
	const uint ReplacePosix = 0x1 | 0x2;

	static bool _reported;

	[DllImport("kernel32.dll", CharSet = CharSet.Unicode, EntryPoint = "CreateFileW", SetLastError = true)]
	static extern SafeFileHandle Open(string name, uint access, FileShare share, nint security, FileMode mode, uint flags, nint template);

	[DllImport("kernel32.dll", SetLastError = true)]
	[return: MarshalAs(UnmanagedType.Bool)]
	static extern bool SetFileInformationByHandle(SafeFileHandle file, int type, byte[] info, int length);

	/// <summary>
	/// 把 <paramref name="temp"/> 改名成同一目录里的 <paramref name="file"/>，原来有的盖掉；<paramref name="previous"/> 不为空时先把原来的抄一份过去。
	/// 换不了时抛出 IOException 或 UnauthorizedAccessException，原来的文件不动。
	/// <para>
	/// 不用 File.Replace：它要改两次名，中间正式文件不在，处理器占满时量到过 0.5 秒，这时断电或进程被强行结束，文件就没了。
	/// 也不用 File.Move：杀毒、备份、索引之类的程序正开着正式文件时，它换不了（2026-12-30 实测）。
	/// </para>
	/// </summary>
	public static void Over(string temp, string file, string? previous = null)
	{
		if (previous != null && File.Exists(file))
		{
			KeepPrevious(file, previous);
		}
		if (TryRename(temp, file, out int error))
		{
			return;
		}
		// Windows 10 1709 以前的系统、不是 NTFS 的磁盘不支持上面的改名，退回会有空档的老办法；文件被占着时它也不行，由它报错
		if (!File.Exists(file))
		{
			File.Move(temp, file);
			return;
		}
		// 不合并权限等元数据：商店版的应用装在别的盘时，包的数据目录（LocalState 等）是通到 X:\WpSystem 的联接，
		// 在那里合并元数据会报「参数错误」，配置一直保存不了（2026-12-07 实测）；用目录继承的权限就行
		File.Replace(temp, file, null, ignoreMetadataErrors: true);
		if (!_reported)
		{
			_reported = true;
			Log.Warn($"系统或磁盘不支持直接盖过去（错误 {error}），{Path.GetFileName(file)} 改用 File.Replace 替换，本次运行不再提示");
		}
	}

	/// <summary>
	/// 先抄成临时文件再换上去，抄到一半断电不会弄坏原来的上一版。留不下上一版不影响保存。
	/// </summary>
	static void KeepPrevious(string file, string previous)
	{
		var temp = previous + ".tmp";
		try
		{
			File.Copy(file, temp, true);
			// 只读也会一起抄过来，那样以后就换不掉它了
			File.SetAttributes(temp, FileAttributes.Normal);
			if (!TryRename(temp, previous, out _))
			{
				File.Move(temp, previous, true);
			}
		}
		catch (Exception ex) when (ex is IOException or UnauthorizedAccessException)
		{
			Log.Warn($"留不下上一版 {Path.GetFileName(previous)}", ex);
			TryDelete(temp);
		}
	}

	static void TryDelete(string file)
	{
		try
		{
			File.Delete(file);
		}
		catch (Exception ex) when (ex is IOException or UnauthorizedAccessException)
		{
			Log.Warn($"删除临时文件 {file} 失败", ex);
		}
	}

	static bool TryRename(string from, string to, out int error)
	{
		using var handle = Open(from, Delete | Synchronize, FileShare.ReadWrite | FileShare.Delete, 0, FileMode.Open, OpenReparsePoint, 0);
		if (handle.IsInvalid)
		{
			error = Marshal.GetLastPInvokeError();
			return false;
		}
		var info = RenameInfo(Path.GetFullPath(to));
		bool renamed = SetFileInformationByHandle(handle, FileRenameInfoEx, info, info.Length);
		error = renamed ? 0 : Marshal.GetLastPInvokeError();
		return renamed;
	}

	/// <summary>
	/// FILE_RENAME_INFO：标志、所在目录的句柄（不用，按指针对齐）、文件名的字节数，后面接着以零结尾的文件名。
	/// </summary>
	static byte[] RenameInfo(string to)
	{
		int length = nint.Size * 2;
		var info = new byte[length + sizeof(uint) + (to.Length + 1) * sizeof(char)];
		BinaryPrimitives.WriteUInt32LittleEndian(info, ReplacePosix);
		BinaryPrimitives.WriteInt32LittleEndian(info.AsSpan(length), to.Length * sizeof(char));
		Encoding.Unicode.GetBytes(to, info.AsSpan(length + sizeof(uint)));
		return info;
	}
}
