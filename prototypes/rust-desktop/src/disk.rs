//! 桌面上的磁盘图标，由 Windhawk 的 Desktop Disk Icon 模组放上去。规则与 WPF 版 `Core/DesktopDisk.cs` 一致。
//!
//! 模组按盘符登记桌面对象，只有资源管理器认得它们。标识只说明是哪个盘符，现在插着哪个卷要另外核对：
//! 换了卷、图标没了又出现、资源管理器重启以后，旧的菜单、拖动和打开都不能再用在新的上面。

use std::collections::HashMap;

use serde::{Deserialize, Serialize};
use windows::Win32::Storage::FileSystem::{GetDriveTypeW, GetVolumeInformationW, GetVolumeNameForVolumeMountPointW};
use windows::Win32::System::Diagnostics::Debug::{SEM_FAILCRITICALERRORS, SetThreadErrorMode, THREAD_ERROR_MODE};
use windows::Win32::System::WindowsProgramming::{DRIVE_CDROM, DRIVE_FIXED, DRIVE_REMOVABLE};
use windows::Win32::UI::Shell::{SHFILEINFOW, SHGFI_TYPENAME, SHGetFileInfoW};
use windows::core::HSTRING;

use crate::digest::random;
use crate::text::{fold, settings as t};

/// 完整的标识在后面接两位十六进制的盘符编号和一个右花括号，00 是 A，19 是 Z。
const PREFIX: &str = "::{D3F0A1B2-C3D4-4E5F-8A9B-0C1D2E3F4A";

/// 一个标识说的是哪个盘符。写法差一点都不算，不去猜。
pub fn letter(key: &str) -> Option<char> {
	let (start, rest) = key.split_at_checked(PREFIX.len())?;
	let digits = rest.strip_suffix('}').filter(|d| d.len() == 2 && d.bytes().all(|b| b.is_ascii_hexdigit()))?;
	let index = u8::from_str_radix(digits, 16).ok().filter(|&i| i < 26 && start.eq_ignore_ascii_case(PREFIX))?;
	Some(char::from(b'A' + index))
}

/// 挂在一个盘符上的卷。
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Volume {
	/// 挂载点的卷路径，`\\?\Volume{…}\`。
	id: String,
	/// 文件系统的序列号，光驱换了盘只有它会变。
	serial: u32,
	label: String,
}

/// 一个磁盘图标。相等就是同一个，还能接着用。
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Disk {
	pub letter: char,
	/// 读不全时没有，比如空的读卡器。
	volume: Option<Volume>,
	/// 每次重新认出来都不同。
	turn: u64,
}

impl Disk {
	pub fn new(letter: char, volume: Option<Volume>) -> Self {
		Self { letter, volume, turn: u64::from_le_bytes(random()) }
	}

	pub const fn can_open(&self) -> bool {
		self.volume.is_some()
	}

	/// 现在挂着的还是那个卷。设备慢时要等，不在界面线程上问。
	pub fn is_mounted(&self) -> bool {
		self.can_open() && read_volume(self.letter) == self.volume
	}

	/// 换图标的依据。
	pub fn version(&self) -> String {
		format!("disk {:x}", self.turn)
	}

	/// 显示的名称。`shown` 是资源管理器写的，它可能还是上一个卷的，只有对得上才用。
	pub fn name(&self, shown: Option<&str>) -> String {
		let Some(volume) = &self.volume else {
			return t::disk_icon().to_owned();
		};
		let label = if volume.label.trim().is_empty() { type_name(self.letter).unwrap_or_else(|| t::disk_icon().to_owned()) } else { volume.label.clone() };
		let name = format!("{label} ({})", self.letter);
		shown.filter(|shown| fold(shown) == fold(&name)).map_or(name, str::to_owned)
	}
}

/// 桌面上现在的磁盘图标。
#[derive(Default)]
pub struct Disks(HashMap<char, Disk>);

impl Disks {
	/// 又看到这个盘符的图标了。还是原来的卷就还是原来那一个。
	pub fn bind(&mut self, letter: char, volume: Option<Volume>) -> Disk {
		let known = self.0.entry(letter).or_insert_with(|| Disk::new(letter, volume.clone()));
		if known.volume != volume {
			*known = Disk::new(letter, volume);
		}
		known.clone()
	}

	/// 只留下还在桌面上的。
	pub fn keep(&mut self, there: impl Fn(char) -> bool) {
		self.0.retain(|&letter, _| there(letter));
	}
}

/// 一个盘符的根目录。
pub fn root(letter: char) -> String {
	format!("{letter}:\\")
}

/// 读出现在挂着的卷。只认可移动磁盘、固定磁盘和光驱，读的中途换了也不算。
pub fn read_volume(letter: char) -> Option<Volume> {
	let root = HSTRING::from(root(letter));
	let mut before = THREAD_ERROR_MODE::default();
	unsafe {
		// 读卡器里没有卡时不弹「请插入磁盘」。
		SetThreadErrorMode(SEM_FAILCRITICALERRORS, Some(&mut before)).ok()?;
		let volume = (|| {
			if ![DRIVE_REMOVABLE, DRIVE_FIXED, DRIVE_CDROM].contains(&GetDriveTypeW(&root)) {
				return None;
			}
			let id = volume_id(&root)?;
			let (mut label, mut serial) = ([0u16; 261], 0);
			GetVolumeInformationW(&root, Some(&mut label), Some(&mut serial), None, None, None).ok()?;
			(volume_id(&root)? == id).then(|| Volume { id, serial, label: text(&label) })
		})();
		let _ = SetThreadErrorMode(before, None);
		volume
	}
}

fn text(buffer: &[u16]) -> String {
	String::from_utf16_lossy(&buffer[..buffer.iter().position(|&c| c == 0).unwrap_or(buffer.len())])
}

fn volume_id(root: &HSTRING) -> Option<String> {
	let mut buffer = [0u16; 64];
	unsafe { GetVolumeNameForVolumeMountPointW(root, &mut buffer) }.ok()?;
	is_volume(&text(&buffer)).then(|| fold(&text(&buffer)))
}

/// 是 `\\?\Volume{…}\` 这样的路径，花括号里是一个不全为零的编号。
fn is_volume(path: &str) -> bool {
	let Some((start, rest)) = path.split_at_checked(r"\\?\Volume{".len()) else {
		return false;
	};
	let Some(id) = rest.strip_suffix("}\\").filter(|_| start.eq_ignore_ascii_case(r"\\?\Volume{")) else {
		return false;
	};
	let lengths: Vec<usize> = id.split('-').map(str::len).collect();
	lengths == [8, 4, 4, 4, 12] && id.bytes().all(|b| b == b'-' || b.is_ascii_hexdigit()) && id.bytes().any(|b| b != b'-' && b != b'0')
}

/// 系统怎么称呼这类磁盘，比如「本地磁盘」。
fn type_name(letter: char) -> Option<String> {
	let mut info = SHFILEINFOW::default();
	let found = unsafe { SHGetFileInfoW(&HSTRING::from(root(letter)), Default::default(), Some(&mut info), size_of::<SHFILEINFOW>() as u32, SHGFI_TYPENAME) };
	let name = text(&{ info.szTypeName });
	(found != 0 && !name.trim().is_empty()).then_some(name)
}

/// 一个盘符的标识。
pub fn key_of(letter: char) -> String {
	format!("{PREFIX}{:02X}}}", letter as u32 - 'A' as u32)
}

#[cfg(test)]
mod tests {
	use super::*;

	fn volume(id: char, serial: u32, label: &str) -> Option<Volume> {
		Some(Volume { id: format!(r"\\?\VOLUME{{{id}}}\"), serial, label: label.to_owned() })
	}

	#[test]
	fn only_the_exact_pattern_names_a_letter() {
		for index in 0..=255u32 {
			let wanted = (index < 26).then(|| char::from(b'A' + index as u8));
			for key in [format!("{PREFIX}{index:02X}}}"), format!("{PREFIX}{index:02x}}}").to_lowercase()] {
				assert_eq!(letter(&key), wanted, "{key}");
			}
		}
		let good = key_of('C');
		assert_eq!((good.as_str(), letter(&good)), ("::{D3F0A1B2-C3D4-4E5F-8A9B-0C1D2E3F4A02}", Some('C')));
		let odd = ["", "C:\\", "::{20D04FE0-3AEA-1069-A2D8-08002B30309D}", "::{D3F0A1B2-C3D4-4E5F-8A9B-0C1D2E3F4A2}", "::{D3F0A1B2-C3D4-4E5F-8A9B-0C1D2E3F4A02", "::{D3F0A1B2-C3D4-4E5F-8A9B-0C1D2E3F4A002}"];
		let more = ["::{D3F0A1B2-C3D4-4E5F-8A9B-0C1D2E3F4A+2}", "::{D3F0A1B2-C3D4-4E5F-8A9B-0C1D2E3F4A 2}", "::{D3F0A1B2-C3D4-4E5F-8A9B-0C1D2E3F4B02}", "{D3F0A1B2-C3D4-4E5F-8A9B-0C1D2E3F4A02}", "::{D3F0A1B2-C3D4-4E5F-8A9B-0C1D2E3F4A02}\\", "::{D3F0A1B2-C3D4-4E5F-8A9B-0C1D2E3F4A0磁}"];
		assert!(odd.iter().chain(&more).all(|key| letter(key).is_none()));
	}

	#[test]
	fn a_disk_lasts_as_long_as_its_volume() {
		let mut disks = Disks::default();
		let first = disks.bind('E', volume('1', 7, "照片"));
		assert_eq!(disks.bind('E', volume('1', 7, "照片")), first);
		let others = [volume('2', 7, "照片"), volume('2', 8, "照片"), volume('2', 8, "音乐"), None, volume('2', 8, "音乐")];
		let mut last = first;
		for other in others {
			let next = disks.bind('E', other);
			assert_ne!(next, last);
			assert_ne!(next.version(), last.version());
			last = next;
		}
		// 图标没了再出现，就算还是那个卷也是另一个。
		let kept = disks.bind('F', None);
		disks.keep(|letter| letter == 'F');
		assert_eq!(disks.bind('F', None), kept);
		assert_ne!(disks.bind('E', volume('2', 8, "音乐")), last);
	}

	#[test]
	fn names_follow_the_volume() {
		let named = |label: &str, shown: Option<&str>| Disk::new('E', volume('1', 7, label)).name(shown);
		assert_eq!(named("Photos", None), "Photos (E)");
		assert_eq!(named("Photos", Some("PHOTOS (e)")), "PHOTOS (e)");
		assert_eq!(named("Photos", Some("Music (E)")), "Photos (E)");
		assert_eq!(Disk::new('E', None).name(Some("Photos (E)")), t::disk_icon());
	}

	#[test]
	fn volumes_are_checked_carefully() {
		assert!(is_volume(r"\\?\Volume{0e5b1c3a-0000-0000-0000-100000000000}\"));
		let bad = [r"\\?\Volume{00000000-0000-0000-0000-000000000000}\", r"\\?\Volume{0e5b1c3a-0000-0000-0000-100000000000}", r"\\?\Volume{0e5b1c3a}\", r"\\?\Volume{ze5b1c3a-0000-0000-0000-100000000000}\", "C:\\", ""];
		assert!(!bad.iter().any(|path| is_volume(path)));
		// 系统盘一定读得出来，读几次都一样。
		let system = std::env::var("SystemDrive").unwrap().chars().next().unwrap();
		let found = read_volume(system);
		assert!(found.is_some() && read_volume(system) == found);
		let disk = Disk::new(system, found);
		assert!(disk.is_mounted() && disk.name(None).ends_with(&format!(" ({system})")));
		// 没有用到的盘符。
		if let Some(empty) = ('A'..='Z').find(|&l| unsafe { GetDriveTypeW(&HSTRING::from(root(l))) } == 1) {
			assert!(read_volume(empty).is_none() && !Disk::new(empty, None).is_mounted());
		}
	}
}
