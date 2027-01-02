//! 解码进程，和请它读文件的那一头。一次只读一个，读不完、崩溃或者占太多内存就结束它，下次再启动一个。

use std::collections::VecDeque;
use std::io::{BufRead, BufReader, Error, ErrorKind, Read, Result, Write};
use std::os::windows::io::AsRawHandle;
use std::process::{Child, ChildStdin};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::time::{Duration, Instant};

use windows::Win32::Foundation::HANDLE;
use windows::Win32::System::JobObjects::{
	AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE, JOB_OBJECT_LIMIT_PROCESS_MEMORY, JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JobObjectExtendedLimitInformation,
	SetInformationJobObject,
};
use windows::Win32::System::Threading::TerminateProcess;

use super::{Ask, LONGEST_EDGE, Reply, Status, decode};
use crate::metrics::log;

/// 一次最多读这么久。
const LONGEST: Duration = Duration::from_secs(4);
/// 不要了的那一次再等这么久，读完就接着用这个进程，读不完就结束它。
const DRAIN: Duration = Duration::from_millis(300);
/// 这么久没有事做就结束解码进程，把内存还回去。
const IDLE: Duration = Duration::from_secs(10);
/// 接连失败三次，停这么久再试。
const PAUSE: Duration = Duration::from_secs(5);
/// 每个进程最多占多少内存。
const MOST_MEMORY: usize = 256 << 20;

/// 解码进程：标准输入每行一个 [`Ask`]，回答是头的长度、JSON 的头，和 [`Reply::data`]。
pub fn serve() -> windows::core::Result<()> {
	let mut output = std::io::stdout().lock();
	for line in BufReader::new(std::io::stdin()).lines().map_while(Result::ok) {
		let Ok(ask) = serde_json::from_str::<Ask>(&line) else {
			break;
		};
		let mut reply = decode::read(&Ask { edge: ask.edge.clamp(1, LONGEST_EDGE), ..ask });
		reply.bytes = reply.data.len();
		if write(&mut output, &reply).is_err() {
			break;
		}
	}
	Ok(())
}

fn write(output: &mut impl Write, reply: &Reply) -> Result<()> {
	let head = serde_json::to_vec(reply)?;
	output.write_all(&(head.len() as u32).to_le_bytes())?;
	output.write_all(&head)?;
	output.write_all(&reply.data)?;
	output.flush()
}

/// 头和后面的字节各自最多多少，超过了就是不对。
const MOST_HEAD: usize = 4 << 20;
const MOST_DATA: usize = 32 << 20;

fn read(input: &mut impl Read) -> Result<Reply> {
	let mut length = [0; 4];
	input.read_exact(&mut length)?;
	let length = u32::from_le_bytes(length) as usize;
	if length > MOST_HEAD {
		return Err(ErrorKind::InvalidData.into());
	}
	let mut head = vec![0; length];
	input.read_exact(&mut head)?;
	let mut reply: Reply = serde_json::from_slice(&head)?;
	let pixels = reply.words.0 == 0 && reply.bytes != reply.width as usize * reply.height as usize * 4;
	if reply.bytes > MOST_DATA || pixels && reply.bytes != 0 {
		return Err(ErrorKind::InvalidData.into());
	}
	reply.data = vec![0; reply.bytes];
	input.read_exact(&mut reply.data)?;
	Ok(reply)
}

enum Event {
	Ask(u64, Ask),
	/// 不要了。
	Drop(u64),
	/// 第几个解码进程读完了一个，出错就是它没了。
	Read(u64, Result<Box<Reply>>),
}

/// 请解码进程读文件。丢掉它，解码进程跟着结束。
pub struct Reader {
	events: Sender<Event>,
	last: std::cell::Cell<u64>,
}

impl Reader {
	/// 读完以后在后台线程里调用 `deliver`，带着是第几个请求。
	pub fn new(deliver: impl Fn(u64, Reply) + Send + 'static) -> Self {
		let (events, receiver) = channel();
		let answers = events.clone();
		std::thread::spawn(move || attend(&receiver, &answers, deliver));
		Self { events, last: std::cell::Cell::new(0) }
	}

	/// 按先后一个一个读。
	pub fn ask(&self, ask: Ask) -> u64 {
		self.last.set(self.last.get() + 1);
		let _ = self.events.send(Event::Ask(self.last.get(), ask));
		self.last.get()
	}

	/// 不再要这一个的结果，没读的不读，正在读的读完也不送来。
	pub fn forget(&self, number: u64) {
		let _ = self.events.send(Event::Drop(number));
	}
}

impl Drop for Reader {
	fn drop(&mut self) {
		// `attend` 自己也留着一个发送端，不会因为这边没了就结束。
		let _ = self.events.send(Event::Drop(u64::MAX));
	}
}

/// 启动了的解码进程。丢掉时连同它启动的一起结束。
struct Decoder {
	child: Child,
	pipe: ChildStdin,
	job: HANDLE,
	number: u64,
}

impl Decoder {
	fn start(number: u64, answers: Sender<Event>) -> Result<Self> {
		let mut child = crate::jobs::spawn(&["--decode"], true, true)?;
		let job = confine(&child, MOST_MEMORY).inspect_err(|_| {
			let _ = child.kill();
		})?;
		let pipe = child.stdin.take().expect("已要求建管道");
		let mut output = BufReader::new(child.stdout.take().expect("已要求建管道"));
		std::thread::spawn(move || {
			loop {
				let reply = read(&mut output);
				let broken = reply.is_err();
				if answers.send(Event::Read(number, reply.map(Box::new))).is_err() || broken {
					return;
				}
			}
		});
		Ok(Self { child, pipe, job, number })
	}

	fn send(&mut self, ask: &Ask) -> Result<()> {
		self.pipe.write_all(format!("{}\n", serde_json::to_string(ask)?).as_bytes())
	}
}

impl Drop for Decoder {
	fn drop(&mut self) {
		unsafe {
			let _ = TerminateProcess(HANDLE(self.child.as_raw_handle()), 1);
			// 关掉作业，它启动的也一起结束。
			let _ = windows::Win32::Foundation::CloseHandle(self.job);
		}
	}
}

/// 限制它和它启动的进程占多少内存。它收到要读的文件才开始干活，在那之前限制好就行。
pub fn confine(child: &Child, most: usize) -> Result<HANDLE> {
	unsafe {
		let job = CreateJobObjectW(None, None)?;
		let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION { ProcessMemoryLimit: most, ..Default::default() };
		limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE | JOB_OBJECT_LIMIT_PROCESS_MEMORY;
		SetInformationJobObject(job, JobObjectExtendedLimitInformation, (&raw const limits).cast(), size_of_val(&limits) as u32)?;
		AssignProcessToJobObject(job, HANDLE(child.as_raw_handle()))?;
		Ok(job)
	}
}

/// 正在读的那一个。
struct Reading {
	number: u64,
	until: Instant,
	/// 已经不要了，只等它读完。
	unwanted: bool,
}

fn attend(events: &Receiver<Event>, answers: &Sender<Event>, deliver: impl Fn(u64, Reply)) {
	let mut waiting: VecDeque<(u64, Ask)> = VecDeque::new();
	let (mut decoder, mut reading): (Option<Decoder>, Option<Reading>) = (None, None);
	let (mut started, mut failures, mut resume) = (0, 0, None::<Instant>);
	loop {
		if reading.is_none()
			&& let Some((number, ask)) = waiting.pop_front()
		{
			if resume.is_some_and(|at| Instant::now() < at) {
				deliver(number, Reply::info(Status::WorkerFailed));
				continue;
			}
			let sent = match &mut decoder {
				Some(decoder) => decoder.send(&ask),
				None => {
					started += 1;
					Decoder::start(started, answers.clone()).and_then(|mut new| {
						new.send(&ask)?;
						decoder = Some(new);
						Ok(())
					})
				}
			};
			reading = Some(Reading { number, until: Instant::now() + LONGEST, unwanted: false });
			if let Err(error) = sent {
				let _ = answers.send(Event::Read(started, Err(error)));
			}
			continue;
		}
		let patience = reading.as_ref().map_or(IDLE, |r| r.until.saturating_duration_since(Instant::now()));
		let mut fail = |reading: &mut Option<Reading>, decoder: &mut Option<Decoder>, status: Status, why: &str| {
			*decoder = None;
			let Some(Reading { number, unwanted, .. }) = reading.take() else {
				return;
			};
			if unwanted {
				return;
			}
			log(format_args!("预览：{why}，结束解码进程"));
			failures += 1;
			if failures >= 3 {
				(failures, resume) = (0, Some(Instant::now() + PAUSE));
			}
			deliver(number, Reply::info(status));
		};
		match events.recv_timeout(patience) {
			Ok(Event::Drop(u64::MAX)) | Err(RecvTimeoutError::Disconnected) => return,
			Ok(Event::Ask(number, ask)) => waiting.push_back((number, ask)),
			Ok(Event::Drop(number)) => {
				waiting.retain(|w| w.0 != number);
				if let Some(reading) = reading.as_mut().filter(|r| r.number == number && !r.unwanted) {
					(reading.unwanted, reading.until) = (true, reading.until.min(Instant::now() + DRAIN));
				}
			}
			// 已经换过进程了，是上一个的。
			Ok(Event::Read(from, _)) if decoder.as_ref().map_or(started, |d| d.number) != from => {}
			Ok(Event::Read(_, Ok(reply))) => {
				failures = 0;
				if let Some(Reading { number, unwanted: false, .. }) = reading.take() {
					deliver(number, *reply);
				}
			}
			Ok(Event::Read(_, Err(error))) => fail(&mut reading, &mut decoder, Status::WorkerFailed, &format!("解码进程断开了（{}）", reason(&error))),
			Err(RecvTimeoutError::Timeout) if reading.is_some() => fail(&mut reading, &mut decoder, Status::Timeout, "读得太久"),
			Err(RecvTimeoutError::Timeout) => decoder = None,
		}
	}
}

fn reason(error: &Error) -> String {
	crate::text::reason(error)
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn replies_go_through_a_pipe() {
		let reply = Reply { text: "正文\n第二行".to_owned(), width: 2, height: 1, bytes: 8, data: vec![7; 8], ..Default::default() };
		let mut pipe = Vec::new();
		write(&mut pipe, &reply).unwrap();
		write(&mut pipe, &Reply::info(Status::TooLarge)).unwrap();
		let mut input = pipe.as_slice();
		assert_eq!(read(&mut input).unwrap(), reply);
		assert_eq!(read(&mut input).unwrap().status, Status::TooLarge);
		assert!(read(&mut input).is_err());
		// 像素的多少对不上宽和高。
		let mut pipe = Vec::new();
		write(&mut pipe, &Reply { bytes: 8, data: vec![7; 8], width: 9, height: 1, ..Default::default() }).unwrap();
		assert!(read(&mut pipe.as_slice()).is_err());
	}
}
