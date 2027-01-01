//! 播放进程和预览窗口共用的一块内存，一边往里放画面，一边取最新的一张。
//!
//! 三张轮流用：一张正在写，一张正在看，中间一张是最新写好的。写好、要看时只和中间那张换编号，谁也不等谁。
//! 播放进程写到一半没了，窗口手里的那张仍是完整的。里面的数都来自另一个进程，用之前先核对。

use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};

use windows::Win32::Foundation::{DUPLICATE_SAME_ACCESS, DuplicateHandle, HANDLE, INVALID_HANDLE_VALUE};
use windows::Win32::System::Memory::{CreateFileMappingW, FILE_MAP_ALL_ACCESS, MEMORY_MAPPED_VIEW_ADDRESS, MapViewOfFile, PAGE_READWRITE, UnmapViewOfFile};
use windows::Win32::System::Threading::GetCurrentProcess;
use windows::core::{Error, Owned, Result};

const COUNT: usize = 3;
/// 中间那张还没有看过。
const FRESH: u32 = 4;
/// 画面从这里开始放，正好一页。
const HEAD: usize = 4096;

#[repr(C)]
struct Head {
	/// 中间是第几张，再加上有没有看过。
	middle: AtomicU32,
	/// 每一张的宽和高。
	sizes: [AtomicU64; COUNT],
}

/// 一张画面：宽、高和开头的地址。一个像素四个字节，从上往下，行和行之间没有空隙。
pub type Frame = (u32, u32, *const u8);

pub struct Pool {
	section: Owned<HANDLE>,
	view: *mut u8,
	/// 一张最多多少字节。
	room: usize,
	/// 手里的是第几张：播放进程正在写的，或者窗口正在看的。
	mine: usize,
}

// 只有一边写、一边看，编号用原子操作交换。
unsafe impl Send for Pool {}

impl Pool {
	/// 播放进程建，一张最多 `room` 字节。
	pub fn new(room: usize) -> Result<Self> {
		let whole = (HEAD + room * COUNT) as u64;
		let section = unsafe { Owned::new(CreateFileMappingW(INVALID_HANDLE_VALUE, None, PAGE_READWRITE, (whole >> 32) as u32, whole as u32, None)?) };
		let pool = Self::map(section, room, 0)?;
		pool.head().middle.store(1, Ordering::Release);
		Ok(pool)
	}

	/// 窗口打开播放进程建好的，`section` 是它那边的句柄。
	pub fn open(process: HANDLE, section: usize, room: usize) -> Result<Self> {
		let mut mine = HANDLE::default();
		unsafe { DuplicateHandle(process, HANDLE(section as *mut _), GetCurrentProcess(), &mut mine, 0, false, DUPLICATE_SAME_ACCESS)? };
		// 比实际的大就映射不了，不会读到外面去。
		Self::map(unsafe { Owned::new(mine) }, room, 2)
	}

	fn map(section: Owned<HANDLE>, room: usize, mine: usize) -> Result<Self> {
		let view = unsafe { MapViewOfFile(*section, FILE_MAP_ALL_ACCESS, 0, 0, HEAD + room * COUNT) }.Value.cast::<u8>();
		if view.is_null() { Err(Error::from_thread()) } else { Ok(Self { section, view, room, mine }) }
	}

	/// 给另一个进程打开用的句柄和大小。
	pub fn address(&self) -> (usize, usize) {
		(self.section.0 as usize, self.room)
	}

	fn head(&self) -> &Head {
		// 一页开头，新建的全是零，两边都只用原子操作读写。
		unsafe { &*self.view.cast::<Head>() }
	}

	/// 写一张，放不下的不要。`fill` 收到的正好是这么大的一块。
	pub fn write(&mut self, width: u32, height: u32, fill: impl FnOnce(&mut [u8])) -> bool {
		let bytes = width as usize * height as usize * 4;
		if bytes == 0 || bytes > self.room {
			return false;
		}
		// 手里这张只有自己在用。
		fill(unsafe { std::slice::from_raw_parts_mut(self.view.add(HEAD + self.mine * self.room), bytes) });
		self.head().sizes[self.mine].store(u64::from(width) << 32 | u64::from(height), Ordering::Relaxed);
		self.mine = (self.head().middle.swap(self.mine as u32 | FRESH, Ordering::AcqRel) & 3) as usize;
		true
	}

	/// 有新的就换到手里。
	pub fn read(&mut self) -> Option<Frame> {
		if self.head().middle.load(Ordering::Acquire) & FRESH == 0 {
			return None;
		}
		let taken = (self.head().middle.swap(self.mine as u32, Ordering::AcqRel) & 3) as usize;
		if taken >= COUNT {
			return None;
		}
		self.mine = taken;
		self.last()
	}

	/// 手里的这一张，还没有取过的是空的。
	pub fn last(&self) -> Option<Frame> {
		let size = self.head().sizes[self.mine].load(Ordering::Relaxed);
		let (width, height) = ((size >> 32) as u32, size as u32);
		let fits = width > 0 && height > 0 && (width as usize).checked_mul(height as usize).is_some_and(|all| all <= self.room / 4);
		fits.then(|| (width, height, unsafe { self.view.add(HEAD + self.mine * self.room) }.cast_const()))
	}
}

impl Drop for Pool {
	fn drop(&mut self) {
		let _ = unsafe { UnmapViewOfFile(MEMORY_MAPPED_VIEW_ADDRESS { Value: self.view.cast() }) };
	}
}

#[cfg(test)]
mod tests {
	use super::*;

	fn seen(frame: Option<Frame>) -> Option<(u32, u32, u8)> {
		frame.map(|(width, height, data)| (width, height, unsafe { *data.add((width * height * 4) as usize - 1) }))
	}

	#[test]
	fn the_newest_frame_is_the_one_seen() {
		let mut from = Pool::new(64).unwrap();
		let (section, room) = from.address();
		let mut to = Pool::open(unsafe { GetCurrentProcess() }, section, room).unwrap();
		assert_eq!((seen(to.read()), seen(to.last())), (None, None));
		for shade in 1..=5 {
			assert!(from.write(4, 4, |data| data.fill(shade)));
		}
		assert_eq!(seen(to.read()), Some((4, 4, 5)));
		// 没有新的，手里的还在。
		assert_eq!((seen(to.read()), seen(to.last())), (None, Some((4, 4, 5))));
		// 正看着的那张不会被改掉。
		for shade in 6..=8 {
			from.write(2, 3, |data| data.fill(shade));
			assert_eq!(seen(to.last()), Some((4, 4, 5)));
		}
		assert_eq!(seen(to.read()), Some((2, 3, 8)));
		// 放不下的不写。
		assert!(!from.write(5, 4, |_| unreachable!()) && !from.write(0, 4, |_| unreachable!()));
	}

	#[test]
	fn nonsense_from_the_other_side_is_not_used() {
		let mut from = Pool::new(64).unwrap();
		let (section, room) = from.address();
		// 说得比实际的大。
		assert!(Pool::open(unsafe { GetCurrentProcess() }, section, room + (1 << 20)).is_err());
		let mut to = Pool::open(unsafe { GetCurrentProcess() }, section, room).unwrap();
		from.write(4, 4, |data| data.fill(1));
		from.head().sizes[0].store(u64::MAX, Ordering::Relaxed);
		assert_eq!(seen(to.read()), None);
		from.head().middle.store(3 | FRESH, Ordering::Release);
		assert_eq!(seen(to.read()), None);
	}
}
