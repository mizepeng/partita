//! 对话框的子进程：问一个问题，把回答写到标准输出，然后退出。
//!
//! 选文件夹的窗口会加载资源管理器和第三方扩展，和右键菜单一样不放在主程序里。

use std::io::Write;

use serde::{Deserialize, Serialize};
use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, S_OK, WPARAM};
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance, CoTaskMemFree};
use windows::Win32::UI::Controls::{
	TASKDIALOG_BUTTON, TASKDIALOGCONFIG, TDF_ALLOW_DIALOG_CANCELLATION, TDF_SIZE_TO_CONTENT, TDM_CLICK_BUTTON, TDN_CREATED, TaskDialogIndirect,
};
use windows::Win32::UI::Controls::Dialogs::{CC_FULLOPEN, CC_RGBINIT, CHOOSECOLORW, ChooseColorW};
use windows::Win32::UI::Shell::{FOS_FORCEFILESYSTEM, FOS_PICKFOLDERS, FileOpenDialog, IFileOpenDialog, IShellItem, SHCreateItemFromParsingName, SIGDN_FILESYSPATH};
use windows::Win32::UI::WindowsAndMessaging::PostMessageW;
use windows::core::{HRESULT, HSTRING, PCWSTR, Result};

#[derive(Clone, Debug, Serialize, Deserialize)]
pub enum Question {
	/// 说一件事，按钮从左到右，第一个是默认的。`probe` 是自动测试，自己点第一个。
	Message { title: String, text: String, buttons: Vec<String>, probe: bool },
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

/// 子进程这一侧，本程序的名称和问题从标准输入来。
pub fn serve() -> Result<()> {
	let mut text = String::new();
	std::io::Read::read_to_string(&mut std::io::stdin().lock(), &mut text)?;
	let Ok((product, question)) = serde_json::from_str::<(String, Question)>(&text) else {
		return Ok(());
	};
	let answer = match question {
		Question::Message { title, text, buttons, probe } => message(&product, &title, &text, &buttons, probe)?.map(Answer::Button),
		Question::Folder { title, start } => folder(&title, start.as_deref())?.map(Answer::Folder),
		Question::Color { start } => color(start).map(Answer::Color),
	};
	if let Some(answer) = answer {
		let _ = writeln!(std::io::stdout(), "{}", serde_json::to_string(&answer).expect("只有文字和编号"));
	}
	Ok(())
}

/// 直接在本进程里问要不要再试，没有主程序时用。
pub fn retry(title: &str, text: &str) -> bool {
	let buttons = [crate::text::retry(), crate::text::close()].map(str::to_owned);
	message(crate::text::product(), title, text, &buttons, false).is_ok_and(|b| b == Some(0))
}

/// 直接在本进程里说一件事。
pub fn say(text: &str) {
	let product = crate::text::product();
	let _ = message(product, product, text, &[crate::text::ok().to_owned()], false);
}

/// 按钮的编号从这里起，避开系统自带的「取消」等。
const FIRST: i32 = 100;

fn message(product: &str, title: &str, text: &str, buttons: &[String], probe: bool) -> Result<Option<usize>> {
	unsafe extern "system" fn click(window: HWND, what: u32, _: WPARAM, _: LPARAM, _: isize) -> HRESULT {
		if what == TDN_CREATED.0 as u32 {
			let _ = unsafe { PostMessageW(Some(window), TDM_CLICK_BUTTON.0 as u32, WPARAM(FIRST as usize), LPARAM(0)) };
		}
		S_OK
	}
	let (product, title, text) = (HSTRING::from(product), HSTRING::from(title), HSTRING::from(text));
	let names: Vec<HSTRING> = buttons.iter().map(HSTRING::from).collect();
	let buttons: Vec<TASKDIALOG_BUTTON> = names.iter().zip(FIRST..).map(|(name, id)| TASKDIALOG_BUTTON { nButtonID: id, pszButtonText: PCWSTR(name.as_ptr()) }).collect();
	let config = TASKDIALOGCONFIG {
		cbSize: size_of::<TASKDIALOGCONFIG>() as u32,
		dwFlags: TDF_ALLOW_DIALOG_CANCELLATION | TDF_SIZE_TO_CONTENT,
		pszWindowTitle: PCWSTR(product.as_ptr()),
		pszMainInstruction: PCWSTR(title.as_ptr()),
		pszContent: PCWSTR(text.as_ptr()),
		cButtons: buttons.len() as u32,
		pButtons: buttons.as_ptr(),
		nDefaultButton: FIRST,
		pfCallback: if probe { Some(click) } else { None },
		..Default::default()
	};
	let mut chosen = 0;
	unsafe { TaskDialogIndirect(&config, Some(&mut chosen), None, None)? };
	Ok(usize::try_from(chosen - FIRST).ok())
}

/// 系统的「颜色」对话框。
fn color([r, g, b]: [u8; 3]) -> Option<[u8; 3]> {
	let mut custom = [COLORREF(0x00FF_FFFF); 16];
	let mut choose = CHOOSECOLORW {
		lStructSize: size_of::<CHOOSECOLORW>() as u32,
		rgbResult: COLORREF(u32::from_le_bytes([r, g, b, 0])),
		lpCustColors: custom.as_mut_ptr(),
		Flags: CC_RGBINIT | CC_FULLOPEN,
		..Default::default()
	};
	let picked = unsafe { ChooseColorW(&mut choose) }.as_bool();
	let [r, g, b, _] = choose.rgbResult.0.to_le_bytes();
	picked.then_some([r, g, b])
}

fn folder(title: &str, start: Option<&str>) -> Result<Option<String>> {
	unsafe {
		let dialog: IFileOpenDialog = CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER)?;
		dialog.SetOptions(dialog.GetOptions()? | FOS_PICKFOLDERS | FOS_FORCEFILESYSTEM)?;
		dialog.SetTitle(&HSTRING::from(title))?;
		if let Some(item) = start.and_then(|s| SHCreateItemFromParsingName::<_, _, IShellItem>(&HSTRING::from(s), None).ok()) {
			dialog.SetFolder(&item)?;
		}
		// 取消也按出错返回。
		if dialog.Show(None).is_err() {
			return Ok(None);
		}
		let name = dialog.GetResult()?.GetDisplayName(SIGDN_FILESYSPATH)?;
		let path = name.to_string().ok();
		CoTaskMemFree(Some(name.0.cast()));
		Ok(path)
	}
}
