//! 测试用的替身桌面：在隔离桌面里用系统自己的图标视图显示一个测试文件夹，窗口结构和资源管理器的桌面一样。
//!
//! 接管的代码在它上面跑，碰不到用户真正的桌面。只在隔离桌面上启动，只认带标记的测试文件夹。

use std::cell::RefCell;
use std::path::Path;

use windows::Win32::Foundation::{E_FAIL, E_NOTIMPL, HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::System::Com::Marshal::CoMarshalInterface;
use windows::Win32::System::Com::{IStream, MSHCTX_LOCAL, MSHLFLAGS_TABLESTRONG, STREAM_SEEK_CUR, STREAM_SEEK_SET};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Ole::{IOleWindow_Impl, OLEMENUGROUPWIDTHS};
use windows::Win32::UI::Controls::TBBUTTON;
use windows::Win32::UI::Shell::Common::ITEMIDLIST;
use windows::Win32::UI::Shell::{
	FOLDERSETTINGS, FVM_ICON, FWF_AUTOARRANGE, FWF_DESKTOP, FWF_NOCLIENTEDGE, FWF_NOSCROLL, FWF_SNAPTOGRID, IFolderView2, IShellBrowser, IShellBrowser_Impl, IShellFolder, IShellView,
	SHBindToObject, SHCreateMemStream, SHParseDisplayName,
};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{BOOL, Error, HSTRING, Interface, PCWSTR, Ref, Result, implement, w};

use super::host;
use crate::demo;

thread_local! {
	/// 正在显示的视图。容器对象要能跨线程，不能直接放在里面。
	static VIEW: RefCell<Option<IShellView>> = const { RefCell::new(None) };
}

/// 图标视图向它的容器要东西时走这里。多数用不到。
#[implement(IShellBrowser, Agile = false)]
struct Browser {
	/// 窗口句柄的数值。
	window: isize,
}

impl IOleWindow_Impl for Browser_Impl {
	fn GetWindow(&self) -> Result<HWND> {
		Ok(HWND(self.window as *mut _))
	}

	fn ContextSensitiveHelp(&self, _: BOOL) -> Result<()> {
		Err(E_NOTIMPL.into())
	}
}

impl IShellBrowser_Impl for Browser_Impl {
	fn InsertMenusSB(&self, _: HMENU, _: *mut OLEMENUGROUPWIDTHS) -> Result<()> {
		Err(E_NOTIMPL.into())
	}

	fn SetMenuSB(&self, _: HMENU, _: isize, _: HWND) -> Result<()> {
		Err(E_NOTIMPL.into())
	}

	fn RemoveMenusSB(&self, _: HMENU) -> Result<()> {
		Err(E_NOTIMPL.into())
	}

	fn SetStatusTextSB(&self, _: &PCWSTR) -> Result<()> {
		Err(E_NOTIMPL.into())
	}

	fn EnableModelessSB(&self, _: BOOL) -> Result<()> {
		Err(E_NOTIMPL.into())
	}

	fn TranslateAcceleratorSB(&self, _: *const MSG, _: u16) -> Result<()> {
		Err(E_NOTIMPL.into())
	}

	fn BrowseObject(&self, _: *const ITEMIDLIST, _: u32) -> Result<()> {
		Err(E_NOTIMPL.into())
	}

	fn GetViewStateStream(&self, _: u32) -> Result<IStream> {
		Err(E_NOTIMPL.into())
	}

	fn GetControlWindow(&self, _: u32) -> Result<HWND> {
		Err(E_NOTIMPL.into())
	}

	fn SendControlMsg(&self, _: u32, _: u32, _: WPARAM, _: LPARAM, _: *mut LRESULT) -> Result<()> {
		Err(E_NOTIMPL.into())
	}

	fn QueryActiveShellView(&self) -> Result<IShellView> {
		VIEW.with_borrow(Clone::clone).ok_or(E_FAIL.into())
	}

	fn OnViewWindowActive(&self, _: Ref<IShellView>) -> Result<()> {
		Ok(())
	}

	fn SetToolbarItems(&self, _: *const TBBUTTON, _: u32, _: u32) -> Result<()> {
		Err(E_NOTIMPL.into())
	}
}

unsafe extern "system" fn procedure(window: HWND, message: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
	if message == WM_DESTROY {
		unsafe { PostQuitMessage(0) };
	}
	unsafe { DefWindowProcW(window, message, wparam, lparam) }
}

/// 把视图打包写进文件，助手进程据此跨进程调用它。文件先写好再改名，对方不会读到一半。
fn hand_over(view: &IFolderView2, folder: &Path, bridge: &Path) -> Result<()> {
	unsafe {
		let stream = SHCreateMemStream(None).ok_or(Error::from(E_FAIL))?;
		CoMarshalInterface(&stream, &IFolderView2::IID, view, MSHCTX_LOCAL.0 as u32, None, MSHLFLAGS_TABLESTRONG.0 as u32)?;
		let mut length = 0;
		stream.Seek(0, STREAM_SEEK_CUR, Some(&mut length))?;
		stream.Seek(0, STREAM_SEEK_SET, None)?;
		let mut packed = vec![0u8; length as usize];
		stream.Read(packed.as_mut_ptr().cast(), packed.len() as u32, None).ok()?;
		let mut content = folder.to_string_lossy().into_owned().into_bytes();
		content.push(b'\n');
		content.append(&mut packed);
		let half = bridge.with_extension("half");
		std::fs::write(&half, content).and_then(|()| std::fs::rename(&half, bridge)).map_err(|error| Error::new(E_FAIL, error.to_string()))
	}
}

/// 显示 `folder` 并等到窗口被关掉。`arrange` 是开着自动排列。
pub fn serve(folder: &Path, bridge: &Path, arrange: bool) -> Result<()> {
	let refused = |why: &str| Err(Error::new(E_FAIL, why));
	if host::on_real_desktop() {
		return refused("替身桌面只能在隔离桌面上启动");
	}
	if !folder.parent().is_some_and(demo::is_demo) {
		return refused("只显示生成的测试文件夹");
	}
	std::thread::spawn(|| {
		// 什么也不会收到，读完就是检查的进程没了。
		let _ = std::io::copy(&mut std::io::stdin(), &mut std::io::sink());
		std::process::exit(0);
	});
	unsafe {
		let instance = GetModuleHandleW(None)?.into();
		let (width, height) = (GetSystemMetrics(SM_CXSCREEN), GetSystemMetrics(SM_CYSCREEN));
		let mut windows = Vec::new();
		// 任务栏在前：资源管理器也是先有它，找桌面时靠它核对进程。
		for (class, style, top) in [(w!("Shell_TrayWnd"), WS_EX_TOOLWINDOW | WS_EX_TOPMOST, height - 72), (w!("Progman"), WS_EX_TOOLWINDOW, 0)] {
			RegisterClassW(&WNDCLASSW { lpfnWndProc: Some(procedure), hInstance: instance, lpszClassName: class, ..Default::default() });
			windows.push(CreateWindowExW(style, class, w!("替身桌面"), WS_POPUP | WS_CLIPCHILDREN, 0, top, width, height - top, None, None, Some(instance), None)?);
		}
		let mut id = std::ptr::null_mut();
		SHParseDisplayName(&HSTRING::from(folder), None, &mut id, 0, None)?;
		let shell_folder: IShellFolder = SHBindToObject(None, id, None)?;
		let view: IShellView = shell_folder.CreateViewObject(windows[1])?;
		VIEW.set(Some(view.clone()));
		let browser: IShellBrowser = Browser { window: windows[1].0 as isize }.into();
		let mut flags = FWF_DESKTOP.0 | FWF_NOCLIENTEDGE.0 | FWF_NOSCROLL.0 | FWF_SNAPTOGRID.0;
		if arrange {
			flags |= FWF_AUTOARRANGE.0;
		}
		let settings = FOLDERSETTINGS { ViewMode: FVM_ICON.0 as u32, fFlags: flags as u32 };
		let area = RECT { left: 0, top: 0, right: width, bottom: height - 72 };
		view.CreateViewWindow(None::<&IShellView>, &settings, &browser, &area)?;
		// `SVUIA_ACTIVATE_NOFOCUS`
		view.UIActivate(1)?;
		let folder_view: IFolderView2 = view.cast()?;
		folder_view.SetViewModeAndIconSize(FVM_ICON, 48)?;
		let mask = (FWF_AUTOARRANGE.0 | FWF_SNAPTOGRID.0) as u32;
		folder_view.SetCurrentFolderFlags(mask, flags as u32 & mask)?;
		for window in windows.iter().rev() {
			let _ = ShowWindow(*window, SW_SHOWNA);
		}
		hand_over(&folder_view, folder, bridge)?;
		let mut message = MSG::default();
		while GetMessageW(&mut message, None, 0, 0).as_bool() {
			let _ = TranslateMessage(&message);
			DispatchMessageW(&message);
		}
		VIEW.take();
		let _ = view.DestroyViewWindow();
	}
	Ok(())
}
