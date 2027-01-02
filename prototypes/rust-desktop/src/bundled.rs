//! 格律自带的 Everything 便携版：检测、启动、停止、配置和索引服务。规则与 WPF 版 `BundledEverything`、`EverythingStartup`、
//! `EverythingIndexService` 和 `FileSearch.Detect` 一致。
//!
//! 实例名、配置、索引和服务都是自己的。用户另外装的 Everything 只在选了用它时拿来查询，不启动、不退出，也不改它的设置，见 [`External`]。

use std::fmt::Display;
use std::io::{Error, ErrorKind};
use std::os::windows::fs::OpenOptionsExt;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use windows::Win32::Foundation::{CloseHandle, ERROR_CANCELLED, ERROR_FILE_NOT_FOUND, ERROR_PATH_NOT_FOUND, FILETIME, HANDLE, HWND, LPARAM, WAIT_OBJECT_0, WAIT_TIMEOUT, WPARAM};
use windows::Win32::Storage::FileSystem::{FILE_SHARE_READ, GetDriveTypeW};
use windows::Win32::System::Registry::{HKEY, HKEY_LOCAL_MACHINE, KEY_READ, REG_VALUE_TYPE, RRF_NOEXPAND, RRF_RT_REG_EXPAND_SZ, RRF_RT_REG_SZ, RegCloseKey, RegGetValueW, RegOpenKeyExW};
use windows::Win32::System::RemoteDesktop::ProcessIdToSessionId;
use windows::Win32::System::Threading::{
	CREATE_NO_WINDOW, GetCurrentProcess, GetExitCodeProcess, GetProcessTimes, OpenProcess, PROCESS_ACCESS_RIGHTS, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SYNCHRONIZE, PROCESS_TERMINATE,
	TerminateProcess, WaitForSingleObject,
};
use windows::Win32::UI::Shell::{SEE_MASK_NOASYNC, SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW, ShellExecuteExW};
use windows::Win32::UI::WindowsAndMessaging::{
	AllowSetForegroundWindow, FindWindowExW, GetWindowThreadProcessId, PostMessageW, SMTO_ABORTIFHUNG, SW_HIDE, SendMessageTimeoutW, WM_COMMAND, WM_USER,
};
use windows::core::{HSTRING, PCWSTR, w};

use crate::autostart::owner;
use crate::digest::{hex, sha256, signed};
use crate::guard::local;
use crate::index::{damage, flush, reported};
use crate::launch::image_of;
use crate::metrics::log;
use crate::replace::patiently;
use crate::text::{fold, same, settings as t};
use crate::tools::described;
use crate::update::verify::publisher;

/// 和 `installer/EverythingBundle.ps1` 是同一批官方文件。
const PROGRAM: &str = "F191F756996A14A11E5445FA7103D302EFD510CF2FBF920E6C0C8ED51D512E36";
const LANGUAGE: &str = "84E0AE09A9E268424CE85A85135C704C534FF60F92E150413B9DF05A88979BE7";
/// 它的托盘菜单里「选项」的编号。
const OPTIONS: usize = 40_005;
const EXIT: usize = 4;
const REMOVABLE: u32 = 2;
/// 正式版那一份的实例名，索引服务也用它。
const INSTANCE: &str = "PartitaSearch";

/// 启动以后这么久之内不再启动一次。
const COOLING: Duration = Duration::from_secs(10);

/// 不能用的原因，只写进日志，不带搜索词和路径。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Issue {
	NotRunning,
	Missing,
	OtherSession,
	Access,
	OtherUser,
	OtherPath,
	Invalid,
	Changed,
	Silent,
	Version,
	Loading,
	Launch,
	Damaged,
}

impl Issue {
	pub const fn describe(self) -> &'static str {
		match self {
			Self::NotRunning => "组件未运行",
			Self::Missing => "组件缺失或校验失败",
			Self::OtherSession => "受限：组件在其他登录会话",
			Self::Access => "受限：无法查询组件进程",
			Self::OtherUser => "受限：组件属于其他用户",
			Self::OtherPath => "受限：组件路径不符",
			Self::Invalid => "受限：组件文件校验失败",
			Self::Changed => "受限：组件进程已变化",
			Self::Silent => "未就绪：组件无响应",
			Self::Version => "未就绪：组件版本不符",
			Self::Loading => "未就绪：索引数据库未加载",
			Self::Launch => "启动组件失败",
			Self::Damaged => "索引重建以后还是坏的",
		}
	}
}

/// 格律这次启动以后重建过索引没有，只重建一次。各个子进程里的由主程序对上。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum Rebuild {
	#[default]
	Unused,
	/// 正在建。
	Going,
	Done,
	/// 重建以后还是坏的，格律退出以前不再启动它。
	Hopeless,
}

/// 正在运行的那一个。进程编号会被系统重复使用，连启动时刻一起记。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Endpoint {
	pub process: u32,
	started: u64,
	window: isize,
}

/// 打开进程时不多要权限。
const NOTHING: PROCESS_ACCESS_RIGHTS = PROCESS_ACCESS_RIGHTS(0);

struct Owned(HANDLE);

impl Drop for Owned {
	fn drop(&mut self) {
		let _ = unsafe { CloseHandle(self.0) };
	}
}

fn open(process: u32, more: PROCESS_ACCESS_RIGHTS) -> Option<Owned> {
	unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_SYNCHRONIZE | more, false, process) }.ok().map(Owned)
}

fn started(process: &Owned) -> Option<u64> {
	let [mut created, mut exited, mut kernel, mut user] = [FILETIME::default(); 4];
	unsafe { GetProcessTimes(process.0, &mut created, &mut exited, &mut kernel, &mut user) }.ok()?;
	Some(u64::from(created.dwHighDateTime) << 32 | u64::from(created.dwLowDateTime))
}

fn session(process: u32) -> Option<u32> {
	let mut session = 0;
	unsafe { ProcessIdToSessionId(process, &mut session) }.ok().map(|()| session)
}

impl Endpoint {
	pub fn window(&self) -> HWND {
		HWND(self.window as *mut _)
	}

	/// 还是原来那个进程，窗口也还是它的。
	pub fn alive(&self) -> bool {
		let mut owner = 0;
		unsafe { GetWindowThreadProcessId(self.window(), Some(&mut owner)) };
		owner == self.process && open(self.process, NOTHING).is_some_and(|p| started(&p) == Some(self.started) && unsafe { WaitForSingleObject(p.0, 0) } == WAIT_TIMEOUT)
	}

	/// 问一个数，没有回应时为空。
	fn ask(&self, what: usize) -> Option<usize> {
		let mut answer = 0;
		(unsafe { SendMessageTimeoutW(self.window(), WM_USER, WPARAM(what), LPARAM(0), SMTO_ABORTIFHUNG, 100, Some(&mut answer)) }.0 != 0).then_some(answer)
	}

	/// 版本对、索引也加载好了才能搜。
	fn readiness(&self) -> Result<(), Issue> {
		let ask = |what| self.ask(what).ok_or(Issue::Silent);
		if ask(0)? != 1 {
			return Err(Issue::Version);
		}
		// 只认 1.5 和 1.4.1 以后的。
		match ask(1)? {
			5 => {}
			4 if ask(2)? >= 1 => {}
			_ => return Err(Issue::Version),
		}
		if ask(401)? == 1 { Ok(()) } else { Err(Issue::Loading) }
	}
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
	Ready(Endpoint),
	/// 是自己的，在运行，还不能搜。
	Busy(Endpoint, Issue),
	/// 没有运行，文件都在，可以启动。
	Idle,
	Unusable(Issue),
}

impl State {
	pub const fn ready(self) -> Option<Endpoint> {
		match self {
			Self::Ready(endpoint) => Some(endpoint),
			Self::Busy(..) | Self::Idle | Self::Unusable(_) => None,
		}
	}

	/// 可以叫它打开选项或者退出。
	pub const fn control(self) -> Option<Endpoint> {
		match self {
			Self::Ready(endpoint) | Self::Busy(endpoint, _) => Some(endpoint),
			Self::Idle | Self::Unusable(_) => None,
		}
	}

	/// 卡在「索引坏了」的错误框上，不回应，也退不出。
	fn jammed(self) -> Option<Endpoint> {
		match self {
			Self::Busy(endpoint, Issue::Loading | Issue::Silent) if reported(endpoint.process) => Some(endpoint),
			_ => None,
		}
	}

	pub const fn issue(self) -> Option<Issue> {
		match self {
			Self::Ready(_) => None,
			Self::Busy(_, issue) | Self::Unusable(issue) => Some(issue),
			Self::Idle => Some(Issue::NotRunning),
		}
	}

	/// 设置窗口里显示的状态。
	pub fn status(self) -> &'static str {
		match self {
			Self::Ready(_) => t::preview_tool_running(),
			Self::Busy(..) => t::search_everything_unavailable(),
			Self::Idle => t::search_ready_to_start(),
			Self::Unusable(Issue::NotRunning | Issue::Missing) => t::search_component_missing(),
			Self::Unusable(_) => t::search_restricted(),
		}
	}
}

/// 索引服务的情况。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Service {
	Absent,
	Installed,
	/// 同名的服务不是现在这个格律装的，或者用着自己的数据目录，不去动它。
	Restricted,
}

pub struct Bundle {
	pub program: PathBuf,
	/// 配置、索引放在这里。
	pub data: PathBuf,
	pub instance: String,
	/// 不是默认的数据目录。
	custom: bool,
	/// 自动检查用替身，不核对文件。
	stand_in: bool,
	/// 重建过索引没有。
	pub rebuild: Rebuild,
	/// 刚才启动它的时候没有索引，正从头建。
	pub fresh: bool,
	/// 坏的索引删不掉，下次启动时叫它别读。
	reindex: bool,
}

impl Bundle {
	/// `store` 是格律的数据目录。试用时用正式版的那一份组件、索引和服务，它这时没有开着。
	pub fn new(store: &Path) -> Self {
		let official = crate::trial::official();
		let store = official.map_or(store, |o| &o.home);
		let folder = |name: &str| std::env::var_os(name).map(|f| PathBuf::from(f).join("MyDesktop"));
		let custom = !folder("APPDATA").is_some_and(|f| same(&f.to_string_lossy(), &store.to_string_lossy()));
		let data = match folder("LOCALAPPDATA").filter(|_| !custom) {
			Some(local) => local.join("Everything"),
			None => store.join("Everything"),
		};
		let instance = if custom { format!("PartitaTest{}", &hex(&sha256(data.to_string_lossy().as_bytes()).unwrap_or_default())[..16]) } else { INSTANCE.to_owned() };
		let program = official.map(|o| o.exe.clone()).or_else(|| std::env::current_exe().ok()).and_then(|exe| Some(exe.parent()?.join(r"Components\Everything\Everything.exe"))).unwrap_or_default();
		Self { program, data, instance, custom, stand_in: false, rebuild: Rebuild::Unused, fresh: false, reindex: false }
	}

	/// 自动检查用：由本程序冒充 Everything，别的都一样。
	pub fn stand_in(store: &Path) -> Self {
		Self { program: std::env::current_exe().unwrap_or_default(), stand_in: true, ..Self::new(store) }
	}

	pub fn config(&self) -> PathBuf {
		self.data.join(format!("Everything-{}.ini", self.instance))
	}

	pub fn index(&self) -> PathBuf {
		self.config().with_extension("db")
	}

	fn find(&self) -> Option<HWND> {
		unsafe { FindWindowExW(None, None, &HSTRING::from(class(&self.instance)), None) }.ok().filter(|w| !w.is_invalid())
	}

	/// 文件齐全，内容和签名都没有变过。
	pub fn available(&self) -> bool {
		let matches = |file: &Path, wanted: &str| std::fs::read(file).ok().and_then(|data| sha256(&data)).is_some_and(|d| hex(&d) == wanted);
		self.stand_in || matches(&self.program, PROGRAM) && matches(&self.program.with_file_name("Everything.lng"), LANGUAGE) && signed(&self.program)
	}

	/// `thorough` 是没有运行时也看看文件在不在。
	pub fn detect(&self, thorough: bool) -> State {
		let Some(window) = self.find() else {
			return if !thorough {
				State::Unusable(Issue::NotRunning)
			} else if self.available() {
				State::Idle
			} else {
				State::Unusable(Issue::Missing)
			};
		};
		self.inspect(window).unwrap_or_else(State::Unusable)
	}

	/// 别的程序可以注册同名的窗口，要确认真是自己启动的那一个，再把搜索词交给它。
	fn inspect(&self, window: HWND) -> Result<State, Issue> {
		let endpoint = verified(window, |image| {
			if !same(&image.to_string_lossy(), &self.program.to_string_lossy()) {
				return Err(Issue::OtherPath);
			}
			self.available().then_some(()).ok_or(Issue::Invalid)
		})?;
		Ok(endpoint.readiness().map_or_else(|issue| State::Busy(endpoint, issue), |()| State::Ready(endpoint)))
	}

	/// 第一次开启时写好配置，包含所有固定磁盘。以后由它自己的选项管，不再改。
	pub fn initialize(&self) -> Result<(), Error> {
		if self.config().is_file() {
			return Ok(());
		}
		std::fs::create_dir_all(&self.data)?;
		let lines = [
			"[Everything]",
			"app_data=0",
			"run_as_admin=0",
			"show_tray_icon=0",
			"check_for_updates_on_startup=0",
			"search_history_enabled=0",
			"run_history_enabled=0",
			"http_server_enabled=0",
			"etp_server_enabled=0",
			"auto_include_fixed_volumes=1",
			"auto_include_removable_volumes=0",
			"auto_include_fixed_refs_volumes=0",
			"auto_include_removable_refs_volumes=0",
		];
		self.write(&lines.map(str::to_owned))
	}

	/// 先写到旁边再换过来，写到一半断电也不会坏。刚好被杀毒、索引这类程序开着时等一会儿，只在后台线程里调用。
	fn write(&self, lines: &[String]) -> Result<(), Error> {
		let (config, temporary) = (self.config(), self.data.join(format!("Everything-{}.ini.{}.tmp", self.instance, std::process::id())));
		let text: String = std::iter::once("\u{FEFF}").chain(lines.iter().flat_map(|l| [l.as_str(), "\r\n"])).collect();
		std::fs::write(&temporary, text).and_then(|()| patiently(|| std::fs::rename(&temporary, &config))).inspect_err(|_| _ = std::fs::remove_file(&temporary))
	}

	/// 启动它。已经在运行、没有配置、文件不对或者以管理员身份运行时都不启动。索引断电时弄坏了就先删掉，让它从头建。
	fn start(&mut self) -> Result<(), Issue> {
		if self.rebuild == Rebuild::Hopeless {
			return Err(Issue::Damaged);
		}
		if self.find().is_some() {
			return Err(Issue::Launch);
		}
		let refused = if !self.config().is_file() {
			Some("内置搜索组件没有配置文件，未启动")
		} else if !self.stand_in && crate::app::elevated() {
			Some("格律以管理员身份运行，未启动内置搜索组件")
		} else if !self.available() {
			Some("内置搜索组件校验失败，未启动")
		} else {
			None
		};
		if let Some(reason) = refused {
			log(reason);
			return Err(Issue::Launch);
		}
		if !self.reindex && let Some(what) = damage(&self.index()) {
			self.discard(&what)?;
		}
		self.fresh = self.reindex || !self.index().exists();
		let mut command = Command::new(&self.program);
		if self.stand_in {
			command.arg("--fake-search");
		}
		command.args(["-instance", &self.instance, "-config"]).arg(self.config()).arg("-db").arg(self.index()).args(["-startup", "-first-instance"]);
		if std::mem::take(&mut self.reindex) {
			// 官方的参数，不读旧的索引，从头建。坏的文件会一直留到它退出，所以能删就先删。
			command.arg("-reindex");
		}
		command.current_dir(&self.data).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).creation_flags(CREATE_NO_WINDOW.0);
		command.spawn().map(|_| ()).map_err(|error| {
			log(format_args!("启动内置搜索组件失败：{error}"));
			Issue::Launch
		})
	}

	/// 索引坏了，删掉它，下次启动时组件会从头建。只有这一个文件，配置和索引服务不动。这次已经重建过就不再重建。
	fn discard(&mut self, what: &dyn Display) -> Result<(), Issue> {
		if self.rebuild != Rebuild::Unused {
			self.rebuild = Rebuild::Hopeless;
			log(format_args!("搜索索引重建以后还是坏的，这次不再启动搜索组件：{what}"));
			return Err(Issue::Damaged);
		}
		self.rebuild = Rebuild::Going;
		if let Err(error) = patiently(|| std::fs::remove_file(self.index()))
			&& error.kind() != ErrorKind::NotFound
		{
			self.reindex = true;
			log(format_args!("坏的搜索索引删不掉（{error}），改用 -reindex 重建"));
		}
		log(format_args!("搜索索引坏了：{what}。{}，重新建立", if self.reindex { "不读它" } else { "已删掉" }));
		Ok(())
	}

	/// 结束核对过的这一个进程。
	fn end(&self, endpoint: Endpoint) -> bool {
		let Some(process) = open(endpoint.process, PROCESS_TERMINATE).filter(|p| started(p) == Some(endpoint.started)) else {
			return self.find().is_none();
		};
		unsafe { TerminateProcess(process.0, 1).is_ok() && WaitForSingleObject(process.0, 2000) == WAIT_OBJECT_0 }
	}

	/// 它卡在「索引坏了」的错误框上：结束它，扔掉坏的索引，之后可以再启动。
	fn unjam(&mut self, endpoint: Endpoint) -> Result<(), Issue> {
		if !self.end(endpoint) {
			return Err(Issue::Silent);
		}
		self.discard(&"搜索组件报告数据库损坏，已结束它")
	}

	/// 正在建的索引建好了，说一声。`since` 是从什么时候开始建的，不知道就不说用了多久。
	pub fn rebuilt(&mut self, since: Option<Instant>) -> bool {
		let going = self.rebuild == Rebuild::Going;
		if going {
			self.rebuild = Rebuild::Done;
			log(format_args!("搜索索引重建好了{}", since.map_or(String::new(), |at| format!("，用了 {:.1} 秒", at.elapsed().as_secs_f64()))));
		}
		going
	}

	/// 请它自己退出，它会存好选项和索引，再把它们写进磁盘。`launched` 是刚刚启动过，窗口可能还没建好。返回是不是已经没有在运行。
	pub fn stop(&self, launched: bool) -> bool {
		let mut target = self.detect(false).control();
		for _ in 0..if launched { 20 } else { 0 } {
			if target.is_some() {
				break;
			}
			std::thread::sleep(Duration::from_millis(40));
			target = self.detect(false).control();
		}
		let Some((endpoint, process)) = target.filter(Endpoint::alive).and_then(|e| Some((e, open(e.process, NOTHING)?))) else {
			return self.find().is_none();
		};
		if reported(endpoint.process) {
			// 不结束它，更新时它会一直占着程序文件。索引它自己已经删了，没删的下次启动前会查出来。
			log("搜索组件卡在索引损坏的错误框上，结束它");
			return self.end(endpoint);
		}
		if !unsafe { PostMessageW(Some(endpoint.window()), WM_USER, WPARAM(EXIT), LPARAM(0)).is_ok() && WaitForSingleObject(process.0, 2000) == WAIT_OBJECT_0 } {
			return false;
		}
		// 这时内容还在系统的缓存里，断电会丢掉后面一段。
		for file in [self.index(), self.config()] {
			if let Err(error) = flush(&file) {
				log(format_args!("搜索索引没能写进磁盘：{error}"));
			}
		}
		true
	}

	/// 打开它自己的选项窗口，没有运行就先启动。
	pub fn open_options(&mut self) -> bool {
		for turn in 0..30 {
			let state = self.detect(turn == 0);
			if let Some(endpoint) = state.control().filter(Endpoint::alive) {
				unsafe {
					let _ = AllowSetForegroundWindow(endpoint.process);
					return PostMessageW(Some(endpoint.window()), WM_COMMAND, WPARAM(OPTIONS), LPARAM(0)).is_ok();
				}
			}
			if turn == 0 && state == State::Idle {
				let _ = self.start();
			}
			std::thread::sleep(Duration::from_millis(100));
		}
		false
	}

	pub fn service(&self) -> Service {
		if self.stand_in {
			return if self.pretended().is_file() { Service::Installed } else { Service::Absent };
		}
		if self.custom {
			return Service::Restricted;
		}
		let path = HSTRING::from(format!(r"SYSTEM\CurrentControlSet\Services\Everything ({INSTANCE})"));
		unsafe {
			let mut key = HKEY::default();
			let opened = RegOpenKeyExW(HKEY_LOCAL_MACHINE, &path, None, KEY_READ, &mut key);
			if opened == ERROR_FILE_NOT_FOUND || opened == ERROR_PATH_NOT_FOUND {
				return Service::Absent;
			}
			if opened.is_err() {
				return Service::Restricted;
			}
			let (mut command, mut size, mut kind) = (vec![0u16; 4096], 8192u32, REG_VALUE_TYPE::default());
			let read = RegGetValueW(key, None, w!("ImagePath"), RRF_RT_REG_SZ | RRF_RT_REG_EXPAND_SZ | RRF_NOEXPAND, Some(&mut kind), Some(command.as_mut_ptr().cast()), Some(&mut size));
			let _ = RegCloseKey(key);
			let command = String::from_utf16_lossy(&command[..command.iter().position(|&c| c == 0).unwrap_or(0)]);
			if read.is_ok() && ours(&command, &self.program) { Service::Installed } else { Service::Restricted }
		}
	}

	/// 安装或者移除索引服务，要用户同意一次管理员授权。用户没有同意时返回假。只在设置窗口里确认过才能调用。
	pub fn change_service(&self, install: bool) -> Result<bool, Error> {
		let (before, after) = if install { (Service::Absent, Service::Installed) } else { (Service::Installed, Service::Absent) };
		if self.custom && !self.stand_in || self.service() != before || !self.available() || !self.stop(false) {
			return Err(ErrorKind::Other.into());
		}
		if !self.run_installer(install)? {
			return Ok(false);
		}
		if self.service() != after {
			return Err(ErrorKind::Other.into());
		}
		if self.config().is_file() {
			// 只改包含哪些磁盘，用户在它的选项里设的文件夹和排除规则都留着。
			let text = patiently(|| std::fs::read_to_string(self.config()))?;
			let mut lines: Vec<String> = text.trim_start_matches('\u{FEFF}').lines().map(str::to_owned).collect();
			if !include_volumes(&mut lines, install, removable) {
				return Err(ErrorKind::InvalidData.into());
			}
			self.write(&lines)?;
		} else if install {
			self.initialize()?;
		}
		Ok(true)
	}

	/// 用它自己的安装参数装上或者移除服务，等它做完。
	fn run_installer(&self, install: bool) -> Result<bool, Error> {
		if self.stand_in {
			return if install { std::fs::create_dir_all(&self.data).and_then(|()| std::fs::write(self.pretended(), "")) } else { std::fs::remove_file(self.pretended()) }.map(|()| true);
		}
		let (program, folder) = (HSTRING::from(&*self.program), HSTRING::from(self.program.parent().unwrap_or(Path::new(""))));
		let arguments = HSTRING::from(format!("-instance {INSTANCE} {}", if install { "-install-service" } else { "-uninstall-service" }));
		let mut info = SHELLEXECUTEINFOW {
			cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
			fMask: SEE_MASK_NOASYNC | SEE_MASK_NOCLOSEPROCESS,
			lpVerb: w!("runas"),
			lpFile: PCWSTR(program.as_ptr()),
			lpParameters: PCWSTR(arguments.as_ptr()),
			lpDirectory: PCWSTR(folder.as_ptr()),
			nShow: SW_HIDE.0,
			..Default::default()
		};
		match unsafe { ShellExecuteExW(&mut info) } {
			Err(error) if error.code() == ERROR_CANCELLED.to_hresult() => return Ok(false),
			done => done.map_err(Error::other)?,
		}
		let helper = Owned(info.hProcess);
		let mut code = 1;
		let ended = unsafe { WaitForSingleObject(helper.0, 60_000) == WAIT_OBJECT_0 && GetExitCodeProcess(helper.0, &mut code).is_ok() };
		if ended && code == 0 { Ok(true) } else { Err(ErrorKind::Other.into()) }
	}

	/// 自动检查用：有这个文件就当作装了服务。
	fn pretended(&self) -> PathBuf {
		self.data.join("服务.txt")
	}
}

/// 窗口所在的进程是自己这个用户、这次登录启动的，程序文件也对。
fn verified(window: HWND, trusted: impl FnOnce(&Path) -> Result<(), Issue>) -> Result<Endpoint, Issue> {
	let mut process = 0;
	unsafe { GetWindowThreadProcessId(window, Some(&mut process)) };
	if session(process).is_none() || session(process) != session(std::process::id()) {
		return Err(Issue::OtherSession);
	}
	let handle = open(process, NOTHING).ok_or(Issue::Access)?;
	if owner(handle.0).map_err(|_| Issue::Access)? != owner(unsafe { GetCurrentProcess() }).map_err(|_| Issue::Access)? {
		return Err(Issue::OtherUser);
	}
	trusted(&image_of(process).ok_or(Issue::OtherPath)?)?;
	let endpoint = Endpoint { process, started: started(&handle).ok_or(Issue::Access)?, window: window.0 as isize };
	if endpoint.alive() { Ok(endpoint) } else { Err(Issue::Changed) }
}

/// 用户自己装的 Everything。只认默认的实例和 1.5a，不去找别的程序带着的，也只用来查询。
#[derive(Clone, Debug)]
pub struct External {
	/// 自动检查用替身，后面是它的实例名。
	stand_in: Option<String>,
}

/// 官方的程序是谁签的名。
const PUBLISHERS: [&str; 3] = ["voidtools PTY LTD", "voidtools", "David Carpenter"];

impl External {
	pub const fn new() -> Self {
		Self { stand_in: None }
	}

	/// 自动检查用：由本程序冒充用户自己装的那一份。
	pub fn stand_in(store: &Path) -> Self {
		Self { stand_in: Some(format!("{}外部", Bundle::stand_in(store).instance)) }
	}

	/// 要找的窗口类名，前一个没有再找后一个。
	fn classes(&self) -> Vec<String> {
		self.stand_in.as_ref().map_or_else(|| vec!["EVERYTHING_TASKBAR_NOTIFICATION".to_owned(), class("1.5a")], |instance| vec![class(instance)])
	}

	pub fn detect(&self) -> Result<Endpoint, Issue> {
		let find = |class: String| unsafe { FindWindowExW(None, None, &HSTRING::from(class), None) }.ok().filter(|w| !w.is_invalid());
		let window = self.classes().into_iter().find_map(find).ok_or(Issue::NotRunning)?;
		let own = |image: &Path| std::env::current_exe().is_ok_and(|exe| exe == image);
		let endpoint = verified(window, |image| if self.stand_in.is_some() && own(image) || official(image) { Ok(()) } else { Err(Issue::Invalid) })?;
		endpoint.readiness().map(|()| endpoint)
	}

	/// 设置窗口里显示的状态。
	pub fn status(found: Result<Endpoint, Issue>) -> &'static str {
		match found {
			Ok(_) => t::external_search_ready(),
			Err(Issue::NotRunning) => t::external_search_missing(),
			Err(Issue::Loading | Issue::Silent) => t::search_everything_unavailable(),
			Err(_) => t::external_search_restricted(),
		}
	}

	/// 自动检查用：启动替身，不会自己退出的要由检查叫它退出。
	pub fn start_stand_in(&self, folder: &Path) -> std::io::Result<()> {
		let instance = self.stand_in.as_deref().unwrap_or_default();
		let mut command = Command::new(std::env::current_exe()?);
		command.args(["--fake-search", "-instance", instance]).current_dir(folder).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).creation_flags(CREATE_NO_WINDOW.0);
		command.spawn().map(|_| ())
	}

	/// 自动检查用：叫替身退出，只认替身。
	pub fn stop_stand_in(&self) {
		if let Some(endpoint) = self.stand_in.as_ref().and_then(|_| self.detect().ok()) {
			let _ = unsafe { PostMessageW(Some(endpoint.window()), WM_USER, WPARAM(EXIT), LPARAM(0)) };
		}
	}
}

/// 是官方签过名的 Everything。别的程序可以用同样的窗口类名和文件名，格律自带的那一份也不算用户装的。
fn official(program: &Path) -> bool {
	let path = program.to_string_lossy();
	let ours = std::env::current_exe().is_ok_and(|exe| exe.parent().is_some_and(|f| same(&f.join(r"Components\Everything\Everything.exe").to_string_lossy(), &path)));
	let named = program.file_name().is_some_and(|name| same(&name.to_string_lossy(), "Everything.exe"));
	if ours || !named || !local(&path) || fold(&path).ends_with(&fold(r"\Components\Everything\Everything.exe")) {
		return false;
	}
	// 核对的时候占着它，不让别人换掉。
	let Ok(_guard) = std::fs::OpenOptions::new().read(true).share_mode(FILE_SHARE_READ.0).open(program) else {
		return false;
	};
	described(program).is_some_and(|d| same(&d.original, "Everything.exe")) && signed(program) && publisher(program).is_some_and(|name| PUBLISHERS.contains(&&*name))
}

/// 它的通知窗口的类名，带着实例名。
pub fn class(instance: &str) -> String {
	format!("EVERYTHING_TASKBAR_NOTIFICATION_({instance})")
}

fn ours(command: &str, program: &Path) -> bool {
	let quoted = format!("\"{}\" ", program.display());
	command.get(..quoted.len()).is_some_and(|start| same(start, &quoted)) && command[quoted.len()..].split(' ').any(|part| part.eq_ignore_ascii_case("-svc"))
}

/// 移除服务时把列着的磁盘都设成不包含，装上时恢复。可移动的磁盘只在用户允许自动包含时恢复。没有 `[Everything]` 一节时返回假。
///
/// 它把列着又不包含的磁盘当作用户排除了，「自动包含固定磁盘」不会把它们加回来。
fn include_volumes(lines: &mut Vec<String>, on: bool, removable: fn(&str) -> bool) -> bool {
	let Some(header) = lines.iter().position(|l| l.eq_ignore_ascii_case("[Everything]")) else {
		return false;
	};
	let end = lines[header + 1..].iter().position(|l| l.starts_with('[')).map_or(lines.len(), |at| header + 1 + at);
	let find = |lines: &[String], name: &str| (header + 1..end).rev().find(|&i| lines[i].split_once('=').is_some_and(|(key, _)| key.eq_ignore_ascii_case(name)));
	let value = |lines: &[String], name: &str| find(lines, name).map_or("", |i| lines[i].split_once('=').map_or("", |l| l.1)).to_owned();
	let fixed = format!("auto_include_fixed_volumes={}", u8::from(on));
	let all = value(lines, "auto_include_removable_volumes") == "1";
	// 每个磁盘用双引号包着，反斜杠写两遍。
	let volumes: Vec<String> = value(lines, "ntfs_volume_guids").split(',').map(|v| v.trim().trim_matches('"').replace(r"\\", r"\")).collect();
	if let Some(at) = find(lines, "ntfs_volume_includes") {
		let (key, flags) = lines[at].split_once('=').expect("刚按等号找到的");
		let flags = if !on {
			flags.replace('1', "0")
		} else if flags.is_empty() {
			String::new()
		} else {
			flags.split(',').enumerate().map(|(i, flag)| if all || !volumes.get(i).is_some_and(|v| removable(v)) { "1" } else { flag }).collect::<Vec<_>>().join(",")
		};
		lines[at] = format!("{key}={flags}");
	}
	match find(lines, "auto_include_fixed_volumes") {
		Some(at) => lines[at] = fixed,
		None => lines.insert(header + 1, fixed),
	}
	true
}

/// 只认现在确定是可移动的磁盘，查不到的当作固定的。
fn removable(volume: &str) -> bool {
	volume.get(..11).is_some_and(|start| start.eq_ignore_ascii_case(r"\\?\Volume{")) && unsafe { GetDriveTypeW(&HSTRING::from(format!(r"{}\", volume.trim_end_matches('\\')))) } == REMOVABLE
}

/// 启动它，等到能搜。启动以后一段时间里不再启动第二次，已经在运行的也不会。
pub struct Startup {
	pub bundle: Bundle,
	/// 上次启动的时刻。
	pub started: Option<Instant>,
	/// 上次启动前看到它已经在运行，只是还不能搜。
	pub running: bool,
	/// 最近一次为什么不能用。
	pub issue: Option<Issue>,
	/// 最近一次看到的。
	last: State,
}

impl Startup {
	pub const fn new(bundle: Bundle, started: Option<Instant>) -> Self {
		Self { bundle, started, running: false, issue: None, last: State::Idle }
	}

	fn detect(&mut self, thorough: bool) -> State {
		let state = self.bundle.detect(thorough);
		(self.issue, self.last) = (state.issue(), state);
		state
	}

	pub fn probe(&mut self) -> Option<Endpoint> {
		self.detect(false).ready()
	}

	/// 在运行，索引还没有加载好或者建好。
	pub fn building(&self) -> bool {
		self.issue == Some(Issue::Loading)
	}

	/// 刚才看到它卡在「索引坏了」的错误框上，要重新启动。
	pub fn jammed(&self) -> bool {
		self.last.jammed().is_some()
	}

	/// `pause` 等一会儿，出错就是不用再等了。卡在错误框上的先结束掉。
	pub fn ensure<E>(&mut self, mut pause: impl FnMut(&Self, Duration) -> Result<(), E>) -> Result<Option<Endpoint>, E> {
		let mut state = self.detect(true);
		if let Some(endpoint) = state.jammed() {
			if let Err(issue) = self.bundle.unjam(endpoint) {
				self.issue = Some(issue);
				return Ok(None);
			}
			self.started = None;
			state = self.detect(true);
		}
		self.running = matches!(state, State::Busy(..));
		if let Some(endpoint) = state.ready() {
			return Ok(Some(endpoint));
		}
		if self.started.is_none_or(|at| at.elapsed() >= COOLING) {
			if state != State::Idle {
				return Ok(None);
			}
			if let Err(issue) = self.bundle.start() {
				self.issue = Some(issue);
				return Ok(None);
			}
			self.started = Some(Instant::now());
		}
		for turn in 0..20 {
			pause(self, Duration::from_millis(if turn < 4 { 60 } else { 150 }))?;
			if let Some(endpoint) = self.probe() {
				return Ok(Some(endpoint));
			}
			if self.jammed() {
				break;
			}
		}
		Ok(None)
	}
}

#[cfg(test)]
mod tests {
	use super::*;
	use crate::replace::tests::{hold, unhurried};

	fn lines(text: &str) -> Vec<String> {
		text.lines().map(str::to_owned).collect()
	}

	#[test]
	fn other_data_folders_get_their_own_instance() {
		let bundle = Bundle::new(Path::new(r"X:\别处"));
		assert!(bundle.custom && bundle.instance.starts_with("PartitaTest") && bundle.instance.len() == 27);
		assert_eq!(bundle.data, Path::new(r"X:\别处\Everything"));
		assert_ne!(bundle.instance, Bundle::new(Path::new(r"X:\另一处")).instance);
		assert_eq!(bundle.service(), Service::Restricted);
		assert!(bundle.change_service(true).is_err() && !bundle.available());
		assert_eq!(bundle.detect(false), State::Unusable(Issue::NotRunning));
		assert_eq!(bundle.detect(true), State::Unusable(Issue::Missing));
	}

	/// 配置刚好被别的程序开着、不让换掉时，等它放开。一直不放开就报错，原来的不动，也不留下临时文件。
	#[test]
	fn a_busy_config_is_waited_for() {
		let store = std::env::temp_dir().join(format!("partita-bundled-{}", std::process::id()));
		let bundle = Bundle::new(&store);
		std::fs::create_dir_all(&bundle.data).unwrap();
		let text = || std::fs::read_to_string(bundle.config()).unwrap();
		bundle.write(&lines("[Everything]\na=1")).unwrap();
		let held = hold(&bundle.config(), FILE_SHARE_READ.0);
		// 确实换不了，不是白等。
		let other = bundle.data.join("别的");
		std::fs::write(&other, "").unwrap();
		assert!(crate::replace::held(&std::fs::rename(&other, bundle.config()).unwrap_err()));
		std::fs::remove_file(other).unwrap();
		let release = std::thread::spawn(move || {
			std::thread::sleep(Duration::from_millis(300));
			drop(held);
		});
		unhurried(|| bundle.write(&lines("[Everything]\na=2"))).unwrap();
		release.join().unwrap();
		assert_eq!(text(), "\u{FEFF}[Everything]\r\na=2\r\n");
		let held = hold(&bundle.config(), FILE_SHARE_READ.0);
		assert!(crate::replace::held(&bundle.write(&lines("a=3")).unwrap_err()));
		drop(held);
		assert_eq!((text().lines().last(), std::fs::read_dir(&bundle.data).unwrap().count()), (Some("a=2"), 1));
		std::fs::remove_dir_all(store).unwrap();
	}

	/// 坏的索引只重建一次，只删索引这一个文件。再坏就不再启动，文件没有了也一样。
	#[test]
	fn a_broken_index_is_rebuilt_only_once() {
		let store = std::env::temp_dir().join(format!("partita-rebuild-{}", std::process::id()));
		let mut bundle = Bundle::new(&store);
		std::fs::create_dir_all(&bundle.data).unwrap();
		std::fs::write(bundle.config(), "配置").unwrap();
		std::fs::write(bundle.index(), "坏的").unwrap();
		assert!(!bundle.rebuilt(None));
		assert_eq!((bundle.discard(&"坏的"), bundle.rebuild, bundle.reindex, bundle.index().exists()), (Ok(()), Rebuild::Going, false, false));
		assert!(bundle.rebuilt(None) && !bundle.rebuilt(None) && bundle.rebuild == Rebuild::Done);
		std::fs::write(bundle.index(), "又坏了").unwrap();
		assert_eq!((bundle.discard(&"又坏了"), bundle.rebuild, bundle.index().exists()), (Err(Issue::Damaged), Rebuild::Hopeless, true));
		std::fs::remove_file(bundle.index()).unwrap();
		assert_eq!(bundle.start(), Err(Issue::Damaged));
		// 各个子进程里的对上时，留走得最远的。
		assert!(Rebuild::Unused < Rebuild::Going && Rebuild::Going < Rebuild::Done && Rebuild::Done < Rebuild::Hopeless);
		// 删不掉就记着，下次启动叫它别读，这时不算第二次坏。
		let mut bundle = Bundle::new(&store);
		std::fs::write(bundle.index(), "坏的").unwrap();
		let held = hold(&bundle.index(), FILE_SHARE_READ.0);
		assert_eq!((bundle.discard(&"坏的"), bundle.reindex, bundle.index().exists()), (Ok(()), true, true));
		drop(held);
		assert_eq!(std::fs::read_to_string(bundle.config()).unwrap(), "配置");
		std::fs::remove_dir_all(store).unwrap();
	}

	#[test]
	fn only_the_own_service_counts() {
		let program = Path::new(r"C:\Program Files\MyDesktop\Components\Everything\Everything.exe");
		assert!(ours(r#""c:\program files\MyDesktop\Components\Everything\Everything.exe" -instance "PartitaSearch" -SVC"#, program));
		assert!(!ours(r#""C:\Program Files\MyDesktop\Components\Everything\Everything.exe" -instance x"#, program));
		assert!(!ours(r#""C:\Program Files\Everything\Everything.exe" -svc"#, program));
		assert!(!ours("", program));
	}

	#[test]
	fn volumes_follow_the_service() {
		let source = "; 注释\n[Everything]\nauto_include_fixed_volumes=1\nauto_include_removable_volumes=0\nntfs_volume_guids=\"\\\\\\\\?\\\\Volume{a}\",\"\\\\\\\\?\\\\Volume{b}\"\nntfs_volume_includes=1,1\nfolders=\"D:\\\\x\"\n[其他]\nntfs_volume_includes=1";
		let second = |v: &str| v == r"\\?\Volume{b}";
		let mut all = lines(source);
		assert!(include_volumes(&mut all, false, second));
		assert_eq!((&*all[2], &*all[5], &*all[8]), ("auto_include_fixed_volumes=0", "ntfs_volume_includes=0,0", "ntfs_volume_includes=1"));
		assert!(include_volumes(&mut all, true, second));
		assert_eq!((&*all[2], &*all[5], &*all[6]), ("auto_include_fixed_volumes=1", "ntfs_volume_includes=1,0", r#"folders="D:\\x""#));
		all[3] = "auto_include_removable_volumes=1".into();
		assert!(include_volumes(&mut all, true, second));
		assert_eq!(all[5], "ntfs_volume_includes=1,1");
		let mut short = lines("[everything]\nntfs_volume_includes=");
		assert!(include_volumes(&mut short, true, second));
		assert_eq!(short, ["[everything]", "auto_include_fixed_volumes=1", "ntfs_volume_includes="]);
		assert!(!include_volumes(&mut lines("[别的]"), true, second));
	}
}
