//! 右键菜单和移动、复制文件都交给用完就退出的子进程，这里负责启动它们，等它们结束。
//!
//! 第三方扩展加载在子进程里，占的内存跟着它一起释放，崩溃也不影响界面。

use std::io::Result;
use std::os::windows::io::AsRawHandle;
use std::os::windows::process::CommandExt;
use std::path::PathBuf;
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::OnceLock;
use std::sync::mpsc::{Receiver, Sender, channel};

use windows::Win32::Foundation::HANDLE;
use windows::Win32::System::Threading::{BELOW_NORMAL_PRIORITY_CLASS, NORMAL_PRIORITY_CLASS, SetPriorityClass, TerminateProcess, WaitForSingleObject};
use windows::Win32::UI::WindowsAndMessaging::AllowSetForegroundWindow;

use crate::files::{Reporter, Update};
use crate::helper::write_paths;
use crate::menu::{self, Request};
use crate::metrics::{log, log_path, now};
use crate::transfer::Action;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
	Menu,
	Transfer,
}

/// 一个菜单进程，可能还在加载扩展，也可能已经弹出。弹出之前丢掉它，那个进程就自己退出。
///
/// 创建进程要好几毫秒，所以和它打交道的都在另外的线程里，不占界面线程。
pub struct Menu(Sender<Order>);

enum Order {
	/// 先加载这些文件的菜单。后一项是用户已经按下右键，不是只把鼠标停在上面。
	Load(Vec<PathBuf>, bool),
	Show(Request),
	Close,
	Kill,
}

impl Menu {
	/// 启动菜单进程，先把扩展加载好。
	pub fn start(reporter: Reporter) -> Self {
		let (sender, mut receiver) = channel();
		std::thread::spawn(move || attend(false, &mut receiver, &reporter));
		Self(sender)
	}

	/// 提前加载这些文件的菜单，后一次的要求代替前一次的。
	pub fn load(&self, paths: Vec<PathBuf>, urgent: bool) {
		let _ = self.0.send(Order::Load(paths, urgent));
	}

	/// 弹出菜单。菜单进程结束后会收到 `Update::Finished`。
	pub fn show(&self, request: Request) {
		let _ = self.0.send(Order::Show(request));
	}

	/// 自动测试用：结束这个菜单进程，看之后点右键还行不行。
	pub fn kill(&self) {
		let _ = self.0.send(Order::Kill);
	}

	/// 关掉已经弹出、或者正要弹出的菜单。分区窗口点了不会抢前台，菜单自己发现不了。
	pub fn close(&self) {
		let _ = self.0.send(Order::Close);
	}
}

/// 自动测试用：一个接一个地弹出几次菜单，每次都从头加载。
pub fn repeat_menu(times: usize, request: impl Fn() -> Request + Send + 'static, reporter: Reporter) {
	std::thread::spawn(move || {
		for _ in 0..times {
			let (sender, mut receiver) = channel();
			let _ = sender.send(Order::Show(request()));
			drop(sender);
			attend(true, &mut receiver, &reporter);
		}
	});
}

/// 照看一个菜单进程，从启动到结束。
fn attend(urgent: bool, receiver: &mut Receiver<Order>, reporter: &Reporter) {
	let mut request = None;
	run_menu(urgent, receiver, &mut request, reporter);
	if request.is_some() {
		// 准备好的进程没等到用就没了，可能是扩展在加载时崩溃。换一个新的，用户点的这次照样弹出。
		log("提前准备的菜单进程已经不在，重新启动一个");
		run_menu(true, receiver, &mut request, reporter);
	}
	if request.is_some() {
		report(Kind::Menu, Ok(false), Some(now()), reporter);
	}
}

/// 启动一个菜单进程，等它结束。`request` 有内容时马上弹出，返回时还有内容就是没有送到。
fn run_menu(urgent: bool, receiver: &mut Receiver<Order>, request: &mut Option<Request>, reporter: &Reporter) {
	let mut child = match spawn(&["--menu"], urgent) {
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
	let process = (child.as_raw_handle() as isize, child.id());
	let shown = OnceLock::new();
	std::thread::scope(|scope| {
		let talk = scope.spawn(|| talk(pipe, process, receiver, request, &shown));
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
			Order::Load(paths, urgent) => {
				if urgent {
					hurry();
				}
				// 送不到先不管，等用户真的点了右键再说。
				let _ = menu::write_load(&mut pipe, &paths);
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
}

/// 把文件移动或复制到 `folder`。
pub fn transfer(action: Action, folder: PathBuf, paths: Vec<PathBuf>, reporter: Reporter) {
	std::thread::spawn(move || {
		let start = now();
		let result = (|| {
			let mut child = spawn(&["--transfer", if action == Action::Move { "move" } else { "copy" }], true)?;
			let _ = unsafe { AllowSetForegroundWindow(child.id()) };
			write_paths(&mut child.stdin.take().expect("已要求建管道"), &[vec![folder], paths].concat())?;
			Ok(child.wait()?.success())
		})();
		report(Kind::Transfer, result, Some(start), &reporter);
	});
}

fn spawn(arguments: &[&str], urgent: bool) -> Result<Child> {
	let mut command = Command::new(std::env::current_exe()?);
	command.args(arguments).arg("--log").arg(log_path()).stdin(Stdio::piped()).stdout(Stdio::null()).stderr(Stdio::null());
	command.creation_flags(if urgent { NORMAL_PRIORITY_CLASS } else { BELOW_NORMAL_PRIORITY_CLASS }.0).spawn()
}

fn report(kind: Kind, result: Result<bool>, start: Option<f64>, reporter: &Reporter) {
	if let Err(error) = &result {
		log(format_args!("启动子进程失败：{error}"));
	}
	if let Some(start) = start {
		let _ = reporter.send(Update::Finished { kind, ok: result.unwrap_or(false), seconds: now() - start });
	}
}
