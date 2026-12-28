//! 文件夹空白处的系统右键菜单，和在资源管理器里点空白处一样。只在菜单进程里用。

use std::path::{Path, PathBuf};

use windows::Win32::Foundation::{E_NOINTERFACE, E_NOTIMPL, E_POINTER, HWND, POINT};
use windows::Win32::System::Com::{IServiceProvider, IServiceProvider_Impl};
use windows::Win32::System::Ole::IObjectWithSite;
use windows::Win32::UI::Shell::Common::ITEMIDLIST;
use windows::Win32::UI::Shell::{
	BHID_SFObject, IContextMenu, IFolderView, IFolderView_Impl, IShellFolder, IShellItem, IShellItemArray, SHCreateItemFromParsingName, SHCreateShellItemArrayFromShellItem, SVGIO_BACKGROUND, SVGIO_SELECTION,
	SVGIO_TYPE_MASK, _SVGIO,
};
use windows::core::{GUID, HSTRING, IUnknown, IUnknownImpl, Interface, Result, implement};

/// 文件夹自己给出的背景菜单，`owner` 是菜单的主人。
///
/// 「授予访问权限」、PowerToys 的「新建+」这些扩展从站点取当前文件夹，没有站点时子菜单是空的。
pub fn menu(owner: HWND, folder: &Path) -> Result<IContextMenu> {
	unsafe {
		let shell: IShellFolder = item(folder)?.BindToHandler(None, &BHID_SFObject)?;
		let menu: IContextMenu = shell.CreateViewObject(owner)?;
		menu.cast::<IObjectWithSite>()?.SetSite(&site(folder))?;
		Ok(menu)
	}
}

/// 菜单用完以后撤掉站点，免得扩展一直引用着它。
pub fn release(menu: &IContextMenu) {
	if let Ok(menu) = menu.cast::<IObjectWithSite>() {
		let _ = unsafe { menu.SetSite(None::<&IUnknown>) };
	}
}

pub fn item(folder: &Path) -> Result<IShellItem> {
	unsafe { SHCreateItemFromParsingName(&HSTRING::from(folder.as_os_str()), None) }
}

/// 当前文件夹是 `folder` 的站点。
pub fn site(folder: &Path) -> IServiceProvider {
	Site(folder.to_owned()).into()
}

/// 代替资源管理器的文件夹视图，告诉扩展当前是哪个文件夹。只做扩展真正会问的几样。
#[implement(IServiceProvider, IFolderView)]
struct Site(PathBuf);

/// 把接口交给调用方要的那一种。
fn hand_over(from: &impl Interface, wanted: *const GUID, to: *mut *mut core::ffi::c_void) -> Result<()> {
	unsafe { from.query(wanted, to) }.ok()
}

impl IServiceProvider_Impl for Site_Impl {
	fn QueryService(&self, _: *const GUID, wanted: *const GUID, to: *mut *mut core::ffi::c_void) -> Result<()> {
		if wanted.is_null() || to.is_null() {
			return Err(E_POINTER.into());
		}
		unsafe { *to = std::ptr::null_mut() };
		if unsafe { *wanted } != IFolderView::IID {
			return Err(E_NOINTERFACE.into());
		}
		hand_over(&self.to_interface::<IFolderView>(), wanted, to)
	}
}

fn unsupported<T>() -> Result<T> {
	Err(E_NOTIMPL.into())
}

const fn about_folder(flags: _SVGIO) -> bool {
	let kind = flags.0 & SVGIO_TYPE_MASK.0;
	kind == SVGIO_BACKGROUND.0 || kind == SVGIO_SELECTION.0
}

impl IFolderView_Impl for Site_Impl {
	fn GetFolder(&self, wanted: *const GUID, to: *mut *mut core::ffi::c_void) -> Result<()> {
		let item = item(&self.0)?;
		// 要 IShellItem 一类的直接给，要 IShellFolder 一类的从它绑定。
		hand_over(&item, wanted, to).or_else(|_| {
			let folder: IShellFolder = unsafe { item.BindToHandler(None, &BHID_SFObject)? };
			hand_over(&folder, wanted, to)
		})
	}

	/// 空白处没有选中项，就拿文件夹自己当对象。给空的话「授予访问权限」会清空它的子菜单。
	fn Items(&self, flags: &_SVGIO, wanted: *const GUID, to: *mut *mut core::ffi::c_void) -> Result<()> {
		if !about_folder(*flags) {
			return unsupported();
		}
		let items: IShellItemArray = unsafe { SHCreateShellItemArrayFromShellItem(&item(&self.0)?)? };
		hand_over(&items, wanted, to)
	}

	fn ItemCount(&self, flags: &_SVGIO) -> Result<i32> {
		if about_folder(*flags) { Ok(1) } else { unsupported() }
	}

	fn GetCurrentViewMode(&self) -> Result<u32> {
		unsupported()
	}

	fn SetCurrentViewMode(&self, _: u32) -> Result<()> {
		unsupported()
	}

	fn Item(&self, _: i32) -> Result<*mut ITEMIDLIST> {
		unsupported()
	}

	fn GetSelectionMarkedItem(&self) -> Result<i32> {
		unsupported()
	}

	fn GetFocusedItem(&self) -> Result<i32> {
		unsupported()
	}

	fn GetItemPosition(&self, _: *const ITEMIDLIST) -> Result<POINT> {
		unsupported()
	}

	fn GetSpacing(&self, _: *mut POINT) -> Result<()> {
		unsupported()
	}

	fn GetDefaultSpacing(&self) -> Result<POINT> {
		unsupported()
	}

	fn GetAutoArrange(&self) -> Result<()> {
		unsupported()
	}

	fn SelectItem(&self, _: i32, _: u32) -> Result<()> {
		unsupported()
	}

	fn SelectAndPositionItems(&self, _: u32, _: *const *const ITEMIDLIST, _: *const POINT, _: u32) -> Result<()> {
		unsupported()
	}
}
