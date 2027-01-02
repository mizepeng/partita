//! 下载、核对安装包，再启动它，等它结束。

use std::fs::{File, OpenOptions};
use std::io::{Read, Write};
use std::os::windows::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::time::Duration;

use windows::Win32::Foundation::{ERROR_CANCELLED, HANDLE};
use windows::Win32::Storage::FileSystem::FILE_SHARE_READ;
use windows::Win32::System::Threading::{GetExitCodeProcess, INFINITE, WaitForSingleObject};
use windows::Win32::UI::Shell::{SEE_MASK_FLAG_NO_UI, SEE_MASK_NOASYNC, SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW, ShellExecuteExW};
use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
use windows::core::{HSTRING, Owned, PCWSTR};

use super::find::{Finder, LARGEST};
use super::{DECLINED, Ending, Release, Said, Status, refused, say, verify};
use crate::edition::Edition;
use crate::metrics::{log, now};
use crate::text;

/// 从镜像和 GitHub 下载时每次等数据最多几秒。
const IDLE: (u32, u32) = (15, 60);

/// 安装程序的参数：不出声地装，不改开机启动，装完以原来的用户身份重新启动。
const SILENT: &str = "/VERYSILENT /SUPPRESSMSGBOXES /NORESTART /autoupdate=1";

/// 换版本时另外在 `%TEMP%` 留一份安装日志，没装成时查原因用。
const LOGGED: &str = " /LOG";

/// 下载和安装时出的岔子。
pub enum Fault {
	/// 没有通过核对。
	Refused(&'static str),
	Broken(String),
}

impl From<std::io::Error> for Fault {
	fn from(error: std::io::Error) -> Self {
		Self::Broken(text::reason(&error))
	}
}

pub struct Fetcher<'a> {
	finder: &'a Finder<'a>,
	release: &'a Release,
	file: PathBuf,
}

/// 还没下载完的文件加上这个后缀。
pub fn partial(file: &Path) -> PathBuf {
	let mut name = file.as_os_str().to_owned();
	name.push(".part");
	name.into()
}

impl<'a> Fetcher<'a> {
	pub fn new(finder: &'a Finder<'a>, release: &'a Release, folder: &Path) -> Self {
		Self { finder, release, file: folder.join(release.version.installer()) }
	}

	/// 安装包的地址，先镜像后 GitHub。清单不是从镜像取到的，就不再去试镜像。
	fn locations(&self) -> Vec<(String, u32)> {
		let (version, places) = (self.release.version, &self.finder.places);
		let folder = match version.edition() {
			Edition::Classic => version.to_string(),
			Edition::Rust => format!("rust/{version}"),
		};
		let name = version.installer();
		let mirror = places.mirror.as_ref().filter(|_| self.release.mirrored).map(|base| (format!("{base}/releases/{folder}/{name}"), IDLE.0));
		mirror.into_iter().chain([(format!("{}/releases/download/{}/{name}", places.web, self.release.tag()), IDLE.1)]).collect()
	}

	/// 下载过的先核对，没变就直接用。同一种安装包只留刚核对过的这一份。
	pub fn prepare(&self) -> Result<(), Fault> {
		if !self.file.exists() || !self.passes()? {
			let mut last = None;
			for (url, idle) in self.locations() {
				match self.download(&url, idle).and_then(|()| if self.passes()? { Ok(()) } else { Err(Fault::Refused("下载的安装包没有通过核对")) }) {
					Ok(()) => {
						last = None;
						break;
					}
					Err(fault) => {
						log(format_args!("从 {url} 下载安装包失败：{}", match &fault {
							Fault::Refused(reason) => reason,
							Fault::Broken(reason) => reason.as_str(),
						}));
						// 没通过核对的优先说，免得被后一处的「找不到」盖住。
						if !matches!(last, Some(Fault::Refused(_))) {
							last = Some(fault);
						}
					}
				}
			}
			if let Some(fault) = last {
				return Err(fault);
			}
		}
		self.tidy();
		Ok(())
	}

	/// 删掉同一种安装包里别的版本。
	fn tidy(&self) {
		let prefix = self.release.version.edition().prefix();
		for other in self.file.parent().and_then(|folder| std::fs::read_dir(folder).ok()).into_iter().flatten().flatten().map(|f| f.path()) {
			let same = other.file_name().and_then(|n| n.to_str()).is_some_and(|n| n.starts_with(prefix) && n.ends_with(".exe"));
			if same && other != self.file {
				let _ = std::fs::remove_file(other);
			}
		}
	}

	fn verdict(&self) -> std::io::Result<Result<(), &'static str>> {
		verify::installer(&self.file, self.release, self.finder.rehearsal.is_some_and(|r| r.fake))
	}

	/// 没通过的安装包删掉。
	fn passes(&self) -> Result<bool, Fault> {
		say(&Said::Stage(Status::Verifying));
		Ok(self.verdict()?.inspect_err(|reason| {
			log(format_args!("安装包 {} 没有通过核对：{reason}", self.file.display()));
			let _ = std::fs::remove_file(&self.file);
		}).is_ok())
	}

	fn download(&self, url: &str, idle: u32) -> Result<(), Fault> {
		say(&Said::Stage(Status::Downloading));
		let broken = |error: windows::core::Error| Fault::Broken(error.message());
		if let Some(folder) = self.file.parent() {
			std::fs::create_dir_all(folder)?;
		}
		let mut answer = self.finder.client.get(url, "", idle).map_err(broken)?;
		if !answer.ok() {
			return Err(Fault::Broken(refused(&answer)));
		}
		// 没有清单可以对照时，以服务器说的大小为准。
		let expected = self.release.seal.as_ref().map(|seal| seal.size);
		let total = expected.or(answer.length).filter(|total| (1..=LARGEST).contains(total)).ok_or(Fault::Refused("不知道安装包有多大，或者大得不像话"))?;
		if answer.length.is_some_and(|length| length != total) {
			return Err(Fault::Refused("安装包大小与清单不符"));
		}
		let part = partial(&self.file);
		let result = (|| {
			let mut target = File::create(&part)?;
			let (mut buffer, mut received, mut told) = (vec![0; 81920], 0u64, 0.0);
			loop {
				let read = answer.read(&mut buffer)?;
				if read == 0 {
					break;
				}
				received += read as u64;
				if received > total {
					return Err(Fault::Refused("安装包超过预期大小"));
				}
				target.write_all(&buffer[..read])?;
				if now() - told > 0.1 {
					told = now();
					say(&Said::Progress(received as f64 / total as f64));
				}
			}
			if received != total {
				return Err(Fault::Refused("安装包下载不完整"));
			}
			drop(target);
			std::fs::rename(&part, &self.file)?;
			Ok(())
		})();
		if result.is_err() {
			let _ = std::fs::remove_file(&part);
		}
		result
	}

	/// 启动安装程序，等它结束。一直占着安装包、只允许别人读，核对以后别的程序就改不了它了。
	///
	/// 装成的话，安装程序会先让主程序退出，这个进程跟着结束，等不到结果。
	pub fn launch(&self) -> Result<Said, Fault> {
		let rehearsal = self.finder.rehearsal.filter(|r| r.fake);
		if rehearsal.is_some_and(|r| r.spoiled) {
			std::fs::write(&self.file, "别的程序改过")?;
		}
		let _held = OpenOptions::new().read(true).share_mode(FILE_SHARE_READ.0).open(&self.file)?;
		if let Err(reason) = self.verdict()? {
			log(format_args!("启动以前再核对一次，安装包变了：{reason}"));
			return Err(Fault::Refused("启动之前再核对一次，安装包变了"));
		}
		let arguments = format!("{SILENT}{}", if self.release.switches() { LOGGED } else { "" });
		say(&Said::Stage(Status::Installing));
		let ended = |code: u32| {
			log(format_args!("安装程序以 {code} 结束，没有装上 {}", self.release.tag()));
			Said::Ended(code)
		};
		if let Some(rehearsal) = rehearsal {
			log(format_args!("自动检查，当作启动了 {} {arguments}", self.file.display()));
			return Ok(match rehearsal.ending {
				Ending::Running => {
					say(&Said::Started);
					// 主程序断开时，听它说话的线程会结束这个进程。
					loop {
						std::thread::sleep(Duration::from_secs(60));
					}
				}
				Ending::Exit(code) => {
					say(&Said::Started);
					ended(code)
				}
				Ending::Stuck => Said::Stuck("替身".into()),
			});
		}
		let (file, arguments) = (HSTRING::from(self.file.as_path()), HSTRING::from(arguments));
		let mut info = SHELLEXECUTEINFOW {
			cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
			fMask: SEE_MASK_NOASYNC | SEE_MASK_FLAG_NO_UI | SEE_MASK_NOCLOSEPROCESS,
			lpFile: PCWSTR(file.as_ptr()),
			lpParameters: PCWSTR(arguments.as_ptr()),
			nShow: SW_SHOWNORMAL.0,
			..Default::default()
		};
		if let Err(error) = unsafe { ShellExecuteExW(&mut info) } {
			// 安装包的清单要求管理员权限时才会走到这里，现在的不会，留着以防以后改了。
			return Ok(if error.code() == ERROR_CANCELLED.to_hresult() { ended(DECLINED) } else { Said::Stuck(error.message()) });
		}
		if info.hProcess.is_invalid() {
			return Ok(Said::Stuck("系统没有给出安装程序的进程".into()));
		}
		let process: Owned<HANDLE> = unsafe { Owned::new(info.hProcess) };
		log(format_args!("启动了安装程序 {}", self.file.display()));
		say(&Said::Started);
		let mut code = 1;
		unsafe {
			WaitForSingleObject(*process, INFINITE);
			let _ = GetExitCodeProcess(*process, &mut code);
		}
		Ok(ended(code))
	}
}

#[cfg(test)]
mod tests {
	use super::super::Places;
	use super::super::verify::Key;
	use super::*;
	use crate::edition::Version;

	#[test]
	fn unfinished_downloads_are_kept_apart() {
		assert_eq!(partial(Path::new(r"D:\更新\甲.exe")), Path::new(r"D:\更新\甲.exe.part"));
	}

	/// 约定第 1、2 节的地址。
	#[test]
	fn installers_are_where_the_agreement_says() {
		let finder = Finder { client: super::super::client().unwrap(), places: Places { mirror: Some("https://镜像".into()), web: "https://github.com/mizepeng/partita".into() }, key: Key::Publisher, current: Version(2, 0, 0), rehearsal: None };
		let urls = |version, mirrored| {
			let release = Release { version, mirrored, ..Default::default() };
			Fetcher::new(&finder, &release, Path::new("D:\\")).locations().into_iter().map(|(url, _)| url).collect::<Vec<_>>()
		};
		assert_eq!(urls(Version(2, 0, 1), true), ["https://镜像/releases/rust/2.0.1/Partita-Rust-Setup-2.0.1.exe", "https://github.com/mizepeng/partita/releases/download/rust-v2.0.1/Partita-Rust-Setup-2.0.1.exe"]);
		assert_eq!(urls(Version(1, 28, 0), true), ["https://镜像/releases/1.28.0/Partita-Setup-1.28.0.exe", "https://github.com/mizepeng/partita/releases/download/v1.28.0/Partita-Setup-1.28.0.exe"]);
		assert_eq!(urls(Version(1, 28, 0), false), ["https://github.com/mizepeng/partita/releases/download/v1.28.0/Partita-Setup-1.28.0.exe"]);
	}
}
