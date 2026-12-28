//! 本程序加进右键菜单的条目：主程序排好，经管道交给菜单进程，选中的编号再交回来。

use serde::{Deserialize, Serialize};
use windows::Win32::Graphics::Gdi::{BI_RGB, BITMAPINFO, BITMAPINFOHEADER, CreateDIBSection, DIB_RGB_COLORS, DeleteObject, HBITMAP};
use windows::Win32::UI::Shell::{GCS_VERBW, IContextMenu};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{HSTRING, PSTR, PWSTR, Result};

/// 系统菜单的命令用 1～0x7FFF，本程序的从这里起。
pub const OWN: u32 = 0x8000;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Entry {
	pub text: String,
	pub checked: bool,
	/// 打勾画成圆点，几项里选一项。
	pub radio: bool,
	pub disabled: bool,
	/// 默认的一条，用粗体。
	pub main: bool,
	/// 勾不勾由菜单进程弹出前去问开没开开机启动，主程序不为它加载任务计划程序的接口。
	pub startup: bool,
	/// 前面的颜色方块。
	pub swatch: Option<[u8; 3]>,
	pub kind: What,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub enum What {
	/// 分隔线。
	#[default]
	Line,
	/// 选中以后交回去的编号。
	Choice(u32),
	Open(Vec<Entry>),
}

impl Entry {
	/// 弹出之前填上还不知道的勾选状态。
	pub fn settle(entries: &mut [Self], startup: &dyn Fn() -> bool) {
		for entry in entries {
			if entry.startup {
				entry.checked = startup();
			}
			if let What::Open(inner) = &mut entry.kind {
				Self::settle(inner, startup);
			}
		}
	}

	/// 选中 `text` 时交回去的编号。自动测试用。
	pub fn find(entries: &[Self], text: &str) -> Option<u32> {
		entries.iter().find_map(|e| match &e.kind {
			What::Choice(number) if e.text == text && !e.disabled => Some(*number),
			What::Open(inner) => Self::find(inner, text),
			_ => None,
		})
	}
}

/// 菜单里用到的颜色方块，菜单关掉以后再删。
#[derive(Default)]
pub struct Swatches(Vec<HBITMAP>);

impl Drop for Swatches {
	fn drop(&mut self) {
		for &bitmap in &self.0 {
			let _ = unsafe { DeleteObject(bitmap.into()) };
		}
	}
}

/// 把条目加进菜单。系统菜单里插在「属性」前面，和它之间隔一条线，「属性」仍在最后；没有「属性」就加在末尾。
pub fn insert(popup: HMENU, system: Option<&IContextMenu>, entries: &[Entry], swatches: &mut Swatches) -> Result<()> {
	if entries.is_empty() {
		return Ok(());
	}
	let line = |at: u32| unsafe { InsertMenuW(popup, at, MF_BYPOSITION | MF_SEPARATOR, 0, None) };
	let count = unsafe { GetMenuItemCount(Some(popup)) }.max(0) as u32;
	let Some(mut at) = system.and_then(|menu| find_properties(popup, menu)) else {
		if count > 0 {
			line(count)?;
		}
		add(popup, entries, if count > 0 { count + 1 } else { 0 }, swatches)?;
		return Ok(());
	};
	if at > 0 && unsafe { GetMenuState(popup, at - 1, MF_BYPOSITION) } & MF_SEPARATOR.0 == 0 {
		line(at)?;
		at += 1;
	}
	line(add(popup, entries, at, swatches)?)
}

/// 从第 `at` 项起依次插入，返回插完以后的位置。
fn add(popup: HMENU, entries: &[Entry], mut at: u32, swatches: &mut Swatches) -> Result<u32> {
	for entry in entries {
		let when = |on: bool, state| if on { state } else { MENU_ITEM_STATE(0) };
		// 「&」在菜单里表示快捷键，要写两遍。
		let mut text: Vec<u16> = HSTRING::from(entry.text.replace('&', "&&")).to_vec();
		text.push(0);
		let mut info = MENUITEMINFOW {
			cbSize: size_of::<MENUITEMINFOW>() as u32,
			fMask: MIIM_FTYPE | MIIM_STATE | MIIM_STRING,
			fType: if entry.radio { MFT_RADIOCHECK } else { MFT_STRING },
			fState: when(entry.checked, MFS_CHECKED) | when(entry.disabled, MFS_DISABLED) | when(entry.main, MFS_DEFAULT),
			dwTypeData: PWSTR(text.as_mut_ptr()),
			..Default::default()
		};
		match &entry.kind {
			What::Line => (info.fMask, info.fType) = (MIIM_FTYPE, MFT_SEPARATOR),
			What::Choice(number) => {
				info.fMask |= MIIM_ID;
				info.wID = OWN + number;
			}
			What::Open(inner) => {
				info.fMask |= MIIM_SUBMENU;
				info.hSubMenu = unsafe { CreatePopupMenu()? };
				add(info.hSubMenu, inner, 0, swatches)?;
			}
		}
		if let Some(color) = entry.swatch {
			info.hbmpItem = swatch(color)?;
			info.fMask |= MIIM_BITMAP;
			swatches.0.push(info.hbmpItem);
		}
		unsafe { InsertMenuItemW(popup, at, true, &info)? };
		at += 1;
	}
	Ok(at)
}

/// 带一圈细边的颜色方块，大小和菜单里的小图标一样。
fn swatch(color: [u8; 3]) -> Result<HBITMAP> {
	let (width, height) = unsafe { (GetSystemMetrics(SM_CXSMICON), GetSystemMetrics(SM_CYSMICON)) };
	let info = BITMAPINFO {
		bmiHeader: BITMAPINFOHEADER { biSize: size_of::<BITMAPINFOHEADER>() as u32, biWidth: width, biHeight: -height, biPlanes: 1, biBitCount: 32, biCompression: BI_RGB.0, ..Default::default() },
		..Default::default()
	};
	let mut bits = std::ptr::null_mut();
	let bitmap = unsafe { CreateDIBSection(None, &info, DIB_RGB_COLORS, &mut bits, None, 0)? };
	let pixels = unsafe { std::slice::from_raw_parts_mut(bits.cast::<u32>(), (width * height) as usize) };
	let margin = width / 8;
	for (i, pixel) in pixels.iter_mut().enumerate() {
		let (x, y) = (i as i32 % width, i as i32 / width);
		let inset = (x - margin).min(y - margin).min(width - 1 - margin - x).min(height - 1 - margin - y);
		let [r, g, b] = if inset == 0 { [0x80; 3] } else { color };
		*pixel = if inset < 0 { 0 } else { u32::from_be_bytes([0xFF, r, g, b]) };
	}
	Ok(bitmap)
}

/// 一条命令的动词，没有就是空的。
pub fn verb(menu: &IContextMenu, command: u32) -> String {
	let mut name = [0u16; 256];
	// 有的扩展不认这个问法，取不到就按普通命令算。
	let read = unsafe { menu.GetCommandString(command as usize, GCS_VERBW, None, PSTR(name.as_mut_ptr().cast()), name.len() as u32) };
	// 填满了却没写结束符的不能当真，截断的动词可能变成另一条命令。
	let length = name.iter().position(|&c| c == 0).unwrap_or(0);
	read.map_or_else(|_| String::new(), |()| String::from_utf16_lossy(&name[..length]))
}

/// 「属性」是第几项。它一般在最后，从下往上找，不用挨个问别的扩展。
fn find_properties(popup: HMENU, menu: &IContextMenu) -> Option<u32> {
	let count = unsafe { GetMenuItemCount(Some(popup)) };
	(0..count).rev().map(|i| (i, unsafe { GetMenuItemID(popup, i) })).find(|&(_, id)| (1..OWN).contains(&id) && verb(menu, id - 1).eq_ignore_ascii_case("properties")).map(|(i, _)| i as u32)
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn entries_are_found_inside_submenus() {
		let choice = |text: &str, number| Entry { text: text.to_owned(), kind: What::Choice(number), ..Default::default() };
		let entries = [
			choice("外面", 0),
			Entry::default(),
			Entry { text: "子菜单".to_owned(), kind: What::Open(vec![choice("里面", 1), Entry { disabled: true, ..choice("不能选", 2) }]), ..Default::default() },
		];
		assert_eq!(["外面", "里面", "不能选", "子菜单"].map(|t| Entry::find(&entries, t)), [Some(0), Some(1), None, None]);
	}

	#[test]
	fn a_menu_keeps_the_order_and_the_state() {
		let choice = |text: &str, number| Entry { text: text.to_owned(), kind: What::Choice(number), ..Default::default() };
		let inner = vec![Entry { checked: true, radio: true, swatch: Some([1, 2, 3]), ..choice("A && B", 7) }];
		let entries = [choice("甲", 0), Entry::default(), Entry { text: "乙".to_owned(), kind: What::Open(inner), ..Default::default() }];
		let mut swatches = Swatches::default();
		unsafe {
			let popup = CreatePopupMenu().unwrap();
			insert(popup, None, &entries, &mut swatches).unwrap();
			assert_eq!(GetMenuItemCount(Some(popup)), 3);
			assert_eq!(GetMenuItemID(popup, 0), OWN);
			let sub = GetSubMenu(popup, 2);
			assert_eq!(GetMenuItemID(sub, 0), OWN + 7);
			assert_ne!(GetMenuState(sub, 0, MF_BYPOSITION) & MF_CHECKED.0, 0);
			DestroyMenu(popup).unwrap();
		}
		assert_eq!(swatches.0.len(), 1);
	}
}
