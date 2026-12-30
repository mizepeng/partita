//! 盯着一个文件夹，说清楚改了哪些文件、哪个改成了哪个。

use std::path::{Path, PathBuf};

use windows::Win32::Foundation::{CloseHandle, HANDLE};
use windows::Win32::Storage::FileSystem::*;
use windows::Win32::System::IO::{CancelIoEx, GetOverlappedResult, OVERLAPPED};
use windows::Win32::System::Threading::CreateEventW;
use windows::core::{HSTRING, Result};

/// 一批变动。
#[derive(Debug, Default, PartialEq)]
pub struct Changes {
	/// 新建、删除、改了内容的。
	pub touched: Vec<PathBuf>,
	/// 原来的和现在的完整路径。
	pub renamed: Vec<(PathBuf, PathBuf)>,
}

/// 同一时间收集多少变动，装不下时系统只告诉我们「有变动」。
const BUFFER: usize = 16 * 1024 / 4;

pub struct Watch {
	pub folder: PathBuf,
	directory: HANDLE,
	/// 有变动时置位。
	pub ready: HANDLE,
	/// 系统会一直往这两处写，位置不能变。
	overlapped: Box<OVERLAPPED>,
	buffer: Box<[u32; BUFFER]>,
}

impl Watch {
	pub fn open(folder: &Path) -> Result<Self> {
		unsafe {
			let share = FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE;
			let flags = FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OVERLAPPED;
			let directory = CreateFileW(&HSTRING::from(folder), FILE_LIST_DIRECTORY.0, share, None, OPEN_EXISTING, flags, None)?;
			let ready = CreateEventW(None, true, false, None)?;
			let overlapped = Box::new(OVERLAPPED { hEvent: ready, ..Default::default() });
			let mut watch = Self { folder: folder.to_owned(), directory, ready, overlapped, buffer: Box::new([0; BUFFER]) };
			watch.listen()?;
			Ok(watch)
		}
	}

	fn listen(&mut self) -> Result<()> {
		let kinds = FILE_NOTIFY_CHANGE_FILE_NAME | FILE_NOTIFY_CHANGE_DIR_NAME | FILE_NOTIFY_CHANGE_LAST_WRITE | FILE_NOTIFY_CHANGE_SIZE | FILE_NOTIFY_CHANGE_ATTRIBUTES;
		let size = size_of_val(&*self.buffer) as u32;
		unsafe { ReadDirectoryChangesW(self.directory, self.buffer.as_mut_ptr().cast(), size, false, kinds, None, Some(&mut *self.overlapped), None) }
	}

	/// `ready` 置位后取出这一批，并接着监视。文件夹没了时返回错误。
	pub fn take(&mut self) -> Result<Changes> {
		let mut length = 0;
		unsafe { GetOverlappedResult(self.directory, &*self.overlapped, &mut length, false)? };
		// 名称是奇数个字时，结尾不足一格也要算上。
		let changes = parse(&self.folder, &self.buffer[..(length as usize).div_ceil(4)]);
		self.listen()?;
		Ok(changes)
	}
}

impl Drop for Watch {
	fn drop(&mut self) {
		unsafe {
			let mut length = 0;
			if CancelIoEx(self.directory, Some(&*self.overlapped)).is_ok() {
				// 等系统确认不再写了，才能释放缓冲区。
				let _ = GetOverlappedResult(self.directory, &*self.overlapped, &mut length, true);
			}
			let _ = CloseHandle(self.directory);
			let _ = CloseHandle(self.ready);
		}
	}
}

/// 系统写下的记录：下一条的距离、动作、名称的字节数，然后是名称。
fn parse(folder: &Path, records: &[u32]) -> Changes {
	let mut changes = Changes::default();
	let mut from = None;
	let mut start = 0;
	while let Some(&[next, action, length]) = records.get(start..start + 3) {
		let letters: Vec<u16> = records[start + 3..].iter().flat_map(|w| [*w as u16, (w >> 16) as u16]).take(length as usize / 2).collect();
		let path = folder.join(String::from_utf16_lossy(&letters));
		match FILE_ACTION(action) {
			FILE_ACTION_RENAMED_OLD_NAME => from = Some(path),
			FILE_ACTION_RENAMED_NEW_NAME => match from.take() {
				Some(from) => changes.renamed.push((from, path)),
				None => changes.touched.push(path),
			},
			_ if changes.touched.contains(&path) => {}
			_ => changes.touched.push(path),
		}
		if next == 0 {
			break;
		}
		start += next as usize / 4;
	}
	changes
}

/// 更新程序替换快捷方式时，先把旧文件改成备份名，再写新的。这不是用户改名，分区要继续认原来的路径。
pub fn is_replacement(from: &Path, to: &Path) -> bool {
	let shortcut = |path: &Path| path.extension().is_some_and(|e| e.eq_ignore_ascii_case("lnk"));
	shortcut(from) && !shortcut(to)
}

#[cfg(test)]
mod tests {
	use super::*;

	/// 按系统的格式拼一条记录。
	fn record(records: &mut Vec<u32>, action: FILE_ACTION, name: &str, last: bool) {
		let letters: Vec<u16> = name.encode_utf16().collect();
		let words: Vec<u32> = letters.chunks(2).map(|pair| u32::from(pair[0]) | u32::from(*pair.get(1).unwrap_or(&0)) << 16).collect();
		let next = if last { 0 } else { (3 + words.len()) as u32 * 4 };
		records.extend([next, action.0, letters.len() as u32 * 2]);
		records.extend(words);
	}

	#[test]
	fn records_become_changes() {
		let mut records = Vec::new();
		// 名称有奇数个字，也有偶数个字的。
		record(&mut records, FILE_ACTION_ADDED, "新文件.txt", false);
		record(&mut records, FILE_ACTION_MODIFIED, "新文件.txt", false);
		record(&mut records, FILE_ACTION_RENAMED_OLD_NAME, "a.txt", false);
		record(&mut records, FILE_ACTION_RENAMED_NEW_NAME, "山谷 1.txt", true);
		let folder = Path::new("C:\\桌面");
		let expected = Changes { touched: vec![folder.join("新文件.txt")], renamed: vec![(folder.join("a.txt"), folder.join("山谷 1.txt"))] };
		assert_eq!(parse(folder, &records), expected);
		assert_eq!(parse(folder, &[]), Changes::default());
	}

	#[test]
	fn replacing_a_shortcut_is_not_a_rename() {
		assert!(is_replacement(Path::new("C:\\a.LNK"), Path::new("C:\\a.lnk.bak")));
		assert!(!is_replacement(Path::new("C:\\a.lnk"), Path::new("C:\\b.lnk")));
		assert!(!is_replacement(Path::new("C:\\a.txt"), Path::new("C:\\b.md")));
	}
}
