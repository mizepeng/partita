//! 把一个文件读成能显示的内容。只在解码进程里用，规则与 WPF 版 `PreviewDecoder.cs` 一致。

use std::ffi::c_void;
use std::fs::{File, Metadata, OpenOptions};
use std::io::{Error, ErrorKind, Read, Seek, SeekFrom};
use std::os::windows::fs::{FileTypeExt, MetadataExt, OpenOptionsExt};
use std::os::windows::process::CommandExt;
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::Once;
use std::time::{Duration, Instant};

use windows::Win32::Foundation::ERROR_WRONG_PASSWORD;
use windows::Win32::Globalization::{MB_ERR_INVALID_CHARS, MultiByteToWideChar};
use windows::Win32::System::LibraryLoader::{LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW};
use windows::Win32::System::Threading::CREATE_NO_WINDOW;
use windows::core::w;

use super::office::Package;
use super::{Ask, Entry, Kind, LONGEST_NAME, MOST_ROWS, MOST_TEXT, Reply, Status, inflate, kind_of, mp4, pdf, picture, tar};

/// 离线、重解析点、设备，和打开就要从云端取回来的。
const UNSAFE: u32 = 0x1000 | 0x400 | 0x40 | 0x40000 | 0x400000;
const HIDDEN: u32 = 2 | 4;
/// 图片和 PDF 最大多少。
const LARGEST: u64 = 64 << 20;
/// 清单里全部名称加起来最多多少个字。
const LISTING: usize = 28_500;

/// 读一个文件或者文件夹。哪里不对都只说明原因，不会出错退出。
pub fn read(ask: &Ask) -> Reply {
	attempt(ask).unwrap_or_else(|error| {
		Reply::info(match error.kind() {
			ErrorKind::NotFound | ErrorKind::PermissionDenied | ErrorKind::ResourceBusy => Status::Unavailable,
			_ if error.raw_os_error() == Some(ERROR_WRONG_PASSWORD.to_hresult().0) => Status::Protected,
			_ => Status::Invalid,
		})
	})
}

fn attempt(ask: &Ask) -> std::io::Result<Reply> {
	let Some(folder) = local(&ask.path)? else {
		return Ok(Reply::info(Status::NotLocal));
	};
	if folder {
		return list(ask);
	}
	// 只打开普通的磁盘文件，不跟着链接走，也不把离线的取回来。
	const OPEN_REPARSE_POINT: u32 = 0x0020_0000;
	const OPEN_NO_RECALL: u32 = 0x0010_0000;
	let mut file = OpenOptions::new().read(true).custom_flags(OPEN_REPARSE_POINT | OPEN_NO_RECALL).open(&ask.path)?;
	let before = file.metadata()?;
	if before.file_attributes() & UNSAFE != 0 {
		return Ok(Reply::info(Status::NotLocal));
	}
	let version = |m: &Metadata| (m.len(), m.last_write_time());
	let reply = content(&mut file, before.len(), ask)?;
	// 边读边变的不能要。
	if version(&file.metadata()?) != version(&before) {
		return Ok(Reply::info(Status::Unavailable));
	}
	Ok(Reply { modified: before.last_write_time(), ..reply })
}

/// 是不是本机磁盘上的，是的话是不是文件夹。一级一级地看，哪一级都不能是链接。
fn local(path: &str) -> std::io::Result<Option<bool>> {
	if !crate::guard::local(path) {
		return Ok(None);
	}
	let mut folder = false;
	for end in path.match_indices('\\').map(|(at, _)| at).skip(1).chain([path.len()]) {
		let kind = std::fs::symlink_metadata(&path[..end])?;
		if kind.file_attributes() & UNSAFE != 0 {
			return Ok(None);
		}
		folder = kind.is_dir();
	}
	Ok(Some(folder))
}

/// 列一层，最多扫 1000 个、扫 0.3 秒。
fn list(ask: &Ask) -> std::io::Result<Reply> {
	let start = Instant::now();
	let (mut rows, mut left, mut partial) = (Vec::new(), LISTING, false);
	for (count, entry) in std::fs::read_dir(&ask.path)?.enumerate() {
		if start.elapsed() >= Duration::from_millis(300) || count >= 1000 || rows.len() == MOST_ROWS {
			partial = true;
			break;
		}
		let entry = entry?;
		let facts = entry.metadata()?;
		if !ask.hidden && facts.file_attributes() & HIDDEN != 0 {
			continue;
		}
		let name = entry.file_name().to_string_lossy().into_owned();
		let Some(rest) = left.checked_sub(name.encode_utf16().count()) else {
			partial = true;
			break;
		};
		left = rest;
		let folder = facts.is_dir() || facts.file_type().is_symlink_dir();
		rows.push(Entry { name, folder, size: (!folder).then_some(facts.len()) });
	}
	rows.sort_by(|a, b| b.folder.cmp(&a.folder).then_with(|| crate::files::compare_names(&a.name, &b.name)));
	Ok(Reply::entries(Kind::Folder, rows).partly(partial))
}

fn content(file: &mut File, length: u64, ask: &Ask) -> std::io::Result<Reply> {
	let extension = super::extension(&ask.path);
	let kind = kind_of(&extension);
	let heavy = matches!(kind, Kind::Image | Kind::Pdf) && extension != "ico";
	if heavy && length > LARGEST {
		return Ok(Reply::info(Status::TooLarge));
	}
	match kind {
		Kind::Information | Kind::Folder => Ok(Reply::info(Status::Unsupported)),
		Kind::Video | Kind::Audio => media(file, length, &extension, kind),
		Kind::Image if extension == "ico" => picture::icon(file, length),
		Kind::Image => picture::image(file, length, ask.edge),
		Kind::Pdf if ask.words > 0 => pdf::answer(file, ask),
		Kind::Pdf => picture::page(file, length, ask),
		Kind::Archive if !matches!(extension.as_str(), "zip" | "jar" | "apk" | "cbz") => system_list(file, length, &extension),
		Kind::Archive | Kind::Document | Kind::Spreadsheet | Kind::Slides => Package::read(file, length, &extension, ask),
		Kind::Text => plain(file, length, &extension),
	}
}

/// 媒体只核对开头，不解码。MP4 另外看看声音的标记系统认不认。
fn media(file: &mut File, length: u64, extension: &str, kind: Kind) -> std::io::Result<Reply> {
	let mut head = [0; 16];
	file.read_exact(&mut head)?;
	let valid = match extension {
		"m4a" | "mp4" | "m4v" | "mov" => head[4..].starts_with(b"ftyp"),
		"avi" | "wav" => head.starts_with(b"RIFF") && (head[8..].starts_with(b"WAVE") || head[8..].starts_with(b"AVI ")),
		"mp3" | "aac" => head.starts_with(b"ID3") || head[0] == 0xFF && head[1] & 0xE0 == 0xE0,
		"flac" => head.starts_with(b"fLaC"),
		"ogg" => head.starts_with(b"OggS"),
		"webm" | "mkv" => head.starts_with(&[0x1A, 0x45, 0xDF, 0xA3]),
		_ => head.starts_with(&[0x30, 0x26, 0xB2, 0x75]),
	};
	if !valid {
		return Ok(Reply::info(Status::Invalid));
	}
	let mend = if matches!(extension, "m4a" | "mp4" | "m4v" | "mov") { mp4::read(file, length) } else { mp4::Mend::default() };
	Ok(Reply { kind, mend, ..Default::default() })
}

/// 这些扩展名肯定是文字，读不通时按旧的中文编码再试。
const KNOWN: &str = " txt csv tsv md markdown mdown log ini srt json xml htm html css svg js jsx ts tsx vue cs c h cpp java py rs go sh ps1 bat cmd sql conf toml yaml yml xaml rb php lua tex vtt ";

fn plain(file: &mut File, length: u64, extension: &str) -> std::io::Result<Reply> {
	let known = !extension.is_empty() && KNOWN.contains(&format!(" {extension} "));
	let count = length.min(65_536) as usize;
	if count == 0 && !known && !extension.is_empty() {
		return Ok(Reply::info(Status::Unsupported));
	}
	let mut bytes = vec![0; count];
	file.read_exact(&mut bytes)?;
	Ok(decipher(&bytes, length > count as u64, known))
}

/// 认出编码再读。`cut` 是后面还有，末尾可能只有半个字。
fn decipher(bytes: &[u8], cut: bool, known: bool) -> Reply {
	let (text, encoding) = match bytes {
		[0xEF, 0xBB, 0xBF, rest @ ..] => (utf8(rest, cut), "utf-8"),
		[0xFF, 0xFE, rest @ ..] => (utf16(rest, cut, u16::from_le_bytes), "utf-16"),
		[0xFE, 0xFF, rest @ ..] => (utf16(rest, cut, u16::from_be_bytes), "utf-16BE"),
		_ if bytes.contains(&0) => return Reply::info(Status::Unsupported),
		_ => match utf8(bytes, cut) {
			None if known => ((0..=if cut { 3 } else { 0 }).find_map(|less| gb18030(&bytes[..bytes.len() - less])), "gb18030"),
			None => return Reply::info(Status::Unsupported),
			text => (text, "utf-8"),
		},
	};
	match text {
		None => Reply::info(if known { Status::UnknownEncoding } else { Status::Unsupported }),
		Some(text) if text.chars().any(|c| c.is_control() && !matches!(c, '\r' | '\n' | '\t' | '\u{C}')) => Reply::info(Status::Unsupported),
		Some(text) => Reply { encoding: encoding.to_owned(), ..words(Kind::Text, &text, cut) },
	}
}

fn utf8(bytes: &[u8], cut: bool) -> Option<String> {
	match std::str::from_utf8(bytes) {
		Ok(text) => Some(text.to_owned()),
		Err(error) if cut && error.error_len().is_none() => Some(String::from_utf8_lossy(&bytes[..error.valid_up_to()]).into_owned()),
		Err(_) => None,
	}
}

fn utf16(bytes: &[u8], cut: bool, join: fn([u8; 2]) -> u16) -> Option<String> {
	let (pairs, rest) = bytes.as_chunks();
	let mut units: Vec<u16> = pairs.iter().map(|&p| join(p)).collect();
	if cut && units.last().is_some_and(|u| (0xD800..0xDC00).contains(u)) {
		units.pop();
	}
	String::from_utf16(&units).ok().filter(|_| cut || rest.is_empty())
}

/// GB18030 的代码页。用它转换以前先调用 [`ready_gb18030`]。
pub const GB18030: u32 = 54_936;

/// 把系统的 GB18030 转换表加载好。
///
/// 转换表在单独的 DLL 里，系统到第一次转换时才加载，而且是占着代码页的锁去加载的。这时别的线程正好在加载 DLL，
/// 初始化里又要查代码页（显卡驱动就会），两边互相等，整个程序就卡死了。先加载好，转换时就不用占着锁等。
pub fn ready_gb18030() {
	static READY: Once = Once::new();
	// 加载不了时转换自己会失败。一直不释放，用到程序退出。
	READY.call_once(|| _ = unsafe { LoadLibraryExW(w!("C_G18030.dll"), None, LOAD_LIBRARY_SEARCH_SYSTEM32) });
}

/// 按 GB18030 读，读不通时为空。
pub fn gb18030(bytes: &[u8]) -> Option<String> {
	if bytes.is_empty() {
		return Some(String::new());
	}
	ready_gb18030();
	unsafe {
		let length = MultiByteToWideChar(GB18030, MB_ERR_INVALID_CHARS, bytes, None);
		let mut units = vec![0; length.max(0) as usize];
		let written = MultiByteToWideChar(GB18030, MB_ERR_INVALID_CHARS, bytes, Some(&mut units));
		(length > 0 && written == length).then(|| String::from_utf16(&units).ok())?
	}
}

/// 一行最多 4096 个字，全部最多 [`MOST_TEXT`] 个。
pub fn words(kind: Kind, source: &str, mut partial: bool) -> Reply {
	let mut out = String::new();
	let mut left = MOST_TEXT;
	let mut lines = source.replace("\r\n", "\n").replace('\r', "\n");
	if lines.ends_with('\n') {
		lines.pop();
	}
	for line in lines.split('\n').take(if source.is_empty() { 0 } else { usize::MAX }) {
		if left <= 1 {
			partial = true;
			break;
		}
		let most = 4096.min(left - 1);
		let end = line.char_indices().nth(most).map_or(line.len(), |(at, _)| at);
		partial |= end < line.len();
		left -= line[..end].chars().count() + 1;
		out.push_str(&line[..end]);
		out.push('\n');
	}
	Reply { kind, text: out, ..Default::default() }.partly(partial)
}

/// 其他压缩包。普通的 TAR 自己读，别的让系统自带的工具列出来。
fn system_list(file: &mut File, length: u64, extension: &str) -> std::io::Result<Reply> {
	let deadline = Instant::now() + Duration::from_secs(2);
	let expired = || Instant::now() >= deadline;
	let own = match extension {
		"tar" => tar::list(&mut *file, length, expired),
		// 压缩过的先解开开头的 1 MB，装不下的不算完整。
		"tgz" | "gz" if length <= 1 << 20 => {
			let mut packed = Vec::new();
			file.read_to_end(&mut packed)?;
			let (data, result) = inflate::gunzip(&packed, 1 << 20);
			result.ok().and_then(|()| tar::list(std::io::Cursor::new(&data), data.len() as u64, expired))
		}
		_ => None,
	};
	if let Some(reply) = own {
		return Ok(reply);
	}
	let tool = Path::new(&std::env::var_os("SystemRoot").unwrap_or_default()).join("System32").join("tar.exe");
	if !tool.is_file() {
		return Ok(Reply::info(Status::Unsupported));
	}
	// 路径当参数传，转成本地代码页时可能丢字，所以把已经核对过的文件直接当作它的标准输入。
	file.seek(SeekFrom::Start(0))?;
	let mut child = Command::new(&tool)
		.args(["-tf", "-"])
		.env_remove("TAR_OPTIONS")
		.current_dir(tool.parent().unwrap_or(&tool))
		.stdin(Stdio::from(file.try_clone()?))
		.stdout(Stdio::piped())
		.stderr(Stdio::null())
		.creation_flags(CREATE_NO_WINDOW.0)
		.spawn()?;
	let output = child.stdout.take().expect("已要求建管道");
	let reader = std::thread::spawn(move || {
		let mut data = Vec::new();
		// 一个字最多三个字节，多读一个就知道后面还有。
		let _ = output.take(28_000 * 3 + 1).read_to_end(&mut data);
		data
	});
	while !reader.is_finished() && !expired() {
		std::thread::sleep(Duration::from_millis(5));
	}
	let late = !reader.is_finished();
	let more = !late && child.try_wait()?.is_none() && {
		std::thread::sleep(Duration::from_millis(50));
		child.try_wait()?.is_none()
	};
	if late || more {
		let _ = child.kill();
	}
	let status = child.wait()?;
	if late {
		return Ok(Reply::info(Status::Timeout));
	}
	let data = reader.join().map_err(|_| Error::from(ErrorKind::Other))?;
	Ok(listing(&data, more || data.len() > 28_000 * 3, !more && !status.success()))
}

/// 系统工具列出来的，一行一个。它可能跳过写不出来的名称继续列，所以出错时已经列好的整行照样留着。
fn listing(data: &[u8], cut: bool, failed: bool) -> Reply {
	let mut partial = cut || failed;
	let end = if partial { data.iter().rposition(|&b| b == b'\n').map_or(0, |at| at + 1) } else { data.len() };
	let text = std::str::from_utf8(&data[..end]).map(str::to_owned).ok().or_else(|| local_text(&data[..end])).unwrap_or_default();
	let mut entries = Vec::new();
	for name in text.lines() {
		if entries.len() == MOST_ROWS {
			partial = true;
			break;
		}
		if name.is_empty() || name.encode_utf16().count() > LONGEST_NAME {
			partial = true;
			continue;
		}
		entries.push(Entry { name: name.to_owned(), folder: name.ends_with('/'), size: None });
	}
	if failed && entries.is_empty() {
		return Reply::info(Status::Invalid);
	}
	Reply::entries(Kind::Archive, entries).partly(partial)
}

/// 系统工具按控制台的代码页输出。
fn local_text(bytes: &[u8]) -> Option<String> {
	use windows::Win32::Globalization::{GetOEMCP, MULTI_BYTE_TO_WIDE_CHAR_FLAGS};
	if bytes.is_empty() {
		return Some(String::new());
	}
	unsafe {
		let page = GetOEMCP();
		let mut units = vec![0; MultiByteToWideChar(page, MULTI_BYTE_TO_WIDE_CHAR_FLAGS(0), bytes, None).max(0) as usize];
		MultiByteToWideChar(page, MULTI_BYTE_TO_WIDE_CHAR_FLAGS(0), bytes, Some(&mut units));
		Some(String::from_utf16_lossy(&units))
	}
}

/// 文件的句柄，给系统的解码器按位置读。
pub fn handle(file: &File) -> windows::Win32::Foundation::HANDLE {
	use std::os::windows::io::AsRawHandle;
	windows::Win32::Foundation::HANDLE(file.as_raw_handle().cast::<c_void>())
}

#[cfg(test)]
mod tests {
	use std::sync::atomic::{AtomicBool, Ordering};

	use windows::Win32::Foundation::{LPARAM, NTSTATUS};
	use windows::Win32::Globalization::{EnumSystemLocalesEx, LOCALE_ALL};
	use windows::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress};
	use windows::Win32::System::Threading::{GetCurrentProcess, TerminateProcess};
	use windows::core::{BOOL, PCWSTR, s};

	use super::*;

	#[test]
	fn text_is_read_in_the_usual_encodings() {
		let read = |bytes: &[u8]| {
			let reply = decipher(bytes, false, true);
			(reply.status, reply.text, reply.encoding)
		};
		assert_eq!(read("你好".as_bytes()), (Status::Complete, "你好\n".to_owned(), "utf-8".to_owned()));
		assert_eq!(read(&[0xFF, 0xFE, 0x60, 0x4F]), (Status::Complete, "你\n".to_owned(), "utf-16".to_owned()));
		assert_eq!(read(&[0xFE, 0xFF, 0x4F, 0x60]), (Status::Complete, "你\n".to_owned(), "utf-16BE".to_owned()));
		assert_eq!(read(&[0xC4, 0xE3, 0xBA, 0xC3]), (Status::Complete, "你好\n".to_owned(), "gb18030".to_owned()));
		assert_eq!(read(&[0xFF, 0xFF]).0, Status::UnknownEncoding);
		assert_eq!(read(&[b'a', 0, b'b']).0, Status::Unsupported);
		assert_eq!(read(&[b'a', 1, b'b']).0, Status::Unsupported);
		assert_eq!(decipher(&[0xC4, 0xE3], false, false).status, Status::Unsupported);
	}

	#[test]
	fn half_a_character_at_the_cut_is_dropped() {
		let whole = "你好".as_bytes();
		let reply = decipher(&whole[..5], true, true);
		assert_eq!((reply.status, reply.text.as_str(), reply.encoding.as_str()), (Status::Partial, "你\n", "utf-8"));
		assert_eq!(decipher(&whole[..5], false, true).status, Status::UnknownEncoding);
		let reply = decipher(&[0xC4, 0xE3, 0xBA], true, true);
		assert_eq!((reply.text.as_str(), reply.encoding.as_str()), ("你\n", "gb18030"));
		assert_eq!(decipher(&[0xFF, 0xFE, 0x60, 0x4F, 0x3D, 0xD8], true, true).text, "你\n");
	}

	/// 别的线程正在加载 DLL、初始化里又要查代码页时，第一次按 GB18030 读也不会互相等住。
	///
	/// 一个进程里只有第一次才会这样，别的测试可能已经读过，所以另开一个进程。
	#[test]
	fn a_loading_library_does_not_hang_gb18030() {
		let run = Command::new(std::env::current_exe().unwrap())
			.args(["--ignored", "--exact", "preview::decode::tests::gb18030_while_a_library_loads"])
			.creation_flags(CREATE_NO_WINDOW.0)
			.output()
			.unwrap();
		let said = String::from_utf8_lossy(&run.stdout);
		assert!(run.status.success() && said.contains("1 passed"), "{}：{said}{}", run.status, String::from_utf8_lossy(&run.stderr));
	}

	/// 有一个 DLL 正加载到一半。
	static LOADING: AtomicBool = AtomicBool::new(false);

	/// 系统每加载一个 DLL 就叫一次，这时它还没有加载完。
	unsafe extern "system" fn halfway(_reason: u32, _data: *const c_void, _context: *const c_void) {
		unsafe extern "system" fn every(_name: PCWSTR, _flags: u32, _context: LPARAM) -> BOOL {
			true.into()
		}
		// 转换表自己也会加载到这里，只管第一个。
		if !LOADING.swap(true, Ordering::SeqCst) {
			// 等另一个线程转换到一半。
			std::thread::sleep(Duration::from_millis(300));
			// 显卡驱动在初始化里查的就是这个。
			let _ = unsafe { EnumSystemLocalesEx(Some(every), LOCALE_ALL, LPARAM(0), None) };
		}
	}

	#[test]
	#[ignore = "由 a_loading_library_does_not_hang_gb18030 在单独的进程里运行"]
	fn gb18030_while_a_library_loads() {
		type Notified = unsafe extern "system" fn(u32, *const c_void, *const c_void);
		type Register = unsafe extern "system" fn(u32, Notified, *const c_void, *mut *mut c_void) -> NTSTATUS;
		let (say, done) = std::sync::mpsc::channel();
		std::thread::spawn(move || {
			let register = unsafe { GetProcAddress(GetModuleHandleW(w!("ntdll.dll")).unwrap(), s!("LdrRegisterDllNotification")) }.unwrap();
			let register: Register = unsafe { std::mem::transmute(register) };
			let mut cookie = std::ptr::null_mut();
			unsafe { register(0, halfway, std::ptr::null(), &mut cookie) }.ok().unwrap();
			// 哪一个都行，只要还没有加载过。
			let loader = std::thread::spawn(|| unsafe { LoadLibraryExW(w!("C_IS2022.dll"), None, LOAD_LIBRARY_SEARCH_SYSTEM32) }.is_ok());
			while !LOADING.load(Ordering::SeqCst) {
				std::thread::yield_now();
			}
			let read = gb18030(&[0xC4, 0xE3]);
			say.send((read, loader.join().unwrap())).unwrap();
		});
		let Ok(found) = done.recv_timeout(Duration::from_secs(60)) else {
			// 互相等住以后正常退出也会卡住。
			let _ = unsafe { TerminateProcess(GetCurrentProcess(), 3) };
			unreachable!();
		};
		assert_eq!(found, (Some("你".to_owned()), true));
	}

	#[test]
	fn long_text_is_cut() {
		assert_eq!(words(Kind::Text, "", false), Reply { kind: Kind::Text, ..Default::default() });
		assert_eq!(words(Kind::Text, "甲\r\n乙\r丙\n", false).text, "甲\n乙\n丙\n");
		let reply = words(Kind::Text, &"字".repeat(5000), false);
		assert_eq!((reply.status, reply.text.chars().count()), (Status::Partial, 4097));
		let reply = words(Kind::Text, &"字\n".repeat(20_000), false);
		assert_eq!((reply.status, reply.text.chars().count()), (Status::Partial, MOST_TEXT));
	}

	#[test]
	fn a_listing_keeps_whole_lines() {
		let reply = listing("资料/\n资料/甲.txt\n半".as_bytes(), true, false);
		assert_eq!((reply.status, reply.entries.len(), reply.entries[0].folder), (Status::Partial, 2, true));
		assert_eq!(listing("资料/\n甲".as_bytes(), false, false).entries.len(), 2);
		assert_eq!(listing(b"", false, true).status, Status::Invalid);
	}
}
