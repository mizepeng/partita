//! 格律的 Rust 版。编译出来的程序不碰正式版的数据和系统设置，叫 `MyDesktop.exe` 的才当作安装好的，见 [`single::installed`]。
#![windows_subsystem = "windows"]

mod acrylic;
mod align;
mod ambience;
mod app;
mod ask;
mod autostart;
mod background;
mod badges;
mod bc7;
mod blocks;
mod bundled;
mod clock;
mod collate;
mod content;
mod demo;
mod desktop;
mod digest;
mod disk;
mod edition;
mod entries;
mod everything;
mod explorer_menu;
mod files;
mod film;
mod finder;
mod flight;
mod forward;
mod frame;
mod gpu;
mod guard;
mod guides;
mod hello;
mod helper;
mod hook;
mod hotkey;
mod index;
mod isolate;
mod jobs;
mod keys;
mod launch;
mod live;
mod loose;
mod marquee;
mod menu;
mod metrics;
mod mirror;
mod model;
mod moment;
mod motion;
mod operate;
mod panel;
mod password;
mod pinyin;
mod placement;
mod plans;
mod preview;
mod privacy;
mod registry;
mod scene;
mod reader;
mod replace;
mod rescue;
mod score;
mod screen;
mod search;
// 写好了还没有全部接上，接完再去掉。
mod settings;
mod single;
mod skin;
mod smear;
mod snapshot;
mod sorting;
mod sponsor;
mod text;
mod tip;
mod tools;
mod transfer;
mod trial;
mod ui;
mod update;
mod usage;
mod verbs;
mod viewer;
mod wallpaper;
mod wisp;

use std::path::PathBuf;
use std::process::ExitCode;
use std::time::Duration;

use app::{Act, Expect, Options, Step, Takeover};
use plans::*;
use live::{Source, State};
use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE, COINIT_MULTITHREADED, CoInitializeEx};
use windows::Win32::UI::HiDpi::{DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetProcessDpiAwarenessContext};

/// 在隔离桌面上运行时最长等多久。
const ISOLATED_TIMEOUT_MS: u32 = 15 * 60 * 1000;

fn main() -> ExitCode {
	// 进程时间从这里算起。
	metrics::process_age();
	if tools::stand_in::serve() {
		return ExitCode::SUCCESS;
	}
	// 安装程序还没有让正在运行的退出，只看能不能用，什么都不动。
	if let Some(code) = check_install() {
		return code;
	}
	if single::installed() {
		trial::forget();
	}
	// 文件名可能不是合法的 Unicode，那时用 `args_os` 另取。
	let mut arguments: Vec<String> = std::env::args_os().skip(1).map(|a| a.to_string_lossy().into_owned()).collect();
	if arguments.first().is_some_and(|a| a == "--floor") {
		let _ = unsafe { SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) };
		return report(arguments.get(1).map_or(Ok(()), |event| isolate::floor(event)));
	}
	if arguments.first().is_some_and(|a| a == "--isolated") {
		arguments.remove(0);
		// 带空格的参数要加引号，才能原样传给隔离桌面上的进程。
		let quoted: Vec<String> = arguments.iter().map(|a| if a.contains(' ') { format!("\"{a}\"") } else { a.clone() }).collect();
		return match isolate::run(&quoted.join(" "), ISOLATED_TIMEOUT_MS) {
			Ok(0) => ExitCode::SUCCESS,
			_ => ExitCode::FAILURE,
		};
	}
	if arguments.first().is_some_and(|a| a == "--inspect") {
		// 只读：看另一个进程的内存构成，以及本程序会放在哪个窗口下面。
		let _ = metrics::open_log(&default_log());
		metrics::log(app::describe_place());
		return report(arguments.get(1).and_then(|id| id.parse().ok()).map_or(Ok(()), |id| {
			metrics::log(format_args!("进程 {id}：{}", metrics::inspect(id)?));
			Ok(())
		}));
	}
	if arguments.first().is_some_and(|a| a == explorer_menu::ARGUMENT) {
		return serve_explorer_menu(&arguments[1..]);
	}
	if let Some("--shell-helper") = arguments.first().map(String::as_str) {
		return serve();
	}
	if arguments.first().is_some_and(|a| a == trial::CHECK) {
		return if trial::check(arguments.get(1).map(String::as_str)).unwrap_or(false) { ExitCode::SUCCESS } else { ExitCode::FAILURE };
	}
	if let Some(mode @ ("--menu" | "--operate" | "--ask" | "--open" | "--panel" | "--search" | "--fake-search" | "--forward" | "--switch-autostart" | "--settle-autostart" | "--decode" | "--preview" | viewer::borrow::ARGUMENT | "--launch" | "--launch-peek" | "--update" | rescue::ARGUMENT)) = arguments.first().map(String::as_str) {
		return serve_job(mode, &arguments[1..]);
	}
	if let Some(mode @ ("--desktop" | "--stand-in" | "--hold-desktop")) = arguments.first().map(String::as_str) {
		return serve_desktop(mode);
	}
	let Parsed { mut options, log: log_path, made, check_desktop, check_takeover, check_trial, check_rescue, trial, start, language } = match parse(&arguments) {
		Ok(parsed) => parsed,
		Err(unknown) => {
			let _ = metrics::open_log(&default_log());
			metrics::log(format_args!("不认识的参数：{unknown}"));
			return ExitCode::FAILURE;
		}
	};
	if let Some((exe, home)) = &trial {
		trial::begin(exe, home);
	}
	if matches!(check_takeover, Some((_, Suite::Update | Suite::Switch))) || check_rescue.is_some() {
		edition::pretend(app::CURRENT);
	}
	trial::take_charge();
	if log_path.ends_with(single::LOG) {
		metrics::turn_log(&log_path);
	}
	// 测量和检查没有日志就没有意义，安装好的程序照常启动。
	if metrics::open_log(&log_path).is_err() && !single::installed() {
		return ExitCode::FAILURE;
	}
	// 日志里没有的话，意外退出时什么也查不到。
	std::panic::set_hook(Box::new(|info| {
		metrics::log(format_args!("意外退出：{info}"));
		if std::thread::current().name() == Some("main") {
			trial::give_up(false);
			rescue::finish(false);
		}
	}));
	metrics::log(format_args!("---- 启动，参数：{}", arguments.join(" ")));
	metrics::log(format_args!("版本 {}，Windows {}，{}管理员身份", edition::Version::own(), clock::windows_version(), if app::elevated() { "" } else { "不是" }));
	unsafe {
		let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
		if CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE).is_err() {
			return ExitCode::FAILURE;
		}
	}
	// 读到配置以前先用这种，之后按配置里的。
	text::set_language(language.unwrap_or_else(text::system_language));
	if let Some(takeover) = &mut options.takeover {
		takeover.language = language;
	}
	// 占着这份数据，到退出为止。
	let _claim = match options.takeover.as_ref().map(|t| t.data.clone()) {
		None => None,
		Some(data) => match start_alone(&data, start, &arguments, &mut options.tasks) {
			Ok(claim) => Some(claim),
			Err(code) => return code,
		},
	};
	if let Some(folder) = made {
		return match demo::create(&folder) {
			Ok(()) => {
				metrics::log(format_args!("测试文件夹已生成：{}", folder.display()));
				ExitCode::SUCCESS
			}
			Err(error) => {
				metrics::log(format_args!("生成测试文件夹失败：{error}"));
				ExitCode::FAILURE
			}
		};
	}
	if let Some(root) = check_desktop {
		if desktop::host::on_real_desktop() {
			metrics::log("接管桌面的检查只能在隔离桌面上跑，前面要加 --isolated");
			return ExitCode::FAILURE;
		}
		return match demo::create_desktop(&root).map(|_| desktop::check::run(&root)) {
			Ok(Ok(true)) => ExitCode::SUCCESS,
			Ok(Ok(false)) => ExitCode::FAILURE,
			Ok(Err(error)) => report(Err(error)),
			Err(error) => {
				metrics::log(format_args!("生成假桌面失败：{error}"));
				ExitCode::FAILURE
			}
		};
	}
	if let Some(root) = check_rescue {
		if desktop::host::on_real_desktop() {
			metrics::log("启动失败的检查只能在隔离桌面上跑，前面要加 --isolated");
			return ExitCode::FAILURE;
		}
		return if app::check_rescue(&root) { ExitCode::SUCCESS } else { ExitCode::FAILURE };
	}
	if let Some(root) = check_trial {
		if desktop::host::on_real_desktop() {
			metrics::log("试用的检查只能在隔离桌面上跑，前面要加 --isolated");
			return ExitCode::FAILURE;
		}
		return if trial::check::run(&root) { ExitCode::SUCCESS } else { ExitCode::FAILURE };
	}
	if let Some((root, suite)) = check_takeover {
		if desktop::host::on_real_desktop() {
			metrics::log("接管桌面的检查只能在隔离桌面上跑，前面要加 --isolated");
			return ExitCode::FAILURE;
		}
		let prepared = match suite {
			Suite::Takeover | Suite::Free | Suite::Trial => app::prepare(&root, suite == Suite::Free),
			Suite::Glassy => app::prepare_glassy(&root),
			Suite::Fences | Suite::Commands | Suite::Displays | Suite::Operations | Suite::Drops | Suite::Disks | Suite::Layers | Suite::Together | Suite::Cells | Suite::Badges => app::prepare_fences(&root),
			Suite::Carries => app::prepare_carries(&root),
			Suite::Marks => app::prepare_marks(&root),
			Suite::Appearance => app::prepare_appearance(&root),
			Suite::Effects => app::prepare_effects(&root),
			Suite::Settings => app::prepare_settings(&root),
			Suite::Dialogs => app::prepare_dialogs(&root),
			Suite::Studio => app::prepare_studio(&root),
			Suite::Welcome => app::prepare_welcome(&root),
			Suite::Peek => app::prepare_peek(&root),
			Suite::Finder => app::prepare_finder(&root),
			Suite::Privacy => app::prepare_privacy(&root),
			Suite::Locks => app::prepare_locks(&root),
			Suite::Preview => app::prepare_preview(&root),
			Suite::Tools => app::prepare_tools(&root),
			Suite::About => app::prepare_about(&root),
			Suite::Idle => app::prepare_idle(&root),
			Suite::Explorer => app::prepare_explorer(&root),
			Suite::Update => app::prepare_update(&root),
			Suite::Switch => app::prepare_switch(&root),
			Suite::Stack => app::prepare_stack(&root),
			Suite::Sort => app::prepare_sort(&root),
			Suite::Align => app::prepare_align(&root),
			Suite::Find => app::prepare_find(&root),
			Suite::Coat => app::prepare_coat(&root),
			Suite::Lost => app::prepare_lost(&root),
			Suite::Busy => app::prepare_busy(&root),
			Suite::Aloft => app::prepare_aloft(&root),
			Suite::Reader => app::prepare_reader(&root),
			Suite::Icons => app::prepare_icons(&root),
			Suite::Global => app::prepare_global(&root),
			Suite::Browse => app::prepare_browse(&root),
			Suite::Details => app::prepare_details(&root),
			Suite::Organize => app::prepare_organize(&root),
			Suite::Keyboard => app::prepare_keyboard(&root),
		};
		match prepared {
			Ok(takeover) => options.takeover = Some(Takeover { language: language.or(takeover.language), ..takeover }),
			Err(error) => return report(Err(error)),
		}
		// 给了别的步骤就只在接管以后做那些。
		let own = std::mem::take(&mut options.steps);
		options.steps = match suite {
			_ if !own.is_empty() => app::settled().into_iter().chain(own).collect(),
			Suite::Takeover | Suite::Free | Suite::Glassy => app::takeover(suite == Suite::Free),
			Suite::Fences => app::fences(),
			Suite::Commands => app::commands(),
			Suite::Browse => app::browse(),
			Suite::Displays => app::displays(),
			Suite::Details => app::details(),
			Suite::Organize => app::organize(),
			Suite::Keyboard => app::keyboard(),
			Suite::Operations => app::operations(),
			Suite::Disks => app::disks(),
			Suite::Lost => app::lost(),
			Suite::Busy => app::busy(),
			Suite::Aloft => app::aloft(),
			Suite::Reader => app::read_aloud(),
			Suite::Drops => app::drops(),
			Suite::Carries => app::carries(),
			Suite::Layers => app::layers(),
			Suite::Together => app::together(),
			Suite::Cells => app::free_cells(),
			Suite::Marks => app::marks(),
			Suite::Appearance => app::appearance(),
			Suite::Effects => app::effects(),
			Suite::Settings => app::settings_window(),
			Suite::Dialogs => app::dialogs(),
			Suite::Studio => app::studio(),
			Suite::Welcome => app::welcome(),
			Suite::Peek => app::peek_and_search(),
			Suite::Finder => app::finder_search(),
			Suite::Privacy => app::privacy(),
			Suite::Locks => app::locks(),
			Suite::Preview => app::file_preview(),
			Suite::Tools => app::third_party(),
			Suite::About => app::about_page(),
			Suite::Idle => app::idling(),
			Suite::Explorer => app::explorer(),
			Suite::Update => app::updating(),
			Suite::Switch => app::switching(),
			Suite::Stack => app::stacking(),
			Suite::Sort => app::sorting_by_kind(),
			Suite::Align => app::aligning(),
			Suite::Find => app::setting_search(),
			Suite::Coat => app::window_looks(),
			Suite::Icons => app::icon_layout(),
			Suite::Trial => app::trying(),
			Suite::Badges => app::badges(),
			Suite::Global => app::global(),
		};
		let result = report(app::run(options));
		trial::give_up(result == ExitCode::SUCCESS);
		return if app::restored() && app::passed() { result } else { ExitCode::FAILURE };
	}
	if options.steps.is_empty() {
		// 手动使用时满 4 分钟自己记一次内存，不用专门等着测。
		options.steps.extend([Step::Until(240.0), Step::Memory("启动后第二次")]);
	}
	let result = report(app::run(options));
	trial::give_up(result == ExitCode::SUCCESS);
	rescue::finish(result == ExitCode::SUCCESS);
	if app::passed() { result } else { ExitCode::FAILURE }
}

/// 安装程序换文件以前，用解压出来的新版看能不能在这台电脑上运行，后面跟着约定的版本。
const INSTALL_CHECK: &str = "--install-check";
/// 参数的写法或者意思变了就加一。
const INSTALL_AGREEMENT: &str = "1";
/// 最多看这么久，显卡驱动卡住时也要自己结束。
const INSTALL_PATIENCE: Duration = Duration::from_secs(20);

/// 安装程序没有装成，把原来的重新打开时带的参数。
const INSTALL_FAILED: &str = "--install-failed";

/// 是安装程序来问的就回答它：建得出显卡设备才返回零。
fn check_install() -> Option<ExitCode> {
	let mut arguments = std::env::args_os().skip(1);
	arguments.next().filter(|a| a == INSTALL_CHECK)?;
	if arguments.next().is_none_or(|a| a != INSTALL_AGREEMENT) {
		return Some(ExitCode::FAILURE);
	}
	let (sender, receiver) = std::sync::mpsc::channel();
	std::thread::spawn(move || sender.send(trial::renders()));
	match receiver.recv_timeout(INSTALL_PATIENCE) {
		Ok(Ok(())) => Some(ExitCode::SUCCESS),
		Ok(Err(_)) => Some(ExitCode::FAILURE),
		// 线程还卡在驱动里，正常返回会等它。
		Err(_) => std::process::exit(1),
	}
}

fn report(result: windows::core::Result<()>) -> ExitCode {
	match result {
		Ok(()) => ExitCode::SUCCESS,
		Err(error) => {
			metrics::log(format_args!("出错退出：{error}"));
			ExitCode::FAILURE
		}
	}
}

/// 没有指明日志时写在哪里。安装好的程序写在数据文件夹里，它自己的文件夹不能写。
fn default_log() -> PathBuf {
	single::home().map_or_else(|| std::env::current_exe().unwrap_or_default().with_file_name("rust-desktop.log"), |home| home.join(single::LOG))
}

/// 右键菜单的服务进程的入口，由 Windows 按扩展包的清单启动。
fn serve_explorer_menu(arguments: &[String]) -> ExitCode {
	if arguments.first().is_some_and(|a| a == "--offer") {
		if let Some(path) = arguments.get(2) {
			let _ = metrics::open_log(path.as_ref());
		}
		return report(explorer_menu::offer());
	}
	let _ = metrics::open_log(&default_log());
	report(explorer_menu::serve())
}

/// 辅助进程的入口。结果都从管道或退出码交回去，不写日志。
fn serve() -> ExitCode {
	unsafe {
		let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
		if CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE).is_err() {
			return ExitCode::FAILURE;
		}
	}
	if helper::serve().is_ok() { ExitCode::SUCCESS } else { ExitCode::FAILURE }
}

/// 右键菜单、对话框和文件操作的子进程的入口，要做什么从标准输入读。
fn serve_job(mode: &str, arguments: &[String]) -> ExitCode {
	if let [.., flag, path] = arguments
		&& flag == "--log"
	{
		let _ = metrics::open_log(path.as_ref());
	}
	let _ = unsafe { SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) };
	keep_output();
	if mode == "--menu" {
		return report(menu::serve());
	}
	if mode == "--switch-autostart" || mode == "--settle-autostart" {
		let act = if mode == "--switch-autostart" { autostart::serve } else { autostart::settle };
		return report(unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE) }.ok().and_then(|()| act()));
	}
	if mode == "--forward" {
		return report(forward::serve());
	}
	if mode == "--search" {
		return report(unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE) }.ok().and_then(|()| finder::serve()));
	}
	if mode == "--fake-search" {
		return report(finder::serve_stand_in(arguments));
	}
	if mode == "--open" {
		return report(unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE) }.ok().and_then(|()| launch::serve()));
	}
	if mode == "--ask" {
		return report(unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE) }.ok().and_then(|()| ask::serve()));
	}
	if mode == "--panel" {
		return report(unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE) }.ok().and_then(|()| panel::serve()));
	}
	if mode == "--preview" {
		return report(unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE) }.ok().and_then(|()| viewer::serve()));
	}
	if mode == viewer::borrow::ARGUMENT {
		return report(unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.ok().and_then(|()| viewer::borrow::graph::serve()));
	}
	if mode == "--decode" {
		return report(unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.ok().and_then(|()| preview::worker::serve()));
	}
	if mode == "--launch" {
		return report(unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE) }.ok().and_then(|()| launch::serve_program()));
	}
	if mode == "--update" {
		return report(unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE) }.ok().and_then(|()| update::serve()));
	}
	if mode == rescue::ARGUMENT {
		return report(unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE) }.ok().and_then(|()| rescue::dialog::serve(arguments)));
	}
	if mode == tools::peek::LAUNCHER {
		return report(arguments.first().map_or(Ok(()), |name| tools::peek::serve(name)));
	}
	// 剪贴板要用到 OLE。
	report(unsafe { windows::Win32::System::Ole::OleInitialize(None) }.and_then(|()| operate::serve()))
}

/// 标准输出不传给再启动的程序。不然它们开着的时候，主程序会一直以为这个进程还有话说。
fn keep_output() {
	use std::os::windows::io::AsRawHandle;
	let output = windows::Win32::Foundation::HANDLE(std::io::stdout().as_raw_handle());
	let _ = unsafe { windows::Win32::Foundation::SetHandleInformation(output, windows::Win32::Foundation::HANDLE_FLAG_INHERIT.0, windows::Win32::Foundation::HANDLE_FLAGS(0)) };
}

/// 桌面助手和测试用的替身桌面的入口。后面依次是日志和各自的路径。
fn serve_desktop(mode: &str) -> ExitCode {
	let mut rest = std::env::args_os().skip(2).map(PathBuf::from);
	let _ = metrics::open_log(&rest.next().unwrap_or_else(default_log));
	unsafe {
		let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
	}
	let (first, second) = (rest.next(), rest.next());
	report(match (mode, first, second) {
		("--desktop", None, _) => desktop::agent::serve(desktop::view::Source::Explorer),
		("--desktop", Some(bridge), _) => desktop::agent::serve(desktop::view::Source::StandIn(bridge)),
		("--hold-desktop", Some(bridge), _) => {
			desktop::check::hold(&bridge);
			Ok(())
		}
		(_, Some(folder), Some(bridge)) => {
			let free = std::env::args().any(|a| a == "--free");
			unsafe { windows::Win32::System::Ole::OleInitialize(None) }.and_then(|()| desktop::stand_in::serve(&folder, &bridge, !free))
		}
		_ => Err(windows::Win32::Foundation::E_INVALIDARG.into()),
	})
}

/// 用真的数据启动时怎么启动。
#[derive(Clone, Copy, Default, PartialEq)]
enum Start {
	#[default]
	Plain,
	/// 开机时由跳板启动的，已经有实例在运行就什么也不做。
	Automatic,
	/// 计划任务启动的跳板。
	Launcher,
	/// 等上一个实例退出以后接着开。
	Again,
	/// 试用版结束以后由它打开的，或者没有装成时由安装程序打开的，已经有实例在运行同样什么也不做。
	Returned,
}

/// 等上一个实例退出最多这么多秒。
const HANDOVER: f64 = 20.0;

/// 占住这份数据。已经有实例在用时把要做的事交给它，返回本进程的退出码。
fn start_alone(data: &std::path::Path, start: Start, arguments: &[String], tasks: &mut Vec<single::Task>) -> Result<single::Claim, ExitCode> {
	if start == Start::Launcher {
		let rest: Vec<String> = arguments.iter().map(|a| if a == autostart::LAUNCHER { autostart::STARTED.to_owned() } else { autostart::quote(a) }).collect();
		autostart::launch(&rest.join(" "), || single::is_running(data));
		return Err(ExitCode::SUCCESS);
	}
	let exit = tasks.contains(&single::Task::Order(single::Order::Exit));
	if exit && single::installed() {
		return Err(make_way(data));
	}
	let claimed = single::claim(data, if start == Start::Again { HANDOVER } else { 0.0 }).map_err(|error| report(Err(error)))?;
	if let Some(claim) = claimed {
		if exit {
			metrics::log("没有实例在运行，不用退出");
			return Err(ExitCode::SUCCESS);
		}
		if single::installed() {
			trial::end_preview(data);
			if rescue::due(data) {
				drop(claim);
				rescue::open(data);
				return Err(ExitCode::SUCCESS);
			}
			rescue::begin(data);
		}
		// 替身桌面只有检查用得到，隔离桌面上不能去接管。
		if !desktop::host::on_real_desktop() {
			rescue::finish(false);
			metrics::log("接管桌面只能在真实桌面上做，隔离桌面上请用各项检查");
			return Err(ExitCode::FAILURE);
		}
		let gone = trial::official().map_or_else(|| !single::crowded(), trial::wait_for_official);
		if !gone {
			metrics::log("正式版还在运行，不接管桌面");
			ask::say(text::quit_installed_first());
			return Err(ExitCode::FAILURE);
		}
		return Ok(claim);
	}
	if matches!(start, Start::Automatic | Start::Returned) {
		metrics::log("已经在运行，不用再做什么");
		return Err(ExitCode::SUCCESS);
	}
	if tasks.is_empty() {
		tasks.push(single::Task::Order(single::Order::Settings));
	}
	for task in tasks.iter() {
		if !single::hand_over(data, task) {
			metrics::log(format_args!("已经在运行的实例没有接下这件事：{task:?}"));
			if desktop::host::on_real_desktop() {
				ask::say(text::not_responding());
			}
			return Err(ExitCode::FAILURE);
		}
	}
	metrics::log("已经交给正在运行的实例");
	if exit && single::claim(data, HANDOVER).ok().flatten().is_none() {
		metrics::log("等了很久，正在运行的实例还没有退出");
		return Err(ExitCode::FAILURE);
	}
	Err(ExitCode::SUCCESS)
}

/// 安装程序升级、卸载以前调用：让正在运行的都退出，等它们恢复桌面图标、放开文件。WPF 版也听得懂。
fn make_way(data: &std::path::Path) -> ExitCode {
	single::broadcast(single::Order::Exit);
	let claim = single::claim(data, HANDOVER).ok().flatten();
	let own = std::env::current_exe().unwrap_or_default();
	let name = own.file_name().unwrap_or_default().to_string_lossy().into_owned();
	// 隔离桌面上是在检查，真的那一份可能正在用，不能动它。
	let closed = if desktop::host::on_real_desktop() { single::close_others(&name, 3.0) } else { single::close_under(own.parent().unwrap_or(&own), &name, 3.0) };
	metrics::log(format_args!("安装程序要换文件：{}，直接结束了 {closed} 个进程", if claim.is_some() { "正在运行的都已退出" } else { "等了很久还有没退出的" }));
	// 试用版用着安装文件夹里的搜索组件，也要退出。这时还占着数据，它不会又打开正式版。
	trial::end_preview(data);
	ExitCode::SUCCESS
}

struct Parsed {
	options: Options,
	log: PathBuf,
	/// 只生成测试文件夹，不启动原型。
	made: Option<PathBuf>,
	/// 只检查桌面助手，参数是要新建的测试目录。
	check_desktop: Option<PathBuf>,
	/// 在隔离桌面和替身桌面上检查什么，在哪个文件夹里。
	check_takeover: Option<(PathBuf, Suite)>,
	/// 检查试用怎么开始、怎么结束，在哪个文件夹里。
	check_trial: Option<PathBuf>,
	/// 检查连着启动失败时的提示，在哪个文件夹里。
	check_rescue: Option<PathBuf>,
	/// 从正式版里点了试用：正式版的程序和数据文件夹。
	trial: Option<(PathBuf, PathBuf)>,
	start: Start,
	/// 指定的界面语言，开发和测试用。
	language: Option<text::Language>,
}

/// 接管桌面以后的几套检查。
#[derive(Clone, Copy, PartialEq)]
enum Suite {
	/// 图标的接管和恢复。
	Takeover,
	/// 同上，关着自动排列。
	Free,
	/// 同第一种，分区用液态玻璃，量内存和漏帧用。
	Glassy,
	/// 分区本身的操作。
	Fences,
	/// 菜单里的命令。
	Commands,
	/// 子文件夹和筛选。
	Browse,
	Displays,
	/// 玻璃的动效和五线谱装饰。
	Effects,
	Settings,
	Dialogs,
	Studio,
	Welcome,
	/// 速览和搜索框。
	Peek,
	Finder,
	/// 隐私模式和悬停提示。
	Privacy,
	/// 分区密码锁。
	Locks,
	Preview,
	/// 第三方的预览工具。
	Tools,
	Details,
	Organize,
	/// 键盘、框选和点选。
	Keyboard,
	/// 改名、删除、剪贴板和新建文件夹。
	Operations,
	/// 拖到图标上、建快捷方式和拖动的预览图。
	Drops,
	Carries,
	/// Windhawk 模组放的磁盘图标。
	Disks,
	Lost,
	/// 处理器被别的程序占满。
	Busy,
	/// 浮在应用上面的液态玻璃。
	Aloft,
	Reader,
	/// 窗口层级、点击浮起和让位。
	Layers,
	/// 框选分区、一起移动。
	Together,
	/// 分区里的自由摆放。
	Cells,
	/// 高亮、展开完整名称、从图标添加规则。
	Marks,
	Appearance,
	Badges,
	/// 双击隐藏、框选新建、托盘、命令行和通知。
	Global,
	/// 「关于」页：赞助版和更新。
	About,
	/// 没有人动它的时候不占处理器。
	Idle,
	/// 资源管理器右键菜单里的子菜单。
	Explorer,
	/// 自动更新。
	Update,
	/// 从经典版换过来的第一次启动，和换回经典版。
	Switch,
	/// 吸附的提示线，一次排好几个分区。
	Align,
	Icons,
	/// 从正式版里试用时的界面。
	Trial,
	/// 设置窗口里的搜索。
	Find,
	/// 设置窗口自己的外观。
	Coat,
	/// 画面里谁盖着谁。
	Stack,
	/// 按类型排序。
	Sort,
}

impl Suite {
	/// 命令行里的写法对应哪一套检查。
	fn named(argument: &str) -> Option<Self> {
		Some(match argument {
			"--check-takeover" => Self::Takeover,
			"--check-takeover-free" => Self::Free,
			"--check-takeover-glass" => Self::Glassy,
			"--check-fences" => Self::Fences,
			"--check-commands" => Self::Commands,
			"--check-browse" => Self::Browse,
			"--check-displays" => Self::Displays,
			"--check-details" => Self::Details,
			"--check-keyboard" => Self::Keyboard,
			"--check-operations" => Self::Operations,
			"--check-drops" => Self::Drops,
			"--check-carries" => Self::Carries,
			"--check-disks" => Self::Disks,
			"--check-lost" => Self::Lost,
			"--check-busy" => Self::Busy,
			"--check-aloft" => Self::Aloft,
			"--check-reader" => Self::Reader,
			"--check-layers" => Self::Layers,
			"--check-together" => Self::Together,
			"--check-cells" => Self::Cells,
			"--check-marks" => Self::Marks,
			"--check-appearance" => Self::Appearance,
			"--check-effects" => Self::Effects,
			"--check-settings" => Self::Settings,
			"--check-dialogs" => Self::Dialogs,
			"--check-studio" => Self::Studio,
			"--check-welcome" => Self::Welcome,
			"--check-peek" => Self::Peek,
			"--check-finder" => Self::Finder,
			"--check-privacy" => Self::Privacy,
			"--check-locks" => Self::Locks,
			"--check-preview" => Self::Preview,
			"--check-tools" => Self::Tools,
			"--check-badges" => Self::Badges,
			"--check-global" => Self::Global,
			"--check-organize" => Self::Organize,
			"--check-about" => Self::About,
			"--check-idle" => Self::Idle,
			"--check-explorer" => Self::Explorer,
			"--check-update" => Self::Update,
			"--check-switch" => Self::Switch,
			"--check-align" => Self::Align,
			"--check-find" => Self::Find,
			"--check-coat" => Self::Coat,
			"--check-stack" => Self::Stack,
			"--check-sort" => Self::Sort,
			"--check-icons" => Self::Icons,
			"--check-trial-window" => Self::Trial,
			_ => return None,
		})
	}
}

fn parse(arguments: &[String]) -> Result<Parsed, String> {
	let mut options = Options { fences: scene::FENCES.len(), ..Default::default() };
	let mut log = None;
	let mut made = None;
	let mut check_desktop = None;
	let mut check_takeover = None;
	let mut check_trial = None;
	let mut check_rescue = None;
	let mut trial = None;
	let mut start = Start::default();
	let mut language = None;
	let mut rest = arguments.iter();
	while let Some(argument) = rest.next() {
		let mut value = || rest.next().ok_or_else(|| argument.clone());
		match argument.as_str() {
			"--on-isolated-desktop" => options.isolated = true,
			"--fences" => options.fences = value()?.parse::<usize>().map_err(|_| argument.clone())?.clamp(1, scene::FENCES.len()),
			"--folder" => options.folder = Some(std::path::absolute(value()?).map_err(|_| argument.clone())?),
			"--make-folder" => made = Some(std::path::absolute(value()?).map_err(|_| argument.clone())?),
			name if Suite::named(name).is_some() => {
				let suite = Suite::named(name).expect("刚看过");
				check_takeover = Some((std::path::absolute(value()?).map_err(|_| argument.clone())?, suite));
			}
			"--data" => options.takeover = Some(Takeover { data: std::path::absolute(value()?).map_err(|_| argument.clone())?, source: desktop::view::Source::Explorer, language: None }),
			"--lang" => {
				language = Some(match value()?.to_lowercase().as_str() {
					"zh" => text::Language::Chinese,
					"en" => text::Language::English,
					_ => return Err(argument.clone()),
				});
			}
			"--command" => match single::Order::parse(value()?) {
				Some(order) => options.tasks.push(single::Task::Order(order)),
				// 右键菜单扩展包可能比程序新，带来的命令这里没有，照常启动，和 WPF 版一样。
				None if single::installed() => {}
				None => return Err(argument.clone()),
			},
			// 后面的都是文件夹。
			"--map-folder" | "--smart-folder" => {
				let folders = rest.by_ref().map(|f| std::path::absolute(f).map_err(|_| argument.clone())).collect::<Result<Vec<_>, _>>()?;
				options.tasks.push(single::Task::Folders(argument == "--smart-folder", folders));
			}
			autostart::STARTED => start = Start::Automatic,
			autostart::LAUNCHER => start = Start::Launcher,
			"--restart" => start = Start::Again,
			trial::RETURNED => {
				options.crashed = value()? == trial::CRASHED;
				if start == Start::Plain {
					start = Start::Returned;
				}
			}
			INSTALL_FAILED => {
				options.install_failed = true;
				if start == Start::Plain {
					start = Start::Returned;
				}
			}
			"--check-trial" => check_trial = Some(std::path::absolute(value()?).map_err(|_| argument.clone())?),
			"--check-rescue" => check_rescue = Some(std::path::absolute(value()?).map_err(|_| argument.clone())?),
			"--trial" => trial = Some((value()?.into(), value()?.into())),
			"--check-desktop" => check_desktop = Some(std::path::absolute(value()?).map_err(|_| argument.clone())?),
			"--log" => log = Some(value()?.into()),
			"--sketches" => options.sketches = Some(value()?.into()),
			"--frames" => options.frame_file = Some(value()?.into()),
			"--wait" => options.steps.push_back(Step::Wait(value()?.parse().map_err(|_| argument.clone())?)),
			"--drag" => options.steps.extend([Step::Wait(1.0), Step::Drag(0, 8.0, 250.0), Step::Wait(0.5), Step::Quit]),
			"--split" => options.split = true,
			"--stages" => options.stages = true,
			"--driver-threads" => options.device.driver_threads = true,
			"--warp" => options.device.warp = true,
			"--full-glass" => options.device.full_glass = true,
			"--glass-file" => options.device.glass_file = Some(std::path::absolute(value()?).map_err(|_| argument.clone())?),
			"--glass-size" => options.device.glass_size = Some(value()?.parse().ok().filter(|p| settings::glass::GlassQuality::SIZES.contains(p)).ok_or_else(|| argument.clone())?),
			"--measure" => options.steps.extend(measure(10.0, 60.0, 5.0).into_iter().chain([Step::Quit])),
			"--measure-long" => options.steps.extend(measure(10.0, 60.0, 5.0).into_iter().chain(settle(10.0, 60.0, 240.0)).chain([Step::Quit])),
			"--quick" => options.steps.extend(measure(3.0, 16.0, 1.0).into_iter().chain(settle(1.0, 5.0, 30.0)).chain([Step::Quit])),
			"--bench" => options.steps.extend([Step::Wait(0.5), Step::Bench(300), Step::Quit]),
			"--memory" => options.steps.extend(memory()),
			"--check" => options.steps.extend(check()),
			"--live" => {
				options.live = Some(match value()?.as_str() {
					"off" => Source::Off,
					"desktop" => Source::Desktop,
					"missing" => Source::Missing,
					"moving" => Source::Moving,
					"sixty" => Source::Sixty,
					"still" => Source::Still,
					_ => return Err(argument.clone()),
				});
			}
			"--live-interval" => options.live_interval = Some(value()?.parse().map(Duration::from_micros).map_err(|_| argument.clone())?),
			"--play" => options.steps.extend([Step::Loaded(20.0), Step::Expect(Expect::Live(State::Playing), 3.0), Step::Play(25.0), Step::Quit]),
			"--play-parts" => {
				// 分区越压越多，看 CPU 跟着涨多少。
				options.steps.push_back(Step::Loaded(20.0));
				for step in [Step::Wait(0.0), Step::Drag(1, 4.0, 250.0), Step::Drag(0, 4.0, 600.0), Step::Roll(12)] {
					options.steps.extend([step, Step::Wait(1.0), Step::Play(8.0)]);
				}
				options.steps.push_back(Step::Quit);
			}
			"--live-memory" => {
				// 分区压在一起播放，再停止取景，看多占的有没有归还。
				options.steps.extend([Step::Loaded(20.0), Step::Drag(1, 2.0, 250.0), Step::Drag(0, 2.0, 600.0), Step::Roll(12), Step::Wait(3.0), Step::Memory("播放中")]);
				options.steps.extend([Step::Act(Act::Film(false)), Step::Expect(Expect::Live(State::Gone), 1.5), Step::Wait(1.0), Step::Memory("停止取景以后"), Step::Quit]);
			}
			"--check-live" => options.steps.extend(check_live()),
			"--same-glass" => options.steps.extend([Step::Loaded(20.0), Step::Expect(Expect::Live(State::Playing), 3.0), Step::Wait(0.5), Step::SameGlass, Step::Quit]),
			"--measure-live" => options.steps.extend(measure_live().into_iter().chain([Step::Quit])),
			"--measure-files" => options.steps.extend(measure_files(60.0, 6.0).into_iter().chain([Step::Quit])),
			"--measure-files-long" => options.steps.extend(measure_files(60.0, 6.0).into_iter().chain(settle(5.0, 60.0, 240.0)).chain([Step::Quit])),
			"--plain-priority" => options.plain_priority = true,
			"--drag-files" => options.steps.extend(drag_files().into_iter().chain([Step::Quit])),
			"--scroll-files" => options.steps.extend([Step::Loaded(20.0), Step::Wait(3.0), Step::Act(Act::Hover(0, 5)), Step::Scroll(40), Step::Wait(0.5), Step::Quit]),
			"--check-files" => options.steps.extend(check_files()),
			"--check-jobs" => options.steps.extend(check_jobs()),
			"--check-tabs" => options.steps.extend(check_tabs()),
			"--measure-tabs" => options.steps.extend(measure_tabs().into_iter().chain([Step::Quit])),
			"--snapshot-tabs" => options.steps.extend(snapshot_tabs(&PathBuf::from(value()?))),
			"--check-motion" => options.steps.extend(check_motion()),
			"--measure-motion" => options.steps.extend(measure_motion().into_iter().chain([Step::Quit])),
			"--snapshot-motion" => options.steps.extend([Step::Loaded(20.0), Step::Quiet(0.5, 0.1), Step::Poses(value()?.into()), Step::Quit]),
			"--time-menu" => options.steps.extend(time_menu()),
			"--measure-jobs" => options.steps.extend(measure_jobs(4096).into_iter().chain([Step::Quit])),
			// 只看内存时不复制大文件，免得占硬盘。
			"--measure-memory" => options.steps.extend(measure_jobs(1).into_iter().chain([Step::Quit])),
			"--measure-jobs-long" => options.steps.extend(measure_jobs(4096).into_iter().chain(settle(0.0, 60.0, 240.0)).chain([Step::Quit])),
			"--still" => {
				let path: PathBuf = value()?.into();
				options.steps.extend([Step::Snapshot(path), Step::Quit]);
			}
			"--snapshot" => {
				let path: PathBuf = value()?.into();
				// 拖到半路停下，让分区互相压住，好检查叠放。
				options.steps.extend([Step::Wait(0.5), Step::Drag(0, 0.45, 300.0), Step::Snapshot(path), Step::Quit]);
			}
			"--snapshot-files" => {
				let path: PathBuf = value()?.into();
				options.steps.extend(snapshot_files(path));
			}
			"--snapshot-live" => {
				// 几个分区压在一起以后换上新的一帧。这时下层只画了看得到的部分，和整块重画的应该一样。
				let state = |state| Step::Expect(Expect::Live(state), 3.0);
				options.steps.extend([Step::Loaded(20.0), Step::Drag(1, 0.45, 250.0), Step::Drag(0, 0.45, 600.0), Step::Drag(3, 0.45, 300.0)]);
				options.steps.extend([Step::Act(Act::Film(false)), state(State::Gone), Step::Act(Act::Film(true)), state(State::Playing)]);
				options.steps.extend([Step::Wait(0.5), Step::Snapshot(value()?.into()), Step::Quit]);
			}
			"--snapshot-bottom" => {
				// 分区放到屏幕最下面，看屏幕边缘的玻璃怎么取壁纸。
				let path = value()?.into();
				options.steps.extend([Step::Loaded(20.0), Step::Act(Act::DragBy(3, 0, 2000)), Step::Wait(0.3), Step::Act(Act::DragBy(4, -200, 2000)), Step::Wait(0.3)]);
				options.steps.extend([Step::Snapshot(path), Step::Quit]);
			}
			"--snapshot-drop" => {
				// 拖着文件停在分区上，看高亮。
				let path: PathBuf = value()?.into();
				let hold = |to| Step::Act(Act::Drop { from: 1, name: "山谷.zip", to, copy: false, release: false });
				let rolled = path.with_extension("rolled.png");
				options.steps.extend([Step::Loaded(20.0), hold(3), Step::Wait(0.3), Step::Snapshot(path)]);
				// 第一个分区卷起来以后再拖上去。
				options.steps.extend([Step::Roll(1), Step::Wait(0.5), hold(0), Step::Wait(0.3), Step::Snapshot(rolled), Step::Quit]);
			}
			// 别的版本可能带着这里不认识的参数打开它，照常启动，和 WPF 版一样。测量和检查时写错了要说出来。
			_ if single::installed() => {}
			_ => return Err(argument.clone()),
		}
	}
	// 安装好的程序不带参数就用默认位置的数据。
	if options.takeover.is_none()
		&& check_desktop.is_none()
		&& check_takeover.is_none()
		&& made.is_none()
		&& let Some(data) = single::home()
	{
		options.takeover = Some(Takeover { data, source: desktop::view::Source::Explorer, language: None });
	}
	// 换了数据文件夹，日志也跟着去。
	let own = || options.takeover.as_ref().filter(|_| single::installed()).map(|t| t.data.join(single::LOG));
	let log = log.or_else(own).unwrap_or_else(default_log);
	if single::installed()
		&& let Some(folder) = log.parent()
	{
		let _ = std::fs::create_dir_all(folder);
	}
	Ok(Parsed { options, log, made, check_desktop, check_takeover, check_trial, check_rescue, trial, start, language })
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn the_language_can_be_chosen() {
		let language = |text: &str| parse(&text.split(' ').map(str::to_owned).collect::<Vec<_>>()).ok().map(|p| p.language);
		assert_eq!(language("--measure"), Some(None));
		assert_eq!(language("--lang en"), Some(Some(text::Language::English)));
		assert_eq!(language("--lang ZH"), Some(Some(text::Language::Chinese)));
		assert_eq!(language("--lang fr"), None);
		assert_eq!(language("--lang"), None);
	}

	/// 安装程序没有装成时带的参数，照常启动，再告诉用户。
	#[test]
	fn a_failed_install_is_reported() {
		let started = |text: &str| parse(&text.split(' ').map(str::to_owned).collect::<Vec<_>>()).ok().map(|p| (p.start == Start::Returned, p.options.install_failed));
		assert_eq!(started("--install-failed"), Some((true, true)));
		assert_eq!(started("--install-failed --data D:\\数据"), Some((true, true)));
		assert_eq!(started("--data D:\\数据"), Some((false, false)));
	}

	/// 试用版开回来时带的参数，见 [`trial::RETURNED`]。
	#[test]
	fn coming_back_from_a_preview_is_understood() {
		let started = |text: &str| parse(&text.split(' ').map(str::to_owned).collect::<Vec<_>>()).ok().map(|p| (p.start == Start::Returned, p.start == Start::Again, p.options.crashed));
		assert_eq!(started("--trial-ended ok --data D:\\数据"), Some((true, false, false)));
		assert_eq!(started("--trial-ended crashed --data D:\\数据"), Some((true, false, true)));
		// 正式版没能打开试用版时重启自己，还是要等上一个退出。
		assert_eq!(started("--restart --trial-ended crashed"), Some((false, true, true)));
		assert_eq!(started("--没见过的"), None);
	}
}
