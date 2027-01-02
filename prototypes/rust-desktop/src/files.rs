//! 在后台线程里列文件，让辅助进程取名称和图标，并盯着文件夹的变动。界面线程只收结果。

use std::cmp::Ordering;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::os::windows::ffi::OsStrExt;
use std::os::windows::fs::{MetadataExt, OpenOptionsExt};
use std::os::windows::io::AsRawHandle;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::SystemTime;

use windows::Win32::Foundation::{CloseHandle, HANDLE, WAIT_OBJECT_0, WAIT_TIMEOUT};
use windows::Win32::Storage::FileSystem::{FILE_ATTRIBUTE_DIRECTORY, FILE_ATTRIBUTE_HIDDEN, FILE_ATTRIBUTE_SYSTEM, FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_REPARSE_POINT, FILE_FLAGS_AND_ATTRIBUTES};
use windows::Win32::System::IO::DeviceIoControl;
use windows::Win32::System::Registry::HKEY_CURRENT_USER;
use windows::Win32::System::Threading::{CreateEventW, INFINITE, SetEvent, WaitForMultipleObjects};
use windows::Win32::UI::Shell::StrCmpLogicalW;
use windows::core::{HSTRING, Result, w};

use crate::app::Shift;
use crate::ask::Answer;
use crate::badges::{Looks, Stale};
use crate::desktop::agent::Event;
use crate::desktop::folder::Watch;
use crate::helper::Helper;
use crate::hook::Seen;
use crate::jobs::Kind;
use crate::menu::Choice;
use crate::metrics::{log, now};
use crate::motion::main_color;
use crate::operate::Outcome;
use crate::panel::Said;
use crate::registry;
use crate::scene::Group;
use crate::settings::AppSettings;
use crate::settings::rules::SmartFilter;
use crate::text::fold;

/// 文件连着变动时，安静这么久才重列一次；一直不安静也最多等 `LONGEST_MS`。
const QUIET_MS: u32 = 80;
const LONGEST_MS: f64 = 400.0;

/// 这么久没有新的变动，就让辅助进程退出。
const HELPER_IDLE_MS: u32 = 5000;

/// 图标没取到时隔这么多秒再试，最多再试这么多次。
const TRY_AGAIN: f64 = 1.0;
const MOST_TRIES: u32 = 2;

pub struct Entry {
	pub name: String,
	pub path: PathBuf,
	pub folder: bool,
	pub size: u64,
	pub modified: SystemTime,
	/// 有隐藏属性。
	pub hidden: bool,
}

/// 界面线程让后台线程做的事。
pub enum Request {
	/// 列出并盯着一个文件夹，图标的边长是 `size`。`by_kind` 见 [`Request::ByKind`]。
	Watch { group: usize, folder: PathBuf, size: i32, listing: Listing, by_kind: bool },
	/// 第几个分区要按类型排，以后列出来之前先把里面的类型都问好。
	ByKind(usize),
	/// 问 `folder` 里叫这些名称的文件哪些已经没了，文件夹也读不到时不算。
	Lost { group: usize, folder: PathBuf, names: Vec<String> },
	/// 不再盯着。
	Forget(usize),
	/// 问这些类型叫什么，每项见 [`kind_key`]。
	Kinds(Vec<String>),
	/// 取这些边长的文件夹图标，放在映射分区的标题前面。
	Titles(Vec<i32>),
	/// 取桌面上这些项目的图标，后一项是不是文件夹。
	Icons { size: i32, items: Vec<(PathBuf, bool)> },
	/// 以后按这一套取图标，映射文件夹里的全部重取。桌面上的由界面线程另外再要。
	Looks(Looks),
	/// 映射文件夹里的这些图标重新取。
	Again(Stale),
	/// 看看这些项目是什么，整理时按规则归类用。
	Survey { paths: Vec<PathBuf>, purpose: Purpose },
}

/// 为什么要看这些项目。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Purpose {
	/// 一键整理。
	Tidy,
	/// 自动整理新文件，还要看内容变没变。
	New,
	/// 给第几个分区添加整理规则。
	Rule(usize),
}

/// 一个还在的项目，归类要用的信息。
#[derive(Clone, Debug, PartialEq)]
pub struct Fact {
	pub path: PathBuf,
	pub folder: bool,
	/// 有隐藏或者系统属性。
	pub hidden: bool,
	pub created: Option<SystemTime>,
	/// 内容指纹。文件是大小和修改时间，文件夹是里面全部东西的个数、最新修改时间和总大小。读不出来时为空。
	pub print: Option<String>,
	/// 快捷方式的目标，`.url` 是网址。
	pub target: Option<String>,
}

/// 文件夹里哪些要列出来。
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Listing {
	/// 隐藏的也列出来。
	pub hidden: bool,
	pub smart: Option<SmartFilter>,
}

impl Listing {
	/// 只看隐藏属性，单有系统属性的照常显示。又隐藏又是系统的，还要资源管理器设成显示受保护的文件。
	fn shows(&self, data: &std::fs::Metadata, protected: bool) -> bool {
		let has = |flag: FILE_FLAGS_AND_ATTRIBUTES| data.file_attributes() & flag.0 != 0;
		!has(FILE_ATTRIBUTE_HIDDEN) || (self.hidden && (protected || !has(FILE_ATTRIBUTE_SYSTEM)))
	}
}

/// 资源管理器设成了显示受保护的系统文件。
fn shows_protected() -> bool {
	registry::number(HKEY_CURRENT_USER, w!(r"Software\Microsoft\Windows\CurrentVersion\Explorer\Advanced"), w!("ShowSuperHidden")).is_some_and(|v| v != 0)
}

/// 不指哪一个，只说是文件夹。
pub const ANY_FOLDER: &str = "\\";

/// 同一种类型的文件只问一次名称：文件夹是 [`ANY_FOLDER`]，其余是小写的扩展名，没有就是空的。
///
/// `.gitignore` 这样以点开头的，资源管理器也把整个名称当成扩展名，和 [`Path::extension`] 不一样。
pub fn kind_key(path: &Path, folder: bool) -> String {
	if folder {
		return ANY_FOLDER.to_owned();
	}
	let name = path.file_name().unwrap_or_default().to_string_lossy();
	name.rfind('.').map_or_else(String::new, |dot| name[dot..].to_lowercase())
}

/// 建一个指向 `target` 的联接，只给检查用。
///
/// 不用 `cmd` 的 `mklink`：本程序没有控制台，启动命令行程序时系统会给它开一个终端窗口，弹到用户面前。
pub fn make_junction(link: &Path, target: &Path) -> std::io::Result<()> {
	const SET_REPARSE_POINT: u32 = 0x0009_00A4;
	const MOUNT_POINT: u32 = 0xA000_0003;
	let target = std::path::absolute(target)?;
	let wide = |text: std::ffi::OsString| text.encode_wide().collect::<Vec<u16>>();
	let (real, shown) = (wide([r"\??\".as_ref(), target.as_os_str()].into_iter().collect()), wide(target.into_os_string()));
	let bytes = |units: &[u16]| size_of_val(units) as u16;
	// `REPARSE_DATA_BUFFER`：种类、后面有多长、保留，再是两个名称各在哪里、多长，最后是名称，都以零结尾。
	let fields = [0, bytes(&real), bytes(&real) + 2, bytes(&shown)];
	let data: Vec<u8> = fields.iter().chain(&real).chain(&[0]).chain(&shown).chain(&[0]).flat_map(|u| u.to_le_bytes()).collect();
	let mut buffer = MOUNT_POINT.to_le_bytes().to_vec();
	buffer.extend((data.len() as u32).to_le_bytes());
	buffer.extend(data);
	std::fs::create_dir(link)?;
	let folder = std::fs::OpenOptions::new().write(true).custom_flags((FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT).0).open(link)?;
	unsafe { DeviceIoControl(HANDLE(folder.as_raw_handle()), SET_REPARSE_POINT, Some(buffer.as_ptr().cast()), buffer.len() as u32, None, 0, None, None) }.map_err(|_| std::io::Error::last_os_error())
}

/// 一种类型在资源管理器里的名称。
#[derive(Clone, Debug, Default, PartialEq)]
pub struct KindName {
	pub text: String,
	/// 按类型排时比较它，见 [`crate::collate::Collator::key`]。
	pub rank: Vec<u8>,
}

/// 问到的类型名称，键见 [`kind_key`]。问了还没答的是空的。
pub type Kinds = HashMap<String, Option<KindName>>;

/// 图标是给谁取的。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Owner {
	/// 第几个分区，映射文件夹的。
	Group(usize),
	/// 桌面上的项目，散放着或者在桌面分区里。
	Desktop,
	/// 映射分区的标题。
	Title,
}

/// 后台线程交给界面线程的结果。
pub enum Update {
	/// 第几个更新进程说的话，空的是它结束了。
	Updating(u64, Option<crate::update::Said>),
	/// 第三方的预览工具查得怎么样。
	Tools(crate::tools::Heard),
	/// `folder` 里的内容，`missing` 是文件夹不在了。
	Listing { group: usize, folder: PathBuf, entries: Vec<Entry>, missing: bool },
	/// [`Request::Lost`] 问的里面，这些确实没了。
	Lost { group: usize, folder: PathBuf, names: Vec<String> },
	/// 一种类型的名称。
	Kind { key: String, name: KindName },
	/// 一个图标，边长是 `size`、预乘透明度的像素和它的主色。`key` 相同就是同一张图。
	Icon { owner: Owner, path: PathBuf, size: i32, key: u64, pixels: Vec<u8>, tint: [f32; 3] },
	/// 查完了这些项目，不在了的没有。
	Survey { facts: Vec<Fact>, purpose: Purpose },
	/// 映射的文件夹里有文件改了名，原来的和现在的完整路径。
	Moved(Vec<(PathBuf, PathBuf)>),
	/// 一件文件操作做完了。
	Operated { number: u64, outcome: Outcome },
	/// 剪贴板里剪切的文件，都 [`crate::text::fold`] 过。
	Cut(HashSet<String>),
	/// 这一批都处理完了，到现在为止做完了几个要求。
	Done { answered: usize, loaded: usize, failed: usize, seconds: f64 },
	/// 右键菜单或移动复制的子进程结束了。
	Finished { kind: Kind, ok: bool, seconds: f64 },
	/// 遇到一个认不出来的系统角标，它的序号和这个文件。
	Overlay(i32, PathBuf),
	/// 第几个窗口说的话，空的是它关掉了。
	Panel(u64, Option<Said>),
	/// 预览窗口说的话，前一项是第几次预览。空的是它已经结束。
	Preview(u64, Option<crate::viewer::Said>),
	/// 用户在第几个菜单里选了什么。
	Chosen { menu: u64, choice: Choice },
	/// 用户回答了第几个问题，没有回答是取消了。
	Answered { number: u64, answer: Option<Answer> },
	/// 钩子看到的鼠标和按键。
	Seen(Seen),
	/// 前台或者窗口的层级变了。
	Shifted(Shift),
	/// 没能改开机启动，原因是这个。
	Autostart(String),
	/// 打不开这个项目。
	Unopened { name: String, error: String, searched: bool },
	/// 要打开的磁盘图标，那个磁盘没准备好或者换了。
	DiskChanged,
	/// 文件搜索的子进程说的，前面是第几次启动的。
	Searched(u64, crate::finder::Said),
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
	let mut folders: Vec<PathBuf> = std::fs::read_dir(root)?.flatten().filter(|e| e.metadata().is_ok_and(|m| m.is_dir() && Listing::default().shows(&m, false))).map(|e| e.path()).collect();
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
			let worker = Worker { wanted, asked: event, folders: BTreeMap::new(), reporter: own, known: HashMap::new(), named: HashSet::new(), helper: None, looks: Looks::from(&AppSettings::default()), later: Vec::new(), answered: 0 };
			let _ = worker.run();
		})
		.expect("系统无法创建线程");
	Ok(Watcher { updates, ready, reporter, requests, asked, count: 0 })
}

/// 辅助进程超过几秒才回答就记进日志。
const SLOW: f64 = 3.0;

struct Worker {
	wanted: Receiver<Request>,
	/// 有新要求时置位。
	asked: isize,
	folders: BTreeMap<usize, Folder>,
	reporter: Reporter,
	/// 映射文件夹里见过的文件和它们的显示名称。
	known: HashMap<PathBuf, String>,
	/// 已经告诉过界面线程叫什么的类型。
	named: HashSet<String>,
	helper: Option<Helper>,
	looks: Looks,
	/// 没取到、过一会儿再试的图标，和什么时候试。
	later: Vec<(f64, Wanted)>,
	answered: usize,
}

struct Folder {
	path: PathBuf,
	size: i32,
	listing: Listing,
	by_kind: bool,
	/// 盯着变动，文件夹没了或者盯不了时为空。
	watch: Option<Watch>,
	/// 取过图标的文件和取图标时的修改时间，没变就不重取。
	icons: HashMap<PathBuf, SystemTime>,
}

/// 要取的一个图标。
#[derive(Clone)]
struct Wanted {
	owner: Owner,
	path: PathBuf,
	folder: bool,
	size: i32,
	/// 文件的修改时间，桌面上的项目不记。
	modified: Option<SystemTime>,
	/// 试过几次都没取到。
	tried: u32,
}

impl Worker {
	/// 界面线程已经退出时返回错误。
	fn run(mut self) -> std::result::Result<(), ()> {
		loop {
			let most = if self.helper.is_some() || !self.folders.is_empty() { HELPER_IDLE_MS } else { INFINITE };
			let next = self.later.iter().map(|l| ((l.0 - now()).max(0.0) * 1000.0).ceil() as u32).min();
			let (mut changed, idle) = self.wait(next.map_or(most, |next| next.min(most)));
			let (mut kinds, mut surveys) = (Vec::new(), Vec::new());
			let mut icons: Vec<Wanted> = self.later.extract_if(.., |l| l.0 <= now()).map(|l| l.1).collect();
			let mut asked = !icons.is_empty();
			let idle = idle && !asked;
			for request in std::iter::from_fn(|| self.wanted.try_recv().ok()).collect::<Vec<_>>() {
				asked = true;
				self.answered += 1;
				match request {
					Request::Watch { group, folder, size, listing, by_kind } => {
						// 先开始盯着再列，中间的变动才不会漏。
						let watch = Watch::open(&folder).inspect_err(|error| log(format_args!("第 {} 个分区的文件夹无法监视：{error}", group + 1))).ok();
						// 换了边长或者文件夹，图标要全部重取。
						let icons = self.folders.remove(&group).filter(|f| f.size == size && f.path == folder).map(|mut f| std::mem::take(&mut f.icons)).unwrap_or_default();
						self.folders.insert(group, Folder { path: folder, size, listing, by_kind, watch, icons });
						if !changed.contains(&group) {
							changed.push(group);
						}
					}
					Request::ByKind(group) => {
						if let Some(folder) = self.folders.get_mut(&group) {
							folder.by_kind = true;
						}
					}
					Request::Lost { group, folder, mut names } => {
						names.retain(|name| !exists(&folder.join(name)));
						if !names.is_empty() && std::fs::read_dir(&folder).is_ok() {
							self.reporter.send(Update::Lost { group, folder, names })?;
						}
					}
					Request::Forget(group) => {
						if let Some(old) = self.folders.remove(&group) {
							self.known.retain(|path, _| path.parent() != Some(&old.path));
						}
						changed.retain(|&g| g != group);
					}
					Request::Kinds(keys) => kinds.extend(keys),
					Request::Titles(sizes) => icons.extend(sizes.into_iter().map(|size| Wanted { owner: Owner::Title, path: PathBuf::from(ANY_FOLDER), folder: true, size, modified: None, tried: 0 })),
					Request::Icons { size, items } => {
						icons.extend(items.into_iter().map(|(path, folder)| Wanted { owner: Owner::Desktop, path, folder, size, modified: None, tried: 0 }));
					}
					Request::Looks(looks) => {
						// 换一个新的辅助进程，不再用的角标扩展也就卸载了。
						if self.looks != looks {
							(self.looks, self.helper) = (looks, None);
							self.forget_icons(&Stale::All, &mut changed);
						}
					}
					Request::Again(stale) => self.forget_icons(&stale, &mut changed),
					Request::Survey { paths, purpose } => surveys.push((paths, purpose)),
				}
			}
			if idle {
				for (&group, folder) in &mut self.folders {
					if folder.watch.is_none() {
						// 没了的文件夹可能又回来了，移动硬盘插上、网络恢复都会这样。
						folder.watch = Watch::open(&folder.path).ok();
						if folder.watch.is_some() {
							changed.push(group);
						}
					} else if !folder.path.is_dir() {
						// 文件夹改了名或者被挪走时，盯着它的句柄不会有动静。
						folder.watch = None;
						changed.push(group);
					}
				}
			}
			if changed.is_empty() && !asked {
				// 要求已经在上一轮一起做完时，也会白醒一次。
				if let Some(helper) = self.helper.take_if(|_| idle) {
					log(format_args!("辅助进程空闲后退出，退出前私有内存 {:.1} MB", helper.memory()));
				}
				continue;
			}
			for key in kinds {
				self.name_kind(key)?;
			}
			for (paths, purpose) in surveys {
				let facts = paths.into_iter().filter_map(|path| self.look_at(path, purpose == Purpose::New)).collect();
				self.reporter.send(Update::Survey { facts, purpose })?;
			}
			self.refresh(&changed, icons)?;
		}
	}

	/// 等到有新要求，或者有文件夹变动并安静下来，返回变动的分区，和是不是等满了 `idle_ms` 也什么都没有。
	fn wait(&mut self, idle_ms: u32) -> (Vec<usize>, bool) {
		let mut changed: Vec<usize> = Vec::new();
		let mut first = 0.0;
		loop {
			// 一次最多等 64 个。
			let watched: Vec<(usize, HANDLE)> = self.folders.iter().filter_map(|(&group, f)| Some((group, f.watch.as_ref()?.ready))).take(63).collect();
			let handles: Vec<HANDLE> = [HANDLE(self.asked as *mut _)].into_iter().chain(watched.iter().map(|w| w.1)).collect();
			let result = unsafe { WaitForMultipleObjects(&handles, false, if changed.is_empty() { idle_ms } else { QUIET_MS }) };
			let index = result.0.wrapping_sub(WAIT_OBJECT_0.0) as usize;
			if index == 0 || result == WAIT_TIMEOUT {
				let idle = changed.is_empty() && result == WAIT_TIMEOUT;
				return (changed, idle);
			}
			let Some(&(group, _)) = watched.get(index - 1) else {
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
			let folder = self.folders.get_mut(&group).expect("刚列出来的");
			match folder.watch.as_mut().map(Watch::take) {
				Some(Ok(changes)) if !changes.renamed.is_empty() => {
					let _ = self.reporter.send(Update::Moved(changes.renamed));
				}
				// 文件夹本身被删掉了。不拿掉的话这个句柄会一直是有信号的状态。
				Some(Err(_)) => folder.watch = None,
				_ => {}
			}
			if (now() - first) * 1000.0 >= LONGEST_MS {
				return (changed, false);
			}
		}
	}

	/// 问一种类型叫什么，告诉界面线程。只按扩展名问，不碰文件，网络盘断了也不会卡住。
	fn name_kind(&mut self, key: String) -> std::result::Result<(), ()> {
		let mut ask = || self.ask(|helper| helper.kind(&key));
		// 答不上来只会是辅助进程没了。再问一次，不然这种文件一直排在最前面。
		let name = ask().or_else(ask).unwrap_or_default();
		self.named.insert(key.clone());
		self.reporter.send(Update::Kind { key, name })
	}

	/// 重列这些分区，再取新文件和改过的文件的图标，最后取 `wanted` 里的。
	fn refresh(&mut self, changed: &[usize], extra: Vec<Wanted>) -> std::result::Result<(), ()> {
		let start = now();
		let mut wanted: Vec<Wanted> = Vec::new();
		for &group in changed {
			let Some(f) = self.folders.get_mut(&group) else {
				continue;
			};
			let (folder, size, listing, by_kind) = (f.path.clone(), f.size, f.listing.clone(), f.by_kind);
			let found = list(&folder, &listing);
			let missing = found.is_none();
			let files = found.unwrap_or_default();
			let there: HashSet<&PathBuf> = files.iter().map(|f| &f.path).collect();
			f.icons.retain(|path, _| there.contains(path));
			for f in &files {
				if !self.known.contains_key(&f.path) {
					let name = self.ask(|helper| helper.name(&f.path)).unwrap_or_else(|| file_name(&f.path));
					self.known.insert(f.path.clone(), name);
				}
			}
			// 先告诉类型再交内容，界面上一次就排好，不会先乱一下。
			if by_kind {
				let kinds: BTreeSet<String> = files.iter().map(|f| kind_key(&f.path, f.folder)).filter(|key| !self.named.contains(key)).collect();
				kinds.into_iter().try_for_each(|key| self.name_kind(key))?;
			}
			let entries = files.iter().map(|f| Entry { name: self.known[&f.path].clone(), path: f.path.clone(), folder: f.folder, size: f.size, modified: f.modified, hidden: f.hidden }).collect();
			self.reporter.send(Update::Listing { group, folder: folder.clone(), entries, missing })?;
			let icons = &self.folders[&group].icons;
			wanted.extend(files.into_iter().filter(|f| icons.get(&f.path) != Some(&f.modified)).map(|f| Wanted {
				owner: Owner::Group(group),
				path: f.path,
				folder: f.folder,
				size,
				modified: Some(f.modified),
				tried: 0,
			}));
		}
		// 只留还显示着的，名称不会越攒越多。
		if !changed.is_empty() {
			let folders: HashSet<&PathBuf> = self.folders.values().map(|f| &f.path).collect();
			let shown: HashSet<&PathBuf> = self.folders.values().flat_map(|f| f.icons.keys()).chain(wanted.iter().map(|w| &w.path)).collect();
			self.known.retain(|path, _| shown.contains(path) && path.parent().is_some_and(|p| folders.contains(&p.to_path_buf())));
		}
		let (mut loaded, mut failed) = (0, 0);
		for one in wanted.into_iter().chain(extra) {
			// 等着再试的时候，分区可能已经换了大小或者没了。
			if let Owner::Group(group) = one.owner
				&& self.folders.get(&group).is_none_or(|f| f.size != one.size)
			{
				continue;
			}
			let pixels = self.ask(|helper| helper.icon(&one.path, one.folder, one.size));
			let Some(pixels) = pixels else {
				// 偶尔会取不到，比如回收站刚由空变满的时候，过一会儿再试。文件可能刚好被删掉，不算异常。
				failed += 1;
				if one.tried < MOST_TRIES && (one.path.to_string_lossy().starts_with("::") || one.path.exists()) {
					self.later.push((now() + TRY_AGAIN, Wanted { tried: one.tried + 1, ..one }));
				}
				continue;
			};
			for (index, path) in self.helper.iter_mut().flat_map(|h| h.strange.drain(..)) {
				self.reporter.send(Update::Overlay(index, path))?;
			}
			loaded += 1;
			let Wanted { owner, path, size, modified, .. } = one;
			if let (Owner::Group(group), Some(modified)) = (owner, modified)
				&& let Some(folder) = self.folders.get_mut(&group)
			{
				folder.icons.insert(path.clone(), modified);
			}
			let mut hasher = DefaultHasher::new();
			pixels.hash(&mut hasher);
			self.reporter.send(Update::Icon { owner, path, size, key: hasher.finish(), tint: main_color(&pixels), pixels })?;
		}
		self.reporter.send(Update::Done { answered: self.answered, loaded, failed, seconds: now() - start })
	}

	/// 忘掉取过的图标，用到它们的分区重新列一遍。新的取到以前仍显示旧的。
	fn forget_icons(&mut self, stale: &Stale, changed: &mut Vec<usize>) {
		for (&group, folder) in &mut self.folders {
			let before = folder.icons.len();
			folder.icons.retain(|path, _| !stale.holds(&fold(&path.to_string_lossy())));
			if folder.icons.len() < before && !changed.contains(&group) {
				changed.push(group);
			}
		}
	}

	fn look_at(&mut self, path: PathBuf, prints: bool) -> Option<Fact> {
		let data = std::fs::metadata(&path).ok()?;
		let extension = path.extension().unwrap_or_default().to_string_lossy().to_lowercase();
		let target = match extension.as_str() {
			"lnk" => self.ask(|helper| helper.target(&path)),
			"url" => std::fs::read(&path).ok().and_then(|text| web_address(&String::from_utf8_lossy(&text))),
			_ => None,
		};
		let hidden = data.file_attributes() & (FILE_ATTRIBUTE_HIDDEN | FILE_ATTRIBUTE_SYSTEM).0 != 0;
		let print = if prints { fingerprint(&path, &data).ok() } else { None };
		Some(Fact { folder: data.is_dir(), hidden, created: data.created().ok(), print, target: target.filter(|t| !t.is_empty()), path })
	}

	/// 问一次辅助进程，没有就先启动。它中途出错时换一个新的，这个文件当作取不到，不反复试。
	fn ask<T>(&mut self, question: impl FnOnce(&mut Helper) -> std::io::Result<Option<T>>) -> Option<T> {
		let (start, fresh) = (now(), self.helper.is_none());
		if fresh {
			match Helper::start() {
				Ok(mut helper) => {
					// 写不进去的话，接着问的时候会发现它没了。
					let _ = helper.look(&self.looks);
					self.helper = Some(helper);
				}
				Err(error) => {
					log(format_args!("启动辅助进程失败：{error}"));
					return None;
				}
			}
		}
		let answer = question(self.helper.as_mut()?);
		// 偶尔会很久才回答，没有查到原因，记下来是不是卡在刚启动的时候。
		if now() - start > SLOW {
			log(format_args!("辅助进程{}用了 {:.1} 秒才回答", if fresh { "刚启动，" } else { "" }, now() - start));
		}
		match answer {
			Ok(answer) => answer,
			Err(error) => {
				log(format_args!("辅助进程中断，下次重新启动：{error}"));
				self.helper = None;
				None
			}
		}
	}
}

struct File {
	path: PathBuf,
	modified: SystemTime,
	hidden: bool,
	folder: bool,
	size: u64,
}

/// 列出文件夹里要显示的内容，不分先后。文件夹读不了时为空。
fn list(folder: &Path, listing: &Listing) -> Option<Vec<File>> {
	let found = std::fs::read_dir(folder).inspect_err(|error| log(format_args!("列文件夹失败：{error}"))).ok()?;
	let (protected, now) = (listing.hidden && shows_protected(), SystemTime::now());
	let file = |e: std::fs::DirEntry| {
		let data = e.metadata().ok().filter(|m| listing.shows(m, protected))?;
		// 指向别处的文件夹也是文件夹，标准库不这么算。文件夹没有大小，系统给的可能不是零。
		let folder = data.file_attributes() & FILE_ATTRIBUTE_DIRECTORY.0 != 0;
		let file = File { path: e.path(), modified: data.modified().unwrap_or(SystemTime::UNIX_EPOCH), folder, size: if folder { 0 } else { data.len() }, hidden: data.file_attributes() & FILE_ATTRIBUTE_HIDDEN.0 != 0 };
		let fits = listing.smart.as_ref().is_none_or(|s| s.matches(&file.path, (!file.folder).then_some(file.size), file.modified, now));
		fits.then_some(file)
	};
	Some(found.flatten().filter_map(file).collect())
}

/// 还在，或者说不准在不在：没有权限、读的时候出错都算在。只看它自己，链接指向的地方不管。
pub fn exists(path: &Path) -> bool {
	std::fs::symlink_metadata(path).map_or_else(|error| error.kind() != std::io::ErrorKind::NotFound, |_| true)
}

/// `.url` 是 INI 格式，`[InternetShortcut]` 下面的 `URL=` 就是网址。
fn web_address(text: &str) -> Option<String> {
	let after = |line: &str, head: &str| line.get(..head.len()).filter(|h| h.eq_ignore_ascii_case(head)).map(|_| line[head.len()..].trim().to_owned());
	let mut inside = false;
	for line in text.lines().map(|l| l.trim_start_matches('\u{feff}').trim()) {
		if line.starts_with('[') {
			inside = line.eq_ignore_ascii_case("[InternetShortcut]");
		} else if let Some(url) = after(line, "URL=").filter(|_| inside) {
			return Some(url).filter(|u| !u.is_empty());
		}
	}
	None
}

/// 内容还在变的话，隔几秒两次得到的不一样。
fn fingerprint(path: &Path, data: &std::fs::Metadata) -> std::io::Result<String> {
	if !data.is_dir() {
		return Ok(format!("{}|{:?}", data.len(), data.modified()?));
	}
	let (mut count, mut latest, mut size) = (0u64, data.modified()?, 0u64);
	let mut folders = vec![path.to_owned()];
	while let Some(folder) = folders.pop() {
		for entry in std::fs::read_dir(folder)? {
			let entry = entry?;
			let data = entry.metadata()?;
			count += 1;
			latest = latest.max(data.modified()?);
			if data.is_dir() {
				folders.push(entry.path());
			} else {
				size += data.len();
			}
		}
	}
	Ok(format!("{count}|{latest:?}|{size}"))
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

	/// 和资源管理器一样，从最后一个点算起。
	#[test]
	fn kinds_start_at_the_last_dot() {
		let key = |name: &str| kind_key(&Path::new(r"C:\某.处").join(name), false);
		assert_eq!(["报告.TXT", "没有", ".gitignore", "a.tar.GZ", ".a.b"].map(key), [".txt", "", ".gitignore", ".gz", ".b"]);
		assert_eq!(kind_key(Path::new(r"C:\某处\资料.txt"), true), ANY_FOLDER);
	}

	/// 联接也是文件夹，和文件夹排在一起，双击在分区里进去。
	#[test]
	fn junctions_are_folders() {
		let root = std::env::temp_dir().join(format!("partita-junction-{}", std::process::id()));
		std::fs::create_dir_all(root.join("资料")).unwrap();
		std::fs::write(root.join("说明.txt"), "四个字").unwrap();
		make_junction(&root.join("联接"), &root.join("资料")).unwrap();
		// 真的通到那个文件夹。
		std::fs::write(root.join("资料").join("里面.txt"), "").unwrap();
		assert!(root.join("联接").join("里面.txt").is_file());
		let mut found: Vec<(String, bool, u64)> = list(&root, &Listing::default()).unwrap().into_iter().map(|f| (file_name(&f.path), f.folder, f.size)).collect();
		found.sort();
		std::fs::remove_dir(root.join("联接")).unwrap();
		std::fs::remove_dir_all(&root).unwrap();
		assert_eq!(found, [("联接", true, 0), ("说明.txt", false, 9), ("资料", true, 0)].map(|(name, folder, size)| (name.to_owned(), folder, size)));
	}

	#[test]
	fn web_addresses_come_from_their_own_section() {
		assert_eq!(web_address("[Other]\r\nURL=https://a.example\r\n[internetshortcut]\r\nIconIndex=0\r\nurl = 不算\r\nurl=https://b.example/ \r\n").as_deref(), Some("https://b.example/"));
		assert_eq!(web_address("[InternetShortcut]\nURL=\n"), None);
		assert_eq!(web_address("没有节"), None);
	}
}
