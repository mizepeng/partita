//! 自动更新里要联网和验签的部分，都在用完就退出的子进程里做，主程序只记状态，见 [`crate::app`] 的 `update`。
//!
//! 规则与 WPF 版 `Services/Updater.cs` 一致：先读镜像上签过名的清单，不行再看 GitHub 的发行版页面，还不行用 GitHub 接口；
//! 安装包核对大小、摘要、签名、证书和版本号以后静默安装，安装程序会让主程序退出，装完再启动它。

mod http;
mod notes;
pub mod verify;

use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::mpsc::channel;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::Value;
use windows::Win32::Foundation::ERROR_CANCELLED;
use windows::Win32::UI::Shell::{SEE_MASK_FLAG_NO_UI, SEE_MASK_NOASYNC, SHELLEXECUTEINFOW, ShellExecuteExW};
use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
use windows::core::{HSTRING, PCWSTR};

use crate::metrics::{log, now};
use crate::text::settings as words;
use crate::text::{self, Language};
use crate::{desktop, digest};
use http::{Answer, Client, Verb};
use verify::Key;

/// 发行版页面跳转到最新的一版。
pub const RELEASES: &str = "https://github.com/mizepeng/partita/releases/latest";

/// 跳转后的地址里标签前面的一段。只认这一段，不认仓库名，仓库改名后照样找得到。
const TAG_MARK: &str = "/releases/tag/";

/// 安装包文件名的开头，按顺序找。1.17.0 和以前的版本只有后一种。
const PREFIXES: [&str; 2] = ["Partita-Setup-", "MyDesktop-Setup-"];

/// 镜像上的清单最大多少字节，几秒内要取到。
const MANIFEST: (u64, u32) = (512 * 1024, 6);

/// 更新日志和接口的回答最大多少字节。
const MOST: u64 = 16 * 1024 * 1024;

/// 检查时每一步最多等几秒，从镜像和 GitHub 下载时每次等数据最多几秒。
const PATIENCE: u32 = 30;
const IDLE: (u32, u32) = (15, 60);

/// 安装程序的参数：不出声地装，装完按原来的样子重新启动主程序。
const SILENT: &str = "/VERYSILENT /SUPPRESSMSGBOXES /NORESTART /autoupdate=1";

/// 主、次、修订三段的版本号。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct Version(pub u32, pub u32, pub u32);

impl Version {
	/// 两段到四段都行，只取前三段，前面可以带 v。
	pub fn parse(text: &str) -> Option<Self> {
		let parts = text.trim().trim_start_matches(['v', 'V']).split('.').map(|part| part.trim().parse().ok()).collect::<Option<Vec<u32>>>()?;
		(2..=4).contains(&parts.len()).then(|| Self(parts[0], parts[1], parts.get(2).copied().unwrap_or(0)))
	}

	/// 这个程序自己的。
	pub fn own() -> Self {
		Self::parse(env!("CARGO_PKG_VERSION")).expect("版本号写在 Cargo.toml 里")
	}
}

impl std::fmt::Display for Version {
	fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
		write!(f, "{}.{}.{}", self.0, self.1, self.2)
	}
}

/// 一个发行版。
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Release {
	pub version: Version,
	pub tag: String,
	/// 排好的更新内容，空的是这次取不到。英文界面有意不取，是空字符串。
	pub notes: Option<String>,
	name: String,
	url: String,
	pub size: u64,
	/// 清单和接口会给出摘要。
	sha256: Option<String>,
	/// 从镜像下载不成时换这个地址。
	backup: Option<String>,
}

impl Release {
	/// 发行版页面。
	pub fn page(&self) -> String {
		format!("https://github.com/mizepeng/partita/releases/tag/{}", self.tag)
	}
}

/// 更新到了哪一步，「关于」页按它显示。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Status {
	/// 没在检查，显示上次检查的时间。
	#[default]
	Idle,
	/// 用户点了检查。后台的自动检查不显示这个。
	Checking,
	UpToDate,
	/// 有新版本，等用户点「立即更新」或者「跳过此版本」。
	Available,
	Downloading,
	/// 下载完了，正在核对。
	Verifying,
	/// 已经启动安装程序，或者正等着系统的管理员确认。
	Installing,
	/// 检查、下载、核对或者启动安装时失败。有版本时是在下载这一版，可以再点一次。
	Failed,
}

/// 「关于」页要显示的，主程序记着，变了就发过去。
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct View {
	pub status: Status,
	/// 发现的新版本。下载这一版失败时也留着。
	pub release: Option<Release>,
	/// 下载了多少，0 到 1。
	pub progress: f64,
	/// 失败的原因，或者附带的一句提示。
	pub message: Option<String>,
}

/// 要子进程做的事。
#[derive(Clone, Debug, Serialize, Deserialize)]
pub enum Errand {
	Check {
		/// 用户点的。页面的跳转可能滞后，没有更新时再向接口核对一次。
		manual: bool,
	},
	/// 下载、核对、启动安装。
	Install(Release),
}

/// 自动检查用：全都从本机的替身服务器取，不启动安装程序。
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Rehearsal {
	pub base: String,
	/// 核对清单用的公钥，空的是用真的。
	pub key: Option<Vec<u8>>,
	/// 安装包是假的，只看大小、摘要和开头是不是 `BAD`。
	pub fake: bool,
	/// 启动安装程序的结果。
	pub ending: Ending,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Ending {
	#[default]
	Started,
	/// 用户在管理员确认里点了「否」。
	Declined,
	Stuck,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Order {
	pub errand: Errand,
	pub english: bool,
	/// 安装包下载到哪个文件夹。
	pub folder: PathBuf,
	pub rehearsal: Option<Rehearsal>,
}

/// 主程序对子进程说的。
#[derive(Clone, Debug, Serialize, Deserialize)]
pub enum Sent {
	Start(Box<Order>),
	/// 不下载了。
	Cancel,
}

/// 子进程对主程序说的。
#[derive(Clone, Debug, Serialize, Deserialize)]
pub enum Said {
	/// 最新的一版，可能不比现在的新。
	Found(Option<Release>),
	/// 没能检查，后面是原因。
	Trouble(String),
	/// 到了哪一步。
	Stage(Status),
	/// 下载了多少，0 到 1。
	Progress(f64),
	Canceled,
	/// 安装包没有通过核对。
	Refused,
	/// 没能下载，后面是原因。
	Broken(String),
	/// 安装程序启动了，会让主程序退出。
	Started,
	/// 用户没有答应管理员确认。
	Declined,
	/// 安装程序启动不了，后面是原因。
	Stuck(String),
}

fn say(said: &Said) {
	let mut output = std::io::stdout().lock();
	let _ = writeln!(output, "{}", serde_json::to_string(said).expect("只有文字和数"));
	let _ = output.flush();
}

type Found<T> = Result<T, String>;

/// 各种东西从哪里取。
struct Places {
	/// 镜像，编译时没有给就不用。
	mirror: Option<String>,
	/// 仓库网页。
	web: String,
	/// 仓库的接口。
	api: String,
	/// 按标签直接读仓库里的文件。
	raw: String,
}

impl Places {
	fn new(rehearsal: Option<&Rehearsal>) -> Self {
		let real = |base: &str| Self { mirror: option_env!("PARTITA_DOWNLOAD_BASE").map(str::to_owned).filter(|base| !base.is_empty()), web: format!("https://github.com{base}"), api: format!("https://api.github.com/repos{base}"), raw: format!("https://raw.githubusercontent.com{base}") };
		rehearsal.map_or_else(|| real("/mizepeng/partita"), |r| Self { mirror: Some(format!("{}/mirror", r.base)), web: format!("{}/web", r.base), api: format!("{}/api", r.base), raw: format!("{}/raw", r.base) })
	}

	fn download(&self, tag: &str, name: &str) -> String {
		format!("{}/releases/download/{tag}/{name}", self.web)
	}
}

struct Finder<'a> {
	client: Client,
	places: Places,
	key: Key<'a>,
	current: Version,
}

/// 状态码不是成功时的说法。
fn refused(answer: &Answer) -> String {
	words::server_refused(format!("{} {}", answer.status, answer.words).trim())
}

/// 镜像清单里签名盖住的文字，和发布脚本 `Get-ManifestPayload` 一致，不依赖 JSON 的排版。
fn payload(version: &str, size: u64, sha256: &str, changes: &str) -> String {
	format!("Partita/updates/v1\n{version}\n{size}\n{sha256}\n{changes}")
}

/// 只有中文界面取更新内容，更新日志没有英文的。
fn shows_notes() -> bool {
	text::language() == Language::Chinese
}

impl Finder<'_> {
	fn get(&self, url: &str, headers: &str) -> Found<Answer> {
		let answer = self.client.send(Verb::Get, url, headers, PATIENCE).map_err(|error| error.message())?;
		if answer.ok() { Ok(answer) } else { Err(refused(&answer)) }
	}

	fn latest(&self, manual: bool) -> Found<Option<Release>> {
		if let Some(base) = &self.places.mirror {
			match self.read_mirror(base) {
				Ok(release) => return Ok(Some(release)),
				Err(error) => log(format_args!("镜像上的更新清单不可用，改用 GitHub：{error}")),
			}
		}
		let page = match self.read_page() {
			Ok(page) => page,
			Err(error) => {
				log(format_args!("从发行版页面取最新版本失败，改用 GitHub 接口：{error}"));
				return self.read_interface();
			}
		};
		let lagging = manual && page.version <= self.current;
		if page.notes.is_some() && !lagging {
			return Ok(Some(page));
		}
		match self.read_interface() {
			Ok(Some(found)) if found.version >= page.version => {
				if found.version > page.version {
					log(format_args!("GitHub 接口给出的 {} 比发行版页面的 {} 新，以接口为准", found.tag, page.tag));
				}
				Ok(Some(found))
			}
			Ok(found) => {
				log(format_args!("GitHub 接口给出的 {} 比发行版页面的 {} 旧，以页面为准", found.map_or_else(|| "（没有）".into(), |f| f.tag), page.tag));
				Ok(Some(page))
			}
			Err(error) => {
				log(format_args!("没能向 GitHub 接口核对，以发行版页面为准：{error}"));
				Ok(Some(page))
			}
		}
	}

	/// 镜像上签过名的清单。清单不能指定下载地址，地址按固定的写法拼。
	fn read_mirror(&self, base: &str) -> Found<Release> {
		let url = format!("{base}/releases/latest.json");
		let (sender, receiver) = channel();
		// 每一步各自有时限，加起来可能很久，所以另开线程，到时候就不等了。
		std::thread::spawn(move || {
			let body = client().map_err(|error| error.message()).and_then(|client| {
				let answer = client.send(Verb::Get, &url, "Cache-Control: no-cache\r\nAccept: application/json\r\n", MANIFEST.1).map_err(|error| error.message())?;
				if answer.ok() { answer.body(MANIFEST.0).map_err(|error| error.to_string()) } else { Err(refused(&answer)) }
			});
			let _ = sender.send(body);
		});
		let body = receiver.recv_timeout(Duration::from_secs(MANIFEST.1.into())).map_err(|_| "超时".to_owned())??;
		self.read_manifest(base, &body)
	}

	fn read_manifest(&self, base: &str, body: &[u8]) -> Found<Release> {
		let bad = || "清单字段无效或版本低于当前版本".to_owned();
		let root: Value = serde_json::from_slice(body).map_err(|error| error.to_string())?;
		let word = |name: &str| root.get(name).and_then(Value::as_str).ok_or_else(bad);
		let (number, hash, changes) = (word("version")?, word("sha256")?, word("changelog")?);
		let size = root.get("size").and_then(Value::as_u64).filter(|&size| size > 0).ok_or_else(bad)?;
		let version = Version::parse(number).filter(|v| v.to_string() == number && *v >= self.current).ok_or_else(bad)?;
		if hash.len() != 64 || !hash.bytes().all(|b| b.is_ascii_hexdigit()) || changes.trim().is_empty() {
			return Err(bad());
		}
		let signature = digest::unbase64(word("signature")?).ok_or_else(bad)?;
		if !verify::stamped(&self.key, &payload(number, size, hash, changes), &signature) {
			return Err("清单签名无效".into());
		}
		let (tag, name) = (format!("v{number}"), format!("{}{number}.exe", PREFIXES[0]));
		let notes = if shows_notes() && version > self.current { notes::from_changelog(changes, self.current, version).ok_or("清单里没有这一版的更新日志")? } else { String::new() };
		log(format_args!("镜像上最新的是 {tag}，安装包 {name}"));
		Ok(Release { version, notes: Some(notes), url: format!("{base}/releases/{number}/{name}"), size, sha256: Some(hash.to_owned()), backup: Some(self.places.download(&tag, &name)), tag, name })
	}

	/// 发行版页面，不占接口每小时 60 次的匿名额度。版本号取自跳转后的地址，安装包的地址按固定的命名拼。
	fn read_page(&self) -> Found<Release> {
		let landed = self.get(&format!("{}/releases/latest", self.places.web), "")?.url;
		let (tag, version) = tag_of(&landed).ok_or_else(|| format!("发行版页面跳转到了意料之外的地址：{landed}"))?;
		let mut missing = Vec::new();
		for prefix in PREFIXES {
			let name = format!("{prefix}{version}.exe");
			let url = self.places.download(&tag, &name);
			let answer = self.client.send(Verb::Head, &url, "", PATIENCE).map_err(|error| error.message())?;
			if !answer.ok() {
				missing.push(format!("{name}（{} {}）", answer.status, answer.words));
				continue;
			}
			let size = answer.length.ok_or_else(|| format!("取不到 {tag} 安装包 {name} 的大小"))?;
			// 不比现在新的用不到更新内容，不去读。
			let newer = version > self.current;
			let notes = if newer && shows_notes() { self.changelog_at(&tag, version) } else { Some(String::new()) };
			log(format_args!("发行版页面上最新的是 {tag}，安装包 {name}，{size} 字节{}", if notes.is_none() { "，取不到更新内容" } else { "" }));
			return Ok(Release { version, tag, notes, name, url, size, sha256: None, backup: None });
		}
		Err(format!("{tag} 的安装包不存在或无法访问：{}", missing.join("、")))
	}

	/// 这个标签下的更新日志，读不到就算了，不耽误更新。
	fn changelog_at(&self, tag: &str, version: Version) -> Option<String> {
		let text = self.get(&format!("{}/{tag}/docs/CHANGELOG.md", self.places.raw), "").and_then(|answer| answer.body(MOST).map_err(|error| error.to_string()));
		match text {
			Ok(text) => {
				let notes = notes::from_changelog(&String::from_utf8_lossy(&text), self.current, version);
				if notes.is_none() {
					log(format_args!("{tag} 的更新日志里没有 {version} 这一版"));
				}
				notes
			}
			Err(error) => {
				log(format_args!("读取 {tag} 的更新日志失败：{error}"));
				None
			}
		}
	}

	fn ask_interface(&self, path: &str) -> Found<Value> {
		let answer = self.client.send(Verb::Get, &format!("{}{path}", self.places.api), "Accept: application/vnd.github+json\r\n", PATIENCE).map_err(|error| error.message())?;
		if matches!(answer.status, 403 | 429) {
			// 匿名额度用完了，写明什么时候恢复。
			let resets = answer.named("X-RateLimit-Reset").and_then(|text| text.trim().parse().ok()).and_then(|seconds| crate::moment::Moment::from_unix(seconds).local());
			let detail = format!("{} {}{}", answer.status, answer.words, resets.map_or_else(String::new, |at| words::rate_limit_resets_at(&at.clock())));
			return Err(words::git_hub_rate_limited(&detail));
		}
		if !answer.ok() {
			return Err(refused(&answer));
		}
		serde_json::from_slice(&answer.body(MOST).map_err(|error| error.to_string())?).map_err(|error| error.to_string())
	}

	/// GitHub 接口，匿名时同一个出口每小时只有 60 次。
	fn read_interface(&self) -> Found<Option<Release>> {
		let root = self.ask_interface("/releases/latest")?;
		let word = |value: &Value, name: &str| value.get(name).and_then(Value::as_str).unwrap_or_default().to_owned();
		let tag = word(&root, "tag_name");
		let Some(version) = Version::parse(&tag) else {
			return Ok(None);
		};
		let assets = root.get("assets").and_then(Value::as_array).cloned().unwrap_or_default();
		let named = |prefix: &str| assets.iter().find(|asset| word(asset, "name").eq_ignore_ascii_case(&format!("{prefix}{version}.exe")));
		let Some(asset) = PREFIXES.iter().find_map(|prefix| named(prefix)) else {
			return Ok(None);
		};
		let mut notes = String::new();
		if shows_notes() {
			notes = notes::format(&word(&root, "body"));
			if version > self.current {
				notes = self.notes_since(version).unwrap_or(notes);
			}
		}
		let hash = word(asset, "digest");
		let release = Release {
			version,
			notes: Some(notes),
			name: word(asset, "name"),
			url: word(asset, "browser_download_url"),
			size: asset.get("size").and_then(Value::as_u64).unwrap_or(0),
			sha256: hash.get(..7).filter(|head| head.eq_ignore_ascii_case("sha256:")).map(|_| hash[7..].to_owned()),
			backup: None,
			tag,
		};
		log(format_args!("GitHub 接口给出的最新版本是 {}，安装包 {}", release.tag, release.name));
		Ok(Some(release))
	}

	/// 隔了好几个版本时，把每一版的更新内容都列出来。取不到就只列最新的一版。
	fn notes_since(&self, latest: Version) -> Option<String> {
		let all = self.ask_interface("/releases?per_page=30").inspect_err(|error| log(format_args!("读取历次发行说明失败，只列最新一版：{error}"))).ok()?;
		let hidden = |item: &Value, name: &str| item.get(name).and_then(Value::as_bool).unwrap_or(false);
		let sections = all.as_array()?.iter().filter(|item| !hidden(item, "draft") && !hidden(item, "prerelease")).filter_map(|item| {
			let version = Version::parse(item.get("tag_name")?.as_str()?).filter(|v| *v > self.current && *v <= latest)?;
			Some((version, notes::format(item.get("body").and_then(Value::as_str).unwrap_or_default())))
		});
		let sections: Vec<_> = sections.collect();
		(sections.len() > 1).then(|| notes::join(sections))
	}
}

fn client() -> windows::core::Result<Client> {
	Client::new(&format!("MyDesktop/{}", Version::own()))
}

/// 从发行版页面跳转后的地址里取标签和版本。
fn tag_of(url: &str) -> Option<(String, Version)> {
	let path = url.split(['?', '#']).next()?;
	let at = path.to_ascii_lowercase().find(TAG_MARK)?;
	let tag = &path[at + TAG_MARK.len()..];
	// 标签要拼进别的地址，只认普通的字符。
	let plain = tag.bytes().all(|b| b.is_ascii_alphanumeric() || b".-_".contains(&b));
	Some((tag.to_owned(), Version::parse(tag).filter(|_| plain)?))
}

/// 文件多大，和它的 SHA-256。在线安装包只有几 MB，整个读进来。
fn digest_of(file: &Path) -> std::io::Result<(u64, [u8; 32])> {
	let data = std::fs::read(file)?;
	let hash = digest::sha256(&data).ok_or_else(|| std::io::Error::other("算不出摘要"))?;
	Ok((data.len() as u64, hash))
}

/// 下载和安装时出的岔子。
enum Fault {
	Refused(&'static str),
	Broken(String),
}

impl From<std::io::Error> for Fault {
	fn from(error: std::io::Error) -> Self {
		Self::Broken(text::reason(&error))
	}
}

struct Fetcher<'a> {
	client: Client,
	release: &'a Release,
	file: PathBuf,
	rehearsal: Option<&'a Rehearsal>,
}

/// 还没下载完的文件加上这个后缀。
fn partial(file: &Path) -> PathBuf {
	let mut name = file.as_os_str().to_owned();
	name.push(".part");
	name.into()
}

impl Fetcher<'_> {
	/// 取消过管理员确认的安装包还在，也要重新核对。镜像不成就换 GitHub，版本和摘要始终是用户看到的那一份。
	fn prepare(&self) -> Result<(), Fault> {
		if self.file.exists() {
			match self.verify() {
				Err(Fault::Refused(_)) => {}
				done => return done,
			}
		}
		let first = self.download(&self.release.url, if self.release.backup.is_some() { IDLE.0 } else { IDLE.1 }).and_then(|()| self.verify());
		match (first, &self.release.backup) {
			(Err(fault), Some(backup)) => {
				let reason = match fault {
					Fault::Refused(reason) => reason.to_owned(),
					Fault::Broken(reason) => reason,
				};
				log(format_args!("从镜像下载或核对失败，改从 GitHub 下载 {}：{reason}", self.release.tag));
				self.download(backup, IDLE.1)?;
				self.verify()
			}
			(done, _) => done,
		}
	}

	/// 没通过的安装包删掉。
	fn verify(&self) -> Result<(), Fault> {
		say(&Said::Stage(Status::Verifying));
		let verdict = if self.rehearsal.is_some_and(|r| r.fake) {
			let (size, hash) = digest_of(&self.file)?;
			let good = size == self.release.size && self.release.sha256.as_ref().is_none_or(|h| h.eq_ignore_ascii_case(&digest::hex(&hash))) && !std::fs::read(&self.file)?.starts_with(b"BAD");
			if good { Ok(()) } else { Err("假的安装包没有通过") }
		} else {
			verify::installer(&self.file, self.release)?
		};
		verdict.map_err(|reason| {
			log(format_args!("安装包 {} 没有通过核对：{reason}", self.release.name));
			let _ = std::fs::remove_file(&self.file);
			Fault::Refused(reason)
		})
	}

	fn download(&self, url: &str, idle: u32) -> Result<(), Fault> {
		say(&Said::Stage(Status::Downloading));
		let broken = |error: windows::core::Error| Fault::Broken(error.message());
		if let Some(folder) = self.file.parent() {
			std::fs::create_dir_all(folder)?;
		}
		let total = self.release.size;
		let mut answer = self.client.send(Verb::Get, url, "", idle).map_err(broken)?;
		if !answer.ok() {
			return Err(Fault::Broken(refused(&answer)));
		}
		if total == 0 || answer.length.is_some_and(|length| length != total) {
			return Err(Fault::Refused("安装包大小与发布记录不符"));
		}
		let part = partial(&self.file);
		let result = (|| {
			let mut target = std::fs::File::create(&part)?;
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

	/// 安装程序要管理员权限，系统会弹出确认。它会先让主程序退出，装完再启动。
	fn launch(&self) -> Said {
		if let Some(rehearsal) = self.rehearsal {
			log(format_args!("自动检查，当作启动了 {} {SILENT}", self.file.display()));
			return match rehearsal.ending {
				Ending::Started => Said::Started,
				Ending::Declined => Said::Declined,
				Ending::Stuck => Said::Stuck("替身".into()),
			};
		}
		let (file, arguments) = (HSTRING::from(self.file.as_path()), HSTRING::from(SILENT));
		let mut info = SHELLEXECUTEINFOW {
			cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
			fMask: SEE_MASK_NOASYNC | SEE_MASK_FLAG_NO_UI,
			lpFile: PCWSTR(file.as_ptr()),
			lpParameters: PCWSTR(arguments.as_ptr()),
			nShow: SW_SHOWNORMAL.0,
			..Default::default()
		};
		match unsafe { ShellExecuteExW(&mut info) } {
			Ok(()) => Said::Started,
			Err(error) if error.code() == ERROR_CANCELLED.to_hresult() => Said::Declined,
			Err(error) => Said::Stuck(error.message()),
		}
	}
}

/// 开始启动安装程序以后就不能再取消，主程序不在了也要做完。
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
	let part = if let Errand::Install(release) = &order.errand { Some(partial(&order.folder.join(&release.name))) } else { None };
	std::thread::spawn(move || {
		// 要取消，或者主程序不在了：马上停下，下载到一半的删掉。
		let canceled = lines.map_while(Result::ok).any(|line| matches!(serde_json::from_str(&line), Ok(Sent::Cancel)));
		let committed = COMMITTED.lock().expect("不会在拿着时出错");
		if *committed {
			return;
		}
		if let Some(part) = part {
			let _ = std::fs::remove_file(part);
		}
		if canceled {
			say(&Said::Canceled);
		}
		std::process::exit(0);
	});
	let client = client()?;
	match &order.errand {
		Errand::Check { manual } => {
			let key = rehearsal.and_then(|r| r.key.as_deref()).map_or(Key::Publisher, Key::Made);
			let finder = Finder { client, places: Places::new(rehearsal), key, current: Version::own() };
			say(&finder.latest(*manual).map_or_else(Said::Trouble, Said::Found));
		}
		Errand::Install(release) => {
			let fetcher = Fetcher { client, release, file: order.folder.join(&release.name), rehearsal };
			let done = fetcher.prepare();
			let mut committed = COMMITTED.lock().expect("不会在拿着时出错");
			*committed = true;
			drop(committed);
			match done {
				Ok(()) => {
					say(&Said::Stage(Status::Installing));
					say(&fetcher.launch());
				}
				Err(Fault::Refused(reason)) => {
					log(format_args!("{} 的安装包不能用：{reason}", release.tag));
					say(&Said::Refused);
				}
				Err(Fault::Broken(reason)) => say(&Said::Broken(reason)),
			}
		}
	}
	Ok(())
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn versions_are_compared_by_number() {
		let version = |text| Version::parse(text);
		assert_eq!(version("v1.26.1"), Some(Version(1, 26, 1)));
		assert_eq!(version("1.26"), Some(Version(1, 26, 0)));
		assert_eq!(version("1.26.1.9"), Some(Version(1, 26, 1)));
		assert_eq!([version("1"), version("1.2.3.4.5"), version("1.x"), version("")], [None; 4]);
		assert!(version("1.10.0") > version("1.9.9"));
	}

	#[test]
	fn only_release_pages_name_a_tag() {
		assert_eq!(tag_of("https://github.com/mizepeng/partita/releases/tag/v1.26.1"), Some(("v1.26.1".into(), Version(1, 26, 1))));
		// 仓库改过名也找得到。
		assert_eq!(tag_of("https://github.com/别人/新名字/Releases/Tag/1.2.3?a=b").map(|t| t.0).as_deref(), Some("1.2.3"));
		assert_eq!(tag_of("https://github.com/mizepeng/partita/releases"), None);
		assert_eq!(tag_of("https://github.com/login"), None);
		assert_eq!(tag_of("https://github.com/a/b/releases/tag/v1.2.3/../x"), None);
	}

	#[test]
	fn a_manifest_needs_every_field() {
		let finder = Finder { client: client().unwrap(), places: Places::new(None), key: Key::Publisher, current: Version(1, 26, 0) };
		let read = |change: &dyn Fn(&mut Value)| {
			let mut root = serde_json::json!({ "version": "1.26.1", "size": 5, "sha256": "ab".repeat(32), "changelog": "## 1.26.1\n- 修复：甲", "signature": "AAAA" });
			change(&mut root);
			finder.read_manifest("https://镜像", &serde_json::to_vec(&root).unwrap()).unwrap_err()
		};
		// 字段都对，只差签名。
		assert_eq!(read(&|_| {}), "清单签名无效");
		let bad = "清单字段无效或版本低于当前版本";
		for (name, value) in [("version", "1.25.2"), ("version", "1.26"), ("version", "v1.26.1"), ("version", "01.26.1"), ("sha256", "ab"), ("changelog", " "), ("signature", "不是")] {
			assert_eq!(read(&|root| root[name] = value.into()), bad, "{name} 是 {value}");
		}
		assert_eq!(read(&|root| root["size"] = 0.into()), bad);
		assert_eq!(read(&|root| root["size"] = "5".into()), bad);
		assert_eq!(read(&|root| _ = root.as_object_mut().unwrap().remove("signature")), bad);
	}

	#[test]
	fn unfinished_downloads_are_kept_apart() {
		assert_eq!(partial(Path::new(r"D:\更新\甲.exe")), Path::new(r"D:\更新\甲.exe.part"));
	}
}
