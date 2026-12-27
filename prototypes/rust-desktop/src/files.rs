//! 在后台线程里列文件，让辅助进程取名称和图标，并盯着文件夹的变动。界面线程只收结果。

use std::cmp::Ordering;
use std::collections::{BTreeMap, HashMap};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::os::windows::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::SystemTime;

use windows::Win32::Foundation::{CloseHandle, HANDLE, WAIT_OBJECT_0, WAIT_TIMEOUT};
use windows::Win32::Storage::FileSystem::{
	FILE_ATTRIBUTE_HIDDEN, FILE_ATTRIBUTE_SYSTEM, FILE_NOTIFY_CHANGE_DIR_NAME, FILE_NOTIFY_CHANGE_FILE_NAME, FILE_NOTIFY_CHANGE_LAST_WRITE, FindCloseChangeNotification,
	FindFirstChangeNotificationW, FindNextChangeNotification,
};
use windows::Win32::System::Threading::{CreateEventW, GetCurrentThread, INFINITE, SetEvent, SetThreadPriority, THREAD_PRIORITY_BELOW_NORMAL, WaitForMultipleObjects};
use windows::Win32::UI::Shell::StrCmpLogicalW;
use windows::core::{HSTRING, Result};

use crate::desktop::agent::Event;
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
	pub folder: bool,
	pub size: u64,
	pub modified: SystemTime,
}

/// 界面线程让后台线程做的事。
pub enum Request {
	/// 列出并盯着一个文件夹，图标的边长是 `size`。
	Watch { group: usize, folder: PathBuf, size: i32 },
	/// 不再盯着。
	#[expect(dead_code, reason = "删除分区时用，下一步接上")]
	Forget(usize),
	/// 取桌面上这些项目的图标，后一项是不是文件夹。
	Icons { size: i32, items: Vec<(PathBuf, bool)> },
}

/// 图标是给谁取的。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Owner {
	/// 第几个分区，映射文件夹的。
	Group(usize),
	/// 桌面上的项目，散放着或者在桌面分区里。
	Desktop,
}

/// 后台线程交给界面线程的结果。
pub enum Update {
	Listing { group: usize, entries: Vec<Entry> },
	/// 一个图标，边长是 `size`、预乘透明度的像素和它的主色。`key` 相同就是同一张图。
	Icon { owner: Owner, path: PathBuf, size: i32, key: u64, pixels: Vec<u8>, tint: [f32; 3] },
	/// 这一批都处理完了，到现在为止做完了几个要求。
	Done { answered: usize, loaded: usize, failed: usize, seconds: f64 },
	/// 右键菜单或移动复制的子进程结束了。
	Finished { kind: Kind, ok: bool, seconds: f64 },
	/// 桌面助手说的话，空的是它没了。前一项是第几次启动的助手。
	Desktop(usize, Option<Event>),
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
	requests: Sender<Request>,
	asked: HANDLE,
	/// 提过几个要求，和 [`Update::Done`] 里做完的个数对照。
	count: usize,
}

impl Watcher {
	pub fn ask(&mut self, request: Request) {
		self.count += 1;
		// 后台线程只会和进程一起结束。
		let _ = self.requests.send(request);
		let _ = unsafe { SetEvent(self.asked) };
	}

	/// 提过的要求是不是还没有做完。
	pub fn waiting(&self, answered: usize) -> bool {
		answered < self.count
	}
}

/// 把 `root` 下的每个子文件夹当成一个分区，内容留空，等后台线程来填。
pub fn groups(root: &Path, most: usize) -> std::io::Result<Vec<Group>> {
	let mut folders: Vec<PathBuf> = std::fs::read_dir(root)?.flatten().filter(|e| e.metadata().is_ok_and(|m| m.is_dir() && !hidden(&m))).map(|e| e.path()).collect();
	folders.sort_by(|a, b| compare_names(&file_name(a), &file_name(b)));
	if folders.len() > most {
		log(format_args!("有 {} 个子文件夹，只显示前 {most} 个", folders.len()));
		folders.truncate(most);
	}
	Ok(folders.into_iter().map(|folder| Group { title: file_name(&folder), folder: Some(folder), ..Default::default() }).collect())
}

/// 启动后台线程，等 [`Watcher::ask`] 给它事做。
pub fn start() -> Result<Watcher> {
	let (sender, updates) = channel();
	let (requests, wanted) = channel();
	let (ready, asked) = unsafe { (CreateEventW(None, false, false, None)?, CreateEventW(None, false, false, None)?) };
	let reporter = Reporter { sender, ready: ready.0 as isize };
	let (own, event) = (reporter.clone(), asked.0 as isize);
	std::thread::Builder::new()
		.name("files".to_owned())
		.spawn(move || {
			let worker = Worker { wanted, asked: event, folders: BTreeMap::new(), reporter: own, known: HashMap::new(), helper: None, answered: 0 };
			let _ = worker.run();
		})
		.expect("系统无法创建线程");
	Ok(Watcher { updates, ready, reporter, requests, asked, count: 0 })
}

struct Worker {
	wanted: Receiver<Request>,
	/// 有新要求时置位。
	asked: isize,
	folders: BTreeMap<usize, Folder>,
	reporter: Reporter,
	/// 映射文件夹里见过的文件。
	known: HashMap<PathBuf, Known>,
	helper: Option<Helper>,
	answered: usize,
}

struct Folder {
	path: PathBuf,
	size: i32,
	/// 盯着变动的句柄，文件夹没了或者盯不了时为空。
	watch: Option<HANDLE>,
}

impl Drop for Folder {
	fn drop(&mut self) {
		if let Some(watch) = self.watch {
			let _ = unsafe { FindCloseChangeNotification(watch) };
		}
	}
}

struct Known {
	name: String,
	/// 取图标时文件的修改时间，没变就不重取。还没取到时为空。
	icon_of: Option<SystemTime>,
}

/// 要取的一个图标，最后一项是文件的修改时间，桌面上的项目不记。
type Wanted = (Owner, PathBuf, bool, i32, Option<SystemTime>);

impl Worker {
	/// 界面线程已经退出时返回错误。
	fn run(mut self) -> std::result::Result<(), ()> {
		// 晚一点显示出来没关系，不能和画面抢处理器。
		let _ = unsafe { SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_BELOW_NORMAL) };
		loop {
			let mut changed = self.wait(if self.helper.is_some() { HELPER_IDLE_MS } else { INFINITE });
			let (mut icons, mut asked) = (Vec::new(), false);
			for request in std::iter::from_fn(|| self.wanted.try_recv().ok()).collect::<Vec<_>>() {
				asked = true;
				self.answered += 1;
				match request {
					Request::Watch { group, folder, size } => {
						// 先开始盯着再列，中间的变动才不会漏。
						let watch = watch(&folder).inspect_err(|error| log(format_args!("第 {} 个分区的文件夹无法监视：{error}", group + 1))).ok();
						self.folders.insert(group, Folder { path: folder, size, watch });
						changed.push(group);
					}
					Request::Forget(group) => {
						self.folders.remove(&group);
						changed.retain(|&g| g != group);
					}
					Request::Icons { size, items } => icons.extend(items.into_iter().map(|(path, folder)| (Owner::Desktop, path, folder, size, None))),
				}
			}
			if changed.is_empty() && !asked {
				if let Some(helper) = self.helper.take() {
					log(format_args!("辅助进程空闲后退出，退出前私有内存 {:.1} MB", helper.memory()));
				}
				continue;
			}
			self.refresh(&changed, icons)?;
		}
	}

	/// 等到有新要求，或者有文件夹变动并安静下来，返回变动的分区。`idle_ms` 里什么也没有时返回空。
	fn wait(&mut self, idle_ms: u32) -> Vec<usize> {
		let mut changed: Vec<usize> = Vec::new();
		let mut first = 0.0;
		loop {
			// 一次最多等 64 个。
			let watched: Vec<(usize, HANDLE)> = self.folders.iter().filter_map(|(&group, f)| Some((group, f.watch?))).take(63).collect();
			let handles: Vec<HANDLE> = [HANDLE(self.asked as *mut _)].into_iter().chain(watched.iter().map(|w| w.1)).collect();
			let result = unsafe { WaitForMultipleObjects(&handles, false, if changed.is_empty() { idle_ms } else { QUIET_MS }) };
			let index = result.0.wrapping_sub(WAIT_OBJECT_0.0) as usize;
			if index == 0 || result == WAIT_TIMEOUT {
				return changed;
			}
			let Some(&(group, handle)) = watched.get(index - 1) else {
				log("等待文件夹变动失败，不再自动刷新");
				self.folders.values_mut().for_each(|f| f.watch = None);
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
				self.folders.entry(group).and_modify(|f| f.watch = None);
			}
			if (now() - first) * 1000.0 >= LONGEST_MS {
				return changed;
			}
		}
	}

	/// 重列这些分区，再取新文件和改过的文件的图标，最后取 `wanted` 里的。
	fn refresh(&mut self, changed: &[usize], extra: Vec<Wanted>) -> std::result::Result<(), ()> {
		let start = now();
		let mut wanted: Vec<Wanted> = Vec::new();
		for &group in changed {
			let Some((folder, size)) = self.folders.get(&group).map(|f| (f.path.clone(), f.size)) else {
				continue;
			};
			let files = list(&folder);
			self.known.retain(|path, _| path.parent() != Some(&folder) || files.iter().any(|f| f.path == *path));
			for f in &files {
				if !self.known.contains_key(&f.path) {
					let name = self.ask(|helper| helper.name(&f.path)).unwrap_or_else(|| file_name(&f.path));
					self.known.insert(f.path.clone(), Known { name, icon_of: None });
				}
			}
			let entries = files.iter().map(|f| Entry { name: self.known[&f.path].name.clone(), path: f.path.clone(), folder: f.folder, size: f.size, modified: f.modified }).collect();
			self.reporter.send(Update::Listing { group, entries })?;
			wanted.extend(files.into_iter().filter(|f| self.known[&f.path].icon_of != Some(f.modified)).map(|f| (Owner::Group(group), f.path, f.folder, size, Some(f.modified))));
		}
		let (mut loaded, mut failed) = (0, 0);
		for (owner, path, folder, size, modified) in wanted.into_iter().chain(extra) {
			let Some(pixels) = self.ask(|helper| helper.icon(&path, folder, size)) else {
				// 不记下来，下次变动时再试。文件可能刚好被删掉，不算异常。
				failed += 1;
				continue;
			};
			loaded += 1;
			if modified.is_some()
				&& let Some(known) = self.known.get_mut(&path)
			{
				known.icon_of = modified;
			}
			let mut hasher = DefaultHasher::new();
			pixels.hash(&mut hasher);
			self.reporter.send(Update::Icon { owner, path, size, key: hasher.finish(), tint: main_color(&pixels), pixels })?;
		}
		self.reporter.send(Update::Done { answered: self.answered, loaded, failed, seconds: now() - start })
	}

	/// 问一次辅助进程，没有就先启动。它中途出错时换一个新的，这个文件当作取不到，不反复试。
	fn ask<T>(&mut self, question: impl FnOnce(&mut Helper) -> std::io::Result<Option<T>>) -> Option<T> {
		if self.helper.is_none() {
			match Helper::start() {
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

fn watch(folder: &Path) -> Result<HANDLE> {
	let kinds = FILE_NOTIFY_CHANGE_FILE_NAME | FILE_NOTIFY_CHANGE_DIR_NAME | FILE_NOTIFY_CHANGE_LAST_WRITE;
	unsafe { FindFirstChangeNotificationW(&HSTRING::from(folder), false, kinds) }
}

struct File {
	path: PathBuf,
	modified: SystemTime,
	folder: bool,
	size: u64,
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
	visible.map(|(path, data)| File { path, modified: data.modified().unwrap_or(SystemTime::UNIX_EPOCH), folder: data.is_dir(), size: data.len() }).collect()
}

fn hidden(data: &std::fs::Metadata) -> bool {
	data.file_attributes() & (FILE_ATTRIBUTE_HIDDEN.0 | FILE_ATTRIBUTE_SYSTEM.0) != 0
}

fn file_name(path: &Path) -> String {
	path.file_name().unwrap_or_default().to_string_lossy().into_owned()
}

pub fn compare_names(a: &str, b: &str) -> Ordering {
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
