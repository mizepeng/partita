//! 换版本前的整套备份：`backups` 里的一个文件夹，有分区和设置、快捷方式分类表、激活码、两份打开次数，
//! `switch.json` 记着从哪一版换到哪一版和每个文件的摘要。
//!
//! 两个版本都写、都认，格式见约定 `contract.md` 第 5 节，和 WPF 版的 `Services/SwitchBackup.cs` 一致，两边要一起改。
//! 和平时的备份互不影响：那边只看 `backups` 里的 `.json` 文件。

use std::collections::BTreeMap;
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use super::AppSettings;
use super::store::{CATEGORIES, FILE_NAME, Store, stamp};
use crate::digest;
use crate::edition::{Edition, MINE, Version};
use crate::metrics::log;
use crate::moment::Moment;
use crate::replace::patiently;
use crate::text::switch as words;
use crate::{replace, text};

const FORMAT: u32 = 1;
const MOST: usize = 5;
const SUFFIX: &str = "-Switch";

/// 没写完的文件夹加上这个，不算备份。
const PARTIAL: &str = ".partial";

/// 备份的说明，和它最多多少字节。
const MANIFEST: &str = "switch.json";
const MANIFEST_MOST: u64 = 64 * 1024;

/// 恢复时只在现在没有时才放回去，不改掉换版本以后新激活的、新记下的次数。
const KEPT: [&str; 3] = ["sponsor-license.json", "usage.json", "file-search.json"];

/// 配置里没有记过版本的是 1.0.2 和以前的经典版，说明里要写一个三段的版本号，就写它。
pub const UNRECORDED: Version = Version(1, 0, 2);

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct Item {
	name: String,
	size: u64,
	sha256: String,
}

/// `switch.json` 的内容，多出来的字段不管。
#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Manifest {
	format: u32,
	from: String,
	from_version: String,
	to: String,
	to_version: String,
	time: String,
	files: Vec<Item>,
}

/// 一份备份。
#[derive(Clone, Debug, PartialEq)]
pub struct Backup {
	pub folder: PathBuf,
	/// `yyyyMMdd-HHmmss-fff`，本地时间。
	pub time: String,
	pub from: Version,
	pub to: Version,
	files: Vec<Item>,
}

/// 核对过、读进内存的备份：接下来的自动备份和退出都不会影响它。
pub struct Content {
	pub settings: AppSettings,
	files: BTreeMap<String, Vec<u8>>,
}

fn digest_of(content: &[u8]) -> String {
	digest::sha256(content).map(|hash| digest::hex(&hash).to_lowercase()).unwrap_or_default()
}

/// 写完再读回来核对。`written` 见 [`Store::write_switch`]。
fn put(folder: &Path, name: &str, content: &[u8], written: &impl Fn(&Path)) -> io::Result<Item> {
	let file = folder.join(name);
	let mut target = fs::File::create_new(&file)?;
	target.write_all(content)?;
	target.sync_all()?;
	drop(target);
	written(&file);
	let sha256 = digest_of(content);
	if patiently(|| fs::read(&file))? != content || sha256.is_empty() {
		return Err(io::Error::other(words::backup_mismatch(name)));
	}
	Ok(Item { name: name.to_owned(), size: content.len() as u64, sha256 })
}

/// 占下一个时间和它的 `.partial` 文件夹。同一毫秒里已经有一份，不管写没写完，都不去动它，等下一毫秒。
fn claim(root: &Path, time: impl Fn() -> String) -> io::Result<(String, PathBuf)> {
	fs::create_dir_all(root)?;
	let mut tries = 0;
	loop {
		let time = time();
		let partial = root.join(format!("{time}{SUFFIX}{PARTIAL}"));
		let made = if root.join(format!("{time}{SUFFIX}")).exists() { Err(io::ErrorKind::AlreadyExists.into()) } else { fs::create_dir(&partial) };
		tries += 1;
		match made {
			Err(error) if error.kind() == io::ErrorKind::AlreadyExists && tries < 100 => std::thread::sleep(std::time::Duration::from_millis(1)),
			made => return made.map(|()| (time, partial)),
		}
	}
}

fn remove(folder: &Path) {
	if folder.exists()
		&& let Err(error) = patiently(|| fs::remove_dir_all(folder))
	{
		log(format_args!("删除换版本备份失败：{}：{error}", folder.display()));
	}
}

/// 数字和横线都在该在的地方。
fn is_time(text: &str) -> bool {
	text.len() == "yyyyMMdd-HHmmss-fff".len() && text.char_indices().all(|(i, c)| if i == 8 || i == 15 { c == '-' } else { c.is_ascii_digit() })
}

impl Backup {
	/// 读出一份备份的说明，不是换版本备份的返回空的，说明不对的是错误。
	fn read(folder: PathBuf) -> Option<Result<Self, String>> {
		let time = folder.file_name()?.to_str()?.strip_suffix(SUFFIX).filter(|time| is_time(time))?.to_owned();
		Some((|| {
			let file = folder.join(MANIFEST);
			if fs::metadata(&file).map_err(|e| e.to_string())?.len() > MANIFEST_MOST {
				return Err("switch.json 大得不像话".to_owned());
			}
			let text = fs::read_to_string(&file).map_err(|e| e.to_string())?;
			let manifest: Manifest = serde_json::from_str(text.trim_start_matches('\u{feff}')).map_err(|e| e.to_string())?;
			// 哪一版以代号为准，要和版本号对得上。
			let side = |code: &str, version: &str| Version::exact(version).filter(|v| Edition::from_code(code) == Some(v.edition()));
			let plain = |item: &Item| item.sha256.len() == 64 && Path::new(&item.name).file_name().is_some_and(|name| name == item.name.as_str());
			match (side(&manifest.from, &manifest.from_version), side(&manifest.to, &manifest.to_version)) {
				(Some(from), Some(to)) if manifest.format == FORMAT && manifest.files.iter().all(plain) && manifest.files.iter().any(|f| f.name == FILE_NAME) => {
					Ok(Self { folder, time, from, to, files: manifest.files })
				}
				_ => Err("switch.json 的内容不对".to_owned()),
			}
		})())
	}

	/// 读 `folder` 里的这一份。
	pub fn open(folder: &Path) -> Option<Self> {
		Self::read(folder.to_owned())?.ok()
	}

	/// 没有换成，或者用户不要它了。
	pub fn delete(&self) {
		remove(&self.folder);
	}

	/// 按 `switch.json` 核对每个文件并读进内存，有一个不对就说是哪个。
	fn contents(&self) -> Result<BTreeMap<String, Vec<u8>>, String> {
		let mut files = BTreeMap::new();
		for item in &self.files {
			let content = patiently(|| fs::read(self.folder.join(&item.name))).map_err(|error| text::reason(&error))?;
			if content.len() as u64 != item.size || !digest_of(&content).eq_ignore_ascii_case(&item.sha256) {
				return Err(words::backup_damaged(&item.name));
			}
			files.insert(item.name.clone(), content);
		}
		Ok(files)
	}

	/// 核对好，配置也读得懂。
	pub fn load(&self) -> Result<Content, String> {
		let files = self.contents()?;
		let settings = files.get(FILE_NAME).and_then(|content| std::str::from_utf8(content).ok()).and_then(|text| AppSettings::parse(text).ok());
		settings.map(|settings| Content { settings, files }).ok_or_else(|| words::backup_damaged(FILE_NAME))
	}
}

impl Content {
	/// 恢复配置以外的文件，要在本程序不再写这些文件以后调用。分类表和现在的不同就换成备份里的，原来的留作 `.bak`。
	/// 一个文件放不回去只记日志，不影响别的。
	pub fn restore_others(&self, store: &Store) {
		for (name, content) in &self.files {
			let replaces = name == CATEGORIES;
			let file = store.folder().join(name);
			if !replaces && (!KEPT.contains(&name.as_str()) || file.exists()) || replaces && fs::read(&file).is_ok_and(|now| now == *content) {
				continue;
			}
			let previous = store.folder().join(format!("{name}.bak"));
			match replace::write(&file, content, (replaces && file.exists()).then_some(&previous)) {
				Ok(()) => log(format_args!("从换版本备份放回了 {name}")),
				Err(error) => log(format_args!("从换版本备份放回 {name} 失败：{error}")),
			}
		}
	}
}

impl Store {
	/// 写一份换版本备份，`settings` 是 `settings.json` 的内容。返回的是改好名以后又整个核对过的，写不成时不留下写了一半的。
	pub fn back_up_switch(&self, settings: &[u8], from: Version, to: Version) -> io::Result<Backup> {
		self.write_switch(settings, from, to, |_| {})
	}

	/// 每写好一个文件、改好名以后都叫一次 `written`，测试用它弄坏，看是不是都会停下。
	fn write_switch(&self, settings: &[u8], from: Version, to: Version, written: impl Fn(&Path)) -> io::Result<Backup> {
		let root = self.backup_folder();
		let (time, partial) = claim(&root, stamp)?;
		let folder = root.join(format!("{time}{SUFFIX}"));
		let made = (|| {
			let mut files = vec![put(&partial, FILE_NAME, settings, &written)?];
			for name in [CATEGORIES].into_iter().chain(KEPT) {
				// 只有确实没有的才不放。打不开的当作没有，就会少了一份还不知道。
				match patiently(|| fs::read(self.folder().join(name))) {
					Ok(content) => files.push(put(&partial, name, &content, &written)?),
					Err(error) if error.kind() == io::ErrorKind::NotFound => {}
					Err(error) => {
						log(format_args!("换版本备份读不了 {name}"));
						return Err(error);
					}
				}
			}
			let code = |version: Version| (version.edition().code().to_owned(), version.to_string());
			let ((from, from_version), (to, to_version)) = (code(from), code(to));
			let manifest = Manifest { format: FORMAT, from, from_version, to, to_version, time: Moment::now().stamp().unwrap_or_default(), files };
			put(&partial, MANIFEST, serde_json::to_string_pretty(&manifest)?.as_bytes(), &written)?;
			// 里面有文件被别的程序开着时，整个文件夹都改不了名，不管它怎么开的。
			patiently(|| fs::rename(&partial, &folder)).inspect_err(|_| log("换版本备份的文件都写好了，文件夹改不了名"))
		})();
		let given_up = |folder: &Path, error: &io::Error| {
			log(format_args!("换版本备份没有写成，不留下：{}：{error}", folder.display()));
			remove(folder);
		};
		made.inspect_err(|error| given_up(&partial, error))?;
		written(&folder);
		let checked = Backup::read(folder.clone()).unwrap_or_else(|| Err(words::backup_mismatch(MANIFEST))).and_then(|backup| backup.contents().map(|_| backup));
		let backup = checked.map_err(io::Error::other).inspect_err(|error| given_up(&folder, error))?;
		log(format_args!("换版本前的备份写好了：{}（{}）", backup.folder.display(), backup.files.iter().map(|f| f.name.as_str()).collect::<Vec<_>>().join("、")));
		// 清理失败只记日志：新备份已经写好了。
		// 系统时间往回拨过时，刚写的这一份会排在后面，不能把它清掉。
		for old in self.switch_backups().iter().filter(|b| b.folder != backup.folder).skip(MOST - 1) {
			old.delete();
		}
		for partial in self.folders().into_iter().filter(|f| f.to_string_lossy().ends_with(&format!("{SUFFIX}{PARTIAL}"))) {
			remove(&partial);
		}
		Ok(backup)
	}

	fn folders(&self) -> Vec<PathBuf> {
		fs::read_dir(self.backup_folder()).into_iter().flatten().flatten().map(|f| f.path()).filter(|f| f.is_dir()).collect()
	}

	/// 全部换版本备份，新的在前。
	pub fn switch_backups(&self) -> Vec<Backup> {
		let read = |folder: PathBuf| {
			let name = folder.display().to_string();
			Backup::read(folder)?.inspect_err(|error| log(format_args!("换版本备份读不出来，不列出：{name}：{error}"))).ok()
		};
		let mut all: Vec<Backup> = self.folders().into_iter().filter_map(read).collect();
		all.sort_by(|a, b| b.time.cmp(&a.time));
		all
	}

	/// 用户自己装安装包换过来的，在第一次保存之前补一份，直接抄磁盘上的配置。点按钮换过来的，那边已经备份过。
	/// 补不上不影响启动。`last` 是配置里上次运行的版本。
	pub fn keep_on_arrival(&self, last: Option<&str>) {
		let own = Version::own();
		let from = match last {
			None => UNRECORDED,
			Some(last) => match Version::exact(last) {
				Some(last) => last,
				None => return,
			},
		};
		if own.edition() != MINE || from.edition() == MINE || self.switch_backups().first().is_some_and(|b| b.to.edition() == MINE && b.from == from) {
			return;
		}
		log(format_args!("上次运行的是 {from}，没有对应的换版本备份，现在补一份"));
		if let Err(error) = patiently(|| fs::read(self.folder().join(FILE_NAME))).and_then(|settings| self.back_up_switch(&settings, from, own)) {
			log(format_args!("补换版本备份失败：{error}"));
		}
	}
}

#[cfg(test)]
mod tests {
	use std::os::windows::fs::OpenOptionsExt;

	use windows::Win32::Foundation::ERROR_ACCESS_DENIED;
	use windows::Win32::Storage::FileSystem::{FILE_SHARE_DELETE, FILE_SHARE_READ, FILE_SHARE_WRITE};

	use super::super::store::tests::Folder;
	use super::*;
	use crate::replace::tests::unhurried;

	const CLASSIC: Version = Version(1, 28, 0);
	const RUST: Version = Version(2, 0, 0);

	fn names(folder: &Path) -> Vec<String> {
		let mut names: Vec<String> = fs::read_dir(folder).unwrap().flatten().map(|f| f.file_name().to_string_lossy().into_owned()).collect();
		names.sort();
		names
	}

	/// 像杀毒、索引、git 那样开着一个文件，允许别人读、写、改名和删除。
	fn hold(file: &Path) -> fs::File {
		fs::OpenOptions::new().read(true).share_mode((FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE).0).open(file).unwrap()
	}

	/// 约定第 5 节的例子：字段名、代号、时间带时区、摘要是小写。
	#[test]
	fn the_backup_is_written_as_agreed() {
		let Folder(store) = &Folder::new("switch-write");
		fs::write(store.folder().join(CATEGORIES), "// 分类\n{}").unwrap();
		fs::write(store.folder().join("usage.json"), "{}").unwrap();
		let settings = AppSettings { snap_gap: 7.0, ..Default::default() }.to_json().unwrap();
		let backup = store.back_up_switch(settings.as_bytes(), RUST, CLASSIC).unwrap();
		assert_eq!(names(&backup.folder), ["settings.json", CATEGORIES, MANIFEST, "usage.json"]);
		let manifest: serde_json::Value = serde_json::from_slice(&fs::read(backup.folder.join(MANIFEST)).unwrap()).unwrap();
		assert_eq!((&manifest["format"], &manifest["from"], &manifest["fromVersion"], &manifest["to"], &manifest["toVersion"]), (&1.into(), &"rust".into(), &"2.0.0".into(), &"classic".into(), &"1.28.0".into()));
		let time = manifest["time"].as_str().unwrap();
		assert!(Moment::parse(time).is_some() && (time.contains('+') || time[10..].contains('-')), "{time}");
		assert_eq!(manifest["files"][0], serde_json::json!({ "name": "settings.json", "size": settings.len(), "sha256": digest_of(settings.as_bytes()) }));
		assert_eq!(digest_of(b""), "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855");
		// 平时的备份列表不算它，也不清理它。
		assert!(store.backups().is_empty());
		assert_eq!(store.switch_backups(), std::slice::from_ref(&backup));
		assert_eq!(backup.load().unwrap().settings.snap_gap, 7.0);
		backup.delete();
		assert!(store.switch_backups().is_empty() && !backup.folder.exists(), "没有删干净：{:?}", fs::read_dir(&backup.folder).map(|left| left.flatten().map(|f| f.file_name()).collect::<Vec<_>>()));
	}

	/// 每一步都弄坏一次：写到一半、读回来不一样、说明坏了、改好名以后又坏了，都要报错，什么都不留下，原来的备份还在。
	#[test]
	fn a_spoiled_backup_is_never_returned() {
		let Folder(store) = &Folder::new("switch-spoiled");
		for name in [CATEGORIES].into_iter().chain(KEPT) {
			fs::write(store.folder().join(name), format!("原来的 {name}")).unwrap();
		}
		let settings = AppSettings::default().to_json().unwrap();
		let good = store.back_up_switch(settings.as_bytes(), CLASSIC, RUST).unwrap();
		let root = store.backup_folder();
		let only = vec![good.folder.file_name().unwrap().to_string_lossy().into_owned()];
		let attempt = |spoil: &dyn Fn(&Path)| store.write_switch(settings.as_bytes(), RUST, CLASSIC, spoil);
		let is = |path: &Path, name: &str| path.file_name().is_some_and(|n| n == name);
		let all = [FILE_NAME, CATEGORIES, KEPT[0], KEPT[1], KEPT[2], MANIFEST];
		for name in all {
			let changed = attempt(&|path| {
				if is(path, name) {
					let mut content = fs::read(path).unwrap();
					content[0] ^= 1;
					fs::write(path, content).unwrap();
				}
			});
			assert_eq!(changed.map_err(|e| e.to_string()), Err(words::backup_mismatch(name)));
			let cut = attempt(&|path| if is(path, name) { fs::write(path, "").unwrap() });
			assert!(cut.is_err(), "{name} 只剩空的");
			let gone = attempt(&|path| if is(path, name) { fs::remove_file(path).unwrap() });
			assert!(gone.is_err(), "{name} 没了");
			assert_eq!(names(&root), only, "{name}");
		}
		// 后面的写不进去，磁盘满了也是这样停在中间。
		assert!(attempt(&|path| if is(path, CATEGORIES) { fs::create_dir(path.with_file_name(KEPT[1])).unwrap() }).is_err());
		assert_eq!(names(&root), only);
		// 改好名以后。
		for name in all {
			let late = attempt(&|path| {
				if path.is_dir() {
					fs::write(path.join(name), "{}").unwrap();
				}
			});
			assert!(late.is_err(), "改好名以后 {name} 变了");
			assert_eq!(names(&root), only, "{name}");
		}
		assert!(good.load().is_ok());
		assert!(attempt(&|_| {}).is_ok());
	}

	/// 别的程序刚好开着备份里的一个文件，这时整个文件夹改不了名，等它关掉就好。一直开着就报错，不当作成了。
	#[test]
	fn a_busy_folder_is_waited_for() {
		let Folder(store) = &Folder::new("switch-busy");
		let settings = AppSettings::default().to_json().unwrap();
		let held = std::cell::RefCell::new(None);
		let attempt = |released: bool| {
			store.write_switch(settings.as_bytes(), RUST, CLASSIC, |path| {
				if path.file_name().is_some_and(|n| n == MANIFEST) {
					let file = hold(path);
					// 确实改不了名，不是白等。
					let folder = path.parent().unwrap();
					assert_eq!(fs::rename(folder, folder.with_extension("别的")).unwrap_err().raw_os_error(), Some(ERROR_ACCESS_DENIED.0 as i32));
					if released {
						std::thread::spawn(move || {
							std::thread::sleep(std::time::Duration::from_millis(300));
							drop(file);
						});
					} else {
						*held.borrow_mut() = Some(file);
					}
				}
			})
		};
		let backup = unhurried(|| attempt(true)).unwrap();
		assert!(backup.load().is_ok());
		assert_eq!(attempt(false).unwrap_err().raw_os_error(), Some(ERROR_ACCESS_DENIED.0 as i32));
		drop(held.take());
		assert_eq!(store.switch_backups(), [backup]);
	}

	/// 原来的文件打不开时不能当作没有，少放一份。
	#[test]
	fn an_unreadable_file_is_not_left_out() {
		let Folder(store) = &Folder::new("switch-unreadable");
		let settings = AppSettings::default().to_json().unwrap();
		let license = store.folder().join(KEPT[0]);
		fs::write(&license, "激活码").unwrap();
		let locked = fs::OpenOptions::new().read(true).share_mode(0).open(&license).unwrap();
		assert!(store.back_up_switch(settings.as_bytes(), RUST, CLASSIC).is_err());
		assert!(names(&store.backup_folder()).is_empty());
		drop(locked);
		assert_eq!(store.back_up_switch(settings.as_bytes(), RUST, CLASSIC).unwrap().files.len(), 2);
	}

	/// 系统时间往回拨过，原来的几份看起来都更新，刚写的这一份也要留下。
	#[test]
	fn a_clock_set_back_does_not_drop_the_new_backup() {
		let Folder(store) = &Folder::new("switch-clock");
		let settings = AppSettings::default().to_json().unwrap();
		let first = store.back_up_switch(settings.as_bytes(), CLASSIC, RUST).unwrap();
		for i in 0..6 {
			let later = first.folder.with_file_name(format!("2099010{}-000000-000-Switch", i + 1));
			fs::create_dir_all(&later).unwrap();
			for name in names(&first.folder) {
				fs::copy(first.folder.join(&name), later.join(name)).unwrap();
			}
		}
		std::thread::sleep(std::time::Duration::from_millis(5));
		let newest = store.back_up_switch(settings.as_bytes(), RUST, CLASSIC).unwrap();
		assert!(newest.load().is_ok());
		assert_eq!(names(&store.backup_folder()).len(), MOST);
	}

	/// 同一毫秒里已经有一份，写完的和没写完的都不动，换下一毫秒。
	#[test]
	fn the_same_moment_is_not_used_twice() {
		let Folder(store) = &Folder::new("switch-moment");
		let root = store.backup_folder();
		let (done, doing) = (root.join("20270101-000000-000-Switch"), root.join("20270101-000000-001-Switch.partial"));
		for folder in [&done, &doing] {
			fs::create_dir_all(folder).unwrap();
			fs::write(folder.join(FILE_NAME), "别人的").unwrap();
		}
		let count = std::cell::Cell::new(0);
		let (time, partial) = claim(&root, || format!("20270101-000000-{:03}", count.replace(count.get() + 1) / 2)).unwrap();
		assert_eq!((time.as_str(), partial.exists()), ("20270101-000000-002", true));
		assert!([&done, &doing].iter().all(|f| fs::read_to_string(f.join(FILE_NAME)).unwrap() == "别人的"));
		// 时间一直不走就报错。
		assert!(claim(&root, || "20270101-000000-000".to_owned()).is_err());
	}

	/// 经典版写的：`time` 有小数秒，以后还可能多出字段。
	#[test]
	fn backups_by_the_other_edition_are_read() {
		let Folder(store) = &Folder::new("switch-read");
		let folder = store.folder().join("backups").join("20270201-102030-000-Switch");
		fs::create_dir_all(&folder).unwrap();
		let settings = AppSettings { snap_gap: 3.0, ..Default::default() }.to_json().unwrap();
		fs::write(folder.join(FILE_NAME), &settings).unwrap();
		let good = serde_json::json!({
			"format": 1, "from": "classic", "fromVersion": "1.28.0", "to": "rust", "toVersion": "2.0.0", "time": "2027-02-01T10:20:30.1234567+08:00", "以后": [1],
			"files": [{ "name": "settings.json", "size": settings.len(), "sha256": digest_of(settings.as_bytes()).to_uppercase() }]
		});
		let write = |change: &dyn Fn(&mut serde_json::Value)| {
			let mut manifest = good.clone();
			change(&mut manifest);
			fs::write(folder.join(MANIFEST), manifest.to_string()).unwrap();
			store.switch_backups()
		};
		let found = write(&|_| {});
		assert_eq!((found.len(), found[0].time.as_str(), found[0].from, found[0].to), (1, "20270201-102030-000", CLASSIC, RUST));
		assert_eq!(found[0].load().unwrap().settings.snap_gap, 3.0);
		let changes: [&dyn Fn(&mut serde_json::Value); 9] = [
			&|m| m["format"] = 2.into(),
			&|m| m["from"] = "别的".into(),
			&|m| m["to"] = "classic".into(),
			&|m| m["fromVersion"] = "1.28".into(),
			&|m| m["files"] = serde_json::json!([]),
			&|m| m["files"][0]["name"] = "usage.json".into(),
			&|m| m["files"][0]["sha256"] = "ab".into(),
			&|m| m["files"].as_array_mut().unwrap().push(serde_json::json!({ "name": r"..\usage.json", "size": 1, "sha256": "ab".repeat(32) })),
			&|m| _ = m.as_object_mut().unwrap().remove("files"),
		];
		for (i, change) in changes.iter().enumerate() {
			assert!(write(change).is_empty(), "第 {i} 种");
		}
		// 没有写完的、名字不对的不算。
		patiently(|| fs::rename(&folder, folder.with_file_name("20270201-102030-000-Switch.partial"))).unwrap();
		assert!(store.switch_backups().is_empty());
	}

	#[test]
	fn a_changed_file_stops_the_restore() {
		let Folder(store) = &Folder::new("switch-damaged");
		let backup = store.back_up_switch(AppSettings::default().to_json().unwrap().as_bytes(), CLASSIC, RUST).unwrap();
		let file = backup.folder.join(FILE_NAME);
		let content = fs::read_to_string(&file).unwrap();
		fs::write(&file, content.replacen("true", "TRUE", 1)).unwrap();
		assert_eq!(backup.load().err(), Some(words::backup_damaged(FILE_NAME)));
		fs::remove_file(&file).unwrap();
		assert!(backup.load().is_err());
	}

	#[test]
	fn other_files_only_fill_the_gaps() {
		let Folder(store) = &Folder::new("switch-others");
		let at = |name: &str| store.folder().join(name);
		for name in [CATEGORIES].into_iter().chain(KEPT) {
			fs::write(at(name), format!("旧的 {name}")).unwrap();
		}
		let backup = store.back_up_switch(AppSettings::default().to_json().unwrap().as_bytes(), CLASSIC, RUST).unwrap();
		fs::write(at(CATEGORIES), "改过的").unwrap();
		fs::write(at("usage.json"), "新的次数").unwrap();
		fs::remove_file(at("sponsor-license.json")).unwrap();
		backup.load().unwrap().restore_others(store);
		let read = |name: &str| fs::read_to_string(at(name)).unwrap();
		assert_eq!((read(CATEGORIES), read("shortcut-categories.json.bak")), ("旧的 shortcut-categories.json".into(), "改过的".into()));
		assert_eq!((read("usage.json"), read("sponsor-license.json"), read("file-search.json")), ("新的次数".into(), "旧的 sponsor-license.json".into(), "旧的 file-search.json".into()));
		// 分类表没有变过就不动，也不留 `.bak`。
		fs::remove_file(at("shortcut-categories.json.bak")).unwrap();
		backup.load().unwrap().restore_others(store);
		assert!(!at("shortcut-categories.json.bak").exists());
	}

	#[test]
	fn only_the_newest_switch_backups_stay() {
		let Folder(store) = &Folder::new("switch-most");
		let settings = AppSettings::default().to_json().unwrap();
		let first = store.back_up_switch(settings.as_bytes(), CLASSIC, RUST).unwrap();
		let root = store.folder().join("backups");
		for i in 0..5 {
			let old = root.join(format!("2026010{i}-000000-000-Switch"));
			fs::create_dir_all(&old).unwrap();
			for name in names(&first.folder) {
				fs::copy(first.folder.join(&name), old.join(name)).unwrap();
			}
		}
		fs::create_dir_all(root.join("20260101-000000-000-Switch.partial")).unwrap();
		fs::write(root.join("20200101-000000-000-Manual.json"), "{}").unwrap();
		std::thread::sleep(std::time::Duration::from_millis(5));
		let newest = store.back_up_switch(settings.as_bytes(), RUST, CLASSIC).unwrap();
		let times: Vec<String> = store.switch_backups().into_iter().map(|b| b.time).collect();
		assert_eq!(times, [newest.time, first.time, "20260104-000000-000".into(), "20260103-000000-000".into(), "20260102-000000-000".into()]);
		assert_eq!(names(&root).len(), 6);
	}
}
