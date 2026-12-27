//! 拖进、拖出文件。真正的移动和复制在子进程里做，重名、权限等由系统的对话框处理。

use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use windows::Win32::Foundation::{HWND, POINT, POINTL};
use windows::Win32::System::Com::{CLSCTX_ALL, CLSCTX_INPROC_SERVER, CoCreateInstance, CoTaskMemFree, DVASPECT_CONTENT, FORMATETC, IDataObject, TYMED_HGLOBAL};
use windows::Win32::System::Ole::{CF_HDROP, DROPEFFECT, DROPEFFECT_COPY, DROPEFFECT_LINK, DROPEFFECT_MOVE, DROPEFFECT_NONE, IDropTarget, IDropTarget_Impl, RegisterDragDrop, ReleaseStgMedium, RevokeDragDrop};
use windows::Win32::System::SystemServices::{MK_CONTROL, MK_SHIFT, MODIFIERKEYS_FLAGS};
use windows::Win32::UI::Shell::{
	BHID_DataObject, CLSID_DragDropHelper, DragQueryFileW, FOF_ALLOWUNDO, FOF_NOCONFIRMMKDIR, FOFX_ADDUNDORECORD, FileOperation, HDROP, IDropTargetHelper, IFileOperation, IShellItem,
	IShellItemArray, SHCreateItemFromParsingName, SHCreateShellItemArrayFromIDLists, SHDoDragDrop, SHParseDisplayName,
};
use windows::core::{HSTRING, Ref, Result, implement};

use crate::app::{App, Drop, Offer};
use crate::metrics::log;
use crate::model::Point;

/// 拖放时按着 Alt，元数据里没有这个常量。
const MK_ALT: MODIFIERKEYS_FLAGS = MODIFIERKEYS_FLAGS(0x20);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
	Move,
	Copy,
}

#[derive(Clone, Copy, Default)]
pub struct Keys {
	pub control: bool,
	pub shift: bool,
	pub alt: bool,
}

/// 松手后做什么，和资源管理器一致：同盘移动、不同盘复制，Ctrl 复制、Shift 移动。
///
/// Alt 和 Ctrl+Shift 是创建快捷方式，还没有做，当作不能放。
pub fn choose(keys: Keys, can_move: bool, can_copy: bool, same_volume: bool) -> Option<Action> {
	if keys.alt || (keys.control && keys.shift) {
		return None;
	}
	if keys.control {
		// 说了要复制，对方只许移动时不能擅自移动。
		return can_copy.then_some(Action::Copy);
	}
	let wanted = if keys.shift || same_volume { Action::Move } else { Action::Copy };
	match (wanted, can_move, can_copy) {
		(Action::Move, true, _) | (Action::Copy, true, false) => Some(Action::Move),
		(Action::Copy, _, true) | (Action::Move, false, true) => Some(Action::Copy),
		(_, false, false) => None,
	}
}

/// 能放进 `folder` 的那些：已经在里面的不动，文件夹也不能放进自己里面。
pub fn accepted(folder: &Path, sources: &[PathBuf]) -> Vec<PathBuf> {
	let plain = |p: &Path| PathBuf::from(p.to_string_lossy().to_lowercase());
	let target = plain(folder);
	let fits = |s: &&PathBuf| {
		let source = plain(s);
		s.is_absolute() && source.parent().is_some_and(|parent| parent != target) && !target.starts_with(&source)
	};
	sources.iter().filter(fits).cloned().collect()
}

pub fn same_volume(folder: &Path, sources: &[PathBuf]) -> bool {
	let volume = |p: &Path| p.components().next().map(|c| c.as_os_str().to_ascii_lowercase());
	sources.iter().all(|s| volume(s) == volume(folder))
}

thread_local! {
	/// 放置目标只在界面线程上被调用。库要求 COM 对象能跨线程共享，所以状态不放在对象里。
	static APP: RefCell<Option<Rc<RefCell<App>>>> = const { RefCell::new(None) };
	/// 正在拖的文件。拖的不是文件时为空，不接受。同一时间只会有一次拖放。
	static PATHS: RefCell<Vec<PathBuf>> = const { RefCell::new(Vec::new()) };
	/// 让拖动时跟着鼠标的预览图在分区上面也能显示。第一次用到才创建。
	static HELPER: RefCell<Option<IDropTargetHelper>> = const { RefCell::new(None) };
}

/// 窗口的放置目标。系统会在消息循环里、也会在本程序自己拖出文件的过程中调用它。
#[implement(IDropTarget, Agile = false)]
pub struct Target {
	/// 窗口句柄的数值。
	window: isize,
}

/// 拖进来的文件都交给它处理。
pub fn attach(app: &Rc<RefCell<App>>) {
	APP.set(Some(app.clone()));
}

pub fn detach() {
	HELPER.take();
	APP.take();
}

/// 让这个窗口接受拖进来的文件。
pub fn accept(window: HWND) -> Result<()> {
	let target: IDropTarget = Target { window: window.0 as isize }.into();
	unsafe { RegisterDragDrop(window, &target) }
}

/// 窗口关掉之前不再接受。没有接受过的不受影响。
pub fn refuse(window: HWND) {
	let _ = unsafe { RevokeDragDrop(window) };
}

fn helper() -> Option<IDropTargetHelper> {
	let known = HELPER.with_borrow(Clone::clone);
	known.or_else(|| {
		let created: IDropTargetHelper = unsafe { CoCreateInstance(&CLSID_DragDropHelper, None, CLSCTX_INPROC_SERVER) }.ok()?;
		HELPER.set(Some(created.clone()));
		Some(created)
	})
}

impl Target {
	fn window(&self) -> HWND {
		HWND(self.window as *mut _)
	}

	/// 放在这个位置会做什么，并更新高亮。`moving` 是还在拖着，不是正要放下。
	fn plan(&self, keys: MODIFIERKEYS_FLAGS, at: &POINTL, allowed: DROPEFFECT, moving: bool) -> Option<Drop> {
		// 界面正忙时这一次不处理，鼠标一动又会再问。
		let shared = APP.with_borrow(Clone::clone)?;
		let mut app = shared.try_borrow_mut().ok()?;
		let point = Point { x: at.x, y: at.y };
		if moving {
			app.scroll_at_edge(self.window(), point);
		}
		let held = |key: MODIFIERKEYS_FLAGS| keys.contains(key);
		let keys = Keys { control: held(MK_CONTROL), shift: held(MK_SHIFT), alt: held(MK_ALT) };
		let offer = Offer { keys, can_move: allowed.contains(DROPEFFECT_MOVE), can_copy: allowed.contains(DROPEFFECT_COPY) };
		let drop = PATHS.with_borrow(|paths| app.plan_drop(self.window(), point, offer, paths));
		if let Err(error) = app.highlight(drop.as_ref().and_then(|d| d.target)) {
			log(format_args!("更新放置高亮失败：{error}"));
		}
		drop
	}

	fn finish(&self) {
		PATHS.take();
		if let Some(app) = APP.with_borrow(Clone::clone)
			&& let Ok(mut app) = app.try_borrow_mut()
		{
			let _ = app.highlight(None);
		}
	}
}

fn effect(plan: Option<&Drop>) -> DROPEFFECT {
	match plan.map(|p| p.action) {
		Some(Action::Move) => DROPEFFECT_MOVE,
		Some(Action::Copy) => DROPEFFECT_COPY,
		None => DROPEFFECT_NONE,
	}
}

impl IDropTarget_Impl for Target_Impl {
	fn DragEnter(&self, data: Ref<IDataObject>, keys: MODIFIERKEYS_FLAGS, at: &POINTL, result: *mut DROPEFFECT) -> Result<()> {
		PATHS.set(data.as_ref().map(dropped_items).unwrap_or_default());
		let shown = effect(self.plan(keys, at, unsafe { *result }, false).as_ref());
		unsafe { *result = shown };
		if let Some(helper) = helper() {
			let _ = unsafe { helper.DragEnter(self.window(), data.as_ref(), &POINT { x: at.x, y: at.y }, shown) };
		}
		Ok(())
	}

	fn DragOver(&self, keys: MODIFIERKEYS_FLAGS, at: &POINTL, result: *mut DROPEFFECT) -> Result<()> {
		let shown = effect(self.plan(keys, at, unsafe { *result }, true).as_ref());
		unsafe { *result = shown };
		if let Some(helper) = helper() {
			let _ = unsafe { helper.DragOver(&POINT { x: at.x, y: at.y }, shown) };
		}
		Ok(())
	}

	fn DragLeave(&self) -> Result<()> {
		self.finish();
		if let Some(helper) = helper() {
			let _ = unsafe { helper.DragLeave() };
		}
		Ok(())
	}

	fn Drop(&self, data: Ref<IDataObject>, keys: MODIFIERKEYS_FLAGS, at: &POINTL, result: *mut DROPEFFECT) -> Result<()> {
		let plan = self.plan(keys, at, unsafe { *result }, false);
		let done = effect(plan.as_ref());
		if let Some(helper) = helper() {
			let _ = unsafe { helper.Drop(data.as_ref(), &POINT { x: at.x, y: at.y }, done) };
		}
		self.finish();
		// 文件由本程序移动。告诉来源「移动」的话，它可能会再删一次原文件，所以返回「没有放」。
		unsafe { *result = if done == DROPEFFECT_COPY { done } else { DROPEFFECT_NONE } };
		if let Some(drop) = plan
			&& let Some(app) = APP.with_borrow(Clone::clone)
			&& let Ok(mut app) = app.try_borrow_mut()
		{
			app.finish_drop(self.window(), Point { x: at.x, y: at.y }, drop);
		}
		Ok(())
	}
}

/// 正在拖的东西。从本程序的桌面图标拖出来的可能有系统图标，它们没有文件路径，用自己记着的。
fn dropped_items(data: &IDataObject) -> Vec<PathBuf> {
	let own = APP.with_borrow(Clone::clone).and_then(|app| app.try_borrow().ok().and_then(|app| app.carried()));
	own.unwrap_or_else(|| dropped_files(data))
}

/// 数据里的文件路径。邮件附件、压缩包里的内容没有路径，读出来是空的。
fn dropped_files(data: &IDataObject) -> Vec<PathBuf> {
	let format = FORMATETC { cfFormat: CF_HDROP.0, ptd: std::ptr::null_mut(), dwAspect: DVASPECT_CONTENT.0, lindex: -1, tymed: TYMED_HGLOBAL.0 as u32 };
	unsafe {
		let Ok(mut medium) = data.GetData(&format) else {
			return Vec::new();
		};
		let files = HDROP(medium.u.hGlobal.0);
		let paths = (0..DragQueryFileW(files, u32::MAX, None))
			.map(|i| {
				let mut text = vec![0; DragQueryFileW(files, i, None) as usize + 1];
				let length = DragQueryFileW(files, i, Some(&mut text)) as usize;
				PathBuf::from(HSTRING::from_wide(&text[..length]).to_os_string())
			})
			.collect();
		ReleaseStgMedium(&mut medium);
		paths
	}
}

/// 一组文件的 Shell 对象，右键菜单和拖放都从它来。
pub fn items(paths: &[PathBuf]) -> Result<IShellItemArray> {
	let mut lists = Vec::new();
	let mut parsed = Ok(());
	for path in paths {
		let mut list = std::ptr::null_mut();
		parsed = unsafe { SHParseDisplayName(&HSTRING::from(path.as_path()), None, &mut list, 0, None) };
		if parsed.is_err() {
			break;
		}
		lists.push(list.cast_const());
	}
	let result = parsed.and_then(|()| unsafe { SHCreateShellItemArrayFromIDLists(&lists) });
	for list in lists {
		unsafe { CoTaskMemFree(Some(list.cast())) };
	}
	result
}

pub fn data_object(paths: &[PathBuf]) -> Result<IDataObject> {
	unsafe { items(paths)?.BindToHandler(None, &BHID_DataObject) }
}

/// 从窗口拖出文件，直到松手才返回。预览图和鼠标样子由系统处理。
///
/// 不看返回的结果：对方要移动的话由它自己移动，这里不删除任何文件。
pub fn drag_out(window: HWND, paths: &[PathBuf]) -> Result<()> {
	unsafe { SHDoDragDrop(Some(window), &data_object(paths)?, None, DROPEFFECT_COPY | DROPEFFECT_MOVE | DROPEFFECT_LINK) }.map(|_| ())
}

/// 自动测试用：不经过鼠标，直接按系统的顺序调用放置目标。`release` 为假时停在上面不松手。
pub fn simulate(window: HWND, paths: &[PathBuf], at: Point, copy: bool, release: bool) -> Result<()> {
	let target: IDropTarget = Target { window: window.0 as isize }.into();
	let data = data_object(paths)?;
	let keys = if copy { MK_CONTROL } else { MODIFIERKEYS_FLAGS(0) };
	let at = POINTL { x: at.x, y: at.y };
	let allowed = DROPEFFECT_COPY | DROPEFFECT_MOVE | DROPEFFECT_LINK;
	let mut effect = allowed;
	unsafe {
		target.DragEnter(&data, keys, at, &mut effect)?;
		effect = allowed;
		target.DragOver(keys, at, &mut effect)?;
		let shown = effect;
		if release {
			effect = allowed;
			target.Drop(&data, keys, at, &mut effect)?;
		}
		log(format_args!("模拟拖放：悬停时显示 {}，松手后告诉来源 {}（0 没有放，1 复制，2 移动）", shown.0, if release { effect.0 } else { 0 }));
	}
	Ok(())
}

/// 子进程这一侧：把后面的文件移动或复制到第一个路径。
pub fn serve(action: &str, paths: &[PathBuf]) -> Result<()> {
	let Some((folder, sources)) = paths.split_first() else {
		return Ok(());
	};
	unsafe {
		let operation: IFileOperation = CoCreateInstance(&FileOperation, None, CLSCTX_ALL)?;
		operation.SetOperationFlags(FOF_ALLOWUNDO | FOF_NOCONFIRMMKDIR | FOFX_ADDUNDORECORD)?;
		let target: IShellItem = SHCreateItemFromParsingName(&HSTRING::from(folder.as_path()), None)?;
		let items = items(sources)?;
		if action == "move" {
			operation.MoveItems(&items, &target)?;
		} else {
			operation.CopyItems(&items, &target)?;
		}
		operation.PerformOperations()?;
		if operation.GetAnyOperationsAborted()?.as_bool() {
			log("〔移动复制〕有文件被取消或跳过");
		}
	}
	Ok(())
}

#[cfg(test)]
mod tests {
	use super::*;

	const NONE: Keys = Keys { control: false, shift: false, alt: false };

	#[test]
	fn default_action_follows_the_volume() {
		assert_eq!(choose(NONE, true, true, true), Some(Action::Move));
		assert_eq!(choose(NONE, true, true, false), Some(Action::Copy));
		assert_eq!(choose(Keys { control: true, ..NONE }, true, true, true), Some(Action::Copy));
		assert_eq!(choose(Keys { shift: true, ..NONE }, true, true, false), Some(Action::Move));
	}

	#[test]
	fn the_source_can_refuse_an_action() {
		assert_eq!(choose(NONE, false, true, true), Some(Action::Copy));
		assert_eq!(choose(NONE, true, false, false), Some(Action::Move));
		// 按着 Ctrl 要复制，不能变成移动。
		assert_eq!(choose(Keys { control: true, ..NONE }, true, false, true), None);
		assert_eq!(choose(NONE, false, false, true), None);
		assert_eq!(choose(Keys { alt: true, ..NONE }, true, true, true), None);
	}

	#[test]
	fn files_already_there_are_left_alone() {
		let paths = |list: &[&str]| list.iter().map(PathBuf::from).collect::<Vec<_>>();
		let folder = Path::new("C:\\A\\B");
		assert_eq!(accepted(folder, &paths(&["c:\\a\\b\\x.txt", "C:\\A\\y.txt"])), paths(&["C:\\A\\y.txt"]));
		// 文件夹不能放进自己，也不能放进自己的下级。名称只是开头相同的不算。
		assert_eq!(accepted(folder, &paths(&["C:\\A", "C:\\A\\B", "C:\\A\\Bc"])), paths(&["C:\\A\\Bc"]));
	}

	#[test]
	fn volumes_ignore_case() {
		assert!(same_volume(Path::new("c:\\a"), &[PathBuf::from("C:\\b")]));
		assert!(!same_volume(Path::new("C:\\a"), &[PathBuf::from("C:\\b"), PathBuf::from("D:\\b")]));
		assert!(!same_volume(Path::new("\\\\server\\one"), &[PathBuf::from("\\\\server\\two\\b")]));
	}
}
