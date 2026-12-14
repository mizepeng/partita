#include "Protocol.h"
#include <shellapi.h>

// 供使用格律「自定义程序」的版本调用。只传路径，不启动 Pulse。
int WINAPI wWinMain(HINSTANCE, HINSTANCE, PWSTR, int)
{
	int count = 0;
	auto args = CommandLineToArgvW(GetCommandLineW(), &count);
	if (!args || count != 2 || !ValidPath(args[1]) || GetFileAttributesW(args[1]) == INVALID_FILE_ATTRIBUTES)
	{
		LocalFree(args);
		return ERROR_INVALID_PARAMETER;
	}
	HWND receiver = FindWindowExW(HWND_MESSAGE, nullptr, ReceiverClass, nullptr);
	DWORD pid = 0;
	if (!receiver || !GetWindowThreadProcessId(receiver, &pid))
	{
		LocalFree(args);
		return ERROR_NOT_READY;
	}
	HANDLE process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, FALSE, pid);
	wchar_t image[32768]{};
	DWORD length = ARRAYSIZE(image);
	const bool found = process && QueryFullProcessImageNameW(process, 0, image, &length)
			&& length >= 10 && _wcsicmp(image + length - 10, L"\\pulse.exe") == 0;
	if (process)
	{
		CloseHandle(process);
	}
	if (!found)
	{
		LocalFree(args);
		return ERROR_INVALID_HANDLE;
	}
	COPYDATASTRUCT data{PreviewData, static_cast<DWORD>(wcslen(args[1]) * sizeof(wchar_t)), args[1]};
	DWORD_PTR result = 0;
	AllowSetForegroundWindow(pid);
	const bool sent = SendMessageTimeoutW(receiver, WM_COPYDATA, 0, reinterpret_cast<LPARAM>(&data), SMTO_ABORTIFHUNG, 800, &result) != 0;
	LocalFree(args);
	return sent && result == TRUE ? ERROR_SUCCESS : ERROR_NOT_READY;
}
