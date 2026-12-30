//! 内置的文件预览。窗口开在单独的进程里，读文件和解码又在它的一个子进程里：
//! 第三方解码器卡死、崩溃或者占很多内存，都只影响那个子进程。规则与 WPF 版 `Core/Preview` 一致。

pub mod decode;
pub mod inflate;
pub mod mp4;
mod office;
mod pdf;
mod picture;
mod slides;
mod tar;
pub mod worker;
mod xml;
pub mod zip;

use serde::{Deserialize, Serialize};

/// 解码出来的图片最长的边。
pub const LONGEST_EDGE: u32 = 2048;
/// 文字最多多少个字。
pub const MOST_TEXT: usize = 32_000;
/// 清单最多多少行。
pub const MOST_ROWS: usize = 200;
/// 清单里一个名称最长多少，按 UTF-16 算。
pub const LONGEST_NAME: usize = 512;
/// 连续阅读和页面目录每段最多多少页，很长的文档不会一次排完。
pub const SPAN: u32 = 1000;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Kind {
	/// 预览不了，只说明原因。
	#[default]
	Information,
	Text,
	Image,
	Pdf,
	Folder,
	Archive,
	Document,
	Spreadsheet,
	Slides,
	Audio,
	Video,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Status {
	#[default]
	Complete,
	/// 只有一部分。
	Partial,
	Unsupported,
	Unavailable,
	/// 不在本机的磁盘上，或者是链接、云端文件。
	NotLocal,
	TooLarge,
	Invalid,
	UnknownEncoding,
	Timeout,
	WorkerFailed,
	/// 要密码。
	Protected,
}

/// 请解码进程读什么。
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Ask {
	pub path: String,
	/// 文件夹里连隐藏的一起列。
	pub hidden: bool,
	/// 图片和页面最长的边要多少像素。
	pub edge: u32,
	pub page: u32,
	/// 连同这一段各页的大小一起给，见 [`SPAN`]。
	pub layout: bool,
	/// 不画页面，改成读文字：1 是这一页的文字和每个字的位置，更多是从这一页起最多这么多页的文字。
	pub words: u32,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Entry {
	pub name: String,
	pub folder: bool,
	pub size: Option<u64>,
}

/// 文档里的一张插图：在第几行，占合起来的大图里哪一块。
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Figure {
	pub line: usize,
	pub y: u32,
	pub width: u32,
	pub height: u32,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Reply {
	pub kind: Kind,
	pub status: Status,
	pub text: String,
	pub encoding: String,
	pub width: u32,
	pub height: u32,
	/// 原图多大。
	pub source: (u32, u32),
	pub pages: u32,
	pub sheets: Vec<String>,
	pub figures: Vec<Figure>,
	pub entries: Vec<Entry>,
	/// 文件的修改时间，再读同一个文件时用来核对有没有变。
	pub modified: u64,
	/// 这一段各页的宽和高，单位是 DIP。
	pub sizes: Vec<(f32, f32)>,
	/// 读文字时：给了几页，有没有每个字的位置。
	pub words: (u32, bool),
	/// 视频和声音要照顾的地方。
	pub mend: mp4::Mend,
	/// 跟在后面的字节有多少。
	pub bytes: usize,
	/// 像素，四字节一个，透明度已经乘进颜色。读文字时是 UTF-16 的文字，后面跟着每个字的左、上、右、下。
	#[serde(skip)]
	pub data: Vec<u8>,
}

impl Reply {
	pub fn info(status: Status) -> Self {
		Self { status, ..Default::default() }
	}

	fn entries(kind: Kind, entries: Vec<Entry>) -> Self {
		Self { kind, entries, ..Default::default() }
	}

	fn partly(self, partial: bool) -> Self {
		Self { status: if partial { Status::Partial } else { self.status }, ..self }
	}
}

/// 按扩展名估计是哪一类，用来定窗口多大、用哪种解码。内容对不对，解码时再核对。
pub fn kind_of(extension: &str) -> Kind {
	match extension {
		"lnk" | "url" | "exe" | "dll" | "sys" | "msi" | "com" | "scr" | "pif" | "iso" => Kind::Information,
		"mp4" | "m4v" | "mov" | "wmv" | "avi" | "mkv" | "webm" => Kind::Video,
		"mp3" | "wav" | "wma" | "m4a" | "flac" | "ogg" | "aac" => Kind::Audio,
		"jpg" | "jpeg" | "jpe" | "png" | "bmp" | "gif" | "tiff" | "tif" | "webp" | "heic" | "heif" | "avif" | "ico" => Kind::Image,
		"pdf" => Kind::Pdf,
		"7z" | "rar" | "tar" | "tgz" | "gz" | "bz2" | "xz" | "cbr" | "cb7" | "zip" | "jar" | "apk" | "cbz" => Kind::Archive,
		"docx" | "docm" | "odt" => Kind::Document,
		"xlsx" | "xlsm" | "ods" => Kind::Spreadsheet,
		"pptx" | "pptm" | "odp" => Kind::Slides,
		_ => Kind::Text,
	}
}

/// 小写的扩展名，不带点。
pub fn extension(path: &str) -> String {
	std::path::Path::new(path).extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default()
}
