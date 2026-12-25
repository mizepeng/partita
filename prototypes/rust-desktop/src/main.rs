//! 格律的 Rust 最小原型。只用来量内存和拖动，不接管桌面，不读写正式配置。
#![windows_subsystem = "windows"]

mod app;
mod bc7;
mod content;
mod gpu;
mod isolate;
mod metrics;
mod model;
mod scene;
mod screen;
mod snapshot;
mod wallpaper;

use std::path::PathBuf;
use std::process::ExitCode;

use app::{Options, Step};
use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE, CoInitializeEx};
use windows::Win32::UI::HiDpi::{DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetProcessDpiAwarenessContext};

/// 在隔离桌面上运行时最长等多久。
const ISOLATED_TIMEOUT_MS: u32 = 15 * 60 * 1000;

fn main() -> ExitCode {
	// 进程时间从这里算起。
	metrics::process_age();
	let mut arguments: Vec<String> = std::env::args().skip(1).collect();
	if arguments.first().is_some_and(|a| a == "--floor") {
		let _ = unsafe { SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) };
		return report(arguments.get(1).map_or(Ok(()), |event| isolate::floor(event)));
	}
	if arguments.first().is_some_and(|a| a == "--isolated") {
		arguments.remove(0);
		return match isolate::run(&arguments.join(" "), ISOLATED_TIMEOUT_MS) {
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
	let (options, log_path) = match parse(&arguments) {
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

fn parse(arguments: &[String]) -> Result<(Options, PathBuf), String> {
	let mut options = Options { fences: scene::FENCES.len(), ..Default::default() };
	let mut log = default_log();
	let mut rest = arguments.iter();
	while let Some(argument) = rest.next() {
		let mut value = || rest.next().ok_or_else(|| argument.clone());
		match argument.as_str() {
			"--on-isolated-desktop" => options.isolated = true,
			"--fences" => options.fences = value()?.parse::<usize>().map_err(|_| argument.clone())?.clamp(1, scene::FENCES.len()),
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
			"--still" => {
				let path: PathBuf = value()?.into();
				options.steps.extend([Step::Snapshot(path), Step::Quit]);
			}
			"--snapshot" => {
				let path: PathBuf = value()?.into();
				// 拖到半路停下，让分区互相压住，好检查叠放。
				options.steps.extend([Step::Wait(0.5), Step::Drag(0, 0.45, 300.0), Step::Snapshot(path), Step::Quit]);
			}
			_ => return Err(argument.clone()),
		}
	}
	Ok((options, log))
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
