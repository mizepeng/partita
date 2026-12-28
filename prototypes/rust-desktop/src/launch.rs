//! 打开文件、文件夹和系统图标，再让打开的窗口到最前面。规则与 WPF 版 `Core/ExplorerShell.cs`、`Services/LaunchForeground.cs` 一致。
//!
//! 由资源管理器来打开，和在资源管理器里双击一样：打开的程序不继承本程序的环境。找资源管理器的接口、读快捷方式都在用完就退出的子进程里做。
//! 打开以后的一小段时间里由主程序接着看：新窗口要靠主程序转让前台的资格，转让的到用户下一次操作就被系统收回，启动慢的程序会被压在后面。

use std::collections::{HashMap, HashSet};
use std::io::{BufRead, BufReader, Read, Write};
use std::os::windows::ffi::OsStringExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use windows::Win32::Foundation::{CloseHandle, E_FAIL, ERROR_CANCELLED, FILETIME, HWND, LPARAM, RECT};
use windows::Win32::Graphics::Dwm::{DWMWA_CLOAKED, DwmGetWindowAttribute};
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance, CoTaskMemFree, IDispatch, IPersistFile, STGM_READ};
use windows::Win32::System::SystemInformation::{GetSystemTimeAsFileTime, GetWindowsDirectoryW};
use windows::Win32::System::Threading::{GetProcessTimes, OpenProcess, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW};
use windows::Win32::System::Variant::VARIANT;
use windows::Win32::UI::Shell::{
	ILFree, IShellDispatch2, IShellFolderViewDual, IShellLinkW, SEE_MASK_NOASYNC, SHELLEXECUTEINFOW, SHGetNameFromIDList, SHOpenFolderAndSelectItems, SHParseDisplayName, SIGDN_PARENTRELATIVEPARSING,
	SVGIO_BACKGROUND, ShellExecuteExW, ShellLink,
};
use windows::Win32::UI::WindowsAndMessaging::{
	ASFW_ANY, AllowSetForegroundWindow, EnumWindows, GW_OWNER, GWL_EXSTYLE, GetClassNameW, GetForegroundWindow, GetWindow, GetWindowLongPtrW, GetWindowRect, GetWindowThreadProcessId, IsIconic,
	IsWindowVisible, SW_SHOWNORMAL, SetForegroundWindow, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW,
};
use windows::core::{BOOL, BSTR, Error, HRESULT, HSTRING, Interface, PCWSTR, PWSTR, Result};

use crate::files::{Reporter, Update};
use crate::digest::{keyed, random};
use crate::disk::Disk;
use crate::jobs::spawn;
use crate::metrics::{log, now};
use crate::operate::exact;
use crate::usage::FileUsage;

/// 慢的程序冷启动要十来秒。
const LIMIT: f64 = 15.0;

const EVERY: Duration = Duration::from_millis(150);

/// 已经开着的程序，窗口过了这么久还没有动静才替它提上来：它可能正要另开一个窗口，提早了会先闪出旧窗口。
const EXISTING: f64 = 2.5;

const MOST_RAISES: usize = 3;

/// 正在改名、拖动或者开着菜单，先不把别的窗口提上来。
pub static BUSY: AtomicBool = AtomicBool::new(false);

/// 要打开的一个项目。
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Opening {
	pub name: String,
	/// 文件是完整路径，系统图标是 `::{CLSID}`。
	pub path: PathBuf,
	pub folder: bool,
	/// 是在速览里搜到的文件。
	#[serde(default)]
	pub searched: Option<Searched>,
	/// 是在右键菜单里选的「打开」，不用这类文件默认的那条命令。
	#[serde(default)]
	pub chosen: bool,
	/// 桌面上的磁盘图标，要核对还是不是它。
	#[serde(default, skip_serializing_if = "Option::is_none")]
	pub disk: Option<Disk>,
}

/// 速览里搜到的文件打开时另外要做的。
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Searched {
	/// 格律的数据目录，打开成功以后在里面记一次。
	pub store: PathBuf,
	/// 不打开，只在资源管理器里选中它。
	pub locate: bool,
}

impl Opening {
	pub fn new(name: String, path: PathBuf, folder: bool) -> Self {
		Self { name, path, folder, ..Default::default() }
	}

	/// 在桌面上打开文件夹和系统图标由资源管理器自己管，不用等它们的窗口。
	fn has_window(&self) -> bool {
		!self.folder && !self.path.to_string_lossy().starts_with("::") && !self.searched.as_ref().is_some_and(|s| s.locate)
	}

	/// 交给资源管理器的写法。
	fn wording(&self) -> String {
		let path = self.path.to_string_lossy();
		if path.starts_with("::") {
			format!("shell:{path}")
		} else if self.folder && !path.ends_with('\\') {
			// 写明是文件夹，免得没有扩展名的被补上 .lnk，打开了同名的快捷方式。
			format!("{path}\\")
		} else {
			path.into_owned()
		}
	}
}

/// 子进程告诉主程序的事，一行一条。
#[derive(Debug, Serialize, Deserialize)]
enum Reply {
	/// 打开的是哪些程序，要在真的打开之前说。
	Targets(Vec<Target>),
	Failed { name: String, error: String, searched: bool },
	/// 磁盘没准备好或者换了，一个都没有打开。
	DiskChanged,
	/// 只有资源管理器打得开，它还没准备好。
	NotReady { name: String },
}

/// 从打开的路径推出来的程序。
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
struct Target {
	/// 程序文件，认不出来时为空。
	exe: Option<PathBuf>,
	/// 商店应用的包系列名，形如 `Name_publisher`。
	package: Option<String>,
	/// 不带参数，再次打开就是回到已经开着的窗口。
	plain: bool,
}

fn same(a: &str, b: &str) -> bool {
	crate::text::same(a, b)
}

fn under(path: &Path, folder: &Path) -> bool {
	let (path, folder) = (crate::text::fold(&path.to_string_lossy()), crate::text::fold(&folder.to_string_lossy()));
	path.strip_prefix(folder.trim_end_matches('\\')).is_some_and(|rest| rest.is_empty() || rest.starts_with('\\'))
}

impl Target {
	const fn known(&self) -> bool {
		self.exe.is_some() || self.package.is_some()
	}

	/// 就是这个程序本身。
	fn is(&self, image: &Path) -> bool {
		match (&self.exe, &self.package) {
			(Some(exe), _) => same(&exe.to_string_lossy(), &image.to_string_lossy()),
			// 包的安装目录名是「名称_版本_架构_资源_发布者」，包系列名只有首尾两段。
			(None, Some(package)) => package.rfind('_').is_some_and(|split| {
				let (name, publisher) = (crate::text::fold(&package[..=split]), crate::text::fold(&package[split..]));
				image.iter().map(|part| crate::text::fold(&part.to_string_lossy())).any(|part| part.len() > package.len() && part.starts_with(&name) && part.ends_with(&publisher))
			}),
			(None, None) => false,
		}
	}

	/// 是这个程序，或者它启动的同目录下的程序。Windows 目录下的程序互不相干，只认本身。
	fn covers(&self, image: &Path, system: &Path) -> bool {
		self.is(image) || self.exe.as_deref().and_then(Path::parent).is_some_and(|folder| !under(folder, system) && under(image, folder))
	}
}

fn is_exe(path: &Path) -> bool {
	path.extension().is_some_and(|e| e.eq_ignore_ascii_case("exe"))
}

fn resolve(path: &Path) -> Target {
	if is_exe(path) {
		return Target { exe: Some(path.to_owned()), package: None, plain: true };
	}
	if !path.extension().is_some_and(|e| e.eq_ignore_ascii_case("lnk")) {
		return Target::default();
	}
	let (file, item, arguments) = read_link(path).unwrap_or_default();
	let plain = arguments.is_empty();
	if !file.is_empty() {
		let file = PathBuf::from(file);
		return if is_exe(&file) { Target { exe: Some(file), package: None, plain } } else { Target::default() };
	}
	// 商店应用的快捷方式指向应用列表里的一项，解析名是「包系列名!应用」。
	match item.split_once('!') {
		Some((package, _)) if package.find('_').is_some_and(|at| at > 0) => Target { exe: None, package: Some(package.to_owned()), plain },
		_ => Target::default(),
	}
}

/// 快捷方式指向的文件、不是文件时的解析名，和参数。不去找挪走了的。
fn read_link(path: &Path) -> Result<(String, String, String)> {
	unsafe {
		let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)?;
		link.cast::<IPersistFile>()?.Load(&HSTRING::from(path), STGM_READ)?;
		let text = |buffer: &[u16]| String::from_utf16_lossy(&buffer[..buffer.iter().position(|&c| c == 0).unwrap_or(buffer.len())]);
		let (mut file, mut arguments) = (vec![0u16; 32768], vec![0u16; 32768]);
		link.GetPath(&mut file, std::ptr::null_mut(), 0)?;
		link.GetArguments(&mut arguments)?;
		let (file, arguments) = (text(&file), text(&arguments));
		let mut item = String::new();
		if file.is_empty() {
			let list = link.GetIDList()?;
			if let Ok(name) = SHGetNameFromIDList(list, SIGDN_PARENTRELATIVEPARSING) {
				item = String::from_utf16_lossy(name.as_wide());
				CoTaskMemFree(Some(name.0.cast_const().cast()));
			}
			ILFree(Some(list));
		}
		Ok((file, item, arguments))
	}
}

/// 子进程这一侧：从标准输入读要打开什么，先说是哪些程序，再一个一个打开。
pub fn serve() -> Result<()> {
	let mut text = String::new();
	std::io::stdin().lock().read_to_string(&mut text)?;
	let Ok(all) = serde_json::from_str::<Vec<Opening>>(&text) else {
		return Ok(());
	};
	let say = |reply: Reply| {
		let mut output = std::io::stdout().lock();
		let _ = writeln!(output, "{}", serde_json::to_string(&reply).expect("只有文字"));
		let _ = output.flush();
	};
	// 一起打开的只要有一个磁盘不对就都不打开。
	if all.iter().filter_map(|o| o.disk.as_ref()).any(|d| !d.is_mounted()) {
		log("桌面上的磁盘没准备好或者换了，不打开");
		say(Reply::DiskChanged);
		return Ok(());
	}
	say(Reply::Targets(all.iter().filter(|o| o.has_window()).map(|o| resolve(&o.path)).collect()));
	for one in all {
		if one.disk.is_some() && explorer().is_err() {
			log("没有找到资源管理器的桌面，磁盘图标打不开");
			say(Reply::NotReady { name: one.name });
			continue;
		}
		let done = match &one.searched {
			Some(searched) if searched.locate => locate(&one.path),
			Some(searched) => open_one(&one).inspect(|()| FileUsage::load(&searched.store, keyed, random).add(&one.path.to_string_lossy())),
			None => open_one(&one),
		};
		if let Err(error) = done
			&& error.code() != ERROR_CANCELLED.to_hresult()
		{
			say(Reply::Failed { name: one.name, error: error.message(), searched: one.searched.is_some() });
		}
	}
	Ok(())
}

/// 在资源管理器里打开它所在的文件夹，选中它。
fn locate(path: &Path) -> Result<()> {
	unsafe {
		let mut item = std::ptr::null_mut();
		SHParseDisplayName(&HSTRING::from(path), None, &mut item, 0, None)?;
		let shown = SHOpenFolderAndSelectItems(item, None, 0);
		ILFree(Some(item));
		shown
	}
}

/// 资源管理器桌面的接口，由它启动的程序不继承本进程的环境。
pub fn explorer() -> Result<IShellDispatch2> {
	unsafe {
		let view: IDispatch = crate::desktop::view::explorer_view()?.GetItemObject(SVGIO_BACKGROUND)?;
		view.cast::<IShellFolderViewDual>()?.Application()?.cast()
	}
}

/// 让资源管理器启动一个程序。它没在运行时出错，不自己启动。
pub fn through_explorer(program: &str, arguments: &str, folder: &str) -> Result<()> {
	through(&explorer()?, program, arguments, folder, "")
}

/// 请资源管理器打开。`verb` 是右键菜单里选的命令，空的是这类文件默认的那条，和双击一样。
pub fn through(shell: &IShellDispatch2, path: &str, arguments: &str, folder: &str, verb: &str) -> Result<()> {
	let text = |t: &str| if t.is_empty() { VARIANT::default() } else { VARIANT::from(BSTR::from(t)) };
	unsafe { shell.ShellExecute(&BSTR::from(path), &text(arguments), &text(folder), &text(verb), &VARIANT::from(SW_SHOWNORMAL.0)) }
}

fn open_one(one: &Opening) -> Result<()> {
	let path = one.wording();
	let folder = if path.starts_with("shell:") || path.contains("://") { String::new() } else { one.path.parent().map_or(String::new(), |p| p.to_string_lossy().into_owned()) };
	let verb = if one.chosen { "open" } else { "" };
	match explorer() {
		Ok(shell) => through(&shell, &path, "", &folder, verb),
		// 资源管理器没在运行或者正在重启，自己来打开。
		Err(error) => {
			log(format_args!("没有找到资源管理器的桌面，由本程序打开：{error}"));
			by_itself(&path, "", &folder, verb)
		}
	}
}

fn by_itself(path: &str, arguments: &str, folder: &str, verb: &str) -> Result<()> {
	let operation = HSTRING::from(verb);
	let [path, arguments, folder] = [path, arguments, folder].map(HSTRING::from);
	let mut info = SHELLEXECUTEINFOW {
		cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
		// 本进程马上就退出，要等启动交接完。
		fMask: SEE_MASK_NOASYNC,
		lpVerb: if verb.is_empty() { PCWSTR::null() } else { PCWSTR(operation.as_ptr()) },
		lpFile: PCWSTR(path.as_ptr()),
		lpParameters: PCWSTR(arguments.as_ptr()),
		lpDirectory: PCWSTR(folder.as_ptr()),
		nShow: SW_SHOWNORMAL.0,
		..Default::default()
	};
	unsafe { ShellExecuteExW(&mut info) }
}

/// 一个程序，和启动它的参数。
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Program {
	#[serde(with = "exact")]
	pub path: PathBuf,
	pub arguments: String,
	#[serde(with = "exact")]
	pub folder: PathBuf,
	/// 资源管理器没能启动时，由本程序自己来。
	pub alone: bool,
}

/// 让资源管理器启动它，等到有了结果。连资源管理器要用到外壳，在子进程里做。
pub fn start(program: &Program) -> Result<()> {
	let mut child = spawn(&["--launch"], true, true)?;
	serde_json::to_writer(child.stdin.take().expect("已要求建管道"), program).map_err(std::io::Error::from)?;
	let mut answer = String::new();
	child.stdout.take().expect("已要求建管道").read_to_string(&mut answer)?;
	child.wait()?;
	match serde_json::from_str(&answer) {
		Ok(0) => Ok(()),
		Ok(code) => Err(HRESULT(code).into()),
		Err(_) => Err(Error::new(E_FAIL, "启动程序的进程没有回答")),
	}
}

/// 子进程这一侧，回答一个错误码。
pub fn serve_program() -> Result<()> {
	let mut text = String::new();
	std::io::stdin().lock().read_to_string(&mut text)?;
	let program: Program = serde_json::from_str(&text).map_err(std::io::Error::from)?;
	let [path, folder] = [&program.path, &program.folder].map(|p| p.to_string_lossy().into_owned());
	let done = through_explorer(&path, &program.arguments, &folder).or_else(|error| {
		log(format_args!("资源管理器没能启动程序：{error}"));
		if program.alone { by_itself(&path, &program.arguments, &folder, "") } else { Err(error) }
	});
	print!("{}", done.map_or_else(|error| error.code().0, |()| 0));
	Ok(())
}

/// 打开这些项目，马上返回。打不开的由 [`Update::Unopened`] 告诉界面。
pub fn open(all: Vec<Opening>, reporter: Reporter) {
	let turn = TURN.fetch_add(1, Ordering::Relaxed) + 1;
	let watch = Watch::start();
	std::thread::spawn(move || {
		let done = (|| {
			let mut child = spawn(&["--open"], true, true)?;
			serde_json::to_writer(child.stdin.take().expect("已要求建管道"), &all)?;
			let mut watch = Some(watch);
			for reply in BufReader::new(child.stdout.take().expect("已要求建管道")).lines().map_while(std::io::Result::ok).filter_map(|line| serde_json::from_str(&line).ok()) {
				match reply {
					Reply::Targets(targets) => {
						if let Some(watch) = watch.take() {
							// 再次打开时接替上一次。
							std::thread::spawn(move || watch.run(&targets, || TURN.load(Ordering::Relaxed) == turn));
						}
					}
					Reply::Failed { name, error, searched } => _ = reporter.send(Update::Unopened { name, error, searched }),
					Reply::DiskChanged => _ = reporter.send(Update::DiskChanged),
					Reply::NotReady { name } => _ = reporter.send(Update::Unopened { name, error: crate::text::desktop_not_ready_retry().to_owned(), searched: false }),
				}
			}
			child.wait().map(|_| ())
		})();
		if let Err(error) = done {
			log(format_args!("启动打开文件的进程失败：{error}"));
		}
	});
}

/// 第几次打开。
static TURN: AtomicU64 = AtomicU64::new(0);

/// 上一次打开的不用再管了。用户接着做了别的事，不能再把它提到最前面。
pub fn forget() {
	TURN.fetch_add(1, Ordering::Relaxed);
}

/// 下一步做什么。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Step {
	/// 前台还停在本程序上：续上前台的资格，窗口出来了没到前面的提一次。
	Act,
	/// 打开时在前台的窗口收起了，前台交给了本程序的另一个窗口，改认那个。
	Adopt,
	Wait,
	Stop,
}

/// 用户切到了别的窗口就停，不抢前台。切换途中、系统确认提示期间前台短暂没有，等着就行。
fn decide(elapsed: f64, front: Option<isize>, origin: isize, own: bool, origin_shown: bool) -> Step {
	match front {
		_ if elapsed > LIMIT => Step::Stop,
		None => Step::Wait,
		Some(front) if front == origin => if own { Step::Act } else { Step::Wait },
		Some(_) if own && !origin_shown => Step::Adopt,
		Some(_) => Step::Stop,
	}
}

/// 看打开的窗口有没有到最前面。
struct Watch {
	started: f64,
	/// 开始时的系统时间，单位 100 纳秒。
	clock: u64,
	origin: isize,
	before: HashSet<isize>,
}

impl Watch {
	/// 在界面线程上调用，这时本程序刚收到用户的操作，有资格转让前台。
	fn start() -> Self {
		unsafe {
			let _ = AllowSetForegroundWindow(ASFW_ANY);
			Self { started: now(), clock: ticks(GetSystemTimeAsFileTime()), origin: GetForegroundWindow().0 as isize, before: app_windows().into_iter().map(|w| w.0).collect() }
		}
	}

	fn run(mut self, targets: &[Target], latest: impl Fn() -> bool) {
		let mut system = [0u16; 260];
		let length = unsafe { GetWindowsDirectoryW(Some(&mut system)) } as usize;
		let system = PathBuf::from(std::ffi::OsString::from_wide(&system[..length]));
		let (mut candidate, mut raises, mut known) = (None, 0, HashMap::new());
		while latest() {
			std::thread::sleep(EVERY);
			let elapsed = now() - self.started;
			let front = unsafe { GetForegroundWindow() };
			let shown = unsafe { IsWindowVisible(HWND(self.origin as *mut _)) }.as_bool();
			match decide(elapsed, (!front.is_invalid()).then_some(front.0 as isize), self.origin, process_of(front) == std::process::id(), shown) {
				Step::Stop => return log(format_args!("打开后 {elapsed:.1} 秒，前台是 {}", if front.0 as isize == self.origin { "原来的窗口" } else { "别的窗口" })),
				Step::Wait => continue,
				Step::Adopt => self.origin = front.0 as isize,
				Step::Act => {}
			}
			if BUSY.load(Ordering::Relaxed) {
				continue;
			}
			let _ = unsafe { AllowSetForegroundWindow(ASFW_ANY) };
			let found = self.find(elapsed, targets, &system, &mut known);
			// 先留一轮让它自己到前面。
			if found.is_none() || found != candidate {
				candidate = found;
				continue;
			}
			if let Some(window) = found.filter(|_| raises < MOST_RAISES) {
				raises += 1;
				let raised = unsafe { SetForegroundWindow(HWND(window as *mut _)) }.as_bool();
				log(format_args!("打开的窗口没有到最前面，提到前台{}", if raised { "" } else { "被系统拒绝" }));
			}
		}
	}

	/// 从上到下找打开以后新出现的窗口。没有新窗口、程序又早就开着时，过一会儿退而找它原来的窗口。
	fn find(&self, elapsed: f64, targets: &[Target], system: &Path, known: &mut HashMap<u32, (bool, bool)>) -> Option<isize> {
		let mut existing = None;
		for (window, process) in app_windows() {
			let old = self.before.contains(&window);
			if old && elapsed < EXISTING {
				continue;
			}
			let (fresh, same) = *known.entry(process).or_insert_with(|| {
				let image = image_of(process);
				// 文档、网址由哪个程序打开认不出来，只认打开之后才启动的程序。
				let fresh = |t: &Target| if t.known() { image.as_deref().is_some_and(|i| t.covers(i, system)) } else { started_at(process).is_some_and(|t| t >= self.clock) };
				(targets.iter().any(fresh), image.as_deref().is_some_and(|i| targets.iter().any(|t| t.plain && t.is(i))))
			});
			if !old && fresh {
				return Some(window);
			}
			if old && same {
				existing = existing.or(Some(window));
			}
		}
		existing
	}
}

const fn ticks(time: FILETIME) -> u64 {
	((time.dwHighDateTime as u64) << 32) | time.dwLowDateTime as u64
}

fn process_of(window: HWND) -> u32 {
	let mut process = 0;
	unsafe { GetWindowThreadProcessId(window, Some(&mut process)) };
	process
}

pub fn image_of(process: u32) -> Option<PathBuf> {
	unsafe {
		let handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, process).ok()?;
		let mut path = vec![0u16; 32768];
		let mut length = path.len() as u32;
		let found = QueryFullProcessImageNameW(handle, PROCESS_NAME_WIN32, PWSTR(path.as_mut_ptr()), &mut length);
		let _ = CloseHandle(handle);
		found.ok().map(|()| std::ffi::OsString::from_wide(&path[..length as usize]).into())
	}
}

pub fn started_at(process: u32) -> Option<u64> {
	unsafe {
		let handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, process).ok()?;
		let [mut created, mut exited, mut kernel, mut user] = [FILETIME::default(); 4];
		let found = GetProcessTimes(handle, &mut created, &mut exited, &mut kernel, &mut user);
		let _ = CloseHandle(handle);
		found.ok().map(|()| ticks(created))
	}
}

/// 其他程序看得见的主窗口和它们的进程，从上到下。工具窗口、通知和附属的窗口都不算。
fn app_windows() -> Vec<(isize, u32)> {
	unsafe extern "system" fn visit(window: HWND, state: LPARAM) -> BOOL {
		let found = unsafe { &mut *(state.0 as *mut Vec<(isize, u32)>) };
		unsafe {
			let style = GetWindowLongPtrW(window, GWL_EXSTYLE) as u32;
			if !IsWindowVisible(window).as_bool() || IsIconic(window).as_bool() || GetWindow(window, GW_OWNER).is_ok() || style & (WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE).0 != 0 {
				return true.into();
			}
			let (mut area, mut cloaked, mut name) = (RECT::default(), 0u32, [0u16; 32]);
			let _ = DwmGetWindowAttribute(window, DWMWA_CLOAKED, (&raw mut cloaked).cast(), size_of_val(&cloaked) as u32);
			let sized = GetWindowRect(window, &mut area).is_ok() && area.right > area.left && area.bottom > area.top;
			let length = GetClassNameW(window, &mut name) as usize;
			let desktop = matches!(String::from_utf16_lossy(&name[..length]).as_str(), "Progman" | "WorkerW");
			let process = process_of(window);
			if process != std::process::id() && sized && cloaked == 0 && !desktop {
				found.push((window.0 as isize, process));
			}
		}
		true.into()
	}
	let mut found = Vec::new();
	let _ = unsafe { EnumWindows(Some(visit), LPARAM(&raw mut found as isize)) };
	found
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn explorer_gets_the_right_wording() {
		let wording = |path: &str, folder| Opening::new(String::new(), path.into(), folder).wording();
		assert_eq!(wording("::{20D04FE0-3AEA-1069-A2D8-08002B30309D}", true), "shell:::{20D04FE0-3AEA-1069-A2D8-08002B30309D}");
		assert_eq!(wording(r"C:\桌面\资料", true), r"C:\桌面\资料\");
		assert_eq!(wording(r"C:\", true), r"C:\");
		assert_eq!(wording(r"C:\桌面\说明.txt", false), r"C:\桌面\说明.txt");
	}

	#[test]
	fn a_program_covers_its_own_folder() {
		let system = Path::new(r"C:\Windows");
		let target = |exe: &str| Target { exe: Some(exe.into()), package: None, plain: true };
		let app = target(r"D:\软件\编辑器\Update.exe");
		assert!(app.covers(Path::new(r"d:\软件\编辑器\app-1.0\编辑器.exe"), system));
		assert!(!app.is(Path::new(r"D:\软件\编辑器\app-1.0\编辑器.exe")));
		assert!(!app.covers(Path::new(r"D:\软件\编辑器二\编辑器.exe"), system));
		let note = target(r"C:\Windows\System32\notepad.exe");
		assert!(note.covers(Path::new(r"C:\WINDOWS\system32\Notepad.exe"), system));
		assert!(!note.covers(Path::new(r"C:\Windows\System32\cmd.exe"), system));
		let store = Target { exe: None, package: Some("Contoso.Notes_abc123".into()), plain: true };
		assert!(store.is(Path::new(r"C:\Program Files\WindowsApps\Contoso.Notes_1.2.0.0_x64__abc123\Notes.exe")));
		assert!(!store.is(Path::new(r"C:\Program Files\WindowsApps\Contoso.NotesPlus_1.2.0.0_x64__abc123\Notes.exe")));
	}

	#[test]
	fn it_stops_when_the_user_moves_on() {
		assert_eq!(decide(1.0, Some(7), 7, true, true), Step::Act);
		// 桌面在前台时按的回车，前台不归本程序管，等着就行。
		assert_eq!(decide(1.0, Some(7), 7, false, true), Step::Wait);
		assert_eq!(decide(1.0, None, 7, false, true), Step::Wait);
		assert_eq!(decide(1.0, Some(9), 7, true, false), Step::Adopt);
		assert_eq!(decide(1.0, Some(9), 7, true, true), Step::Stop);
		assert_eq!(decide(1.0, Some(9), 7, false, false), Step::Stop);
		assert_eq!(decide(16.0, Some(7), 7, true, true), Step::Stop);
	}
}
