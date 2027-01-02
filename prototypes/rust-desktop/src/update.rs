//! 自动更新和「换回经典版」里要联网、核对、启动安装程序的部分，都在用完就退出的子进程里做。主程序只记状态，见 [`crate::app`] 的 `update`。
//!
//! 更新只认 Rust 版自己的清单，换回经典版用经典版的清单，都由发布用的证书签名。安装包的地址由这里自己拼，
//! 核对过大小、摘要、签名、证书、产品名称和版本号以后才静默安装。安装程序会让主程序退出，装完再启动它，
//! 所以等到了安装程序的退出码，就说明没有装成。
//! 约定见 `docs/dev/requirements/20270101-rust-release/contract.md`，和经典版的 `Services/EditionSwitch.cs` 对称，两边要一起改。

mod fetch;
mod find;
mod http;
mod notes;
pub mod verify;

use std::io::{BufRead, BufReader, Write};
use std::path::PathBuf;
use std::sync::Mutex;
use std::sync::mpsc::channel;

use serde::{Deserialize, Serialize};

use crate::edition::{Edition, MINE, Version};
use crate::metrics::log;
use crate::text::settings as words;
use crate::text::switch as swap;
use crate::text::{self, Language};
use crate::{desktop, digest};
use fetch::{Fault, Fetcher};
use find::Finder;
use http::Client;
use verify::Key;

/// 全部发行版的页面。`/releases/latest` 是经典版的，不能给。
pub const RELEASES: &str = "https://github.com/mizepeng/partita/releases";

/// 管理员确认点了「否」时安装程序的退出码。它以普通权限启动，再自己请求管理员权限，所以点「否」时启动已经成功，
/// 随后以 2（Inno 的 `ecCancelledBeforeInstall`）结束，不会报错误 1223。
pub const DECLINED: u32 = 2;

/// 清单里的大小和摘要。
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Seal {
	pub size: u64,
	/// 64 位十六进制。
	pub sha256: String,
}

/// 可以下载安装的一版，是哪一版从版本号就看得出来。
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Release {
	pub version: Version,
	/// 排好的更新内容，空的是清单里没有。英文界面和经典版有意不取，是空字符串。
	pub notes: Option<String>,
	/// 备好的、从发行版页面找到的经典版没有清单可以对照，是空的，只核对后几样。
	pub seal: Option<Seal>,
	/// 清单是从镜像取到的，安装包也先从镜像下载。
	pub mirrored: bool,
}

impl Release {
	pub fn tag(&self) -> String {
		match self.version.edition() {
			Edition::Classic => format!("v{}", self.version),
			Edition::Rust => format!("rust-v{}", self.version),
		}
	}

	/// 发行版页面。
	pub fn page(&self) -> String {
		format!("{RELEASES}/tag/{}", self.tag())
	}

	/// 安装包多大，写成 `12.3`，单位是 MB。没有清单时说不出来。
	pub fn megabytes(&self) -> Option<String> {
		self.seal.as_ref().map(|seal| format!("{:.1}", seal.size as f64 / 1_048_576.0))
	}

	/// 是要换成另一版，不是更新自己。
	pub fn switches(&self) -> bool {
		self.version.edition() != MINE
	}
}

/// Rust 版的清单说了什么。
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Latest {
	pub release: Release,
	/// 正在运行的这一版被召回了。
	pub recalled: bool,
	/// 清单里的这一版自己也被召回了，还没有修好的。
	pub paused: bool,
}

/// 更新、换版本到了哪一步，「关于」页按它显示。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Status {
	/// 没在检查，显示上次检查的时间，或者附带的一句话。
	#[default]
	Idle,
	/// 用户点了检查，或者正在找经典版。后台的自动检查不显示这个。
	Checking,
	UpToDate,
	/// 有新版本，等用户点「立即更新」或者「跳过此版本」。换版本时是等用户看过说明以后同意。
	Available,
	Downloading,
	/// 下载完了，正在核对。
	Verifying,
	/// 换版本以前正在整套备份。
	BackingUp,
	/// 已经启动安装程序，或者正等着系统的管理员确认。
	Installing,
	/// 检查、下载、核对或者安装时失败。有版本时是在下载这一版，可以再点一次。
	Failed,
}

/// 「关于」页要显示的，主程序记着，变了就发过去。更新和换版本各有一份。
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct View {
	pub status: Status,
	/// 发现的新版本，或者要换成的经典版。下载失败时也留着。
	pub release: Option<Release>,
	/// 下载了多少，0 到 1。
	pub progress: f64,
	/// 失败的原因，或者附带的一句提示。
	pub message: Option<String>,
}

impl View {
	/// 从下载到安装，这期间不能再检查，也不能做另一件。
	pub fn installing(&self) -> bool {
		matches!(self.status, Status::Downloading | Status::Verifying | Status::BackingUp | Status::Installing)
	}

	/// 正在忙，按钮先不能点。
	pub fn busy(&self) -> bool {
		self.status == Status::Checking || self.installing()
	}
}

/// 正在运行的这一版被召回了。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Recall {
	/// 修好的版本，还没有发布的话是空的。
	pub fixed: Option<Version>,
}

impl Recall {
	pub fn words(self) -> String {
		let own = Version::own();
		self.fixed.map_or_else(|| text::switch::recalled_without_fix(own), |fixed| text::switch::recalled(own, fixed))
	}
}

/// 主程序告诉设置窗口的全部情况。
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Bulletin {
	pub update: View,
	/// 换回经典版到了哪一步。
	pub back: View,
	pub recall: Option<Recall>,
}

/// 要子进程做的事。
#[derive(Clone, Debug, Serialize, Deserialize)]
pub enum Errand {
	/// 看 Rust 版有没有新的，自己有没有被召回。
	Check,
	/// 找一个能换回去的经典版。`spare` 是先看备好的，上次没能下载最新的。
	FindClassic { spare: bool },
	/// 下载、核对、启动安装，等安装程序结束。换成经典版时，核对好了先等主程序备份。
	Install(Release),
}

/// 自动检查用：全都从本机的替身服务器取，不启动安装程序。
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Rehearsal {
	pub base: String,
	/// 核对清单用的公钥，空的是用真的。
	pub key: Option<Vec<u8>>,
	/// 安装包是假的，第一行写着产品名称和版本，签名当作是好的。
	pub fake: bool,
	/// 核对好以后、启动以前，安装包被别的程序改了。
	pub spoiled: bool,
	/// 启动安装程序的结果。
	pub ending: Ending,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Ending {
	/// 一直没有结束，等着它让主程序退出。
	#[default]
	Running,
	/// 以这个退出码结束。
	Exit(u32),
	/// 启动不了。
	Stuck,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Order {
	pub errand: Errand,
	pub english: bool,
	/// 安装包放在哪个文件夹。
	pub folder: PathBuf,
	pub rehearsal: Option<Rehearsal>,
}

/// 主程序对子进程说的。
#[derive(Clone, Debug, Serialize, Deserialize)]
pub enum Sent {
	Start(Box<Order>),
	/// 备份好了，可以启动安装程序。
	Go,
	/// 不下载了。核对好以后就不能再取消。
	Cancel,
}

/// 为什么没有找到可用的清单。
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Trouble {
	/// 取到了，没有通过核对。
	Refused,
	/// 明确回答没有，就是还没有发布。
	Missing,
	/// 只有这一版，太旧了，换过去会丢设置。
	Old(Version),
	/// 连不上，后面是原因。
	Failed(String),
}

/// 子进程对主程序说的。
#[derive(Clone, Debug, Serialize, Deserialize)]
pub enum Said {
	/// Rust 版的清单，里面的可能不比现在的新。
	Latest(Latest),
	/// 能换成这一版经典版。
	Classic(Release),
	Trouble(Trouble),
	/// 到了哪一步。
	Stage(Status),
	/// 下载了多少，0 到 1。
	Progress(f64),
	Canceled,
	/// 安装包没有通过核对。
	Refused,
	/// 没能下载。`spare` 是备好的另一份，可以改用它。
	Broken { reason: String, spare: Option<Version> },
	/// 核对好了，等主程序备份。
	Ready,
	/// 安装程序启动了，会让主程序退出。
	Started,
	/// 安装程序结束了，主程序还在，就是没有装成。后面是退出码。
	Ended(u32),
	/// 安装程序启动不了，后面是原因。
	Stuck(String),
}

/// 找经典版、换过去走到头了是什么结果。「关于」页和提示启动不了的进程都要用。
#[derive(Debug, PartialEq)]
pub enum Verdict {
	/// 能换成这一版。
	Found(Release),
	/// 没有换，也不算出错，附带一句话。
	Stay(String),
	/// 没有换成。`spare` 是已经备好了另一份，下次先用它。
	Failed { reason: String, spare: bool },
}

/// 子进程最后说的话是什么结果，空的是它没说完就结束了。
pub fn verdict(said: Option<Said>) -> Verdict {
	let failed = |reason: String| Verdict::Failed { reason, spare: false };
	match said {
		Some(Said::Classic(release)) => Verdict::Found(release),
		Some(Said::Trouble(Trouble::Failed(reason))) => failed(swap::failed(&reason)),
		Some(Said::Trouble(Trouble::Refused) | Said::Refused) => failed(swap::refused().to_owned()),
		Some(Said::Trouble(Trouble::Missing)) => Verdict::Stay(swap::missing().to_owned()),
		Some(Said::Trouble(Trouble::Old(version))) => Verdict::Stay(swap::too_old(version)),
		Some(Said::Broken { reason, spare }) => Verdict::Failed { spare: spare.is_some(), reason: spare.map_or_else(|| swap::failed(&reason), |spare| swap::failed_with_spare(&reason, spare)) },
		Some(Said::Canceled) => Verdict::Stay(swap::canceled().to_owned()),
		Some(Said::Ended(DECLINED)) => Verdict::Stay(swap::declined().to_owned()),
		Some(Said::Ended(code)) => failed(swap::installer_exited(code)),
		Some(Said::Stuck(reason)) => failed(swap::failed(&words::update_installer_failed(&reason))),
		None | Some(Said::Latest(_) | Said::Stage(_) | Said::Progress(_) | Said::Ready | Said::Started) => failed(swap::failed(swap::interrupted())),
	}
}

fn say(said: &Said) {
	let mut output = std::io::stdout().lock();
	let _ = writeln!(output, "{}", serde_json::to_string(said).expect("只有文字和数"));
	let _ = output.flush();
}

fn client() -> windows::core::Result<Client> {
	Client::new(&format!("MyDesktop/{}", Version::own()))
}

/// 各种东西从哪里取。
struct Places {
	/// 镜像，编译时没有给就不用。
	mirror: Option<String>,
	/// 仓库网页。
	web: String,
}

impl Places {
	fn new(rehearsal: Option<&Rehearsal>) -> Self {
		rehearsal.map_or_else(
			|| Self { mirror: option_env!("PARTITA_DOWNLOAD_BASE").map(str::to_owned).filter(|base| !base.is_empty()), web: "https://github.com/mizepeng/partita".to_owned() },
			|r| Self { mirror: Some(format!("{}/mirror", r.base)), web: format!("{}/web", r.base) },
		)
	}
}

/// 核对好安装包以后就不能再取消。
static COMMITTED: Mutex<bool> = Mutex::new(false);

/// 子进程这一侧。
pub fn serve() -> windows::core::Result<()> {
	let mut lines = BufReader::new(std::io::stdin()).lines();
	let Some(Ok(first)) = lines.next() else {
		return Ok(());
	};
	let order = match serde_json::from_str(&first) {
		Ok(Sent::Start(order)) => *order,
		_ => {
			log("看不懂要更新什么");
			return Ok(());
		}
	};
	text::set_language(if order.english { Language::English } else { Language::Chinese });
	let rehearsal = order.rehearsal.as_ref();
	// 只换了来源的照样真的核对，在哪里都可以；假的签名和安装包只在隔离桌面上认。
	if rehearsal.is_some_and(|r| r.key.is_some() || r.fake) && desktop::host::on_real_desktop() {
		log("真实桌面上不认假的安装包");
		return Ok(());
	}
	let part = if let Errand::Install(release) = &order.errand { Some(fetch::partial(&order.folder.join(release.version.installer()))) } else { None };
	let (go, ready) = channel();
	std::thread::spawn(move || {
		let drop_part = || {
			if let Some(part) = &part {
				let _ = std::fs::remove_file(part);
			}
		};
		for line in lines.map_while(Result::ok) {
			match serde_json::from_str(&line) {
				Ok(Sent::Go) => _ = go.send(()),
				Ok(Sent::Cancel) => {
					let committed = COMMITTED.lock().expect("不会在拿着时出错");
					if !*committed {
						drop_part();
						say(&Said::Canceled);
						std::process::exit(0);
					}
				}
				_ => {}
			}
		}
		// 主程序不在了。安装程序要换掉本程序的文件，不能占着，它自己会接着装。
		drop_part();
		std::process::exit(0);
	});
	let key = rehearsal.and_then(|r| r.key.as_deref()).map_or(Key::Publisher, Key::Made);
	let finder = Finder { client: client()?, places: Places::new(rehearsal), key, current: Version::own(), rehearsal };
	match &order.errand {
		Errand::Check => say(&finder.latest().map_or_else(Said::Trouble, Said::Latest)),
		Errand::FindClassic { spare } => say(&finder.classic(&order.folder, *spare).map_or_else(Said::Trouble, Said::Classic)),
		Errand::Install(release) => {
			let fetcher = Fetcher::new(&finder, release, &order.folder);
			let done = fetcher.prepare();
			*COMMITTED.lock().expect("不会在拿着时出错") = true;
			let done = done.and_then(|()| {
				if release.switches() {
					say(&Said::Ready);
					// 主程序没有备份好时会直接断开，走不到后面。
					let _ = ready.recv();
				}
				fetcher.launch()
			});
			say(&match done {
				Ok(said) => said,
				Err(Fault::Refused(reason)) => {
					log(format_args!("{} 的安装包不能用：{reason}", release.tag()));
					Said::Refused
				}
				Err(Fault::Broken(reason)) => Said::Broken { reason, spare: release.switches().then(|| finder.spare(&order.folder)).flatten().map(|r| r.version).filter(|v| *v != release.version) },
			});
		}
	}
	Ok(())
}

/// 状态码不是成功时的说法。
fn refused(answer: &http::Answer) -> String {
	words::server_refused(format!("{} {}", answer.status, answer.words).trim())
}

/// 文件多大，和它的 SHA-256。安装包只有几 MB 到几十 MB，整个读进来。
fn digest_of(file: &std::path::Path) -> std::io::Result<(u64, [u8; 32])> {
	let data = std::fs::read(file)?;
	let hash = digest::sha256(&data).ok_or_else(|| std::io::Error::other("算不出摘要"))?;
	Ok((data.len() as u64, hash))
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn pages_and_tags_follow_the_edition() {
		let release = |version| Release { version, ..Default::default() };
		assert_eq!(release(Version(2, 0, 1)).page(), "https://github.com/mizepeng/partita/releases/tag/rust-v2.0.1");
		assert_eq!(release(Version(1, 28, 0)).tag(), "v1.28.0");
		assert!(release(Version(1, 28, 0)).switches() && !release(Version(2, 0, 1)).switches());
	}

	#[test]
	fn busy_while_something_is_going_on() {
		let view = |status| View { status, ..Default::default() };
		assert!(view(Status::Checking).busy() && !view(Status::Checking).installing());
		assert!([Status::Downloading, Status::Verifying, Status::BackingUp, Status::Installing].map(view).iter().all(View::installing));
		assert!(![Status::Idle, Status::UpToDate, Status::Available, Status::Failed].map(view).iter().any(View::busy));
	}
}
