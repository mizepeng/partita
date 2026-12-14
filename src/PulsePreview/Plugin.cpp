#include "Protocol.h"
#include <pulse/workbench.h>
#include <new>
#include <string>

PULSE_PLUGIN_SDK_PREVIEW()

namespace
{
	HINSTANCE module;

	// Pulse 可以为多个宿主窗口分别激活插件，每个窗口使用自己会话的接口。
	struct Session
	{
		PulseWorkbenchV2 api{};
		HWND receiver{};
		std::wstring pendingName;
		ULONGLONG deadline{};
	};

	// Pulse 1.0.62 再次显示浮层时可能已激活却没有键盘焦点，空格和 Esc 会落空。
	// 只补本线程已激活、标题与本次文件匹配的独立浮层，不改变前台窗口或抢走子控件的焦点。
	void CheckFocus(Session& session) noexcept
	{
		if (GetTickCount64() < session.deadline)
		{
			const HWND active = GetActiveWindow();
			const HWND foreground = GetForegroundWindow();
			wchar_t name[512]{};
			wchar_t type[64]{};
			if (!active || (foreground && foreground != active) || GetWindowThreadProcessId(active, nullptr) != GetCurrentThreadId()
					|| !IsWindowVisible(active) || GetWindow(active, GW_OWNER)
					|| !GetClassNameW(active, type, ARRAYSIZE(type)) || wcscmp(type, L"Pulse.QuickPreview") != 0
					|| !GetWindowTextW(active, name, ARRAYSIZE(name)) || name != session.pendingName)
			{
				return;
			}
			if (!GetFocus())
			{
				SetFocus(active);
			}
		}
		KillTimer(session.receiver, 1);
		session.pendingName.clear();
	}

	bool Preview(Session& session, const COPYDATASTRUCT& data)
	{
		if (data.dwData != PreviewData || !data.lpData || data.cbData % sizeof(wchar_t) || data.cbData > MaxPathChars * sizeof(wchar_t))
		{
			return false;
		}
		const std::wstring_view path(static_cast<const wchar_t*>(data.lpData), data.cbData / sizeof(wchar_t));
		if (!ValidPath(path))
		{
			return false;
		}
		// SDK 按 UTF-8 字节数限制长度，不能截断中文路径。
		std::string utf8(32768, '\0');
		const int bytes = WideCharToMultiByte(CP_UTF8, WC_ERR_INVALID_CHARS, path.data(), static_cast<int>(path.size()),
				utf8.data(), static_cast<int>(utf8.size()), nullptr, nullptr);
		if (bytes <= 0)
		{
			return false;
		}
		POINT point{};
		GetCursorPos(&point);
		const PulseScreenRect origin{point.x, point.y, 1, 1};
		// 仅请求浮层，旧宿主不支持时绝不回退到定位或打开文件。
		const auto& api = session.api;
		std::wstring name(path.substr(path.find_last_of(L'\\') + 1));
		if (api.reveal_path_from_rect(api.context, {utf8.data(), static_cast<uint32_t>(bytes)}, PULSE_NAVIGATE_PREVIEW, &origin) != PULSE_OK)
		{
			return false;
		}
		// 文件元数据由宿主异步读取，只在请求后的短时间内检查。
		session.pendingName = std::move(name);
		session.deadline = GetTickCount64() + 1500;
		SetTimer(session.receiver, 1, 40, nullptr);
		return true;
	}

	LRESULT CALLBACK Receive(HWND hwnd, UINT message, WPARAM wp, LPARAM lp) noexcept
	{
		if (message == WM_NCCREATE)
		{
			SetWindowLongPtrW(hwnd, GWLP_USERDATA, reinterpret_cast<LONG_PTR>(reinterpret_cast<CREATESTRUCTW*>(lp)->lpCreateParams));
		}
		auto* session = reinterpret_cast<Session*>(GetWindowLongPtrW(hwnd, GWLP_USERDATA));
		if (message == WM_TIMER && wp == 1 && session)
		{
			CheckFocus(*session);
			return 0;
		}
		if (message == WM_COPYDATA)
		{
			try
			{
				return session && lp && Preview(*session, *reinterpret_cast<const COPYDATASTRUCT*>(lp)) ? TRUE : FALSE;
			}
			catch (...)
			{
				return FALSE;
			}
		}
		return DefWindowProcW(hwnd, message, wp, lp);
	}

	PulseStatus PULSE_CALL Activate(void* instance) noexcept
	{
		auto& session = *static_cast<Session*>(instance);
		if (session.receiver)
		{
			return PULSE_OK;
		}
		// 消息窗口在插件激活的宿主 UI 线程接收请求，符合 Workbench 的线程要求。
		WNDCLASSW wc{};
		wc.hInstance = module;
		wc.lpszClassName = ReceiverClass;
		wc.lpfnWndProc = Receive;
		if (!RegisterClassW(&wc) && GetLastError() != ERROR_CLASS_ALREADY_EXISTS)
		{
			return PULSE_ERROR_INITIALIZATION;
		}
		session.receiver = CreateWindowExW(0, ReceiverClass, L"", 0, 0, 0, 0, 0, HWND_MESSAGE, nullptr, module, &session);
		if (!session.receiver)
		{
			UnregisterClassW(ReceiverClass, module);
			return PULSE_ERROR_INITIALIZATION;
		}
		return PULSE_OK;
	}

	void PULSE_CALL Deactivate(void* instance) noexcept
	{
		auto& session = *static_cast<Session*>(instance);
		if (session.receiver)
		{
			KillTimer(session.receiver, 1);
			DestroyWindow(session.receiver);
			session.receiver = nullptr;
			// 还有同类窗口时，Windows 会保留注册，最后一个会话退出时再注销。
			UnregisterClassW(ReceiverClass, module);
		}
	}

	void PULSE_CALL Destroy(void* instance) noexcept
	{
		Deactivate(instance);
		delete static_cast<Session*>(instance);
	}
}

BOOL WINAPI DllMain(HINSTANCE handle, DWORD reason, LPVOID)
{
	if (reason == DLL_PROCESS_ATTACH)
	{
		module = handle;
	}
	return TRUE;
}

extern "C" __declspec(dllexport) PulseStatus PULSE_CALL PulsePluginEntryV1(const PulseHostV1* host, PulsePluginV1* plugin) noexcept
{
	if (!host || !plugin || host->size < sizeof(*host) || plugin->size < sizeof(*plugin) || !host->query_interface
			|| host->version != PULSE_ABI_VERSION_1 || plugin->version != PULSE_ABI_VERSION_1)
	{
		return PULSE_ERROR_ABI;
	}
	auto* session = new (std::nothrow) Session();
	if (!session)
	{
		return PULSE_ERROR_INITIALIZATION;
	}
	constexpr PulseStringView name{PULSE_WORKBENCH_INTERFACE_NAME, sizeof(PULSE_WORKBENCH_INTERFACE_NAME) - 1};
	auto& api = session->api;
	const auto status = host->query_interface(host->context, name, PULSE_WORKBENCH_VERSION_2, &api, sizeof(api));
	if (status != PULSE_OK || api.size < sizeof(api) || api.version != PULSE_WORKBENCH_VERSION_2 || !api.reveal_path_from_rect)
	{
		delete session;
		return PULSE_ERROR_UNAVAILABLE;
	}
	*plugin = {sizeof(*plugin), PULSE_ABI_VERSION_1, session, Activate, Deactivate, Destroy};
	return PULSE_OK;
}
