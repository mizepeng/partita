//! 在隔离桌面上检查连着两次没能正常启动时的提示，和从那里换回经典版。
//!
//! 装好的程序是本程序的一份副本，隔离桌面上它走到接管桌面那一步就会出错退出，正好当作启动不了。
//! 来源是替身服务器，安装包是假的，也不启动安装程序。按钮用对话框自己的消息来点，不动鼠标。

use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::Duration;

use windows::Win32::Foundation::{HWND, LPARAM, RECT, WPARAM};
use windows::Win32::System::Threading::CREATE_NO_WINDOW;
use windows::Win32::UI::Controls::TDM_CLICK_BUTTON;
use windows::Win32::UI::WindowsAndMessaging::{FindWindowW, GetWindowRect, GetWindowThreadProcessId, SendMessageW};
use windows::core::{HSTRING, w};

use super::check_update::{CLASSIC, CURRENT, SERVER, Scene, asked, left, scene, serve};
use crate::desktop::check::StandIn;
use crate::edition::Version;
use crate::metrics::{log, now};
use crate::rescue::{self, dialog};
use crate::settings::{AppSettings, LanguagePreference};
use crate::settings::store::Store;
use crate::settings::switch::Backup;
use crate::text::switch as swap;
use crate::update::{Ending, Rehearsal};
use crate::{demo, single, text};

/// 对话框里的第几个按钮。
const BACK: usize = 0;
const AGAIN: usize = 1;
const LATER: usize = 2;

struct Check {
	program: PathBuf,
	data: PathBuf,
	/// 代替系统的两个数据文件夹，不碰真的那份。
	local: PathBuf,
	/// 替身服务器写在这里，提示的进程每次换之前重新读。
	rehearsal: PathBuf,
	/// 提示的进程写日志的地方，另开一份好数。
	log: PathBuf,
	missed: usize,
}

fn wait(seconds: f64, mut done: impl FnMut() -> bool) -> bool {
	let end = now() + seconds;
	loop {
		if done() {
			return true;
		}
		if now() > end {
			return false;
		}
		std::thread::sleep(Duration::from_millis(20));
	}
}

fn dialog_window() -> Option<HWND> {
	unsafe { FindWindowW(w!("#32770"), &HSTRING::from(text::product())) }.ok()
}

fn owner(window: HWND) -> u32 {
	let mut process = 0;
	unsafe { GetWindowThreadProcessId(window, Some(&mut process)) };
	process
}

impl Check {
	fn expect(&mut self, what: &str, met: bool) {
		self.missed += usize::from(!met);
		log(format_args!("启动检查{}：{what}", if met { "通过" } else { "不符" }));
	}

	fn command(&self, program: &Path) -> Command {
		let mut command = Command::new(program);
		command.env("LOCALAPPDATA", self.local.join("本机")).env("APPDATA", self.local.join("漫游")).env(dialog::REHEARSAL, &self.rehearsal);
		command.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).creation_flags(CREATE_NO_WINDOW.0);
		command
	}

	/// 打开装好的程序，返回退出码。
	fn start(&self) -> Option<i32> {
		let mut child = self.command(&self.program).arg("--data").arg(&self.data).arg("--log").arg(&self.log).spawn().ok()?;
		let mut code = None;
		wait(20.0, || {
			code = child.try_wait().ok().flatten().and_then(|status| status.code());
			code.is_some()
		});
		code
	}

	/// 日志里最后一个对话框写着什么。
	fn said(&self) -> String {
		let text = std::fs::read_to_string(&self.log).unwrap_or_default();
		text.lines().filter_map(|line| line.split_once("对话框：")).next_back().map(|(_, words)| words.to_owned()).unwrap_or_default()
	}

	/// 等到写着这些的对话框。
	fn shows(&self, words: &[&str]) -> bool {
		wait(20.0, || {
			let said = self.said();
			words.iter().all(|word| said.contains(&word.replace('\n', "／"))) && dialog_window().is_some()
		})
	}

	fn click(&self, button: usize) {
		// 刚写进日志的，窗口还要一会儿才建好。
		std::thread::sleep(Duration::from_millis(400));
		if let Some(window) = dialog_window() {
			unsafe { SendMessageW(window, TDM_CLICK_BUTTON.0 as u32, Some(WPARAM(100 + button)), Some(LPARAM(0))) };
		}
	}

	/// 给了 `PARTITA_SKETCHES` 就把对话框存成图片，留给人看。
	fn sketch(&self, name: &str) {
		let Some((folder, window)) = std::env::var_os("PARTITA_SKETCHES").zip(dialog_window()) else {
			return;
		};
		std::thread::sleep(Duration::from_millis(600));
		let mut area = RECT::default();
		let _ = unsafe { GetWindowRect(window, &mut area) };
		if let Err(error) = crate::snapshot::capture(window, area.right - area.left, area.bottom - area.top, &Path::new(&folder).join(format!("启动-{name}.png"))) {
			log(format_args!("存不下对话框的图片：{error}"));
		}
	}

	fn failures(&self) -> Option<u64> {
		let text = std::fs::read(self.data.join("rust-starts.json")).ok()?;
		serde_json::from_slice::<serde_json::Value>(&text).ok()?.get("failures")?.as_u64()
	}

	fn backups(&self) -> Vec<Backup> {
		Store::new(&self.data).map(|store| store.switch_backups()).unwrap_or_default()
	}

	fn rehearse(&self, ending: Ending) {
		let server: Rehearsal = SERVER.get().cloned().expect("已经开始");
		let _ = std::fs::write(&self.rehearsal, serde_json::to_vec(&Rehearsal { ending, ..server }).expect("只有文字和数"));
	}

	fn gone(&self) -> bool {
		wait(5.0, || dialog_window().is_none())
	}

	/// 桌面助手盯着 `main`，主程序以 `code` 结束以后它做了什么。返回有没有出现提示。
	fn agent(&self, bridge: &Path, code: u32) -> bool {
		// 扮演主程序，等着被结束。
		let shell = Path::new(&std::env::var_os("SystemRoot").unwrap_or_default()).join(r"System32\cmd.exe");
		let Ok(mut main) = Command::new(shell).args(["/d", "/q", "/k"]).creation_flags(CREATE_NO_WINDOW.0).stdin(Stdio::piped()).stdout(Stdio::null()).spawn() else {
			return false;
		};
		let mut agent: Child = match self.command(&self.program).arg("--desktop").arg(&self.log).arg(bridge).stdin(Stdio::piped()).env("PARTITA_START_MAIN", main.id().to_string()).env("PARTITA_START_DATA", &self.data).spawn() {
			Ok(agent) => agent,
			Err(_) => return false,
		};
		std::thread::sleep(Duration::from_millis(500));
		if code == 0 {
			if let Some(mut input) = main.stdin.take() {
				let _ = std::io::Write::write_all(&mut input, b"exit 0\r\n");
			}
		} else {
			let _ = main.kill();
		}
		let _ = main.wait();
		drop(agent.stdin.take());
		let _ = agent.wait();
		wait(3.0, || dialog_window().is_some())
	}
}

/// 返回是否全部通过。
pub fn run(root: &Path) -> bool {
	let folder = root.join("装好的");
	let mut check = Check {
		program: folder.join("MyDesktop.exe"),
		data: root.join("正式 数据"),
		local: root.join("系统"),
		rehearsal: root.join("替身.json"),
		log: root.join("启动.log"),
		missed: 0,
	};
	let prepared = demo::claim(root)
		.and_then(|()| std::fs::create_dir_all(&folder))
		.and_then(|()| std::fs::create_dir_all(&check.data))
		.and_then(|()| std::fs::create_dir_all(&check.local))
		.and_then(|()| std::fs::copy(std::env::current_exe()?, &check.program))
		.and_then(|_| {
			let mut settings = AppSettings::default();
			(settings.last_run_version, settings.language, settings.snap_gap) = (Some(CURRENT.to_owned()), LanguagePreference::Chinese, 7.0);
			Ok(settings.to_json()?)
		})
		.and_then(|settings| std::fs::write(check.data.join("settings.json"), settings));
	if let Err(error) = prepared {
		log(format_args!("启动检查不符：放不好装好的程序：{error}"));
		return false;
	}
	if let Err(error) = serve() {
		log(format_args!("启动检查不符：开不了替身服务器：{error}"));
		return false;
	}
	check.rehearse(Ending::Exit(2));
	let (classic, current) = (Version::exact(CLASSIC).expect("写对了"), Version::own());

	let code = check.start();
	check.expect("第一次没能启动，只记下来，不问", code == Some(1) && check.failures() == Some(1) && !wait(1.0, || dialog_window().is_some()));
	let code = check.start();
	let asked_now = check.shows(&[swap::rescue_title(), swap::rescue_text(), "换回经典版、再试一次、先不管"]);
	check.expect("第二次还是不行，就问", code == Some(1) && check.failures() == Some(2) && asked_now);
	let first = dialog_window().map(owner);
	let code = check.start();
	std::thread::sleep(Duration::from_millis(1500));
	check.expect("正问着又打开一次，不启动，也不再开一个", code == Some(0) && check.failures() == Some(2) && first.is_some() && dialog_window().map(owner) == first);

	check.sketch("提示");
	check.click(AGAIN);
	let asked_again = wait(20.0, || dialog_window().map(owner).is_some_and(|process| Some(process) != first));
	check.expect("再试一次还是不行，马上又问", asked_again && check.failures() == Some(2));
	check.click(LATER);
	check.expect("先不管就关掉，下次照常启动", check.gone() && check.failures() == Some(1));
	// 助手还没有启动，主程序又来不及看，只剩下记录。
	let _ = std::fs::write(check.data.join("rust-starts.json"), format!(r#"{{"version":"{current}","failures":2}}"#));
	let code = check.start();
	let shown = check.shows(&[swap::rescue_title()]);
	check.expect("上次来不及问的，这次先问再启动", code == Some(0) && shown && check.failures() == Some(2));

	// 换回经典版。
	check.click(BACK);
	let shown = check.shows(&[&swap::consent_title(classic), "3.0 MB", "桌面上的文件不会动", "下载并更换、取消"]);
	check.sketch("说明");
	check.expect("先找到经典版，说明会发生什么，这时还没有下载", shown && asked("/mirror/releases/latest.json") && !asked(".exe"));
	check.click(1);
	check.expect("没有答应，回到一开始的提示", check.shows(&[swap::rescue_title()]) && !asked(".exe") && check.backups().is_empty());
	check.click(BACK);
	let shown = check.shows(&[&swap::consent_title(classic)]);
	check.click(0);
	let back = check.shows(&[swap::rescue_failed(), swap::declined(), swap::rescue_text()]);
	check.sketch("没有换成");
	check.expect("管理员确认点了否，说明没有换成，刚写的备份删掉，安装包留着", shown && back && check.backups().is_empty() && left(&single::switch_folder(&check.data)) == [classic.installer()]);

	scene(|s| s.broken = true);
	check.rehearse(Ending::Exit(5));
	check.click(BACK);
	let shown = check.shows(&[&swap::consent_title(classic), "已经备好的", "换回经典版、取消"]);
	check.click(0);
	check.expect("没有网就用备好的，安装程序中途取消也说明原因", shown && check.shows(&[&swap::installer_exited(5)]) && check.backups().is_empty());

	check.rehearse(Ending::Running);
	// 这里没有比磁盘上更新的设置，不用存，设置文件只读也照样能换。
	let lock = |on| {
		let file = check.data.join("settings.json");
		if let Ok(mut rights) = std::fs::metadata(&file).map(|about| about.permissions()) {
			rights.set_readonly(on);
			let _ = std::fs::set_permissions(&file, rights);
		}
	};
	lock(true);
	check.click(BACK);
	let shown = check.shows(&[&swap::consent_title(classic)]);
	check.click(0);
	let started = wait(20.0, || !check.backups().is_empty()) && wait(20.0, || std::fs::read_to_string(&check.log).is_ok_and(|text| text.lines().next_back().is_some_and(|line| line.contains("启动了经典版的安装程序"))));
	check.sketch("安装程序启动了");
	let backup = check.backups().into_iter().next();
	let kept = backup.as_ref().and_then(|b| b.load().ok()).is_some_and(|c| c.settings.snap_gap == 7.0);
	lock(false);
	check.expect("安装程序启动了，换之前整套备份了磁盘上的设置，设置文件只读也不影响", shown && started && kept && backup.is_some_and(|b| (b.from, b.to) == (current, classic)));
	check.click(0);
	std::thread::sleep(Duration::from_millis(500));
	check.expect("这时不能取消", dialog_window().is_some());
	// 和安装程序一样，用新版让正在运行的退出。
	let left_now = check.command(&check.program).args(["--command", "exit", "--data"]).arg(&check.data).arg("--log").arg(&check.log).status().is_ok_and(|s| s.success());
	check.expect("安装程序要换文件时自己退出，备份留着", left_now && check.gone() && check.backups().len() == 1);

	// 找不到能换的。
	if let Err(error) = demo::sweep(&single::switch_folder(&check.data)) {
		check.expect(&format!("删掉备好的安装包：{error}"), false);
	}
	scene(|s| *s = Scene { classic: None, page: None, ..Scene::plain() });
	let opened = check.command(&check.program).arg(rescue::ARGUMENT).arg(&check.data).arg("--log").arg(&check.log).spawn().is_ok();
	let shown = opened && check.shows(&[swap::rescue_title()]);
	check.click(BACK);
	check.expect("没有能换的经典版，说明以后还能再试", shown && check.shows(&[swap::rescue_failed(), swap::missing()]));
	check.click(LATER);
	check.expect("关掉", check.gone());

	// 接管了桌面以后才出问题的，由桌面助手来看。
	match demo::create_desktop(&root.join("助手")).and_then(|folder| StandIn::start(&folder, false)) {
		Ok(stand_in) => {
			let crashed_once = check.agent(&stand_in.bridge, 1);
			let _ = std::fs::write(check.data.join("rust-starts.json"), format!(r#"{{"version":"{current}","failures":2}}"#));
			let clean = check.agent(&stand_in.bridge, 0);
			let crashed_twice = check.agent(&stand_in.bridge, 1);
			check.expect("主程序意外退出一次，助手不问", !crashed_once);
			check.expect("主程序正常退出，助手不问", !clean);
			check.expect("连着两次意外退出，助手恢复图标以后问", crashed_twice && check.shows(&[swap::rescue_title()]));
			check.click(LATER);
			check.expect("关掉提示", check.gone());
		}
		Err(error) => check.expect(&format!("准备替身桌面：{error}"), false),
	}
	for line in std::fs::read_to_string(&check.log).unwrap_or_default().lines().filter(|line| line.contains("对话框：") || line.contains("意外") || line.contains("出错")) {
		log(format_args!("　{line}"));
	}
	check.missed == 0
}
