//! 用写好的临时文件换掉正式文件，一次系统调用就换好，读到的不是旧的就是新的。
//! 规则与正式版 `Core/FileReplace.cs` 一致。
//!
//! 处理器占满时，同时在读的线程偶尔会有十几毫秒找不到它，2027-01-02 量到 7.5 万次里有 3 次。那是系统在那一次调用里面换名字，这里避不开，所以别一边换一边读。

use std::ffi::OsString;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::os::windows::ffi::OsStrExt;
use std::os::windows::fs::OpenOptionsExt;
use std::os::windows::io::AsRawHandle;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use windows::Win32::Foundation::{ERROR_ACCESS_DENIED, ERROR_LOCK_VIOLATION, ERROR_SHARING_VIOLATION, HANDLE};
use windows::Win32::Storage::FileSystem::{
	DELETE, FILE_ATTRIBUTE_NORMAL, FILE_FLAG_OPEN_REPARSE_POINT, FILE_SHARE_DELETE, FILE_SHARE_READ, FILE_SHARE_WRITE, FileRenameInfoEx, MOVEFILE_REPLACE_EXISTING, MOVEFILE_WRITE_THROUGH,
	MoveFileExW, SYNCHRONIZE, SetFileAttributesW, SetFileInformationByHandle,
};
use windows::core::HSTRING;

use crate::metrics::log;

/// `FILE_RENAME_FLAG_REPLACE_IF_EXISTS` 和 `FILE_RENAME_FLAG_POSIX_SEMANTICS`。
///
/// 不带「不管只读」那一个：用户把文件设成只读时不去改它，由调用处报错。标准库的 `fs::rename` 会带上，所以不用它。
const REPLACE: u32 = 0x1 | 0x2;

/// 文件被占着时最多等这么久。
const PATIENCE: Duration = Duration::from_secs(2);

#[cfg(not(test))]
fn patience() -> Duration {
	PATIENCE
}

#[cfg(test)]
use tests::patience;

/// 像是被别的程序占着。只读的、没有权限的也是这几种，分不出来。
pub fn held(error: &io::Error) -> bool {
	[ERROR_ACCESS_DENIED, ERROR_SHARING_VIOLATION, ERROR_LOCK_VIOLATION].iter().any(|e| error.raw_os_error() == Some(e.0 as i32))
}

/// 杀毒、索引、git 这类程序刚好开着文件时，过一会儿再试。等不到，或者是别的原因，照样返回错误。
pub fn patiently<T>(mut work: impl FnMut() -> io::Result<T>) -> io::Result<T> {
	let until = Instant::now() + patience();
	loop {
		match work() {
			Err(error) if held(&error) && Instant::now() < until => std::thread::sleep(Duration::from_millis(10)),
			result => return result,
		}
	}
}

/// 别的程序正占着 `file`、不让换掉时，等它放开，最多等到 [`patiently`] 的时限。只读的不用等，等也没有用。
pub fn settle(file: &Path) {
	// 不让别人删除的，要删除的权限就打不开，换掉它也要这个权限。这里打不开不算错，写的时候会说。
	let _ = patiently(|| OpenOptions::new().access_mode(DELETE.0).share_mode((FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE).0).open(file));
}

/// 先写到旁边并刷进磁盘再换上，写到一半断电不会留下坏文件。`previous` 不为空时，换下来的那一份留在那里。
///
/// 换不了时返回错误，原来的文件不动，也不留下临时文件。
pub fn write(file: &Path, content: &[u8], previous: Option<&Path>) -> io::Result<()> {
	let temporary = beside(file);
	let create = || {
		let mut output = File::create(&temporary)?;
		output.write_all(content)?;
		output.sync_all()
	};
	create().and_then(|()| over(&temporary, file, previous)).inspect_err(|_| _ = fs::remove_file(&temporary))
}

/// 换上之前先写在哪里。
fn beside(file: &Path) -> PathBuf {
	let mut name = OsString::from(file);
	name.push(".tmp");
	PathBuf::from(name)
}

/// 把 `temporary` 改名成同一个文件夹里的 `file`，原来有的盖掉。
///
/// 不用系统的 `ReplaceFile`：它要改两次名，中间正式文件不在，处理器被占满时能有半秒，这时断电就像第一次运行。
pub fn over(temporary: &Path, file: &Path, previous: Option<&Path>) -> io::Result<()> {
	if let Some(previous) = previous.filter(|_| file.exists())
		&& let Err(error) = keep(file, previous)
	{
		// 留不下上一版也照样存。
		log(format_args!("留不下上一版 {}：{error}", previous.file_name().unwrap_or_default().display()));
	}
	rename(temporary, file)
}

/// 把 `file` 抄一份到 `previous`。先抄成临时文件再换上，抄到一半断电不会弄坏原来的上一版，别的程序正开着它也换得了。
fn keep(file: &Path, previous: &Path) -> io::Result<()> {
	let temporary = beside(previous);
	let copy = || {
		fs::copy(file, &temporary)?;
		// 只读也会一起抄过来，那样以后就换不掉它了。
		plain(&temporary)?;
		rename(&temporary, previous).or_else(|error| {
			// 以前的版本可能已经把只读抄了过去。
			if !previous.metadata()?.permissions().readonly() {
				return Err(error);
			}
			plain(previous)?;
			rename(&temporary, previous)
		})
	};
	copy().inspect_err(|_| _ = fs::remove_file(&temporary))
}

/// 去掉只读、隐藏这些属性。
pub fn plain(file: &Path) -> io::Result<()> {
	unsafe { SetFileAttributesW(&HSTRING::from(file), FILE_ATTRIBUTE_NORMAL) }.map_err(|_| io::Error::last_os_error())
}

fn rename(from: &Path, to: &Path) -> io::Result<()> {
	static REPORTED: AtomicBool = AtomicBool::new(false);
	let Err(reason) = supplant(from, to) else {
		return Ok(());
	};
	// 很旧的 Windows 10 和不是 NTFS 的磁盘不支持上面的办法，改用普通的改名。文件被占着或者只读时它也不行，由它报错。
	unsafe { MoveFileExW(&HSTRING::from(from), &HSTRING::from(to), MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH) }.map_err(|_| io::Error::last_os_error())?;
	if !REPORTED.swap(true, Ordering::Relaxed) {
		log(format_args!("不能直接盖过去（{reason}），{} 改用普通的改名，本次运行不再提示", to.file_name().unwrap_or_default().display()));
	}
	Ok(())
}

/// 一步盖过去。杀毒、备份、索引之类的程序正开着 `to`，只要它们允许删除，也换得了，它们读到的还是原来的内容。
fn supplant(from: &Path, to: &Path) -> io::Result<()> {
	let source = OpenOptions::new()
		.access_mode(DELETE.0 | SYNCHRONIZE.0)
		.share_mode((FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE).0)
		.custom_flags(FILE_FLAG_OPEN_REPARSE_POINT.0)
		.open(from)?;
	let name: Vec<u8> = std::path::absolute(to)?.as_os_str().encode_wide().flat_map(u16::to_le_bytes).collect();
	// `FILE_RENAME_INFO`：标志、所在文件夹的句柄（不用，按指针对齐）、文件名的字节数，后面接着以零结尾的文件名。
	let head = 2 * size_of::<usize>();
	let mut info = vec![0u8; head + size_of::<u32>() + name.len() + size_of::<u16>()];
	info[..4].copy_from_slice(&REPLACE.to_le_bytes());
	info[head..head + 4].copy_from_slice(&(name.len() as u32).to_le_bytes());
	info[head + 4..head + 4 + name.len()].copy_from_slice(&name);
	// 系统要求按指针对齐。
	let aligned: Vec<u64> = info.chunks(8).map(|c| std::array::from_fn(|i| c.get(i).copied().unwrap_or_default())).map(u64::from_le_bytes).collect();
	unsafe { SetFileInformationByHandle(HANDLE(source.as_raw_handle()), FileRenameInfoEx, aligned.as_ptr().cast(), info.len() as u32) }.map_err(|_| io::Error::last_os_error())
}

#[cfg(test)]
pub mod tests {
	use std::cell::Cell;
	use std::os::windows::fs::MetadataExt;

	use windows::Win32::Storage::FileSystem::{FILE_ATTRIBUTE_HIDDEN, FILE_ATTRIBUTE_READONLY};

	use super::*;

	/// 等到 `done`，10 秒还不行就算失败。
	pub fn until(done: impl Fn() -> bool) {
		let start = Instant::now();
		while !done() {
			assert!(start.elapsed() < Duration::from_secs(10), "一直等不到");
			std::thread::sleep(Duration::from_millis(1));
		}
	}

	thread_local! {
		static LIMIT: Cell<Duration> = const { Cell::new(PATIENCE) };
	}

	pub fn patience() -> Duration {
		LIMIT.get()
	}

	/// 本线程做 `work` 时，文件被占着最多等 30 秒。
	///
	/// 等得到的测试用它：处理器占满时，放开文件的那个线程可能两秒里都轮不到。放开了就不再等，平时不会变慢。等不到的测试照用正式的时限。
	pub fn unhurried<T>(work: impl FnOnce() -> T) -> T {
		LIMIT.set(Duration::from_secs(30));
		let result = work();
		LIMIT.set(PATIENCE);
		result
	}

	/// 每个测试用自己的临时文件夹，结束时删掉。
	struct Folder(PathBuf);

	impl Folder {
		fn new(name: &str) -> Self {
			let folder = std::env::temp_dir().join(format!("partita-replace-{}-{name}", std::process::id()));
			let _ = fs::remove_dir_all(&folder);
			fs::create_dir_all(&folder).unwrap();
			Self(folder)
		}

		fn names(&self) -> Vec<String> {
			let mut names: Vec<String> = fs::read_dir(&self.0).unwrap().map(|f| f.unwrap().file_name().into_string().unwrap()).collect();
			names.sort();
			names
		}
	}

	impl Drop for Folder {
		fn drop(&mut self) {
			for file in fs::read_dir(&self.0).into_iter().flatten().flatten() {
				let _ = plain(&file.path());
			}
			let _ = fs::remove_dir_all(&self.0);
		}
	}

	/// 像别的程序那样开着一个文件，`share` 是它允许别人做什么。
	pub fn hold(file: &Path, share: u32) -> File {
		OpenOptions::new().read(true).share_mode(share).open(file).unwrap()
	}

	fn text(file: &Path) -> String {
		fs::read_to_string(file).unwrap()
	}

	#[test]
	fn the_previous_version_is_kept() {
		let folder = Folder::new("keep");
		let (file, previous) = (folder.0.join("a.json"), folder.0.join("a.json.bak"));
		write(&file, b"1", Some(&previous)).unwrap();
		assert_eq!(folder.names(), ["a.json"]);
		write(&file, b"2", Some(&previous)).unwrap();
		write(&file, b"3", Some(&previous)).unwrap();
		assert_eq!((text(&file), text(&previous)), ("3".into(), "2".into()));
		assert_eq!(folder.names(), ["a.json", "a.json.bak"]);
	}

	/// 杀毒、备份、搜索索引这类程序开着文件时允许别人改名和删除。
	#[test]
	fn files_others_are_reading_can_be_replaced() {
		let folder = Folder::new("held");
		let (file, previous) = (folder.0.join("a.json"), folder.0.join("a.json.bak"));
		write(&file, b"1", Some(&previous)).unwrap();
		write(&file, b"2", Some(&previous)).unwrap();
		let share = (FILE_SHARE_READ | FILE_SHARE_DELETE).0;
		let (held, old) = (hold(&file, share), hold(&previous, share));
		write(&file, b"3", Some(&previous)).unwrap();
		assert_eq!((text(&file), text(&previous)), ("3".into(), "2".into()));
		// 开着的那两份读到的还是原来的内容。
		assert_eq!((io::read_to_string(&held).unwrap(), io::read_to_string(&old).unwrap()), ("2".into(), "1".into()));
		drop((held, old));
		assert_eq!(folder.names(), ["a.json", "a.json.bak"]);
	}

	#[test]
	fn a_locked_previous_version_does_not_stop_saving() {
		let folder = Folder::new("locked-previous");
		let (file, previous) = (folder.0.join("a.json"), folder.0.join("a.json.bak"));
		write(&file, b"1", Some(&previous)).unwrap();
		write(&file, b"2", Some(&previous)).unwrap();
		let held = hold(&previous, 0);
		write(&file, b"3", Some(&previous)).unwrap();
		drop(held);
		assert_eq!((text(&file), text(&previous)), ("3".into(), "1".into()));
		assert_eq!(folder.names(), ["a.json", "a.json.bak"]);
		write(&file, b"4", Some(&previous)).unwrap();
		assert_eq!((text(&file), text(&previous)), ("4".into(), "3".into()));
	}

	#[test]
	fn a_locked_file_is_left_alone() {
		let folder = Folder::new("locked");
		let file = folder.0.join("a.json");
		write(&file, b"1", None).unwrap();
		let held = hold(&file, FILE_SHARE_READ.0);
		assert!(write(&file, b"2", None).is_err());
		drop(held);
		assert_eq!((text(&file), folder.names()), ("1".into(), vec!["a.json".to_owned()]));
		write(&file, b"3", None).unwrap();
		assert_eq!(text(&file), "3");
	}

	#[test]
	fn a_read_only_file_does_not_spoil_the_previous_version() {
		let folder = Folder::new("read-only");
		let (file, previous) = (folder.0.join("a.json"), folder.0.join("a.json.bak"));
		let attributes = |file: &Path| fs::metadata(file).unwrap().file_attributes();
		let protect = |file: &Path| unsafe { SetFileAttributesW(&HSTRING::from(file), FILE_ATTRIBUTE_READONLY | FILE_ATTRIBUTE_HIDDEN) }.unwrap();
		write(&file, b"1", Some(&previous)).unwrap();
		protect(&file);
		// 用户不让改，报错，原来的不动。上一版照抄，但是不能也变成只读。
		assert!(write(&file, b"2", Some(&previous)).is_err());
		assert_eq!((text(&file), text(&previous)), ("1".into(), "1".into()));
		assert_eq!(attributes(&previous) & (FILE_ATTRIBUTE_READONLY | FILE_ATTRIBUTE_HIDDEN).0, 0);
		assert_eq!(folder.names(), ["a.json", "a.json.bak"]);
		plain(&file).unwrap();
		write(&file, b"3", Some(&previous)).unwrap();
		write(&file, b"4", Some(&previous)).unwrap();
		assert_eq!((text(&file), text(&previous)), ("4".into(), "3".into()));
		// 以前的版本留下的只读备份，也能接着更新。
		protect(&previous);
		write(&file, b"5", Some(&previous)).unwrap();
		assert_eq!((text(&file), text(&previous)), ("5".into(), "4".into()));
		assert_eq!(folder.names(), ["a.json", "a.json.bak"]);
	}
}
