//! 右键菜单里的「属性」「打开」「以管理员身份运行」由资源管理器来做，规则与 WPF 版 `Core/ExplorerShell.cs`、`Views/ItemOps.cs` 一致。
//!
//! 资源管理器自己打开的属性窗口在任务栏上归它，程序也不会继承本程序的权限。属性窗口先逐项核对找到的是不是这些文件，
//! 对不上就不做，由原来的菜单执行；命令已经发出去以后再出错也不重做，免得开两次、问两次提权。

use std::collections::HashSet;
use std::ffi::OsStr;
use std::os::windows::ffi::OsStrExt;
use std::os::windows::fs::MetadataExt;
use std::path::{Path, PathBuf};

use windows::Win32::Foundation::{DISP_E_PARAMNOTFOUND, ERROR_CANCELLED, VARIANT_BOOL};
use windows::Win32::Globalization::IsDBCSLeadByte;
use windows::Win32::Storage::FileSystem::{GetDriveTypeW, GetFileAttributesW};
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance};
use windows::Win32::System::Variant::{VARIANT, VT_ERROR};
use windows::Win32::System::WindowsProgramming::DRIVE_FIXED;
use windows::Win32::UI::Shell::{Folder, Folder2, FolderItem, FolderItems, FolderItems3, IShellDispatch, SHCONTF_FOLDERS, SHCONTF_INCLUDEHIDDEN, SHCONTF_NONFOLDERS, Shell};
use windows::Win32::UI::WindowsAndMessaging::{AllowSetForegroundWindow, GetShellWindow, GetWindowThreadProcessId};
use windows::core::{BSTR, HSTRING, Interface, Result};

use crate::desktop::host::on_real_desktop;
use crate::launch::{explorer, through};
use crate::menu::Subject;
use crate::metrics::log;
use crate::text::same;

/// 一次最多核对这么多项、文件夹里最多有这么多项，再多就太慢了，由原来的菜单执行。
const MOST: usize = 64;
const MOST_INSIDE: usize = 512;

/// 重解析点、脱机、设备、打开时才下载、读取时才下载。枚举它们可能会连网络，或者把云端的文件下载回来。
const REMOTE: u32 = 0x400 | 0x1000 | 0x40 | 0x4_0000 | 0x40_0000;

/// 能用管理员身份运行的类型。
const PROGRAMS: [&str; 6] = ["exe", "lnk", "bat", "cmd", "com", "msc"];

/// 要交给资源管理器的命令。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Verb {
	Properties,
	Open,
	RunAs,
}

impl Verb {
	pub fn named(name: &str) -> Option<Self> {
		[("properties", Self::Properties), ("open", Self::Open), ("runas", Self::RunAs)].into_iter().find(|v| v.0.eq_ignore_ascii_case(name)).map(|v| v.1)
	}

	const fn name(self) -> &'static str {
		match self {
			Self::Properties => "properties",
			Self::Open => "open",
			Self::RunAs => "runas",
		}
	}
}

/// 一条命令对着什么做。
#[derive(Clone, Debug, PartialEq)]
pub enum Aim {
	/// 一个文件、文件夹或者系统图标。
	One(PathBuf),
	/// 几个文件合起来的属性。
	Several(Vec<PathBuf>),
	/// 文件夹自己的属性，在它的空白处点的。
	Inside(PathBuf),
}

/// 此电脑和回收站的属性可以从解析名找到。别的系统图标可能把真实的文件夹当作解析名，属性不是同一个。
fn is_known_system(path: &str) -> bool {
	["::{20D04FE0-3AEA-1069-A2D8-08002B30309D}", "::{645FF040-5081-101B-9F08-00AA002F954E}"].iter().any(|known| same(known, path))
}

/// 能不能交出去，不能的由原来的菜单执行。`system` 是里面有系统图标。
pub fn aim(verb: Verb, subject: &Subject, system: bool) -> Option<Aim> {
	match subject {
		Subject::Own => None,
		Subject::Inside(folder) => (verb == Verb::Properties && folder.is_absolute()).then(|| Aim::Inside(folder.clone())),
		Subject::Items(paths) => match &paths[..] {
			[path] => {
				let ready = match verb {
					Verb::Open => system || path.is_absolute(),
					Verb::Properties if system => is_known_system(&path.to_string_lossy()),
					Verb::Properties => path.is_absolute(),
					Verb::RunAs => !system && path.is_absolute() && path.extension().is_some_and(|e| PROGRAMS.iter().any(|p| e.eq_ignore_ascii_case(p))) && !path.is_dir(),
				};
				ready.then(|| Aim::One(path.clone()))
			}
			_ => (verb == Verb::Properties && !system && paths.len() > 1).then(|| Aim::Several(paths.clone())),
		},
	}
}

/// 交给资源管理器去做。返回真就是不用再管了，用户取消了也算；返回假时什么都没有发生。
pub fn hand_over(verb: Verb, aim: &Aim) -> bool {
	let mut sent = false;
	let result = application().and_then(|shell| perform(&shell, verb, aim, &mut || {
		sent = true;
		let mut process = 0;
		// 只把切到前台的资格给资源管理器。
		if unsafe { GetWindowThreadProcessId(GetShellWindow(), Some(&mut process)) } != 0 {
			let _ = unsafe { AllowSetForegroundWindow(process) };
		}
	}));
	let name = verb.name();
	match result {
		Ok(()) if sent => log(format_args!("〔菜单〕已经请资源管理器执行 {name}")),
		Ok(()) => log(format_args!("〔菜单〕没能核对清楚是哪些文件，由原来的菜单执行 {name}")),
		Err(error) if error.code() == ERROR_CANCELLED.to_hresult() => return true,
		Err(error) => log(format_args!("〔菜单〕资源管理器没能执行 {name}，{}：{error}", if sent { "已经发出，不再重复" } else { "由原来的菜单执行" })),
	}
	sent
}

/// 资源管理器的自动化对象。隔离桌面上不能去找它，那是用户真实的桌面，用本进程自己的，只会打开属性窗口。
fn application() -> Result<IShellDispatch> {
	if on_real_desktop() { explorer()?.cast() } else { unsafe { CoCreateInstance(&Shell, None, CLSCTX_INPROC_SERVER) } }
}

/// `dispatching` 在一切都核对好、马上要发出命令时叫一次。没有叫就是核对不上。
fn perform(shell: &IShellDispatch, verb: Verb, aim: &Aim, dispatching: &mut dyn FnMut()) -> Result<()> {
	let named = VARIANT::from(BSTR::from(verb.name()));
	unsafe {
		match aim {
			Aim::Several(paths) => {
				let Some(folder) = common_folder(paths) else {
					return Ok(());
				};
				let Some(items) = gather(shell, &folder, paths)? else {
					return Ok(());
				};
				// 外壳的集合不认 `FolderItems2` 的编号，只能从继承它的这个调用。
				let items: FolderItems3 = items.cast()?;
				dispatching();
				items.InvokeVerbEx(&named, &omitted())
			}
			Aim::One(path) if verb != Verb::Properties => {
				// 本进程自己的那个会真的启动程序，只给资源管理器做。
				if !on_real_desktop() {
					return Ok(());
				}
				let folder = path.parent().unwrap_or(Path::new("")).to_string_lossy();
				let shell = shell.cast()?;
				dispatching();
				through(&shell, &path.to_string_lossy(), "", &folder, verb.name())
			}
			Aim::One(path) | Aim::Inside(path) => {
				let itself = matches!(aim, Aim::Inside(_)) || is_known_system(&path.to_string_lossy());
				let Some(item) = find(shell, path, itself)? else {
					return Ok(());
				};
				dispatching();
				item.InvokeVerb(&named)
			}
		}
	}
}

/// 没有给的参数，和 WPF 版的 `Type.Missing` 一样。
fn omitted() -> VARIANT {
	let mut variant = VARIANT::default();
	unsafe {
		let inner = &mut *variant.Anonymous.Anonymous;
		inner.vt = VT_ERROR;
		inner.Anonymous.scode = DISP_E_PARAMNOTFOUND.0;
	}
	variant
}

fn text(path: &Path) -> BSTR {
	BSTR::from_wide(&HSTRING::from(path))
}

/// 一个文件在资源管理器眼里的样子。`itself` 是直接取这个文件夹或系统图标，不经过上一级。
///
/// 文件按完整的文件名找，藏起来的扩展名和同名的文件夹不会让它找错。找到的不是它就没有。
fn find(shell: &IShellDispatch, path: &Path, itself: bool) -> Result<Option<FolderItem>> {
	let full = path.to_string_lossy();
	let system = is_known_system(&full);
	let trimmed = if full.len() > 3 { full.trim_end_matches('\\') } else { &full };
	let Some(folder) = (if itself { Some(Path::new(trimmed)) } else { Path::new(trimmed).parent() }) else {
		return Ok(None);
	};
	unsafe {
		let folder: Folder = shell.NameSpace(&VARIANT::from(text(folder)))?;
		let item = if itself {
			folder.cast::<Folder2>()?.Self_()?
		} else {
			folder.ParseName(&text(Path::new(Path::new(trimmed).file_name().unwrap_or_default())))?
		};
		let actual = item.Path()?;
		let right = if system { same(&String::from_utf16_lossy(&actual), trimmed) } else { actual == text(Path::new(trimmed)) };
		// 系统图标不能找成同名的文件夹，反过来也一样。
		let kind = !itself || (item.IsFileSystem()? != VARIANT_BOOL(0)) != system;
		Ok((right && kind).then_some(item))
	}
}

/// 这几个文件共同的上一级。项目太多、不在本机固定磁盘上、经过联接或者要从云端下载的都没有。
fn common_folder(paths: &[PathBuf]) -> Option<PathBuf> {
	let folder = paths.first()?.parent()?;
	let full = folder.to_str()?;
	let root = full.get(..3).filter(|r| r.as_bytes()[0].is_ascii_alphabetic() && r.ends_with(":\\"))?;
	let distinct: HashSet<String> = paths.iter().map(|p| crate::text::fold(&p.to_string_lossy())).collect();
	if !(2..=MOST).contains(&paths.len()) || distinct.len() != paths.len() || paths.iter().any(|p| p.parent() != Some(folder)) || std::path::absolute(folder).ok()? != folder {
		return None;
	}
	if unsafe { GetDriveTypeW(&HSTRING::from(root)) } != DRIVE_FIXED {
		return None;
	}
	// 上面哪一级是联接都可能通到网络上去。取不到时每一位都是 1，也不行。
	let remote = |p: &Path| unsafe { GetFileAttributesW(&HSTRING::from(p)) } & REMOTE != 0;
	if folder.ancestors().filter(|p| p.as_os_str().len() > 3).any(remote) {
		return None;
	}
	let mut wanted: HashSet<PathBuf> = paths.iter().cloned().collect();
	for (count, entry) in std::fs::read_dir(folder).ok()?.enumerate() {
		let entry = entry.ok()?;
		if count >= MOST_INSIDE || wanted.remove(&entry.path()) && entry.metadata().ok()?.file_attributes() & REMOTE != 0 {
			return None;
		}
	}
	wanted.is_empty().then(|| folder.to_owned())
}

/// 正好是这几个文件的集合，一个不多、一个不少。凑不出来就没有。
///
/// 按名称筛选只用来缩小范围，外壳可能多给指向同一个文件的快捷方式，所以最后一律逐项核对。
fn gather(shell: &IShellDispatch, folder: &Path, paths: &[PathBuf]) -> Result<Option<FolderItems>> {
	unsafe {
		let items = shell.NameSpace(&VARIANT::from(text(folder)))?.Items()?;
		if is_exactly(&items, paths)? {
			return Ok(Some(items));
		}
		let names: Vec<&OsStr> = paths.iter().map(|p| p.file_name().unwrap_or_default()).collect();
		// 分号是分隔符，快捷方式可能按它指向的名称去比，这两种只能靠上面的全选。
		if names.iter().map(|n| n.to_string_lossy()).any(|n| n.is_empty() || n.contains([';', '*', '?']) || crate::text::fold(&n).ends_with(".LNK")) {
			return Ok(None);
		}
		let names: Vec<Vec<u16>> = names.iter().map(|n| n.encode_wide().collect()).collect();
		let kinds = SHCONTF_FOLDERS.0 | SHCONTF_NONFOLDERS.0 | SHCONTF_INCLUDEHIDDEN.0;
		items.cast::<FolderItems3>()?.Filter(kinds, &BSTR::from_wide(&pattern(names, |low| IsDBCSLeadByte(low).is_ok())))?;
		Ok(is_exactly(&items, paths)?.then_some(items))
	}
}

/// 筛出这几个名称的写法：全部原名，再加上认不出来的那些、最后一个单元换成问号的一份。
///
/// 外壳拿每个 UTF-16 单元的低 8 位去问是不是双字节字符的前半，是就连同后一个单元一起比。
/// 从头这样配下来，最后一个单元落单时整个名称都匹配不上，和次序无关。别的不能换，换了会把旁边相似的名称也筛进来。
fn pattern(mut names: Vec<Vec<u16>>, leads: impl Fn(u8) -> bool) -> Vec<u16> {
	let unmatched = |name: &&Vec<u16>| {
		let mut at = 0;
		while let Some(unit) = name.get(at) {
			at += if leads(unit.to_le_bytes()[0]) { 2 } else { 1 };
		}
		at > name.len()
	};
	let wild: Vec<Vec<u16>> = names.iter().filter(unmatched).map(|n| [&n[..n.len() - 1], &[u16::from(b'?')]].concat()).collect();
	names.extend(wild);
	names.join(&u16::from(b';'))
}

fn is_exactly(items: &FolderItems, paths: &[PathBuf]) -> Result<bool> {
	unsafe {
		if items.Count()? as usize != paths.len() {
			return Ok(false);
		}
		let mut missing: HashSet<Vec<u16>> = paths.iter().map(|p| text(p).to_vec()).collect();
		for index in 0..paths.len() {
			if !missing.remove(&*items.Item(&VARIANT::from(index as i32))?.Path()?) {
				return Ok(false);
			}
		}
		Ok(missing.is_empty() && items.Count()? as usize == paths.len())
	}
}

#[cfg(test)]
mod tests {
	use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx};

	use super::*;

	fn shell() -> IShellDispatch {
		unsafe {
			let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
			CoCreateInstance(&Shell, None, CLSCTX_INPROC_SERVER).unwrap()
		}
	}

	/// 一个装着这些文件的临时文件夹，名称以「\」结尾的是文件夹。用完就删。
	struct Folder(PathBuf);

	impl Folder {
		fn new(name: &str, inside: &[&str]) -> Self {
			let folder = std::env::temp_dir().join(format!("partita-rust-verbs-{name}-{}", std::process::id()));
			std::fs::create_dir_all(&folder).unwrap();
			for one in inside {
				match one.strip_suffix('\\') {
					Some(sub) => std::fs::create_dir(folder.join(sub)).unwrap(),
					None => std::fs::write(folder.join(one), "一").unwrap(),
				}
			}
			Self(folder)
		}

		fn paths(&self, names: &[&str]) -> Vec<PathBuf> {
			names.iter().map(|n| self.0.join(n)).collect()
		}
	}

	impl Drop for Folder {
		fn drop(&mut self) {
			let _ = std::fs::remove_dir_all(&self.0);
		}
	}

	#[test]
	fn only_clear_cases_are_handed_over() {
		let items = |paths: &[&str]| Subject::Items(paths.iter().map(PathBuf::from).collect());
		let exe = std::env::current_exe().unwrap().to_string_lossy().into_owned();
		let bin = "::{645ff040-5081-101b-9f08-00aa002f954e}";
		let panel = "::{26EE0668-A00A-44D7-9371-BEB064C98683}";
		let one = |verb, path: &str, system| aim(verb, &items(&[path]), system).is_some();
		assert!([Verb::Properties, Verb::Open, Verb::RunAs].iter().all(|&v| one(v, &exe, false)));
		assert!(one(Verb::Open, "C:\\甲\\说明.txt", false) && one(Verb::Properties, "C:\\甲\\说明.txt", false) && !one(Verb::RunAs, "C:\\甲\\说明.txt", false));
		// 名称像程序的文件夹。
		let folder = Folder::new("program", &["工具.exe\\"]);
		assert!(!one(Verb::RunAs, &folder.0.join("工具.exe").to_string_lossy(), false));
		// 系统图标都能打开，属性只有回收站和此电脑的能找准。
		assert!(one(Verb::Open, bin, true) && one(Verb::Properties, bin, true) && !one(Verb::RunAs, bin, true));
		assert!(one(Verb::Open, panel, true) && !one(Verb::Properties, panel, true));
		assert!(!one(Verb::Properties, "C:\\Users\\甲", true));
		let two = items(&["C:\\甲\\一.txt", "C:\\甲\\二.txt"]);
		assert!(matches!(aim(Verb::Properties, &two, false), Some(Aim::Several(paths)) if paths.len() == 2));
		assert_eq!([aim(Verb::Open, &two, false), aim(Verb::RunAs, &two, false), aim(Verb::Properties, &two, true)], [None, None, None]);
		let inside = Subject::Inside("C:\\甲".into());
		assert_eq!([aim(Verb::Properties, &inside, false), aim(Verb::Open, &inside, false)], [Some(Aim::Inside("C:\\甲".into())), None]);
		assert_eq!(aim(Verb::Properties, &Subject::Own, false), None);
		assert_eq!([Verb::named("OPEN"), Verb::named("RunAs"), Verb::named("openas"), Verb::named("")], [Some(Verb::Open), Some(Verb::RunAs), None, None]);
	}

	#[test]
	fn finds_the_very_file() {
		let folder = Folder::new("find", &["说明", "说明.txt", "甲.txt", "甲.txt.lnk", "图\\"]);
		let shell = shell();
		for name in ["说明", "说明.txt", "甲.txt", "图"] {
			assert!(find(&shell, &folder.0.join(name), false).unwrap().is_some(), "{name}");
		}
		assert!(find(&shell, &folder.0, true).unwrap().is_some());
		assert!(find(&shell, &PathBuf::from(format!("{}\\", folder.0.display())), true).unwrap().is_some());
		assert!(find(&shell, Path::new("::{645FF040-5081-101B-9F08-00AA002F954E}"), true).unwrap().is_some());
		assert!(find(&shell, Path::new("::{20d04fe0-3aea-1069-a2d8-08002b30309d}"), true).unwrap().is_some());
		assert!(!matches!(find(&shell, &folder.0.join("没有.txt"), false), Ok(Some(_))));
	}

	#[test]
	fn gathers_exactly_the_chosen_files() {
		let names = ["一.txt", "二.txt", "报告", "图片\\", "资料\\", "三;四.txt", "说明 [1].md", "a.lnk", "b.lnk"];
		let folder = Folder::new("gather", &names);
		let shell = shell();
		let ready = |names: &[&str]| {
			let paths = folder.paths(names);
			common_folder(&paths).is_some_and(|f| gather(&shell, &f, &paths).unwrap().is_some())
		};
		assert!(ready(&["一.txt", "二.txt"]));
		assert!(ready(&["图片", "资料"]) && ready(&["资料", "图片"]) && ready(&["资料", "一.txt", "图片"]));
		assert!(ready(&["报告", "图片", "说明 [1].md"]));
		// 有快捷方式或者名称里有分号时，只有全选才行。
		assert!(!ready(&["a.lnk", "b.lnk"]) && !ready(&["一.txt", "三;四.txt"]));
		assert!(ready(&names.map(|n| n.trim_end_matches('\\'))));
		// 一项、重复的、已经没有的、不在一处的都不行。
		assert!(!ready(&["一.txt"]) && !ready(&["一.txt", "一.TXT"]) && !ready(&["一.txt", "没有.txt"]) && !ready(&["一.txt", "图片\\里面.txt"]));
	}

	#[test]
	fn only_names_the_shell_misses_are_widened() {
		// 简体中文的代码页 936。
		let written = |names: &[&str]| String::from_utf16_lossy(&pattern(names.iter().map(|n| n.encode_utf16().collect()).collect(), |low| (0x81..=0xFE).contains(&low)));
		assert_eq!(written(&["图片", "报告", "一.txt"]), "图片;报告;一.txt");
		// 「料」的低 8 位像前半，在末尾就落单，后面还有字就和它配成一对。
		assert_eq!(written(&["资料", "图片"]), "资料;图片;资?");
		assert_eq!(written(&["资料三", "图片"]), "资料三;图片");
		// 占两个单元的字只换后一半。
		assert_eq!(written(&["歌🎵"]), "歌🎵;歌\u{FFFD}?");
		// 别的语言没有双字节字符，都不用换。
		let plain = pattern(vec!["资料".encode_utf16().collect()], |_| false);
		assert_eq!(String::from_utf16_lossy(&plain), "资料");
	}

	#[test]
	fn similar_names_do_not_get_in_the_way() {
		let names = ["资料\\", "资料三\\", "资料四\\", "资料五", "图片\\", "歌🎵\\", "歌单🎵", "报告", "报告书", "说明.txt"];
		let folder = Folder::new("similar", &names);
		let shell = shell();
		let bare = names.map(|n| n.trim_end_matches('\\'));
		for (i, one) in bare.iter().enumerate() {
			for two in bare.iter().skip(i + 1) {
				for pair in [[*one, *two], [*two, *one]] {
					let paths = folder.paths(&pair);
					let found = common_folder(&paths).is_some_and(|f| gather(&shell, &f, &paths).unwrap().is_some());
					assert!(found, "{pair:?}");
				}
			}
		}
	}
}
