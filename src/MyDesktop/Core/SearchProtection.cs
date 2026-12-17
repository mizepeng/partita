using System.Runtime.InteropServices;
using System.Text;
using Microsoft.Win32.SafeHandles;
using MyDesktop.Services;

namespace MyDesktop.Core;

/// <summary>
/// 一轮查询的保护范围。后台仅对受保护的路径和有限的返回项核对元数据，不枚举目录。
/// </summary>
internal sealed class SearchProtection
{
	readonly HashSet<string> _roots = new(StringComparer.OrdinalIgnoreCase);

	[DllImport("kernel32.dll", CharSet = CharSet.Unicode, EntryPoint = "CreateFileW")]
	static extern SafeFileHandle Open(string name, int access, FileShare share, nint security, FileMode mode, int flags, nint template);

	[DllImport("kernel32.dll", CharSet = CharSet.Unicode)]
	static extern uint GetFinalPathNameByHandle(SafeFileHandle file, StringBuilder path, uint length, uint flags);

	[DllImport("kernel32.dll")]
	static extern bool GetFileInformationByHandle(SafeFileHandle file, out FileInfoData info);

	[StructLayout(LayoutKind.Sequential)]
	struct FileInfoData
	{
		public FileAttributes Attributes;
		public System.Runtime.InteropServices.ComTypes.FILETIME Created, Accessed, Modified;
		public uint Volume, SizeHigh, SizeLow, Links, IndexHigh, IndexLow;
	}

	public static bool Local(string path)
	{
		if (path.Length is < 3 or > 32767 || !char.IsAsciiLetter(path[0]) || path[1] != ':' || path[2] != '\\'
				|| path.AsSpan(2).ContainsAny(':', '/', '\0') || path.Any(char.IsControl) || Path.GetFullPath(path) != path)
		{
			return false;
		}
		return new DriveInfo(path[..3]).DriveType is DriveType.Fixed or DriveType.Removable or DriveType.Ram;
	}

	static (string Final, bool Folder, uint Links) Resolve(string path)
	{
		if (!Local(path))
		{
			throw new InvalidDataException();
		}
		// 只请求元数据，允许目录句柄且不主动召回离线内容。卷 GUID 路径统一盘符别名、短路径和连接点。
		using var handle = Open(path, 0, FileShare.ReadWrite | FileShare.Delete, 0, FileMode.Open, 0x02000000 | 0x00100000, 0);
		if (handle.IsInvalid || !GetFileInformationByHandle(handle, out var info))
		{
			throw new IOException();
		}
		var final = new StringBuilder(512);
		uint n = GetFinalPathNameByHandle(handle, final, (uint)final.Capacity, 1);
		if (n >= final.Capacity && n <= 32768)
		{
			final.EnsureCapacity((int)n + 1);
			n = GetFinalPathNameByHandle(handle, final, (uint)final.Capacity, 1);
		}
		if (n == 0 || n >= final.Capacity)
		{
			throw new IOException();
		}
		return (final.ToString().TrimEnd('\\'), info.Attributes.HasFlag(FileAttributes.Directory), info.Links);
	}

	public static SearchProtection? Create(string[] protectedPaths, CancellationToken token)
	{
		var scope = new SearchProtection();
		try
		{
			foreach (var path in protectedPaths)
			{
				token.ThrowIfCancellationRequested();
				if (!scope.Check(path, true, 0))
				{
					return null;
				}
			}
			return scope;
		}
		catch (Exception) when (!token.IsCancellationRequested)
		{
			return null;
		}
	}

	bool Check(string path, bool protect, int depth)
	{
		if (depth > 4)
		{
			return false;
		}
		var (final, folder, links) = Resolve(path);
		if (protect)
		{
			_roots.Add(path.TrimEnd('\\'));
			_roots.Add(final);
		}
		else
		{
			if (folder && depth == 0)
			{
				return false;
			}
			if (_roots.Count == 0)
			{
				return true;
			}
			// 多个硬链接可能指向保护目录中的同一个文件，不能仅按名字放行。
			if ((!folder && links > 1) || Covered(path) || Covered(final))
			{
				return false;
			}
		}
		if (folder)
		{
			return true;
		}
		if (path.EndsWith(".lnk", StringComparison.OrdinalIgnoreCase) || final.EndsWith(".lnk", StringComparison.OrdinalIgnoreCase))
		{
			return ShortcutTargets.ReadLink(path) is { } target && Check(target, protect, depth + 1);
		}
		return !path.EndsWith(".url", StringComparison.OrdinalIgnoreCase) && !final.EndsWith(".url", StringComparison.OrdinalIgnoreCase);
	}

	bool Covered(string path)
	{
		for (string? current = path; current != null; current = Path.GetDirectoryName(current))
		{
			if (_roots.Contains(current.TrimEnd('\\')))
			{
				return true;
			}
		}
		return false;
	}

	public bool Allows(string path)
	{
		try
		{
			return Check(path, false, 0);
		}
		catch
		{
			return false;
		}
	}
}
