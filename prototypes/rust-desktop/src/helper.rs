//! 取名称、取图标、打开文件都要用 Shell 接口，放在一个用完就退出的辅助进程里。
//!
//! 在本进程里取一遍图标会留下约 4 MB 的 Shell 缓存。缩略图等第三方扩展也加载在辅助进程里，出错不影响界面。

use std::cell::LazyCell;
use std::io::{BufReader, BufWriter, Error, ErrorKind, Read, Write};
use std::os::windows::ffi::{OsStrExt, OsStringExt};
use std::os::windows::io::AsRawHandle;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};

use windows::Win32::Foundation::{HANDLE, SIZE};
use windows::Win32::Graphics::Gdi::{
	BITMAP, BITMAPINFO, BITMAPINFOHEADER, CreateCompatibleDC, DIB_RGB_COLORS, DeleteDC, DeleteObject, GetDIBits, GetObjectW, HBITMAP,
};
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance, CoTaskMemFree, IPersistFile, STGM_READ};
use windows::Win32::System::Threading::NORMAL_PRIORITY_CLASS;
use windows::Win32::UI::Shell::{
	IShellItem, IShellItemImageFactory, IShellLinkW, ShellLink, SHCreateItemFromParsingName, SIGDN_NORMALDISPLAY, SIIGBF, SIIGBF_ICONONLY, SIIGBF_RESIZETOFIT,
	SHDefExtractIconW, SHFILEINFOW, SHGFI_TYPENAME, SHGFI_USEFILEATTRIBUTES, SHGSI_ICONLOCATION, SHGetFileInfoW, SHGetStockIconInfo, SHSTOCKICONINFO, SHSTOCKICONID, SIID_DRIVEFIXED, SIID_FOLDER,
};
use windows::Win32::Storage::FileSystem::{FILE_ATTRIBUTE_DIRECTORY, FILE_ATTRIBUTE_NORMAL};
use windows::Win32::UI::WindowsAndMessaging::{DestroyIcon, GetIconInfo, HICON, ICONINFO};
use windows::core::{HSTRING, Interface, PCWSTR, Result};

use crate::badges::{Badges, Looks};
use crate::collate::Collator;
use crate::disk;
use crate::files::{ANY_FOLDER, KindName};
use crate::metrics;
use crate::settings::rules::has_extension;

const NAME: u8 = 1;
const ICON: u8 = 2;
const FOLDER_ICON: u8 = 3;
const KIND: u8 = 4;
const TARGET: u8 = 5;
/// 换一套 [`Looks`]，写在路径的位置，没有回答。
const LOOKS: u8 = 6;

/// 图标取到了，还遇到一个认不出来的系统角标，后面先跟着它的序号。
const STRANGE: u8 = 2;

/// 主进程这一侧。丢弃时关掉管道，辅助进程读到结尾就自己退出。
pub struct Helper {
	child: Child,
	requests: BufWriter<ChildStdin>,
	answers: BufReader<ChildStdout>,
	/// 认不出来的系统角标，和第一次遇到它的文件。
	pub strange: Vec<(i32, PathBuf)>,
}

impl Helper {
	pub fn start() -> std::io::Result<Self> {
		// 不能降低优先级：处理器被别的程序占满时，低一级就几乎轮不到，图标要等一两分钟才出来。
		// 动画不怕它抢，那时画面线程的优先级更高。
		let mut child = Command::new(std::env::current_exe()?).arg("--shell-helper").stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()).creation_flags(NORMAL_PRIORITY_CLASS.0).spawn()?;
		let (requests, answers) = (child.stdin.take().expect("已要求建管道"), child.stdout.take().expect("已要求建管道"));
		Ok(Self { child, requests: BufWriter::new(requests), answers: BufReader::new(answers), strange: Vec::new() })
	}

	/// 和资源管理器一致的显示名称。外层的错误表示辅助进程没了，内层的空值表示这个文件取不到。
	pub fn name(&mut self, path: &Path) -> std::io::Result<Option<String>> {
		self.text(NAME, path)
	}

	/// 类型的名称，`key` 见 [`crate::files::kind_key`]。错误的含义同 `name`。
	pub fn kind(&mut self, key: &str) -> std::io::Result<Option<KindName>> {
		let Some(mut rank) = self.data(KIND, Path::new(key))? else {
			return Ok(None);
		};
		// 前面四个字节是名称的长度，名称后面是排先后用的键。
		let (length, _) = rank.split_first_chunk().ok_or(ErrorKind::InvalidData)?;
		let end = size_of::<u32>() + u32::from_le_bytes(*length) as usize;
		let text = String::from_utf8_lossy(rank.get(size_of::<u32>()..end).ok_or(ErrorKind::InvalidData)?).into_owned();
		rank.drain(..end);
		Ok(Some(KindName { text, rank }))
	}

	/// `.lnk` 指向的文件。指向系统对象的没有路径。错误的含义同 `name`。
	pub fn target(&mut self, path: &Path) -> std::io::Result<Option<String>> {
		self.text(TARGET, path)
	}

	/// 以后按这一套取图标。
	pub fn look(&mut self, looks: &Looks) -> std::io::Result<()> {
		write_request(&mut self.requests, LOOKS, Path::new(&serde_json::to_string(looks)?))
	}

	fn text(&mut self, kind: u8, path: &Path) -> std::io::Result<Option<String>> {
		Ok(self.data(kind, path)?.map(|text| String::from_utf8_lossy(&text).into_owned()))
	}

	fn data(&mut self, kind: u8, path: &Path) -> std::io::Result<Option<Vec<u8>>> {
		write_request(&mut self.requests, kind, path)?;
		if self.found()? == 0 {
			return Ok(None);
		}
		let mut length = [0; 4];
		self.answers.read_exact(&mut length)?;
		let mut data = vec![0; u32::from_le_bytes(length) as usize];
		self.answers.read_exact(&mut data)?;
		Ok(Some(data))
	}

	/// 边长是 `size`、预乘透明度的像素。错误的含义同 `name`。
	pub fn icon(&mut self, path: &Path, folder: bool, size: i32) -> std::io::Result<Option<Vec<u8>>> {
		write_request(&mut self.requests, if folder { FOLDER_ICON } else { ICON }, path)?;
		self.requests.write_all(&size.to_le_bytes())?;
		self.requests.flush()?;
		match self.found()? {
			0 => return Ok(None),
			STRANGE => {
				let mut index = [0; 4];
				self.answers.read_exact(&mut index)?;
				self.strange.push((i32::from_le_bytes(index), path.to_owned()));
			}
			_ => {}
		}
		let mut pixels = vec![0; (size * size * 4) as usize];
		self.answers.read_exact(&mut pixels)?;
		Ok(Some(pixels))
	}

	fn found(&mut self) -> std::io::Result<u8> {
		let mut found = [0];
		self.answers.read_exact(&mut found)?;
		Ok(found[0])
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

/// 辅助进程这一侧：逐条应答，直到管道关闭。
pub fn serve() -> std::io::Result<()> {
	let mut requests = BufReader::new(std::io::stdin().lock());
	let mut answers = BufWriter::new(std::io::stdout().lock());
	let mut badges = Badges::default();
	// 多数时候用不到，用到了再建。
	let collator = LazyCell::new(Collator::user);
	while let Some((kind, path)) = read_request(&mut requests)? {
		let answer = match kind {
			LOOKS => {
				badges = Badges::new(serde_json::from_str(&path.to_string_lossy())?);
				continue;
			}
			NAME | KIND | TARGET => {
				let text = match kind {
					NAME => display_name(&path).map(String::into_bytes),
					TARGET => link_target(&path).map(String::into_bytes),
					_ => {
						let name = kind_name(&path);
						Ok([&(name.len() as u32).to_le_bytes(), name.as_bytes(), &collator.key(&name)].concat())
					}
				};
				text.map(|text| [&(text.len() as u32).to_le_bytes(), text.as_slice()].concat())
			}
			_ => {
				let mut size = [0; 4];
				requests.read_exact(&mut size)?;
				load_icon(&path, i32::from_le_bytes(size).clamp(1, 1024), kind == FOLDER_ICON, &mut badges)
			}
		};
		match answer {
			Ok(data) => {
				match badges.news.take() {
					Some(index) => {
						answers.write_all(&[STRANGE])?;
						answers.write_all(&index.to_le_bytes())?;
					}
					None => answers.write_all(&[1])?,
				}
				answers.write_all(&data)?;
			}
			Err(_) => answers.write_all(&[0])?,
		}
		answers.flush()?;
	}
	Ok(())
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
pub fn link_target(path: &Path) -> Result<String> {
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

/// 取一个图标，居中放进 `size` 见方的像素里，叠上角标。
///
/// 设置里选了的扩展名优先取缩略图，其他的只取类型图标。文件夹只取图标，否则拿到的是系统自带的黄色文件夹，见 `docs/dev/constraints.md`。
fn load_icon(path: &Path, size: i32, folder: bool, badges: &mut Badges) -> Result<Vec<u8>> {
	if path.as_os_str() == ANY_FOLDER {
		return Ok(stock(SIID_FOLDER, size)?.center(size));
	}
	if let Some(letter) = disk::letter(&path.to_string_lossy()) {
		return Ok(disk_picture(letter, size)?.center(size));
	}
	let item = shell_item(path)?;
	let factory: IShellItemImageFactory = item.cast()?;
	let get = |flags: SIIGBF| unsafe { factory.GetImage(SIZE { cx: size, cy: size }, flags) };
	let thumbnail = !folder && has_extension(&badges.looks().thumbnails, path);
	let bitmap = if thumbnail { get(SIIGBF_RESIZETOFIT).or_else(|_| get(SIIGBF_ICONONLY))? } else { get(SIIGBF_ICONONLY)? };
	let read = read_bitmap(bitmap);
	let _ = unsafe { DeleteObject(bitmap.into()) };
	let mut picture = read?;
	premultiply(&mut picture.pixels);
	let mut pixels = picture.center(size);
	badges.stamp(path, &item, &mut pixels, size, (picture.width.min(size), picture.height.min(size)));
	Ok(pixels)
}

/// 自动测试用：叠了角标和盾牌以后，四个角里哪些和没叠时不一样，次序是左上、右上、左下、右下。
pub fn stamped(path: &Path, size: i32) -> Vec<usize> {
	let mut badges = Badges::new(Looks { arrows: true, ..Default::default() });
	let Ok((item, mut pixels)) = shell_item(path).map(|item| (item, vec![0u8; (size * size * 4) as usize])) else {
		return Vec::new();
	};
	badges.stamp(path, &item, &mut pixels, size, (size, size));
	let drawn = |i: i32| pixels.as_chunks::<4>().0.iter().enumerate().any(|(at, p)| p[3] != 0 && at as i32 % size / (size / 2) + at as i32 / size / (size / 2) * 2 == i);
	(0..4).filter(|&i| drawn(i)).map(|i| i as usize).collect()
}

/// 磁盘图标的样子：现在挂着的卷自己的图标，不叠角标。读不到卷，或者取的途中换了，用系统通用的磁盘图标。
fn disk_picture(letter: char, size: i32) -> Result<Picture> {
	let volume = disk::read_volume(letter);
	let own = || {
		let factory: IShellItemImageFactory = shell_item(Path::new(&disk::root(letter)))?.cast()?;
		let bitmap = unsafe { factory.GetImage(SIZE { cx: size, cy: size }, SIIGBF_ICONONLY) }?;
		let read = read_bitmap(bitmap);
		let _ = unsafe { DeleteObject(bitmap.into()) };
		let mut picture = read?;
		premultiply(&mut picture.pixels);
		Result::Ok(picture)
	};
	let own = volume.as_ref().and_then(|_| own().ok()).filter(|_| disk::read_volume(letter) == volume);
	own.map_or_else(|| stock(SIID_DRIVEFIXED, size), Ok)
}

/// 系统通用的一种图标。
fn stock(kind: SHSTOCKICONID, size: i32) -> Result<Picture> {
	unsafe {
		let mut info = SHSTOCKICONINFO { cbSize: size_of::<SHSTOCKICONINFO>() as u32, ..Default::default() };
		SHGetStockIconInfo(kind, SHGSI_ICONLOCATION, &mut info)?;
		let path = info.szPath;
		let mut icon = HICON::default();
		SHDefExtractIconW(PCWSTR(path.as_ptr()), info.iIcon, 0, Some(&mut icon), None, size as u32).ok()?;
		take_icon(icon)
	}
}

/// 一张图，预乘透明度的像素，从上到下。
#[derive(Clone, Debug, PartialEq)]
pub struct Picture {
	pub width: i32,
	pub height: i32,
	pub pixels: Vec<u8>,
}

impl Picture {
	/// 居中放进 `size` 见方的透明画面，超出的部分裁掉。
	fn center(&self, size: i32) -> Vec<u8> {
		if (self.width, self.height) == (size, size) {
			return self.pixels.clone();
		}
		let mut result = vec![0u8; (size * size * 4) as usize];
		self.draw_over(&mut result, size, ((size - self.width) / 2, (size - self.height) / 2));
		result
	}

	/// 叠到 `size` 见方的画面上，左上角在 `at`，超出的部分裁掉。
	pub fn draw_over(&self, onto: &mut [u8], size: i32, at: (i32, i32)) {
		let onto = onto.as_chunks_mut::<4>().0;
		for (index, from) in self.pixels.as_chunks::<4>().0.iter().enumerate() {
			let (x, y) = (at.0 + index as i32 % self.width, at.1 + index as i32 / self.width);
			if from[3] == 0 || !(0..size).contains(&x) || !(0..size).contains(&y) {
				continue;
			}
			let to = &mut onto[(y * size + x) as usize];
			let rest = 255 - u32::from(from[3]);
			for (to, &from) in to.iter_mut().zip(from) {
				*to = (u32::from(from) + (u32::from(*to) * rest + 127) / 255).min(255) as u8;
			}
		}
	}

	/// 缩成 `size` 见方，每个点取它盖住的那一块的平均值。
	pub fn shrink(&self, size: i32) -> Self {
		let across = |length: i32, index: i32| {
			let scale = length as f32 / size as f32;
			let (from, to) = (index as f32 * scale, (index + 1) as f32 * scale);
			(from as i32..(to.ceil() as i32).min(length)).map(move |i| (i, (to.min((i + 1) as f32) - from.max(i as f32)).max(0.0)))
		};
		let source = self.pixels.as_chunks::<4>().0;
		let mut pixels = Vec::with_capacity((size * size * 4) as usize);
		for y in 0..size {
			for x in 0..size {
				let (mut sum, mut total) = ([0.0f32; 4], 0.0);
				for (sy, height) in across(self.height, y) {
					for (sx, width) in across(self.width, x) {
						let from = source[(sy * self.width + sx) as usize];
						sum.iter_mut().zip(from).for_each(|(sum, from)| *sum += f32::from(from) * width * height);
						total += width * height;
					}
				}
				pixels.extend(sum.map(|sum| (sum / total).round() as u8));
			}
		}
		Self { width: size, height: size, pixels }
	}
}

/// 取出图标的像素，图标随后释放。
pub fn take_icon(icon: HICON) -> Result<Picture> {
	unsafe {
		let mut parts = ICONINFO::default();
		let found = GetIconInfo(icon, &mut parts);
		let _ = DestroyIcon(icon);
		found?;
		let (color, mask) = (read_bitmap(parts.hbmColor), read_bitmap(parts.hbmMask));
		let _ = DeleteObject(parts.hbmColor.into());
		let _ = DeleteObject(parts.hbmMask.into());
		let (mut color, mask) = (color?, mask?);
		// 老式的图标没有透明度，用另一张黑白图说明哪里是透明的，白的是透明。
		if color.pixels.as_chunks::<4>().0.iter().all(|p| p[3] == 0) {
			for (to, from) in color.pixels.as_chunks_mut::<4>().0.iter_mut().zip(mask.pixels.as_chunks::<4>().0) {
				*to = if from[0] == 0 { [to[0], to[1], to[2], 255] } else { [0; 4] };
			}
		}
		premultiply(&mut color.pixels);
		Ok(color)
	}
}

/// 按从上到下的行序取出像素。
///
/// Shell 给的位图行序有两种，从尺寸里看不出来，要让 GDI 按实际的行序转换，见 `docs/dev/constraints.md`。
fn read_bitmap(bitmap: HBITMAP) -> Result<Picture> {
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
		if lines == height { Ok(Picture { width, height, pixels }) } else { Err(windows::core::Error::from_thread()) }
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
		let placed = Picture { width: 2, height: 1, pixels: vec![9; 8] }.center(4);
		let filled: Vec<usize> = placed.as_chunks::<4>().0.iter().enumerate().filter(|(_, p)| p[3] != 0).map(|(i, _)| i).collect();
		assert_eq!(filled, [5, 6]);
		// 比格子大时裁掉四周。
		let large = (0..16u8).flat_map(|i| [i, i, i, 255]).collect();
		assert_eq!(Picture { width: 4, height: 4, pixels: large }.center(2), [[5u8, 5, 5, 255], [6, 6, 6, 255], [9, 9, 9, 255], [10, 10, 10, 255]].concat());
	}

	#[test]
	fn badges_cover_what_is_below() {
		// 左上角不透明的红，右上角半透明的蓝，下面一行什么都没有。
		let badge = Picture { width: 2, height: 2, pixels: [[0, 0, 255, 255], [128, 0, 0, 128], [0; 4], [0; 4]].concat() };
		let mut below = [[100u8, 100, 100, 255]; 4].concat();
		badge.draw_over(&mut below, 2, (0, 0));
		assert_eq!(below, [[0u8, 0, 255, 255], [178, 50, 50, 255], [100, 100, 100, 255], [100, 100, 100, 255]].concat());
	}

	#[test]
	fn shrinking_averages_whole_pixels() {
		let one = |c: u8| [c, c, c, 255];
		let even = Picture { width: 4, height: 2, pixels: [one(0), one(100), one(20), one(20), one(100), one(200), one(20), one(20)].concat() };
		assert_eq!(even.shrink(2).pixels, [one(50), one(20), one(150), one(20)].concat());
		// 3 个缩成 2 个：中间那个各占一半。
		let odd = Picture { width: 3, height: 1, pixels: [one(0), one(90), one(240)].concat() };
		assert_eq!(odd.shrink(2).pixels[..8], [one(30), one(190)].concat());
	}
}
