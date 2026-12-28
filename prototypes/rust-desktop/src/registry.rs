//! 读写注册表里的数字和文字，和等某个键里的值变化。

use windows::Win32::Foundation::{CloseHandle, HANDLE, WAIT_OBJECT_0};
use windows::Win32::System::Registry::{
	HKEY, KEY_ENUMERATE_SUB_KEYS, KEY_NOTIFY, REG_DWORD, REG_NOTIFY_CHANGE_LAST_SET, REG_OPTION_NON_VOLATILE, REG_SZ, RRF_RT_REG_DWORD, RRF_RT_REG_SZ, RegCloseKey, RegCreateKeyExW, RegDeleteTreeW, RegEnumKeyExW, RegGetValueW,
	RegNotifyChangeKeyValue, RegOpenKeyExW, RegSetKeyValueW,
};
use windows::Win32::System::Threading::{CreateEventW, ResetEvent, WaitForSingleObject};
use windows::core::{HSTRING, PCWSTR, PWSTR, Result};

/// 键里一个数字类型的值，没有就是空的。
pub fn number(root: HKEY, path: PCWSTR, name: PCWSTR) -> Option<u32> {
	let (mut value, mut size) = (0u32, size_of::<u32>() as u32);
	let read = unsafe { RegGetValueW(root, path, name, RRF_RT_REG_DWORD, None, Some((&raw mut value).cast()), Some(&mut size)) };
	read.is_ok().then_some(value)
}

/// 键里一个文字类型的值，里面的环境变量已经换好。名称为空时读默认值。
pub fn text(root: HKEY, path: &str, name: &str) -> Option<String> {
	let (path, name) = (HSTRING::from(path), HSTRING::from(name));
	let mut size = 0u32;
	unsafe { RegGetValueW(root, &path, &name, RRF_RT_REG_SZ, None, None, Some(&mut size)) }.ok().ok()?;
	let mut value = vec![0u16; (size as usize).div_ceil(2)];
	unsafe { RegGetValueW(root, &path, &name, RRF_RT_REG_SZ, None, Some(value.as_mut_ptr().cast()), Some(&mut size)) }.ok().ok()?;
	let length = value.iter().position(|&c| c == 0).unwrap_or(value.len());
	Some(String::from_utf16_lossy(&value[..length]))
}

/// 键下面的各个子键叫什么，读不了就是空的。
pub fn children(root: HKEY, path: &str) -> Vec<String> {
	let mut names = Vec::new();
	unsafe {
		let mut key = HKEY::default();
		if RegOpenKeyExW(root, &HSTRING::from(path), None, KEY_ENUMERATE_SUB_KEYS, &mut key).is_err() {
			return names;
		}
		loop {
			let mut name = [0u16; 256];
			let mut length = name.len() as u32;
			if RegEnumKeyExW(key, names.len() as u32, Some(PWSTR(name.as_mut_ptr())), &mut length, None, None, None, None).is_err() {
				break;
			}
			names.push(String::from_utf16_lossy(&name[..length as usize]));
		}
		let _ = RegCloseKey(key);
	}
	names
}

/// 写一个文字类型的值，没有这个键就建。名称为空时写默认值。
pub fn write_text(root: HKEY, path: &str, name: &str, value: &str) -> std::io::Result<()> {
	let value: Vec<u16> = value.encode_utf16().chain([0]).collect();
	Ok(unsafe { RegSetKeyValueW(root, &HSTRING::from(path), &HSTRING::from(name), REG_SZ.0, Some(value.as_ptr().cast()), size_of_val(&*value) as u32) }.ok()?)
}

/// 写一个数字类型的值，没有这个键就建。
pub fn write_number(root: HKEY, path: &str, name: &str, value: u32) -> std::io::Result<()> {
	Ok(unsafe { RegSetKeyValueW(root, &HSTRING::from(path), &HSTRING::from(name), REG_DWORD.0, Some((&raw const value).cast()), size_of::<u32>() as u32) }.ok()?)
}

/// 删掉一个键和下面的全部，本来就没有也算成了。
pub fn remove(root: HKEY, path: &str) {
	let _ = unsafe { RegDeleteTreeW(root, &HSTRING::from(path)) };
}

/// 盯着一个注册表键里的值。
pub struct KeyWatch {
	key: HKEY,
	/// 变了就亮起来，可以拿去等。
	pub ready: HANDLE,
}

impl KeyWatch {
	/// `create` 为真时没有这个键就建一个。
	pub fn open(root: HKEY, path: PCWSTR, create: bool) -> Result<Self> {
		unsafe {
			let mut key = HKEY::default();
			if create {
				RegCreateKeyExW(root, path, None, None, REG_OPTION_NON_VOLATILE, KEY_NOTIFY, None, &mut key, None).ok()?;
			} else {
				RegOpenKeyExW(root, path, None, KEY_NOTIFY, &mut key).ok()?;
			}
			// 要手动复位：等待时会把自动复位的清掉，回头就看不出是它了。
			let watch = Self { key, ready: CreateEventW(None, true, false, None)? };
			watch.listen()?;
			Ok(watch)
		}
	}

	/// 接着等下一次变化。
	pub fn listen(&self) -> Result<()> {
		unsafe {
			ResetEvent(self.ready)?;
			RegNotifyChangeKeyValue(self.key, false, REG_NOTIFY_CHANGE_LAST_SET, Some(self.ready), true).ok()
		}
	}

	/// 上次问过以后有没有变，问完接着等。
	pub fn changed(&self) -> bool {
		let changed = unsafe { WaitForSingleObject(self.ready, 0) } == WAIT_OBJECT_0;
		// 重新监视失败就不再有通知，不影响别的。
		let _ = changed.then(|| self.listen());
		changed
	}
}

impl Drop for KeyWatch {
	fn drop(&mut self) {
		unsafe {
			let _ = RegCloseKey(self.key);
			let _ = CloseHandle(self.ready);
		}
	}
}
