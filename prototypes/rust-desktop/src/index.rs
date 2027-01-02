//! 内置搜索组件的索引文件：启动组件以前认出断电弄坏的，组件退出以后写进磁盘，还有组件自己报告索引坏了的错误框。
//! 和经典版用同一套规则，两版换着用也一样。
//!
//! 组件直接在原文件上从头写。断电时长度已经记下，没来得及写的那一段读出来是零，所以零总是从某处一直到末尾。
//! 组件自己认得出空的、截断的、开头不对的和中间缺一块的，会直接重建；只有末尾是零、结构还读得通的骗得过它，
//! 它照样读进来，退出时再存回去，一直坏着，或者一有文件变化就弹错误框，卡在那里不退出。

use std::fmt::{self, Display, Formatter};
use std::fs::{File, OpenOptions};
use std::io::{Error, Read, Seek, SeekFrom};
use std::os::windows::fs::OpenOptionsExt;
use std::path::Path;

use windows::Win32::Foundation::{HWND, LPARAM};
use windows::Win32::Storage::FileSystem::{FILE_SHARE_DELETE, FILE_SHARE_READ};
use windows::Win32::UI::WindowsAndMessaging::{EnumChildWindows, EnumWindows, GetClassNameW, GetWindowTextW, GetWindowThreadProcessId};
use windows::core::BOOL;

/// 没有压缩的索引的开头，和现在这一版组件的格式。
const MAGIC: &[u8] = b"ESDb";
const VERSION: &[u8] = &[0x14, 0, 7, 1];
/// 开头有多长：标志在第 8 个字节，文件数在第 16 个。
const HEADER: usize = 20;
/// 存了哪几张排序表。
const SORTED: u32 = 0x7F00;
/// 没有排序表时，末尾这么多个零才算坏。正常的最多只有几十个，没有文件的索引也一样。
const TAIL: usize = 256;
/// 错误框里的一句，写死在组件里，不跟着语言变。
const REPORT: &str = "database is corrupt";

/// 索引坏成什么样。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Damage {
	/// 排序表里有这么多个零，正常时最多一个。后一项是文件多大。
	Sorting(usize, u64),
	/// 末尾有这么多个零。
	Tail(usize, u64),
}

impl Display for Damage {
	fn fmt(&self, f: &mut Formatter) -> fmt::Result {
		match self {
			Self::Sorting(count, size) => write!(f, "排序表里有 {count} 个零，文件 {size} 字节"),
			Self::Tail(count, size) => write!(f, "末尾有 {count} 个零，文件 {size} 字节"),
		}
	}
}

/// 索引是不是断电时弄坏的，只在组件没有运行时查。认不出格式、读不了、正在被写的都当作没坏，交给组件自己认。
pub fn damage(file: &Path) -> Option<Damage> {
	// 不许别人这时写它：组件退出时可能还没有存完，读到一半的会像是坏的。
	let mut file = OpenOptions::new().read(true).share_mode((FILE_SHARE_READ | FILE_SHARE_DELETE).0).open(file).ok()?;
	let size = file.metadata().ok()?.len();
	let mut header = [0; HEADER];
	file.read_exact(&mut header).ok()?;
	if header[..4] != *MAGIC {
		return None;
	}
	let number = |at: usize| u32::from_le_bytes(header[at..at + 4].try_into().expect("正好 4 个字节"));
	let (flags, files) = (number(8), u64::from(number(16)));
	if header[4..8] == *VERSION && flags & SORTED != 0 && files >= 2 && size >= HEADER as u64 + 4 * files {
		// 最后是一张排序表，每个文件的编号正好出现一次。坏的读进来又存回去，中间可能插进了新文件，所以不能只看末尾。
		let zeros = count(&mut file, size - 4 * files).ok()?;
		return (zeros > 1).then_some(Damage::Sorting(zeros, size));
	}
	let mut tail = Vec::new();
	file.seek(SeekFrom::Start(size.saturating_sub(4096))).and_then(|_| file.read_to_end(&mut tail)).ok()?;
	let zeros = tail.iter().rev().take_while(|b| **b == 0).count();
	(zeros >= TAIL).then_some(Damage::Tail(zeros, size))
}

/// 从 `start` 到末尾，按 32 位的数算有几个零。
fn count(file: &mut File, start: u64) -> Result<usize, Error> {
	file.seek(SeekFrom::Start(start))?;
	let (mut block, mut zeros) = (vec![0; 1 << 16], 0);
	loop {
		let mut filled = 0;
		while filled < block.len() {
			match file.read(&mut block[filled..])? {
				0 => break,
				read => filled += read,
			}
		}
		zeros += block[..filled].as_chunks::<4>().0.iter().filter(|n| **n == [0; 4]).count();
		if filled < block.len() {
			return Ok(zeros);
		}
	}
}

/// 把组件刚存好的一个文件写进磁盘，断电也不会丢。没有这个文件不算错。
pub fn flush(file: &Path) -> Result<(), Error> {
	match OpenOptions::new().write(true).open(file) {
		Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
		opened => opened?.sync_all(),
	}
}

/// 这个进程正弹着「索引坏了」的错误框。它这时不再回应，也退不出。
///
/// 不看这个框显不显示：经典版是隐藏着启动它的，它的第一个框会跟着隐藏，换成这一版以后还留在那里。
pub fn reported(process: u32) -> bool {
	struct Search {
		process: u32,
		found: bool,
	}
	unsafe extern "system" fn words(window: HWND, found: LPARAM) -> BOOL {
		let found = unsafe { &mut *(found.0 as *mut bool) };
		let mut text = [0; 512];
		let length = unsafe { GetWindowTextW(window, &mut text) } as usize;
		*found |= String::from_utf16_lossy(&text[..length]).contains(REPORT);
		BOOL::from(!*found)
	}
	unsafe extern "system" fn visit(window: HWND, search: LPARAM) -> BOOL {
		let search = unsafe { &mut *(search.0 as *mut Search) };
		let (mut owner, mut class) = (0, [0; 16]);
		unsafe {
			GetWindowThreadProcessId(window, Some(&mut owner));
			if owner == search.process {
				let length = GetClassNameW(window, &mut class) as usize;
				if String::from_utf16_lossy(&class[..length]) == "#32770" {
					let _ = EnumChildWindows(Some(window), Some(words), LPARAM(&raw mut search.found as isize));
				}
			}
		}
		BOOL::from(!search.found)
	}
	let mut search = Search { process, found: false };
	// 找到以后不再往下看，这时它返回错误。
	let _ = unsafe { EnumWindows(Some(visit), LPARAM(&raw mut search as isize)) };
	search.found
}

/// 做一份小的索引：`files` 个文件，结构和真的一样，`lost` 是末尾有多少个字节断电时没写进去。单测和自动检查用。
pub fn sample(files: u32, lost: usize) -> Vec<u8> {
	let mut data = [MAGIC, VERSION, &0x2505_u32.to_le_bytes(), &1_u32.to_le_bytes(), &files.to_le_bytes()].concat();
	// 各个文件的名字、大小和时间。
	(0..files).for_each(|i| data.extend_from_slice(format!("{i:08}.txt").as_bytes()));
	(0..files).rev().for_each(|i| data.extend_from_slice(&i.to_le_bytes()));
	let kept = data.len().saturating_sub(lost);
	data[kept..].fill(0);
	data
}

#[cfg(test)]
mod tests {
	use super::*;
	use crate::replace::tests::hold;
	use std::path::PathBuf;

	/// 每个测试用自己的临时文件，结束时删掉。
	struct Scratch(PathBuf);

	impl Scratch {
		fn new(name: &str) -> Self {
			Self(std::env::temp_dir().join(format!("partita-index-{}-{name}.db", std::process::id())))
		}

		fn check(&self, data: &[u8]) -> Option<Damage> {
			std::fs::write(&self.0, data).unwrap();
			damage(&self.0)
		}
	}

	impl Drop for Scratch {
		fn drop(&mut self) {
			let _ = std::fs::remove_file(&self.0);
		}
	}

	/// 去掉排序表，标志里也说没有。
	fn unsorted(files: u32) -> Vec<u8> {
		let mut data = sample(files, 0);
		data.truncate(data.len() - 4 * files as usize);
		data[8..12].copy_from_slice(&5_u32.to_le_bytes());
		data
	}

	#[test]
	fn whole_ones_are_left_alone() {
		let file = Scratch::new("好的");
		assert_eq!(damage(&file.0), None);
		for files in [0, 1, 2, 3, 20_000] {
			assert_eq!(file.check(&sample(files, 0)), None, "{files} 个文件");
			assert_eq!(file.check(&unsorted(files)), None, "{files} 个文件，没有排序表");
		}
		// 没有装索引服务时一个文件都没有，各个磁盘的信息后面是几十个零。
		assert_eq!(file.check(&[sample(0, 0), vec![0; 30]].concat()), None);
		// 前面的文件夹和文件名里有多少零都不管。
		let mut data = sample(20_000, 0);
		data[200..9000].fill(0);
		assert_eq!(file.check(&data), None);
	}

	#[test]
	fn lost_tails_are_found() {
		let file = Scratch::new("坏的");
		let table = 4 * 20_000;
		let size = sample(20_000, 0).len();
		// 只丢了最后两项、丢了一页、整张排序表，一直到连文件名也丢了。
		for (lost, zeros) in [(8, 2), (4096, 1024), (table, 20_000), (table + 5000, 20_000), (size - HEADER, 20_000)] {
			assert_eq!(file.check(&sample(20_000, lost)), Some(Damage::Sorting(zeros, size as u64)), "丢了 {lost} 个字节");
		}
		// 坏的读进来以后加了新文件再存回去，末尾已经不是零。
		let mut data = sample(20_000, 4096);
		data.extend_from_slice(&20_000_u32.to_le_bytes());
		data[16..20].copy_from_slice(&20_001_u32.to_le_bytes());
		assert!(data.ends_with(&[0x20, 0x4E, 0, 0]));
		assert_eq!(file.check(&data), Some(Damage::Sorting(1024, size as u64 + 4)));
		// 没有排序表时看末尾。
		let mut data = unsorted(20_000);
		let size = data.len();
		data[size - 300..].fill(0);
		assert_eq!(file.check(&data), Some(Damage::Tail(300, size as u64)));
		data[size - 4097..].fill(0);
		assert_eq!(file.check(&data), Some(Damage::Tail(4096, size as u64)));
	}

	/// 这几种组件自己认得出，会直接重建。
	#[test]
	fn what_the_component_finds_itself_is_left_to_it() {
		let file = Scratch::new("别的");
		let whole = sample(20_000, 0);
		for (data, what) in [(Vec::new(), "空的"), (whole[..HEADER - 1].to_vec(), "只有半个开头"), (vec![0; 9000], "全是零"), ([b"XXXX", &whole[4..]].concat(), "开头不对"), ([b"BZh9", &[0; 9000][..]].concat(), "压缩过的")] {
			assert_eq!(file.check(&data), None, "{what}");
		}
		// 文件比开头说的短，后面没有整张排序表，末尾也不是零。
		assert_eq!(file.check(&whole[..70_000]), None);
	}

	/// 组件退出时可能还没有存完，这时读到的像是坏的。
	#[test]
	fn one_being_written_is_left_alone() {
		let file = Scratch::new("正在写");
		std::fs::write(&file.0, sample(5000, 4096)).unwrap();
		let writing = OpenOptions::new().write(true).open(&file.0).unwrap();
		assert_eq!(damage(&file.0), None);
		drop(writing);
		assert!(damage(&file.0).is_some());
	}

	#[test]
	fn flushing_needs_no_file() {
		let file = Scratch::new("写进磁盘");
		flush(&file.0).unwrap();
		std::fs::write(&file.0, "内容").unwrap();
		flush(&file.0).unwrap();
		assert_eq!(std::fs::read_to_string(&file.0).unwrap(), "内容");
		let held = hold(&file.0, FILE_SHARE_READ.0);
		assert!(flush(&file.0).is_err());
		drop(held);
	}

	/// 真的样本：`PARTITA_INDEXES` 是一个文件夹，里面「好」和「坏」两个子文件夹放着组件存下来的索引。
	#[test]
	#[ignore = "要有真的索引"]
	fn real_ones_are_told_apart() {
		let root = PathBuf::from(std::env::var_os("PARTITA_INDEXES").unwrap());
		for (folder, bad) in [("好", false), ("坏", true)] {
			let mut files: Vec<_> = std::fs::read_dir(root.join(folder)).unwrap().map(|f| f.unwrap().path()).collect();
			files.sort();
			assert!(!files.is_empty());
			for file in files {
				let started = std::time::Instant::now();
				let found = damage(&file);
				println!("{folder} {} {found:?} {:.1} 毫秒", file.file_name().unwrap().display(), started.elapsed().as_secs_f64() * 1000.0);
				assert_eq!(found.is_some(), bad, "{}", file.display());
			}
		}
	}

	#[test]
	fn nobody_reports_here() {
		assert!(!reported(std::process::id()));
	}
}
