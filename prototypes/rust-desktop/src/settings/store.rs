//! 配置文件的读写和备份。

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use windows::Win32::Foundation::SYSTEMTIME;
use windows::Win32::System::SystemInformation::GetLocalTime;

use super::AppSettings;
use crate::metrics::log;
use crate::{replace, single, text, trial};

pub const FILE_NAME: &str = "settings.json";

/// 快捷方式分类表。
pub const CATEGORIES: &str = "shortcut-categories.json";

const MAX_BACKUPS: usize = 30;

/// 备份的起因，写在备份的文件名里。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BackupReason {
	Manual,
	Organize,
	DeleteFence,
	Restore,
	ApplyAppearance,
	ResetAll,
}

impl BackupReason {
	const ALL: [Self; 6] = [Self::Manual, Self::Organize, Self::DeleteFence, Self::Restore, Self::ApplyAppearance, Self::ResetAll];

	fn name(self) -> &'static str {
		match self {
			Self::Manual => "Manual",
			Self::Organize => "Organize",
			Self::DeleteFence => "DeleteFence",
			Self::Restore => "Restore",
			Self::ApplyAppearance => "ApplyAppearance",
			Self::ResetAll => "ResetAll",
		}
	}
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Backup {
	pub file: PathBuf,
	/// `yyyyMMdd-HHmmss-fff`，本地时间。
	pub time: String,
	pub reason: BackupReason,
}

/// 正式版把试用的程序和复制出来的数据放在自己文件夹下面的这里，和 `Services/RustTrial.cs` 的 `Folder` 一致。
pub const TRIAL: &str = "RustTrial";

/// 配置、备份和分类表所在的文件夹。
#[derive(Clone)]
pub struct Store {
	folder: PathBuf,
}

impl Store {
	/// 正式版的数据只有安装好的程序能用，编译出来的原型和试用版指到那里就拒绝。正式版专门留给试用的 [`TRIAL`] 除外，里面是它复制出来的一份。
	pub fn new(folder: &Path) -> io::Result<Self> {
		Self::open(folder, single::installed() && !trial::active())
	}

	fn open(folder: &Path, installed: bool) -> io::Result<Self> {
		let folder = std::path::absolute(folder)?;
		let taken = |variable| {
			std::env::var_os(variable).is_some_and(|root| {
				let official = Path::new(&root).join("MyDesktop");
				folder.starts_with(&official) && !folder.starts_with(official.join(TRIAL))
			})
		};
		if !installed && ["APPDATA", "LOCALAPPDATA"].into_iter().any(taken) {
			return Err(io::Error::new(io::ErrorKind::PermissionDenied, "这是正式版的数据文件夹，没有安装的程序不使用它"));
		}
		Ok(Self { folder })
	}

	pub fn folder(&self) -> &Path {
		&self.folder
	}

	fn file(&self) -> PathBuf {
		self.folder.join(FILE_NAME)
	}

	pub fn backup_folder(&self) -> PathBuf {
		self.folder.join("backups")
	}

	fn previous(&self) -> PathBuf {
		self.folder.join(format!("{FILE_NAME}.bak"))
	}

	/// 只看一眼存下来的配置，读不到也不恢复，不动任何文件。
	pub fn peek(&self) -> io::Result<AppSettings> {
		read(&self.file())
	}

	/// 返回配置，以及是不是第一次运行。读坏了就另存原文件，用上一版恢复，上一版也坏了才用默认的。
	/// 别的程序刚好占着、暂时打不开的不算坏，等一会儿再读。
	pub fn load(&self) -> (AppSettings, bool) {
		let file = self.file();
		if !file.exists() {
			return (AppSettings::default(), true);
		}
		match replace::patiently(|| read(&file)) {
			Ok(settings) => return (settings, false),
			Err(error) => log(format_args!("配置文件读取失败，另存原文件：{error}")),
		}
		let _ = fs::copy(&file, self.folder.join(format!("{FILE_NAME}.broken-{}", &stamp().replace('-', "")[..14])));
		let previous = self.previous();
		if previous.exists() {
			match replace::patiently(|| read(&previous)) {
				Ok(settings) => {
					// 立即写回去，免得下次保存把坏文件换成上一版。以前的版本留下的备份可能是只读的，抄过来以后就存不了了。
					let restored = fs::copy(&previous, &file).and_then(|_| replace::plain(&file));
					log(format_args!("已用上一版配置恢复{}", if restored.is_ok() { "" } else { "，但没能写回配置文件" }));
					return (settings, false);
				}
				Err(error) => log(format_args!("上一版配置也读取失败，使用默认设置：{error}")),
			}
		}
		(AppSettings::default(), false)
	}

	/// 先写临时文件并刷到磁盘再替换，写到一半断电也不会留下坏配置。换下来的上一版留作 `.bak`。
	pub fn save(&self, settings: &AppSettings) -> io::Result<()> {
		fs::create_dir_all(&self.folder)?;
		replace::write(&self.file(), settings.to_json()?.as_bytes(), Some(&self.previous()))
	}

	/// 换版本之前存一次。换过去的那一版读的是磁盘上的，所以要等占着的程序放开，也要知道存进去了没有。
	pub fn save_for_switch(&self, settings: &AppSettings) -> io::Result<()> {
		replace::settle(&self.file());
		self.save(settings)
	}

	/// 写一份备份，并清掉超出份数的旧备份。清理失败不算备份失败。
	pub fn back_up(&self, settings: &AppSettings, reason: BackupReason) -> io::Result<()> {
		let folder = self.backup_folder();
		fs::create_dir_all(&folder)?;
		fs::write(folder.join(format!("{}-{}.json", stamp(), reason.name())), settings.to_json()?)?;
		for old in self.backups().iter().skip(MAX_BACKUPS) {
			if let Err(error) = fs::remove_file(&old.file) {
				log(format_args!("清理旧备份失败：{error}"));
			}
		}
		Ok(())
	}

	/// 全部备份，新的在前。名称不对的文件不算。
	pub fn backups(&self) -> Vec<Backup> {
		let Ok(files) = fs::read_dir(self.backup_folder()) else {
			return Vec::new();
		};
		let mut backups: Vec<Backup> = files.flatten().filter_map(|f| parse_backup(f.path())).collect();
		backups.sort_by(|a, b| b.time.cmp(&a.time));
		backups
	}
}

fn read(file: &Path) -> io::Result<AppSettings> {
	Ok(AppSettings::parse(&fs::read_to_string(file)?)?)
}

/// 读备份或导出的配置。随便选一个别的 JSON 文件会被拒绝，免得把配置清空。
pub fn read_exported(file: &Path) -> Result<AppSettings, String> {
	let content = fs::read_to_string(file).map_err(|e| crate::text::reason(&e))?;
	let value: serde_json::Value = serde_json::from_str(content.trim_start_matches('\u{feff}')).map_err(|_| text::not_settings_file_or_damaged())?;
	if value.get("Fences").is_none() {
		return Err(text::not_settings_file());
	}
	AppSettings::parse(&content).map_err(|_| text::not_settings_file_or_damaged())
}

fn parse_backup(file: PathBuf) -> Option<Backup> {
	const TIME: usize = "yyyyMMdd-HHmmss-fff".len();
	let name = file.file_name()?.to_str()?.strip_suffix(".json")?.to_owned();
	let (time, reason) = (name.get(..TIME)?, name.get(TIME..)?.strip_prefix('-')?);
	let numeric = time.char_indices().all(|(i, c)| if i == 8 || i == 15 { c == '-' } else { c.is_ascii_digit() });
	let reason = BackupReason::ALL.into_iter().find(|r| r.name() == reason)?;
	numeric.then(|| Backup { time: time.to_owned(), reason, file })
}

/// 现在的本地时间，写成 `yyyyMMdd-HHmmss-fff`。
pub fn stamp() -> String {
	let SYSTEMTIME { wYear, wMonth, wDay, wHour, wMinute, wSecond, wMilliseconds, .. } = unsafe { GetLocalTime() };
	format!("{wYear:04}{wMonth:02}{wDay:02}-{wHour:02}{wMinute:02}{wSecond:02}-{wMilliseconds:03}")
}

#[cfg(test)]
pub mod tests {
	use std::os::windows::fs::OpenOptionsExt;

	use super::*;
	use crate::replace::tests::unhurried;

	/// 每个测试用自己的临时文件夹，结束时删掉。
	pub struct Folder(pub Store);

	impl Folder {
		pub fn new(name: &str) -> Self {
			let folder = std::env::temp_dir().join(format!("partita-store-{}-{name}", std::process::id()));
			let _ = fs::remove_dir_all(&folder);
			fs::create_dir_all(&folder).unwrap();
			Self(Store::new(&folder).unwrap())
		}
	}

	impl Drop for Folder {
		fn drop(&mut self) {
			let _ = fs::remove_dir_all(self.0.folder());
		}
	}

	#[test]
	fn official_data_is_only_for_the_installed_program() {
		for variable in ["APPDATA", "LOCALAPPDATA"] {
			let root = PathBuf::from(std::env::var_os(variable).unwrap());
			assert!(Store::new(&root.join("MyDesktop")).is_err());
			assert!(Store::new(&root.join("MyDesktop").join("x")).is_err());
			assert!(Store::new(&root.join("MyDesktop").join("RustTrialX")).is_err());
			assert!(Store::new(&root.join("mydesktop-rust-test")).is_ok());
			// 正式版的 `RustTrial.DataFolder` 就在这里。
			assert!(Store::new(&root.join("MyDesktop").join("RustTrial").join("data")).is_ok());
			// 只是打开，不读也不写。
			assert!(Store::open(&root.join("MyDesktop"), true).is_ok());
		}
	}

	#[test]
	fn saving_keeps_the_previous_version() {
		let Folder(store) = &Folder::new("save");
		assert!(store.load().1);
		let mut settings = AppSettings { snap_gap: 1.0, ..Default::default() };
		store.save(&settings).unwrap();
		settings.snap_gap = 2.0;
		store.save(&settings).unwrap();
		assert_eq!(store.load(), (settings, false));
		assert_eq!(read(&store.previous()).unwrap().snap_gap, 1.0);
		assert!(!store.folder().join("settings.json.tmp").exists());
		// 只看一眼时，读不到也不拿上一版写回去。
		fs::remove_file(store.file()).unwrap();
		assert!(store.peek().is_err() && !store.file().exists());
	}

	/// 上一版是只读的，用它恢复以后还要能接着保存。
	#[test]
	fn a_read_only_previous_version_does_not_block_saving() {
		let Folder(store) = &Folder::new("read-only");
		let settings = |snap_gap| AppSettings { snap_gap, ..Default::default() };
		store.save(&settings(1.0)).unwrap();
		store.save(&settings(2.0)).unwrap();
		let mut rights = fs::metadata(store.previous()).unwrap().permissions();
		rights.set_readonly(true);
		fs::set_permissions(store.previous(), rights).unwrap();
		fs::write(store.file(), "{ 坏了").unwrap();
		assert_eq!(store.load().0.snap_gap, 1.0);
		store.save(&settings(3.0)).unwrap();
		store.save(&settings(4.0)).unwrap();
		assert_eq!((read(&store.file()).unwrap().snap_gap, read(&store.previous()).unwrap().snap_gap), (4.0, 3.0));
	}

	/// 替换到一半时程序要是被强行结束，配置文件也还在。少了它，下次启动会当成第一次运行。
	///
	/// 系统自己换名字时偶尔也有一瞬间找不到，见 [`crate::replace`]。分两步改名的话，几乎每次都会有。
	#[test]
	fn the_file_is_there_all_the_time_while_saving() {
		let Folder(store) = &Folder::new("replace");
		let mut settings = AppSettings::default();
		store.save(&settings).unwrap();
		std::thread::scope(|scope| {
			let writer = scope.spawn(move || {
				for i in 1..=200 {
					settings.snap_gap = f64::from(i % 20);
					store.save(&settings).unwrap();
				}
			});
			let mut gaps = 0;
			while !writer.is_finished() {
				if store.peek().is_err() {
					gaps += 1;
					replace::tests::until(|| store.peek().is_ok());
				}
			}
			assert!(gaps <= 3, "200 次里有 {gaps} 次找不到");
		});
	}

	/// 刚启动时别的程序正占着配置文件，不能当成坏了，拿上一版盖掉。
	#[test]
	fn a_busy_file_is_not_a_damaged_one() {
		let Folder(store) = &Folder::new("busy");
		let settings = |snap_gap| AppSettings { snap_gap, ..Default::default() };
		store.save(&settings(1.0)).unwrap();
		store.save(&settings(2.0)).unwrap();
		let locked = fs::OpenOptions::new().read(true).share_mode(0).open(store.file()).unwrap();
		assert!(store.peek().is_err());
		let waiter = std::thread::spawn(move || {
			std::thread::sleep(std::time::Duration::from_millis(300));
			drop(locked);
		});
		assert_eq!(unhurried(|| store.load()), (settings(2.0), false));
		waiter.join().unwrap();
		assert!(!fs::read_dir(store.folder()).unwrap().flatten().any(|f| f.file_name().to_string_lossy().contains("broken")));
	}

	/// 换版本之前：占着就等，一直占着或者只读就说存不进去，磁盘上的还是原来的。
	#[test]
	fn saving_for_a_switch_says_whether_it_worked() {
		let Folder(store) = &Folder::new("for-switch");
		let settings = |snap_gap| AppSettings { snap_gap, ..Default::default() };
		store.save_for_switch(&settings(1.0)).unwrap();
		// 允许别人读写，不让删除，也就换不掉。
		let hold = || {
			let file = fs::OpenOptions::new().read(true).share_mode(3).open(store.file()).unwrap();
			assert!(replace::held(&store.save(&settings(9.0)).unwrap_err()));
			file
		};
		let file = hold();
		let waiter = std::thread::spawn(move || {
			std::thread::sleep(std::time::Duration::from_millis(300));
			drop(file);
		});
		unhurried(|| store.save_for_switch(&settings(2.0))).unwrap();
		waiter.join().unwrap();
		assert_eq!(store.peek().unwrap(), settings(2.0));
		let file = hold();
		assert!(replace::held(&store.save_for_switch(&settings(3.0)).unwrap_err()));
		drop(file);
		assert_eq!(store.peek().unwrap(), settings(2.0));
		let lock = |on| {
			let mut rights = fs::metadata(store.file()).unwrap().permissions();
			rights.set_readonly(on);
			fs::set_permissions(store.file(), rights).unwrap();
		};
		lock(true);
		assert!(replace::held(&store.save_for_switch(&settings(4.0)).unwrap_err()));
		assert_eq!(store.peek().unwrap(), settings(2.0));
		lock(false);
		store.save_for_switch(&settings(5.0)).unwrap();
		assert_eq!(store.peek().unwrap(), settings(5.0));
	}

	#[test]
	fn a_damaged_file_is_restored() {
		let Folder(store) = &Folder::new("damaged");
		let settings = AppSettings { snap_gap: 5.0, ..Default::default() };
		store.save(&settings).unwrap();
		store.save(&settings).unwrap();
		fs::write(store.file(), "{ \"SnapGap\": ").unwrap();
		assert_eq!(store.load().0.snap_gap, 5.0);
		assert_eq!(read(&store.file()).unwrap().snap_gap, 5.0);
		let broken = |f: fs::DirEntry| f.file_name().to_string_lossy().starts_with("settings.json.broken-2");
		assert!(fs::read_dir(store.folder()).unwrap().flatten().any(broken));
		fs::write(store.file(), "").unwrap();
		fs::write(store.previous(), "[]").unwrap();
		assert_eq!(store.load(), (AppSettings::default(), false));
	}

	#[test]
	fn only_the_newest_backups_stay() {
		let Folder(store) = &Folder::new("backups");
		let folder = store.folder().join("backups");
		fs::create_dir_all(&folder).unwrap();
		for i in 0..33 {
			fs::write(folder.join(format!("20200101-0000{i:02}-000-Manual.json")), "{}").unwrap();
		}
		fs::write(folder.join("别的文件.json"), "{}").unwrap();
		store.back_up(&AppSettings::default(), BackupReason::Organize).unwrap();
		let backups = store.backups();
		assert_eq!((backups.len(), backups[0].reason), (30, BackupReason::Organize));
		assert_eq!(backups[29].time, "20200101-000004-000");
		assert!(folder.join("别的文件.json").exists());
		assert!(read_exported(&backups[0].file).is_ok());
		assert!(read_exported(&folder.join("别的文件.json")).is_err());
	}
}
