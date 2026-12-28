//! 设了密码的分区里的东西，搜文件时不能露出来：映射的文件夹、分区里的图标，和它们指向的地方。
//! 规则与 WPF 版 `SearchProtection` 一致，只看这些路径和搜到的几个文件的属性，不列文件夹。

use std::collections::HashSet;
use std::path::Path;

use windows::Win32::Foundation::{CloseHandle, HANDLE};
use windows::Win32::Storage::FileSystem::{
	BY_HANDLE_FILE_INFORMATION, CreateFileW, FILE_ATTRIBUTE_DIRECTORY, FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_NO_RECALL, FILE_READ_ATTRIBUTES, FILE_SHARE_DELETE, FILE_SHARE_READ, FILE_SHARE_WRITE,
	GETFINALPATHNAMEBYHANDLE_FLAGS, GetDriveTypeW, GetFileInformationByHandle, GetFinalPathNameByHandleW, OPEN_EXISTING, VOLUME_NAME_GUID,
};
use windows::core::HSTRING;

use crate::text::fold;

const REMOVABLE: u32 = 2;
const FIXED: u32 = 3;
const RAM: u32 = 6;

/// 快捷方式最多跟几层。
const DEEPEST: usize = 4;

/// 本机磁盘上写得规规矩矩的完整路径。
pub fn local(path: &str) -> bool {
	let bytes = path.as_bytes();
	let plain = bytes.len() >= 4 && path.encode_utf16().count() <= 32_767 && bytes[0].is_ascii_alphabetic() && &bytes[1..3] == b":\\";
	// 冒号后面还有冒号是文件里的另一份数据，`.`、`..`、连着的反斜杠和末尾的点、空格都会被系统改写成别的路径。
	let written = plain && !path[2..].contains([':', '/', '\0']) && !path.chars().any(char::is_control) && path[3..].trim_end_matches('\\').split('\\').all(|part| !part.is_empty() && !part.ends_with(['.', ' ']));
	written && matches!(unsafe { GetDriveTypeW(&HSTRING::from(&path[..3])) }, FIXED | REMOVABLE | RAM)
}

struct Facts {
	/// 用卷的编号写的路径，盘符别名、短路径和连接点都统一了。
	place: String,
	folder: bool,
	links: u32,
}

struct Open(HANDLE);

impl Drop for Open {
	fn drop(&mut self) {
		let _ = unsafe { CloseHandle(self.0) };
	}
}

/// 只要属性，不打开内容，也不把云端的文件拉回来。
fn facts(path: &str) -> Option<Facts> {
	if !local(path) {
		return None;
	}
	unsafe {
		let share = FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE;
		let file = Open(CreateFileW(&HSTRING::from(path), FILE_READ_ATTRIBUTES.0, share, None, OPEN_EXISTING, FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_NO_RECALL, None).ok()?);
		let mut info = BY_HANDLE_FILE_INFORMATION::default();
		GetFileInformationByHandle(file.0, &mut info).ok()?;
		let flags = GETFINALPATHNAMEBYHANDLE_FLAGS(VOLUME_NAME_GUID.0);
		let mut place = vec![0u16; 512];
		let mut length = GetFinalPathNameByHandleW(file.0, &mut place, flags) as usize;
		if length >= place.len() && length <= 32_768 {
			place.resize(length + 1, 0);
			length = GetFinalPathNameByHandleW(file.0, &mut place, flags) as usize;
		}
		if length == 0 || length >= place.len() {
			return None;
		}
		let place = String::from_utf16_lossy(&place[..length]).trim_end_matches('\\').to_owned();
		Some(Facts { place, folder: info.dwFileAttributes & FILE_ATTRIBUTE_DIRECTORY.0 != 0, links: info.nNumberOfLinks })
	}
}

/// 一次搜索的保护范围。
pub struct Guard {
	roots: HashSet<String>,
	/// 读快捷方式指向哪里。
	target: fn(&Path) -> Option<String>,
}

impl Guard {
	/// `paths` 里有一个看不清就算不出范围，这次不能搜。
	pub fn new(paths: &[String], target: fn(&Path) -> Option<String>) -> Option<Self> {
		let mut guard = Self { roots: HashSet::new(), target };
		paths.iter().all(|p| guard.protect(p, 0)).then_some(guard)
	}

	fn protect(&mut self, path: &str, depth: usize) -> bool {
		let Some(facts) = facts(path).filter(|_| depth <= DEEPEST) else {
			return false;
		};
		self.roots.extend([fold(path.trim_end_matches('\\')), fold(&facts.place)]);
		match follow(path, &facts) {
			Follow::Stay => true,
			Follow::Shortcut => (self.target)(Path::new(path)).is_some_and(|t| self.protect(&t, depth + 1)),
			Follow::Unknown => false,
		}
	}

	/// 这个文件能不能列出来。看不清的都不列。
	pub fn allows(&self, path: &str) -> bool {
		self.free(path, 0)
	}

	fn free(&self, path: &str, depth: usize) -> bool {
		let Some(facts) = facts(path).filter(|_| depth <= DEEPEST) else {
			return false;
		};
		if facts.folder && depth == 0 {
			return false;
		}
		if self.roots.is_empty() {
			return true;
		}
		// 同一个文件可能有几个名字，其中一个在保护的文件夹里，不能只看这一个。
		if !facts.folder && facts.links > 1 || self.covers(path) || self.covers(&facts.place) {
			return false;
		}
		match follow(path, &facts) {
			Follow::Stay => true,
			Follow::Shortcut => (self.target)(Path::new(path)).is_some_and(|t| self.free(&t, depth + 1)),
			Follow::Unknown => false,
		}
	}

	/// 它自己或者上面哪一级在保护范围里。
	fn covers(&self, path: &str) -> bool {
		let mut rest = path.trim_end_matches('\\');
		loop {
			if self.roots.contains(&fold(rest)) {
				return true;
			}
			match rest.rfind('\\') {
				Some(at) => rest = rest[..at].trim_end_matches('\\'),
				None => return false,
			}
			if rest.is_empty() {
				return false;
			}
		}
	}
}

enum Follow {
	Stay,
	Shortcut,
	/// 网址快捷方式，说不清它指向哪里。
	Unknown,
}

fn follow(path: &str, facts: &Facts) -> Follow {
	let kind = |k: &str| [path, &facts.place].iter().any(|p| fold(p).ends_with(k));
	if facts.folder {
		Follow::Stay
	} else if kind(".LNK") {
		Follow::Shortcut
	} else if kind(".URL") {
		Follow::Unknown
	} else {
		Follow::Stay
	}
}

#[cfg(test)]
mod tests {
	use super::*;

	struct Folder(std::path::PathBuf);

	impl Folder {
		fn new(name: &str) -> Self {
			let folder = std::env::temp_dir().join(format!("partita-{name}-{}", std::process::id()));
			std::fs::create_dir_all(folder.join("锁着")).unwrap();
			std::fs::create_dir_all(folder.join("锁着的旁边")).unwrap();
			for file in [r"锁着\甲.txt", r"锁着的旁边\乙.txt", "丙.txt", "到甲.lnk", "到丙.lnk", "网址.url"] {
				std::fs::write(folder.join(file), file).unwrap();
			}
			// 临时文件夹可能是短路径写法。
			Self(folder)
		}

		fn path(&self, name: &str) -> String {
			self.0.join(name).to_string_lossy().into_owned()
		}
	}

	impl Drop for Folder {
		fn drop(&mut self) {
			let _ = std::fs::remove_dir_all(&self.0);
		}
	}

	/// 测试用的快捷方式不是真的，指向哪里看名字。
	fn target(path: &Path) -> Option<String> {
		let to = if path.ends_with("到甲.lnk") { r"锁着\甲.txt" } else { "丙.txt" };
		Some(path.parent()?.join(to).to_string_lossy().into_owned())
	}

	#[test]
	fn only_plain_local_paths_count() {
		let system = std::env::var("SystemDrive").unwrap();
		assert!(local(&format!(r"{system}\Windows")));
		for bad in ["", "C:", r"C:\", r"\\server\share\x", r"C:\a/b", r"C:\a:b", r"C:\a\..\b", r"C:\a\.", r"C:\a. \b", "C:\\a\u{1}", r"C:\a\\b", r"\\?\C:\a"] {
			assert!(!local(bad), "{bad}");
		}
	}

	#[test]
	fn locked_things_stay_hidden() {
		let f = Folder::new("guard");
		let guard = Guard::new(&[f.path("锁着")], target).unwrap();
		assert!(!guard.allows(&f.path(r"锁着\甲.txt")));
		assert!(!guard.allows(&f.path(r"锁着\甲.TXT").to_uppercase()));
		assert!(guard.allows(&f.path(r"锁着的旁边\乙.txt")));
		assert!(guard.allows(&f.path("丙.txt")));
		assert!(!guard.allows(&f.path("到甲.lnk")));
		assert!(guard.allows(&f.path("到丙.lnk")));
		// 说不清的、不在了的、文件夹都不列。
		assert!(!guard.allows(&f.path("网址.url")));
		assert!(!guard.allows(&f.path("没有.txt")));
		assert!(!guard.allows(&f.path("锁着的旁边")));
	}

	#[test]
	fn other_names_of_a_locked_file_stay_hidden() {
		let f = Folder::new("links");
		std::fs::hard_link(f.0.join(r"锁着\甲.txt"), f.0.join("另一个名字.txt")).unwrap();
		let guard = Guard::new(&[f.path("锁着")], target).unwrap();
		assert!(!guard.allows(&f.path("另一个名字.txt")));
		// 没有要保护的就不管。
		assert!(Guard::new(&[], target).unwrap().allows(&f.path("另一个名字.txt")));
	}

	#[test]
	fn shortcuts_protect_what_they_point_at() {
		let f = Folder::new("targets");
		let guard = Guard::new(&[f.path("到丙.lnk")], target).unwrap();
		assert!(!guard.allows(&f.path("丙.txt")));
		assert!(guard.allows(&f.path(r"锁着的旁边\乙.txt")));
		// 有一个看不清，就不能搜。
		assert!(Guard::new(&[f.path("没有.txt")], target).is_none());
		assert!(Guard::new(&[f.path("网址.url")], target).is_none());
	}
}
