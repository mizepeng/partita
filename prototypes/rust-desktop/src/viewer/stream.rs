//! 把文件交给播放器，读到要换的地方时换掉几个字节，原文件不动。见 [`crate::preview::mp4`]。

use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::sync::Mutex;

use windows::Win32::Foundation::{E_INVALIDARG, E_NOTIMPL, E_POINTER};
use windows::Win32::Media::MediaFoundation::{
	IMFAsyncCallback, IMFAsyncResult, IMFByteStream, IMFByteStream_Impl, MFBYTESTREAM_IS_READABLE, MFBYTESTREAM_IS_SEEKABLE, MFBYTESTREAM_SEEK_ORIGIN, msoBegin, msoCurrent,
};
use windows::core::{BOOL, Error, HRESULT, IUnknown, Interface, Ref, Result, implement};

/// 播放器自带的两个函数，用到时才找，没有媒体功能的 Windows 上没有。
#[derive(Clone, Copy)]
pub struct Entries {
	pub create: unsafe extern "system" fn(*mut std::ffi::c_void, *mut std::ffi::c_void, *mut std::ffi::c_void, *mut Option<IMFAsyncResult>) -> HRESULT,
	pub invoke: unsafe extern "system" fn(*mut std::ffi::c_void) -> HRESULT,
}

/// 把 `patches` 里落在这一段的字节换掉。`at` 是这一段从文件的哪里开始。
fn swap(bytes: &mut [u8], at: u64, patches: &[(u64, Vec<u8>)]) {
	for (from, patch) in patches {
		for (place, &byte) in (*from..).zip(patch) {
			if let Some(old) = place.checked_sub(at).and_then(|i| bytes.get_mut(usize::try_from(i).ok()?)) {
				*old = byte;
			}
		}
	}
}

struct Inner {
	file: File,
	at: u64,
	/// 读完了还没来取结果的：结果是哪一个，读了多少。
	done: Vec<(usize, u32)>,
}

#[implement(IMFByteStream)]
struct Mended {
	inner: Mutex<Inner>,
	length: u64,
	patches: Vec<(u64, Vec<u8>)>,
	entries: Entries,
}

pub fn open(path: &str, patches: Vec<(u64, Vec<u8>)>, entries: Entries) -> Result<IMFByteStream> {
	let file = File::open(path)?;
	let length = file.metadata()?.len();
	Ok(Mended { inner: Mutex::new(Inner { file, at: 0, done: Vec::new() }), length, patches, entries }.into())
}

impl Mended {
	fn inner(&self) -> std::sync::MutexGuard<'_, Inner> {
		self.inner.lock().expect("不会在拿着时出错")
	}

	/// 接着读，到了结尾就少读一些。
	fn fill(&self, bytes: &mut [u8]) -> Result<u32> {
		let mut inner = self.inner();
		let at = inner.at;
		inner.file.seek(SeekFrom::Start(at))?;
		let mut count = 0;
		while count < bytes.len() {
			match inner.file.read(&mut bytes[count..])? {
				0 => break,
				more => count += more,
			}
		}
		swap(&mut bytes[..count], at, &self.patches);
		inner.at = at + count as u64;
		Ok(count as u32)
	}
}

impl IMFByteStream_Impl for Mended_Impl {
	fn GetCapabilities(&self) -> Result<u32> {
		Ok(MFBYTESTREAM_IS_READABLE | MFBYTESTREAM_IS_SEEKABLE)
	}

	fn GetLength(&self) -> Result<u64> {
		Ok(self.length)
	}

	fn SetLength(&self, _: u64) -> Result<()> {
		Err(E_NOTIMPL.into())
	}

	fn GetCurrentPosition(&self) -> Result<u64> {
		Ok(self.inner().at)
	}

	fn SetCurrentPosition(&self, at: u64) -> Result<()> {
		self.inner().at = at;
		Ok(())
	}

	fn IsEndOfStream(&self) -> Result<BOOL> {
		Ok((self.inner().at >= self.length).into())
	}

	fn Read(&self, bytes: *mut u8, count: u32, read: *mut u32) -> Result<()> {
		if bytes.is_null() || read.is_null() {
			return Err(E_POINTER.into());
		}
		unsafe { *read = self.fill(std::slice::from_raw_parts_mut(bytes, count as usize))? };
		Ok(())
	}

	/// 当场就读，读完再通知。播放器在自己的线程上读，不会挡住界面。
	fn BeginRead(&self, bytes: *mut u8, count: u32, callback: Ref<IMFAsyncCallback>, state: Ref<IUnknown>) -> Result<()> {
		if bytes.is_null() {
			return Err(E_POINTER.into());
		}
		let read = unsafe { self.fill(std::slice::from_raw_parts_mut(bytes, count as usize)) };
		let raw = |unknown: Option<*mut std::ffi::c_void>| unknown.unwrap_or(std::ptr::null_mut());
		unsafe {
			let mut result = None;
			(self.entries.create)(std::ptr::null_mut(), raw(callback.as_ref().map(Interface::as_raw)), raw(state.as_ref().map(Interface::as_raw)), &mut result).ok()?;
			let result = result.ok_or_else(Error::empty)?;
			match read {
				Ok(read) => {
					let mut inner = self.inner();
					// 不来取的会一直留着，它的地址可能又分给了这一次。
					inner.done.retain(|d| d.0 != result.as_raw() as usize);
					inner.done.push((result.as_raw() as usize, read));
				}
				Err(error) => result.SetStatus(error.code())?,
			}
			(self.entries.invoke)(result.as_raw()).ok()
		}
	}

	fn EndRead(&self, result: Ref<IMFAsyncResult>) -> Result<u32> {
		let result = result.ok()?;
		unsafe { result.GetStatus()? };
		let done = &mut self.inner().done;
		let index = done.iter().position(|d| d.0 == result.as_raw() as usize).ok_or(E_INVALIDARG)?;
		Ok(done.swap_remove(index).1)
	}

	fn Write(&self, _: *const u8, _: u32) -> Result<u32> {
		Err(E_NOTIMPL.into())
	}

	fn BeginWrite(&self, _: *const u8, _: u32, _: Ref<IMFAsyncCallback>, _: Ref<IUnknown>) -> Result<()> {
		Err(E_NOTIMPL.into())
	}

	fn EndWrite(&self, _: Ref<IMFAsyncResult>) -> Result<u32> {
		Err(E_NOTIMPL.into())
	}

	fn Seek(&self, origin: MFBYTESTREAM_SEEK_ORIGIN, offset: i64, _: u32) -> Result<u64> {
		let mut inner = self.inner();
		let from = match origin {
			o if o == msoBegin => 0,
			o if o == msoCurrent => inner.at,
			_ => return Err(E_INVALIDARG.into()),
		};
		inner.at = from.checked_add_signed(offset).ok_or(E_INVALIDARG)?;
		Ok(inner.at)
	}

	fn Flush(&self) -> Result<()> {
		Ok(())
	}

	fn Close(&self) -> Result<()> {
		Ok(())
	}
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn bytes_are_swapped_even_when_a_read_ends_in_the_middle() {
		let patches = vec![(3, b"XYZ".to_vec()), (8, b"!".to_vec())];
		let whole = b"0123456789";
		for size in 1..=10 {
			let mut all = Vec::new();
			for (i, piece) in whole.chunks(size).enumerate() {
				let mut piece = piece.to_vec();
				swap(&mut piece, (i * size) as u64, &patches);
				all.extend(piece);
			}
			assert_eq!(all, b"012XYZ67!9", "每次读 {size} 个");
		}
	}
}
