//! 跨进程读写资源管理器的桌面图标视图。
//!
//! 图标的排列、顺序、位置、间距和大小都以它为准，用户在桌面右键「查看」「排序方式」里的改动也就自然跟着变。
//! 资源管理器没有反应时这里的调用会一直等，所以只在桌面助手进程里用。

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use windows::Win32::Foundation::{E_FAIL, HWND, POINT, RPC_E_DISCONNECTED};
use windows::Win32::Graphics::Gdi::{MONITOR_DEFAULTTOPRIMARY, MonitorFromPoint};
use windows::Win32::System::Com::Marshal::CoUnmarshalInterface;
use windows::Win32::System::Com::{CLSCTX_LOCAL_SERVER, CoCreateInstance, CoTaskMemFree, IServiceProvider, STREAM_SEEK_SET};
use windows::Win32::System::SystemServices::{SFGAO_CANDELETE, SFGAO_CANRENAME, SFGAO_FILESYSTEM, SFGAO_FOLDER, SFGAO_HIDDEN, SFGAO_STREAM};
use windows::Win32::System::Variant::VARIANT;
use windows::Win32::UI::HiDpi::{GetDpiForMonitor, GetDpiForWindow, MDT_EFFECTIVE_DPI};
use windows::Win32::UI::Shell::Common::{ITEMIDLIST, STRRET};
use windows::Win32::UI::Shell::{
	FOLDERID_Desktop, FOLDERID_PublicDesktop, GIL_FORSHELL, IExtractIconW, IFolderView2, IShellBrowser, ILIsEqual, IShellFolder, IShellItem, IShellItemArray, IShellView, IShellWindows, KF_FLAG_DEFAULT, SHBindToObject,
	SHCONTF_FOLDERS, SHCONTF_INCLUDEHIDDEN, SHCONTF_INCLUDESUPERHIDDEN, SHCONTF_NONFOLDERS, SHCreateMemStream, SHCreateShellItemArray, SHGDN_FORPARSING, SHGDN_NORMAL, SHGDNF, SHGetDesktopFolder, SHGetIDListFromObject, SHGetKnownFolderPath, SHParseDisplayName, SID_STopLevelBrowser, SIGDN_DESKTOPABSOLUTEPARSING, SIGDN_NORMALDISPLAY, SVGIO_ALLVIEW, SVSI_DESELECTOTHERS,
	SVSI_NOTAKEFOCUS, SVSI_POSITIONITEM, SWC_DESKTOP, SWFO_NEEDDISPATCH, ShellWindows, StrRetToStrW,
};
use windows::core::{Error, GUID, HSTRING, Interface, PWSTR, Result};

use super::host::{self, Desktop};
use super::layout::{Entry, Snapshot};
use crate::disk::{self, Disks};
use crate::model::Point;
use crate::text::{fold, same};

/// 从哪里取得桌面视图。
#[derive(Clone, Debug, PartialEq)]
pub enum Source {
	Explorer,
	/// 隔离桌面里的替身，见 [`super::stand_in`]。
	StandIn(PathBuf),
}

/// 一个项目的标识，用完自动释放。
struct Id(*mut ITEMIDLIST);

impl Drop for Id {
	fn drop(&mut self) {
		unsafe { CoTaskMemFree(Some(self.0.cast_const().cast())) };
	}
}

impl Id {
	fn get(&self) -> *const ITEMIDLIST {
		self.0
	}
}

pub struct View {
	/// 桌面上的磁盘图标。换了视图就全部重新认。
	disks: RefCell<Disks>,
	view: IFolderView2,
	folder: IShellFolder,
	/// 真正的桌面文件夹：用户自己的和公用的。
	places: Vec<PathBuf>,
	pub desktop: Desktop,
}

/// 交出系统分配的字符串。
pub fn take(text: PWSTR) -> String {
	let result = unsafe { String::from_utf16_lossy(text.as_wide()) };
	unsafe { CoTaskMemFree(Some(text.0.cast_const().cast())) };
	result
}

fn known_folder(id: &GUID) -> Option<PathBuf> {
	unsafe { SHGetKnownFolderPath(id, KF_FLAG_DEFAULT, None) }.ok().map(|path| take(path).into())
}

/// 用户桌面和公用桌面。每次都重新问，它们可能被 OneDrive 等搬到别处。
pub fn desktop_folders() -> Vec<PathBuf> {
	[&FOLDERID_Desktop, &FOLDERID_PublicDesktop].into_iter().filter_map(known_folder).collect()
}

fn name_in(folder: &IShellFolder, id: &Id, kind: SHGDNF) -> Option<String> {
	let (mut name, mut text) = (STRRET::default(), PWSTR::null());
	unsafe {
		folder.GetDisplayNameOf(id.get(), kind, &mut name).ok()?;
		StrRetToStrW(&mut name, Some(id.get()), &mut text).ok()?;
	}
	Some(take(text))
}

/// 不在同一个文件夹里的桌面项目：用户桌面、公用桌面的文件和系统图标一起选中时。
///
/// 它们在磁盘上分属不同的文件夹，右键菜单要求在同一个文件夹里，所以都从桌面这个总的文件夹里取。
/// 在同一个文件夹里，或者有的不在桌面上时为空，照平常的办法取。
pub fn across_desktops(paths: &[PathBuf]) -> Option<IShellItemArray> {
	let parent = |path: &PathBuf| path.parent().map(|p| fold(&p.to_string_lossy()));
	if paths.iter().all(|p| parent(p) == parent(&paths[0])) || !host::on_real_desktop() {
		return None;
	}
	pick(&unsafe { SHGetDesktopFolder() }.ok()?, paths).ok()?
}

/// 从一个文件夹里挑出这些项目，次序不变。有一个找不到就为空。
fn pick(folder: &IShellFolder, paths: &[PathBuf]) -> Result<Option<IShellItemArray>> {
	let wanted: HashMap<String, usize> = paths.iter().enumerate().map(|(i, path)| (fold(&path.to_string_lossy()), i)).collect();
	let mut found: Vec<Option<Id>> = paths.iter().map(|_| None).collect();
	unsafe {
		let mut list = None;
		let kinds = SHCONTF_FOLDERS.0 | SHCONTF_NONFOLDERS.0 | SHCONTF_INCLUDEHIDDEN.0 | SHCONTF_INCLUDESUPERHIDDEN.0;
		folder.EnumObjects(HWND::default(), kinds as u32, &mut list).ok()?;
		let Some(list) = list else {
			return Ok(None);
		};
		let (mut next, mut count) = ([std::ptr::null_mut()], 0);
		while list.Next(&mut next, Some(&mut count)).is_ok() && count == 1 {
			let id = Id(next[0]);
			if let Some(&index) = name_in(folder, &id, SHGDN_FORPARSING).and_then(|key| wanted.get(&fold(&key))) {
				found[index] = Some(id);
			}
			count = 0;
		}
		let Some(found) = found.into_iter().collect::<Option<Vec<Id>>>() else {
			return Ok(None);
		};
		let ids: Vec<*const ITEMIDLIST> = found.iter().map(Id::get).collect();
		SHCreateShellItemArray(None, folder, Some(&ids)).map(Some)
	}
}

pub fn explorer_view() -> Result<IShellView> {
	unsafe {
		let windows: IShellWindows = CoCreateInstance(&ShellWindows, None, CLSCTX_LOCAL_SERVER)?;
		// `CSIDL_DESKTOP`
		let (place, root) = (VARIANT::from(0i32), VARIANT::default());
		let mut window = 0;
		let found = windows.FindWindowSW(&place, &root, SWC_DESKTOP, &mut window, SWFO_NEEDDISPATCH)?;
		found.cast::<IServiceProvider>()?.QueryService::<IShellBrowser>(&SID_STopLevelBrowser)?.QueryActiveShellView()
	}
}

/// 替身交出来的视图：第一行是文件夹，其余是打包好的接口。
fn stand_in_view(bridge: &Path) -> Result<(IFolderView2, IShellFolder, PathBuf)> {
	let content = std::fs::read(bridge).map_err(|_| Error::from(E_FAIL))?;
	let end = content.iter().position(|&b| b == b'\n').ok_or(Error::from(E_FAIL))?;
	let folder = PathBuf::from(String::from_utf8_lossy(&content[..end]).into_owned());
	unsafe {
		let stream = SHCreateMemStream(Some(&content[end + 1..])).ok_or(Error::from(E_FAIL))?;
		stream.Seek(0, STREAM_SEEK_SET, None)?;
		let view = CoUnmarshalInterface(&stream)?;
		let mut id = std::ptr::null_mut();
		SHParseDisplayName(&HSTRING::from(folder.as_path()), None, &mut id, 0, None)?;
		let id = Id(id);
		Ok((view, SHBindToObject(None, id.get(), None)?, folder))
	}
}

impl View {
	/// 每次都核对拿到的视图就是屏幕上那个桌面的，不是就不用。
	pub fn open(source: &Source, desktop: Desktop) -> Result<Self> {
		let (view, folder, places) = match source {
			Source::Explorer => {
				// 这个查询不分桌面，在隔离桌面上会拿到用户真正的桌面。
				if !host::on_real_desktop() {
					return Err(Error::new(E_FAIL, "隔离桌面上不读取真实桌面"));
				}
				(explorer_view()?.cast()?, unsafe { SHGetDesktopFolder()? }, desktop_folders())
			}
			Source::StandIn(bridge) => {
				let (view, folder, place) = stand_in_view(bridge)?;
				(view, folder, vec![place])
			}
		};
		if unsafe { view.cast::<IShellView>()?.GetWindow()? } != desktop.view {
			return Err(Error::new(RPC_E_DISCONNECTED, "取到的视图不是现在的桌面"));
		}
		Ok(Self { disks: RefCell::default(), view, folder, places, desktop })
	}

	fn name(&self, id: &Id, kind: SHGDNF) -> Option<String> {
		name_in(&self.folder, id, kind)
	}

	/// 一个项目的标识。磁盘图标只有资源管理器认得，本进程里取不到，或者只取得到盘符，要向它的视图问。
	///
	/// `index` 是第几个，只用来找到同一个项目，要核对过才算。
	fn key(&self, index: i32, id: &Id) -> Option<String> {
		let key = self.name(id, SHGDN_FORPARSING).filter(|key| !key.is_empty());
		let root = |key: &String| matches!(key.as_bytes(), [letter, b':', b'\\'] if letter.is_ascii_alphabetic());
		if key.as_ref().is_some_and(|key| !root(key)) {
			return key;
		}
		let by_view = || {
			let folder: IShellFolder = unsafe { self.view.GetFolder() }.ok()?;
			name_in(&folder, id, SHGDN_FORPARSING).filter(|key| disk::letter(key).is_some())
		};
		let by_index = || {
			let item: IShellItem = unsafe { self.view.GetItem(index) }.ok()?;
			let parsing = take(unsafe { item.GetDisplayName(SIGDN_DESKTOPABSOLUTEPARSING) }.ok()?);
			let other = Id(unsafe { SHGetIDListFromObject(&item) }.ok()?);
			(disk::letter(&parsing).is_some() && unsafe { ILIsEqual(id.get(), other.get()) }.as_bool()).then_some(parsing)
		};
		let Some(found) = by_view().or_else(by_index) else {
			return key;
		};
		// 盘符对不上就不知道是什么，不要它。
		let letter = key.as_ref().and_then(|key| key.chars().next()).map(|c| c.to_ascii_uppercase());
		(letter.is_none() || letter == disk::letter(&found)).then_some(found)
	}

	/// 资源管理器给第 `index` 个项目写的名称。插拔设备时次序可能刚变，标识对得上才用。
	fn shown(&self, index: i32, key: &str) -> Option<String> {
		let item: IShellItem = unsafe { self.view.GetItem(index) }.ok()?;
		let name = |kind| unsafe { item.GetDisplayName(kind) }.ok().map(take);
		name(SIGDN_DESKTOPABSOLUTEPARSING).filter(|parsing| same(parsing, key))?;
		name(SIGDN_NORMALDISPLAY)
	}

	/// 全部项目：第几个、标识和名称。
	fn keys(&self) -> Result<impl Iterator<Item = (i32, Id, String)>> {
		Ok((0..self.count()?).filter_map(|i| {
			let id = self.id(i)?;
			let key = self.key(i, &id)?;
			Some((i, id, key))
		}))
	}

	fn count(&self) -> Result<i32> {
		unsafe { self.view.ItemCount(SVGIO_ALLVIEW) }
	}

	fn id(&self, index: i32) -> Option<Id> {
		unsafe { self.view.Item(index) }.ok().filter(|id| !id.is_null()).map(Id)
	}

	/// 真正放在桌面文件夹里的才按文件处理。用户文件夹、OneDrive 这类系统图标的解析名也是完整路径，
	/// 按文件去删除或移动会动到真实的文件夹。
	fn is_on_desktop(&self, key: &str) -> bool {
		Path::new(key).parent().is_some_and(|parent| self.places.iter().any(|place| same(&place.to_string_lossy(), &parent.to_string_lossy())))
	}

	/// 系统图标现在用的是哪张图，例如回收站空和满时不一样。
	fn icon_of(&self, id: &Id) -> Option<String> {
		let mut place = [0u16; 260];
		let (mut index, mut flags) = (0, 0);
		unsafe {
			let extract: IExtractIconW = self.folder.GetUIObjectOf(Default::default(), &[id.get()], None).ok()?;
			extract.GetIconLocation(GIL_FORSHELL, &mut place, &mut index, &mut flags).ok()?;
		}
		let end = place.iter().position(|&c| c == 0).unwrap_or(place.len());
		Some(format!("{},{index}", String::from_utf16_lossy(&place[..end])))
	}

	pub fn read(&self) -> Result<Snapshot> {
		let (mut spacing, mut mode, mut icon_size) = (POINT::default(), Default::default(), 0);
		let auto_arrange = unsafe {
			self.view.GetSpacing(&mut spacing)?;
			let _ = self.view.GetViewModeAndIconSize(&mut mode, &mut icon_size);
			// 没开时返回 `S_FALSE`，绑定会把它当成功，要直接看返回码。
			(Interface::vtable(&self.view).base__.GetAutoArrange)(self.view.as_raw()).0 == 0
		};
		let mut items = Vec::new();
		let (mut letters, mut seen) = (HashSet::new(), HashSet::new());
		for (index, id, key) in self.keys()? {
			// 视图里偶尔同一个项目列了两遍，只要第一个。
			if !seen.insert(fold(&key)) {
				continue;
			}
			let at = unsafe { self.view.GetItemPosition(id.get()) }.unwrap_or_default();
			if let Some(letter) = disk::letter(&key) {
				if letters.insert(letter) {
					let disk = self.disks.borrow_mut().bind(letter, disk::read_volume(letter));
					let shown = self.shown(index, &key).or_else(|| self.name(&id, SHGDN_NORMAL));
					let (name, icon, at) = (disk.name(shown.as_deref()), Some(disk.version()), Point { x: at.x, y: at.y });
					items.push(Entry { key, name, file: false, folder: true, at, icon, can_rename: false, can_delete: false, hidden: false, disk: Some(disk) });
				}
				continue;
			}
			let mut attributes = SFGAO_FILESYSTEM.0 | SFGAO_FOLDER.0 | SFGAO_STREAM.0 | SFGAO_CANRENAME.0 | SFGAO_CANDELETE.0 | SFGAO_HIDDEN.0;
			if unsafe { self.folder.GetAttributesOf(&[id.get()], &mut attributes) }.is_err() && key.starts_with("::") {
				// 没查到时留下的是要问的那几项，不能当成允许删除或者改名。
				attributes = 0;
			}
			let has = |flag: u32| attributes & flag != 0;
			let file = has(SFGAO_FILESYSTEM.0) && self.is_on_desktop(&key);
			items.push(Entry {
				name: self.name(&id, SHGDN_NORMAL).unwrap_or_else(|| key.clone()),
				icon: if file { None } else { self.icon_of(&id) },
				key,
				file,
				// 压缩包也自称文件夹，同时又是文件流，按文件处理。
				folder: has(SFGAO_FOLDER.0) && !has(SFGAO_STREAM.0),
				at: Point { x: at.x, y: at.y },
				can_rename: has(SFGAO_CANRENAME.0),
				can_delete: has(SFGAO_CANDELETE.0),
				hidden: has(SFGAO_HIDDEN.0),
				disk: None,
			});
		}
		self.disks.borrow_mut().keep(|letter| letters.contains(&letter));
		let icon_size = if icon_size > 0 { icon_size } else { 48 };
		let mut snapshot = Snapshot { auto_arrange, spacing: Point { x: spacing.x, y: spacing.y }, icon_size, list: self.desktop.bounds(), items };
		let (mut dpi, mut same) = (0, 0);
		let list_dpi = unsafe {
			let _ = GetDpiForMonitor(MonitorFromPoint(POINT::default(), MONITOR_DEFAULTTOPRIMARY), MDT_EFFECTIVE_DPI, &mut dpi, &mut same);
			GetDpiForWindow(self.desktop.list)
		};
		snapshot.correct_spacing(list_dpi, dpi);
		Ok(snapshot)
	}

	/// 只改位置，不选中，不抢焦点。返回找到了几个，缺了哪个就一个都不挪，免得只挪了一部分。
	pub fn place(&self, keys: &[String], points: &[Point]) -> Result<usize> {
		let wanted: HashMap<String, usize> = keys.iter().enumerate().map(|(i, key)| (fold(key), i)).collect();
		let mut found: Vec<(usize, Id)> = Vec::new();
		let mut seen = HashSet::new();
		for (_, id, key) in self.keys()? {
			if let Some(&index) = wanted.get(&fold(&key))
				&& points.len() > index
				&& seen.insert(index)
			{
				found.push((index, id));
			}
		}
		// 先后顺序有讲究：先摆的把格子让出来，后摆的才不会被挤开。
		found.sort_by_key(|(index, _)| *index);
		if !found.is_empty() && found.len() == wanted.len() {
			let ids: Vec<*const ITEMIDLIST> = found.iter().map(|(_, id)| id.get()).collect();
			let points: Vec<POINT> = found.iter().map(|(i, _)| POINT { x: points[*i].x, y: points[*i].y }).collect();
			unsafe { self.view.SelectAndPositionItems(ids.len() as u32, ids.as_ptr(), Some(points.as_ptr()), (SVSI_POSITIONITEM.0 | SVSI_NOTAKEFOCUS.0) as u32)? };
		}
		Ok(found.len())
	}

	/// 取消隐藏列表里的选择，免得有按键漏过去作用在看不见的图标上。
	pub fn clear_selection(&self) -> Result<()> {
		if self.count()? > 0 {
			// 不带「选中」，对第 0 项本身也是取消。
			unsafe { self.view.SelectItem(0, (SVSI_DESELECTOTHERS.0 | SVSI_NOTAKEFOCUS.0) as u32)? };
		}
		Ok(())
	}

	/// 对一个图标做 `SVSI_…` 里的动作，只给测试用。
	pub fn select(&self, key: &str, action: u32) -> Result<()> {
		let index = self.keys()?.find(|(_, _, name)| same(name, key)).map(|found| found.0);
		unsafe { self.view.SelectItem(index.ok_or(Error::from(E_FAIL))?, action) }
	}

	/// 现在有焦点的项目，也就是刚新建、正要改名的那个。
	pub fn focused(&self) -> Option<String> {
		let index = unsafe { self.view.GetFocusedItem() }.ok().filter(|&i| i >= 0)?;
		self.key(index, &self.id(index)?)
	}

	/// 让资源管理器重新列一遍桌面。
	pub fn refresh(&self) -> Result<()> {
		unsafe { self.view.cast::<IShellView>()?.Refresh() }
	}
}

#[cfg(test)]
mod tests {
	use super::*;
	use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx};
	use windows::Win32::UI::Shell::{BHID_SFUIObject, IContextMenu, SIGDN_FILESYSPATH};

	#[test]
	fn picks_items_from_one_folder() {
		let root = std::env::temp_dir().join(format!("partita-rust-pick-{}", std::process::id()));
		std::fs::create_dir_all(root.join("里面")).unwrap();
		for name in ["甲.txt", "乙.txt"] {
			std::fs::write(root.join(name), name).unwrap();
		}
		let wanted = [root.join("乙.txt"), root.join("里面")];
		let (names, menu, missing) = unsafe {
			let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
			let mut id = std::ptr::null_mut();
			SHParseDisplayName(&HSTRING::from(root.as_path()), None, &mut id, 0, None).unwrap();
			let folder: IShellFolder = SHBindToObject(None, Id(id).get(), None).unwrap();
			let found = pick(&folder, &wanted).unwrap().unwrap();
			let names: Vec<String> = (0..found.GetCount().unwrap()).map(|i| take(found.GetItemAt(i).unwrap().GetDisplayName(SIGDN_FILESYSPATH).unwrap())).collect();
			(names, found.BindToHandler::<_, IContextMenu>(None, &BHID_SFUIObject).is_ok(), pick(&folder, &[root.join("没有.txt")]).unwrap().is_none())
		};
		std::fs::remove_dir_all(&root).unwrap();
		// 临时文件夹可能写成短名称，只比最后一段。
		assert_eq!(names.iter().map(|n| n.rsplit('\\').next().unwrap()).collect::<Vec<_>>(), ["乙.txt", "里面"]);
		assert!(menu && missing);
	}
}
