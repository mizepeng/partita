//! 空格预览用第三方工具时：先在后台看它在不在，回来时没有切走、选中的也没变，才把文件交给它。
//! 规则与 WPF 版 `Services/PreviewController.cs`、`Core/FilePreview.cs` 一致。

use windows::Win32::UI::Input::KeyboardAndMouse::{KEYEVENTF_KEYUP, VK_NONAME, keybd_event};
use windows::Win32::UI::WindowsAndMessaging::{ASFW_ANY, AllowSetForegroundWindow};

use super::preview::Origin;
use super::*;
use crate::hook::SPACE;
use crate::settings::PreviewProvider;
use crate::tools::find::{bare, process_name};
use crate::tools::{Choice, Heard, Task, stand_in};

/// 找工具最多等这么久，秒。再晚就不打开了，免得用户早已在做别的。
const PATIENCE: f64 = 1.5;

/// 按了空格，正在看工具在不在。
pub(super) struct Seeking {
	number: u64,
	choice: Choice,
	origin: Origin,
	/// 选中的，第一个是键盘正停着的。
	files: Vec<PathBuf>,
	front: HWND,
	due: f64,
}

/// 现在的工具能不能用。
#[derive(Default)]
pub(super) struct Readiness {
	/// 查过的是哪个，还没查过就没有。
	pub choice: Option<Choice>,
	pub usable: bool,
}

impl App {
	/// 设置里选的工具，关着的和没有接管桌面时没有。
	fn choice(&self) -> Option<Choice> {
		let settings = &self.desk.as_ref()?.settings;
		let tool = settings.preview();
		let custom = || settings.custom_preview_path.as_deref().map(bare).filter(|p| !p.is_empty()).map(PathBuf::from);
		(tool != PreviewProvider::None).then(|| Choice { tool, custom: (tool == PreviewProvider::Custom).then(custom).flatten() })
	}

	/// 和工具打交道的一头，用到时才有。隔离桌面上只和替身打交道，没有替身就什么也不做。
	fn tools(&mut self) -> Option<&Tools> {
		if self.isolated && stand_in::folder().is_none() {
			return None;
		}
		let reporter = &self.watcher.as_ref()?.reporter;
		Some(self.tools.get_or_insert_with(|| Tools::new(reporter.clone())))
	}

	/// 重新看一下现在的工具能不能用。桌面到前台、换了工具、或者空格没有接下来时用。
	pub(super) fn check_tool(&mut self) {
		if let Some(choice) = self.choice().filter(|c| c.tool != PreviewProvider::BuiltIn)
			&& let Some(tools) = self.tools()
		{
			tools.check(choice);
		}
	}

	/// 钩子要不要接下空格，跟着设置和选中的变。返回等工具回话等到什么时候。
	pub(super) fn tend_tools(&mut self) -> Option<f64> {
		let choice = self.choice();
		if choice != self.readiness.choice {
			self.readiness = Readiness { usable: choice.as_ref().is_some_and(|c| c.tool == PreviewProvider::BuiltIn), choice };
			self.check_tool();
		}
		SPACE.store(self.readiness.usable && self.peeking.is_none() && self.has_previewable(), Ordering::Relaxed);
		if self.seeking.as_ref().is_some_and(|a| now() >= a.due) {
			log("预览工具迟迟没有查到，这次不打开了");
			self.seeking = None;
		}
		self.seeking.as_ref().map(|a| a.due)
	}

	/// 选中了能预览的。
	fn has_previewable(&self) -> bool {
		self.places().into_iter().any(|at| self.item(at).selected && self.previewable(at))
	}

	/// 用第三方工具看选中的文件。
	pub(super) fn ask_tool(&mut self, origin: Origin, files: Vec<PathBuf>) {
		let Some(choice) = self.choice() else {
			return;
		};
		self.sought += 1;
		let seeking = Seeking { number: self.sought, choice, origin, files, front: unsafe { GetForegroundWindow() }, due: now() + PATIENCE };
		// 自己指定的程序不用找。
		if seeking.choice.tool == PreviewProvider::Custom {
			return self.hand_to_tool(seeking, None);
		}
		let (number, tool) = (seeking.number, seeking.choice.tool);
		if let Some(tools) = self.tools() {
			tools.find(number, tool);
			self.seeking = Some(seeking);
		}
	}

	pub(super) fn tools_heard(&mut self, heard: Heard) {
		match heard {
			Heard::Usable(choice, usable) => {
				if self.readiness.choice.as_ref() == Some(&choice) {
					self.readiness.usable = usable;
				}
			}
			Heard::Found(number, tool) => {
				let Some(seeking) = self.seeking.take_if(|a| a.number == number) else {
					return;
				};
				if self.readiness.choice.as_ref() == Some(&seeking.choice) {
					self.readiness.usable = tool.is_some();
				}
				let Some(tool) = tool else {
					return log("选的预览工具没有安装，或者还没有就绪");
				};
				// 等的时候切走了、换了选中的或者换了工具，就不打开了。
				let same = self.preview_files().is_some_and(|(origin, files)| origin == seeking.origin && files == seeking.files);
				if same && self.choice().as_ref() == Some(&seeking.choice) && unsafe { GetForegroundWindow() } == seeking.front {
					self.hand_to_tool(seeking, tool.program);
				}
			}
		}
	}

	fn hand_to_tool(&mut self, seeking: Seeking, program: Option<PathBuf>) {
		let Some(desk) = &self.desk else {
			return;
		};
		let task = Task { choice: seeking.choice, program, arguments: desk.settings.custom_preview_args.clone(), files: seeking.files };
		if !self.isolated {
			unsafe {
				// 桌面在前台时按的键不算本程序的，发一个没人用的键才有权把前台交给工具。
				keybd_event(VK_NONAME.0 as u8, 0, KEYEVENTF_KEYUP, 0);
				let _ = AllowSetForegroundWindow(ASFW_ANY);
			}
		}
		if let Some(tools) = self.tools() {
			tools.show(task);
		}
	}

	/// 这个窗口是正在用的预览工具的。它抢了前台是接着在看分区里的文件，不算切走。
	pub(super) fn is_tool_window(&self, window: HWND) -> bool {
		let Some(choice) = self.choice() else {
			return false;
		};
		let custom = choice.custom.as_ref().and_then(|p| p.file_stem()).map(|n| n.to_string_lossy().into_owned());
		let Some(name) = process_name(choice.tool).map(str::to_owned).or(custom) else {
			return false;
		};
		crate::launch::image_of(layers::process_of(window)).and_then(|image| image.file_stem().map(|n| text::same(&n.to_string_lossy(), &name))).unwrap_or(false)
	}
}
