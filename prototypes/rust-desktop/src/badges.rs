//! 叠在图标上的角标：快捷方式箭头、共享、同步状态、管理员盾牌。除了 [`Looks`] 和 [`Stale`]，都只在辅助进程里用。
//!
//! 默认跟随系统，资源管理器显示哪个就显示哪个。系统只给前十几个处理程序分配位置，排在后面的不显示，
//! 所以用户也可以自定义顺序：按列表逐个问，取第一个认领的。

use std::cell::OnceCell;
use std::collections::{HashMap, HashSet};
use std::os::windows::fs::MetadataExt;
use std::path::Path;
use std::rc::Rc;

use serde::{Deserialize, Serialize};
use windows::Win32::Foundation::{ERROR_SUCCESS, HWND, S_OK};
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CLSIDFromString, CoCreateInstance, CoTaskMemFree};
use windows::Win32::System::Environment::ExpandEnvironmentStringsW;
use windows::Win32::System::Registry::{HKEY, HKEY_LOCAL_MACHINE, KEY_READ, RRF_RT_REG_SZ, RegCloseKey, RegEnumKeyExW, RegGetValueW, RegOpenKeyExW};
use windows::Win32::System::SystemServices::{SFGAO_LINK, SFGAO_SHARE};
use windows::Win32::UI::Controls::{IImageList, ILD_TRANSPARENT};
use windows::Win32::UI::Shell::Common::ITEMIDLIST;
use windows::Win32::UI::Shell::{
	GIL_CHECKSHIELD, GIL_FORSHELL, GIL_SHIELD, IDO_SHGIOI_LINK, IDO_SHGIOI_SHARE, IExtractIconW, ISIOI_ICONFILE, ISIOI_ICONINDEX, IShellFolder, IShellIconOverlay,
	IShellIconOverlayIdentifier, IShellItem, SHBindToParent, SHDefExtractIconW, SHGSI_ICONLOCATION, SHGetIDListFromObject, SHGetIconOverlayIndexW, SHGetImageList,
	SHGetStockIconInfo, SHIL_JUMBO, SHSTOCKICONINFO, SIID_SHIELD,
};
use windows::Win32::UI::WindowsAndMessaging::HICON;
use windows::core::{HSTRING, Interface, PCWSTR, PWSTR, Result, w};

use crate::helper::{self, Picture};
use crate::metrics::log;
use crate::settings::{AppSettings, OverlayMode};
use crate::text::fold;

/// 列表里「系统角标」那一项的标识，其余的是处理程序的 CLSID。
pub const SYSTEM: &str = "system";

const HANDLERS: PCWSTR = w!(r"SOFTWARE\Microsoft\Windows\CurrentVersion\Explorer\ShellIconOverlayIdentifiers");

/// 按这个边长取角标图像，和系统的超大图标一样大，缩小后不发糊。
const LARGE: u32 = 256;

/// 图标怎么取、叠哪些角标，来自设置。
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Looks {
	/// 显示缩略图的扩展名，其他文件只取类型图标。
	pub thumbnails: String,
	/// 快捷方式箭头。
	pub arrows: bool,
	/// 共享角标，自定义顺序时才管用。
	pub share: bool,
	/// 其他系统角标，自定义顺序时才管用。
	pub others: bool,
	/// 自定义顺序时勾选的项，排在前面的优先。跟随系统时为空。
	pub order: Option<Vec<String>>,
}

impl From<&AppSettings> for Looks {
	fn from(settings: &AppSettings) -> Self {
		let (arrows, share, others) = (settings.show_shortcut_arrows, settings.show_share_overlay, settings.show_other_system_overlays);
		// 「系统角标」由下面的三项决定，一项都不显示时整个跳过。
		let shown = |id: &str, enabled: bool| if id == SYSTEM { arrows || share || others } else { enabled };
		let order = || {
			let mut seen = HashSet::new();
			settings.custom_overlay_handlers.iter().filter(|h| shown(&h.id, h.enabled) && seen.insert(fold(&h.id))).map(|h| h.id.clone()).collect()
		};
		Self { thumbnails: settings.thumbnail_extensions.clone(), arrows, share, others, order: (settings.overlay_mode == OverlayMode::Custom).then(order) }
	}
}

/// 哪些图标要重新取。路径都 [`fold`] 过。
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Stale {
	All,
	/// 这些项目，和这些文件夹里的项目。
	Some { items: HashSet<String>, folders: HashSet<String> },
}

impl Stale {
	/// `key` 是 [`fold`] 过的路径。
	pub fn holds(&self, key: &str) -> bool {
		match self {
			Self::All => true,
			Self::Some { items, folders } => {
				let inside = key.rfind('\\').is_some_and(|at| folders.contains(key[..at].trim_end_matches('\\')));
				items.contains(key) || folders.contains(key) || inside
			}
		}
	}
}

/// 一个处理程序在本机上的情况，设置窗口的「角标」页列出来。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
	/// 系统给它分配了位置，资源管理器里也显示。
	Loaded,
	/// 提供了角标，但是系统的位置满了，没轮到它。
	Full,
	/// 自己没有提供角标，比如在它的设置里关掉了。
	Nothing,
	Failed,
}

#[derive(Clone, Debug)]
pub struct Installed {
	/// CLSID，带花括号。
	pub id: String,
	pub name: String,
	/// 越小越优先，没说的排最后。
	pub priority: i32,
	pub state: State,
}

impl Installed {
	pub fn provides(&self) -> bool {
		matches!(self.state, State::Loaded | State::Full)
	}
}

/// 逐个创建本机的处理程序，看它们提供不提供角标。可能很慢，要在单独的 STA 线程里调用。
pub fn survey() -> Vec<Installed> {
	let mut found: Vec<Installed> = Vec::new();
	for (name, id) in installed() {
		if found.iter().any(|f| fold(&f.id) == fold(&id)) {
			continue;
		}
		let (priority, state) = match Handler::create(&id) {
			Ok(Ok(handler)) => (handler.priority, if handler.has_slot() { State::Loaded } else { State::Full }),
			Ok(Err(priority)) => (priority, State::Nothing),
			Err(error) => {
				log(format_args!("〔角标〕处理程序 {name} {id} 检查不了：{error}"));
				(i32::MAX, State::Failed)
			}
		};
		found.push(Installed { id, name: name.trim_start().to_owned(), priority, state });
	}
	found
}

/// 系统的一个角标的图像。
pub fn system_picture(index: i32) -> Result<Picture> {
	load(&Badge::System(index))
}

/// 一个项目在它的上级文件夹里的样子，角标和盾牌都要这样问。
struct Place {
	folder: IShellFolder,
	/// 指向 `id` 里的最后一段。
	child: *const ITEMIDLIST,
	id: *mut ITEMIDLIST,
}

impl Place {
	fn find(item: &IShellItem) -> Result<Self> {
		unsafe {
			let id = SHGetIDListFromObject(item)?;
			let mut child = std::ptr::null_mut();
			match SHBindToParent(id, Some(&mut child)) {
				Ok(folder) => Ok(Self { folder, child, id }),
				Err(error) => {
					CoTaskMemFree(Some(id.cast_const().cast()));
					Err(error)
				}
			}
		}
	}

	/// 系统给它分配的角标序号，没有时为 0。
	fn overlay(&self) -> i32 {
		let Ok(overlay) = self.folder.cast::<IShellIconOverlay>() else {
			return 0;
		};
		let mut index = 0;
		// 没有角标时返回 S_FALSE，不算错误，要自己看返回值。
		let found = unsafe { (overlay.vtable().GetOverlayIndex)(overlay.as_raw(), self.child, &mut index) } == S_OK;
		if found { index } else { 0 }
	}

	fn attributes(&self, mask: u32) -> u32 {
		let mut found = mask;
		if unsafe { self.folder.GetAttributesOf(&[self.child], &mut found) }.is_ok() { found & mask } else { 0 }
	}

	/// 资源管理器会不会叠盾牌：要管理员权限的程序，勾了「以管理员身份运行」的快捷方式。
	fn needs_shield(&self) -> bool {
		unsafe {
			let Ok(extract) = self.folder.GetUIObjectOf::<IExtractIconW>(HWND::default(), &[self.child], None) else {
				return false;
			};
			let (mut file, mut index, mut flags) = ([0u16; 260], 0, 0);
			let result = (extract.vtable().GetIconLocation)(extract.as_raw(), GIL_FORSHELL | GIL_CHECKSHIELD, PWSTR(file.as_mut_ptr()), file.len() as u32, &mut index, &mut flags);
			result == S_OK && flags & GIL_SHIELD != 0
		}
	}
}

impl Drop for Place {
	fn drop(&mut self) {
		unsafe { CoTaskMemFree(Some(self.id.cast_const().cast())) };
	}
}

/// 装在电脑上的一个角标处理程序。
struct Handler {
	identifier: IShellIconOverlayIdentifier,
	/// 角标图像在哪个文件的第几个。
	file: String,
	index: i32,
	priority: i32,
}

impl Handler {
	/// 创建并问它的角标图像在哪。没有给出图像的只有优先级。
	fn create(id: &str) -> Result<std::result::Result<Self, i32>> {
		unsafe {
			let class = CLSIDFromString(&HSTRING::from(id))?;
			let identifier: IShellIconOverlayIdentifier = CoCreateInstance(&class, None, CLSCTX_INPROC_SERVER)?;
			let priority = identifier.GetPriority().unwrap_or(i32::MAX);
			let (mut file, mut index, mut flags) = ([0u16; 260], 0, 0);
			let result = (identifier.vtable().GetOverlayInfo)(identifier.as_raw(), PWSTR(file.as_mut_ptr()), file.len() as i32, &mut index, &mut flags);
			result.ok()?;
			let file = until_zero(&file);
			if result != S_OK || flags & ISIOI_ICONFILE == 0 || file.is_empty() {
				return Ok(Err(priority));
			}
			Ok(Ok(Self { identifier, file, index: if flags & ISIOI_ICONINDEX == 0 { 0 } else { index }, priority }))
		}
	}

	fn claims(&self, path: &Path, attributes: u32) -> bool {
		// 要传 Win32 的文件属性，不是文档说的 SFGAO：TortoiseGit 靠它认文件夹。不认领时返回 S_FALSE。
		let path = HSTRING::from(path);
		unsafe { (self.identifier.vtable().IsMemberOf)(self.identifier.as_raw(), PCWSTR(path.as_ptr()), attributes) == S_OK }
	}

	/// 系统有没有给它分配位置，没有的话资源管理器里不显示它的角标。
	fn has_slot(&self) -> bool {
		// 系统按处理程序给的原样记录，查不到再试展开环境变量后的。
		let slot = |file: &str| unsafe { SHGetIconOverlayIndexW(&HSTRING::from(file), self.index) };
		slot(&self.file) >= 0 || slot(&expand(&self.file)) >= 0
	}
}

/// 角标的图像从哪来。
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
enum Badge {
	/// 系统的角标序号。
	System(i32),
	/// 处理程序给的文件和第几个图标。
	File(String, i32),
}

/// 辅助进程里取角标用的东西，用过的都留着。
#[derive(Default)]
pub struct Badges {
	looks: Looks,
	/// 创建过的处理程序，失败的不再重试。
	handlers: HashMap<String, Option<Rc<Handler>>>,
	/// 系统加载了的处理程序。
	loaded: OnceCell<Vec<String>>,
	pictures: HashMap<Badge, Option<Rc<Picture>>>,
	/// 缩到某个边长的角标。
	scaled: HashMap<(Badge, i32), Option<Rc<Picture>>>,
	shields: HashMap<i32, Option<Rc<Picture>>>,
	/// 已经记过日志的、认不出来的系统角标。
	strange: HashSet<i32>,
	/// 刚认出来一个这样的，还没告诉主程序。
	pub news: Option<i32>,
}

impl Badges {
	pub fn new(looks: Looks) -> Self {
		Self { looks, ..Default::default() }
	}

	pub fn looks(&self) -> &Looks {
		&self.looks
	}

	/// 把角标和盾牌叠上去。`pixels` 是边长 `size`、预乘透明度的画面，图标在正中间，宽高是 `shown`。
	pub fn stamp(&mut self, path: &Path, item: &IShellItem, pixels: &mut [u8], size: i32, shown: (i32, i32)) {
		let Ok(place) = Place::find(item) else {
			return;
		};
		let (left, bottom) = ((size - shown.0) / 2, (size + shown.1) / 2);
		// 缩略图不是正方形时，角标贴着图像的左下角。
		if let Some(badge) = self.badge(path, &place).and_then(|badge| self.scale(badge, size)) {
			badge.draw_over(pixels, size, (left, bottom - badge.height));
		}
		// 盾牌是图标的一半大，贴在右下角。
		if place.needs_shield()
			&& let Some(shield) = self.shield(shown.0.min(shown.1) / 2)
		{
			shield.draw_over(pixels, size, (left + shown.0 - shield.width, bottom - shield.height));
		}
	}

	fn badge(&mut self, path: &Path, place: &Place) -> Option<Badge> {
		let Some(order) = self.looks.order.clone() else {
			let index = place.overlay();
			return (index > 0 && (self.looks.arrows || index != reserved(IDO_SHGIOI_LINK))).then_some(Badge::System(index));
		};
		let attributes = attributes_of(path);
		order.iter().find_map(|id| {
			if id == SYSTEM {
				return self.built_in(path, place).map(Badge::System);
			}
			let handler = self.handler(id)?;
			attributes.is_some_and(|a| handler.claims(path, a)).then(|| Badge::File(expand(&handler.file), handler.index))
		})
	}

	/// Windows 自带的角标。
	///
	/// 箭头和共享按属性判断，不受系统给了哪个角标影响。其余的没法事先列全，用系统给的，但要排除来自处理程序的：
	/// 从序号看不出来自哪个处理程序，只能逐个问它们认不认领。
	fn built_in(&mut self, path: &Path, place: &Place) -> Option<i32> {
		let (link, share) = (reserved(IDO_SHGIOI_LINK), reserved(IDO_SHGIOI_SHARE));
		let attributes = place.attributes(SFGAO_LINK.0 | SFGAO_SHARE.0);
		if attributes & SFGAO_LINK.0 != 0 && self.looks.arrows && link > 0 {
			return Some(link);
		}
		if attributes & SFGAO_SHARE.0 != 0 && self.looks.share && share > 0 {
			return Some(share);
		}
		let index = if self.looks.others { place.overlay() } else { 0 };
		if index <= 0 || index == link || index == share || self.claimed(path) {
			return None;
		}
		if self.strange.insert(index) {
			log(format_args!("〔角标〕列表外的系统角标，序号 {index}"));
			self.news = Some(index);
		}
		Some(index)
	}

	/// 系统加载的处理程序里有没有认领它的。
	fn claimed(&mut self, path: &Path) -> bool {
		let Some(attributes) = attributes_of(path) else {
			return false;
		};
		if self.loaded.get().is_none() {
			let loaded = installed().into_iter().map(|(_, id)| id).filter(|id| self.handler(id).is_some_and(|h| h.has_slot())).collect();
			let _ = self.loaded.set(loaded);
		}
		let loaded = self.loaded.get().cloned().unwrap_or_default();
		loaded.iter().any(|id| self.handler(id).is_some_and(|h| h.claims(path, attributes)))
	}

	fn handler(&mut self, id: &str) -> Option<Rc<Handler>> {
		self.handlers
			.entry(fold(id))
			.or_insert_with(|| match Handler::create(id) {
				Ok(handler) => handler.ok().map(Rc::new),
				Err(error) => {
					log(format_args!("〔角标〕处理程序 {id} 创建失败：{error}"));
					None
				}
			})
			.clone()
	}

	fn scale(&mut self, badge: Badge, size: i32) -> Option<Rc<Picture>> {
		let large = self.pictures.entry(badge.clone()).or_insert_with(|| load(&badge).inspect_err(|error| log(format_args!("〔角标〕取不到图像：{error}"))).ok().map(Rc::new)).clone();
		self.scaled.entry((badge, size)).or_insert_with(|| large.map(|picture| Rc::new(picture.shrink(size)))).clone()
	}

	fn shield(&mut self, size: i32) -> Option<Rc<Picture>> {
		if size <= 0 {
			return None;
		}
		self.shields.entry(size).or_insert_with(|| load_shield(size).ok().map(Rc::new)).clone()
	}
}

/// 系统保留的角标的序号。
fn reserved(which: u32) -> i32 {
	unsafe { SHGetIconOverlayIndexW(PCWSTR::null(), which as i32) }
}

/// 文件属性。「此电脑」这些不在文件系统里的没有，处理程序也不认。
fn attributes_of(path: &Path) -> Option<u32> {
	std::fs::symlink_metadata(path).ok().map(|m| m.file_attributes())
}

fn load(badge: &Badge) -> Result<Picture> {
	unsafe {
		let icon = match badge {
			Badge::System(index) => {
				let list: IImageList = SHGetImageList(SHIL_JUMBO as i32)?;
				list.GetIcon(list.GetOverlayImage(*index)?, ILD_TRANSPARENT.0)?
			}
			Badge::File(file, index) => {
				let mut icon = HICON::default();
				SHDefExtractIconW(&HSTRING::from(file.as_str()), *index, 0, Some(&mut icon), None, LARGE).ok()?;
				icon
			}
		};
		helper::take_icon(icon)
	}
}

/// 按要用的大小直接从系统资源里取，不缩放。
fn load_shield(size: i32) -> Result<Picture> {
	unsafe {
		let mut info = SHSTOCKICONINFO { cbSize: size_of::<SHSTOCKICONINFO>() as u32, ..Default::default() };
		SHGetStockIconInfo(SIID_SHIELD, SHGSI_ICONLOCATION, &mut info)?;
		let path = info.szPath;
		let mut icon = HICON::default();
		SHDefExtractIconW(PCWSTR(path.as_ptr()), info.iIcon, 0, Some(&mut icon), None, size as u32).ok()?;
		helper::take_icon(icon)
	}
}

/// 注册表里全部角标处理程序的名称和 CLSID，按系统加载的顺序。
fn installed() -> Vec<(String, String)> {
	let mut found = Vec::new();
	unsafe {
		let mut key = HKEY::default();
		if RegOpenKeyExW(HKEY_LOCAL_MACHINE, HANDLERS, None, KEY_READ, &mut key) != ERROR_SUCCESS {
			return found;
		}
		for index in 0.. {
			let mut name = [0u16; 256];
			let mut length = name.len() as u32;
			if RegEnumKeyExW(key, index, Some(PWSTR(name.as_mut_ptr())), &mut length, None, None, None, None) != ERROR_SUCCESS {
				break;
			}
			let mut value = [0u16; 64];
			let mut size = size_of_val(&value) as u32;
			if RegGetValueW(key, PCWSTR(name.as_ptr()), None, RRF_RT_REG_SZ, None, Some(value.as_mut_ptr().cast()), Some(&mut size)) == ERROR_SUCCESS {
				found.push((until_zero(&name), until_zero(&value).trim().to_owned()));
			}
		}
		let _ = RegCloseKey(key);
	}
	found
}

fn expand(text: &str) -> String {
	let mut result = [0u16; 1024];
	match unsafe { ExpandEnvironmentStringsW(&HSTRING::from(text), Some(&mut result)) } as usize {
		length if (1..=result.len()).contains(&length) => until_zero(&result),
		_ => text.to_owned(),
	}
}

fn until_zero(text: &[u16]) -> String {
	String::from_utf16_lossy(&text[..text.iter().position(|&c| c == 0).unwrap_or(text.len())])
}

#[cfg(test)]
mod tests {
	use super::*;
	use crate::settings::OverlayHandler;

	#[test]
	fn stale_covers_items_and_their_folders() {
		let set = |list: &[&str]| list.iter().map(|s| fold(s)).collect();
		let stale = Stale::Some { items: set(&["D:\\甲\\一.txt"]), folders: set(&["D:\\仓库", "E:"]) };
		for (path, expected) in [("D:\\甲\\一.TXT", true), ("D:\\甲\\二.txt", false), ("D:\\仓库\\说明.md", true), ("D:\\仓库", true), ("D:\\仓库\\里面\\深处.md", false), ("E:\\顶层.txt", true), ("::{645F}", false)] {
			assert_eq!(stale.holds(&fold(path)), expected, "{path}");
		}
		assert!(Stale::All.holds("::{645f}"));
	}

	#[test]
	fn looks_follow_the_settings() {
		let mut settings = AppSettings::default();
		assert_eq!(Looks::from(&settings).order, None);
		settings.overlay_mode = OverlayMode::Custom;
		let handler = |id: &str, enabled| OverlayHandler { id: id.to_owned(), enabled, ..Default::default() };
		settings.custom_overlay_handlers = vec![handler("{B}", true), handler(SYSTEM, false), handler("{a}", false), handler("{b}", true)];
		// 系统角标那一项看下面的三个开关，不看它自己的。重复的只算一次。
		assert_eq!(Looks::from(&settings).order, Some(vec!["{B}".to_owned(), SYSTEM.to_owned()]));
		(settings.show_shortcut_arrows, settings.show_share_overlay, settings.show_other_system_overlays) = (false, false, false);
		assert_eq!(Looks::from(&settings).order, Some(vec!["{B}".to_owned()]));
	}
}
