//! 找这几个预览工具装在哪里、有没有在运行。只读注册表、文件和进程列表。

use std::path::{Path, PathBuf};

use windows::Win32::Storage::FileSystem::{GetFileVersionInfoSizeW, GetFileVersionInfoW, VerQueryValueW};
use windows::Win32::System::Diagnostics::ToolHelp::{CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS};
use windows::Win32::System::Registry::{HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE};
use windows::core::{HSTRING, Owned};

use super::extension::{self, Extension};
use super::{pulse, stand_in};
use crate::launch::image_of;
use crate::registry;
use crate::settings::PreviewProvider;
use crate::text;

/// Peek 的程序在 PowerToys 里的哪个位置。
const PEEK: &str = "WinUI3Apps\\PowerToys.Peek.UI.exe";

/// 查到的一个工具。
#[derive(Clone, Debug, PartialEq)]
pub struct Tool {
	pub kind: PreviewProvider,
	pub program: Option<PathBuf>,
	pub installed: bool,
	pub running: bool,
	/// Pulse 的插件已经连上。
	pub ready: bool,
	/// Pulse 的插件装没装，没装的能不能由格律来装。
	pub extension: Extension,
}

impl Tool {
	/// 从微软商店装的版本。
	pub fn is_from_store(&self) -> bool {
		self.program.as_ref().is_some_and(|p| p.to_string_lossy().to_ascii_lowercase().contains("\\windowsapps\\"))
	}
}

/// 工具的程序去掉扩展名叫什么，内置的和自己指定的没有。
pub const fn process_name(tool: PreviewProvider) -> Option<&'static str> {
	match tool {
		PreviewProvider::QuickLook => Some("QuickLook"),
		PreviewProvider::PowerToysPeek => Some("PowerToys.Peek.UI"),
		PreviewProvider::Seer => Some("Seer"),
		PreviewProvider::Pulse => Some("pulse"),
		PreviewProvider::None | PreviewProvider::Custom | PreviewProvider::BuiltIn => None,
	}
}

/// 设置里要列出来的几个。
pub fn all() -> Vec<Tool> {
	[PreviewProvider::QuickLook, PreviewProvider::PowerToysPeek, PreviewProvider::Seer, PreviewProvider::Pulse].map(|kind| look(kind, locate(kind))).into()
}

/// 装在哪里。先看默认的位置，再看登记的程序路径和卸载信息。Pulse 能装到任意位置，先看卸载信息。
pub fn locate(kind: PreviewProvider) -> Option<PathBuf> {
	let [local, programs, programs_x86] = folders();
	let known = |folder: &str, name: &str| {
		let own = local.as_ref().map(|l| l.join("Programs").join(folder).join(name));
		let shared = [&programs, &programs_x86].map(|p| p.as_ref().map(|p| p.join(folder).join(name)));
		own.into_iter().chain(shared.into_iter().flatten()).find(|p| p.is_file())
	};
	match kind {
		PreviewProvider::QuickLook => known("QuickLook", "QuickLook.exe").or_else(|| app_path("QuickLook.exe")).or_else(|| uninstall("QuickLook", "QuickLook.exe")),
		PreviewProvider::PowerToysPeek => [local, programs, programs_x86].into_iter().flatten().map(|p| p.join("PowerToys").join(PEEK)).find(|p| p.is_file()).or_else(|| uninstall("PowerToys", PEEK)),
		PreviewProvider::Seer => known("Seer", "Seer.exe").or_else(|| app_path("Seer.exe")).or_else(|| uninstall("Seer", "Seer.exe")),
		PreviewProvider::Pulse => uninstall("Pulse", "pulse.exe").or_else(|| app_path("pulse.exe")).or_else(|| known("Pulse", "pulse.exe")),
		PreviewProvider::None | PreviewProvider::Custom | PreviewProvider::BuiltIn => None,
	}
}

/// 用户自己的程序放在哪里，和两个公用的。自动检查时只看准备好的那一个文件夹。
fn folders() -> [Option<PathBuf>; 3] {
	if let Some(folder) = stand_in::folder() {
		return [Some(folder.to_owned()), None, None];
	}
	["LOCALAPPDATA", "ProgramFiles", "ProgramFiles(x86)"].map(|name| std::env::var_os(name).map(PathBuf::from))
}

/// 看它现在怎么样。`program` 是装在哪里，正在运行的以运行着的为准。
pub fn look(kind: PreviewProvider, program: Option<PathBuf>) -> Tool {
	let program = program.filter(|p| p.is_file());
	let (running, own) = process_name(kind).and_then(running).map_or((false, None), |own| (true, own));
	let mut tool = Tool { kind, program: None, installed: false, running, ready: false, extension: Extension::Unknown };
	match kind {
		PreviewProvider::QuickLook => {
			tool.program = own.or(program);
			tool.installed = running || tool.program.is_some();
		}
		PreviewProvider::PowerToysPeek => {
			// 它是用一次开一次的，在不在运行没有关系。
			(tool.installed, tool.running, tool.program) = (program.is_some(), false, program);
		}
		PreviewProvider::Seer => {
			tool.program = own.or(program);
			tool.installed = tool.program.is_some();
		}
		PreviewProvider::Pulse => {
			tool.ready = pulse::ready();
			// 叫这个名字的程序很多，要核对是哪家的。
			let own = own.filter(|p| is_pulse(p));
			tool.running = tool.ready || own.is_some();
			tool.program = program.filter(|p| is_pulse(p)).or(own);
			tool.installed = tool.running || tool.program.is_some();
			if tool.installed && !tool.ready {
				tool.extension = extension::inspect(tool.program.as_deref());
			}
		}
		PreviewProvider::None | PreviewProvider::Custom | PreviewProvider::BuiltIn => {}
	}
	tool
}

/// 有没有叫这个名字的程序在运行，读得到的话带上它的位置。
fn running(name: &str) -> Option<Option<PathBuf>> {
	let wanted = format!("{name}.exe");
	let mut found = None;
	for process in processes(|name| text::same(name, &wanted)) {
		let image = image_of(process).filter(|p| p.is_file());
		// 自动检查时只认准备好的那个文件夹里的。
		if stand_in::folder().is_some_and(|folder| image.as_ref().is_none_or(|p| !p.starts_with(folder))) {
			continue;
		}
		if image.is_some() {
			return Some(image);
		}
		found = Some(None);
	}
	found
}

/// 正在运行的、文件名符合条件的进程。
pub fn processes(wanted: impl Fn(&str) -> bool) -> Vec<u32> {
	let mut all = Vec::new();
	unsafe {
		let Ok(list) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else {
			return all;
		};
		let list = Owned::new(list);
		let mut one = PROCESSENTRY32W { dwSize: size_of::<PROCESSENTRY32W>() as u32, ..Default::default() };
		let mut more = Process32FirstW(*list, &mut one).is_ok();
		while more {
			let length = one.szExeFile.iter().position(|&c| c == 0).unwrap_or(one.szExeFile.len());
			if wanted(&String::from_utf16_lossy(&one.szExeFile[..length])) {
				all.push(one.th32ProcessID);
			}
			more = Process32NextW(*list, &mut one).is_ok();
		}
	}
	all
}

/// 登记过的程序路径，「运行」里只写程序名时用的就是它。
fn app_path(program: &str) -> Option<PathBuf> {
	if stand_in::folder().is_some() {
		return None;
	}
	let key = format!("SOFTWARE\\Microsoft\\Windows\\CurrentVersion\\App Paths\\{program}");
	[HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE].into_iter().filter_map(|root| registry::text(root, &key, "")).map(|t| PathBuf::from(bare(&t))).find(|p| p.is_file())
}

/// 卸载信息里的一项。
#[derive(Clone, Debug, Default)]
struct Entry {
	name: String,
	folder: Option<String>,
	icon: Option<String>,
}

fn uninstall(name: &str, relative: &str) -> Option<PathBuf> {
	if stand_in::folder().is_some() {
		return None;
	}
	const KEY: &str = "SOFTWARE\\Microsoft\\Windows\\CurrentVersion\\Uninstall";
	const KEY_X86: &str = "SOFTWARE\\WOW6432Node\\Microsoft\\Windows\\CurrentVersion\\Uninstall";
	[(HKEY_CURRENT_USER, KEY), (HKEY_LOCAL_MACHINE, KEY), (HKEY_LOCAL_MACHINE, KEY_X86)].into_iter().find_map(|(root, key)| {
		let entries = registry::children(root, key).into_iter().filter_map(|child| {
			let key = format!("{key}\\{child}");
			let read = |value: &str| registry::text(root, &key, value);
			Some(Entry { name: read("DisplayName")?, folder: read("InstallLocation"), icon: read("DisplayIcon") })
		});
		from_uninstall(entries, name, relative)
	})
}

/// 名称里带着 `name` 的一项。先看它装在哪个文件夹，再看它的图标是不是取自这个程序。
fn from_uninstall(entries: impl Iterator<Item = Entry>, name: &str, relative: &str) -> Option<PathBuf> {
	let (name, file) = (text::fold(name), Path::new(relative).file_name()?);
	entries.filter(|e| text::fold(&e.name).contains(&name)).find_map(|entry| {
		let inside = entry.folder.as_deref().map(bare).filter(|f| !f.is_empty()).map(|f| Path::new(f).join(relative)).filter(|p| p.is_file());
		inside.or_else(|| {
			let icon = entry.icon.as_deref()?;
			let icon = Path::new(bare(icon.rsplit_once(',').map_or(icon, |(path, _)| path)));
			(icon.file_name().is_some_and(|n| n.eq_ignore_ascii_case(file)) && icon.is_file()).then(|| icon.to_owned())
		})
	})
}

/// 去掉两头的空白和引号。
pub fn bare(path: &str) -> &str {
	path.trim().trim_matches('"')
}

fn is_pulse(program: &Path) -> bool {
	stand_in::folder().is_some() || described(program).is_some_and(|d| d.product == "Pulse" && d.company == "Pulse Project")
}

/// 程序文件里写的版本信息。
#[derive(Debug, Default, PartialEq)]
pub struct Described {
	pub product: String,
	pub company: String,
	/// 产品版本，写的是什么就是什么。
	pub version: String,
	/// 本来的文件名。
	pub original: String,
}

pub fn described(program: &Path) -> Option<Described> {
	let path = HSTRING::from(program);
	unsafe {
		let size = GetFileVersionInfoSizeW(&path, None);
		if size == 0 {
			return None;
		}
		// 里面有双字，要对齐。
		let mut data = vec![0u32; (size as usize).div_ceil(4)];
		GetFileVersionInfoW(&path, None, size, data.as_mut_ptr().cast()).ok()?;
		let find = |name: &str| {
			let (mut at, mut length) = (std::ptr::null_mut(), 0u32);
			(VerQueryValueW(data.as_ptr().cast(), &HSTRING::from(name), &mut at, &mut length).as_bool() && !at.is_null() && length > 0).then_some((at, length as usize))
		};
		// 先用文件自己写明的语言，没有再试常见的几种。
		let own = find("\\VarFileInfo\\Translation").filter(|t| t.1 >= 4).map(|(at, _)| {
			let [language, page] = *at.cast::<[u16; 2]>();
			format!("{language:04X}{page:04X}")
		});
		let tables: Vec<String> = own.into_iter().chain(["040904B0", "040904E4", "04090000"].map(str::to_owned)).collect();
		let word = |name: &str| {
			let (at, length) = tables.iter().find_map(|table| find(&format!("\\StringFileInfo\\{table}\\{name}")))?;
			let text = std::slice::from_raw_parts(at.cast::<u16>(), length);
			Some(String::from_utf16_lossy(text).trim_end_matches('\0').to_owned())
		};
		Some(Described { product: word("ProductName").unwrap_or_default(), company: word("CompanyName").unwrap_or_default(), version: word("ProductVersion").unwrap_or_default(), original: word("OriginalFilename").unwrap_or_default() })
	}
}

#[cfg(test)]
mod tests {
	use super::*;

	fn entry(name: &str, folder: Option<&Path>, icon: Option<String>) -> Entry {
		Entry { name: name.to_owned(), folder: folder.map(|f| format!("\"{}\"", f.display())), icon }
	}

	#[test]
	fn uninstall_entries_lead_to_the_program() {
		let root = std::env::temp_dir().join(format!("partita-tools-{}", std::process::id()));
		let (first, second) = (root.join("一"), root.join("二"));
		std::fs::create_dir_all(first.join("WinUI3Apps")).unwrap();
		std::fs::create_dir_all(&second).unwrap();
		std::fs::write(first.join(PEEK), b"").unwrap();
		std::fs::write(second.join("Seer.exe"), b"").unwrap();
		let peek = [entry("别的程序", Some(&first), None), entry("PowerToys (Preview) x64", Some(&first), None)];
		assert_eq!(from_uninstall(peek.into_iter(), "powertoys", PEEK), Some(first.join(PEEK)));
		// 没有写装在哪里，图标取自它，逗号后面是第几个图标。
		let icon = format!("\"{}\",0", second.join("Seer.exe").display());
		assert_eq!(from_uninstall([entry("Seer 4.1", None, Some(icon.clone()))].into_iter(), "Seer", "Seer.exe"), Some(second.join("Seer.exe")));
		// 图标取自别的程序。
		assert_eq!(from_uninstall([entry("Seer 4.1", None, Some(icon))].into_iter(), "Seer", "QuickLook.exe"), None);
		// 前一项的文件夹已经没了，接着找后一项。
		let gone = root.join("没有");
		assert_eq!(from_uninstall([entry("Seer", Some(&gone), None), entry("Seer", Some(&second), None)].into_iter(), "Seer", "Seer.exe"), Some(second.join("Seer.exe")));
		std::fs::remove_dir_all(&root).unwrap();
	}

	#[test]
	fn version_information_is_read() {
		let system = PathBuf::from(std::env::var_os("SystemRoot").unwrap());
		let found = described(&system.join("System32\\notepad.exe")).unwrap();
		assert_eq!(found.company, "Microsoft Corporation");
		assert!(!found.version.is_empty());
		assert_eq!(described(&system.join("System32\\drivers\\etc\\hosts")), None);
	}

	#[test]
	fn store_versions_are_told_apart() {
		let tool = |path: &str| Tool { kind: PreviewProvider::QuickLook, program: Some(path.into()), installed: true, running: true, ready: false, extension: Extension::Unknown };
		assert!(tool("C:\\Program Files\\WindowsApps\\21090PaddyXu.QuickLook\\Package\\QuickLook.exe").is_from_store());
		assert!(!tool("C:\\Program Files\\QuickLook\\QuickLook.exe").is_from_store());
	}

	#[test]
	fn running_programs_are_found_by_name() {
		let own = std::env::current_exe().unwrap();
		let name = own.file_stem().unwrap().to_string_lossy().into_owned();
		assert!(running(&name.to_uppercase()).is_some());
		assert_eq!(running("没有这样的程序"), None);
	}
}
