//! 系统自带的解码放不了时，借用电脑上已经装着的 DirectShow 解码器，比如 LAV。经典版的播放器也会这样。
//!
//! 第三方解码器可能崩溃、卡住或者占很多内存，所以另开一个播放进程，见 [`graph`]，窗口这边只收画面和进度。
//! 它没了、或者太久没有消息就结束它，当作放不了，预览窗口照常能用。预览窗口本来就是单独的进程，桌面和分区更碰不到。
//!
//! 不带任何解码器，也不劝用户装。电脑上没有合适的，和没有这个模块时一样。

pub mod graph;
mod pool;

use std::io::{BufRead, BufReader, Write};
use std::os::windows::io::AsRawHandle;
use std::process::{Child, ChildStdout};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use windows::Win32::Foundation::HANDLE;
use windows::Win32::System::Threading::{GetCurrentProcess, TerminateProcess};
use windows::core::Owned;

use super::media::{Heard, Signal};
use crate::metrics::{log, now};
use crate::preview::worker::confine;
use crate::ui::window::Poster;
use pool::{Frame, Pool};

/// 播放进程的参数。
pub const ARGUMENT: &str = "--play";

/// 打开最多等这么久，外置硬盘可能要先转起来。以后这么久没有消息就是卡住了。
const OPENING: Duration = Duration::from_secs(20);
const SILENT: Duration = Duration::from_secs(5);
/// 自动检查的替身不用等这么久。
const HASTY: Duration = Duration::from_secs(2);
/// 不要了以后给它这么久自己收拾。
const LEAVING: Duration = Duration::from_millis(500);
/// 它最多占这么多内存。解 4K、8K 的画面本来就要不少。
const MOST_MEMORY: usize = 4 << 30;

/// 对播放进程说的，每行一条。
#[derive(Clone, Debug, Serialize, Deserialize)]
enum Order {
	Open { path: String, volume: f64, act: Act },
	Play(bool),
	/// 拖到第几秒，是第几次拖。
	Seek(f64, u32),
	Volume(f64),
}

/// 播放进程说的。
#[derive(Clone, Debug, Serialize, Deserialize)]
enum Word {
	Ready { length: f64, sound: bool, picture: Option<Picture> },
	/// 停着，来了新的画面。
	Frame,
	/// 播到第几秒，是第几次拖动以后的。没有别的可说时也隔一会儿说一次。
	At(f64, u32),
	Ended,
	Failed { step: String, code: i32 },
}

/// 画面放在哪里：共用内存在播放进程那边的句柄、一张最多多少字节，和宽高比。
#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
struct Picture {
	section: usize,
	room: usize,
	shape: (u32, u32),
}

/// 自动检查用的替身。平时都是 `Real`。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Act {
	#[default]
	Real,
	/// 打开时崩溃、打开时卡住。
	CrashOpening,
	StallOpening,
	/// 播到一半崩溃、拖动时卡住。
	CrashPlaying,
	StallSeeking,
}

impl Act {
	fn opening(self) {
		match self {
			Self::CrashOpening => crash(),
			Self::StallOpening => stall(),
			Self::Real | Self::CrashPlaying | Self::StallSeeking => {}
		}
	}

	fn playing(self, at: f64) {
		if self == Self::CrashPlaying && at > 0.5 {
			crash();
		}
	}

	fn seeking(self) {
		if self == Self::StallSeeking {
			stall();
		}
	}
}

/// 和第三方解码器崩溃一样，什么都不收拾就没了。直接结束自己，不惊动 Windows 的错误报告。
fn crash() {
	let _ = unsafe { TerminateProcess(GetCurrentProcess(), 0xC000_0005) };
}

fn stall() {
	std::thread::sleep(Duration::from_secs(3600));
}

fn say(word: &Word) {
	let mut output = std::io::stdout().lock();
	let _ = writeln!(output, "{}", serde_json::to_string(word).expect("只有文字和数"));
	let _ = output.flush();
}

/// 播放进程说过的，合在一起。
struct State {
	heard: Instant,
	opened: bool,
	/// 已经告诉过窗口放不了，只说一次。
	failed: bool,
	length: f64,
	sound: bool,
	/// 在第几秒、什么时候说的、是第几次拖动以后的。
	at: (f64, f64, u32),
	pool: Option<Pool>,
	shape: (u32, u32),
}

type Shared = Arc<Mutex<State>>;

fn lock(state: &Shared) -> MutexGuard<'_, State> {
	state.lock().unwrap_or_else(|e| e.into_inner())
}

/// 说给窗口听，带着是第几个播放器。
#[derive(Clone, Copy)]
struct Teller {
	poster: Poster,
	number: u32,
}

impl Teller {
	fn tell(self, signal: Signal) {
		self.poster.send(Heard(signal, self.number));
	}

	fn fail(self, state: &Shared, why: std::fmt::Arguments, code: i32) {
		let mut state = lock(state);
		if !std::mem::replace(&mut state.failed, true) {
			log(format_args!("借用的解码器：{why}"));
			drop(state);
			self.tell(Signal::Failed { error: 0, code });
		}
	}
}

/// 窗口这一头的播放器。丢掉它，播放进程马上没有声音，跟着结束。
pub struct Player {
	orders: Sender<Order>,
	state: Shared,
	/// 拖动过几次，拖动以前说的进度不算。
	turn: u32,
	playing: bool,
	/// 自动检查时不出声。
	silent: bool,
}

impl Player {
	/// 打开以后先停着，能放了会说 [`Signal::Ready`]。启动进程要二三十毫秒，都在另外的线程里。
	pub fn open(path: &str, (number, poster): (u32, Poster), volume: f64, silent: bool, act: Act) -> Self {
		let (orders, receiver) = channel();
		let _ = orders.send(Order::Open { path: path.to_owned(), volume: if silent { 0.0 } else { volume }, act });
		let state = State { heard: Instant::now(), opened: false, failed: false, length: 0.0, sound: false, at: (0.0, 0.0, 0), pool: None, shape: (1, 1) };
		let state = Arc::new(Mutex::new(state));
		let shared = state.clone();
		std::thread::spawn(move || attend(&receiver, &shared, Teller { poster, number }, act));
		Self { orders, state, turn: 0, playing: false, silent }
	}

	fn order(&self, order: Order) {
		let _ = self.orders.send(order);
	}

	pub fn play(&mut self, on: bool) {
		// 停下来的那一刻从这里算起，不等它说。
		let at = self.time().map_or(0.0, |t| t.0);
		let mut state = lock(&self.state);
		state.at = (at, now(), state.at.2);
		drop(state);
		self.playing = on;
		self.order(Order::Play(on));
	}

	/// 播到第几秒和一共几秒，还不知道多长时是空的。它隔一会儿才说一次，中间的自己往下数。
	pub fn time(&self) -> Option<(f64, f64)> {
		let state = lock(&self.state);
		let past = if self.playing { (now() - state.at.1).clamp(0.0, 1.0) } else { 0.0 };
		(state.length > 0.0).then(|| ((state.at.0 + past).clamp(0.0, state.length), state.length))
	}

	pub fn seek(&mut self, to: f64) {
		self.turn += 1;
		lock(&self.state).at = (to, now(), self.turn);
		self.order(Order::Seek(to, self.turn));
	}

	pub fn volume(&self, volume: f64) {
		if !self.silent {
			self.order(Order::Volume(volume));
		}
	}

	pub fn has_video(&self) -> bool {
		lock(&self.state).pool.is_some()
	}

	pub fn has_sound(&self) -> bool {
		lock(&self.state).sound
	}

	pub fn shape(&self) -> f32 {
		let shape = lock(&self.state).shape;
		shape.0 as f32 / shape.1 as f32
	}

	/// 有新的画面就交给 `show`，`again` 是没有新的也把手里的再给一次。返回给了没有。
	pub fn show(&self, again: bool, show: impl FnOnce(Frame) -> bool) -> bool {
		let mut state = lock(&self.state);
		let frame = state.pool.as_mut().and_then(|pool| pool.read().or_else(|| if again { pool.last() } else { None }));
		// 取走的这一张在下次取以前不会被改。
		frame.is_some_and(show)
	}
}

/// 守着播放进程：把话传过去，太久没有回音就结束它。窗口不要了也在这里收拾。
fn attend(orders: &Receiver<Order>, state: &Shared, teller: Teller, act: Act) {
	let (mut child, job) = match start() {
		Ok(started) => started,
		Err(error) => return teller.fail(state, format_args!("启动不了播放进程：{error}"), 0),
	};
	let mut pipe = child.stdin.take().expect("已要求建管道");
	let output = child.stdout.take().expect("已要求建管道");
	let process = child.as_raw_handle() as usize;
	lock(state).heard = Instant::now();
	std::thread::scope(|scope| {
		// 进程没了，这边读到头就结束。
		scope.spawn(|| listen(output, process, state, teller));
		loop {
			match orders.recv_timeout(Duration::from_millis(250)) {
				Ok(order) => {
					let line = serde_json::to_string(&order).expect("只有文字和数");
					if writeln!(pipe, "{line}").is_err() {
						break;
					}
				}
				Err(RecvTimeoutError::Timeout) => {}
				Err(RecvTimeoutError::Disconnected) => {
					lock(state).failed = true;
					drop(pipe);
					let until = Instant::now() + LEAVING;
					while matches!(child.try_wait(), Ok(None)) && Instant::now() < until {
						std::thread::sleep(Duration::from_millis(10));
					}
					break;
				}
			}
			let seen = lock(state);
			let patience = if act != Act::Real { HASTY } else if seen.opened { SILENT } else { OPENING };
			let (silent, failed) = (seen.heard.elapsed() > patience, seen.failed);
			drop(seen);
			if silent {
				teller.fail(state, format_args!("{} 秒没有消息，结束它", patience.as_secs()), 0);
			}
			if silent || failed {
				break;
			}
		}
		// 关掉作业，它和它启动的都结束。
		drop(job);
		let _ = child.wait();
	});
}

fn start() -> std::io::Result<(Child, Owned<HANDLE>)> {
	let mut child = crate::jobs::spawn(&[ARGUMENT], true, true)?;
	// 收到要放的文件才开始干活，在那之前限制好就行。
	let job = confine(&child, MOST_MEMORY).inspect_err(|_| _ = child.kill())?;
	Ok((child, unsafe { Owned::new(job) }))
}

/// 听播放进程说话，直到它没了。
fn listen(output: ChildStdout, process: usize, state: &Shared, teller: Teller) {
	for line in BufReader::new(output).lines().map_while(Result::ok) {
		let Ok(word) = serde_json::from_str::<Word>(&line) else {
			break;
		};
		lock(state).heard = Instant::now();
		match word {
			Word::Ready { length, sound, picture } => {
				let pool = picture.map(|p| Pool::open(HANDLE(process as *mut _), p.section, p.room)).transpose();
				let pool = match pool {
					Ok(pool) => pool,
					Err(error) => return teller.fail(state, format_args!("打不开它放画面的内存：{error}"), error.code().0),
				};
				log(format_args!("借用的解码器：打开了，{length:.1} 秒，{}，{}", if pool.is_some() { "有画面" } else { "没有画面" }, if sound { "有声音" } else { "没有声音" }));
				let mut state = lock(state);
				(state.opened, state.length, state.sound, state.pool) = (true, if length.is_finite() { length } else { 0.0 }, sound, pool);
				state.shape = picture.map(|p| p.shape).filter(|s| s.0 > 0 && s.1 > 0).unwrap_or((1, 1));
				let seen = state.pool.is_some();
				drop(state);
				teller.tell(Signal::Ready);
				if seen {
					// 第一帧在说之前就到了。
					teller.tell(Signal::Frame);
				}
			}
			Word::Frame => teller.tell(Signal::Frame),
			Word::At(at, turn) => {
				let mut state = lock(state);
				if turn >= state.at.2 && at.is_finite() {
					state.at = (at, now(), turn);
				}
			}
			Word::Ended => teller.tell(Signal::Ended),
			Word::Failed { step, code } => return teller.fail(state, format_args!("{step}，{code:#010X} {}", windows::core::HRESULT(code).message().trim()), code),
		}
	}
	teller.fail(state, format_args!("播放进程意外退出"), 0);
}
