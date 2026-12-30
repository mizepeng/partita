//! 自动检查用：从另一个进程来要菜单，走的跨进程的路和资源管理器一样，但不登记类，也不碰注册表。

use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use windows::Win32::Foundation::E_FAIL;
use windows::Win32::System::Com::Marshal::{CoMarshalInterface, CoUnmarshalInterface};
use windows::Win32::System::Com::{
	COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE, CoInitializeEx, CoUninitialize, IClassFactory, IStream, MSHCTX_LOCAL, MSHLFLAGS_NORMAL, STREAM_SEEK_CUR, STREAM_SEEK_SET,
};
use windows::Win32::System::Ole::IObjectWithSite;
use windows::Win32::UI::Shell::Common::ITEMIDLIST;
use windows::Win32::UI::Shell::{ECS_DISABLED, ECS_HIDDEN, IExplorerCommand, IShellItemArray, SHCreateMemStream, SHCreateShellItemArrayFromIDLists, SHGetIDListFromObject};
use windows::core::{Error, Interface, PWSTR, Result};

use super::{ARGUMENT, take};
use crate::metrics::{log, now};
use crate::{background, jobs};

/// 把一个接口写成别的进程能接上的引用，用十六进制。
pub fn pack(factory: &IClassFactory) -> Result<String> {
	unsafe {
		let stream = SHCreateMemStream(None).ok_or_else(Error::from_thread)?;
		CoMarshalInterface(&stream, &IClassFactory::IID, factory, MSHCTX_LOCAL.0 as u32, None, MSHLFLAGS_NORMAL.0 as u32)?;
		let mut length = 0;
		stream.Seek(0, STREAM_SEEK_CUR, Some(&mut length))?;
		stream.Seek(0, STREAM_SEEK_SET, None)?;
		let mut data = vec![0u8; length as usize];
		stream.Read(data.as_mut_ptr().cast(), data.len() as u32, None).ok()?;
		Ok(data.iter().map(|b| format!("{b:02x}")).collect())
	}
}

fn unpack(text: &str) -> Result<IClassFactory> {
	let bytes: Vec<u8> = text.trim().as_bytes().chunks(2).filter_map(|two| u8::from_str_radix(std::str::from_utf8(two).ok()?, 16).ok()).collect();
	let stream: IStream = unsafe { SHCreateMemStream(Some(&bytes)) }.ok_or_else(Error::from_thread)?;
	unsafe { CoUnmarshalInterface(&stream) }
}

/// 在哪里右键。
#[derive(Clone, Debug)]
pub enum Spot {
	/// 文件夹的空白处，新版 Windows 11 只给站点。
	Site(PathBuf),
	/// 文件夹的空白处，把文件夹当作选中项。
	Inside(PathBuf),
	/// 选中了这些。
	On(Vec<PathBuf>),
}

static HEARD: Mutex<Vec<String>> = Mutex::new(Vec::new());

/// 最近一次得到的菜单，一行一项，下一级前面加「>」。还没有得到时是空的。
pub fn heard() -> Vec<String> {
	HEARD.lock().expect("不会在拿着时出错").clone()
}

/// 在后台打开一次菜单，有 `choice` 时再点它。
pub fn ask(spot: Spot, choice: Option<&'static str>) {
	HEARD.lock().expect("不会在拿着时出错").clear();
	std::thread::spawn(move || {
		let result = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE) }.ok().and_then(|()| {
			let result = visit(&spot, choice);
			unsafe { CoUninitialize() };
			result
		});
		*HEARD.lock().expect("不会在拿着时出错") = result.unwrap_or_else(|error| vec![format!("出错：{error}")]);
	});
}

fn items(paths: &[PathBuf]) -> Result<IShellItemArray> {
	let ids = paths.iter().map(|path| unsafe { SHGetIDListFromObject(&background::item(path)?) }).collect::<Result<Vec<_>>>()?;
	let ids: Vec<*const ITEMIDLIST> = ids.into_iter().map(<*mut ITEMIDLIST>::cast_const).collect();
	unsafe { SHCreateShellItemArrayFromIDLists(&ids) }
}

fn visit(spot: &Spot, choice: Option<&str>) -> Result<Vec<String>> {
	let start = now();
	let mut child = jobs::spawn(&[ARGUMENT, "--offer"], true, true)?;
	let given: Vec<String> = BufReader::new(child.stdout.take().expect("已要求建管道")).lines().take(2).map_while(std::io::Result::ok).collect();
	let ready = now();
	let folder = matches!(spot, Spot::On(_));
	let root: IExplorerCommand = unsafe { unpack(given.get(usize::from(folder)).ok_or_else(|| Error::new(E_FAIL, "服务进程没有给出菜单"))?)?.CreateInstance(None)? };
	let site = match spot {
		Spot::Site(path) => Some(background::site(path)),
		_ => None,
	};
	if let Some(site) = &site {
		unsafe { root.cast::<IObjectWithSite>()?.SetSite(site)? };
	}
	let items = match spot {
		Spot::Site(_) => None,
		Spot::Inside(path) => Some(items(std::slice::from_ref(path))?),
		Spot::On(paths) => Some(items(paths)?),
	};
	let mut lines = Vec::new();
	let chosen = read(&root, items.as_ref(), 0, &mut lines, choice)?;
	let done = now();
	log(format_args!("右键菜单：服务进程 {:.0} 毫秒后就绪，读完整个菜单 {:.0} 毫秒，共 {} 项", (ready - start) * 1000.0, (done - ready) * 1000.0, lines.len()));
	if let Some(command) = chosen {
		unsafe { command.Invoke(items.as_ref(), None)? };
	}
	if site.is_some() {
		unsafe { root.cast::<IObjectWithSite>()?.SetSite(None)? };
	}
	// 关掉标准输入，它就退出。点了以后还在交东西的话，留一会儿。
	if choice.is_some() {
		std::thread::sleep(std::time::Duration::from_millis(500));
	}
	drop(child.stdin.take());
	child.wait()?;
	Ok(lines)
}

/// 像资源管理器那样读一项和下面的各项。返回要点的那一项。
fn read(command: &IExplorerCommand, items: Option<&IShellItemArray>, depth: usize, lines: &mut Vec<String>, choice: Option<&str>) -> Result<Option<IExplorerCommand>> {
	let word = |text: Result<PWSTR>| text.map(take).unwrap_or_default();
	unsafe {
		// 先问状态，新版菜单要靠它知道有没有选中项。
		let (state, flags) = (command.GetState(items, true)?, command.GetFlags()?);
		let title = word(command.GetTitle(items));
		let icon = word(command.GetIcon(items));
		let name = command.GetCanonicalName().map(|id| format!("{:08X}", id.data1)).unwrap_or_default();
		let own = std::env::current_exe().is_ok_and(|exe| icon == format!("{},0", exe.display()));
		lines.push(format!("{}{title}|{state}|{flags}|{name}|{}", ">".repeat(depth), if own { "图标" } else { &icon }));
		if state & ECS_HIDDEN.0 as u32 != 0 {
			return Ok(None);
		}
		let mut chosen = (choice == Some(&title) && state & ECS_DISABLED.0 as u32 == 0).then(|| command.clone());
		if let Ok(below) = command.EnumSubCommands() {
			loop {
				let (mut one, mut fetched) = ([None], 0);
				below.Next(&mut one, Some(&mut fetched)).ok()?;
				let Some(one) = one[0].take().filter(|_| fetched == 1) else {
					break;
				};
				chosen = read(&one, items, depth + 1, lines, choice)?.or(chosen);
			}
		}
		Ok(chosen)
	}
}

/// 桌面文件夹在哪里，只拿来比较。
pub fn desktop() -> PathBuf {
	crate::desktop::view::desktop_folders().first().map_or_else(PathBuf::new, |p| Path::new(p).to_owned())
}
