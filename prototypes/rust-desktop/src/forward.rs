//! 拖到图标上时交给图标自己处理：移进文件夹、用程序打开、扔进回收站，都和资源管理器一样。
//!
//! 图标的放置目标由外壳和第三方扩展提供，在子进程里取，再通过系统的跨进程接口调用。
//! 子进程拖动经过第一个图标时才启动，不用了就退出，扩展占的内存跟着它释放，崩溃也不影响界面。

use std::cell::RefCell;
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::mpsc::{Receiver, Sender, TryRecvError, channel};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use windows::Win32::Foundation::{DV_E_FORMATETC, E_NOINTERFACE, E_NOTIMPL, HWND, LPARAM, POINTL, WPARAM};
use windows::Win32::System::Com::Marshal::{CoMarshalInterface, CoUnmarshalInterface};
use windows::Win32::System::Com::{IDataObject, MSHCTX_LOCAL, MSHLFLAGS_NORMAL, STREAM_SEEK_CUR, STREAM_SEEK_SET};
use windows::Win32::System::Ole::{DROPEFFECT, DROPEFFECT_NONE, IDropTarget, IDropTarget_Impl, OleInitialize};
use windows::Win32::System::SystemServices::{MODIFIERKEYS_FLAGS, SFGAO_DROPTARGET};
use windows::Win32::UI::Shell::{BHID_SFUIObject, IShellItem, SHCreateItemFromParsingName, SHCreateMemStream};
use windows::Win32::UI::WindowsAndMessaging::{AllowSetForegroundWindow, MWMO_INPUTAVAILABLE, MsgWaitForMultipleObjectsEx, PostMessageW, QS_ALLINPUT, WM_NULL};
use windows::core::{Error, HSTRING, Interface, Ref, Result, implement};

use crate::desktop::host::on_real_desktop;
use crate::jobs;
use crate::menu::{self, References};
use crate::metrics::{log, now};
use crate::operate::exact;

/// 松手时子进程还没回答，最多等它这么久。
const PATIENCE: Duration = Duration::from_secs(3);

/// 拖动离开以后，子进程再留这么久，拖过一排图标时不用反复启动。
const LINGER: f64 = 5.0;

/// 要第几个图标的放置目标。
#[derive(Debug, PartialEq, Serialize, Deserialize)]
struct Wanted {
	number: u64,
	#[serde(with = "exact")]
	path: PathBuf,
}

/// 打包好的放置目标，不接收拖放的图标没有。
#[derive(Debug, PartialEq, Serialize, Deserialize)]
struct Found {
	number: u64,
	target: Option<Vec<u8>>,
}

enum Answer {
	Waiting,
	Refused,
	Ready(IDropTarget),
}

/// 主进程这一侧。丢掉它，子进程做完手里的事就退出。
pub struct Forward {
	/// 正停在哪个图标上。
	path: Option<PathBuf>,
	number: u64,
	answer: Answer,
	/// 已经告诉过它拖进来了。
	entered: bool,
	accepts: bool,
	/// 从什么时候起没有停在图标上。
	idle: f64,
	orders: Sender<Wanted>,
	answers: Receiver<Found>,
	process: Arc<AtomicU32>,
}

impl Forward {
	/// 启动进程要好几毫秒，放在另外的线程里。
	pub fn start() -> Self {
		let (orders, wanted) = channel::<Wanted>();
		let (found, answers) = channel();
		let process = Arc::new(AtomicU32::new(0));
		let id = process.clone();
		std::thread::spawn(move || {
			if let Err(error) = relay(&wanted, &found, &id) {
				log(format_args!("〔放到图标上〕子进程出错：{error}"));
			}
		});
		Self { path: None, number: 0, answer: Answer::Waiting, entered: false, accepts: false, idle: now(), orders, answers, process }
	}

	/// 拖着 `data` 停在 `path` 这个图标上。它愿意接收时返回松手会怎样。`wait` 是正要松手，还没有回答就等一下。
	pub fn over(&mut self, path: &Path, data: &IDataObject, keys: MODIFIERKEYS_FLAGS, at: &POINTL, allowed: DROPEFFECT, wait: bool) -> Option<DROPEFFECT> {
		if self.path.as_deref() != Some(path) {
			self.leave();
			self.number += 1;
			self.path = Some(path.to_owned());
			let _ = self.orders.send(Wanted { number: self.number, path: path.to_owned() });
		}
		while let Answer::Waiting = self.answer {
			let found = if wait { self.answers.recv_timeout(PATIENCE).map_err(|_| TryRecvError::Disconnected) } else { self.answers.try_recv() };
			match found {
				Ok(found) if found.number == self.number => {
					let target = found.target.and_then(|bytes| unpack(&bytes).inspect_err(|error| log(format_args!("〔放到图标上〕接不到放置目标：{error}"))).ok());
					self.answer = target.map_or(Answer::Refused, Answer::Ready);
				}
				Ok(_) => {}
				Err(TryRecvError::Empty) => return None,
				Err(TryRecvError::Disconnected) => self.answer = Answer::Refused,
			}
		}
		let Answer::Ready(target) = &self.answer else {
			return None;
		};
		let mut effect = allowed;
		let called = unsafe { if self.entered { target.DragOver(keys, *at, &mut effect) } else { target.DragEnter(data, keys, *at, &mut effect) } };
		self.entered = true;
		if let Err(error) = &called {
			log(format_args!("〔放到图标上〕问不到能不能放：{error}"));
			self.answer = Answer::Refused;
		}
		self.accepts = called.is_ok() && effect != DROPEFFECT_NONE;
		self.accepts.then_some(effect)
	}

	/// 不再停在图标上。
	pub fn leave(&mut self) {
		if let (Answer::Ready(target), true) = (&self.answer, self.entered) {
			let _ = unsafe { target.DragLeave() };
		}
		self.forget();
	}

	fn forget(&mut self) {
		(self.path, self.answer, self.entered, self.accepts, self.idle) = (None, Answer::Waiting, false, false, now());
	}

	/// 松手，由图标自己完成。返回实际做了什么。先用 `over` 确认过它愿意接收。
	pub fn finish(&mut self, data: &IDataObject, keys: MODIFIERKEYS_FLAGS, at: &POINTL, allowed: DROPEFFECT) -> DROPEFFECT {
		let mut effect = allowed;
		if let (Answer::Ready(target), true) = (&self.answer, self.accepts) {
			// 问要不要替换的对话框、打开的程序要能到最前面。
			let _ = unsafe { AllowSetForegroundWindow(self.process.load(Ordering::Relaxed)) };
			if let Err(error) = unsafe { target.Drop(data, keys, *at, &mut effect) } {
				log(format_args!("〔放到图标上〕没有放成：{error}"));
				effect = DROPEFFECT_NONE;
			}
		} else {
			effect = DROPEFFECT_NONE;
		}
		self.forget();
		effect
	}

	/// 到什么时候还用不上就不留了。
	pub fn expires(&self) -> Option<f64> {
		self.path.is_none().then_some(self.idle + LINGER)
	}
}

/// 照看子进程：把要求写给它，把回答送回来，直到界面不要它了。
fn relay(wanted: &Receiver<Wanted>, found: &Sender<Found>, id: &AtomicU32) -> std::io::Result<()> {
	let start = now();
	let mut child = jobs::spawn(&["--forward"], true, true)?;
	id.store(child.id(), Ordering::Relaxed);
	let mut pipe = child.stdin.take().expect("已要求建管道");
	let answers = BufReader::new(child.stdout.take().expect("已要求建管道"));
	std::thread::scope(|scope| {
		// 扩展往标准输出写的别的东西不管。子进程没了，`found` 跟着没有，等着的就知道不用等了。
		let found = found.clone();
		scope.spawn(move || {
			for answer in answers.lines().map_while(std::io::Result::ok).filter_map(|line| serde_json::from_str(&line).ok()) {
				let _ = found.send(answer);
			}
		});
		while let Ok(order) = wanted.recv() {
			let written = serde_json::to_writer(&mut pipe, &order).map_err(std::io::Error::from).and_then(|()| pipe.write_all(b"\n")).and_then(|()| pipe.flush());
			if written.is_err() {
				break;
			}
		}
		drop(pipe);
	});
	let status = child.wait()?;
	log(format_args!("〔放到图标上〕子进程{}，从启动到退出 {:.2} 秒", if status.success() { "正常结束" } else { "出错退出" }, now() - start));
	Ok(())
}

fn pack(target: &IDropTarget) -> Result<Vec<u8>> {
	unsafe {
		let stream = SHCreateMemStream(None).ok_or_else(Error::from_thread)?;
		CoMarshalInterface(&stream, &IDropTarget::IID, target, MSHCTX_LOCAL.0 as u32, None, MSHLFLAGS_NORMAL.0 as u32)?;
		let mut length = 0;
		stream.Seek(0, STREAM_SEEK_CUR, Some(&mut length))?;
		stream.Seek(0, STREAM_SEEK_SET, None)?;
		let mut bytes = vec![0; length as usize];
		stream.Read(bytes.as_mut_ptr().cast(), bytes.len() as u32, None).ok()?;
		Ok(bytes)
	}
}

fn unpack(bytes: &[u8]) -> Result<IDropTarget> {
	unsafe {
		let stream = SHCreateMemStream(Some(bytes)).ok_or_else(Error::from_thread)?;
		CoUnmarshalInterface(&stream)
	}
}

/// 子进程这一侧：逐个回答，直到管道关闭，再等手里的复制、打开都做完。
pub fn serve() -> Result<()> {
	unsafe {
		OleInitialize(None)?;
		let window = menu::host()?;
		let (sender, receiver) = channel();
		let handle = window.0 as isize;
		std::thread::spawn(move || {
			for wanted in std::io::stdin().lines().map_while(std::io::Result::ok).filter_map(|line| serde_json::from_str::<Wanted>(&line).ok()) {
				let _ = sender.send(wanted);
				let _ = PostMessageW(Some(HWND(handle as *mut _)), WM_NULL, WPARAM(0), LPARAM(0));
			}
			drop(sender);
			let _ = PostMessageW(Some(HWND(handle as *mut _)), WM_NULL, WPARAM(0), LPARAM(0));
		});
		let references = References::hold()?;
		loop {
			// 主进程的调用也是在这里收到的。
			menu::pump();
			match receiver.try_recv() {
				Ok(Wanted { number, path }) => {
					let target = target_of(&path).and_then(|target| target.as_ref().map(pack).transpose()).unwrap_or_else(|error| {
						log(format_args!("〔放到图标上〕取不到放置目标：{error}"));
						None
					});
					println!("{}", serde_json::to_string(&Found { number, target }).unwrap_or_default());
				}
				Err(TryRecvError::Empty) => _ = MsgWaitForMultipleObjectsEx(None, u32::MAX, QS_ALLINPUT, MWMO_INPUTAVAILABLE),
				Err(TryRecvError::Disconnected) => break,
			}
		}
		drop(references);
		menu::wait_until_idle(window, "");
	}
	Ok(())
}

/// 图标自己的放置目标。普通文件没有。
fn target_of(path: &Path) -> Result<Option<IDropTarget>> {
	let target: Result<IDropTarget> = unsafe {
		let item: IShellItem = SHCreateItemFromParsingName(&HSTRING::from(path), None)?;
		if !item.GetAttributes(SFGAO_DROPTARGET)?.contains(SFGAO_DROPTARGET) {
			return Ok(None);
		}
		item.BindToHandler(None, &BHID_SFUIObject)
	};
	match target {
		// 有些文件说自己能接收，真去取时却说不支持，资源管理器也不让往上面放，不算出错。
		Err(error) if [E_NOTIMPL, E_NOINTERFACE, DV_E_FORMATETC].contains(&error.code()) => Ok(None),
		Err(error) => Err(error),
		Ok(target) if on_real_desktop() => Ok(Some(target)),
		Ok(target) => {
			REAL.set(Some(target));
			Ok(Some(Rehearsal.into()))
		}
	}
}

thread_local! {
	static REAL: RefCell<Option<IDropTarget>> = const { RefCell::new(None) };
}

/// 自动测试用：能不能放都问真的，松手时不真的放。移动文件会留下用户能撤销到的记录，程序会真的打开。
///
/// 不能是自由线程的：那样别的进程的调用会落到别的线程上，在那里取不到真的放置目标。
#[implement(IDropTarget, Agile = false)]
struct Rehearsal;

fn real() -> Result<IDropTarget> {
	REAL.with_borrow(Clone::clone).ok_or(Error::from(E_NOTIMPL))
}

impl IDropTarget_Impl for Rehearsal_Impl {
	fn DragEnter(&self, data: Ref<IDataObject>, keys: MODIFIERKEYS_FLAGS, at: &POINTL, effect: *mut DROPEFFECT) -> Result<()> {
		unsafe { real()?.DragEnter(data.as_ref(), keys, *at, effect) }
	}

	fn DragOver(&self, keys: MODIFIERKEYS_FLAGS, at: &POINTL, effect: *mut DROPEFFECT) -> Result<()> {
		unsafe { real()?.DragOver(keys, *at, effect) }
	}

	fn DragLeave(&self) -> Result<()> {
		unsafe { real()?.DragLeave() }
	}

	fn Drop(&self, _: Ref<IDataObject>, keys: MODIFIERKEYS_FLAGS, at: &POINTL, effect: *mut DROPEFFECT) -> Result<()> {
		self.DragOver(keys, at, effect)?;
		log("〔放到图标上〕不在真实桌面上，不真的放");
		self.DragLeave()
	}
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn requests_and_answers_survive_the_pipe() {
		let wanted = Wanted { number: 3, path: "C:\\甲 乙\\文件夹".into() };
		assert_eq!(serde_json::from_str::<Wanted>(&serde_json::to_string(&wanted).unwrap()).unwrap(), wanted);
		for target in [None, Some(vec![77, 0, 255])] {
			let found = Found { number: 4, target };
			assert_eq!(serde_json::from_str::<Found>(&serde_json::to_string(&found).unwrap()).unwrap(), found);
		}
	}
}
