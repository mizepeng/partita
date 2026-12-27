//! 格律的 Rust 最小原型。用来量内存和拖动，不读写正式配置。
#![windows_subsystem = "windows"]

mod app;
mod bc7;
mod content;
mod demo;
#[allow(dead_code)]
mod desktop;
mod files;
mod film;
mod gpu;
mod helper;
mod isolate;
mod jobs;
mod live;
mod menu;
mod metrics;
mod model;
mod motion;
mod scene;
mod screen;
// 写好了还没有全部接上，接完再去掉。
#[allow(dead_code)]
mod settings;
mod snapshot;
#[allow(dead_code)]
mod text;
mod transfer;
mod wallpaper;

use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::Duration;

use app::{Act, Expect, Options, Place, Step};
use live::{Source, State};
use motion::Look;
use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE, CoInitializeEx};
use windows::Win32::UI::HiDpi::{DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetProcessDpiAwarenessContext};

/// 在隔离桌面上运行时最长等多久。
const ISOLATED_TIMEOUT_MS: u32 = 15 * 60 * 1000;

fn main() -> ExitCode {
	// 进程时间从这里算起。
	metrics::process_age();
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
	if let [mode @ ("--shell-helper" | "--open"), value] = arguments.iter().map(String::as_str).collect::<Vec<_>>()[..] {
		return serve(mode, value);
	}
	if let Some(mode @ ("--menu" | "--transfer")) = arguments.first().map(String::as_str) {
		return serve_job(mode, &arguments[1..]);
	}
	if let Some(mode @ ("--desktop" | "--stand-in" | "--hold-desktop")) = arguments.first().map(String::as_str) {
		return serve_desktop(mode);
	}
	let Parsed { mut options, log: log_path, made, check_desktop } = match parse(&arguments) {
		Ok(parsed) => parsed,
		Err(unknown) => {
			let _ = metrics::open_log(&default_log());
			metrics::log(format_args!("不认识的参数：{unknown}"));
			return ExitCode::FAILURE;
		}
	};
	if metrics::open_log(&log_path).is_err() {
		return ExitCode::FAILURE;
	}
	metrics::log(format_args!("---- 启动，参数：{}", arguments.join(" ")));
	unsafe {
		let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
		if CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE).is_err() {
			return ExitCode::FAILURE;
		}
	}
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
	if options.steps.is_empty() {
		// 手动使用时满 4 分钟自己记一次内存，不用专门等着测。
		options.steps.extend([Step::Until(240.0), Step::Memory("启动后第二次")]);
	}
	report(app::run(options))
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

fn default_log() -> PathBuf {
	std::env::current_exe().unwrap_or_default().with_file_name("rust-desktop.log")
}

/// 辅助进程的入口。结果都从管道或退出码交回去，不写日志。
fn serve(mode: &str, value: &str) -> ExitCode {
	unsafe {
		let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
		if CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE).is_err() {
			return ExitCode::FAILURE;
		}
	}
	let done = match mode {
		"--open" => std::env::args_os().nth(2).is_some_and(|path| helper::open_here(path.as_ref()).is_ok()),
		_ => value.parse().is_ok_and(|size| helper::serve(size).is_ok()),
	};
	if done { ExitCode::SUCCESS } else { ExitCode::FAILURE }
}

/// 右键菜单和移动复制的子进程的入口，路径从标准输入读。
fn serve_job(mode: &str, arguments: &[String]) -> ExitCode {
	if let [.., flag, path] = arguments
		&& flag == "--log"
	{
		let _ = metrics::open_log(path.as_ref());
	}
	let _ = unsafe { SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) };
	if mode == "--menu" {
		return report(menu::serve());
	}
	let Ok(paths) = helper::read_paths() else {
		return ExitCode::FAILURE;
	};
	let started = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE) }.ok();
	report(started.and_then(|()| transfer::serve(arguments.first().map_or("", String::as_str), &paths)))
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

struct Parsed {
	options: Options,
	log: PathBuf,
	/// 只生成测试文件夹，不启动原型。
	made: Option<PathBuf>,
	/// 只检查桌面助手，参数是要新建的测试目录。
	check_desktop: Option<PathBuf>,
}

fn parse(arguments: &[String]) -> Result<Parsed, String> {
	let mut options = Options { fences: scene::FENCES.len(), ..Default::default() };
	let mut log = default_log();
	let mut made = None;
	let mut check_desktop = None;
	let mut rest = arguments.iter();
	while let Some(argument) = rest.next() {
		let mut value = || rest.next().ok_or_else(|| argument.clone());
		match argument.as_str() {
			"--on-isolated-desktop" => options.isolated = true,
			"--fences" => options.fences = value()?.parse::<usize>().map_err(|_| argument.clone())?.clamp(1, scene::FENCES.len()),
			"--folder" => options.folder = Some(std::path::absolute(value()?).map_err(|_| argument.clone())?),
			"--make-folder" => made = Some(std::path::absolute(value()?).map_err(|_| argument.clone())?),
			"--check-desktop" => check_desktop = Some(std::path::absolute(value()?).map_err(|_| argument.clone())?),
			"--log" => log = value()?.into(),
			"--frames" => options.frame_file = Some(value()?.into()),
			"--drag" => options.steps.extend([Step::Wait(1.0), Step::Drag(0, 8.0, 250.0), Step::Quit]),
			"--split" => options.split = true,
			"--stages" => options.stages = true,
			"--driver-threads" => options.device.driver_threads = true,
			"--warp" => options.device.warp = true,
			"--full-glass" => options.device.full_glass = true,
			"--glass-file" => options.device.glass_file = Some(std::path::absolute(value()?).map_err(|_| argument.clone())?),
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
			_ => return Err(argument.clone()),
		}
	}
	Ok(Parsed { options, log, made, check_desktop })
}

/// 拖动、动画和拖动前后的内存。拖动放在最前面，完整跑时约 37 秒就结束，全程约 73 秒。
fn measure(drag: f64, first: f64, gap: f64) -> Vec<Step> {
	vec![
		Step::Wait(1.0),
		// 最后一次绕大圈，途中会压过别的分区。
		Step::Drag(0, drag, 60.0),
		Step::Drag(1, drag, 250.0),
		Step::Drag(0, drag, 600.0),
		Step::Roll(12),
		Step::Until(first),
		Step::Memory("启动后第一次"),
		// 完整跑时，到这里离动画结束已超过 30 秒。
		Step::Wait(gap),
		Step::Memory("拖动和动画之后"),
	]
}

/// 接在 `measure` 后面：静止时的提交次数和 CPU、第二次内存、单帧耗时。
fn settle(quiet: f64, idle: f64, second: f64) -> Vec<Step> {
	vec![Step::Wait(quiet), Step::Idle(idle), Step::Until(second), Step::Memory("启动后第二次"), Step::Bench(500)]
}

/// 真实文件的拖动和滚动：图标还在加载、文件夹正在刷新时拖动，再带着悬停滚动，约 27 秒。
fn drag_files() -> Vec<Step> {
	vec![
		// 不等加载，一启动就拖。
		Step::Drag(0, 5.0, 250.0),
		Step::Loaded(20.0),
		Step::Churn(10.0),
		Step::Drag(1, 10.0, 250.0),
		// 压过别的分区，底下的分区同时在刷新。
		Step::Churn(5.0),
		Step::Drag(3, 5.0, 600.0),
		Step::Wait(1.0),
		// 鼠标停在图标上滚，底下的图标一直在换。
		Step::Act(Act::Hover(0, 5)),
		Step::Scroll(20),
		Step::Act(Act::Leave),
		Step::Wait(1.0),
	]
}

/// 真实文件的完整测量：拖动和滚动之后再卷起，然后看静止和内存，全程约 75 秒。
fn measure_files(first: f64, gap: f64) -> Vec<Step> {
	let after = [
		Step::Roll(12),
		Step::Wait(1.0),
		// 等内存采样的这段时间本来就不动，顺便看静止。
		Step::Idle(20.0),
		Step::Until(first),
		Step::Memory("启动后第一次"),
		Step::Wait(gap),
		Step::Memory("拖动、滚动和刷新之后"),
	];
	drag_files().into_iter().chain(after).collect()
}

/// 真实文件的操作检查：悬停、选中、双击、滚动，以及文件变动后多久显示出来。
fn check_files() -> Vec<Step> {
	let check = |act: Act, expect: Expect, seconds: f64| [Step::Act(act), Step::Expect(expect, seconds)];
	let mut steps = vec![Step::Loaded(20.0)];
	for pair in [
		check(Act::Hover(0, 1), Expect::Hover(Some((0, 1))), 0.5),
		check(Act::Hover(1, 2), Expect::Hover(Some((1, 2))), 0.5),
		check(Act::Leave, Expect::Hover(None), 0.5),
		check(Act::Click(0, 0, false), Expect::Selected(vec![(0, 0)]), 0.5),
		check(Act::Click(0, 2, true), Expect::Selected(vec![(0, 0), (0, 2)]), 0.5),
		check(Act::Click(1, 1, true), Expect::Selected(vec![(0, 0), (0, 2), (1, 1)]), 0.5),
		check(Act::Click(0, 2, true), Expect::Selected(vec![(0, 0), (1, 1)]), 0.5),
		check(Act::Click(2, 3, false), Expect::Selected(vec![(2, 3)]), 0.5),
		check(Act::DoubleClick(2, 3), Expect::Opened(1), 0.5),
		check(Act::ClickBlank(1), Expect::Selected(Vec::new()), 0.5),
		check(Act::Wheel(0, -9), Expect::Bottom(0), 1.0),
		check(Act::Wheel(0, 9), Expect::Top(0), 1.0),
		// 放得下的分区滚不动。
		check(Act::Wheel(1, -3), Expect::Top(1), 0.5),
		// 文件变动要在 1 秒内显示出来，含取到图标。
		check(Act::Create(1, "新来的文件.txt"), Expect::Has(1, "新来的文件.txt"), 1.0),
		check(Act::Rename(1, "新来的文件.txt", "改过名字.txt"), Expect::Has(1, "改过名字.txt"), 1.0),
		check(Act::Delete(1, "改过名字.txt"), Expect::Lacks(1, "改过名字.txt"), 1.0),
	] {
		steps.extend(pair);
	}
	steps.push(Step::Quit);
	steps
}

/// 右键菜单和拖放的检查。只在生成的测试文件夹里做，不删除也不碰剪贴板。
fn check_jobs() -> Vec<Step> {
	const FILE: &str = "拖放测试.txt";
	let check = |act: Act, expects: Vec<Expect>| std::iter::once(Step::Act(act)).chain(expects.into_iter().map(|e| Step::Expect(e, 10.0)));
	let finished = |menus, transfers, failed| Expect::Finished { menus, transfers, failed };
	let drop = |from, to, copy| Act::Drop { from, name: FILE, to, copy, release: true };
	let mut steps = vec![Step::Loaded(20.0)];
	for (act, expects) in [
		// 点没选中的图标，先只选它。点选中的，保持原来的选中。
		(Act::Menu(0, 4, "close"), vec![Expect::Selected(vec![(0, 4)]), finished(1, 0, 0)]),
		(Act::Click(0, 0, false), vec![Expect::Selected(vec![(0, 0)])]),
		(Act::Click(0, 2, true), vec![Expect::Selected(vec![(0, 0), (0, 2)])]),
		(Act::Menu(0, 2, "close"), vec![Expect::Selected(vec![(0, 0), (0, 2)]), finished(2, 0, 0)]),
		(Act::Menu(2, 3, "close"), vec![Expect::Selected(vec![(2, 3)]), finished(3, 0, 0)]),
		// 打开属性窗口，进程要等它关掉才退出。
		(Act::Menu(0, 1, "properties"), vec![finished(4, 0, 0)]),
		// 菜单进程中途崩溃，之后照常可用。
		(Act::Menu(0, 1, "crash"), vec![finished(5, 0, 1)]),
		(Act::Menu(0, 1, "close"), vec![finished(6, 0, 1)]),
		// 开着一个菜单时又点出一个：前一个关掉，后一个照常出现。再点别处，后一个也关掉。
		(Act::Menu(0, 1, "hold"), vec![Expect::Selected(vec![(0, 1)])]),
		(Act::Menu(0, 2, "hold"), vec![finished(7, 0, 1)]),
		(Act::Click(0, 0, false), vec![finished(8, 0, 1)]),
		// 准备好的进程在用到之前没了，点右键照样弹出。
		(Act::MenuDown(0, 1), vec![]),
		(Act::Kill, vec![]),
		(Act::Menu(0, 1, "close"), vec![finished(9, 0, 1)]),
		(Act::Create(1, FILE), vec![Expect::Has(1, FILE)]),
		// 拖回原来的分区，什么也不做。
		(drop(1, 1, false), vec![]),
		(Act::Hover(0, 1), vec![Expect::Hover(Some((0, 1))), finished(9, 0, 1), Expect::Has(1, FILE)]),
		(drop(1, 4, false), vec![Expect::Lacks(1, FILE), Expect::Has(4, FILE), finished(9, 1, 1)]),
		(drop(4, 1, true), vec![Expect::Has(1, FILE), Expect::Has(4, FILE), finished(9, 2, 1)]),
		(Act::Delete(1, FILE), vec![Expect::Lacks(1, FILE)]),
		(Act::Delete(4, FILE), vec![Expect::Lacks(4, FILE)]),
	] {
		steps.extend(check(act, expects));
	}
	steps.push(Step::Quit);
	steps
}

/// 标签页的检查：合并、切换、排序、拆开，以及对不显示的标签的操作，约 15 秒。
fn check_tabs() -> Vec<Step> {
	const FILE: &str = "标签测试.txt";
	// 拖过去的时间短一点，真人也就这么快。
	let merge = |from, to| Step::Carry(from, Place::Tab(to), 0.25, false);
	let away = |number, x, y| Step::Carry(number, Place::By(x, y), 0.25, true);
	let mut steps = vec![Step::Loaded(20.0)];
	for (step, expects) in [
		// 没拖到标题栏上，不合并。
		(Step::Carry(1, Place::By(40, 90), 0.2, false), vec![Expect::Group(&[0], 0), Expect::Group(&[1], 1)]),
		(merge(1, 0), vec![Expect::Group(&[0, 1], 1), Expect::Group(&[2], 2)]),
		(Step::Act(Act::Tab(0)), vec![Expect::Group(&[0, 1], 0)]),
		// 不显示的标签里来了新文件，切过去就有。
		(Step::Act(Act::Create(1, FILE)), vec![Expect::Has(1, FILE)]),
		// 换标签时取消选中，免得操作到看不见的图标。
		(Step::Act(Act::Click(0, 3, false)), vec![Expect::Selected(vec![(0, 3)])]),
		(Step::Act(Act::Tab(1)), vec![Expect::Group(&[0, 1], 1), Expect::Selected(Vec::new())]),
		(Step::Act(Act::Hover(1, 2)), vec![Expect::Hover(Some((1, 2)))]),
		(merge(2, 0), vec![Expect::Group(&[0, 1, 2], 2)]),
		// 按住 Shift 拖标签，换顺序，当前标签不变。
		(Step::Carry(2, Place::Tab(0), 0.3, true), vec![Expect::Group(&[2, 0, 1], 2)]),
		(Step::Carry(2, Place::Tab(1), 0.3, true), vec![Expect::Group(&[0, 1, 2], 2)]),
		(Step::Carry(0, Place::Tab(1), 0.3, true), vec![Expect::Group(&[1, 0, 2], 2)]),
		// 不按 Shift 拖任何一个标签都是移动整组，也不切换。
		(Step::Carry(0, Place::By(300, 90), 0.25, false), vec![Expect::Group(&[1, 0, 2], 2)]),
		// 整组并到别的分区。
		(merge(2, 3), vec![Expect::Group(&[3, 1, 0, 2], 2)]),
		// 拆出不显示的，再拆出正显示的：后一个的位置由后面的标签补上，没有就是最后一个。
		(away(1, 500, 300), vec![Expect::Group(&[3, 0, 2], 2), Expect::Group(&[1], 1)]),
		(away(2, 600, -400), vec![Expect::Group(&[3, 0], 0), Expect::Group(&[2], 2)]),
		// 拆出来以后不松手，直接并到别的分区。
		(Step::Carry(0, Place::Tab(5), 0.4, true), vec![Expect::Group(&[3], 3), Expect::Group(&[5, 0], 0)]),
		// 文件放到不显示的标签上，进它的文件夹，不切换。
		(Step::Act(Act::Drop { from: 1, name: FILE, to: 5, copy: false, release: true }), vec![Expect::Has(5, FILE), Expect::Lacks(1, FILE), Expect::Lacks(0, FILE), Expect::Group(&[5, 0], 0)]),
		(Step::Act(Act::Delete(5, FILE)), vec![Expect::Lacks(5, FILE)]),
		// 滚动的位置各记各的。
		(Step::Act(Act::Wheel(0, -9)), vec![Expect::Bottom(0)]),
		(Step::Act(Act::Tab(5)), vec![Expect::Group(&[5, 0], 5), Expect::Top(5)]),
		(Step::Act(Act::Tab(0)), vec![Expect::Group(&[5, 0], 0), Expect::Bottom(0)]),
		// 卷起的分区：并进去的跟着卷起，拆出来的也还是卷起的。
		(Step::Act(Act::Toggle(4)), vec![Expect::Collapsed(4, true)]),
		(merge(3, 4), vec![Expect::Group(&[4, 3], 3), Expect::Collapsed(3, true)]),
		(Step::Act(Act::Tab(4)), vec![Expect::Group(&[4, 3], 4), Expect::Collapsed(4, true)]),
		(away(3, 100, 400), vec![Expect::Group(&[3], 3), Expect::Collapsed(3, true), Expect::Collapsed(4, true)]),
		(Step::Act(Act::Toggle(3)), vec![Expect::Collapsed(3, false)]),
	] {
		steps.push(step);
		steps.extend(expects.into_iter().map(|e| Step::Expect(e, 2.0)));
	}
	// 动画停下来以后才更新接鼠标的范围。
	steps.extend([Step::Wait(0.1), Step::CheckHit, Step::Quit]);
	steps
}

/// 标签页的完整测量，约 65 秒：合并、拖整组、拆开时的画面，切换的耗时，然后比较合并着和分开着的内存，再看静止。
fn measure_tabs() -> Vec<Step> {
	let merge_all = |seconds| (1..6).map(move |n| Step::Carry(n, Place::Tab(0), seconds, false));
	let split_all = || (1..6).map(|n| Step::Carry(n, Place::By(700, 300 + 60 * n as i32), 0.2, true));
	let mut steps = vec![Step::Loaded(20.0)];
	steps.extend(merge_all(0.4));
	// 连续切换时不等刷新，要等松手后的动效停下，免得算成漏帧。
	steps.extend([Step::Churn(4.0), Step::Drag(0, 4.0, 250.0), Step::Wait(2.0), Step::Switch(300)]);
	// 反复拆开再并回去，看内存会不会越用越多。
	for _ in 0..3 {
		steps.extend(split_all());
		steps.extend(merge_all(0.2));
	}
	steps.extend([Step::Expect(Expect::Group(&[0, 1, 2, 3, 4, 5], 5), 2.0), Step::Wait(3.0), Step::Memory("合并成一组，静置 3 秒")]);
	steps.extend(split_all());
	steps.extend([Step::Expect(Expect::Group(&[0], 0), 2.0), Step::Wait(3.0), Step::Memory("全部拆开，静置 3 秒")]);
	steps.extend(merge_all(0.2));
	steps.extend([Step::Wait(1.0), Step::Idle(29.0), Step::Memory("合并成一组，静置 30 秒")]);
	steps
}

/// 玻璃动效的检查：每种动效该出现时出现、做完就停、只重画变化的分区，约 35 秒。
fn check_motion() -> Vec<Step> {
	const FILE: &str = "动效测试.txt";
	let look = |number, name, meets: fn(&Look) -> bool| Step::Expect(Expect::Look(number, name, meets), 0.5);
	let drop = |from, to| Step::Act(Act::Drop { from, name: FILE, to, copy: false, release: true });
	vec![
		Step::Loaded(20.0),
		Step::Quiet(0.2, 0.5),
		// 鼠标进来，亮起、抬起，停在图标上透出颜色，然后停住。
		Step::Act(Act::Hover(0, 1)),
		look(0, "抬起", |l| l.elastic[1] > 0.5),
		look(0, "亮着、归位", |l| l.hover == 1.0 && l.elastic[1] == 0.0),
		look(0, "图标的光", |l| l.icon[3] > 0.0 && l.tint != [0.0; 3]),
		Step::Quiet(0.1, 1.0),
		// 在同一个分区里移动，只重画它自己。
		Step::Act(Act::Count),
		Step::Act(Act::Hover(0, 0)),
		Step::Wait(0.2),
		Step::Expect(Expect::Painted(&[0]), 0.1),
		Step::Quiet(0.0, 0.5),
		Step::Act(Act::Leave),
		look(0, "熄灭", |l| l.hover == 0.0 && l.icon == [0.0; 4]),
		Step::Quiet(0.5, 0.5),
		// 靠近但没有进来，先亮一点。
		Step::Act(Act::Near(0, 30)),
		look(0, "靠近", |l| l.elastic[0] > 0.3 && l.hover == 0.0),
		Step::Quiet(0.1, 0.5),
		Step::Act(Act::Leave),
		look(0, "走远", |l| l.elastic[0] == 0.0),
		// 点击的水波，连着点会叠加。
		Step::Act(Act::ClickBlank(0)),
		look(0, "一道水波", |l| l.wave_count == 1),
		Step::Act(Act::Click(0, 0, false)),
		Step::Act(Act::Click(0, 2, false)),
		look(0, "三道水波", |l| l.wave_count == 3),
		Step::Quiet(1.18, 0.5),
		look(0, "水波散尽", |l| l.wave_count == 0),
		// 拖动时变形，松手后弹回来。
		Step::Carry(1, Place::By(500, 200), 0.3, false),
		look(1, "松手以后还在变形", |l| l.travel != [0.0; 4]),
		// 玻璃还在弹，分区已经停下，这时就要点得到。
		Step::CheckHit,
		Step::Expect(Expect::Look(1, "弹回来", |l| l.travel == [0.0; 4]), 1.5),
		Step::Quiet(0.6, 0.5),
		Step::Act(Act::Toggle(4)),
		look(4, "卷起的回弹", |l| l.elastic[2] > 0.1),
		Step::Expect(Expect::Collapsed(4, true), 0.5),
		Step::Quiet(1.2, 0.5),
		Step::Act(Act::Toggle(4)),
		Step::Quiet(1.2, 0.5),
		// 滚动边缘。
		look(0, "下面还有内容", |l| l.scroll[2] == 0.0 && l.scroll[3] > 0.0),
		Step::Act(Act::Wheel(0, -9)),
		Step::Expect(Expect::Bottom(0), 1.0),
		look(0, "上面还有内容", |l| l.scroll[2] > 0.0 && l.scroll[3] == 0.0),
		// 相邻分区。
		look(3, "旁边有分区", |l| l.near[2] > 0.0),
		// 标签的胶囊滑过去。
		Step::Carry(2, Place::Tab(0), 0.25, false),
		Step::Expect(Expect::Group(&[0, 2], 2), 1.0),
		look(0, "胶囊在右边", |l| l.capsule[0] > 100.0),
		Step::Act(Act::Tab(0)),
		look(0, "胶囊滑到左边", |l| l.capsule[0] > 0.0 && l.capsule[0] < 60.0),
		Step::Quiet(1.2, 0.5),
		// 放下文件荡开一圈。
		Step::Act(Act::Create(1, FILE)),
		Step::Expect(Expect::Has(1, FILE), 2.0),
		drop(1, 3),
		look(3, "落下的波纹", |l| l.landing[3] > 0.1),
		Step::Expect(Expect::Has(3, FILE), 5.0),
		Step::Quiet(1.8, 0.5),
		look(3, "波纹散尽", |l| l.landing == [0.0; 4] && !l.target),
		Step::Act(Act::Delete(3, FILE)),
		Step::Expect(Expect::Lacks(3, FILE), 2.0),
		Step::Wait(0.1),
		Step::CheckHit,
		Step::Quit,
	]
}

/// 玻璃动效的完整测量，约 65 秒：移动、点击、拖动、切换标签和卷起时的画面，然后看静止和内存。
fn measure_motion() -> Vec<Step> {
	let mut steps = vec![
		Step::Loaded(20.0),
		Step::Quiet(0.5, 0.1),
		Step::Wander(Some(0), 4.0, 0),
		Step::Wait(1.5),
		Step::Wander(None, 6.0, 0),
		Step::Wait(1.5),
		Step::Wander(Some(0), 4.0, 8),
		Step::Wait(1.5),
		// 小圈、大圈，大圈途中会压过别的分区。
		Step::Drag(1, 3.0, 60.0),
		Step::Wait(1.5),
		Step::Drag(3, 5.0, 600.0),
		Step::Wait(1.5),
		// 压着别的分区时再在上下两层之间移动。
		Step::Wander(None, 4.0, 4),
		Step::Wait(1.5),
		Step::Carry(2, Place::Tab(0), 0.3, false),
	];
	for _ in 0..4 {
		steps.extend([Step::Act(Act::Tab(0)), Step::Wait(0.1), Step::Act(Act::Tab(2)), Step::Wait(0.4)]);
	}
	steps.extend([Step::Roll(6), Step::Wait(1.0), Step::Idle(29.0), Step::Memory("动效都用过，静置 30 秒")]);
	steps
}

/// 标签页的画面：合并、停在标签上、拖着分区停在标题栏上、拖着文件停在标签上。
fn snapshot_tabs(path: &Path) -> Vec<Step> {
	let name = |part: &str| path.with_extension(format!("{part}.png"));
	let merge = |from, to| Step::Carry(from, Place::Tab(to), 0.2, false);
	vec![
		Step::Loaded(20.0),
		merge(1, 0),
		merge(2, 0),
		Step::Act(Act::Tab(1)),
		Step::Wait(0.3),
		Step::Snapshot(name("merged")),
		Step::Act(Act::Drop { from: 1, name: "山谷.zip", to: 2, copy: false, release: false }),
		Step::Wait(0.3),
		Step::Snapshot(name("drop")),
		Step::Act(Act::Leave),
		Step::Hold(4, Place::Tab(0), 0.2),
		Step::Snapshot(name("merge")),
		Step::Quit,
	]
}

/// 菜单多久出现，约 45 秒。除了注明的以外，按下右键 0.1 秒后松开，和真人差不多。
fn time_menu() -> Vec<Step> {
	const PRESS: f64 = 0.1;
	let mut steps = vec![Step::Loaded(20.0)];
	let mut done = 0;
	// 说明、要不要从头准备、鼠标在图标上停多久、按多久、点哪几个，一个接一个地点。
	type Case = (&'static str, bool, f64, f64, &'static [(usize, usize)]);
	let cases: [Case; 8] = [
		("刚进分区，一到就点，按下就松开", true, 0.0, 0.0, &[(0, 1)]),
		("刚进分区，一到就点", true, 0.0, PRESS, &[(0, 1)]),
		("刚进分区，一到就点，快捷方式", true, 0.0, PRESS, &[(2, 3)]),
		("刚进分区，停 0.3 秒再点", true, 0.3, PRESS, &[(1, 1)]),
		("刚进分区，停 0.3 秒再点，快捷方式", true, 0.3, PRESS, &[(2, 3)]),
		("刚进分区，停 1 秒再点", true, 1.0, PRESS, &[(0, 1)]),
		("连着点不同的图标，各停 0.1 秒", false, 0.1, PRESS, &[(0, 1), (0, 2), (1, 1), (2, 3), (3, 0), (0, 4)]),
		("连着点不同的图标，一到就点", false, 0.0, PRESS, &[(0, 1), (0, 2), (1, 1), (2, 3), (3, 0), (0, 4)]),
	];
	for (label, fresh, stay, press, targets) in cases {
		steps.push(Step::Act(Act::Note(label)));
		if fresh {
			steps.push(Step::Act(Act::Forget));
		}
		for &(fence, item) in targets {
			steps.extend([
				Step::Act(Act::Hover(fence, item)),
				Step::Wait(stay),
				Step::Act(Act::MenuDown(fence, item)),
				Step::Wait(press),
				Step::Act(Act::Menu(fence, item, "close")),
				// 看一眼菜单，再点下一个。
				Step::Wait(1.0),
			]);
		}
		done += targets.len();
		steps.push(Step::Expect(Expect::Finished { menus: done, transfers: 0, failed: 0 }, 10.0));
	}
	// 一路划过很多图标但不点，看准备好的进程涨到多大。
	steps.extend([Step::Act(Act::Note("停过 24 个图标，都不点")), Step::Act(Act::Forget)]);
	for item in 0..24 {
		steps.extend([Step::Act(Act::Hover(item / 6, item % 6)), Step::Wait(0.25)]);
	}
	steps.extend([Step::Wait(1.0), Step::Act(Act::Forget), Step::Wait(0.5), Step::Quit]);
	steps
}

/// 菜单和拖放的完整测量，约 65 秒，复制的文件有 `size` MB：菜单加载时拖动、文件复制时拖动，再静置 30 秒看内存。
fn measure_jobs(size: u64) -> Vec<Step> {
	const FILE: &str = "复制测试.bin";
	let finished = |menus, transfers| Step::Expect(Expect::Finished { menus, transfers, failed: 0 }, 20.0);
	vec![
		Step::Loaded(20.0),
		Step::Act(Act::Menu(0, 1, "close")),
		finished(1, 0),
		Step::Act(Act::Menu(0, 1, "close")),
		finished(2, 0),
		Step::Act(Act::Menus(4)),
		Step::Drag(1, 6.0, 250.0),
		finished(6, 0),
		Step::Act(Act::Fill(1, FILE, size)),
		Step::Expect(Expect::Has(1, FILE), 5.0),
		Step::Act(Act::Drop { from: 1, name: FILE, to: 4, copy: true, release: true }),
		Step::Drag(3, 4.0, 250.0),
		finished(6, 1),
		Step::Expect(Expect::Has(4, FILE), 5.0),
		Step::Act(Act::Delete(1, FILE)),
		Step::Act(Act::Delete(4, FILE)),
		Step::Expect(Expect::Lacks(4, FILE), 5.0),
		Step::Wait(1.0),
		Step::Idle(29.0),
		Step::Memory("菜单和拖放之后静置 30 秒"),
		Step::Until(60.0),
		Step::Memory("启动后第一次"),
	]
}

/// 做一串只重画局部的操作再存画面：存下的两张图一张是整块重画的，一张是窗口上实际的，应当一致。
fn snapshot_files(path: PathBuf) -> Vec<Step> {
	let mut steps = vec![Step::Loaded(20.0)];
	for act in [
		Act::Hover(0, 1),
		Act::Click(0, 5, false),
		Act::Click(0, 6, true),
		Act::Click(1, 1, true),
		Act::Click(1, 0, true),
		Act::Click(1, 1, true),
		// 滚一格再停，第一行被标题栏盖住。
		Act::Wheel(0, -1),
	] {
		steps.extend([Step::Act(act), Step::Wait(0.3)]);
	}
	// 滚动之后鼠标底下换成了别的图标。再压到别的分区上，透出来的内容也要是新的。
	steps.extend([Step::Drag(3, 0.45, 300.0), Step::Act(Act::Hover(0, 9)), Step::Wait(0.3), Step::Snapshot(path), Step::Quit]);
	steps
}

/// 只看内存：静置、拖一小段、再静置。
fn memory() -> Vec<Step> {
	vec![
		Step::Wait(1.0),
		Step::Memory("启动后"),
		Step::Drag(0, 2.0, 60.0),
		Step::Wait(5.0),
		Step::Memory("拖动之后"),
		Step::Quit,
	]
}

/// 动态壁纸的开始、停止和换回，约 20 秒。画面用测试画面。
fn check_live() -> Vec<Step> {
	let state = |state, seconds| Step::Expect(Expect::Live(state), seconds);
	vec![
		// 图标没取完时内容会接着变，后面的「不再提交」就不准了。
		Step::Loaded(60.0),
		state(State::Playing, 3.0),
		Step::Play(2.0),
		// 露出一部分时照常播放。
		Step::Act(Act::Cover(50)),
		Step::Wait(1.8),
		state(State::Playing, 0.0),
		// 全部盖住就停，之后不再提交。
		Step::Act(Act::Cover(100)),
		state(State::Paused, 1.5),
		Step::Quiet(0.2, 2.0),
		Step::Act(Act::Cover(0)),
		state(State::Playing, 0.5),
		// 只盖住一会儿不停。
		Step::Act(Act::Cover(100)),
		Step::Wait(0.6),
		Step::Act(Act::Cover(0)),
		Step::Wait(0.6),
		state(State::Playing, 0.0),
		// 壁纸程序退出，换回静态壁纸。再打开，接着播。
		Step::Act(Act::Film(false)),
		state(State::Gone, 1.0),
		Step::Quiet(0.2, 2.0),
		Step::Act(Act::Film(true)),
		state(State::Playing, 1.0),
		// 盖住的时候退出。
		Step::Act(Act::Cover(100)),
		state(State::Paused, 1.5),
		Step::Act(Act::Film(false)),
		state(State::Gone, 1.0),
		Step::Act(Act::Cover(0)),
		Step::Quiet(0.5, 1.0),
		Step::Quit,
	]
}

/// 播放动态壁纸时的帧率、CPU、拖动和内存，再停止取景看有没有归还，约 70 秒。
fn measure_live() -> Vec<Step> {
	vec![
		Step::Loaded(20.0),
		Step::Expect(Expect::Live(State::Playing), 3.0),
		Step::Play(10.0),
		Step::Drag(1, 5.0, 250.0),
		// 压过别的分区，叠放的画面每一帧都要重来。
		Step::Drag(0, 5.0, 600.0),
		Step::Roll(12),
		Step::Wait(1.0),
		Step::Play(30.0),
		Step::Memory("播放 30 秒之后"),
		Step::Act(Act::Film(false)),
		Step::Expect(Expect::Live(State::Gone), 1.5),
		Step::Wait(1.0),
		Step::Memory("停止取景以后"),
	]
}

/// 隔离桌面上的命中检查，含卷起前后和拖动之后。
fn check() -> Vec<Step> {
	vec![
		Step::Wait(0.5),
		Step::CheckHit,
		Step::Drag(0, 1.0, 300.0),
		Step::CheckHit,
		Step::Roll(6),
		Step::Wait(0.5),
		Step::CheckHit,
		Step::Roll(6),
		Step::Wait(0.5),
		Step::CheckHit,
		Step::Quit,
	]
}
