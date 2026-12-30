//! 文件操作的子进程：移动、复制、建快捷方式、删除、改名和剪贴板，做完一件就退出。
//!
//! 重名、权限、进度和撤销记录都由系统处理，和在资源管理器里做一样。做完把真正得到的路径写到标准输出。

use std::cell::RefCell;
use std::collections::HashSet;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use windows::Win32::Foundation::{GlobalFree, HGLOBAL};
use windows::Win32::System::Com::{
	CLSCTX_ALL, CLSCTX_INPROC_SERVER, CoCreateInstance, DVASPECT_CONTENT, FORMATETC, IDataObject, IPersistFile, STGMEDIUM, STGMEDIUM_0, TYMED_HGLOBAL,
};
use windows::Win32::System::DataExchange::{IsClipboardFormatAvailable, RegisterClipboardFormatW};
use windows::Win32::System::Memory::{GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalSize, GlobalUnlock};
use windows::Win32::System::Ole::{
	CF_HDROP, DROPEFFECT, DROPEFFECT_COPY, DROPEFFECT_LINK, DROPEFFECT_MOVE, OleFlushClipboard, OleGetClipboard, OleInitialize, OleSetClipboard, OleUninitialize, ReleaseStgMedium,
};
use windows::Win32::UI::Shell::{
	FILEOPERATION_FLAGS, FOF_ALLOWUNDO, FOF_NOCONFIRMATION, FOF_NOCONFIRMMKDIR, FOF_RENAMEONCOLLISION, FOF_WANTNUKEWARNING, FOFX_ADDUNDORECORD, FOFX_PRESERVEFILEEXTENSIONS, FOFX_RECYCLEONDELETE,
	FileOperation, IFileOperation, IFileOperationProgressSink, IFileOperationProgressSink_Impl, IShellFolder, IShellItem, IShellLinkW, SHBindToParent, SHCreateItemFromParsingName, SHGDN_NORMAL,
	SHParseDisplayName, SIGDN_FILESYSPATH, ShellLink,
};
use windows::core::{HRESULT, HSTRING, Interface, PCWSTR, Ref, Result, implement, w};

use crate::desktop::host::on_real_desktop;
use crate::metrics::log;
use crate::text;
use crate::transfer::{data_object, dropped_files, items};

/// 文件名可能不是合法的 Unicode，按系统自己的编码原样传。
pub mod exact {
	use std::ffi::OsString;
	use std::path::{Path, PathBuf};

	use serde::{Deserialize, Deserializer, Serialize, Serializer};

	pub fn serialize<S: Serializer>(path: &Path, to: S) -> Result<S::Ok, S::Error> {
		path.as_os_str().serialize(to)
	}

	pub fn deserialize<'a, D: Deserializer<'a>>(from: D) -> Result<PathBuf, D::Error> {
		OsString::deserialize(from).map(PathBuf::from)
	}
}

/// 和 [`exact`] 一样，一次好几个。
pub mod exact_all {
	use std::ffi::OsString;
	use std::path::PathBuf;

	use serde::{Deserialize, Deserializer, Serializer};

	pub fn serialize<S: Serializer>(paths: &[PathBuf], to: S) -> Result<S::Ok, S::Error> {
		to.collect_seq(paths.iter().map(|p| p.as_os_str()))
	}

	pub fn deserialize<'a, D: Deserializer<'a>>(from: D) -> Result<Vec<PathBuf>, D::Error> {
		Vec::<OsString>::deserialize(from).map(|all| all.into_iter().map(PathBuf::from).collect())
	}
}

/// 要做的一件事。
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Task {
	Move {
		#[serde(with = "exact_all")]
		paths: Vec<PathBuf>,
		#[serde(with = "exact")]
		folder: PathBuf,
	},
	Copy {
		#[serde(with = "exact_all")]
		paths: Vec<PathBuf>,
		#[serde(with = "exact")]
		folder: PathBuf,
	},
	/// 在文件夹里建它们的快捷方式。
	Link {
		#[serde(with = "exact_all")]
		paths: Vec<PathBuf>,
		#[serde(with = "exact")]
		folder: PathBuf,
	},
	/// `erase` 不经过回收站。`confirmed` 是已经问过用户，不再问一遍。
	Delete {
		#[serde(with = "exact_all")]
		paths: Vec<PathBuf>,
		erase: bool,
		confirmed: bool,
	},
	Rename {
		#[serde(with = "exact")]
		path: PathBuf,
		name: String,
	},
	/// 给系统图标改显示的名称，路径不变。
	Retitle {
		#[serde(with = "exact")]
		path: PathBuf,
		name: String,
	},
	/// 放进剪贴板。
	Clip {
		#[serde(with = "exact_all")]
		paths: Vec<PathBuf>,
		cut: bool,
	},
	/// 把剪贴板里的文件放到文件夹里。
	Paste {
		#[serde(with = "exact")]
		folder: PathBuf,
	},
}

impl Task {
	const fn name(&self) -> &'static str {
		match self {
			Self::Move { .. } => "移动",
			Self::Copy { .. } => "复制",
			Self::Link { .. } => "建快捷方式",
			Self::Delete { .. } => "删除",
			Self::Rename { .. } => "改名",
			Self::Retitle { .. } => "改显示名称",
			Self::Clip { .. } => "放进剪贴板",
			Self::Paste { .. } => "粘贴",
		}
	}
}

/// 做得怎么样。
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Outcome {
	/// 每一项原来的路径和现在的路径，没有做成的不在里面。重名时系统可能换了名称。
	pub made: Vec<(PathBuf, PathBuf)>,
	/// 用户取消了，或者有的没有做成。
	pub aborted: bool,
	/// 系统没有报告过的错误，要由本程序告诉用户。
	pub error: Option<String>,
}

thread_local! {
	/// 系统做完一项报告一项，都记在这里。
	static MADE: RefCell<Vec<(PathBuf, PathBuf)>> = const { RefCell::new(Vec::new()) };
}

#[implement(IFileOperationProgressSink)]
struct Sink;

fn note(result: HRESULT, from: Option<PathBuf>, to: Ref<IShellItem>) {
	if result.is_ok()
		&& let (Some(from), Some(to)) = (from, to.as_ref().and_then(place))
	{
		MADE.with_borrow_mut(|made| made.push((from, to)));
	}
}

fn place(item: &IShellItem) -> Option<PathBuf> {
	unsafe {
		let name = item.GetDisplayName(SIGDN_FILESYSPATH).ok()?;
		let path = PathBuf::from(HSTRING::from_wide(name.as_wide()).to_os_string());
		windows::Win32::System::Com::CoTaskMemFree(Some(name.0.cast()));
		Some(path)
	}
}

thread_local! {
	/// 移动以后原来的对象可能已经指向新位置，来源要在动手之前记下。
	static FROM: RefCell<Option<PathBuf>> = const { RefCell::new(None) };
}

fn remember(item: Ref<IShellItem>) -> Result<()> {
	FROM.set(item.as_ref().and_then(place));
	Ok(())
}

impl IFileOperationProgressSink_Impl for Sink_Impl {
	fn StartOperations(&self) -> Result<()> {
		Ok(())
	}
	fn FinishOperations(&self, _: HRESULT) -> Result<()> {
		Ok(())
	}
	fn PreRenameItem(&self, _: u32, item: Ref<IShellItem>, _: &PCWSTR) -> Result<()> {
		remember(item)
	}
	fn PostRenameItem(&self, _: u32, _: Ref<IShellItem>, _: &PCWSTR, result: HRESULT, new: Ref<IShellItem>) -> Result<()> {
		note(result, FROM.take(), new);
		Ok(())
	}
	fn PreMoveItem(&self, _: u32, item: Ref<IShellItem>, _: Ref<IShellItem>, _: &PCWSTR) -> Result<()> {
		remember(item)
	}
	fn PostMoveItem(&self, _: u32, _: Ref<IShellItem>, _: Ref<IShellItem>, _: &PCWSTR, result: HRESULT, new: Ref<IShellItem>) -> Result<()> {
		note(result, FROM.take(), new);
		Ok(())
	}
	fn PreCopyItem(&self, _: u32, item: Ref<IShellItem>, _: Ref<IShellItem>, _: &PCWSTR) -> Result<()> {
		remember(item)
	}
	fn PostCopyItem(&self, _: u32, _: Ref<IShellItem>, _: Ref<IShellItem>, _: &PCWSTR, result: HRESULT, new: Ref<IShellItem>) -> Result<()> {
		note(result, FROM.take(), new);
		Ok(())
	}
	fn PreDeleteItem(&self, _: u32, _: Ref<IShellItem>) -> Result<()> {
		Ok(())
	}
	fn PostDeleteItem(&self, _: u32, _: Ref<IShellItem>, _: HRESULT, _: Ref<IShellItem>) -> Result<()> {
		Ok(())
	}
	fn PreNewItem(&self, _: u32, _: Ref<IShellItem>, _: &PCWSTR) -> Result<()> {
		Ok(())
	}
	fn PostNewItem(&self, _: u32, _: Ref<IShellItem>, _: &PCWSTR, _: &PCWSTR, _: u32, _: HRESULT, _: Ref<IShellItem>) -> Result<()> {
		Ok(())
	}
	fn UpdateProgress(&self, _: u32, _: u32) -> Result<()> {
		Ok(())
	}
	fn ResetTimer(&self) -> Result<()> {
		Ok(())
	}
	fn PauseTimer(&self) -> Result<()> {
		Ok(())
	}
	fn ResumeTimer(&self) -> Result<()> {
		Ok(())
	}
}

/// 子进程这一侧：从标准输入读一件事，做完把结果写到标准输出。
pub fn serve() -> Result<()> {
	let task: Task = match serde_json::from_reader(std::io::stdin()) {
		Ok(task) => task,
		Err(error) => {
			log(format_args!("〔文件操作〕看不懂要求：{error}"));
			return Ok(());
		}
	};
	let mut outcome = run(&task).unwrap_or_else(|error| {
		log(format_args!("〔文件操作〕{}失败：{error}", task.name()));
		Outcome { aborted: true, error: Some(error.message()), ..Default::default() }
	});
	outcome.made.extend(MADE.take());
	if let Task::Move { folder, .. } | Task::Copy { folder, .. } | Task::Link { folder, .. } | Task::Paste { folder } = &task {
		// 复制文件夹时里面的每个文件也会报告，只要直接放在这里的。
		outcome.made.retain(|(_, to)| to.parent().is_some_and(|p| text::same(&p.to_string_lossy(), &folder.to_string_lossy())));
	}
	// 不是合法 Unicode 的名称写不进去，就当不知道它改成了什么。
	outcome.made.retain(|(from, to)| from.to_str().is_some() && to.to_str().is_some());
	println!("{}", serde_json::to_string(&outcome).unwrap_or_default());
	Ok(())
}

fn run(task: &Task) -> Result<Outcome> {
	// 剪贴板、回收站和系统图标的名称是整个系统共用的，自动测试碰了就动到了用户的东西。
	if !on_real_desktop() && matches!(task, Task::Delete { .. } | Task::Retitle { .. } | Task::Clip { .. } | Task::Paste { .. }) {
		log(format_args!("〔文件操作〕不在真实桌面上，不做{}", task.name()));
		return Ok(Outcome { aborted: true, ..Default::default() });
	}
	match task {
		Task::Move { paths, folder } => transfer(paths, folder, true),
		Task::Copy { paths, folder } => transfer(paths, folder, false),
		Task::Link { paths, folder } => {
			for path in paths {
				let made = link(path, folder)?;
				MADE.with_borrow_mut(|all| all.push((path.clone(), made)));
			}
			Ok(Outcome::default())
		}
		Task::Delete { paths, erase, confirmed } => {
			let recycle = if *erase { FILEOPERATION_FLAGS(0) } else { FOF_ALLOWUNDO | FOF_WANTNUKEWARNING | FOFX_RECYCLEONDELETE | FOFX_ADDUNDORECORD };
			perform(recycle | if *confirmed { FOF_NOCONFIRMATION } else { FILEOPERATION_FLAGS(0) }, |operation| unsafe { operation.DeleteItems(&items(paths)?) })
		}
		Task::Rename { path, name } => perform(FOF_ALLOWUNDO | FOFX_ADDUNDORECORD, |operation| unsafe {
			operation.RenameItem(&item(path)?, &HSTRING::from(name.as_str()), None)
		}),
		Task::Retitle { path, name } => retitle(path, name).map(|()| Outcome { made: vec![(path.clone(), path.clone())], ..Default::default() }),
		Task::Clip { paths, cut } => unsafe {
			// 复制时说明「复制或者建快捷方式都行」，和资源管理器一样。
			let data = marked(paths, if *cut { DROPEFFECT_MOVE } else { DROPEFFECT_COPY | DROPEFFECT_LINK })?;
			OleSetClipboard(&data)?;
			// 交给系统保管，本进程退出以后还能粘贴。
			OleFlushClipboard()?;
			Ok(Outcome::default())
		},
		Task::Paste { folder } => paste(folder),
	}
}

fn item(path: &Path) -> Result<IShellItem> {
	unsafe { SHCreateItemFromParsingName(&HSTRING::from(path), None) }
}

fn perform(flags: FILEOPERATION_FLAGS, add: impl FnOnce(&IFileOperation) -> Result<()>) -> Result<Outcome> {
	// 撤销记录是整个系统共用的，自动测试做的事不能让用户按 Ctrl+Z 撤销到。
	let flags = if on_real_desktop() { flags } else { flags & !(FOF_ALLOWUNDO | FOFX_ADDUNDORECORD) };
	unsafe {
		let operation: IFileOperation = CoCreateInstance(&FileOperation, None, CLSCTX_ALL)?;
		operation.SetOperationFlags(flags)?;
		operation.Advise(&IFileOperationProgressSink::from(Sink))?;
		add(&operation)?;
		// 用户取消、文件被占用等系统都已经弹过对话框，不用再说一遍。
		let done = operation.PerformOperations();
		if let Err(error) = &done {
			log(format_args!("〔文件操作〕没有做完：{error}"));
		}
		let aborted = done.is_err() || operation.GetAnyOperationsAborted()?.as_bool();
		if aborted {
			log("〔文件操作〕有文件被取消或跳过");
		}
		Ok(Outcome { aborted, ..Default::default() })
	}
}

/// 放回原来的文件夹时自动取名「- 副本」，其余重名由系统问用户。
fn transfer(paths: &[PathBuf], folder: &Path, away: bool) -> Result<Outcome> {
	let target = item(folder)?;
	let same_place = !away && paths.iter().any(|p| p.parent().is_some_and(|parent| text::same(&parent.to_string_lossy(), &folder.to_string_lossy())));
	let renamed = if same_place { FOF_RENAMEONCOLLISION | FOFX_PRESERVEFILEEXTENSIONS } else { FILEOPERATION_FLAGS(0) };
	perform(FOF_ALLOWUNDO | FOF_NOCONFIRMMKDIR | FOFX_ADDUNDORECORD | renamed, |operation| unsafe {
		let items = items(paths)?;
		if away { operation.MoveItems(&items, &target) } else { operation.CopyItems(&items, &target) }
	})
}

/// `folder` 里没有用过的名称，重名时在后面加数字。
pub fn unused(folder: &Path, name: &str, extension: &str) -> PathBuf {
	let named = |suffix: String| folder.join(format!("{name}{suffix}{extension}"));
	std::iter::once(String::new()).chain((2..).map(|i| format!(" ({i})"))).map(named).find(|p| p.symlink_metadata().is_err()).expect("总有没用过的数字")
}

fn link(target: &Path, folder: &Path) -> Result<PathBuf> {
	let shown = target.file_name().map_or_else(|| target.to_string_lossy().replace([':', '\\'], ""), |n| n.to_string_lossy().into_owned());
	let path = unused(folder, &text::shortcut_name(&shown), ".lnk");
	unsafe {
		let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)?;
		link.SetPath(&HSTRING::from(target))?;
		if let Some(parent) = target.parent() {
			link.SetWorkingDirectory(&HSTRING::from(parent))?;
		}
		link.cast::<IPersistFile>()?.Save(&HSTRING::from(path.as_path()), true)?;
	}
	Ok(path)
}

fn retitle(path: &Path, name: &str) -> Result<()> {
	unsafe {
		let mut list = std::ptr::null_mut();
		SHParseDisplayName(&HSTRING::from(path), None, &mut list, 0, None)?;
		let done = (|| {
			let mut last = std::ptr::null_mut();
			let parent: IShellFolder = SHBindToParent(list, Some(&mut last))?;
			parent.SetNameOf(None, last, &HSTRING::from(name), SHGDN_NORMAL, None)
		})();
		windows::Win32::System::Com::CoTaskMemFree(Some(list.cast()));
		done
	}
}

fn preferred() -> FORMATETC {
	let format = unsafe { RegisterClipboardFormatW(w!("Preferred DropEffect")) } as u16;
	FORMATETC { cfFormat: format, ptd: std::ptr::null_mut(), dwAspect: DVASPECT_CONTENT.0, lindex: -1, tymed: TYMED_HGLOBAL.0 as u32 }
}

/// 文件的数据对象，写明希望对方移动还是复制。
fn marked(paths: &[PathBuf], effect: DROPEFFECT) -> Result<IDataObject> {
	let data = data_object(paths)?;
	unsafe {
		let memory = GlobalAlloc(GMEM_MOVEABLE, 4)?;
		GlobalLock(memory).cast::<u32>().write(effect.0);
		let _ = GlobalUnlock(memory);
		let medium = STGMEDIUM { tymed: TYMED_HGLOBAL.0 as u32, u: STGMEDIUM_0 { hGlobal: memory }, ..Default::default() };
		// 放进去以后归数据对象所有。
		data.SetData(&preferred(), &medium, true).inspect_err(|_| _ = GlobalFree(Some(memory)))?;
	}
	Ok(data)
}

/// 对方希望移动。没有写明的当作复制。
fn wants_move(data: &IDataObject) -> bool {
	unsafe {
		let Ok(mut medium) = data.GetData(&preferred()) else {
			return false;
		};
		let memory: HGLOBAL = medium.u.hGlobal;
		let effect = if GlobalSize(memory) >= 4 { GlobalLock(memory).cast::<u32>().read_unaligned() } else { 0 };
		let _ = GlobalUnlock(memory);
		ReleaseStgMedium(&mut medium);
		DROPEFFECT(effect).contains(DROPEFFECT_MOVE)
	}
}

/// 剪贴板里有没有文件。只看有哪些格式，不取内容。
pub fn clipboard_has_files() -> bool {
	unsafe { IsClipboardFormatAvailable(u32::from(CF_HDROP.0)) }.is_ok()
}

/// 剪贴板里剪切的文件，不是剪切的就是空的。在后台线程里调用：内容可能要等放进去的程序现做。
pub fn cut_files() -> HashSet<String> {
	unsafe {
		if OleInitialize(None).is_err() {
			return HashSet::new();
		}
		let cut = OleGetClipboard().ok().filter(wants_move).map(|data| dropped_files(&data));
		OleUninitialize();
		cut.into_iter().flatten().map(|p| text::fold(&p.to_string_lossy())).collect()
	}
}

fn paste(folder: &Path) -> Result<Outcome> {
	let data = unsafe { OleGetClipboard() }?;
	let paths = dropped_files(&data);
	if paths.is_empty() {
		return Ok(Outcome::default());
	}
	let away = wants_move(&data);
	drop(data);
	let outcome = transfer(&paths, folder, away)?;
	if away && !outcome.aborted {
		// 剪切的只能粘贴一次。
		let _ = unsafe { OleSetClipboard(None) };
	}
	Ok(outcome)
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn tasks_and_outcomes_survive_the_pipe() {
		let task = Task::Delete { paths: vec!["C:\\甲 乙.txt".into()], erase: true, confirmed: false };
		assert_eq!(serde_json::from_str::<Task>(&serde_json::to_string(&task).unwrap()).unwrap(), task);
		let outcome = Outcome { made: vec![("C:\\甲".into(), "D:\\甲 (2)".into())], aborted: true, error: None };
		assert_eq!(serde_json::from_str::<Outcome>(&serde_json::to_string(&outcome).unwrap()).unwrap(), outcome);
	}

	#[test]
	fn names_that_are_not_unicode_survive() {
		use std::os::windows::ffi::OsStringExt;
		let odd = PathBuf::from(std::ffi::OsString::from_wide(&[0x43, 0x3A, 0x5C, 0xD800, 0x61]));
		assert!(odd.to_str().is_none());
		let task = Task::Move { paths: vec![odd.clone()], folder: odd };
		assert_eq!(serde_json::from_str::<Task>(&serde_json::to_string(&task).unwrap()).unwrap(), task);
	}

	#[test]
	fn a_cut_is_told_from_a_copy() {
		unsafe { OleInitialize(None) }.unwrap();
		let here = [std::env::temp_dir()];
		assert!(wants_move(&marked(&here, DROPEFFECT_MOVE).unwrap()));
		assert!(!wants_move(&marked(&here, DROPEFFECT_COPY | DROPEFFECT_LINK).unwrap()));
		assert!(!wants_move(&data_object(&here).unwrap()));
	}

	#[test]
	fn unused_names_count_up() {
		let folder = std::env::temp_dir().join(format!("partita-unused-{}", std::process::id()));
		std::fs::create_dir_all(&folder).unwrap();
		assert_eq!(unused(&folder, "新建", ""), folder.join("新建"));
		std::fs::create_dir(folder.join("新建")).unwrap();
		std::fs::create_dir(folder.join("新建 (2)")).unwrap();
		assert_eq!(unused(&folder, "新建", ""), folder.join("新建 (3)"));
		std::fs::remove_dir_all(&folder).unwrap();
	}
}
