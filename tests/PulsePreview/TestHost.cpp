#include "../../src/PulsePreview/Protocol.h"
#include <pulse/workbench.h>
#include <cstdio>
#include <bit>
#include <string>

// 只加载待测 DLL，用官方 SDK 的函数表模拟宿主。没有桌面窗口，也不注册 Pulse 的单实例入口。
namespace
{
	DWORD uiThread;
	int calls = 0;
	bool supported = false;

	PulseStatus PULSE_CALL Reveal(void*, PulseStringView path, uint32_t mode, const PulseScreenRect* origin)
	{
		if (mode != PULSE_NAVIGATE_PREVIEW || !origin || GetCurrentThreadId() != uiThread)
		{
			return PULSE_ERROR_ARGUMENT;
		}
		++calls;
		if (!supported)
		{
			return PULSE_ERROR_UNAVAILABLE;
		}
		std::fwrite(path.data, 1, path.length, stdout);
		std::putchar('\n');
		std::fflush(stdout);
		// 首次有效请求故意晚返回，让格律在此期间连续切换选区。
		if (calls == 2)
		{
			Sleep(350);
		}
		if (calls == 4)
		{
			PostQuitMessage(0);
		}
		return PULSE_OK;
	}

	PulseStatus PULSE_CALL Query(void*, PulseStringView name, uint32_t version, void* out, uint32_t size)
	{
		if (std::string_view(name.data, name.length) != PULSE_WORKBENCH_INTERFACE_NAME || version != 2 || size != sizeof(PulseWorkbenchV2))
		{
			return PULSE_ERROR_ARGUMENT;
		}
		auto& api = *static_cast<PulseWorkbenchV2*>(out);
		api.size = size;
		api.version = version;
		api.reveal_path_from_rect = Reveal;
		return PULSE_OK;
	}

	HWND Receiver()
	{
		return FindWindowExW(HWND_MESSAGE, nullptr, ReceiverClass, nullptr);
	}
}

int wmain(int argc, wchar_t** argv)
{
	if (argc != 2 || Receiver())
	{
		return 1;
	}
	uiThread = GetCurrentThreadId();
	HMODULE dll = LoadLibraryW(argv[1]);
	if (!dll)
	{
		return 2;
	}
	const auto sdk = std::bit_cast<PulsePluginSdkPreviewFn>(GetProcAddress(dll, "PulsePluginSdkPreview"));
	const auto entry = std::bit_cast<PulsePluginEntryV1Fn>(GetProcAddress(dll, "PulsePluginEntryV1"));
	if (!sdk || sdk() != PULSE_SDK_PREVIEW || !entry)
	{
		return 3;
	}
	PulseHostV1 host{sizeof(host), 1, nullptr, Query};
	PulsePluginV1 plugin{sizeof(plugin), 1};
	if (entry(&host, &plugin) || plugin.activate(plugin.instance) || !Receiver())
	{
		return 4;
	}
	const auto send = [](std::wstring path, ULONG_PTR tag = PreviewData) {
		COPYDATASTRUCT data{tag, static_cast<DWORD>(path.size() * sizeof(wchar_t)), path.data()};
		return SendMessageW(Receiver(), WM_COPYDATA, 0, reinterpret_cast<LPARAM>(&data));
	};
	if (send(L"relative.txt") || send(L"::virtual") || send(L"C:\\file", 0) || send(L"\\\\.\\device")
			|| send(std::wstring(L"C:\\a\0b", 6)) || send(L"C:\\" + std::wstring(12000, L'测')) || calls != 0)
	{
		return 5;
	}
	if (send(L"C:\\unavailable.txt") || calls != 1)
	{
		return 6;
	}
	plugin.deactivate(plugin.instance);
	if (Receiver() || plugin.activate(plugin.instance))
	{
		return 7;
	}
	supported = true;
	std::puts("ready");
	std::fflush(stdout);
	MSG message{};
	if (!SetTimer(nullptr, 1, 12000, nullptr))
	{
		return 8;
	}
	while (GetMessageW(&message, nullptr, 0, 0) > 0 && (message.hwnd || message.message != WM_TIMER))
	{
		DispatchMessageW(&message);
	}
	plugin.deactivate(plugin.instance);
	plugin.destroy(plugin.instance);
	FreeLibrary(dll);
	return calls == 4 && !Receiver() ? 0 : 8;
}
