//! 对话框的子进程：问一个问题，把回答写到标准输出，然后退出。
//!
//! 选文件夹的窗口会加载资源管理器和第三方扩展，和右键菜单一样不放在主程序里。

use std::io::Write;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};
use windows::Win32::Foundation::{COLORREF, HWND};
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance, CoTaskMemFree};
use windows::Win32::UI::Controls::Dialogs::{CC_FULLOPEN, CC_RGBINIT, CHOOSECOLORW, ChooseColorW};
use windows::Win32::UI::Shell::Common::COMDLG_FILTERSPEC;
use windows::Win32::UI::Shell::{
	FOS_FORCEFILESYSTEM, FOS_PICKFOLDERS, FileOpenDialog, FileSaveDialog, IFileDialog, IFileOpenDialog, IFileSaveDialog, IShellItem, SHCreateItemFromParsingName, SIGDN_FILESYSPATH,
};
use windows::core::{HSTRING, Interface, PCWSTR, Result};

use crate::panel::{message, welcome};
use crate::text::Language;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub enum Question {
	/// 说一件事，按钮从左到右，第一个是默认的。`probe` 是自动测试，自己点第一个。
	Message { title: String, text: String, buttons: Vec<String>, probe: bool },
	/// 第一次运行的欢迎语，一定有回答。`sketch` 是自动测试，存一张画面再关掉。
	Welcome { title: String, text: String, buttons: Vec<String>, sketch: Option<PathBuf> },
	/// 选一个文件夹，`start` 是一开始停在哪里。
	Folder { title: String, start: Option<String> },
	/// 选一种颜色，一开始选中 `start`。
	Color { start: [u8; 3] },
}

/// 取消、关掉窗口都没有回答。
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Answer {
	/// 点了第几个按钮。
	Button(usize),
	Folder(String),
	Color([u8; 3]),
}

/// 子进程这一侧，界面是不是英文和问题从标准输入来。
pub fn serve() -> Result<()> {
	let mut text = String::new();
	std::io::Read::read_to_string(&mut std::io::stdin().lock(), &mut text)?;
	let Ok((english, question)) = serde_json::from_str::<(bool, Question)>(&text) else {
		return Ok(());
	};
	crate::text::set_language(if english { Language::English } else { Language::Chinese });
	let answer = match question {
		Question::Message { title, text, buttons, probe } => message(&title, &text, &buttons, probe)?.map(Answer::Button),
		Question::Welcome { title, text, buttons, sketch } => Some(Answer::Button(welcome(&title, &text, &buttons, sketch)?)),
		Question::Folder { title, start } => folder(None, &title, start.as_deref())?.map(Answer::Folder),
		Question::Color { start } => color(None, start).map(Answer::Color),
	};
	if let Some(answer) = answer {
		let _ = writeln!(std::io::stdout(), "{}", serde_json::to_string(&answer).expect("只有文字和编号"));
	}
	Ok(())
}

/// 直接在本进程里问要不要再试，没有主程序时用。
pub fn retry(title: &str, text: &str) -> bool {
	let buttons = [crate::text::retry(), crate::text::close()].map(str::to_owned);
	message(title, text, &buttons, false).is_ok_and(|b| b == Some(0))
}

/// 直接在本进程里说一件事。
pub fn say(text: &str) {
	let product = crate::text::product();
	let _ = message(product, text, &[crate::text::ok().to_owned()], false);
}

/// 系统的「颜色」对话框。
pub fn color(owner: Option<HWND>, [r, g, b]: [u8; 3]) -> Option<[u8; 3]> {
	let mut custom = [COLORREF(0x00FF_FFFF); 16];
	let mut choose = CHOOSECOLORW {
		lStructSize: size_of::<CHOOSECOLORW>() as u32,
		hwndOwner: owner.unwrap_or_default(),
		rgbResult: COLORREF(u32::from_le_bytes([r, g, b, 0])),
		lpCustColors: custom.as_mut_ptr(),
		Flags: CC_RGBINIT | CC_FULLOPEN,
		..Default::default()
	};
	let picked = unsafe { ChooseColorW(&mut choose) }.as_bool();
	let [r, g, b, _] = choose.rgbResult.0.to_le_bytes();
	picked.then_some([r, g, b])
}

pub fn folder(owner: Option<HWND>, title: &str, start: Option<&str>) -> Result<Option<String>> {
	unsafe {
		let dialog: IFileOpenDialog = CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER)?;
		dialog.SetOptions(dialog.GetOptions()? | FOS_PICKFOLDERS | FOS_FORCEFILESYSTEM)?;
		pick(&dialog.cast()?, owner, title, start)
	}
}

/// 选一个文件，或者选存到哪里。
pub struct File<'a> {
	pub title: &'a str,
	/// 说明和通配符用 `|` 隔开。
	pub filter: &'a str,
	/// 有的话是另存为，一开始用这个名称。
	pub name: Option<&'a str>,
	/// 一开始停在哪个文件夹。
	pub start: Option<PathBuf>,
}

pub fn file(owner: Option<HWND>, file: &File) -> Result<Option<PathBuf>> {
	unsafe {
		let dialog: IFileDialog = match file.name {
			Some(name) => {
				let dialog: IFileSaveDialog = CoCreateInstance(&FileSaveDialog, None, CLSCTX_INPROC_SERVER)?;
				dialog.SetFileName(&HSTRING::from(name))?;
				dialog.cast()?
			}
			None => CoCreateInstance::<_, IFileOpenDialog>(&FileOpenDialog, None, CLSCTX_INPROC_SERVER)?.cast()?,
		};
		let parts: Vec<HSTRING> = file.filter.split('|').map(HSTRING::from).collect();
		let kinds: Vec<COMDLG_FILTERSPEC> = parts.as_chunks::<2>().0.iter().map(|[name, spec]| COMDLG_FILTERSPEC { pszName: PCWSTR(name.as_ptr()), pszSpec: PCWSTR(spec.as_ptr()) }).collect();
		dialog.SetFileTypes(&kinds)?;
		if let Some(extension) = file.filter.rsplit("*.").next() {
			dialog.SetDefaultExtension(&HSTRING::from(extension))?;
		}
		dialog.SetOptions(dialog.GetOptions()? | FOS_FORCEFILESYSTEM)?;
		Ok(pick(&dialog, owner, file.title, file.start.as_ref().and_then(|s| s.to_str()))?.map(PathBuf::from))
	}
}

fn pick(dialog: &IFileDialog, owner: Option<HWND>, title: &str, start: Option<&str>) -> Result<Option<String>> {
	unsafe {
		dialog.SetTitle(&HSTRING::from(title))?;
		if let Some(item) = start.and_then(|s| SHCreateItemFromParsingName::<_, _, IShellItem>(&HSTRING::from(s), None).ok()) {
			dialog.SetFolder(&item)?;
		}
		// 取消也按出错返回。
		if dialog.Show(owner).is_err() {
			return Ok(None);
		}
		let name = dialog.GetResult()?.GetDisplayName(SIGDN_FILESYSPATH)?;
		let path = name.to_string().ok();
		CoTaskMemFree(Some(name.0.cast()));
		Ok(path)
	}
}
