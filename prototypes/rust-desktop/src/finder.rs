//! 速览里搜本机文件的子进程：找到内置的 Everything，核对加锁分区的保护范围，发出查询，排好次序再交回主程序。
//! 规则与 WPF 版 `SearchWindow.Files` 一致。
//!
//! 选了用户自己装的 Everything 时，只问它，不启动也不退出它。它没在运行时照样能搜桌面图标，每次输入都再看一眼它回来了没有。
//!
//! 开着文件搜索时，进入速览才启动，退出速览就结束。主程序因此不用加载核对签名、加密和 Shell 的模块。

use std::cell::RefCell;
use std::collections::{HashSet, VecDeque};
use std::ffi::c_void;
use std::fmt::Display;
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, Sender, TryRecvError, channel};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::System::DataExchange::COPYDATASTRUCT;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::UI::WindowsAndMessaging::{
	CreateWindowExW, DefWindowProcW, DispatchMessageW, GetMessageW, GetWindowThreadProcessId, HWND_MESSAGE, KillTimer, MSG, MWMO_INPUTAVAILABLE, MsgWaitForMultipleObjectsEx, PM_REMOVE,
	PeekMessageW, PostQuitMessage, PostThreadMessageW, QS_ALLINPUT, RegisterClassW, ReplyMessage, SMTO_ABORTIFHUNG, SendMessageTimeoutW, SetTimer, WINDOW_EX_STYLE, WINDOW_STYLE, WM_COPYDATA,
	WM_NULL, WM_TIMER, WM_USER, WNDCLASSW, WS_CAPTION, WS_CHILD, WS_POPUP, WS_VISIBLE,
};
use windows::core::{HSTRING, PCWSTR, Result, w};

use crate::bundled::{Bundle, Endpoint, External, Issue, Rebuild, Startup, class};
use crate::digest::{keyed, random};
use crate::everything::{self, EXTRA, LIMIT};
use crate::files::{Reporter, Update};
use crate::guard::Guard;
use crate::jobs::spawn;
use crate::metrics::log;
use crate::search::{self, Found, abbreviation};
use crate::usage::FileUsage;
use crate::{helper, text};

/// 停下来这么久才开始搜，连着打字时不用每个字都搜。
const SETTLE: Duration = Duration::from_millis(150);
/// 从停下来到出结果最多等多久。
const BUDGET: Duration = Duration::from_millis(500);
/// 第一次搜索时要等它启动，另外给这么久。
const COLD: Duration = Duration::from_millis(3500);
/// 正在建索引时，隔这么久看一次建好了没有。
const LOOK: Duration = Duration::from_millis(250);
/// 建索引时它一直没有回应，过这么久就不再等。
const SILENCE: Duration = Duration::from_secs(5);
/// 首字母另外查一次，查不到不影响前面的结果。
const ASIDE: Duration = Duration::from_millis(160);

/// 主程序的要求，后一个代替前一个。
#[derive(Clone, Debug, Serialize, Deserialize)]
pub enum Order {
	/// 进入了速览，或者保护范围变了。
	Begin(Begin),
	/// `desktop` 是桌面上已经列出来的，不再重复。
	Find { number: u64, text: String, desktop: Vec<String> },
	/// 不用搜了。
	Cancel,
	/// 要打开搜到的一个，再核对一次能不能打开。
	Open { number: u64, path: String, locate: bool },
	/// 主程序要退出，请 Everything 也退出。
	Quit { store: PathBuf, stand_in: bool },
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Begin {
	/// 格律的数据目录。
	pub store: PathBuf,
	/// 加锁分区里的文件夹和图标。
	pub locked: Vec<String>,
	/// 上次启动 Everything 是多少秒以前。
	pub started: Option<f64>,
	/// 用用户自己装的那一份。
	pub external: bool,
	/// 自动检查用替身。
	pub stand_in: bool,
	/// 格律这次启动以后重建过索引没有。
	pub rebuild: Rebuild,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Said {
	/// 它在运行，可以搜文件。
	Ready,
	/// 启动了它。
	Started,
	/// 正在搜。
	Looking(u64),
	/// 正在建索引，建好了接着搜。
	Building(u64),
	/// 索引坏了，重建到了哪一步。
	Rebuild(Rebuild),
	/// 搜完了。`served` 是真的问过它，不是没有启动起来。`lost` 是用户自己装的那一份现在用不了。
	Found { number: u64, files: Vec<Found>, more: bool, served: bool, lost: bool },
	Checked { number: u64, path: String, locate: bool, allowed: bool },
}

/// 主程序手里的一头，扔掉就结束那个进程。
pub struct Finder {
	orders: Sender<Order>,
	/// 第几次启动的，和 [`Update::Searched`] 里的对照。
	pub turn: u64,
}

impl Finder {
	pub fn start(begin: Begin, reporter: Reporter) -> Self {
		static TURN: AtomicU64 = AtomicU64::new(1);
		let turn = TURN.fetch_add(1, Ordering::Relaxed);
		let (orders, receiver) = channel::<Order>();
		let _ = orders.send(Order::Begin(begin));
		std::thread::spawn(move || {
			let done = spawn(&["--search"], true, true).and_then(|mut child| {
				let mut pipe = child.stdin.take().expect("已要求建管道");
				let said = BufReader::new(child.stdout.take().expect("已要求建管道"));
				std::thread::scope(|scope| {
					scope.spawn(move || {
						for order in receiver {
							let line = serde_json::to_string(&order).expect("只有文字和数字");
							if writeln!(pipe, "{line}").is_err() {
								break;
							}
						}
					});
					for said in said.lines().map_while(std::io::Result::ok).filter_map(|line| serde_json::from_str(&line).ok()) {
						let _ = reporter.send(Update::Searched(turn, said));
					}
				});
				child.wait()
			});
			if let Err(error) = done {
				log(format_args!("启动文件搜索的子进程失败：{error}"));
			}
		});
		Self { orders, turn }
	}

	pub fn send(&self, order: Order) {
		let _ = self.orders.send(order);
	}
}

/// 主程序退出时叫 Everything 也退出，不等它。
pub fn stop(store: &Path, stand_in: bool) {
	let order = serde_json::to_string(&Order::Quit { store: store.to_owned(), stand_in }).expect("只有文字");
	let sent = spawn(&["--search"], true, false).and_then(|mut child| writeln!(child.stdin.take().expect("已要求建管道"), "{order}"));
	if let Err(error) = sent {
		log(format_args!("没能叫内置搜索组件退出：{error}"));
	}
}

fn say(said: &Said) {
	let mut output = std::io::stdout().lock();
	let _ = writeln!(output, "{}", serde_json::to_string(said).expect("只有文字和数字")).and_then(|()| output.flush());
}

/// 等着的回复。
struct Wanted {
	id: u32,
	process: u32,
	reply: Option<Vec<u8>>,
}

thread_local! {
	static WANTED: RefCell<Option<Wanted>> = const { RefCell::new(None) };
}

unsafe extern "system" fn receive(window: HWND, message: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
	if message != WM_COPYDATA || lparam.0 == 0 {
		return unsafe { DefWindowProcW(window, message, wparam, lparam) };
	}
	WANTED.with_borrow_mut(|wanted| {
		let Some(wanted) = wanted.as_mut().filter(|w| w.reply.is_none()) else {
			return LRESULT(0);
		};
		let data = unsafe { &*(lparam.0 as *const COPYDATASTRUCT) };
		let mut process = 0;
		if wparam.0 != 0 {
			unsafe { GetWindowThreadProcessId(HWND(wparam.0 as *mut c_void), Some(&mut process)) };
		}
		if data.dwData != wanted.id as usize || !(20..=1024 * 1024).contains(&data.cbData) || data.lpData.is_null() || wparam.0 != 0 && process != wanted.process {
			return LRESULT(0);
		}
		// 返回以后系统就收回这块内存。
		wanted.reply = Some(unsafe { std::slice::from_raw_parts(data.lpData.cast::<u8>(), data.cbData as usize) }.to_vec());
		LRESULT(1)
	})
}

/// 为什么没有搜完。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Stop {
	/// 有了新的要求，或者主程序不要了。
	Replaced,
	Late,
	Failed,
}

struct Search {
	orders: Receiver<Order>,
	queue: VecDeque<Order>,
	closed: bool,
	receiver: HWND,
	begin: Begin,
	startup: Startup,
	usage: FileUsage,
	endpoint: Option<Endpoint>,
	/// 用户自己装的那一份在这次搜索里用不了。
	lost: bool,
	/// 这次速览里已经试着启动过了。
	tried: bool,
	/// 上一次搜索时索引还没建好。
	building: bool,
	/// 同一种原因一次速览只记一次。
	told: HashSet<&'static str>,
	stage: &'static str,
}

/// 子进程的入口：从标准输入读要求，结果写到标准输出。
pub fn serve() -> Result<()> {
	let (sender, orders) = channel();
	let main = unsafe { GetCurrentThreadId() };
	std::thread::spawn(move || {
		for order in std::io::stdin().lock().lines().map_while(std::io::Result::ok).filter_map(|line| serde_json::from_str(&line).ok()) {
			if sender.send(order).is_err() {
				return;
			}
			let _ = unsafe { PostThreadMessageW(main, WM_NULL, WPARAM(0), LPARAM(0)) };
		}
		drop(sender);
		let _ = unsafe { PostThreadMessageW(main, WM_NULL, WPARAM(0), LPARAM(0)) };
	});
	let begin = match orders.recv() {
		Ok(Order::Begin(begin)) => begin,
		Ok(Order::Quit { store, stand_in }) => {
			if !(if stand_in { Bundle::stand_in(&store) } else { Bundle::new(&store) }).stop(false) {
				log("内置搜索组件没有退出");
			}
			return Ok(());
		}
		_ => return Ok(()),
	};
	let receiver = unsafe {
		let instance = GetModuleHandleW(None)?.into();
		let class = WNDCLASSW { lpfnWndProc: Some(receive), hInstance: instance, lpszClassName: w!("PartitaRustSearch"), ..Default::default() };
		RegisterClassW(&class);
		CreateWindowExW(WINDOW_EX_STYLE(0), class.lpszClassName, None, WINDOW_STYLE(0), 0, 0, 0, 0, Some(HWND_MESSAGE), None, Some(instance), None)?
	};
	let mut search = Search {
		orders,
		queue: VecDeque::new(),
		closed: false,
		receiver,
		startup: startup(&begin),
		usage: FileUsage::load(&begin.store, keyed, random),
		begin: Begin::default(),
		endpoint: None,
		lost: false,
		tried: false,
		building: false,
		told: HashSet::new(),
		stage: "",
	};
	search.queue.push_back(Order::Begin(begin));
	while let Some(order) = search.next() {
		search.follow(order);
	}
	Ok(())
}

fn startup(begin: &Begin) -> Startup {
	let mut bundle = if begin.stand_in { Bundle::stand_in(&begin.store) } else { Bundle::new(&begin.store) };
	bundle.rebuild = begin.rebuild;
	Startup::new(bundle, begin.started.and_then(|ago| Instant::now().checked_sub(Duration::from_secs_f64(ago.max(0.0)))))
}

impl Search {
	fn drain(&mut self) {
		loop {
			match self.orders.try_recv() {
				Ok(order) => self.queue.push_back(order),
				Err(TryRecvError::Empty) => return,
				Err(TryRecvError::Disconnected) => {
					self.closed = true;
					return;
				}
			}
		}
	}

	/// 下一个还用得着的要求。主程序不要了就为空。
	fn next(&mut self) -> Option<Order> {
		loop {
			self.drain();
			if self.closed {
				return None;
			}
			while let Some(order) = self.queue.pop_front() {
				// 后面还有别的，前面的搜索就不用做了。
				if !matches!(order, Order::Find { .. } | Order::Cancel) || self.queue.is_empty() {
					return Some(order);
				}
			}
			pump(None);
		}
	}

	/// 等到时间到或者 `done`，有新的要求就不等了。返回是不是等到了。
	fn rest(&mut self, until: Instant, done: impl Fn() -> bool) -> std::result::Result<bool, Stop> {
		loop {
			pump(Some(Duration::ZERO));
			if done() {
				return Ok(true);
			}
			self.drain();
			if self.closed || !self.queue.is_empty() {
				return Err(Stop::Replaced);
			}
			let left = until.saturating_duration_since(Instant::now());
			if left.is_zero() {
				return Ok(false);
			}
			pump(Some(left));
		}
	}

	fn report(&mut self, kind: &'static str, message: impl Display) {
		if self.told.insert(kind) {
			log(format_args!("速览文件搜索：{message}"));
		}
	}

	fn why(&self) -> &'static str {
		self.startup.issue.map_or("已就绪", Issue::describe)
	}

	/// 只在自己启动过它，或者它已经在运行、只是还没准备好时，才接着看它好了没有。
	fn may_start(&self) -> bool {
		self.begin.external || !self.tried || self.startup.started.is_some() || self.startup.running
	}

	/// 看看用户自己装的那一份能不能用，不启动它。
	fn detect_external(&mut self) -> bool {
		let external = if self.begin.stand_in { External::stand_in(&self.begin.store) } else { External::new() };
		match external.detect() {
			Ok(endpoint) => self.endpoint = Some(endpoint),
			Err(issue) => {
				self.endpoint = None;
				self.report("external", format_args!("外部实例不可用：{}", issue.describe()));
			}
		}
		self.endpoint.is_some()
	}

	/// 用户自己装的那一份用不了了，下一次输入再找它。
	fn lose(&mut self) {
		if self.begin.external {
			(self.lost, self.endpoint) = (true, None);
		}
	}

	fn follow(&mut self, order: Order) {
		match order {
			Order::Begin(begin) => {
				self.begin = begin;
				// 主程序可能还没收到这边说的。
				self.startup.bundle.rebuild = self.startup.bundle.rebuild.max(self.begin.rebuild);
				self.tried = false;
				self.told.clear();
				if self.begin.external {
					self.detect_external();
				} else {
					self.endpoint = self.startup.probe();
				}
				if self.endpoint.is_some() {
					say(&Said::Ready);
					// 上次速览时还在建，什么时候建好的不知道。
					self.rebuilt(None);
				}
			}
			Order::Cancel | Order::Quit { .. } => {}
			Order::Find { number, text, desktop } => {
				if !search::searchable(&text) || self.endpoint.is_none() && !self.may_start() {
					return;
				}
				self.lost = false;
				say(&if self.building { Said::Building(number) } else { Said::Looking(number) });
				let mut found = self.find(number, &text, &desktop);
				if matches!(found, Err(Stop::Late | Stop::Failed)) && !self.begin.external && self.startup.probe().is_none() && self.startup.jammed() {
					// 用着的时候它才发现索引坏了，卡在错误框上。重新启动它，再搜一次。
					self.endpoint = None;
					found = self.find(number, &text, &desktop);
				}
				let (files, more) = match found {
					Err(Stop::Replaced) => return,
					Err(Stop::Late) => {
						self.lose();
						let stage = self.stage;
						self.report("timeout", format_args!("{stage}超过 {} 毫秒，保留桌面结果", BUDGET.as_millis()));
						Default::default()
					}
					Err(Stop::Failed) => {
						self.lose();
						let stage = self.stage;
						self.report("error", format_args!("{stage}失败，保留桌面结果"));
						Default::default()
					}
					Ok(found) => found,
				};
				say(&Said::Found { number, more: more && !files.is_empty(), files, served: self.endpoint.is_some(), lost: self.lost });
			}
			Order::Open { number, path, locate } => {
				let allowed = self.endpoint.is_some_and(|e| e.alive()) && self.guard().is_some_and(|g| g.allows(&path));
				say(&Said::Checked { number, path, locate, allowed });
			}
		}
	}

	fn guard(&self) -> Option<Guard> {
		Guard::new(&self.begin.locked, |path| helper::link_target(path).ok().filter(|t| !t.is_empty()))
	}

	fn find(&mut self, number: u64, text: &str, desktop: &[String]) -> std::result::Result<(Vec<Found>, bool), Stop> {
		self.rest(Instant::now() + SETTLE, || false)?;
		let mut until = Instant::now() + BUDGET;
		self.stage = "核对保护范围";
		let Some(guard) = self.guard() else {
			let count = self.begin.locked.len();
			self.report("scope", format_args!("保护范围无法确认，跳过文件查询（{count} 个受保护位置）"));
			return Ok(Default::default());
		};
		if self.begin.external {
			// 可能是速览打开以后才启动的，也可能重新启动过。
			self.stage = "检测外部实例";
			if !self.endpoint.is_some_and(|e| e.alive()) && !self.detect_external() {
				self.lose();
				return Ok(Default::default());
			}
		} else if self.endpoint.is_none() {
			let again = self.tried;
			if again {
				self.stage = "检测";
				self.endpoint = self.startup.probe();
			} else {
				self.stage = "启动";
				self.launch(number)?;
			}
			if self.endpoint.is_none() && self.startup.jammed() {
				self.stage = "重新启动";
				self.launch(number)?;
			}
			if self.endpoint.is_none() && self.startup.building() {
				self.stage = "等索引建好";
				self.await_index(number)?;
			}
			if self.endpoint.is_none() && again {
				self.report("probe", format_args!("仍不可用：{}", self.why()));
			}
			self.building = self.endpoint.is_none() && self.startup.building();
			until = Instant::now() + BUDGET;
		}
		let Some(endpoint) = self.endpoint else {
			return Ok(Default::default());
		};
		self.stage = "查询";
		let (mut found, mut more) = self.query(endpoint, text, until)?;
		self.stage = "排序";
		if Instant::now() > until {
			return Err(Stop::Late);
		}
		found = search::files(found, text, desktop, |path| guard.allows(path), |path| self.usage.score(path));
		if !endpoint.alive() {
			(found, more, self.endpoint) = (Vec::new(), false, None);
			self.lose();
		}
		Ok((found, more))
	}

	/// 说正在建索引，同一次搜索只说一次。
	fn say_building(&mut self, number: u64) {
		if !std::mem::replace(&mut self.building, true) {
			say(&Said::Building(number));
		}
	}

	/// 坏的索引重建好了。
	fn rebuilt(&mut self, since: Option<Instant>) {
		if self.startup.bundle.rebuilt(since) {
			say(&Said::Rebuild(Rebuild::Done));
		}
	}

	/// 它在运行，索引还没建好：一直等到建好，或者有了新的要求。
	fn await_index(&mut self, number: u64) -> std::result::Result<(), Stop> {
		self.say_building(number);
		let mut heard = Instant::now();
		while self.endpoint.is_none() && heard.elapsed() < SILENCE {
			self.rest(Instant::now() + LOOK, || false)?;
			self.endpoint = self.startup.probe();
			if self.startup.jammed() {
				self.launch(number)?;
			}
			if self.startup.building() {
				heard = Instant::now();
			} else if self.startup.issue != Some(Issue::Silent) {
				break;
			}
		}
		if self.endpoint.is_some() {
			self.rebuilt(self.startup.started);
		}
		Ok(())
	}

	/// 这次速览第一次搜索时它没有在运行，或者它卡住了：把它启动起来。
	fn launch(&mut self, number: u64) -> std::result::Result<(), Stop> {
		let start = Instant::now();
		let (before, mut rebuild) = (self.startup.started, self.startup.bundle.rebuild);
		// 一开始重建就告诉主程序，这时关掉速览它也知道已经重建过。
		let mut tell = move |now: Rebuild| {
			if std::mem::replace(&mut rebuild, now) != now {
				say(&Said::Rebuild(now));
			}
		};
		let mut startup = std::mem::replace(&mut self.startup, startup(&self.begin));
		let done = startup.ensure(|now, time| {
			tell(now.bundle.rebuild);
			// 从它启动时算起。中途换了输入，也不用从头等。
			let since = now.started.filter(|_| now.building()).unwrap_or(start);
			let left = (since + COLD).saturating_duration_since(Instant::now());
			if left.is_zero() {
				return Err(Stop::Late);
			}
			// 本来就没有索引，不用等就知道要建。
			if now.bundle.fresh && now.building() {
				self.say_building(number);
			}
			self.rest(Instant::now() + time.min(left), || false).map(|_| ())
		});
		self.startup = startup;
		tell(self.startup.bundle.rebuild);
		if self.startup.started.is_some() && self.startup.started != before {
			say(&Said::Started);
		}
		if done == Err(Stop::Replaced) {
			return Err(Stop::Replaced);
		}
		self.tried = true;
		self.endpoint = done.ok().flatten();
		if self.endpoint.is_some() {
			self.rebuilt(self.startup.started);
		} else if self.startup.building() {
			self.report("building", format_args!("索引还没有建好（{} 毫秒），接着等", start.elapsed().as_millis()));
		} else if !self.startup.jammed() {
			let after = if self.startup.running { "，组件已在运行，之后的输入继续检查就绪" } else { "" };
			self.report("start", format_args!("没有启动成功（{} 毫秒）：{}{after}", start.elapsed().as_millis(), self.why()));
		}
		Ok(())
	}

	/// 按名称查一次，全是字母时再按首字母查一次程序。
	fn query(&mut self, endpoint: Endpoint, text: &str, until: Instant) -> std::result::Result<(Vec<Found>, bool), Stop> {
		let initials = abbreviation(text);
		let (mut found, mut more) = self.request(endpoint, &everything::literal(text), if initials { LIMIT - EXTRA } else { LIMIT }, until)?;
		if initials {
			match self.request(endpoint, &everything::programs(text), EXTRA, until.min(Instant::now() + ASIDE)) {
				Ok((programs, others)) => {
					found.extend(programs);
					more |= others;
				}
				Err(Stop::Replaced) => return Err(Stop::Replaced),
				Err(Stop::Late | Stop::Failed) => {}
			}
		}
		Ok((found, more))
	}

	fn request(&mut self, endpoint: Endpoint, expression: &str, limit: u32, until: Instant) -> std::result::Result<(Vec<Found>, bool), Stop> {
		if !endpoint.alive() {
			return Err(Stop::Failed);
		}
		let id = (u32::from_le_bytes(random()) >> 1).max(1);
		let mut packet = everything::request(expression, self.receiver.0 as isize, id, limit);
		WANTED.set(Some(Wanted { id, process: endpoint.process, reply: None }));
		let data = COPYDATASTRUCT { dwData: everything::QUERY, cbData: packet.len() as u32, lpData: packet.as_mut_ptr().cast() };
		let mut taken = 0;
		let sent = unsafe { SendMessageTimeoutW(endpoint.window(), WM_COPYDATA, WPARAM(self.receiver.0 as usize), LPARAM(&raw const data as isize), SMTO_ABORTIFHUNG, 100, Some(&mut taken)) };
		let came = if sent.0 == 0 || taken == 0 { Err(Stop::Failed) } else { self.rest(until, || WANTED.with_borrow(|w| w.as_ref().is_some_and(|w| w.reply.is_some()))) };
		let wanted = WANTED.take();
		if !came? {
			return Err(Stop::Late);
		}
		wanted.and_then(|w| everything::reply(&w.reply?)).filter(|(found, _)| found.len() <= limit as usize).ok_or(Stop::Failed)
	}
}

/// 处理窗口消息，最多等这么久。为空是一直等到有消息。
fn pump(wait: Option<Duration>) {
	unsafe {
		if wait != Some(Duration::ZERO) {
			let time = wait.map_or(u32::MAX, |w| w.as_millis() as u32 + 1);
			MsgWaitForMultipleObjectsEx(None, time, QS_ALLINPUT, MWMO_INPUTAVAILABLE);
		}
		let mut message = MSG::default();
		while PeekMessageW(&mut message, None, 0, 0, PM_REMOVE).as_bool() {
			DispatchMessageW(&message);
		}
	}
}

/// 自动检查里冒充 Everything 的进程。工作目录里的 `文件.txt` 是它「索引」到的文件，一行一个。
///
/// 索引文件也照真的来：没有就从头建，有 `慢.txt` 时建得久一些，退出时存一份；断电弄坏的照样读进来，里面搜不到文件，退出时原样存回去。
/// 工作目录里出现 `弄坏.txt` 时，它像真的那样发现索引坏了：删掉索引，弹出错误框，不再回应，也不退出。文件里写着「隐藏」时框不显示。这个框是自己画的，不会出声。
pub fn serve_stand_in(arguments: &[String]) -> Result<()> {
	/// 多久看一次有没有 `弄坏.txt`。
	const WATCH: usize = 2;
	struct Pretend {
		started: Instant,
		/// 多久以后能搜。
		ready: Duration,
		index: Option<PathBuf>,
		/// 读进来的索引是坏的，存回去的也是它。
		broken: Option<Vec<u8>>,
	}
	thread_local! {
		static PRETEND: RefCell<Option<Pretend>> = const { RefCell::new(None) };
	}
	fn quit() {
		PRETEND.with_borrow(|p| {
			if let Some((index, broken)) = p.as_ref().and_then(|p| Some((p.index.as_ref()?, &p.broken))) {
				let _ = std::fs::write(index, broken.clone().unwrap_or_else(|| crate::index::sample(3000, 0)));
			}
		});
		unsafe { PostQuitMessage(0) };
	}
	fn jam(window: HWND) {
		let Ok(how) = std::fs::read_to_string("弄坏.txt") else {
			return;
		};
		let _ = std::fs::remove_file("弄坏.txt");
		let shown = if how == "隐藏" { WINDOW_STYLE(0) } else { WS_VISIBLE };
		PRETEND.with_borrow(|p| p.as_ref().and_then(|p| p.index.as_ref()).map(std::fs::remove_file));
		let _ = unsafe { KillTimer(Some(window), WATCH) };
		std::thread::spawn(move || unsafe {
			let text = w!(".\\src\\db.c(12047): _db_corrupt(): Fatal error: Everything database is corrupt.\nPlease restart Everything to rebuild the database.");
			if let Ok(window) = CreateWindowExW(WINDOW_EX_STYLE(0), w!("#32770"), w!("Everything"), WS_POPUP | WS_CAPTION | shown, 700, 400, 460, 180, None, None, None, None) {
				let _ = CreateWindowExW(WINDOW_EX_STYLE(0), w!("STATIC"), text, WS_CHILD | WS_VISIBLE, 20, 20, 400, 80, Some(window), None, None, None);
			}
			let mut message = MSG::default();
			while GetMessageW(&mut message, None, 0, 0).as_bool() {
				DispatchMessageW(&message);
			}
		});
		// 真的那个这时窗口不再回应。检查中途出错时也会自己结束。
		std::thread::sleep(Duration::from_secs(120));
		std::process::exit(1);
	}
	unsafe extern "system" fn answer(window: HWND, message: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
		match message {
			WM_USER => LRESULT(match wparam.0 {
				0 | 2 => 1,
				1 => 4,
				// 真的那个启动以后也要过一会儿才加载好索引。
				401 => PRETEND.with_borrow(|p| isize::from(p.as_ref().is_some_and(|p| p.started.elapsed() > p.ready))),
				_ => {
					quit();
					0
				}
			}),
			WM_TIMER if wparam.0 == WATCH => {
				jam(window);
				LRESULT(0)
			}
			WM_TIMER => {
				unsafe { PostQuitMessage(0) };
				LRESULT(0)
			}
			WM_COPYDATA => {
				let data = unsafe { &*(lparam.0 as *const COPYDATASTRUCT) };
				let packet = unsafe { std::slice::from_raw_parts(data.lpData.cast::<u8>(), data.cbData as usize) }.to_vec();
				// 真的那个也是先收下，再另外发回来。
				let _ = unsafe { ReplyMessage(LRESULT(1)) };
				let blank = PRETEND.with_borrow(|p| p.as_ref().is_some_and(|p| p.broken.is_some()));
				let Some((receiver, id, mut reply)) = respond(&packet, blank) else {
					return LRESULT(0);
				};
				let data = COPYDATASTRUCT { dwData: id as usize, cbData: reply.len() as u32, lpData: reply.as_mut_ptr().cast() };
				unsafe { SendMessageTimeoutW(HWND(receiver as usize as *mut c_void), WM_COPYDATA, WPARAM(window.0 as usize), LPARAM(&raw const data as isize), SMTO_ABORTIFHUNG, 500, None) };
				LRESULT(1)
			}
			_ => unsafe { DefWindowProcW(window, message, wparam, lparam) },
		}
	}
	let value = |name: &str| arguments.iter().skip_while(|a| *a != name).nth(1);
	let Some(instance) = value("-instance") else {
		return Ok(());
	};
	let index = value("-db").map(PathBuf::from);
	let content = index.as_ref().filter(|_| !arguments.iter().any(|a| a == "-reindex")).and_then(|file| std::fs::read(file).ok());
	let fresh = index.is_some() && content.is_none();
	let ready = Duration::from_millis(if !fresh { 200 } else if Path::new("慢.txt").exists() { 3000 } else { 600 });
	PRETEND.set(Some(Pretend { started: Instant::now(), ready, index, broken: content.filter(|c| c.ends_with(&[0; 64])) }));
	unsafe {
		let module = GetModuleHandleW(None)?.into();
		let name = HSTRING::from(class(instance));
		let class = WNDCLASSW { lpfnWndProc: Some(answer), hInstance: module, lpszClassName: PCWSTR(name.as_ptr()), ..Default::default() };
		RegisterClassW(&class);
		let window = CreateWindowExW(WINDOW_EX_STYLE(0), &name, None, WINDOW_STYLE(0), 0, 0, 0, 0, None, None, Some(module), None)?;
		// 检查中途出错时没有人叫它退出。
		SetTimer(Some(window), 1, 120_000, None);
		SetTimer(Some(window), WATCH, 50, None);
		let mut message = MSG::default();
		while GetMessageW(&mut message, None, 0, 0).as_bool() {
			DispatchMessageW(&message);
		}
	}
	Ok(())
}

/// `blank` 是索引里的文件都没有名字，什么都搜不到。
fn respond(packet: &[u8], blank: bool) -> Option<(u32, u32, Vec<u8>)> {
	let number = |at: usize| Some(u32::from_le_bytes(packet.get(at..at + 4)?.try_into().ok()?));
	let (receiver, id, limit) = (number(0)?, number(4)?, number(16)?);
	let units: Vec<u16> = packet.get(28..)?.as_chunks().0.iter().map(|c| u16::from_le_bytes(*c)).collect();
	let expression = String::from_utf16_lossy(&units);
	let expression = expression.trim_end_matches('\0');
	let listed = if blank { String::new() } else { std::fs::read_to_string("文件.txt").ok()? };
	let name = |path: &str| Path::new(path).file_name().map_or(String::new(), |n| n.to_string_lossy().into_owned());
	let matched: Vec<&str> = match expression.strip_prefix("file:\"").and_then(|e| e.strip_suffix('"')) {
		Some(wanted) => listed.lines().filter(|p| text::fold(&name(p)).contains(&text::fold(wanted))).collect(),
		// 首字母那一次只列程序，这里不解释正则。
		None => listed.lines().filter(|p| p.ends_with(".lnk") || p.ends_with(".exe")).collect(),
	};
	let rows: Vec<(&str, u64, u32)> = matched.iter().take(limit as usize).map(|p| (*p, 133_000_000_000_000_000, 0)).collect();
	Some((receiver, id, everything::reply_with(&rows, matched.len() as u32)))
}
