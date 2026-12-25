//! 右键菜单和移动、复制文件都交给用完就退出的子进程，这里负责启动它们，等它们结束。
//!
//! 第三方扩展加载在子进程里，占的内存跟着它一起释放，崩溃也不影响界面。

use std::io::Result;
use std::os::windows::io::AsRawHandle;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::OnceLock;
use std::sync::mpsc::{Receiver, Sender, channel};

use windows::Win32::Foundation::HANDLE;
use windows::Win32::System::Threading::{BELOW_NORMAL_PRIORITY_CLASS, NORMAL_PRIORITY_CLASS, SetPriorityClass};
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
	Show(Request),
	Close,
}

impl Menu {
	/// 按 `path` 的菜单提前加载。`urgent` 是用户已经按下右键，不是只把鼠标停在上面。
	pub fn prepare(path: PathBuf, urgent: bool, reporter: Reporter) -> Self {
		let (sender, receiver) = channel();
		std::thread::spawn(move || attend(&path, urgent, receiver, &reporter));
		Self(sender)
	}

	/// 弹出菜单。菜单进程结束后会收到 `Update::Finished`。
	pub fn show(&self, request: Request) {
		let _ = self.0.send(Order::Show(request));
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
			let (sender, receiver) = channel();
			let request = request();
			let path = request.paths[0].clone();
			let _ = sender.send(Order::Show(request));
			drop(sender);
			attend(&path, true, receiver, &reporter);
		}
	});
}

/// 照看一个菜单进程，从启动到结束。
fn attend(path: &Path, urgent: bool, receiver: Receiver<Order>, reporter: &Reporter) {
	let child = spawn(&["--menu"], urgent);
	let shown = OnceLock::new();
	std::thread::scope(|scope| {
		let (result, talk) = match child {
			Ok(mut child) => {
				let pipe = child.stdin.take().expect("已要求建管道");
				let process = (child.as_raw_handle() as isize, child.id());
				let shown = &shown;
				let talk = scope.spawn(move || talk(pipe, path, process, &receiver, shown));
				(child.wait().map(|status| status.success()), Some(talk))
			}
			Err(error) => {
				// 等到用户真的点了右键，再算一次失败。
				if let Ok(Order::Show(_)) = receiver.recv() {
					let _ = shown.set(now());
				}
				(Err(error), None)
			}
		};
		// 还没弹出就结束了，可能是界面不要它了，也可能是加载时出错，等界面那边有了结果才知道。
		if let (None, Some(talk)) = (shown.get(), talk) {
			let _ = talk.join();
		}
		report(Kind::Menu, result, shown.get().copied(), reporter);
	});
}

/// 把界面的要求写给菜单进程，直到界面不要它了，或者它已经结束。
fn talk(mut pipe: ChildStdin, path: &Path, (process, id): (isize, u32), receiver: &Receiver<Order>, shown: &OnceLock<f64>) {
	let mut done = menu::write_path(&mut pipe, path);
	while let Ok(order) = receiver.recv() {
		done = done.and_then(|()| match &order {
			Order::Show(request) => {
				let _ = unsafe { SetPriorityClass(HANDLE(process as *mut _), NORMAL_PRIORITY_CLASS) };
				// 子进程收到请求才会弹出菜单，在那之前把「可以切到前台」的资格转给它。
				let _ = unsafe { AllowSetForegroundWindow(id) };
				request.write(&mut pipe)
			}
			Order::Close => menu::write_close(&mut pipe),
		});
		if matches!(order, Order::Show(_)) {
			let _ = shown.set(now());
		}
		if done.is_err() {
			return;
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
