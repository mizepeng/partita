//! 右键菜单、对话框和文件操作都交给用完就退出的子进程，这里负责启动它们，等它们结束。
//!
//! 第三方扩展加载在子进程里，占的内存跟着它一起释放，崩溃也不影响界面。

use std::io::{BufRead, BufReader, Read, Result, Write};
use std::os::windows::io::AsRawHandle;
use std::os::windows::process::CommandExt;
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::{Arc, OnceLock};
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};

use serde::Serialize;
use serde::de::DeserializeOwned;
use windows::Win32::Foundation::HANDLE;
use windows::Win32::System::Threading::{BELOW_NORMAL_PRIORITY_CLASS, INFINITE, NORMAL_PRIORITY_CLASS, SetPriorityClass, TerminateProcess, WaitForSingleObject};
use windows::Win32::UI::WindowsAndMessaging::AllowSetForegroundWindow;

use crate::ask::Question;
use crate::files::{Reporter, Update};
use crate::menu::{self, Choice, Request, Subject};
use crate::metrics::{log, log_path, now};
use crate::operate::{Outcome, Task};
use crate::text;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
	Menu,
	Operation,
}

/// 一个菜单进程，可能还在加载扩展，也可能已经弹出。弹出之前丢掉它，那个进程就自己退出。
///
/// 创建进程要好几毫秒，所以和它打交道的都在另外的线程里，不占界面线程。
pub struct Menu {
	orders: Sender<Order>,
	/// 第几个菜单，和 [`Update::Chosen`] 里的对照。
	pub number: u64,
}

enum Order {
	/// 先加载好菜单。后一项是用户已经按下右键，不是只把鼠标停在上面。
	Load(Subject, bool),
	Show(Request),
	Close,
	Kill,
}

impl Menu {
	/// 启动菜单进程，先把扩展加载好。
	pub fn start(reporter: Reporter) -> Self {
		static STARTED: AtomicU64 = AtomicU64::new(1);
		let number = STARTED.fetch_add(1, Ordering::Relaxed);
		let (orders, mut receiver) = channel();
		std::thread::spawn(move || attend(false, number, &mut receiver, &reporter));
		Self { orders, number }
	}

	/// 提前加载好菜单，后一次的要求代替前一次的。
	pub fn load(&self, subject: Subject, urgent: bool) {
		let _ = self.orders.send(Order::Load(subject, urgent));
	}

	/// 弹出菜单。菜单进程结束后会收到 `Update::Finished`。
	pub fn show(&self, request: Request) {
		let _ = self.orders.send(Order::Show(request));
	}

	/// 自动测试用：结束这个菜单进程，看之后点右键还行不行。
	pub fn kill(&self) {
		let _ = self.orders.send(Order::Kill);
	}

	/// 关掉已经弹出、或者正要弹出的菜单。分区窗口点了不会抢前台，菜单自己发现不了。
	pub fn close(&self) {
		let _ = self.orders.send(Order::Close);
	}
}

/// 自动测试用：一个接一个地弹出几次菜单，每次都从头加载。
pub fn repeat_menu(times: usize, request: impl Fn() -> Request + Send + 'static, reporter: Reporter) {
	std::thread::spawn(move || {
		for _ in 0..times {
			let (sender, mut receiver) = channel();
			let _ = sender.send(Order::Show(request()));
			drop(sender);
			attend(true, 0, &mut receiver, &reporter);
		}
	});
}

/// 照看一个菜单进程，从启动到结束。
fn attend(urgent: bool, number: u64, receiver: &mut Receiver<Order>, reporter: &Reporter) {
	let mut request = None;
	run_menu(urgent, number, receiver, &mut request, reporter);
	if request.is_some() {
		// 准备好的进程没等到用就没了，可能是扩展在加载时崩溃。换一个新的，用户点的这次照样弹出。
		log("提前准备的菜单进程已经不在，重新启动一个");
		run_menu(true, number, receiver, &mut request, reporter);
	}
	if request.is_some() {
		report(Kind::Menu, Ok(false), Some(now()), reporter);
	}
}

/// 启动一个菜单进程，等它结束。`request` 有内容时马上弹出，返回时还有内容就是没有送到。
fn run_menu(urgent: bool, number: u64, receiver: &mut Receiver<Order>, request: &mut Option<Request>, reporter: &Reporter) {
	let mut child = match spawn(&["--menu"], urgent, true) {
		Ok(child) => child,
		Err(error) => {
			// 等到用户真的点了右键，再算一次失败。
			while request.is_none()
				&& let Ok(order) = receiver.recv()
			{
				if let Order::Show(wanted) = order {
					*request = Some(wanted);
				}
			}
			return report(Kind::Menu, Err(error), request.take().map(|_| now()), reporter);
		}
	};
	let pipe = child.stdin.take().expect("已要求建管道");
	let chosen = BufReader::new(child.stdout.take().expect("已要求建管道"));
	let process = (child.as_raw_handle() as isize, child.id());
	let shown = OnceLock::new();
	std::thread::scope(|scope| {
		let talk = scope.spawn(|| talk(pipe, process, receiver, request, &shown));
		// 选中以后马上就做，不等菜单进程退出。扩展往标准输出写的别的东西不管。
		for choice in chosen.lines().map_while(Result::ok).filter_map(|line| serde_json::from_str(&line).ok()) {
			let _ = reporter.send(Update::Chosen { menu: number, choice });
		}
		// 中途崩溃的不会说菜单关了。
		let _ = reporter.send(Update::Chosen { menu: number, choice: Choice::Closed });
		let result = child.wait().map(|status| status.success());
		// 还没弹出就结束了，可能是界面不要它了，也可能是加载时出错，等界面那边有了结果才知道。
		if shown.get().is_none() {
			let _ = talk.join();
		}
		// 弹出过的要在这里报告：界面收到以后才会放手，`talk` 才会结束。
		if let Some(&start) = shown.get() {
			report(Kind::Menu, result, Some(start), reporter);
		}
	});
}

/// 把界面的要求写给菜单进程，直到界面不要它了，或者它已经结束。没有送到的请求留在 `request` 里。
fn talk(mut pipe: ChildStdin, (process, id): (isize, u32), receiver: &mut Receiver<Order>, request: &mut Option<Request>, shown: &OnceLock<f64>) {
	let hurry = || {
		let _ = unsafe { SetPriorityClass(HANDLE(process as *mut _), NORMAL_PRIORITY_CLASS) };
	};
	while let Some(order) = request.take().map(Order::Show).or_else(|| receiver.recv().ok()) {
		match order {
			Order::Load(subject, urgent) => {
				if urgent {
					hurry();
				}
				// 送不到先不管，等用户真的点了右键再说。
				let _ = menu::write_load(&mut pipe, &subject);
			}
			Order::Show(wanted) => {
				hurry();
				// 子进程收到请求才会弹出菜单，在那之前把「可以切到前台」的资格转给它。
				let _ = unsafe { AllowSetForegroundWindow(id) };
				if wanted.write(&mut pipe).is_err() {
					*request = Some(wanted);
					return;
				}
				let _ = shown.set(now());
			}
			Order::Kill => unsafe {
				let process = HANDLE(process as *mut _);
				let _ = TerminateProcess(process, 1);
				// 刚加载完扩展的进程，电脑忙的时候一秒退不干净。
				WaitForSingleObject(process, 5000);
			},
			Order::Close => {
				if menu::write_close(&mut pipe).is_err() {
					return;
				}
			}
		}
	}
	if shown.get().is_some() {
		// 管道断了菜单会关掉，弹出以后要一直留着。
		unsafe { WaitForSingleObject(HANDLE(process as *mut _), INFINITE) };
	}
}

/// 问用户一件事。回答和没有回答都会收到 [`Update::Answered`]，编号就是 `number`。
pub fn ask(number: u64, question: Question, reporter: Reporter) {
	std::thread::spawn(move || {
		let answer = (|| {
			let mut child = spawn(&["--ask"], true, true)?;
			let _ = unsafe { AllowSetForegroundWindow(child.id()) };
			serde_json::to_writer(child.stdin.take().expect("已要求建管道"), &(text::language() == text::Language::English, &question))?;
			let mut text = String::new();
			child.stdout.take().expect("已要求建管道").read_to_string(&mut text)?;
			child.wait()?;
			Ok::<_, std::io::Error>(serde_json::from_str(&text).ok())
		})();
		if let Err(error) = &answer {
			log(format_args!("打开对话框失败：{error}"));
		}
		let _ = reporter.send(Update::Answered { number, answer: answer.unwrap_or(None) });
	});
}

/// 做一件文件操作。不管成不成都会收到 [`Update::Operated`]，编号就是 `number`。
pub fn operate(number: u64, task: Task, reporter: Reporter) {
	std::thread::spawn(move || {
		let start = now();
		let result = (|| {
			let mut child = spawn(&["--operate"], true, true)?;
			let _ = unsafe { AllowSetForegroundWindow(child.id()) };
			serde_json::to_writer(child.stdin.take().expect("已要求建管道"), &task)?;
			let mut text = String::new();
			child.stdout.take().expect("已要求建管道").read_to_string(&mut text)?;
			Ok::<_, std::io::Error>((child.wait()?.success(), serde_json::from_str(&text).ok()))
		})();
		let (result, outcome) = match result {
			Ok((ok, outcome)) => (Ok(ok), outcome),
			Err(error) => (Err(error), None),
		};
		// 中途崩溃的说不清做了多少，当作没有做完。
		let _ = reporter.send(Update::Operated { number, outcome: outcome.unwrap_or(Outcome { aborted: true, ..Default::default() }) });
		report(Kind::Operation, result, Some(start), &reporter);
	});
}

/// 开着开机启动就关掉，关着就打开，`arguments` 是启动时要带上的参数。改不了时收到 [`Update::Autostart`]。
pub fn switch_autostart(arguments: String, reporter: Reporter) {
	std::thread::spawn(move || {
		let answer = (|| {
			let mut child = spawn(&["--switch-autostart"], true, true)?;
			serde_json::to_writer(child.stdin.take().expect("已要求建管道"), &arguments)?;
			let mut text = String::new();
			child.stdout.take().expect("已要求建管道").read_to_string(&mut text)?;
			child.wait()?;
			Ok::<_, std::io::Error>(text)
		})();
		let error = answer.unwrap_or_else(|error| crate::text::reason(&error));
		if !error.trim().is_empty() {
			log(format_args!("没能改开机启动：{}", error.trim()));
			let _ = reporter.send(Update::Autostart(error.trim().to_owned()));
		}
	});
}

/// 把旧的开机启动方式换成跳板，见 [`crate::autostart::settle`]。不着急，也不等它。
pub fn settle_autostart() {
	std::thread::spawn(|| {
		if let Err(error) = spawn(&["--settle-autostart"], false, false).and_then(|mut child| child.wait()) {
			log(format_args!("没能检查开机启动，下次启动再试：{error}"));
		}
	});
}

/// `urgent` 是用户正等着它，不是提前准备。不急的优先级低，处理器被占满时几乎轮不到，等到要用了必须提回来。
/// `answers` 是要不要读它的标准输出。
pub fn spawn(arguments: &[&str], urgent: bool, answers: bool) -> Result<Child> {
	let mut command = Command::new(std::env::current_exe()?);
	command.args(arguments).arg("--log").arg(log_path()).stdin(Stdio::piped()).stdout(if answers { Stdio::piped() } else { Stdio::null() }).stderr(Stdio::null());
	command.creation_flags(if urgent { NORMAL_PRIORITY_CLASS } else { BELOW_NORMAL_PRIORITY_CLASS }.0).spawn()
}

/// 启动一个一直用 JSON 交谈的子进程，每行一条。要对它说的话放进返回的通道，丢掉通道它就知道没有话了。
/// 它说的话经 `heard` 交给界面线程，它结束或者没能启动时说的是空的。`front` 是它的窗口要能到前台来。
///
/// 启动进程要二三十毫秒，放在另外的线程里，正在动的画面不会停一下。返回的进程编号要等启动以后才有，之前是 0。
pub fn converse<S, R>(mode: &'static str, front: bool, reporter: Reporter, heard: impl Fn(Option<R>) -> Update + Send + 'static) -> (Sender<S>, Arc<AtomicU32>)
where
	S: Serialize + Send + 'static,
	R: DeserializeOwned,
{
	let (sender, receiver) = channel::<S>();
	let process = Arc::new(AtomicU32::new(0));
	let id = process.clone();
	std::thread::spawn(move || {
		let mut child = match spawn(&[mode], true, true) {
			Ok(child) => child,
			Err(error) => {
				log(format_args!("启动 {mode} 进程失败：{error}"));
				let _ = reporter.send(heard(None));
				return;
			}
		};
		id.store(child.id(), Ordering::Relaxed);
		if front {
			let _ = unsafe { AllowSetForegroundWindow(child.id()) };
		}
		let mut input = child.stdin.take().expect("已要求建管道");
		let output = BufReader::new(child.stdout.take().expect("已要求建管道"));
		// 配置有几十 KB，管道装不下时会等，不能和听它说话用同一个线程。
		std::thread::spawn(move || {
			for sent in receiver {
				let line = serde_json::to_string(&sent).expect("只有文字和数");
				if writeln!(input, "{line}").and_then(|()| input.flush()).is_err() {
					return;
				}
			}
		});
		for said in output.lines().map_while(Result::ok).filter_map(|line| serde_json::from_str::<R>(&line).ok()) {
			let _ = reporter.send(heard(Some(said)));
		}
		if let Some(status) = child.wait().ok().filter(|status| !status.success()) {
			log(format_args!("{mode} 进程异常结束（{status}）"));
		}
		let _ = reporter.send(heard(None));
	});
	(sender, process)
}

fn report(kind: Kind, result: Result<bool>, start: Option<f64>, reporter: &Reporter) {
	if let Err(error) = &result {
		log(format_args!("启动子进程失败：{error}"));
	}
	if let Some(start) = start {
		let _ = reporter.send(Update::Finished { kind, ok: result.unwrap_or(false), seconds: now() - start });
	}
}
