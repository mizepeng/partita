#pragma once

#include <windows.h>
#include <string_view>

// 与格律 Core/PulsePreview.cs 一致。只传一个 UTF-16 绝对路径，不含末尾 NUL。
inline constexpr wchar_t ReceiverClass[] = L"Partita.PulsePreview.v1";
inline constexpr ULONG_PTR PreviewData = 0x50500001;
inline constexpr size_t MaxPathChars = 32767;

inline bool ValidPath(std::wstring_view path)
{
	if (path.size() < 3 || path.size() > MaxPathChars)
	{
		return false;
	}
	const bool drive = ((path[0] >= L'A' && path[0] <= L'Z') || (path[0] >= L'a' && path[0] <= L'z'))
			&& path[1] == L':' && path[2] == L'\\';
	if (!drive)
	{
		// 允许普通 UNC 共享路径，排除设备名和非文件系统地址。
		if (!path.starts_with(L"\\\\") || path[2] == L'.' || path[2] == L'\\')
		{
			return false;
		}
		const auto share = path.find(L'\\', 2);
		if (share == path.npos || share + 1 == path.size() || path[share + 1] == L'\\')
		{
			return false;
		}
	}
	for (size_t i = drive ? 2 : 0; i < path.size(); ++i)
	{
		if (path[i] < L' ' || wcschr(L"\"<>:/|?*", path[i]))
		{
			return false;
		}
	}
	return true;
}
