//! 取名称、取图标、打开文件都要用 Shell 接口，放在一个用完就退出的辅助进程里。
//!
//! 在本进程里取一遍图标会留下约 4 MB 的 Shell 缓存。缩略图等第三方扩展也加载在辅助进程里，出错不影响界面。

use std::io::{BufReader, BufWriter, Error, ErrorKind, Read, Write};
use std::os::windows::ffi::{OsStrExt, OsStringExt};
use std::os::windows::io::AsRawHandle;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};

use windows::Win32::Foundation::{CloseHandle, HANDLE, SIZE};
use windows::Win32::Graphics::Gdi::{
	BITMAP, BITMAPINFO, BITMAPINFOHEADER, CreateCompatibleDC, DIB_RGB_COLORS, DeleteDC, DeleteObject, GetDIBits, GetObjectW, HBITMAP,
};
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance, CoTaskMemFree, IPersistFile, STGM_READ};
use windows::Win32::System::Threading::{BELOW_NORMAL_PRIORITY_CLASS, CREATE_SUSPENDED, CreateProcessW, PROCESS_INFORMATION, ResumeThread, STARTUPINFOW};
use windows::Win32::UI::Shell::{
	IShellItem, IShellItemImageFactory, IShellLinkW, ShellLink, SEE_MASK_NOASYNC, SHCreateItemFromParsingName, SHELLEXECUTEINFOW, SIGDN_NORMALDISPLAY, SIIGBF, SIIGBF_ICONONLY, SIIGBF_RESIZETOFIT,
	SHDefExtractIconW, SHFILEINFOW, SHGFI_TYPENAME, SHGFI_USEFILEATTRIBUTES, SHGSI_ICONLOCATION, SHGetFileInfoW, SHGetStockIconInfo, SHSTOCKICONINFO, SIID_FOLDER, ShellExecuteExW,
};
use windows::Win32::Storage::FileSystem::{FILE_ATTRIBUTE_DIRECTORY, FILE_ATTRIBUTE_NORMAL};
use windows::Win32::UI::WindowsAndMessaging::{AllowSetForegroundWindow, DestroyIcon, GetIconInfo, HICON, ICONINFO, SW_SHOWNORMAL};
use windows::core::{HSTRING, Interface, PCWSTR, PWSTR, Result};

use crate::files::ANY_FOLDER;
use crate::metrics;

const NAME: u8 = 1;
const ICON: u8 = 2;
const FOLDER_ICON: u8 = 3;
const KIND: u8 = 4;
const TARGET: u8 = 5;

/// 主进程这一侧。丢弃时关掉管道，辅助进程读到结尾就自己退出。
pub struct Helper {
	child: Child,
	requests: BufWriter<ChildStdin>,
	answers: BufReader<ChildStdout>,
}

impl Helper {
	pub fn start() -> std::io::Result<Self> {
		let mut child = Command::new(std::env::current_exe()?).arg("--shell-helper").stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()).creation_flags(BELOW_NORMAL_PRIORITY_CLASS.0).spawn()?;
		let (requests, answers) = (child.stdin.take().expect("已要求建管道"), child.stdout.take().expect("已要求建管道"));
		Ok(Self { child, requests: BufWriter::new(requests), answers: BufReader::new(answers) })
	}

	/// 和资源管理器一致的显示名称。外层的错误表示辅助进程没了，内层的空值表示这个文件取不到。
	pub fn name(&mut self, path: &Path) -> std::io::Result<Option<String>> {
		self.text(NAME, path)
	}

	/// 类型的名称，`key` 见 [`crate::files::kind_key`]。错误的含义同 `name`。
	pub fn kind(&mut self, key: &str) -> std::io::Result<Option<String>> {
		self.text(KIND, Path::new(key))
	}

	/// `.lnk` 指向的文件。指向系统对象的没有路径。错误的含义同 `name`。
	pub fn target(&mut self, path: &Path) -> std::io::Result<Option<String>> {
		self.text(TARGET, path)
	}

	fn text(&mut self, kind: u8, path: &Path) -> std::io::Result<Option<String>> {
		write_request(&mut self.requests, kind, path)?;
		if !self.found()? {
			return Ok(None);
		}
		let mut length = [0; 4];
		self.answers.read_exact(&mut length)?;
		let mut text = vec![0; u32::from_le_bytes(length) as usize];
		self.answers.read_exact(&mut text)?;
		Ok(Some(String::from_utf8_lossy(&text).into_owned()))
	}

	/// 边长是 `size`、预乘透明度的像素。错误的含义同 `name`。
	pub fn icon(&mut self, path: &Path, folder: bool, size: i32) -> std::io::Result<Option<Vec<u8>>> {
		write_request(&mut self.requests, if folder { FOLDER_ICON } else { ICON }, path)?;
		self.requests.write_all(&size.to_le_bytes())?;
		self.requests.flush()?;
		if !self.found()? {
			return Ok(None);
		}
		let mut pixels = vec![0; (size * size * 4) as usize];
		self.answers.read_exact(&mut pixels)?;
		Ok(Some(pixels))
	}

	fn found(&mut self) -> std::io::Result<bool> {
		let mut found = [0];
		self.answers.read_exact(&mut found)?;
		Ok(found[0] != 0)
	}

	/// 辅助进程的私有内存，单位 MB。
	pub fn memory(&self) -> f64 {
		metrics::private_memory(HANDLE(self.child.as_raw_handle()))
	}
}

impl Drop for Helper {
	fn drop(&mut self) {
		// 管道要等字段释放才关，这里先结束它。它只读文件，随时可以停。
		let _ = self.child.kill();
		let _ = self.child.wait();
	}
}

pub fn write_request(to: &mut impl Write, kind: u8, path: &Path) -> std::io::Result<()> {
	// 文件名可能含有不成对的代理项，按 UTF-16 原样传。
	let wide: Vec<u8> = path.as_os_str().encode_wide().flat_map(u16::to_le_bytes).collect();
	to.write_all(&[kind])?;
	to.write_all(&(wide.len() as u32).to_le_bytes())?;
	to.write_all(&wide)?;
	to.flush()
}

/// 读一条请求。管道关了返回空。
pub fn read_request(from: &mut impl Read) -> std::io::Result<Option<(u8, PathBuf)>> {
	let mut head = [0; 5];
	match from.read_exact(&mut head) {
		Err(error) if error.kind() == ErrorKind::UnexpectedEof => return Ok(None),
		other => other?,
	}
	let length = u32::from_le_bytes([head[1], head[2], head[3], head[4]]) as usize;
	// 系统的路径最长 32767 个字符，带条目的菜单请求再长一些。
	if length > 1 << 20 {
		return Err(Error::from(ErrorKind::InvalidData));
	}
	let mut wide = vec![0; length];
	from.read_exact(&mut wide)?;
	let wide: Vec<u16> = wide.as_chunks::<2>().0.iter().map(|&c| u16::from_le_bytes(c)).collect();
	Ok(Some((head[0], std::ffi::OsString::from_wide(&wide).into())))
}

/// 把一组路径交给子进程。
pub fn write_paths(to: &mut impl Write, paths: &[PathBuf]) -> std::io::Result<()> {
	paths.iter().try_for_each(|path| write_request(to, NAME, path))
}

/// 子进程从标准输入读一组路径，直到管道关闭。
pub fn read_paths() -> std::io::Result<Vec<PathBuf>> {
	let mut from = BufReader::new(std::io::stdin().lock());
	let mut paths = Vec::new();
	while let Some((_, path)) = read_request(&mut from)? {
		paths.push(path);
	}
	Ok(paths)
}

/// 辅助进程这一侧：逐条应答，直到管道关闭。
pub fn serve() -> std::io::Result<()> {
	let mut requests = BufReader::new(std::io::stdin().lock());
	let mut answers = BufWriter::new(std::io::stdout().lock());
	while let Some((kind, path)) = read_request(&mut requests)? {
		let answer = match kind {
			NAME | KIND | TARGET => {
				let text = match kind {
					NAME => display_name(&path),
					TARGET => link_target(&path),
					_ => Ok(kind_name(&path)),
				};
				text.map(|name| [&(name.len() as u32).to_le_bytes(), name.as_bytes()].concat())
			}
			_ => {
				let mut size = [0; 4];
				requests.read_exact(&mut size)?;
				load_icon(&path, i32::from_le_bytes(size).clamp(1, 1024), kind == FOLDER_ICON)
			}
		};
		match answer {
			Ok(data) => {
				answers.write_all(&[1])?;
				answers.write_all(&data)?;
			}
			Err(_) => answers.write_all(&[0])?,
		}
		answers.flush()?;
	}
	Ok(())
}

/// 另起一个进程用默认程序打开文件，对方启动得慢也不会卡住界面。
pub fn open(path: &Path) -> Result<()> {
	let exe = std::env::current_exe().map_err(|_| windows::core::Error::from_thread())?;
	let mut command: Vec<u16> = format!("\"{}\" --open \"", exe.display()).encode_utf16().chain(path.as_os_str().encode_wide()).chain([u16::from(b'"'), 0]).collect();
	let startup = STARTUPINFOW { cb: size_of::<STARTUPINFOW>() as u32, ..Default::default() };
	let mut process = PROCESS_INFORMATION::default();
	unsafe {
		// 先停住，把「可以切到前台」的资格转给它再放行，打开的窗口才会出现在最前面。
		CreateProcessW(None, Some(PWSTR(command.as_mut_ptr())), None, None, false, CREATE_SUSPENDED, None, None, &startup, &mut process)?;
		let _ = AllowSetForegroundWindow(process.dwProcessId);
		ResumeThread(process.hThread);
		let _ = CloseHandle(process.hThread);
		let _ = CloseHandle(process.hProcess);
	}
	Ok(())
}

/// 辅助进程里真正打开文件。
pub fn open_here(path: &Path) -> Result<()> {
	let file = HSTRING::from(path);
	let mut info = SHELLEXECUTEINFOW {
		cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
		// 本进程马上就退出，要等启动交接完。
		fMask: SEE_MASK_NOASYNC,
		lpFile: PCWSTR(file.as_ptr()),
		nShow: SW_SHOWNORMAL.0,
		..Default::default()
	};
	unsafe { ShellExecuteExW(&mut info) }
}

fn shell_item(path: &Path) -> Result<IShellItem> {
	unsafe { SHCreateItemFromParsingName(&HSTRING::from(path), None) }
}

/// 和资源管理器一致的显示名称，按系统设置隐藏扩展名。
fn display_name(path: &Path) -> Result<String> {
	unsafe {
		let name = shell_item(path)?.GetDisplayName(SIGDN_NORMALDISPLAY)?;
		let text = String::from_utf16_lossy(name.as_wide());
		CoTaskMemFree(Some(name.0.cast_const().cast()));
		Ok(text)
	}
}

/// 快捷方式指向哪个文件，不去找挪走了的。
fn link_target(path: &Path) -> Result<String> {
	unsafe {
		let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)?;
		link.cast::<IPersistFile>()?.Load(&HSTRING::from(path), STGM_READ)?;
		let mut target = vec![0u16; 32768];
		link.GetPath(&mut target, std::ptr::null_mut(), 0)?;
		let end = target.iter().position(|&c| c == 0).unwrap_or(target.len());
		Ok(String::from_utf16_lossy(&target[..end]))
	}
}

/// 资源管理器里显示的类型名称，不读文件本身。
fn kind_name(key: &Path) -> String {
	let folder = key.as_os_str() == ANY_FOLDER;
	let mut info = SHFILEINFOW::default();
	let (name, attributes) = if folder { (HSTRING::from("x"), FILE_ATTRIBUTE_DIRECTORY) } else { (HSTRING::from(format!("x{}", key.display())), FILE_ATTRIBUTE_NORMAL) };
	unsafe { SHGetFileInfoW(&name, attributes, Some(&mut info), size_of::<SHFILEINFOW>() as u32, SHGFI_TYPENAME | SHGFI_USEFILEATTRIBUTES) };
	let end = info.szTypeName.iter().position(|&c| c == 0).unwrap_or(info.szTypeName.len());
	String::from_utf16_lossy(&info.szTypeName[..end])
}

/// 取一个图标，居中放进 `size` 见方的像素里。
///
/// 文件优先取缩略图。文件夹只取图标，否则拿到的是系统自带的黄色文件夹，见 `docs/dev/constraints.md`。
fn load_icon(path: &Path, size: i32, folder: bool) -> Result<Vec<u8>> {
	let bitmap = if path.as_os_str() == ANY_FOLDER {
		any_folder(size)?
	} else {
		let factory: IShellItemImageFactory = shell_item(path)?.cast()?;
		let get = |flags: SIIGBF| unsafe { factory.GetImage(SIZE { cx: size, cy: size }, flags) };
		if folder { get(SIIGBF_ICONONLY)? } else { get(SIIGBF_RESIZETOFIT).or_else(|_| get(SIIGBF_ICONONLY))? }
	};
	let read = read_bitmap(bitmap);
	let _ = unsafe { DeleteObject(bitmap.into()) };
	let (width, height, mut pixels) = read?;
	premultiply(&mut pixels);
	Ok(center(&pixels, (width, height), size))
}

/// 系统通用的文件夹图标。
fn any_folder(size: i32) -> Result<HBITMAP> {
	unsafe {
		let mut info = SHSTOCKICONINFO { cbSize: size_of::<SHSTOCKICONINFO>() as u32, ..Default::default() };
		SHGetStockIconInfo(SIID_FOLDER, SHGSI_ICONLOCATION, &mut info)?;
		let path = info.szPath;
		let mut icon = HICON::default();
		SHDefExtractIconW(PCWSTR(path.as_ptr()), info.iIcon, 0, Some(&mut icon), None, size as u32).ok()?;
		let mut parts = ICONINFO::default();
		let found = GetIconInfo(icon, &mut parts);
		let _ = DestroyIcon(icon);
		found?;
		let _ = DeleteObject(parts.hbmMask.into());
		Ok(parts.hbmColor)
	}
}

/// 按从上到下的行序取出像素。
///
/// Shell 给的位图行序有两种，从尺寸里看不出来，要让 GDI 按实际的行序转换，见 `docs/dev/constraints.md`。
fn read_bitmap(bitmap: HBITMAP) -> Result<(i32, i32, Vec<u8>)> {
	unsafe {
		let mut shape = BITMAP::default();
		if GetObjectW(bitmap.into(), size_of::<BITMAP>() as i32, Some((&raw mut shape).cast())) == 0 {
			return Err(windows::core::Error::from_thread());
		}
		let (width, height) = (shape.bmWidth, shape.bmHeight.abs());
		let mut info = BITMAPINFO {
			bmiHeader: BITMAPINFOHEADER { biSize: size_of::<BITMAPINFOHEADER>() as u32, biWidth: width, biHeight: -height, biPlanes: 1, biBitCount: 32, ..Default::default() },
			..Default::default()
		};
		let mut pixels = vec![0u8; (width * height * 4) as usize];
		let memory = CreateCompatibleDC(None);
		let lines = GetDIBits(memory, bitmap, 0, height as u32, Some(pixels.as_mut_ptr().cast()), &mut info, DIB_RGB_COLORS);
		let _ = DeleteDC(memory);
		if lines == height { Ok((width, height, pixels)) } else { Err(windows::core::Error::from_thread()) }
	}
}

/// 统一成预乘透明度。
///
/// Shell 给的图标多数不是预乘的：只要有一个颜色值大于透明度，就能断定不是。整张透明度都是 0 的缩略图按不透明处理。
fn premultiply(pixels: &mut [u8]) {
	let pixels = pixels.as_chunks_mut::<4>().0;
	if pixels.iter().all(|p| p[3] == 0) {
		pixels.iter_mut().for_each(|p| p[3] = 255);
	} else if pixels.iter().any(|p| p[..3].iter().any(|&c| c > p[3])) {
		for p in pixels {
			let alpha = u32::from(p[3]);
			for c in &mut p[..3] {
				*c = ((u32::from(*c) * alpha + 127) / 255) as u8;
			}
		}
	}
}

/// 居中放进 `size` 见方的透明画面，超出的部分裁掉。
fn center(pixels: &[u8], from: (i32, i32), size: i32) -> Vec<u8> {
	if from == (size, size) {
		return pixels.to_vec();
	}
	let mut result = vec![0u8; (size * size * 4) as usize];
	let (left, top) = ((size - from.0) / 2, (size - from.1) / 2);
	for y in 0..size {
		for x in 0..size {
			let (sx, sy) = (x - left, y - top);
			if (0..from.0).contains(&sx) && (0..from.1).contains(&sy) {
				let (to, source) = (((y * size + x) * 4) as usize, ((sy * from.0 + sx) * 4) as usize);
				result[to..to + 4].copy_from_slice(&pixels[source..source + 4]);
			}
		}
	}
	result
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn requests_survive_the_pipe() {
		// 含空格、中文和不成对的代理项。
		let odd = PathBuf::from(std::ffi::OsString::from_wide(&[0x43, 0x3A, 0x5C, 0x20, 0x6587, 0xD800]));
		let mut pipe = Vec::new();
		write_request(&mut pipe, NAME, Path::new("C:\\文件 1.txt")).unwrap();
		write_request(&mut pipe, FOLDER_ICON, &odd).unwrap();
		let mut from = pipe.as_slice();
		assert_eq!(read_request(&mut from).unwrap(), Some((NAME, PathBuf::from("C:\\文件 1.txt"))));
		assert_eq!(read_request(&mut from).unwrap(), Some((FOLDER_ICON, odd)));
		assert_eq!(read_request(&mut from).unwrap(), None);
	}

	#[test]
	fn straight_alpha_becomes_premultiplied() {
		let mut pixels = [255, 128, 0, 128, 10, 10, 10, 255];
		premultiply(&mut pixels);
		assert_eq!(pixels, [128, 64, 0, 128, 10, 10, 10, 255]);
		// 已经是预乘的不再乘一次。
		let before = pixels;
		premultiply(&mut pixels);
		assert_eq!(pixels, before);
	}

	#[test]
	fn missing_alpha_means_opaque() {
		let mut pixels = [1, 2, 3, 0, 4, 5, 6, 0];
		premultiply(&mut pixels);
		assert_eq!(pixels, [1, 2, 3, 255, 4, 5, 6, 255]);
	}

	#[test]
	fn small_and_large_images_are_centered() {
		// 2×1 放进 4×4：左上角在 (1, 1)。
		let placed = center(&[9; 8], (2, 1), 4);
		let filled: Vec<usize> = placed.as_chunks::<4>().0.iter().enumerate().filter(|(_, p)| p[3] != 0).map(|(i, _)| i).collect();
		assert_eq!(filled, [5, 6]);
		// 比格子大时裁掉四周。
		let large: Vec<u8> = (0..16u8).flat_map(|i| [i; 4]).collect();
		assert_eq!(center(&large, (4, 4), 2), [[5u8; 4], [6; 4], [9; 4], [10; 4]].concat());
	}
}
