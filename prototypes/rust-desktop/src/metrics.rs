//! 自带测量：内存、显存、CPU、帧间隔和输入到呈现的耗时。

use std::collections::HashMap;
use std::fmt;
use std::fs::OpenOptions;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use windows::Win32::Foundation::{CloseHandle, FILETIME, HANDLE, HWND};
use windows::Win32::Graphics::Dwm::{DWM_TIMING_INFO, DwmGetCompositionTimingInfo};
use windows::Win32::System::Memory::{
	MEM_COMMIT, MEM_IMAGE, MEM_PRIVATE, MEMORY_BASIC_INFORMATION, PAGE_EXECUTE_READWRITE, PAGE_EXECUTE_WRITECOPY, PAGE_READWRITE,
	PAGE_WRITECOMBINE, PAGE_WRITECOPY, VirtualQueryEx,
};
use windows::Win32::System::Performance::{QueryPerformanceCounter, QueryPerformanceFrequency};
use windows::Win32::System::ProcessStatus::{GetMappedFileNameW, GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS_EX2};
use windows::Win32::System::Threading::{GetCurrentProcess, GetCurrentThread, GetProcessTimes, OpenProcess, PROCESS_QUERY_INFORMATION, PROCESS_VM_READ};
use windows::Win32::System::WindowsProgramming::{QueryProcessCycleTime, QueryThreadCycleTime};

use crate::clock;

const MB: f64 = 1024.0 * 1024.0;

static LOG_PATH: OnceLock<PathBuf> = OnceLock::new();
static LOG: OnceLock<std::sync::Mutex<std::fs::File>> = OnceLock::new();

/// 打开日志，之后的 `log` 都追加到这里。
pub fn open_log(path: &Path) -> std::io::Result<()> {
	let file = OpenOptions::new().create(true).append(true).open(path)?;
	let _ = LOG.set(std::sync::Mutex::new(file));
	let _ = LOG_PATH.set(std::path::absolute(path)?);
	Ok(())
}

/// 正式的日志每次启动时超过 1 MB 就换一份新的，旧的留一份。
pub fn turn_log(path: &Path) {
	const MOST: u64 = 1024 * 1024;
	if std::fs::metadata(path).is_ok_and(|m| m.len() > MOST) {
		let _ = std::fs::rename(path, path.with_extension("log.1"));
	}
}

/// 日志的完整路径，子进程也写进同一个文件。
pub fn log_path() -> &'static Path {
	LOG_PATH.get().map(PathBuf::as_path).unwrap_or(Path::new("NUL"))
}

fn local_stamp() -> String {
	let t = unsafe { windows::Win32::System::SystemInformation::GetLocalTime() };
	format!("{}-{:02}-{:02} {:02}:{:02}:{:02}.{:03}", t.wYear, t.wMonth, t.wDay, t.wHour, t.wMinute, t.wSecond, t.wMilliseconds)
}

/// 正式的日志和 WPF 版写在同一个文件里，写日期和时间；测量用的写从启动起多少秒。
fn dated() -> bool {
	static DATED: OnceLock<bool> = OnceLock::new();
	*DATED.get_or_init(|| log_path().file_name().is_some_and(|name| name == crate::single::LOG))
}

pub fn log(text: impl fmt::Display) {
	if let Some(file) = LOG.get()
		&& let Ok(mut file) = file.lock()
	{
		// 几个进程写同一个文件，一行要一次写完才不会互相插进去。
		let line = if dated() { format!("{} [INFO] {text}\n", local_stamp()) } else { format!("[{:>8.2}s] {text}\n", process_age()) };
		let _ = file.write_all(line.as_bytes());
	}
}

/// 高精度时钟，单位秒。
pub fn now() -> f64 {
	static FREQUENCY: OnceLock<f64> = OnceLock::new();
	let frequency = *FREQUENCY.get_or_init(|| {
		let mut value = 0;
		let _ = unsafe { QueryPerformanceFrequency(&mut value) };
		value as f64
	});
	let mut ticks = 0;
	let _ = unsafe { QueryPerformanceCounter(&mut ticks) };
	ticks as f64 / frequency
}

/// 进程启动以来的秒数。
pub fn process_age() -> f64 {
	static START: OnceLock<f64> = OnceLock::new();
	let at = now();
	at - *START.get_or_init(|| at)
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Memory {
	pub private: u64,
	/// 已提交、但系统不算在私有内存里的，主要是带共享标志的纹理。
	pub shared: u64,
	pub working_set: u64,
	pub private_working_set: u64,
	pub driver: u64,
	pub video: u64,
	pub shared_video: u64,
}

impl Memory {
	/// 显存由调用方填写，因为要经过显卡适配器查询。
	pub fn sample() -> Self {
		let counters = counters(unsafe { GetCurrentProcess() });
		Self {
			private: counters.PrivateUsage as u64,
			shared: counters.SharedCommitUsage as u64,
			working_set: counters.WorkingSetSize as u64,
			private_working_set: counters.PrivateWorkingSetSize as u64,
			driver: driver_bytes(),
			video: 0,
			shared_video: 0,
		}
	}

	pub fn max(self, other: Self) -> Self {
		Self {
			private: self.private.max(other.private),
			shared: self.shared.max(other.shared),
			working_set: self.working_set.max(other.working_set),
			private_working_set: self.private_working_set.max(other.private_working_set),
			driver: self.driver.max(other.driver),
			video: self.video.max(other.video),
			shared_video: self.shared_video.max(other.shared_video),
		}
	}
}

impl fmt::Display for Memory {
	fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
		let mb = |bytes: u64| bytes as f64 / MB;
		write!(
			f,
			"私有 {:.1} MB（其中显卡驱动 {:.1} MB），另有共享提交 {:.1} MB，工作集 {:.1} MB（私有部分 {:.1} MB），显存专用 {:.1} MB、共享 {:.1} MB",
			mb(self.private),
			mb(self.driver),
			mb(self.shared),
			mb(self.working_set),
			mb(self.private_working_set),
			mb(self.video),
			mb(self.shared_video),
		)
	}
}

/// 依次走过进程的每一段地址。
fn regions(process: HANDLE) -> impl Iterator<Item = MEMORY_BASIC_INFORMATION> {
	let mut address = Some(0usize);
	std::iter::from_fn(move || {
		let mut info = MEMORY_BASIC_INFORMATION::default();
		if unsafe { VirtualQueryEx(process, Some(address? as *const _), &mut info, size_of::<MEMORY_BASIC_INFORMATION>()) } == 0 {
			return None;
		}
		address = (info.BaseAddress as usize).checked_add(info.RegionSize);
		Some(info)
	})
}

/// 已提交的写合并私有内存，算法同 WPF 版的 `NativeMethods.DriverMemoryBytes`。
fn driver_bytes() -> u64 {
	regions(unsafe { GetCurrentProcess() })
		.filter(|i| i.State == MEM_COMMIT && i.Type == MEM_PRIVATE && i.Protect.0 & PAGE_WRITECOMBINE.0 != 0)
		.map(|i| i.RegionSize as u64)
		.sum()
}

/// 把私有内存按来源拆开：普通分配、写合并、各 DLL 的可写数据，剩下的是内核替它记的账。
fn breakdown(process: HANDLE) -> String {
	let mut heap = 0;
	let mut driver = 0;
	let mut modules: HashMap<usize, u64> = HashMap::new();
	for info in regions(process).filter(|i| i.State == MEM_COMMIT) {
		let size = info.RegionSize as u64;
		let writable = PAGE_READWRITE.0 | PAGE_WRITECOPY.0 | PAGE_EXECUTE_READWRITE.0 | PAGE_EXECUTE_WRITECOPY.0;
		if info.Type == MEM_PRIVATE {
			*if info.Protect.0 & PAGE_WRITECOMBINE.0 != 0 { &mut driver } else { &mut heap } += size;
		} else if info.Type == MEM_IMAGE && info.Protect.0 & writable != 0 {
			*modules.entry(info.AllocationBase as usize).or_default() += size;
		}
	}
	let images: u64 = modules.values().sum();
	let total = counters(process).PrivateUsage as u64;
	let mb = |bytes: u64| bytes as f64 / MB;
	let mut largest: Vec<(usize, u64)> = modules.into_iter().collect();
	largest.sort_by_key(|&(_, size)| std::cmp::Reverse(size));
	let largest: Vec<String> = largest[..largest.len().min(4)].iter().map(|&(base, size)| format!("{} {:.1}", module_name(process, base), mb(size))).collect();
	format!(
		"私有 {:.1} = 普通分配 {:.1} + 写合并 {:.1} + DLL 可写数据 {:.1}（{}）+ 其余 {:.1} MB",
		mb(total),
		mb(heap),
		mb(driver),
		mb(images),
		largest.join("，"),
		total as f64 / MB - mb(heap + driver + images),
	)
}

pub fn own_breakdown() -> String {
	breakdown(unsafe { GetCurrentProcess() })
}

/// 最大的几块普通私有分配，单位 MB。用来认出是谁分配的。
pub fn largest_allocations() -> String {
	let mut sizes: HashMap<usize, u64> = HashMap::new();
	for info in regions(unsafe { GetCurrentProcess() }).filter(|i| i.State == MEM_COMMIT && i.Type == MEM_PRIVATE && i.Protect.0 & PAGE_WRITECOMBINE.0 == 0) {
		*sizes.entry(info.AllocationBase as usize).or_default() += info.RegionSize as u64;
	}
	let mut sizes: Vec<u64> = sizes.into_values().collect();
	sizes.sort_unstable_by(|a, b| b.cmp(a));
	sizes[..sizes.len().min(12)].iter().map(|&size| format!("{:.2}", size as f64 / MB)).collect::<Vec<_>>().join("、")
}

fn module_name(process: HANDLE, base: usize) -> String {
	let mut path = [0u16; 260];
	let length = unsafe { GetMappedFileNameW(process, base as *const _, &mut path) } as usize;
	let path = String::from_utf16_lossy(&path[..length]);
	path.rsplit('\\').next().unwrap_or_default().to_owned()
}

fn counters(process: HANDLE) -> PROCESS_MEMORY_COUNTERS_EX2 {
	let mut counters = PROCESS_MEMORY_COUNTERS_EX2 { cb: size_of::<PROCESS_MEMORY_COUNTERS_EX2>() as u32, ..Default::default() };
	let size = counters.cb;
	let _ = unsafe { GetProcessMemoryInfo(process, (&raw mut counters).cast(), size) };
	counters
}

/// 一个进程的私有内存，单位 MB。取不到时是 0。
pub fn private_memory(process: HANDLE) -> f64 {
	counters(process).PrivateUsage as f64 / MB
}

/// 只读查看另一个进程的内存构成，用来和 WPF 版对照。
pub fn inspect(id: u32) -> windows::core::Result<String> {
	unsafe {
		let process = OpenProcess(PROCESS_QUERY_INFORMATION | PROCESS_VM_READ, false, id)?;
		let text = breakdown(process);
		let _ = CloseHandle(process);
		Ok(text)
	}
}

/// 进程用掉的 CPU 时间，单位秒，按处理器周期算。
///
/// `cpu_seconds` 是系统每 15.6 毫秒抽样一次记的，对每秒只醒几十次、每次不到一毫秒的程序很不准。
pub fn exact_cpu_seconds() -> f64 {
	exact_cpu_seconds_of(unsafe { GetCurrentProcess() })
}

/// 同上，另一个进程的。
pub fn exact_cpu_seconds_of(process: HANDLE) -> f64 {
	static RATE: OnceLock<f64> = OnceLock::new();
	let rate = *RATE.get_or_init(|| {
		// 当前线程空转 20 毫秒，看走了多少周期。
		let cycles = || {
			let mut value = 0;
			let _ = unsafe { QueryThreadCycleTime(GetCurrentThread(), &mut value) };
			value
		};
		let (from, start) = (cycles(), now());
		while now() - start < 0.02 {
			std::hint::spin_loop();
		}
		(cycles() - from) as f64 / (now() - start)
	});
	let mut value = 0;
	let _ = unsafe { QueryProcessCycleTime(process, &mut value) };
	value as f64 / rate
}

/// 本进程累计的 CPU 时间，单位秒。
pub fn cpu_seconds() -> f64 {
	let (mut created, mut exited, mut kernel, mut user) = (FILETIME::default(), FILETIME::default(), FILETIME::default(), FILETIME::default());
	let process: HANDLE = unsafe { GetCurrentProcess() };
	if unsafe { GetProcessTimes(process, &mut created, &mut exited, &mut kernel, &mut user) }.is_err() {
		return 0.0;
	}
	let seconds = |t: FILETIME| ((u64::from(t.dwHighDateTime) << 32) | u64::from(t.dwLowDateTime)) as f64 / 1e7;
	seconds(kernel) + seconds(user)
}

/// 一次合成器唤醒的记录，时刻单位都是秒。
#[derive(Clone, Copy, Debug, Default)]
pub struct Frame {
	/// 开始等合成器时钟的时刻。
	pub waited: f64,
	/// 等到合成器时钟的时刻。
	pub woke: f64,
	/// 读到鼠标位置的时刻。
	pub input: f64,
	/// 提交完成的时刻。
	pub done: f64,
	/// 唤醒时合成器最新的帧号。
	pub id: u64,
	/// 这一帧预计上屏的时刻，取自合成器统计，取不到时为 0。
	pub target: f64,
	pub committed: bool,
}

/// 一段连续拖动或动画的全部帧。
#[derive(Default)]
pub struct FrameLog {
	frames: Vec<Frame>,
}

impl FrameLog {
	pub fn start(&mut self) {
		self.frames.clear();
		self.frames.reserve(4096);
	}

	pub fn push(&mut self, frame: Frame) {
		self.frames.push(frame);
	}

	pub fn summary(&self) -> Summary {
		Summary::new(&self.frames, refresh_clock())
	}

	/// 把逐帧数据追加到 CSV，时刻单位毫秒，供事后分析漏帧。
	pub fn dump(&self, path: &Path) -> std::io::Result<()> {
		let mut text = String::from("id,woke,input,done,target,committed,waited\n");
		for f in &self.frames {
			let ms = |at: f64| at * 1000.0;
			text += &format!("{},{:.3},{:.3},{:.3},{:.3},{},{:.3}\n", f.id, ms(f.woke), ms(f.input), ms(f.done), ms(f.target), u8::from(f.committed), ms(f.waited));
		}
		OpenOptions::new().create(true).append(true).open(path)?.write_all(text.as_bytes())
	}
}

/// 取合成器最新的帧号和它预计上屏的时刻。取不到时都是 0。
pub fn compositor_frame() -> (u64, f64) {
	clock::frame().map_or((0, 0.0), |(id, target)| (id, target as f64 / qpc_frequency()))
}

/// 最近一次屏幕刷新的时刻和刷新周期，单位秒。取不到时按 60 Hz。
fn refresh_clock() -> (f64, f64) {
	let mut info = DWM_TIMING_INFO { cbSize: size_of::<DWM_TIMING_INFO>() as u32, ..Default::default() };
	match unsafe { DwmGetCompositionTimingInfo(HWND::default(), &mut info) } {
		Ok(()) if info.qpcRefreshPeriod > 0 => (info.qpcVBlank as f64 / qpc_frequency(), info.qpcRefreshPeriod as f64 / qpc_frequency()),
		_ => (now(), 1.0 / 60.0),
	}
}

fn qpc_frequency() -> f64 {
	let mut value = 0;
	let _ = unsafe { QueryPerformanceFrequency(&mut value) };
	value as f64
}

#[derive(Debug, Default, PartialEq)]
pub struct Summary {
	pub seconds: f64,
	pub wakes: usize,
	pub commits: usize,
	/// 这段时间里屏幕刷新的次数，以及其中没赶上的次数和最长连续几次。位置没变、不需要新画面的不算漏。
	pub refreshes: u64,
	pub missed: u64,
	pub longest_gap: u64,
	/// 第一阶段的算法记出来的漏帧：按提交时刻归到最近的刷新，处理超过半个周期就会误记。
	pub missed_by_commit: u64,
	/// 合成器这段时间合成的次数。它自己少合成时，本程序再快也补不上。旧系统上取不到。
	pub composed: Option<u64>,
	/// 以下依次为中位数、99 分位、最大值，单位毫秒。唤醒间隔拉长而处理时间正常，说明线程醒晚了，不是画得慢。
	pub wake: [f64; 3],
	pub interval: [f64; 3],
	pub work: [f64; 3],
	pub input_to_commit: [f64; 3],
	pub input_to_screen: Option<[f64; 3]>,
}

impl Summary {
	/// `clock` 是屏幕某次刷新的时刻和刷新周期，单位秒。
	pub fn new(frames: &[Frame], clock: (f64, f64)) -> Self {
		let commits: Vec<&Frame> = frames.iter().filter(|f| f.committed).collect();
		let (Some(first), Some(last)) = (commits.first(), commits.last()) else {
			return Self { wakes: frames.len(), ..Default::default() };
		};
		let (phase, period) = clock;
		// 醒来紧跟在刷新之后，以刷新时刻为中心划分周期，前后差一点不会算到隔壁。
		let nearest = |at: f64| ((at - phase) / period).round() as i64;
		// 在下一次刷新之前做完就赶得上，超过一个周期才顺延。
		let slot = |f: &Frame| nearest(f.woke) + ((f.done - f.woke) / period) as i64;
		let gaps = |slots: Vec<i64>| slots.windows(2).map(|p| (p[1] - p[0] - 1).max(0) as u64).collect::<Vec<_>>();
		let late = gaps(frames.iter().map(slot).collect());
		let missed_by_commit = gaps(frames.iter().map(|f| nearest(f.done)).collect()).iter().sum();
		// 这次唤醒之后提交的内容，最早进入下一个合成帧，用下一次唤醒看到的预计上屏时刻估算。
		let to_screen: Vec<f64> = frames.windows(2).filter(|p| p[0].committed && p[1].target > 0.0).map(|p| p[1].target - p[0].input).collect();
		Self {
			seconds: last.woke - first.woke,
			wakes: frames.len(),
			commits: commits.len(),
			refreshes: (slot(last) - slot(first) + 1) as u64,
			missed: late.iter().sum(),
			longest_gap: late.iter().copied().max().unwrap_or_default(),
			missed_by_commit,
			composed: (last.id > 0).then(|| last.id.saturating_sub(first.id) + 1),
			wake: percentiles(frames.windows(2).map(|p| p[1].woke - p[0].woke).collect()),
			interval: percentiles(commits.windows(2).map(|p| p[1].done - p[0].done).collect()),
			work: percentiles(commits.iter().map(|f| f.done - f.woke).collect()),
			input_to_commit: percentiles(commits.iter().map(|f| f.done - f.input).collect()),
			input_to_screen: (!to_screen.is_empty()).then(|| percentiles(to_screen)),
		}
	}
}

fn percentiles(mut values: Vec<f64>) -> [f64; 3] {
	if values.is_empty() {
		return [0.0; 3];
	}
	values.sort_by(f64::total_cmp);
	let at = |q: f64| values[((values.len() - 1) as f64 * q).round() as usize] * 1000.0;
	[at(0.5), at(0.99), at(1.0)]
}

impl fmt::Display for Summary {
	fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
		let row = |v: [f64; 3]| format!("{:.2} / {:.2} / {:.2}", v[0], v[1], v[2]);
		let missing = || "不可用".to_owned();
		write!(
			f,
			"{:.2} 秒，屏幕刷新 {} 次，漏掉 {} 次（最长连续 {} 次，旧算法 {} 次）；合成器合成 {} 次，唤醒 {} 次，提交 {} 次；毫秒（中位 / 99 分位 / 最大）：唤醒间隔 {}，提交间隔 {}，每帧处理 {}，输入到提交 {}，输入到预计上屏 {}",
			self.seconds,
			self.refreshes,
			self.missed,
			self.longest_gap,
			self.missed_by_commit,
			self.composed.map_or_else(missing, |n| n.to_string()),
			self.wakes,
			self.commits,
			row(self.wake),
			row(self.interval),
			row(self.work),
			row(self.input_to_commit),
			self.input_to_screen.map_or_else(missing, row),
		)
	}
}

#[cfg(test)]
mod tests {
	use super::*;

	fn frame(id: u64, at: f64, committed: bool) -> Frame {
		Frame { waited: at - 0.003, woke: at, input: at + 0.0001, done: at + 0.001, id, target: at + 0.004, committed }
	}

	/// 每 4 毫秒刷新一次，第 0 毫秒正好有一次刷新。
	const CLOCK: (f64, f64) = (0.0, 0.004);

	#[test]
	fn steady_run_misses_nothing() {
		let frames: Vec<Frame> = (0..10).map(|i| frame(100 + i, i as f64 * 0.004, true)).collect();
		let s = Summary::new(&frames, CLOCK);
		assert_eq!((s.commits, s.refreshes, s.composed, s.missed, s.longest_gap), (10, 10, Some(10), 0, 0));
		assert!((s.interval[0] - 4.0).abs() < 1e-6);
		// 提交后落到下一帧：4 + 4 - 0.1。
		assert!((s.input_to_screen.unwrap()[0] - 7.9).abs() < 1e-6);
	}

	#[test]
	fn old_systems_still_count_misses() {
		// 没有合成器的帧号和预计上屏的时刻，漏帧只看唤醒的时刻，照样数得出来。
		let frames: Vec<Frame> = [0, 1, 4, 5].map(|i| Frame { id: 0, target: 0.0, ..frame(0, f64::from(i) * 0.004, true) }).into();
		let s = Summary::new(&frames, CLOCK);
		assert_eq!((s.missed, s.composed, s.input_to_screen), (2, None, None));
		assert!(s.to_string().contains("合成器合成 不可用 次"));
	}

	#[test]
	fn skipped_refreshes_are_counted() {
		let frames = [frame(1, 0.0, true), frame(2, 0.004, false), frame(5, 0.016, true), frame(6, 0.02, true)];
		let s = Summary::new(&frames, CLOCK);
		// 第 4 毫秒醒来时位置没变，不算漏；第 8、12 毫秒两次刷新没赶上。
		assert_eq!((s.commits, s.refreshes, s.missed, s.longest_gap), (3, 6, 2, 2));
	}

	#[test]
	fn jitter_around_refresh_is_not_a_miss() {
		// 唤醒时刻在刷新前后各偏 1 毫秒，每个周期仍各有一次提交。
		let frames: Vec<Frame> = (0..10).map(|i| frame(i, i as f64 * 0.004 + if i % 2 == 0 { 0.001 } else { -0.001 }, true)).collect();
		assert_eq!(Summary::new(&frames, CLOCK).missed, 0);
	}

	#[test]
	fn slow_but_timely_work_is_not_a_miss() {
		let mut frames: Vec<Frame> = (0..5).map(|i| frame(i, i as f64 * 0.004, true)).collect();
		// 处理了 2.7 毫秒，超过半个周期，但赶在下一次刷新之前。旧算法会误记一次。
		frames[2].done = frames[2].woke + 0.0027;
		let s = Summary::new(&frames, CLOCK);
		assert_eq!((s.missed, s.missed_by_commit), (0, 1));
		// 超过一个周期就真的晚了。
		frames[2].done = frames[2].woke + 0.0045;
		assert_eq!(Summary::new(&frames, CLOCK).missed, 1);
	}

	#[test]
	fn empty_log_is_zero() {
		assert_eq!(Summary::new(&[], CLOCK), Summary::default());
	}
}
