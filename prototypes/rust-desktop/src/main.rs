//! 格律的 Rust 最小原型。只用来量内存和拖动，不接管桌面，不读写正式配置。
#![windows_subsystem = "windows"]

mod app;
mod bc7;
mod content;
mod demo;
mod files;
mod gpu;
mod helper;
mod isolate;
mod metrics;
mod model;
mod scene;
mod screen;
mod snapshot;
mod wallpaper;

use std::path::PathBuf;
use std::process::ExitCode;

use app::{Act, Expect, Options, Step};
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
	let Parsed { mut options, log: log_path, made } = match parse(&arguments) {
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

struct Parsed {
	options: Options,
	log: PathBuf,
	/// 只生成测试文件夹，不启动原型。
	made: Option<PathBuf>,
}

fn parse(arguments: &[String]) -> Result<Parsed, String> {
	let mut options = Options { fences: scene::FENCES.len(), ..Default::default() };
	let mut log = default_log();
	let mut made = None;
	let mut rest = arguments.iter();
	while let Some(argument) = rest.next() {
		let mut value = || rest.next().ok_or_else(|| argument.clone());
		match argument.as_str() {
			"--on-isolated-desktop" => options.isolated = true,
			"--fences" => options.fences = value()?.parse::<usize>().map_err(|_| argument.clone())?.clamp(1, scene::FENCES.len()),
			"--folder" => options.folder = Some(std::path::absolute(value()?).map_err(|_| argument.clone())?),
			"--make-folder" => made = Some(std::path::absolute(value()?).map_err(|_| argument.clone())?),
			"--log" => log = value()?.into(),
			"--frames" => options.frame_file = Some(value()?.into()),
			"--drag" => options.steps.extend([Step::Wait(1.0), Step::Drag(0, 8.0, 250.0), Step::Quit]),
			"--split" => options.split = true,
			"--stages" => options.stages = true,
			"--driver-threads" => options.device.driver_threads = true,
			"--warp" => options.device.warp = true,
			"--full-glass" => options.device.full_glass = true,
			"--measure" => options.steps.extend(measure(10.0, 60.0, 5.0).into_iter().chain([Step::Quit])),
			"--measure-long" => options.steps.extend(measure(10.0, 60.0, 5.0).into_iter().chain(settle(10.0, 60.0, 240.0)).chain([Step::Quit])),
			"--quick" => options.steps.extend(measure(3.0, 16.0, 1.0).into_iter().chain(settle(1.0, 5.0, 30.0)).chain([Step::Quit])),
			"--bench" => options.steps.extend([Step::Wait(0.5), Step::Bench(300), Step::Quit]),
			"--memory" => options.steps.extend(memory()),
			"--check" => options.steps.extend(check()),
			"--measure-files" => options.steps.extend(measure_files(60.0, 6.0).into_iter().chain([Step::Quit])),
			"--measure-files-long" => options.steps.extend(measure_files(60.0, 6.0).into_iter().chain(settle(5.0, 60.0, 240.0)).chain([Step::Quit])),
			"--plain-priority" => options.plain_priority = true,
			"--drag-files" => options.steps.extend(drag_files().into_iter().chain([Step::Quit])),
			"--scroll-files" => options.steps.extend([Step::Loaded(20.0), Step::Wait(3.0), Step::Act(Act::Hover(0, 5)), Step::Scroll(40), Step::Wait(0.5), Step::Quit]),
			"--check-files" => options.steps.extend(check_files()),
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
			_ => return Err(argument.clone()),
		}
	}
	Ok(Parsed { options, log, made })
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
