//! 文件预览的窗口，开在单独的进程里，关掉以后占的内存全部还回去。
//!
//! 主程序知道有哪些文件、能不能预览、在哪个分区里；这里只管显示。两边用标准输入输出说话，每行一条 JSON。
//! 规则与 WPF 版 `Views/FilePreviewWindow` 一致。

mod article;
pub mod borrow;
mod cells;
mod code;
mod grid;
mod letters;
mod list;
pub mod look;
mod media;
mod pane;
mod picture;
mod prose;
mod sheets;
mod side;
mod sizing;
mod stage;
mod stream;
mod window;

use std::io::{BufRead, BufReader, Write};

use serde::{Deserialize, Serialize};

use crate::metrics::log;
use crate::model::Rect;
use crate::preview::Kind;
use crate::text::{self, Language};
use crate::ui::window::Probe;
use look::Look;

/// 要预览的一个文件或者文件夹。
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Thing {
	pub path: String,
	/// 文件名，带扩展名。
	pub name: String,
	/// 图标下面显示的名称。
	pub title: String,
	pub folder: bool,
	pub size: u64,
	/// 修改时间，1970 年起的纳秒数，靠它知道文件变了没有。
	pub stamp: u64,
	/// 修改时间，按本地的写法。
	pub modified: String,
	/// 类型的名称。
	pub kind: String,
}

/// 在预览第几个、一共几个，从 0 数起。
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Show {
	pub thing: Thing,
	pub at: usize,
	pub total: usize,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Start {
	pub show: Show,
	pub look: Look,
	/// 文件夹里连隐藏的一起列。
	pub hidden: bool,
	pub english: bool,
	/// 来源所在屏幕的工作区和缩放比例。
	pub work: Rect,
	pub scale: f32,
	/// 原来在前台的窗口，收起以后还给它。
	pub back: isize,
	/// 什么时候按的空格，1970 年起的毫秒数，用来量打开要多久。
	pub pressed: f64,
	/// 自动检查：不出声、不动剪贴板。
	pub sandbox: bool,
	pub lend: Lend,
}

/// 系统自带的解码放不了的媒体，要不要借用电脑上装着的 DirectShow 解码器。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Lend {
	#[default]
	Auto,
	/// 自动检查平时不借，结果才不会随电脑上装了什么变。
	Never,
	/// 自动检查：当作系统的都放不了，一律去借，借来的怎么样见 [`borrow::Act`]。
	Always(borrow::Act),
	/// 自动检查：系统放不好的才借，和正式用一样，借来的换成替身。
	Needed(borrow::Act),
}

impl Lend {
	/// 借来的是真的还是替身。
	fn act(self) -> borrow::Act {
		if let Self::Always(act) | Self::Needed(act) = self { act } else { borrow::Act::Real }
	}
}

/// 主程序对预览说的。
#[derive(Clone, Debug, Serialize, Deserialize)]
pub enum Sent {
	/// 第一条。
	Start(Box<Start>),
	/// 换了一个文件，或者这个文件变了。
	Show(Show),
	Look(Look),
	/// 关掉，后一项是把前台还给原来的窗口。
	Close(bool),
	/// 自动检查：代替鼠标和键盘。
	Probe(Probe),
}

/// 预览对主程序说的。
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Said {
	/// 往前或者往后换一个。
	Go(i32),
	/// 用默认程序打开正在预览的这个。
	Open,
	/// 用默认程序打开正在预览的文件夹里的一个文件。
	OpenEntry(String),
	/// 已经收起来了。
	Gone,
	/// 自动检查的结果。
	Probed(String),
	/// 自动检查：本来要复制的文字。
	Copied(String),
}

/// 从 1970 年起的毫秒数，两个进程里一样。
pub fn moment() -> f64 {
	std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0.0, |d| d.as_secs_f64() * 1000.0)
}

/// 说给主程序听。它不在了就算了，窗口会自己关。
fn say(said: &Said) {
	let mut output = std::io::stdout().lock();
	let _ = writeln!(output, "{}", serde_json::to_string(said).expect("只有文字和数"));
	let _ = output.flush();
}

/// 各类文件用哪个图标。
pub fn symbol(kind: Kind) -> char {
	match kind {
		Kind::Folder => '\u{E8B7}',
		Kind::Archive => '\u{F012}',
		Kind::Image => '\u{EB9F}',
		Kind::Audio => '\u{E8D6}',
		Kind::Video => '\u{E714}',
		Kind::Pdf => '\u{EA90}',
		Kind::Spreadsheet => '\u{E80A}',
		Kind::Slides => '\u{E7F4}',
		Kind::Text | Kind::Document => '\u{E8A5}',
		Kind::Information => '\u{E946}',
	}
}

/// 子进程这一侧：开到收起为止。
pub fn serve() -> windows::core::Result<()> {
	let mut input = BufReader::new(std::io::stdin());
	let mut line = String::new();
	input.read_line(&mut line)?;
	let start = match serde_json::from_str(&line) {
		Ok(Sent::Start(start)) => *start,
		Ok(_) => return Ok(()),
		Err(error) => {
			log(format_args!("看不懂主程序的话：{error}"));
			return Ok(());
		}
	};
	text::set_language(if start.english { Language::English } else { Language::Chinese });
	window::open(start, move |poster| {
		std::thread::spawn(move || {
			for line in input.lines().map_while(Result::ok) {
				match serde_json::from_str::<Sent>(&line) {
					Ok(Sent::Probe(probe)) => poster.send(probe),
					Ok(sent) => poster.send(sent),
					Err(error) => log(format_args!("看不懂主程序的话：{error}")),
				}
			}
			poster.send(window::Gone);
		});
	})
}
