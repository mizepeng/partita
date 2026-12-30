//! 在隔离桌面里检查试用怎么开始、怎么结束。扮演正式版的是本程序的一份副本，只把收到的参数写下来，见 [`stand_in`]。

use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::Duration;

use windows::Win32::System::Threading::CREATE_NO_WINDOW;

use super::{AGREEMENT, CHECK, CRASHED, ENDED, EXE, HOME, MAIN, RETURNED};
use crate::demo;
use crate::desktop::check::StandIn;
use crate::desktop::host;
use crate::metrics::{self, log, now};
use crate::single;
use crate::tools::stand_in;

struct Check {
	tools: PathBuf,
	official: PathBuf,
	/// 名称里有空格，看参数的引号对不对。
	home: PathBuf,
	/// 代替 `%LOCALAPPDATA%`。试用的数据放在它下面和正式版一样的位置，0.1.0 就是在这里被自己拒绝的。
	local: PathBuf,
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

fn visible() -> bool {
	host::find().is_some_and(|desktop| desktop.is_visible())
}

impl Check {
	fn expect(&mut self, what: &str, met: bool) {
		self.missed += usize::from(!met);
		log(format_args!("试用检查{}：{what}", if met { "通过" } else { "不符" }));
	}

	/// 正式版被打开时收到的参数，一次一行。
	fn returns(&self) -> Vec<String> {
		std::fs::read_to_string(self.tools.join(stand_in::RECORD)).unwrap_or_default().lines().map(str::to_owned).collect()
	}

	fn returned(&self, how: &str) -> String {
		format!("MyDesktop.exe 打开 {RETURNED}、{how}、--data、{} 在 {}", self.home.display(), self.tools.display())
	}

	/// 像正式版那样打开试用。系统的两个数据文件夹换成 `root` 下面的，不碰真的那份。
	fn open(&self, rest: &[&str]) -> Child {
		let mut command = Command::new(std::env::current_exe().expect("正在运行"));
		command.arg("--on-isolated-desktop").arg("--log").arg(metrics::log_path()).arg("--trial").args([&self.official, &self.home]).args(rest);
		command.env("LOCALAPPDATA", &self.local).env("APPDATA", self.local.with_file_name("漫游"));
		command.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).creation_flags(CREATE_NO_WINDOW.0).spawn().expect("系统无法创建进程")
	}

	/// 只开一个助手，盯着的主程序是 `main`，用不着界面。
	fn agent(&self, bridge: &Path, main: u32) -> Child {
		let mut command = Command::new(std::env::current_exe().expect("正在运行"));
		command.arg("--desktop").arg(metrics::log_path()).arg(bridge).env(EXE, &self.official).env(HOME, &self.home).env(MAIN, main.to_string());
		command.stdin(Stdio::piped()).stdout(Stdio::null()).stderr(Stdio::null()).creation_flags(CREATE_NO_WINDOW.0).spawn().expect("系统无法创建进程")
	}
}

fn ended(child: &mut Child, seconds: f64) -> Option<i32> {
	let mut code = None;
	wait(seconds, || {
		code = child.try_wait().ok().flatten().and_then(|status| status.code());
		code.is_some()
	});
	if code.is_none() {
		let _ = child.kill();
		let _ = child.wait();
	}
	code
}

/// 返回是否全部通过。
pub fn run(root: &Path) -> bool {
	let tools = root.join("正式版");
	let mut check = Check { official: tools.join("MyDesktop.exe"), home: root.join("正式 数据"), local: root.join("本机"), tools, missed: 0 };
	let prepared = std::fs::create_dir_all(&check.tools).and_then(|()| std::fs::create_dir_all(&check.home)).and_then(|()| std::fs::copy(std::env::current_exe()?, &check.official));
	if let Err(error) = prepared {
		log(format_args!("试用检查不符：放不好扮演正式版的程序：{error}"));
		return false;
	}
	// 子进程跟着继承，正式版的副本据此知道自己是替身。
	stand_in::use_folder(&check.tools);
	let own = std::env::current_exe().expect("正在运行");
	let runs = |arguments: &[&str]| Command::new(&own).args(arguments).creation_flags(CREATE_NO_WINDOW.0).status().is_ok_and(|s| s.success());
	check.expect("自查通过，约定的版本不对就不通过", runs(&[CHECK, AGREEMENT]) && !runs(&[CHECK, "0"]) && !runs(&[CHECK]));

	let trial = check.local.join("MyDesktop").join("RustTrial");
	if let Err(error) = std::fs::create_dir_all(&trial) {
		log(format_args!("试用检查不符：建不了试用的文件夹：{error}"));
		return false;
	}
	let folder = |name: &str| trial.join(name).to_string_lossy().into_owned();
	let mut child = check.open(&["--check-trial-window", &folder("正常结束")]);
	let code = ended(&mut child, 60.0);
	check.expect("试用时的界面都对，从托盘正常退出", code == Some(0));
	let wanted = vec![check.returned(ENDED)];
	let back = wait(5.0, || check.returns() == wanted);
	check.expect("正常结束以后打开正式版，参数都对，没有带上试用的情况", back);

	let mut child = check.open(&["--check-takeover", &folder("强行结束"), "--wait", "60"]);
	let hidden = wait(30.0, || host::find().is_some() && !visible());
	std::thread::sleep(Duration::from_millis(500));
	let _ = child.kill();
	let _ = child.wait();
	let wanted = vec![check.returned(ENDED), check.returned(CRASHED)];
	let back = wait(5.0, || check.returns() == wanted);
	check.expect("主程序被强行结束，也打开正式版，写明是意外退出", hidden && back);

	let claim = single::claim(&check.home, 0.0).ok().flatten();
	let mut child = check.open(&["--check-takeover", &folder("已经在运行"), "--still", &folder("已经在运行.png")]);
	let code = ended(&mut child, 60.0);
	std::thread::sleep(Duration::from_secs(2));
	check.expect("正式版已经在运行就不再打开", claim.is_some() && code == Some(0) && check.returns() == wanted);
	drop(claim);

	// 没有接管桌面就没有助手，要由主程序自己打开。
	let mut child = check.open(&["--still", &folder("没有助手.png")]);
	let code = ended(&mut child, 60.0);
	let wanted = vec![check.returned(ENDED), check.returned(CRASHED), check.returned(ENDED)];
	let back = wait(5.0, || check.returns() == wanted);
	check.expect("助手没有启动过，由主程序打开正式版", code == Some(0) && back);

	let stand_in = demo::create_desktop(&root.join("重启")).and_then(|folder| StandIn::start(&folder, false));
	let stayed = stand_in.is_ok_and(|stand_in| {
		// 用本进程冒充主程序，它一直开着。助手要是没听懂，会一直等它退出。
		let mut agent = check.agent(&stand_in.bridge, std::process::id());
		std::thread::sleep(Duration::from_millis(500));
		let told = agent.stdin.take().is_some_and(|mut pipe| std::io::Write::write_all(&mut pipe, b"\"stay\"\n").is_ok());
		told && ended(&mut agent, 5.0) == Some(0)
	});
	check.expect("主程序只是重启自己，助手直接退出，不打开正式版", stayed && check.returns() == wanted);
	let _ = std::fs::write(check.tools.join(stand_in::OVER), "");
	check.missed == 0
}
