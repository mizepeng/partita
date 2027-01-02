//! 收角标变化的通知：git 提交、网盘同步完成以后，文件没变，角标变了。资源管理器也是靠它刷新的。
//!
//! 通知由资源管理器转发，要等所有通知停下半秒才一起送来，别处一直有通知就一直往后推。
//! 攒得太多时不再逐个说，只说登记的那个文件夹变了。只登记整个桌面的话，别处一忙，映射分区里的变化就被并成「桌面变了」，
//! 分区里的角标不再更新。所以正在显示的文件夹要一个一个登记，各算各的。

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use windows::Win32::Foundation::{E_FAIL, HANDLE, HWND};
use windows::Win32::System::Com::CoTaskMemFree;
use windows::Win32::UI::Shell::Common::ITEMIDLIST;
use windows::Win32::UI::Shell::{
	FOLDERID_Desktop, GPFIDL_DEFAULT, ILRemoveLastID, SHCNE_ASSOCCHANGED, SHCNE_ID, SHCNE_UPDATEDIR, SHCNE_UPDATEIMAGE, SHCNE_UPDATEITEM, SHCNRF_NewDelivery, SHCNRF_ShellLevel,
	SHChangeNotification_Lock, SHChangeNotification_Unlock, SHChangeNotifyDeregister, SHChangeNotifyEntry, SHChangeNotifyRegister, SHGetKnownFolderIDList, SHGetPathFromIDListEx,
	SHSimpleIDListFromPath,
};
use windows::Win32::UI::WindowsAndMessaging::{ChangeWindowMessageFilterEx, MSGFLT_ALLOW, WM_APP};
use windows::core::{Error, HSTRING, Result};

use crate::badges::Stale;
use crate::metrics::{log, now};
use crate::text::fold;

/// 系统的通知送来的消息，窗口收到后交给 [`note`]。
pub const CHANGED: u32 = WM_APP + 1;

/// 通知常常一来一大批，攒这么久再一起说。
const GATHER: f64 = 0.5;

thread_local! {
	/// 攒着的变化，和什么时候说。
	static STALE: RefCell<Option<(f64, Stale)>> = const { RefCell::new(None) };
}

/// 什么时候要说。
pub fn due() -> f64 {
	STALE.with_borrow(|stale| stale.as_ref().map_or(f64::MAX, |s| s.0))
}

/// 攒够了时间就取走。
pub fn take() -> Option<Stale> {
	STALE.with_borrow_mut(|stale| stale.take_if(|s| s.0 <= now())).map(|s| s.1)
}

/// 全部图标都要重新取，从现在起攒。
pub fn spoil() {
	STALE.set(Some((now() + GATHER, Stale::All)));
}

/// 收到一条通知。
pub fn note(change: HANDLE, process: u32) {
	let (mut ids, mut event) = (std::ptr::null_mut::<*mut ITEMIDLIST>(), 0);
	let lock = unsafe { SHChangeNotification_Lock(change, process, Some(&mut ids), Some(&mut event)) };
	if lock.is_invalid() {
		return;
	}
	let event = SHCNE_ID(event as u32);
	let mut path = [0u16; 1024];
	let all = event.0 & (SHCNE_UPDATEIMAGE.0 | SHCNE_ASSOCCHANGED.0) != 0;
	// 不在文件系统里的没有路径，不管。
	let found = !all && !ids.is_null() && unsafe { !(*ids).is_null() && SHGetPathFromIDListEx(*ids, &mut path, GPFIDL_DEFAULT).as_bool() };
	let _ = unsafe { SHChangeNotification_Unlock(lock) };
	if !all && !found {
		return;
	}
	STALE.with_borrow_mut(|stale| {
		let (_, stale) = stale.get_or_insert_with(|| (now() + GATHER, Stale::Some { items: HashSet::new(), folders: HashSet::new() }));
		if all {
			*stale = Stale::All;
		} else if let Stale::Some { items, folders } = stale {
			let length = path.iter().position(|&c| c == 0).unwrap_or(path.len());
			let path = fold(String::from_utf16_lossy(&path[..length]).trim_end_matches('\\'));
			if event.0 & SHCNE_UPDATEDIR.0 != 0 { folders } else { items }.insert(path);
		}
	});
}

/// 在资源管理器那里的登记。收不到只是角标更新得慢，图标照常显示。
pub struct Listener {
	window: HWND,
	/// 登记在哪个进程里。
	server: Option<u32>,
	/// 各个文件夹的登记编号，键 [`fold`] 过。没登记上的是 0，不再试。
	folders: HashMap<String, u32>,
}

impl Listener {
	/// `window` 收到 [`CHANGED`] 时要调用 [`note`]。
	pub fn new(window: HWND) -> Self {
		// 以管理员身份运行时，放行资源管理器发来的。
		let _ = unsafe { ChangeWindowMessageFilterEx(window, CHANGED, MSGFLT_ALLOW, None) };
		Self { window, server: None, folders: HashMap::new() }
	}

	/// 收整个桌面的，和 `folders` 里各个文件夹的。`server` 是现在的资源管理器。
	pub fn follow(&mut self, server: u32, folders: impl IntoIterator<Item = PathBuf>) {
		if self.server != Some(server) {
			// 登记存在资源管理器里，它没了登记也就没了。旧编号可能已经给了别的程序，不能拿去取消。
			self.folders.clear();
			if self.server.replace(server).is_some() {
				// 中间这一段的通知没有人转发。
				spoil();
			}
			// 别的软件可能用另一种地址来说「下载」「文档」这些系统文件夹，按路径登记的收不到，要靠这一份。
			if let Err(error) = self.everywhere() {
				log(format_args!("桌面助手：收不到角标变化的通知，角标可能不会随状态及时更新：{error}"));
			}
		}
		let wanted: HashMap<String, PathBuf> = folders.into_iter().map(|f| (fold(f.to_string_lossy().trim_end_matches('\\')), f)).collect();
		self.folders.retain(|key, number| {
			let keep = wanted.contains_key(key);
			if !keep && *number != 0 {
				let _ = unsafe { SHChangeNotifyDeregister(*number) };
			}
			keep
		});
		for (key, folder) in wanted {
			self.folders.entry(key).or_insert_with(|| {
				inside(self.window, &folder).unwrap_or_else(|error| {
					log(format_args!("桌面助手：收不到 {} 里角标变化的通知：{error}", folder.display()));
					0
				})
			});
		}
	}

	fn everywhere(&self) -> Result<u32> {
		let desktop = unsafe { SHGetKnownFolderIDList(&FOLDERID_Desktop, 0, None)? };
		register(self.window, desktop, true, SHCNE_UPDATEITEM.0 | SHCNE_UPDATEDIR.0 | SHCNE_UPDATEIMAGE.0 | SHCNE_ASSOCCHANGED.0)
	}
}

/// 只收一个文件夹自己和直接放在里面的。不访问磁盘，网络盘断开时也不会卡住，还没有的文件夹也能登记。
///
/// 系统拼地址时把最后一级当成文件。拿这样的地址登记过一个文件夹，在资源管理器重启以前，它下面的子文件夹再登记也收不到，
/// 取消了登记也一样。所以先拼里面的一个文件，再去掉最后一级。
fn inside(window: HWND, folder: &Path) -> Result<u32> {
	let folder = folder.to_string_lossy();
	let within = HSTRING::from(format!("{}\\_", folder.trim_end_matches('\\')));
	let place = unsafe { SHSimpleIDListFromPath(&within) };
	if folder.is_empty() || place.is_null() || !unsafe { ILRemoveLastID(Some(place)) }.as_bool() {
		unsafe { CoTaskMemFree(Some(place.cast_const().cast())) };
		return Err(Error::new(E_FAIL, "路径不对"));
	}
	register(window, place, false, SHCNE_UPDATEITEM.0 | SHCNE_UPDATEDIR.0)
}

/// 登记一处，用完释放 `place`。系统要求一次只登记一处。
fn register(window: HWND, place: *mut ITEMIDLIST, recursive: bool, events: u32) -> Result<u32> {
	let entry = SHChangeNotifyEntry { pidl: place, fRecursive: recursive.into() };
	let number = unsafe { SHChangeNotifyRegister(window, SHCNRF_ShellLevel | SHCNRF_NewDelivery, events as i32, CHANGED, 1, &entry) };
	unsafe { CoTaskMemFree(Some(place.cast_const().cast())) };
	if number == 0 { Err(Error::new(E_FAIL, "注册失败")) } else { Ok(number) }
}

#[cfg(test)]
mod tests {
	use std::os::windows::process::CommandExt;
	use std::process::Command;

	use windows::Win32::Foundation::{LPARAM, LRESULT, WPARAM};
	use windows::Win32::System::LibraryLoader::GetModuleHandleW;
	use windows::Win32::System::StationsAndDesktops::{CloseDesktop, CreateDesktopW, DESKTOP_CONTROL_FLAGS, SetThreadDesktop};
	use windows::Win32::System::Threading::CREATE_NO_WINDOW;
	use windows::Win32::UI::Shell::{SHCNF_FLAGS, SHCNF_FLUSH, SHCNF_PATHW, SHChangeNotify};
	use windows::Win32::UI::WindowsAndMessaging::{
		CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, MSG, PM_REMOVE, PeekMessageW, RegisterClassW, WINDOW_EX_STYLE, WNDCLASSW, WS_POPUP,
	};
	use windows::core::{PCWSTR, w};

	use super::*;

	unsafe extern "system" fn procedure(window: HWND, message: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
		if message == CHANGED {
			note(HANDLE(wparam.0 as *mut _), lparam.0 as u32);
			return LRESULT(0);
		}
		unsafe { DefWindowProcW(window, message, wparam, lparam) }
	}

	/// 平时一秒左右就收到，电脑很忙时会慢很多，收到了就不再等。
	const LONG: f64 = 15.0;

	/// 不显示的窗口，只收通知。
	fn ear() -> HWND {
		unsafe {
			let instance = GetModuleHandleW(None).unwrap().into();
			RegisterClassW(&WNDCLASSW { lpfnWndProc: Some(procedure), hInstance: instance, lpszClassName: w!("PartitaRustChangesTest"), ..Default::default() });
			CreateWindowExW(WINDOW_EX_STYLE(0), w!("PartitaRustChangesTest"), None, WS_POPUP, 0, 0, 0, 0, None, None, Some(instance), None).unwrap()
		}
	}

	fn say(path: &Path, flags: SHCNF_FLAGS) {
		let path = HSTRING::from(path);
		unsafe { SHChangeNotify(SHCNE_UPDATEITEM, SHCNF_PATHW | flags, Some(path.as_ptr().cast()), None) };
	}

	/// 收到 `wanted` 满意为止，最多等这么久。返回攒到的，并且清空。
	fn listen(most: f64, wanted: impl Fn(&Stale) -> bool) -> Option<Stale> {
		let start = now();
		while now() - start < most && !STALE.with_borrow(|s| s.as_ref().is_some_and(|s| wanted(&s.1))) {
			let mut message = MSG::default();
			while unsafe { PeekMessageW(&mut message, None, 0, 0, PM_REMOVE) }.as_bool() {
				unsafe { DispatchMessageW(&message) };
			}
			std::thread::sleep(std::time::Duration::from_millis(5));
		}
		STALE.take().map(|s| s.1)
	}

	fn key(path: &Path) -> String {
		fold(&path.to_string_lossy())
	}

	/// 经过真的外壳转一圈。只说一个临时文件变了，别的程序收到也不会做什么。
	///
	/// 同时别的测试和程序也在发，要求立刻送出，不然一直没有安静的时候就一直收不到。
	#[test]
	fn badge_changes_come_through_the_shell() {
		let folder = std::env::temp_dir().join(format!("partita-rust-badge-{}", std::process::id()));
		std::fs::create_dir_all(&folder).unwrap();
		let file = folder.join("变了.txt");
		std::fs::write(&file, "一").unwrap();
		let window = ear();
		Listener::new(window).follow(1, [folder.clone()]);
		say(&file, SHCNF_FLUSH);
		let heard = listen(LONG, |s| s.holds(&key(&file)));
		let _ = unsafe { DestroyWindow(window) };
		std::fs::remove_dir_all(&folder).unwrap();
		assert!(heard.is_some_and(|s| s.holds(&key(&file))));
	}

	/// 别处来一大批时，系统只说「桌面变了」，映射分区里的那一个不能跟着没了。
	///
	/// 一个进程里只认一个转发的，别的测试可能已经连上了资源管理器，所以另开一个进程。
	#[test]
	fn a_busy_shell_hides_nothing() {
		let run = Command::new(std::env::current_exe().unwrap())
			.args(["--ignored", "--exact", "desktop::changes::tests::crowd_on_a_desktop_of_our_own"])
			.creation_flags(CREATE_NO_WINDOW.0)
			.output()
			.unwrap();
		let said = String::from_utf8_lossy(&run.stdout);
		assert!(run.status.success() && said.contains("1 passed"), "{said}{}", String::from_utf8_lossy(&run.stderr));
	}

	/// 在另建的桌面上自己发、自己收：没有资源管理器时由本进程转发，规律一样，又不受别的程序影响。文件不用真的有。
	#[test]
	#[ignore = "由 a_busy_shell_hides_nothing 在单独的进程里运行"]
	fn crowd_on_a_desktop_of_our_own() {
		std::thread::spawn(|| {
			let desktop = unsafe { CreateDesktopW(&HSTRING::from(format!("PartitaChanges-{}", std::process::id())), PCWSTR::null(), None, DESKTOP_CONTROL_FLAGS(0), 0x1FF, None) }.unwrap();
			unsafe { SetThreadDesktop(desktop) }.unwrap();
			let root = std::env::temp_dir().join("partita-rust-没有的文件夹");
			let (mapped, elsewhere) = (root.join("映射"), root.join("别处"));
			let within = mapped.join("里面");
			let (one, other, inner) = (mapped.join("一.txt"), mapped.join("二.txt"), within.join("三.txt"));
			let crowd = |folder: &Path| (0..60).for_each(|i| say(&folder.join(format!("{i}.txt")), SHCNF_FLAGS(0)));
			let busy_around = |file: &Path| {
				crowd(&elsewhere);
				say(file, SHCNF_FLAGS(0));
				crowd(&elsewhere);
			};
			let busy = || busy_around(&one);
			let window = ear();
			// 盘符后面没有反斜杠、网络盘连不上时也登记得上。
			for place in ["Q:", "Q:\\", "\\\\partita-none.invalid\\共享", "\\\\partita-none.invalid\\共享\\文件夹\\"] {
				let number = inside(window, Path::new(place)).expect(place);
				assert!(unsafe { SHChangeNotifyDeregister(number) }.as_bool(), "{place}");
			}
			assert!(inside(window, Path::new("")).is_err());
			let mut listener = Listener::new(window);

			// 只有整个桌面的那一份时会丢，说明这里确实挤得起来。
			listener.follow(1, []);
			// 电脑很忙时发到一半停住，系统会当作安静了先送一批，就再来一次。
			let merged = (0..5).any(|_| {
				busy();
				let heard = listen(LONG, |s| matches!(s, Stale::Some { folders, .. } if !folders.is_empty()));
				listen(0.7, |_| false);
				heard.is_some_and(|s| !s.holds(&key(&one)))
			});
			assert!(merged, "系统没有合并");

			listener.follow(1, [mapped.clone()]);
			busy();
			let heard = listen(LONG, |s| s.holds(&key(&one))).expect("收到了");
			assert!(heard.holds(&key(&one)) && !heard.holds(&key(&other)), "{heard:?}");
			// 同一批里其余的还没取完。
			listen(0.7, |_| false);

			// 上一级登记过，子文件夹照样收得到：两个都显示着，只显示子文件夹，和回到上一级。
			for (shown, file) in [(vec![mapped.clone(), within.clone()], &inner), (vec![within.clone()], &inner), (vec![mapped.clone()], &one)] {
				listener.follow(1, shown.clone());
				busy_around(file);
				assert!(listen(LONG, |s| s.holds(&key(file))).is_some_and(|s| s.holds(&key(file)) && !s.holds(&key(&other))), "{shown:?}");
				listen(0.7, |_| false);
			}

			// 自己这个文件夹太多，就整个重新取。
			let whole = |s: &Stale| (0..60).all(|i| s.holds(&key(&mapped.join(format!("{i}.txt")))));
			crowd(&mapped);
			assert!(listen(LONG, whole).is_some_and(|s| whole(&s)));
			listen(0.7, |_| false);

			// 资源管理器换了一个，中间的没有人说，全部重新取；登记也跟过去。
			listener.follow(2, [mapped.clone()]);
			assert_eq!(listen(0.0, |_| false), Some(Stale::All));
			busy();
			assert!(listen(LONG, |s| s.holds(&key(&one))).is_some_and(|s| s.holds(&key(&one)) && !s.holds(&key(&other))));

			let _ = unsafe { DestroyWindow(window) };
			let _ = unsafe { CloseDesktop(desktop) };
		})
		.join()
		.unwrap();
	}
}
