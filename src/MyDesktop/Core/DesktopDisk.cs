using System.Globalization;
using System.Runtime.InteropServices;
using System.Text;
using MyDesktop.Native;
using static MyDesktop.Native.NativeMethods;

namespace MyDesktop.Core;

/// <summary>
/// Desktop Disk Icon 1.0.0 按盘符注册桌面对象。CLSID 是布局键，挂载卷只用于校验和显示。
/// 同盘符换卷、视图移除或重建后，旧菜单、异步图标和拖动都不能继续使用旧实例。
/// </summary>
internal sealed class DesktopDisk
{
	const string Prefix = "::{D3F0A1B2-C3D4-4E5F-8A9B-0C1D2E3F4A";
	const uint SEM_FAILCRITICALERRORS = 1;

	internal sealed record Volume(Guid Id, uint Serial, string Label);

	readonly Volume? _volume;
	volatile bool _expired;

	DesktopDisk(char letter, Volume? volume)
	{
		Letter = letter;
		_volume = volume;
	}

	public char Letter { get; }
	public bool IsCurrent => !_expired;
	public bool CanOpen => IsCurrent && _volume != null;
	public string IconKey { get; } = Guid.NewGuid().ToString("N");

	// 只接受作者 NamespaceClsidForDriveIndex 生成的完整解析名，00 是 A，19 是 Z。
	public static char? LetterFromKey(string? key)
	{
		if (key == null || key.Length != Prefix.Length + 3 || key[^1] != '}' || !key.StartsWith(Prefix, StringComparison.OrdinalIgnoreCase)
				|| !char.IsAsciiHexDigit(key[^3]) || !char.IsAsciiHexDigit(key[^2])
				|| !byte.TryParse(key.AsSpan(Prefix.Length, 2), NumberStyles.AllowHexSpecifier, CultureInfo.InvariantCulture, out var index) || index > 25)
		{
			return null;
		}
		return (char)('A' + index);
	}

	public static DesktopDisk Bind(char letter, Volume? volume, DesktopDisk? previous)
	{
		if (previous != null && previous.IsCurrent && previous.Letter == letter && previous._volume == volume)
		{
			return previous;
		}
		previous?.Expire();
		return new DesktopDisk(letter, volume);
	}

	public void Expire() => _expired = true;

	public DesktopEntry Entry(string key, POINT position, string? viewName)
	{
		// 视图刷新可能慢于设备更换，不能沿用上一卷的名称。
		string name = L.DiskIcon;
		if (_volume != null)
		{
			string label = string.IsNullOrWhiteSpace(_volume.Label) ? ReadTypeName(Letter) ?? L.DiskIcon : _volume.Label;
			name = $"{label} ({Letter})";
			if (viewName != null && viewName.Equals(name, StringComparison.OrdinalIgnoreCase))
			{
				name = viewName;
			}
		}
		return new DesktopEntry(key, name, false, true, position, IconKey, CanRename: false, CanDelete: false, Disk: this);
	}

	public bool IsMounted() => CanOpen && ReadVolume(Letter) == _volume && IsCurrent;

	// 仅在后台线程使用。盘符是挂载点，卷 GUID 与文件系统序列号一起区分换盘和光驱换介质。
	public static Volume? ReadVolume(char letter)
	{
		string root = $@"{letter}:\";
		if (!SetThreadErrorMode(SEM_FAILCRITICALERRORS, out uint oldMode))
		{
			return null;
		}
		try
		{
			const uint DRIVE_REMOVABLE = 2, DRIVE_FIXED = 3, DRIVE_CDROM = 5;
			var label = new StringBuilder(261);
			if (GetDriveType(root) is not (DRIVE_REMOVABLE or DRIVE_FIXED or DRIVE_CDROM)
					|| VolumeId(root) is not Guid id
					|| !GetVolumeInformation(root, label, label.Capacity, out uint serial, IntPtr.Zero, IntPtr.Zero, IntPtr.Zero, 0)
					|| VolumeId(root) != id)
			{
				return null;
			}
			return new Volume(id, serial, label.ToString());
		}
		finally
		{
			SetThreadErrorMode(oldMode, out _);
		}
	}

	static Guid? VolumeId(string root)
	{
		const string prefix = @"\\?\Volume";
		var buffer = new StringBuilder(50);
		if (!GetVolumeNameForVolumeMountPoint(root, buffer, buffer.Capacity))
		{
			return null;
		}
		var path = buffer.ToString();
		return path.StartsWith(prefix, StringComparison.OrdinalIgnoreCase) && path.EndsWith('\\')
				&& Guid.TryParseExact(path.AsSpan(prefix.Length, path.Length - prefix.Length - 1), "B", out var id) && id != Guid.Empty ? id : null;
	}

	static string? ReadTypeName(char letter)
	{
		var info = new SHFILEINFO();
		return SHGetFileInfo($@"{letter}:\", 0, ref info, (uint)Marshal.SizeOf<SHFILEINFO>(), SHGFI_TYPENAME) != IntPtr.Zero
				&& !string.IsNullOrWhiteSpace(info.szTypeName) ? info.szTypeName : null;
	}

	[DllImport("kernel32.dll")]
	static extern bool SetThreadErrorMode(uint mode, out uint oldMode);

	[DllImport("kernel32.dll", CharSet = CharSet.Unicode)]
	static extern uint GetDriveType(string root);

	[DllImport("kernel32.dll", CharSet = CharSet.Unicode)]
	static extern bool GetVolumeNameForVolumeMountPoint(string root, StringBuilder name, int length);

	[DllImport("kernel32.dll", CharSet = CharSet.Unicode)]
	static extern bool GetVolumeInformation(string root, StringBuilder label, int length, out uint serial, IntPtr maxComponent, IntPtr flags, IntPtr fileSystem, int fileSystemLength);
}
