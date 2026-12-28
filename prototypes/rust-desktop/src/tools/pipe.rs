//! 两个进程之间说几句话的命名管道，每一步都有时限。只许当前用户用。

use std::fs::File;
use std::io::{Read, Write};
use std::os::windows::fs::OpenOptionsExt;
use std::os::windows::io::{AsRawHandle, FromRawHandle};
use std::time::{Duration, Instant};

use windows::Win32::Foundation::{ERROR_BROKEN_PIPE, ERROR_FILE_NOT_FOUND, ERROR_NO_DATA, ERROR_PIPE_BUSY, ERROR_PIPE_CONNECTED, ERROR_TIMEOUT, HANDLE, HLOCAL, LocalFree};
use windows::Win32::Security::Authorization::{ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1};
use windows::Win32::Security::{PSECURITY_DESCRIPTOR, SECURITY_ATTRIBUTES};
use windows::Win32::Storage::FileSystem::{FILE_FLAG_FIRST_PIPE_INSTANCE, PIPE_ACCESS_DUPLEX};
use windows::Win32::System::Pipes::{
	ConnectNamedPipe, CreateNamedPipeW, GetNamedPipeClientProcessId, PIPE_NOWAIT, PIPE_READMODE_BYTE, PIPE_REJECT_REMOTE_CLIENTS, PIPE_TYPE_BYTE, PIPE_WAIT, PeekNamedPipe, SetNamedPipeHandleState,
};
use windows::core::{Error, HSTRING, Result};

/// 隔这么久看一次有没有动静。
const EVERY: Duration = Duration::from_millis(10);

fn late() -> Error {
	ERROR_TIMEOUT.to_hresult().into()
}

fn address(name: &str) -> String {
	format!("\\\\.\\pipe\\{name}")
}

/// 连上一个管道，对方还没准备好就等一会儿。对方不能借用本进程的身份。
pub fn connect(name: &str, patience: Duration, read: bool) -> Result<File> {
	let limit = Instant::now() + patience;
	loop {
		// 0 是匿名，标准库会加上要按它来的标志。
		match File::options().read(read).write(true).security_qos_flags(0).open(address(name)) {
			Ok(file) => return Ok(file),
			Err(error) => {
				let waits = [ERROR_FILE_NOT_FOUND, ERROR_PIPE_BUSY].iter().any(|e| error.raw_os_error() == Some(e.0 as i32));
				if !waits || Instant::now() >= limit {
					return Err(error.into());
				}
				std::thread::sleep(EVERY);
			}
		}
	}
}

/// 等着别人来连的一头。丢掉它，对方马上就知道。
pub struct Server(File);

impl Server {
	pub fn new(name: &str) -> Result<Self> {
		// 只许当前用户，提升过的本程序建的也要让没提升的进程连得上。
		let rule = HSTRING::from(format!("D:P(A;;GA;;;{})S:(ML;;NW;;;ME)", crate::autostart::user()?));
		unsafe {
			let mut descriptor = PSECURITY_DESCRIPTOR::default();
			ConvertStringSecurityDescriptorToSecurityDescriptorW(&rule, SDDL_REVISION_1, &mut descriptor, None)?;
			let security = SECURITY_ATTRIBUTES { nLength: size_of::<SECURITY_ATTRIBUTES>() as u32, lpSecurityDescriptor: descriptor.0, bInheritHandle: false.into() };
			let mode = PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_NOWAIT | PIPE_REJECT_REMOTE_CLIENTS;
			let handle = CreateNamedPipeW(&HSTRING::from(address(name)), PIPE_ACCESS_DUPLEX | FILE_FLAG_FIRST_PIPE_INSTANCE, mode, 1, 4096, 4096, 0, Some(&security));
			// 先记下错误，释放内存可能会改掉它。
			let made = if handle.is_invalid() { Err(Error::from_thread()) } else { Ok(Self(File::from_raw_handle(handle.0))) };
			LocalFree(Some(HLOCAL(descriptor.0)));
			made
		}
	}

	fn handle(&self) -> HANDLE {
		HANDLE(self.0.as_raw_handle())
	}

	/// 等一个进程连上来。
	pub fn accept(&self, patience: Duration) -> Result<()> {
		let limit = Instant::now() + patience;
		loop {
			match unsafe { ConnectNamedPipe(self.handle(), None) } {
				// 说完马上就关掉的，写下的还读得到。
				Err(error) if [ERROR_PIPE_CONNECTED, ERROR_NO_DATA].iter().any(|e| error.code() == e.to_hresult()) => break,
				_ if Instant::now() >= limit => return Err(late()),
				_ => std::thread::sleep(EVERY),
			}
		}
		// 连上以后写的时候要等对方收下。
		unsafe { SetNamedPipeHandleState(self.handle(), Some(&(PIPE_READMODE_BYTE | PIPE_WAIT)), None, None) }
	}

	/// 连上来的是哪个进程。
	pub fn client(&self) -> Result<u32> {
		let mut process = 0;
		unsafe { GetNamedPipeClientProcessId(self.handle(), &mut process) }.map(|()| process)
	}

	/// 读一行。
	pub fn line(&mut self, patience: Duration) -> Result<String> {
		const LONGEST: usize = 64 * 1024;
		let limit = Instant::now() + patience;
		let mut all = Vec::new();
		loop {
			let mut ready = 0;
			unsafe { PeekNamedPipe(self.handle(), None, 0, None, Some(&mut ready), None) }?;
			if ready > 0 {
				let mut part = vec![0; ready as usize];
				let read = self.0.read(&mut part)?;
				all.extend_from_slice(&part[..read]);
				if let Some(end) = all.iter().position(|&b| b == b'\n') {
					all.truncate(end);
					return Ok(String::from_utf8_lossy(&all).into_owned());
				}
				if all.len() > LONGEST {
					return Err(ERROR_BROKEN_PIPE.to_hresult().into());
				}
			} else if Instant::now() >= limit {
				return Err(late());
			} else {
				std::thread::sleep(EVERY);
			}
		}
	}

	pub fn write(&mut self, data: &[u8]) -> Result<()> {
		Ok(self.0.write_all(data)?)
	}
}

#[cfg(test)]
mod tests {
	use std::io::{BufRead, BufReader};

	use super::*;

	fn name(which: &str) -> String {
		format!("Partita.Test.{}.{which}", std::process::id())
	}

	#[test]
	fn two_ends_talk() {
		let name = name("talk");
		let mut server = Server::new(&name).unwrap();
		let other = std::thread::spawn(move || {
			let mut pipe = connect(&name, Duration::from_secs(2), true).unwrap();
			let mut line = String::new();
			BufReader::new(pipe.try_clone().unwrap()).read_line(&mut line).unwrap();
			pipe.write_all(format!("收到 {line}").as_bytes()).unwrap();
			// 主程序那头关掉以后就读不到了。
			pipe.read_exact(&mut [0]).is_err()
		});
		server.accept(Duration::from_secs(2)).unwrap();
		assert_eq!(server.client().unwrap(), std::process::id());
		// 比缓冲区长的也要写得完。
		let long = "路".repeat(5000);
		server.write(format!("{long}\n").as_bytes()).unwrap();
		assert_eq!(server.line(Duration::from_secs(2)).unwrap(), format!("收到 {long}"));
		drop(server);
		assert!(other.join().unwrap());
	}

	#[test]
	fn a_hasty_caller_is_still_heard() {
		let name = name("hasty");
		let mut server = Server::new(&name).unwrap();
		connect(&name, Duration::from_secs(1), false).unwrap().write_all(b"one\n").unwrap();
		server.accept(Duration::from_secs(1)).unwrap();
		assert_eq!(server.line(Duration::from_secs(1)).unwrap(), "one");
	}

	#[test]
	fn nobody_answers_in_time() {
		let name = name("quiet");
		assert!(connect(&name, Duration::from_millis(30), false).is_err());
		let mut server = Server::new(&name).unwrap();
		// 同一个名称不能再建一个。
		assert!(Server::new(&name).is_err());
		assert!(server.accept(Duration::from_millis(30)).is_err());
		let pipe = connect(&name, Duration::from_secs(1), true).unwrap();
		server.accept(Duration::from_secs(1)).unwrap();
		assert_eq!(server.line(Duration::from_millis(30)).unwrap_err().code(), ERROR_TIMEOUT.to_hresult());
		drop(pipe);
		assert!(server.line(Duration::from_secs(1)).is_err());
	}
}
