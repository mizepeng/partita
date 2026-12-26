//! 在后台线程里列文件，让辅助进程取名称和图标，并盯着文件夹的变动。界面线程只收结果。

use std::cmp::Ordering;
use std::collections::HashMap;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::os::windows::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::{Duration, SystemTime};

use windows::Win32::Foundation::{CloseHandle, HANDLE, WAIT_OBJECT_0, WAIT_TIMEOUT};
use windows::Win32::Storage::FileSystem::{
	FILE_ATTRIBUTE_HIDDEN, FILE_ATTRIBUTE_SYSTEM, FILE_NOTIFY_CHANGE_DIR_NAME, FILE_NOTIFY_CHANGE_FILE_NAME, FILE_NOTIFY_CHANGE_LAST_WRITE, FindCloseChangeNotification,
	FindFirstChangeNotificationW, FindNextChangeNotification,
};
use windows::Win32::System::Threading::{CreateEventW, GetCurrentThread, INFINITE, SetEvent, SetThreadPriority, THREAD_PRIORITY_BELOW_NORMAL, WaitForMultipleObjects};
use windows::Win32::UI::Shell::StrCmpLogicalW;
use windows::core::{HSTRING, Result};

use crate::helper::Helper;
use crate::jobs::Kind;
use crate::metrics::{log, now};
use crate::motion::main_color;
use crate::scene::Group;

/// 文件连着变动时，安静这么久才重列一次；一直不安静也最多等 `LONGEST_MS`。
const QUIET_MS: u32 = 80;
const LONGEST_MS: f64 = 400.0;

/// 这么久没有新的变动，就让辅助进程退出。
const HELPER_IDLE_MS: u32 = 5000;

pub struct Entry {
	pub name: String,
	pub path: PathBuf,
}

/// 后台线程交给界面线程的结果。`group` 是第几个分区。
pub enum Update {
	Listing { group: usize, entries: Vec<Entry> },
	/// 一个图标，边长固定、预乘透明度的像素和它的主色。`key` 相同就是同一张图。
	Icon { group: usize, path: PathBuf, key: u64, pixels: Vec<u8>, tint: [f32; 3] },
	/// 这一批都处理完了。
	Done { loaded: usize, failed: usize, seconds: f64 },
	/// 右键菜单或移动复制的子进程结束了。
	Finished { kind: Kind, ok: bool, seconds: f64 },
}

/// 后台线程用它把结果交给界面线程。
#[derive(Clone)]
pub struct Reporter {
	sender: Sender<Update>,
	/// 句柄只是一个编号，进程结束前一直有效，可以交给别的线程用。
	ready: isize,
}

impl Reporter {
	pub fn send(&self, update: Update) -> std::result::Result<(), ()> {
		self.sender.send(update).map_err(|_| ())?;
		let _ = unsafe { SetEvent(HANDLE(self.ready as *mut _)) };
		Ok(())
	}
}

pub struct Watcher {
	pub updates: Receiver<Update>,
	/// 有新结果时置位，给界面线程的等待用。
	pub ready: HANDLE,
	pub reporter: Reporter,
}

/// 把 `root` 下的每个子文件夹当成一个分区，内容留空，等后台线程来填。
pub fn groups(root: &Path, most: usize) -> std::io::Result<Vec<Group>> {
	let mut folders: Vec<PathBuf> = std::fs::read_dir(root)?.flatten().filter(|e| e.metadata().is_ok_and(|m| m.is_dir() && !hidden(&m))).map(|e| e.path()).collect();
	folders.sort_by(|a, b| compare_names(&file_name(a), &file_name(b)));
	if folders.len() > most {
		log(format_args!("有 {} 个子文件夹，只显示前 {most} 个", folders.len()));
		folders.truncate(most);
	}
	Ok(folders.into_iter().map(|folder| Group { title: file_name(&folder), folder: Some(folder), items: Vec::new() }).collect())
}

/// 开始列出并盯着这些文件夹。`size` 是图标边长。
pub fn watch(folders: Vec<PathBuf>, size: i32) -> Result<Watcher> {
	let (sender, updates) = channel();
	let ready = unsafe { CreateEventW(None, false, false, None)? };
	let reporter = Reporter { sender, ready: ready.0 as isize };
	let own = reporter.clone();
	std::thread::Builder::new()
		.name("files".to_owned())
		.spawn(move || {
			let worker = Worker { folders, size, reporter: own, known: HashMap::new(), helper: None };
			worker.run();
		})
		.expect("系统无法创建线程");
	Ok(Watcher { updates, ready, reporter })
}

struct Worker {
	folders: Vec<PathBuf>,
	size: i32,
	reporter: Reporter,
	/// 见过的文件。
	known: HashMap<PathBuf, Known>,
	helper: Option<Helper>,
}

struct Known {
	name: String,
	/// 取图标时文件的修改时间，没变就不重取。还没取到时为空。
	icon_of: Option<SystemTime>,
}

impl Worker {
	fn run(mut self) {
		// 晚一点显示出来没关系，不能和画面抢处理器。
		let _ = unsafe { SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_BELOW_NORMAL) };
		// 先开始盯着再列，中间的变动才不会漏。
		let mut watches: Vec<(usize, HANDLE)> = Vec::new();
		for (group, folder) in self.folders.iter().enumerate() {
			let kinds = FILE_NOTIFY_CHANGE_FILE_NAME | FILE_NOTIFY_CHANGE_DIR_NAME | FILE_NOTIFY_CHANGE_LAST_WRITE;
			match unsafe { FindFirstChangeNotificationW(&HSTRING::from(folder.as_path()), false, kinds) } {
				Ok(handle) => watches.push((group, handle)),
				Err(error) => log(format_args!("第 {} 个分区的文件夹无法监视：{error}", group + 1)),
			}
		}
		let mut changed: Vec<usize> = (0..self.folders.len()).collect();
		loop {
			if self.refresh(&changed).is_err() {
				// 界面线程已经退出。
				return;
			}
			changed = loop {
				let changed = wait_for_changes(&mut watches, if self.helper.is_some() { HELPER_IDLE_MS } else { INFINITE });
				if !changed.is_empty() {
					break changed;
				}
				if let Some(helper) = self.helper.take() {
					log(format_args!("辅助进程空闲后退出，退出前私有内存 {:.1} MB", helper.memory()));
				}
			};
		}
	}

	/// 重列这些分区，再取新文件和改过的文件的图标。
	fn refresh(&mut self, changed: &[usize]) -> std::result::Result<(), ()> {
		let start = now();
		let mut wanted: Vec<(usize, File)> = Vec::new();
		for &group in changed {
			let folder = self.folders[group].clone();
			let mut files = list(&folder);
			self.known.retain(|path, _| path.parent() != Some(&folder) || files.iter().any(|f| f.path == *path));
			for f in &files {
				if !self.known.contains_key(&f.path) {
					let name = self.ask(|helper| helper.name(&f.path)).unwrap_or_else(|| file_name(&f.path));
					self.known.insert(f.path.clone(), Known { name, icon_of: None });
				}
			}
			// 文件夹在前，再按名称排，数字按大小比。
			files.sort_by(|a, b| b.folder.cmp(&a.folder).then_with(|| compare_names(&self.known[&a.path].name, &self.known[&b.path].name)));
			let entries = files.iter().map(|f| Entry { name: self.known[&f.path].name.clone(), path: f.path.clone() }).collect();
			self.reporter.send(Update::Listing { group, entries })?;
			wanted.extend(files.into_iter().filter(|f| self.known[&f.path].icon_of != Some(f.modified)).map(|f| (group, f)));
		}
		let (mut loaded, mut failed) = (0, 0);
		for (group, File { path, modified, folder }) in wanted {
			let Some(pixels) = self.ask(|helper| helper.icon(&path, folder)) else {
				// 不记下来，下次变动时再试。文件可能刚好被删掉，不算异常。
				failed += 1;
				continue;
			};
			loaded += 1;
			if let Some(known) = self.known.get_mut(&path) {
				known.icon_of = Some(modified);
			}
			let mut hasher = DefaultHasher::new();
			pixels.hash(&mut hasher);
			self.reporter.send(Update::Icon { group, path, key: hasher.finish(), tint: main_color(&pixels), pixels })?;
		}
		self.reporter.send(Update::Done { loaded, failed, seconds: now() - start })
	}

	/// 问一次辅助进程，没有就先启动。它中途出错时换一个新的，这个文件当作取不到，不反复试。
	fn ask<T>(&mut self, question: impl FnOnce(&mut Helper) -> std::io::Result<Option<T>>) -> Option<T> {
		if self.helper.is_none() {
			match Helper::start(self.size) {
				Ok(helper) => self.helper = Some(helper),
				Err(error) => {
					log(format_args!("启动辅助进程失败：{error}"));
					return None;
				}
			}
		}
		match question(self.helper.as_mut()?) {
			Ok(answer) => answer,
			Err(error) => {
				log(format_args!("辅助进程中断，下次重新启动：{error}"));
				self.helper = None;
				None
			}
		}
	}
}

/// 等到有文件夹变动并安静下来，返回变动的分区。`idle_ms` 里一直没有变动就返回空。
fn wait_for_changes(watches: &mut Vec<(usize, HANDLE)>, idle_ms: u32) -> Vec<usize> {
	let mut changed: Vec<usize> = Vec::new();
	let mut first = 0.0;
	loop {
		let handles: Vec<HANDLE> = watches.iter().map(|w| w.1).collect();
		let timeout = if changed.is_empty() { idle_ms } else { QUIET_MS };
		if handles.is_empty() {
			// 没有可盯的文件夹了。空的等待会立刻报错返回，不能拿来循环。
			std::thread::sleep(Duration::from_millis(timeout.into()));
			return changed;
		}
		let result = unsafe { WaitForMultipleObjects(&handles, false, timeout) };
		if result == WAIT_TIMEOUT {
			return changed;
		}
		let index = (result.0 - WAIT_OBJECT_0.0) as usize;
		let Some(&(group, handle)) = watches.get(index) else {
			log("等待文件夹变动失败，不再自动刷新");
			watches.clear();
			continue;
		};
		if changed.is_empty() {
			first = now();
		}
		if !changed.contains(&group) {
			changed.push(group);
		}
		if unsafe { FindNextChangeNotification(handle) }.is_err() {
			// 文件夹本身被删掉了。不拿掉的话这个句柄会一直是有信号的状态。
			let _ = unsafe { FindCloseChangeNotification(handle) };
			watches.remove(index);
		}
		if (now() - first) * 1000.0 >= LONGEST_MS {
			return changed;
		}
	}
}

struct File {
	path: PathBuf,
	modified: SystemTime,
	folder: bool,
}

/// 列出文件夹里看得见的内容，不分先后。
fn list(folder: &Path) -> Vec<File> {
	let found = match std::fs::read_dir(folder) {
		Ok(found) => found,
		Err(error) => {
			log(format_args!("列文件夹失败：{error}"));
			return Vec::new();
		}
	};
	let visible = found.flatten().filter_map(|e| Some((e.path(), e.metadata().ok().filter(|m| !hidden(m))?)));
	visible.map(|(path, data)| File { path, modified: data.modified().unwrap_or(SystemTime::UNIX_EPOCH), folder: data.is_dir() }).collect()
}

fn hidden(data: &std::fs::Metadata) -> bool {
	data.file_attributes() & (FILE_ATTRIBUTE_HIDDEN.0 | FILE_ATTRIBUTE_SYSTEM.0) != 0
}

fn file_name(path: &Path) -> String {
	path.file_name().unwrap_or_default().to_string_lossy().into_owned()
}

fn compare_names(a: &str, b: &str) -> Ordering {
	unsafe { StrCmpLogicalW(&HSTRING::from(a), &HSTRING::from(b)) }.cmp(&0)
}

impl Drop for Watcher {
	fn drop(&mut self) {
		// 后台线程随进程一起结束，它最多再往这个编号置位一次，失败也没有影响。
		let _ = unsafe { CloseHandle(self.ready) };
	}
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn numbers_in_names_sort_by_value() {
		assert_eq!(compare_names("文件 2", "文件 10"), Ordering::Less);
		assert_eq!(compare_names("b", "a"), Ordering::Greater);
	}
}
