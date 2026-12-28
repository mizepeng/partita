//! 用第三方的工具预览：QuickLook、PowerToys Peek、Seer、Pulse 和用户自己指定的程序。规则与 WPF 版 `Core/FilePreview.cs` 一致。
//!
//! 找工具、和它们说话都在后台线程里，启动程序交给子进程，主程序不用加载外壳。

pub mod extension;
pub mod find;
pub mod peek;
mod pipe;
mod pulse;
pub mod stand_in;

use std::io::Write;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

use windows::Win32::Foundation::ERROR_CANCELLED;
use windows::core::Result;

pub use find::{Tool, described, processes};

use crate::files::{Reporter, Update};
use crate::launch::{self, Program};
use crate::metrics::{log, now};
use crate::settings::PreviewProvider;

/// 找不到的工具，平时隔这么久才重新找一次，秒。
const AGAIN: f64 = 60.0;

/// 选的是哪个工具，自己指定程序的还有是哪个程序。
#[derive(Clone, Debug, PartialEq)]
pub struct Choice {
	pub tool: PreviewProvider,
	pub custom: Option<PathBuf>,
}

/// 用哪个工具看哪些文件。
#[derive(Clone, Debug, PartialEq)]
pub struct Task {
	pub choice: Choice,
	/// 工具装在哪里。
	pub program: Option<PathBuf>,
	/// 给自己指定的程序的参数。
	pub arguments: String,
	pub files: Vec<PathBuf>,
}

/// 后台查到的。
#[derive(Debug)]
pub enum Heard {
	/// 现在能不能用。
	Usable(Choice, bool),
	/// 第几次问的，要用的工具在不在。
	Found(u64, Option<Tool>),
}

/// 和这几个工具打交道的一头。
pub struct Tools {
	reporter: Reporter,
	shared: Arc<Shared>,
}

#[derive(Default)]
struct Shared {
	/// 上次找的是哪个工具，在哪里，什么时候找的。
	known: Mutex<Option<(PreviewProvider, Option<PathBuf>, f64)>>,
	peek: OnceLock<Sender<peek::Request>>,
	pulse: OnceLock<Sender<PathBuf>>,
}

impl Tools {
	pub fn new(reporter: Reporter) -> Self {
		Self { reporter, shared: Arc::default() }
	}

	/// 看它能不能用，查好了告诉界面。
	pub fn check(&self, choice: Choice) {
		let (reporter, shared) = (self.reporter.clone(), self.shared.clone());
		std::thread::spawn(move || {
			let usable = match choice.tool {
				PreviewProvider::None => false,
				PreviewProvider::BuiltIn => true,
				PreviewProvider::Custom => choice.custom.as_ref().is_some_and(|p| p.is_file()),
				tool => shared.find(tool, false).is_some(),
			};
			let _ = reporter.send(Update::Tools(Heard::Usable(choice, usable)));
		});
	}

	/// 按了空格，看要用的工具在不在。
	pub fn find(&self, number: u64, tool: PreviewProvider) {
		let (reporter, shared) = (self.reporter.clone(), self.shared.clone());
		std::thread::spawn(move || reporter.send(Update::Tools(Heard::Found(number, shared.find(tool, true)))));
	}

	/// 交给它。文件可能在网络上，也在后台看还在不在。
	pub fn show(&self, task: Task) {
		let shared = self.shared.clone();
		std::thread::spawn(move || shared.show(&task));
	}
}

impl Shared {
	/// 能用的工具，不能用的没有。上次找到的地方还在就不用再找，`again` 是没找到的马上重新找一遍。
	fn find(&self, tool: PreviewProvider, again: bool) -> Option<Tool> {
		if tool == PreviewProvider::Pulse {
			// 只发给已经连上的插件，不用管程序装在哪里。
			return Some(find::look(tool, None)).filter(|t| t.ready);
		}
		let known = self.known.lock().expect("持有锁时不会出错").clone().filter(|k| k.0 == tool);
		let program = match known {
			Some((_, Some(program), _)) if program.is_file() => Some(program),
			Some((_, None, at)) if !again && now() - at < AGAIN => None,
			_ => {
				let program = find::locate(tool);
				*self.known.lock().expect("持有锁时不会出错") = Some((tool, program.clone(), now()));
				program
			}
		};
		Some(find::look(tool, program)).filter(|t| t.installed)
	}

	fn show(&self, task: &Task) {
		let files = present(&task.files);
		let Some(first) = files.first().cloned() else {
			return log("要预览的文件都已经不在了");
		};
		let start = |program: &Path, arguments: String| {
			let folder = folder_of(&first, program);
			if let Err(error) = start_program(&Program { path: program.to_owned(), arguments, folder, alone: true })
				&& error.code() != ERROR_CANCELLED.to_hresult()
			{
				log(format_args!("启动预览工具失败：{error}"));
			}
		};
		match (task.choice.tool, &task.program, &task.choice.custom) {
			(PreviewProvider::None | PreviewProvider::BuiltIn, ..) => {}
			(PreviewProvider::Pulse, ..) => _ = self.pulse.get_or_init(pulse::start).send(first),
			(PreviewProvider::QuickLook, ..) => quick_look(&first),
			(PreviewProvider::PowerToysPeek, Some(program), _) => _ = self.peek.get_or_init(peek::start).send(peek::Request::new(program.clone(), files)),
			(PreviewProvider::Seer, Some(program), _) => start(program, quoted(&first.to_string_lossy())),
			(PreviewProvider::Custom, _, Some(program)) if program.is_file() => start(program, filled(&task.arguments, &first.to_string_lossy())),
			(PreviewProvider::PowerToysPeek | PreviewProvider::Seer | PreviewProvider::Custom, ..) => log("预览工具的程序已经不在了"),
		}
	}
}

/// 还在的文件，去掉重复的。
fn present(files: &[PathBuf]) -> Vec<PathBuf> {
	let mut seen = std::collections::HashSet::new();
	files.iter().filter(|f| f.exists() && seen.insert(crate::text::fold(&f.to_string_lossy()))).cloned().collect()
}

/// 启动时停在哪个文件夹：文件所在的，没有的话是程序所在的。
fn folder_of(file: &Path, program: &Path) -> PathBuf {
	file.parent().or_else(|| program.parent()).unwrap_or(Path::new("")).to_owned()
}

/// 由资源管理器启动，程序不继承本进程的权限和环境。自动检查时在隔离桌面上直接启动。
fn start_program(program: &Program) -> Result<()> {
	if stand_in::folder().is_some() {
		Command::new(&program.path).raw_arg(&program.arguments).current_dir(&program.folder).spawn()?;
		return Ok(());
	}
	launch::start(program)
}

/// 括在引号里的参数，按 `CommandLineToArgvW` 的规则。
fn quoted(argument: &str) -> String {
	crate::autostart::enclosed(argument)
}

/// 用户写的参数里的 `{path}` 换成带引号的路径，它外面已经写了引号的不重复加。没写 `{path}` 就接在最后。
fn filled(template: &str, path: &str) -> String {
	const MARK: &str = "{path}";
	let quoted = quoted(path);
	if template.trim().is_empty() {
		return quoted;
	}
	let lower = template.to_ascii_lowercase();
	let (mut result, mut at) = (String::new(), 0);
	while let Some(found) = lower[at..].find(MARK).map(|i| i + at) {
		let end = found + MARK.len();
		let wrapped = template[at..found].ends_with('"') && template[end..].starts_with('"');
		result.push_str(&template[at..found - usize::from(wrapped)]);
		result.push_str(&quoted);
		at = end + usize::from(wrapped);
	}
	if at == 0 {
		return format!("{template} {quoted}");
	}
	result + &template[at..]
}

/// QuickLook 收消息的管道，每个用户一个。
fn quick_look_pipe() -> Result<String> {
	let user = crate::autostart::user()?;
	Ok(if stand_in::folder().is_some() { format!("Partita.StandIn.{user}.{}", stand_in::mark()) } else { format!("QuickLook.App.Pipe.{user}") })
}

/// 让 QuickLook 打开或者收起这个文件。它没在运行就先启动。
fn quick_look(file: &Path) {
	if tell_quick_look(file).is_ok() {
		return;
	}
	let tool = find::look(PreviewProvider::QuickLook, find::locate(PreviewProvider::QuickLook));
	if let Some(program) = tool.program.filter(|_| !tool.running) {
		let folder = program.parent().unwrap_or(Path::new("")).to_owned();
		if let Err(error) = start_program(&Program { path: program, arguments: String::new(), folder, alone: true }) {
			return log(format_args!("启动 QuickLook 失败：{error}"));
		}
		for _ in 0..10 {
			std::thread::sleep(Duration::from_millis(150));
			if tell_quick_look(file).is_ok() {
				return;
			}
		}
	}
	log("连不上 QuickLook，它可能没有启动。从微软商店装的版本受沙盒限制，收不到别的程序的消息");
}

fn tell_quick_look(file: &Path) -> Result<()> {
	let mut pipe = pipe::connect(&quick_look_pipe()?, Duration::from_millis(250), false)?;
	Ok(pipe.write_all(format!("QuickLook.App.PipeMessages.Toggle|{}\r\n", file.display()).as_bytes())?)
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn the_path_is_filled_into_the_arguments() {
		let path = "D:\\资料 二\\甲.pdf";
		for (template, wanted) in [
			("", "\"D:\\资料 二\\甲.pdf\""),
			("  ", "\"D:\\资料 二\\甲.pdf\""),
			("\"{path}\"", "\"D:\\资料 二\\甲.pdf\""),
			("--view {PATH} --top", "--view \"D:\\资料 二\\甲.pdf\" --top"),
			("/f:\"{Path}\" {path}", "/f:\"D:\\资料 二\\甲.pdf\" \"D:\\资料 二\\甲.pdf\""),
			("--view", "--view \"D:\\资料 二\\甲.pdf\""),
		] {
			assert_eq!(filled(template, path), wanted, "{template}");
		}
		// 路径里正好也有这几个字，不再换一遍。
		assert_eq!(filled("{path}", "D:\\{path}.txt"), "\"D:\\{path}.txt\"");
	}

	#[test]
	fn arguments_are_always_quoted() {
		assert_eq!(quoted("D:\\甲.txt"), "\"D:\\甲.txt\"");
		assert_eq!(quoted("D:\\"), "\"D:\\\\\"");
		assert_eq!(quoted("a\"b"), "\"a\\\"b\"");
	}

	#[test]
	fn missing_and_repeated_files_are_left_out() {
		let own = std::env::current_exe().unwrap();
		let other: PathBuf = own.to_string_lossy().to_uppercase().into();
		assert_eq!(present(&[own.with_extension("没有"), own.clone(), other]), [own]);
	}

	#[test]
	fn a_file_starts_in_its_folder() {
		let program = Path::new("C:\\工具\\Seer.exe");
		assert_eq!(folder_of(Path::new("D:\\资料\\甲.txt"), program), Path::new("D:\\资料"));
		assert_eq!(folder_of(Path::new("D:\\"), program), Path::new("C:\\工具"));
	}
}
