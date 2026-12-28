//! 用 PowerToys Peek 预览。规则与 WPF 版 `Core/PeekPreview.cs` 一致。
//!
//! Peek 开着时再启动一次不会换文件，所以要记住开着的是哪一个：同样的文件再按一次是收起，换了文件就先关掉旧的再开新的。
//! 只操作自己启动并且核对过的那个进程。程序提升过时也要让 Peek 按平常的权限运行，由资源管理器启动一个辅助进程，
//! 辅助进程启动 Peek，再把进程号交回来。

use std::fs::File;
use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use windows::Win32::Foundation::{ERROR_INVALID_DATA, ERROR_INVALID_PARAMETER, HANDLE, HWND, LPARAM, WAIT_OBJECT_0, WPARAM};
use windows::Win32::System::Threading::{OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SYNCHRONIZE, WaitForSingleObject};
use windows::Win32::UI::WindowsAndMessaging::{EnumWindows, GetClassNameW, GetWindowThreadProcessId, IsWindowVisible, PostMessageW, WM_CLOSE};
use windows::core::{BOOL, Error, Owned, PCWSTR, Result, w};

use super::{folder_of, pipe};
use crate::launch::{image_of, started_at};
use crate::metrics::{log, log_path};
use crate::operate::exact_all;
use crate::{digest, text};

/// 辅助进程的启动参数，后面是管道的名称。
pub const LAUNCHER: &str = "--launch-peek";

/// 它的预览窗口的类名。
pub const CLASS: PCWSTR = w!("WinUIDesktopWin32WindowClass");

/// 第一次启动最多等它这么久出窗口。
const PATIENCE: Duration = Duration::from_secs(5);

/// 请它关窗口以后最多等这么久。
const FAREWELL: Duration = Duration::from_secs(3);

/// 等资源管理器把辅助进程启动起来，和等它回话。
const HANDOVER: Duration = Duration::from_secs(5);

/// 用它看哪些文件。
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Request {
	program: PathBuf,
	#[serde(with = "exact_all")]
	files: Vec<PathBuf>,
}

impl Request {
	pub const fn new(program: PathBuf, files: Vec<PathBuf>) -> Self {
		Self { program, files }
	}

	fn same(&self, other: &Self) -> bool {
		self.files.len() == other.files.len() && self.files.iter().zip(&other.files).all(|(a, b)| text::same(&a.to_string_lossy(), &b.to_string_lossy()))
	}
}

/// 一次次按下空格以后想看的是什么：和现在一样就是收起。
fn toggled(now: Option<Request>, pressed: Vec<Request>) -> Option<Request> {
	pressed.into_iter().fold(now, |now, next| if now.is_some_and(|n| n.same(&next)) { None } else { Some(next) })
}

/// 一个开着的 Peek。单元测试用假的。
trait View {
	fn gone(&self) -> bool;
	/// 等它退出，返回退了没有。
	fn wait(&self, patience: Duration) -> bool;
	fn shown(&self) -> bool;
	fn close(&self) -> Result<()>;
}

struct Active<V> {
	request: Request,
	view: V,
	/// 出过窗口。
	seen: bool,
	started: Instant,
}

enum Closed {
	Done,
	/// 用户已经自己关了。
	Already,
	/// 还没出窗口，现在关不了。
	Starting,
}

struct Keeper<V, S> {
	start: S,
	active: Option<Active<V>>,
	/// 等窗口出来以后再切换成这个，里面是空的就是收起。
	later: Option<Option<Request>>,
	patience: Duration,
}

impl<V: View, S: Fn(&Request) -> Result<V>> Keeper<V, S> {
	const fn new(start: S, patience: Duration) -> Self {
		Self { start, active: None, later: None, patience }
	}

	/// 一直做到没有人再来按。
	fn run(&mut self, orders: &Receiver<Request>) {
		loop {
			let pressed = match self.pause() {
				None => orders.recv().map_err(|_| RecvTimeoutError::Disconnected),
				Some(time) => orders.recv_timeout(time),
			};
			let pressed = match pressed {
				Ok(first) => std::iter::once(first).chain(orders.try_iter()).collect(),
				Err(RecvTimeoutError::Timeout) => Vec::new(),
				Err(RecvTimeoutError::Disconnected) => return,
			};
			self.look();
			let settled = self.active.as_ref().is_none_or(|a| a.seen || a.view.gone());
			if pressed.is_empty() && (self.later.is_none() || !settled) {
				continue;
			}
			if let Err(error) = self.turn(pressed, || orders.try_iter().collect()) {
				log(format_args!("切换 Peek 的预览失败：{error}"));
			}
		}
	}

	/// 窗口还没出来时要不时看一眼，过了时限就看得少一些。平时不用醒。
	fn pause(&self) -> Option<Duration> {
		let active = self.active.as_ref().filter(|a| !a.seen && !a.view.gone())?;
		Some(Duration::from_millis(if active.started.elapsed() < self.patience { 100 } else { 1000 }))
	}

	fn look(&mut self) {
		if let Some(active) = &mut self.active {
			active.seen |= active.view.shown();
		}
	}

	/// `more` 是在这期间又按下的。
	fn turn(&mut self, pressed: Vec<Request>, more: impl Fn() -> Vec<Request>) -> Result<()> {
		self.active.take_if(|a| a.view.gone());
		let waiting = self.later.take();
		let deferred = waiting.is_some();
		let mut wanted = toggled(waiting.unwrap_or_else(|| self.active.as_ref().map(|a| a.request.clone())), pressed.clone());
		if let Some(active) = &mut self.active {
			if wanted.as_ref().is_some_and(|w| w.same(&active.request)) && (!active.seen || active.view.shown()) {
				return Ok(());
			}
			match Self::close(active, self.patience)? {
				Closed::Done => {}
				// 用户自己关了，从什么也没开算起。
				Closed::Already if !deferred => wanted = toggled(None, pressed),
				Closed::Already => {}
				Closed::Starting => {
					wanted = toggled(wanted, more());
					if wanted.as_ref().is_none_or(|w| !w.same(&active.request)) {
						log("等了很久，Peek 的窗口还没有出来，出来以后再切换");
						self.later = Some(wanted);
					}
					return Ok(());
				}
			}
			self.active = None;
		}
		// 等旧窗口关掉的时候又按过，连着换几个文件可以直接开最后一个。
		if let Some(request) = toggled(wanted, more()) {
			let view = (self.start)(&request)?;
			self.active = Some(Active { request, view, seen: false, started: Instant::now() });
		}
		Ok(())
	}

	fn close(active: &mut Active<V>, patience: Duration) -> Result<Closed> {
		while !active.view.gone() {
			if active.view.shown() {
				active.seen = true;
				active.view.close()?;
				// 有的版本收起窗口以后还要再整理一会儿才退出，看不见了就算关了。
				if !active.view.wait(FAREWELL) && active.view.shown() {
					return Err(Error::new(windows::Win32::Foundation::E_FAIL, "Peek 收到关闭的请求以后窗口还在"));
				}
				return Ok(Closed::Done);
			}
			if active.seen {
				return Ok(Closed::Already);
			}
			if active.started.elapsed() >= patience {
				return Ok(Closed::Starting);
			}
			active.view.wait(Duration::from_millis(50));
		}
		Ok(Closed::Already)
	}
}

/// 开一个线程专门照看它。
pub fn start() -> Sender<Request> {
	let (sender, orders) = channel();
	std::thread::spawn(move || Keeper::new(open, PATIENCE).run(&orders));
	sender
}

/// 开着的 Peek 进程。握着句柄，它退出以后进程号不会被别的进程用掉。
struct Process {
	handle: Owned<HANDLE>,
	id: u32,
}

impl Process {
	/// 核对过启动时刻和程序才认。
	fn take(id: u32, started: u64, program: &Path) -> Result<Self> {
		let handle = unsafe { Owned::new(OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_SYNCHRONIZE, false, id)?) };
		let same = |image: PathBuf| std::fs::canonicalize(image).ok().zip(std::fs::canonicalize(program).ok()).is_some_and(|(a, b)| a == b);
		if started_at(id) != Some(started) || !image_of(id).is_some_and(same) {
			return Err(Error::new(ERROR_INVALID_DATA.to_hresult(), "启动的 Peek 已经不是那个进程了"));
		}
		Ok(Self { handle, id })
	}

	/// 看得见的预览窗口。它可能有主人窗口，也算。
	fn window(&self) -> Option<HWND> {
		struct Search(u32, Option<HWND>);
		unsafe extern "system" fn each(window: HWND, search: LPARAM) -> BOOL {
			let search = unsafe { &mut *(search.0 as *mut Search) };
			let mut process = 0;
			let mut class = [0u16; 64];
			let length = unsafe {
				GetWindowThreadProcessId(window, Some(&mut process));
				if process != search.0 || !IsWindowVisible(window).as_bool() {
					return true.into();
				}
				GetClassNameW(window, &mut class) as usize
			};
			if class[..length] == *unsafe { CLASS.as_wide() } {
				search.1 = Some(window);
			}
			search.1.is_none().into()
		}
		let mut search = Search(self.id, None);
		let _ = unsafe { EnumWindows(Some(each), LPARAM(&raw mut search as isize)) };
		search.1
	}
}

impl View for Process {
	fn gone(&self) -> bool {
		self.wait(Duration::ZERO)
	}

	fn wait(&self, patience: Duration) -> bool {
		unsafe { WaitForSingleObject(*self.handle, patience.as_millis() as u32) == WAIT_OBJECT_0 }
	}

	fn shown(&self) -> bool {
		self.window().is_some()
	}

	fn close(&self) -> Result<()> {
		let Some(window) = self.window() else {
			return Ok(());
		};
		unsafe { PostMessageW(Some(window), WM_CLOSE, WPARAM(0), LPARAM(0)) }.or_else(|error| if self.shown() { Err(error) } else { Ok(()) })
	}
}

/// 辅助进程的回话：Peek 的进程号和启动时刻，或者没能启动的原因。
type Answer = std::result::Result<(u32, u64), String>;

/// 启动一个 Peek。
fn open(request: &Request) -> Result<Process> {
	let name = format!("Partita.Peek.{}", digest::hex(&digest::random::<16>()));
	let mut server = pipe::Server::new(&name)?;
	if let Err(error) = call(&name) {
		if crate::app::elevated() {
			return Err(error);
		}
		// 本来就是平常的权限，自己启动也一样。辅助进程没有起来，不会开出两份。
		log(format_args!("资源管理器没能启动 Peek 的辅助进程，由本程序启动：{error}"));
		let child = launch(request)?;
		return Process::take(child.id(), started_at(child.id()).unwrap_or_default(), &request.program);
	}
	server.accept(HANDOVER)?;
	// 同一个用户的别的程序也连得上，只认本程序。
	let own = std::env::current_exe()?;
	if image_of(server.client()?).as_deref() != Some(&own) {
		return Err(Error::new(ERROR_INVALID_DATA.to_hresult(), "连上来的不是辅助进程"));
	}
	server.write(&line(request)?)?;
	let answer: Answer = serde_json::from_str(&server.line(HANDOVER)?).map_err(std::io::Error::from)?;
	let (id, started) = answer.map_err(|error| Error::new(windows::Win32::Foundation::E_FAIL, error))?;
	let process = Process::take(id, started, &request.program)?;
	server.write(b"\n")?;
	Ok(process)
}

fn line(what: &impl Serialize) -> Result<Vec<u8>> {
	let mut line = serde_json::to_vec(what).map_err(std::io::Error::from)?;
	line.push(b'\n');
	Ok(line)
}

/// 请资源管理器启动辅助进程。
fn call(name: &str) -> Result<()> {
	let own = std::env::current_exe()?;
	let arguments = format!("{LAUNCHER} {name} --log {}", crate::autostart::quote(&log_path().to_string_lossy()));
	let folder = own.parent().unwrap_or(Path::new("")).to_owned();
	super::start_program(&crate::launch::Program { path: own, arguments, folder, alone: false })
}

/// 启动 Peek 本身。
fn launch(request: &Request) -> Result<Child> {
	let (program, first) = (&request.program, request.files.first());
	let Some(first) = first.filter(|_| program.is_absolute() && program.file_name().is_some_and(|n| n.eq_ignore_ascii_case("PowerToys.Peek.UI.exe"))) else {
		return Err(ERROR_INVALID_PARAMETER.to_hresult().into());
	};
	Ok(Command::new(program).args(&request.files).current_dir(folder_of(first, program)).spawn()?)
}

/// 辅助进程的入口。主程序没有收下，就把刚启动的 Peek 关掉。
pub fn serve(name: &str) -> Result<()> {
	let mut pipe = pipe::connect(name, HANDOVER, true)?;
	let mut reader = BufReader::new(pipe.try_clone()?);
	let mut words = String::new();
	reader.read_line(&mut words)?;
	let request: Request = serde_json::from_str(&words).map_err(std::io::Error::from)?;
	let mut child = match launch(&request) {
		Ok(child) => child,
		Err(error) => return answer(&mut pipe, &Err(error.message())),
	};
	let started = started_at(child.id()).unwrap_or_default();
	let taken = answer(&mut pipe, &Ok((child.id(), started))).is_ok() && reader.read_exact(&mut [0]).is_ok();
	if !taken {
		log("主程序没有收下刚启动的 Peek，把它关掉");
		if let Ok(process) = Process::take(child.id(), started, &request.program) {
			let mut active = Active { request, view: process, seen: false, started: Instant::now() };
			let _ = Keeper::<Process, fn(&Request) -> Result<Process>>::close(&mut active, PATIENCE);
		}
		// 只结束这里刚启动的这一个，已经退出的不会有影响。
		let _ = child.kill();
	}
	Ok(())
}

fn answer(pipe: &mut File, answer: &Answer) -> Result<()> {
	Ok(pipe.write_all(&line(answer)?)?)
}

#[cfg(test)]
mod tests {
	use std::cell::RefCell;
	use std::rc::Rc;

	use super::*;

	/// 假的 Peek：`state` 是还没出窗口、看得见、关了。
	#[derive(Clone, Copy, Debug, PartialEq)]
	enum State {
		Starting,
		Shown,
		Gone,
	}

	struct Fake(Rc<RefCell<State>>);

	impl View for Fake {
		fn gone(&self) -> bool {
			*self.0.borrow() == State::Gone
		}

		fn wait(&self, _: Duration) -> bool {
			self.gone()
		}

		fn shown(&self) -> bool {
			*self.0.borrow() == State::Shown
		}

		fn close(&self) -> Result<()> {
			*self.0.borrow_mut() = State::Gone;
			Ok(())
		}
	}

	type Opened = Rc<RefCell<Vec<(String, Rc<RefCell<State>>)>>>;

	fn request(names: &[&str]) -> Request {
		Request::new("Peek.exe".into(), names.iter().map(PathBuf::from).collect())
	}

	/// 打开过哪些，和照看它们的。新开的都是 `first` 这个状态。
	fn keeper(first: State) -> (Opened, Keeper<Fake, impl Fn(&Request) -> Result<Fake>>) {
		let opened = Opened::default();
		let to = opened.clone();
		let start = move |request: &Request| {
			let state = Rc::new(RefCell::new(first));
			to.borrow_mut().push((request.files[0].to_string_lossy().into_owned(), state.clone()));
			Ok(Fake(state))
		};
		(opened, Keeper::new(start, Duration::ZERO))
	}

	fn names(opened: &Opened) -> Vec<(String, State)> {
		opened.borrow().iter().map(|(name, state)| (name.clone(), *state.borrow())).collect()
	}

	fn listed(all: &[(&str, State)]) -> Vec<(String, State)> {
		all.iter().map(|&(name, state)| (name.to_owned(), state)).collect()
	}

	#[test]
	fn the_same_files_close_it_and_others_replace_it() {
		let (opened, mut keeper) = keeper(State::Shown);
		let mut press = |all: &[&[&str]]| {
			keeper.look();
			keeper.turn(all.iter().map(|names| request(names)).collect(), Vec::new).unwrap();
			names(&opened)
		};
		use State::{Gone, Shown};
		assert_eq!(press(&[&["甲"]]), listed(&[("甲", Shown)]));
		assert_eq!(press(&[&["甲"]]), listed(&[("甲", Gone)]));
		assert_eq!(press(&[&["乙"]]), listed(&[("甲", Gone), ("乙", Shown)]));
		// 换一个文件，连着按两个时直接开最后一个。
		assert_eq!(press(&[&["丙"], &["丁"]]), listed(&[("甲", Gone), ("乙", Gone), ("丁", Shown)]));
		// 按了两下同样的，还是开着。
		assert_eq!(press(&[&["丁"], &["丁"]]).len(), 3);
		// 文件多了一个也算换了，大小写不同不算。
		assert_eq!(press(&[&["丁", "戊"]]).len(), 4);
	}

	#[test]
	fn a_window_closed_by_the_user_counts_as_none() {
		let (opened, mut keeper) = keeper(State::Shown);
		keeper.turn(vec![request(&["甲"])], Vec::new).unwrap();
		keeper.look();
		*opened.borrow()[0].1.borrow_mut() = State::Gone;
		keeper.turn(vec![request(&["甲"])], Vec::new).unwrap();
		assert_eq!(names(&opened), listed(&[("甲", State::Gone), ("甲", State::Shown)]));
		// 窗口没了，进程还在整理的时候也一样。
		keeper.look();
		*opened.borrow()[1].1.borrow_mut() = State::Starting;
		keeper.turn(vec![request(&["甲"])], Vec::new).unwrap();
		assert_eq!(names(&opened).len(), 3);
	}

	#[test]
	fn a_slow_start_is_switched_later() {
		let (opened, mut keeper) = keeper(State::Starting);
		keeper.turn(vec![request(&["甲"])], Vec::new).unwrap();
		keeper.turn(vec![request(&["乙"])], Vec::new).unwrap();
		assert_eq!((names(&opened).len(), keeper.later.clone()), (1, Some(Some(request(&["乙"])))));
		// 又按了一次甲，等于还要甲，不用换了。
		keeper.turn(vec![request(&["甲"])], Vec::new).unwrap();
		assert_eq!((names(&opened).len(), keeper.later.clone()), (1, None));
		// 等的时候再按一下是收起，窗口出来以后关掉它。
		keeper.turn(vec![request(&["甲"])], Vec::new).unwrap();
		assert_eq!(keeper.later, Some(None));
		*opened.borrow()[0].1.borrow_mut() = State::Shown;
		keeper.look();
		keeper.turn(Vec::new(), Vec::new).unwrap();
		assert_eq!((names(&opened), keeper.later.is_none()), (listed(&[("甲", State::Gone)]), true));
	}

	#[test]
	fn presses_during_closing_count() {
		let (opened, mut keeper) = keeper(State::Shown);
		keeper.turn(vec![request(&["甲"])], Vec::new).unwrap();
		keeper.look();
		// 关甲、开乙的当中又按了一次乙，结果是都不开。
		keeper.turn(vec![request(&["乙"])], || vec![request(&["乙"])]).unwrap();
		assert_eq!(names(&opened), listed(&[("甲", State::Gone)]));
	}
}
