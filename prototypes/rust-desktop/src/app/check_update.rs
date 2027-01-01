//! 在隔离桌面上检查自动更新。全都从本机的替身服务器取，清单用现做的密钥签，安装包是假的，也不启动安装程序。

use std::io::{BufRead, BufReader, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::{Mutex, OnceLock};

use windows::Win32::Security::Cryptography::{
	BCRYPT_KEY_HANDLE, BCRYPT_PAD_PKCS1, BCRYPT_PKCS1_PADDING_INFO, BCRYPT_RSA_ALG_HANDLE, BCRYPT_RSAPUBLIC_BLOB, BCRYPT_SHA256_ALGORITHM, BCryptExportKey, BCryptFinalizeKeyPair, BCryptGenerateKeyPair, BCryptSignHash,
};

use super::check::*;
use super::check_preview::change;
use super::check_settings::{finds, look, shows, tap};
use super::*;
use crate::digest;
use crate::edition::Version;
use crate::panel::Sent;
use crate::text::settings as t;
use crate::text::switch as swap;
use crate::ui::window::Probe;
use crate::update::{Ending, RELEASES, Rehearsal, Status};

/// 替身服务器上现在有什么。镜像和 GitHub 各有一份 Rust 版的清单，经典版的清单只在镜像上。
pub(super) struct Scene {
	/// 两处 Rust 版清单上的版本，空的是没有清单，回答 404。
	pub(super) mirror: Option<&'static str>,
	pub(super) github: Option<&'static str>,
	/// 清单里召回的版本。
	pub(super) recalled: &'static [&'static str],
	/// 经典版的清单和发行版页面上的版本。
	pub(super) classic: Option<&'static str>,
	pub(super) page: Option<&'static str>,
	/// 清单签完以后又改过。
	pub(super) forged: bool,
	/// 镜像上的清单用经典版的开头签名，冒充 Rust 版。
	pub(super) crossed: bool,
	/// 镜像和 GitHub 上的安装包是好的。
	pub(super) good: (bool, bool),
	/// 安装包里写的是另一版的产品名称，清单上的摘要对得上，只有产品名称能看出来。
	pub(super) posing: bool,
	/// 安装包慢慢地给。
	pub(super) slow: bool,
	/// 服务器出错，不是没有。
	pub(super) broken: bool,
}

impl Scene {
	/// 什么都正常。
	pub(super) const fn plain() -> Self {
		Self { mirror: Some(NEW), github: Some(NEW), recalled: &[], classic: Some(CLASSIC), page: Some(CLASSIC), forged: false, crossed: false, good: (true, true), posing: false, slow: false, broken: false }
	}
}

static SCENE: Mutex<Scene> = Mutex::new(Scene::plain());

/// 收到过的请求。
static ASKED: Mutex<Vec<String>> = Mutex::new(Vec::new());

pub(super) static SERVER: OnceLock<Rehearsal> = OnceLock::new();

pub(super) const NEW: &str = "9.9.9";
pub(super) const CLASSIC: &str = "1.29.0";
/// 检查时当作正在运行这个版本，见 [`crate::edition::pretend`]。
pub const CURRENT: &str = "2.0.0";
const LOG: &str = "# 更新日志\n\n## 9.9.9（2027-01-01）\n- 新增：替身的甲\n- 修复：替身的乙\n## 9.9.8（2026-12-31）\n- 改进：替身的丙\n## 2.0.0（2026-12-25）\n- 新增：旧的\n";
const SIZE: usize = 3 << 20;

/// 假的安装包，第一行是产品名称和版本。
fn setup(product: &str, version: &str, good: bool) -> Vec<u8> {
	let mut data = format!("{product}/{version}\n").into_bytes();
	data.resize(SIZE, if good { 0 } else { 1 });
	data
}

/// 现做的密钥，只用来签替身的清单。
struct Signer(BCRYPT_KEY_HANDLE);

// 句柄谁拿着都能用，签名时有锁。
unsafe impl Send for Signer {}

impl Signer {
	fn new() -> Result<Self> {
		let mut key = BCRYPT_KEY_HANDLE::default();
		unsafe {
			BCryptGenerateKeyPair(BCRYPT_RSA_ALG_HANDLE, &mut key, 2048, 0).ok()?;
			BCryptFinalizeKeyPair(key, 0).ok()?;
		}
		Ok(Self(key))
	}

	fn public(&self) -> Result<Vec<u8>> {
		let (mut blob, mut length) = (vec![0; 1024], 0);
		unsafe { BCryptExportKey(self.0, None, BCRYPT_RSAPUBLIC_BLOB, Some(&mut blob), &mut length, 0) }.ok()?;
		blob.truncate(length as usize);
		Ok(blob)
	}

	fn sign(&self, text: &str) -> Vec<u8> {
		let hash = digest::sha256(text.as_bytes()).expect("算得出");
		let padding = BCRYPT_PKCS1_PADDING_INFO { pszAlgId: BCRYPT_SHA256_ALGORITHM };
		let (mut out, mut length) = (vec![0; 256], 0);
		let _ = unsafe { BCryptSignHash(self.0, Some((&raw const padding).cast()), &hash, Some(&mut out), &mut length, BCRYPT_PAD_PKCS1) };
		out
	}
}

fn base64(data: &[u8]) -> String {
	const LETTERS: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
	data.chunks(3)
		.flat_map(|three| {
			let bits = three.iter().fold(0u32, |all, &b| all << 8 | u32::from(b)) << (8 * (3 - three.len()));
			(0..4).map(move |i| if i <= three.len() { LETTERS[(bits >> (18 - 6 * i) & 63) as usize] as char } else { '=' })
		})
		.collect()
}

fn respond(mut stream: TcpStream, signer: &Mutex<Signer>) -> std::io::Result<()> {
	let mut reader = BufReader::new(stream.try_clone()?);
	let mut first = String::new();
	reader.read_line(&mut first)?;
	for line in reader.lines() {
		if line?.is_empty() {
			break;
		}
	}
	let mut words = first.split(' ');
	let (verb, path) = (words.next().unwrap_or_default().to_owned(), words.next().unwrap_or_default().to_owned());
	ASKED.lock().expect("不会在拿着时出错").push(format!("{verb} {path}"));
	let base = &SERVER.get().expect("已经开始").base;
	let (mut status, mut more, mut slow) = (200, String::new(), false);
	let body: Vec<u8> = {
		let scene = SCENE.lock().expect("不会在拿着时出错");
		let sign = |text: &str| base64(&signer.lock().expect("不会在拿着时出错").sign(text));
		let changes = if scene.forged { LOG.replace("替身的甲", "被人改过") } else { LOG.to_owned() };
		let product = |rust: bool| if rust != scene.posing { "Partita Rust" } else { "Partita" };
		let manifest = |rust: bool, number: &str| {
			let hash = digest::hex(&digest::sha256(&setup(product(rust), number, true)).expect("算得出")).to_lowercase();
			let text = if rust && !scene.crossed { format!("Partita/rust/v1\n{number}\n{SIZE}\n{hash}\n{}\n{LOG}", scene.recalled.join(",")) } else { format!("Partita/updates/v1\n{number}\n{SIZE}\n{hash}\n{LOG}") };
			let mut root = serde_json::json!({ "version": number, "size": SIZE, "sha256": hash, "changelog": changes, "signature": sign(&text) });
			if rust {
				root["recalled"] = serde_json::json!(scene.recalled);
			}
			root.to_string().into_bytes()
		};
		// 安装包的地址里写着哪一版。
		let package = |path: &str| {
			let name = path.rsplit('/').next()?.strip_suffix(".exe")?;
			let (rust, number) = name.strip_prefix("Partita-Rust-Setup-").map(|n| (true, n)).or_else(|| Some((false, name.strip_prefix("Partita-Setup-")?)))?;
			let (folder, tag) = if rust { (format!("rust/{number}"), format!("rust-v{number}")) } else { (number.to_owned(), format!("v{number}")) };
			let good = if path == format!("/mirror/releases/{folder}/{name}.exe") { scene.good.0 } else if path == format!("/web/releases/download/{tag}/{name}.exe") { scene.good.1 } else { return None };
			Some(setup(product(rust), number, good))
		};
		let found = match path.as_str() {
			_ if scene.broken => None,
			"/mirror/releases/rust/latest.json" => scene.mirror.map(|number| manifest(true, number)),
			"/web/releases/download/rust/latest.json" => scene.github.map(|number| manifest(true, number)),
			"/mirror/releases/latest.json" => scene.classic.map(|number| manifest(false, number)),
			"/web/releases/latest" => scene.page.map(|number| {
				status = 302;
				more = format!("Location: {base}/web/releases/tag/v{number}\r\n");
				Vec::new()
			}),
			path if path.starts_with("/web/releases/tag/") => Some(b"<html></html>".to_vec()),
			path => package(path).inspect(|_| slow = scene.slow),
		};
		found.unwrap_or_else(|| {
			status = if scene.broken { 500 } else { 404 };
			Vec::new()
		})
	};
	let reason = match status {
		200 => "OK",
		302 => "Found",
		404 => "Not Found",
		_ => "Internal Server Error",
	};
	write!(stream, "HTTP/1.1 {status} {reason}\r\nContent-Length: {}\r\nConnection: close\r\n{more}\r\n", body.len())?;
	for part in body.chunks(64 << 10) {
		stream.write_all(part)?;
		if slow {
			std::thread::sleep(std::time::Duration::from_millis(50));
		}
	}
	Ok(())
}

/// 开一个替身服务器，只开一次。
pub(super) fn serve() -> Result<()> {
	let signer = Signer::new()?;
	let key = signer.public()?;
	let listener = TcpListener::bind("127.0.0.1:0").map_err(failed)?;
	let base = format!("http://{}", listener.local_addr().map_err(failed)?);
	let signer: &'static Mutex<Signer> = Box::leak(Box::new(Mutex::new(signer)));
	std::thread::spawn(move || {
		for stream in listener.incoming().flatten() {
			std::thread::spawn(move || respond(stream, signer));
		}
	});
	let _ = SERVER.set(Rehearsal { base, key: Some(key), fake: true, spoiled: false, ending: Ending::Running });
	Ok(())
}

pub fn prepare_update(root: &Path) -> Result<Takeover> {
	serve()?;
	prepare_with(root, false, |_| {})
}

/// 换一种情况，之前收到的请求不算。
pub(super) fn scene(change: impl FnOnce(&mut Scene)) {
	change(&mut SCENE.lock().expect("不会在拿着时出错"));
	ASKED.lock().expect("不会在拿着时出错").clear();
}

pub(super) fn asked(path: &str) -> bool {
	ASKED.lock().expect("不会在拿着时出错").iter().any(|a| a.contains(path))
}

pub(super) fn sketch(app: &App, name: &str) {
	if let Some(folder) = &app.sketches {
		app.tell_panel(Sent::Probe(Probe::Sketch(folder.join(format!("更新-{name}.png")))));
	}
}

fn status(app: &App) -> Status {
	app.updates.view.status
}

pub(super) fn text_line(app: &App, words: &str) -> bool {
	shows(app, &format!("文字：{words}"))
}

/// 这个文件夹里剩下什么。
/// 删掉放安装包的文件夹。上一步的子进程刚结束时安装包可能还占着，没删掉的话下一步会直接用它，所以要等到真的删掉。
pub(super) fn sweep(folder: &Path) -> Result<()> {
	let until = now() + 2.0;
	loop {
		match std::fs::remove_dir_all(folder) {
			Err(error) if error.kind() != std::io::ErrorKind::NotFound => {
				if now() > until {
					return Err(failed(error));
				}
				std::thread::sleep(std::time::Duration::from_millis(10));
			}
			_ => return Ok(()),
		}
	}
}

pub(super) fn left(folder: &Path) -> Vec<String> {
	std::fs::read_dir(folder).map(|all| all.flatten().map(|f| f.file_name().to_string_lossy().into_owned()).collect()).unwrap_or_default()
}

pub(super) fn ending(app: &mut App, ending: Ending) {
	app.updates.rehearsal.as_mut().expect("用着替身").ending = ending;
}

fn stamped(app: &App) -> bool {
	desk(app).settings.last_update_check.as_deref().and_then(crate::moment::Moment::parse).is_some_and(|at| crate::moment::Moment::now().since(at) < 60)
}

/// 点检查更新。
fn check_now(app: &mut App) -> Result<()> {
	tap(app, t::check_update())
}

/// 到了自动检查的时候，上一次是很久以前。
fn due(app: &mut App) -> Result<()> {
	app.notices.clear();
	change(app, |s| s.last_update_check = Some("2026-12-01T08:00:00+08:00".into()))?;
	app.updates.due = Some(crate::metrics::now());
	Ok(())
}

pub fn updating() -> VecDeque<Step> {
	let check = Step::Check;
	let act = Step::Do;
	let mut steps = VecDeque::new();
	steps.extend(settled());
	steps.extend([
		check("原型平时不自动检查", |a| a.updates.due.is_none() && a.updates.rehearsal.is_none() && Version::own().to_string() == CURRENT, 1.0),
		act("到了自动检查的时候", |a| {
			a.updates.rehearsal = SERVER.get().cloned();
			let folder = a.update_folder();
			std::fs::create_dir_all(&folder).map_err(failed)?;
			std::fs::write(folder.join("以前的.exe"), "旧").map_err(failed)?;
			a.updates.due = Some(crate::metrics::now());
			Ok(())
		}),
		check("清掉以前的安装包，一小时后再看", |a| left(&a.update_folder()).is_empty() && a.updates.due.is_some_and(|due| due - crate::metrics::now() > 3500.0), 3.0),
		check("弹出有新版本的通知，记下检查的时间", |a| a.notices.last().is_some_and(|n| *n == (t::update_notification_title(NEW), t::update_notification_body(CURRENT))) && stamped(a), 5.0),
		check("只问了镜像上 Rust 版自己的清单，没有问经典版的，也没有问 GitHub", |_| asked("/mirror/releases/rust/latest.json") && !asked("/mirror/releases/latest.json") && !asked("/web"), 1.0),
		act("再到点，离上次不满一天", |a| {
			NOTED.set(a.updates.jobs);
			a.updates.due = Some(crate::metrics::now());
			Ok(())
		}),
		Step::Wait(0.3),
		check("不检查", |a| a.updates.jobs == NOTED.get(), 1.0),
		act("点通知", |a| {
			a.notice_clicked()?;
			look(a)
		}),
		check("打开关于页，重新检查一次", |a| a.updates.jobs == NOTED.get() + 1 && text_line(a, &t::update_found(NEW)), 5.0),
		check("写着版本和每一版的更新内容，写明是 Rust 版", |a| {
			text_line(a, &t::update_version_title(NEW, CURRENT)) && text_line(a, "9.9.9 版") && text_line(a, "新增功能") && text_line(a, "替身的甲") && text_line(a, "9.9.8 版") && text_line(a, "替身的丙") && !finds(a, |l| l.contains("旧的")) && text_line(a, &t::version_label(CURRENT))
		}, 3.0),
		act("跳过这个版本", |a| {
			sketch(a, "有新版本");
			tap(a, t::skip_update())?;
			look(a)
		}),
		check("记在 Rust 版自己的字段里，值是版本号，卡片收起", |a| desk(a).settings.skipped_rust_version.as_deref() == Some(NEW) && text_line(a, &t::update_skipped(NEW)) && !finds(a, |l| l == format!("{}：按钮", t::install_update())), 3.0),
		act("过了一天，又到点", due),
		check("查过了", stamped, 5.0),
		check("跳过的版本不再提示", |a| a.notices.is_empty() && status(a) == Status::Idle, 1.0),
		act("正在用的这一版被召回，新版本是好的", |a| {
			scene(|s| s.recalled = &[CURRENT]);
			due(a)
		}),
		check("跳过了也照样提示，说请更新到新版本", |a| a.notices.last().is_some_and(|n| n.0 == swap::recalled_title() && n.1.starts_with(&swap::recalled(Version(2, 0, 0), Version(9, 9, 9)))) && status(a) == Status::Available, 5.0),
		act("看一眼", |a| {
			sketch(a, "召回");
			look(a)
		}),
		check("关于页上写着这一版有问题，能更新", |a| text_line(a, &swap::recalled(Version(2, 0, 0), Version(9, 9, 9))) && shows(a, &format!("{}：按钮", t::install_update())), 3.0),
		act("新版本也被召回", |a| {
			scene(|s| s.recalled = &[CURRENT, NEW]);
			a.updates.view = Default::default();
			due(a)
		}),
		check("说还没有修好的，可以换回经典版，不提供新版本", |a| a.notices.last().is_some_and(|n| n.1.starts_with(&swap::recalled_without_fix(Version(2, 0, 0)))) && a.updates.view.release.is_none(), 5.0),
		act("看一眼", |a| {
			sketch(a, "召回还没修好");
			look(a)
		}),
		check("关于页上说了，也有换回经典版的按钮", |a| text_line(a, &swap::recalled_without_fix(Version(2, 0, 0))) && shows(a, &format!("{}：按钮", swap::button())), 3.0),
		act("只有新版本被召回，自己点检查", |a| {
			scene(|s| s.recalled = &[NEW]);
			check_now(a)?;
			look(a)
		}),
		check("不提供有问题的新版本，说现在的不受影响", |a| status(a) == Status::Idle && a.updates.recall.is_none() && text_line(a, &swap::newest_paused(Version(9, 9, 9), Version(2, 0, 0))), 5.0),
		act("恢复正常，自己点检查更新", |a| {
			scene(|s| s.recalled = &[]);
			check_now(a)?;
			look(a)
		}),
		check("跳过的照样显示", |a| text_line(a, &t::update_found(NEW)) && shows(a, &format!("{}：按钮", t::skip_update())), 5.0),
		act("立即更新，下载得很慢", |a| {
			scene(|s| s.slow = true);
			tap(a, t::install_update())
		}),
		check("进度在走", |a| status(a) == Status::Downloading && a.updates.view.progress > 0.2, 5.0),
		act("看一眼", |a| {
			sketch(a, "下载中");
			look(a)
		}),
		check("显示下载了多少，检查更新和换回经典版都不能点", |a| text_line(a, &t::update_downloading(NEW)) && finds(a, |l| l.ends_with(" / 3.0 MB")) && shows(a, &format!("×{}：按钮", t::check_update())) && shows(a, &format!("×{}：按钮", swap::button())), 2.0),
		act("取消", |a| tap(a, text::cancel())),
		check("停下，下载到一半的删掉", |a| status(a) == Status::Available && a.updates.view.message.as_deref() == Some(t::update_download_canceled()) && left(&a.update_folder()).is_empty(), 3.0),
		act("再点，下载完以后管理员确认点了否，安装程序以 2 结束", |a| {
			scene(|s| s.slow = false);
			ending(a, Ending::Exit(2));
			tap(a, t::install_update())
		}),
		check("可以再点一次，安装包留着", |a| status(a) == Status::Available && a.updates.view.message.as_deref() == Some(t::update_install_canceled()) && left(&a.update_folder()) == ["Partita-Rust-Setup-9.9.9.exe"], 5.0),
		act("再点，安装程序以 7 结束", |a| {
			scene(|_| {});
			ending(a, Ending::Exit(7));
			tap(a, t::install_update())
		}),
		check("说没有装完和代码，不停在安装程序已启动，也不重新下载", |a| status(a) == Status::Failed && a.updates.view.message == Some(swap::installer_exited(7)) && !asked(".exe"), 5.0),
		act("再点，安装程序启动不了", |a| {
			ending(a, Ending::Stuck);
			tap(a, t::install_update())
		}),
		check("说原因", |a| status(a) == Status::Failed && a.updates.view.message == Some(t::update_installer_failed("替身")) && !asked(".exe"), 5.0),
		act("看一眼", look),
		check("后面跟着发行版页面的链接，还能再试", |a| finds(a, |l| l.contains(t::open_releases_page())) && shows(a, &format!("{}：按钮", t::install_update())), 3.0),
		act("启动以前安装包被别的程序改了", |a| {
			a.updates.rehearsal.as_mut().expect("用着替身").spoiled = true;
			tap(a, t::install_update())
		}),
		check("再核对一次就发现了，不启动", |a| status(a) == Status::Failed && a.updates.view.message.as_deref() == Some(t::update_signature_failed()), 5.0),
		act("镜像上的安装包是坏的", |a| {
			scene(|s| s.good.0 = false);
			a.updates.rehearsal.as_mut().expect("用着替身").spoiled = false;
			ending(a, Ending::Running);
			sweep(&a.update_folder())?;
			tap(a, t::install_update())
		}),
		check("改从 GitHub 下载，启动了安装程序", |a| status(a) == Status::Installing && a.updates.view.message.as_deref() == Some(t::update_installer_started()) && asked("GET /web/releases/download/rust-v9.9.9/"), 5.0),
		act("看一眼", |a| {
			sketch(a, "安装");
			look(a)
		}),
		check("安装时不能再检查", |a| text_line(a, t::update_installer_started()) && shows(a, &format!("×{}：按钮", t::check_update())), 2.0),
		act("当作没装，关掉设置，两边的安装包都写着经典版的产品名称", |a| {
			scene(|s| (s.good, s.posing) = ((true, true), true));
			a.forget_update();
			sweep(&a.update_folder())?;
			a.updates.view.status = Status::Available;
			a.notices.clear();
			a.tell_panel(Sent::Close);
			Ok(())
		}),
		check("关掉了", |a| a.panels.is_empty(), 3.0),
		act("立即更新", |a| {
			a.install_update();
			Ok(())
		}),
		check("没通过核对，弹通知，坏的不留", |a| a.notices.last().is_some_and(|n| *n == (t::update_failed_title().to_owned(), t::update_failed_body(t::update_signature_failed()))) && left(&a.update_folder()).is_empty(), 5.0),
		act("点通知", |a| {
			NOTED.set(a.updates.jobs);
			a.notice_clicked()?;
			look(a)
		}),
		check("关于页上写着原因，没有重新检查", |a| finds(a, |l| l.contains(t::update_signature_failed())) && a.updates.jobs == NOTED.get(), 3.0),
		act("镜像上的清单是经典版的签名，GitHub 上的是好的", |a| {
			scene(|s| (s.posing, s.crossed, s.github) = (false, true, None));
			check_now(a)
		}),
		check("不认，说没有通过核对", |a| status(a) == Status::Failed && a.updates.view.message.as_deref() == Some(t::update_manifest_refused()) && asked("/web/releases/download/rust/latest.json"), 5.0),
		act("两处的清单都被改过", |a| {
			scene(|s| (s.crossed, s.forged, s.github) = (false, true, Some(NEW)));
			check_now(a)
		}),
		check("还是不认", |a| status(a) == Status::Failed && a.updates.view.message.as_deref() == Some(t::update_manifest_refused()), 5.0),
		act("镜像上没有清单", |a| {
			scene(|s| (s.forged, s.mirror) = (false, None));
			check_now(a)
		}),
		check("用 GitHub 上的", |a| status(a) == Status::Available && a.updates.view.release.as_ref().is_some_and(|r| !r.mirrored), 5.0),
		act("装它", |a| {
			scene(|_| {});
			ending(a, Ending::Exit(2));
			tap(a, t::install_update())
		}),
		check("安装包也直接从 GitHub 下载，不再试镜像", |a| status(a) == Status::Available && a.updates.view.message.is_some() && asked("GET /web/releases/download/rust-v9.9.9/") && !asked("/mirror/releases/rust/9.9.9/"), 5.0),
		act("镜像上的比正在用的还旧", |a| {
			scene(|s| s.mirror = Some("2.0.0"));
			check_now(a)
		}),
		check("和正在用的一样新就算数", |a| status(a) == Status::UpToDate && !asked("/web"), 5.0),
		act("两处都没有清单", |a| {
			scene(|s| (s.mirror, s.github) = (None, None));
			check_now(a)
		}),
		check("说没有找到，不说连不上", |a| status(a) == Status::Failed && a.updates.view.message.as_deref() == Some(t::update_manifest_missing()) && a.updates.view.release.is_none(), 5.0),
		act("服务器出错", |a| {
			scene(|s| s.broken = true);
			check_now(a)
		}),
		check("说原因", |a| status(a) == Status::Failed && a.updates.view.message.as_ref().is_some_and(|m| m.contains("500 Internal Server Error")), 5.0),
		act("看一眼", |a| {
			sketch(a, "失败");
			look(a)
		}),
		check("后面跟着发行版页面的链接", |a| finds(a, |l| l.contains(t::open_releases_page())), 2.0),
		act("点它", |a| tap(a, t::open_releases_page())),
		check("打开的是全部发行版，不是经典版的 latest", |a| a.replies.iter().any(|r| r == RELEASES) && !RELEASES.ends_with("latest"), 2.0),
		act("没有更新的版本", |a| {
			scene(|s| (s.broken, s.mirror) = (false, Some(CURRENT)));
			check_now(a)?;
			look(a)
		}),
		check("说已是最新", |a| status(a) == Status::UpToDate && text_line(a, &t::update_up_to_date(CURRENT)), 5.0),
		act("后台查到新版本", |a| {
			scene(|s| *s = Scene::plain());
			change(a, |s| (s.skipped_rust_version, s.last_update_check) = (None, None))?;
			a.updates.due = Some(crate::metrics::now());
			Ok(())
		}),
		check("关于页也显示出来", |a| status(a) == Status::Available, 5.0),
		act("立即更新", |a| {
			scene(|_| {});
			ending(a, Ending::Running);
			tap(a, t::install_update())
		}),
		check("先重新核对是不是最新，再下载安装", |a| status(a) == Status::Installing && asked("rust/latest.json") && a.updates.view.message.as_deref() == Some(t::update_installer_started()), 5.0),
		act("关掉自动检查，到点", |a| {
			a.forget_update();
			a.updates.view = Default::default();
			change(a, |s| (s.auto_check_updates, s.last_update_check) = (false, None))?;
			NOTED.set(a.updates.jobs);
			a.updates.due = Some(crate::metrics::now());
			look(a)
		}),
		Step::Wait(0.3),
		check("不检查，显示尚未检查", |a| a.updates.jobs == NOTED.get() && text_line(a, t::update_never_checked()), 2.0),
		act("换成英文，从托盘检查更新", |a| {
			a.tell_panel(Sent::Close);
			text::set_language(text::Language::English);
			a.probe = Box::leak(format!("choose:{}", text::check_for_updates()).into_boxed_str());
			a.tray_menu(blank(a));
			Ok(())
		}),
		check("打开关于页，查到新版本", |a| a.panels.len() == 1 && status(a) == Status::Available && a.updates.view.release.as_ref().is_some_and(|r| r.notes.as_deref() == Some("")), 5.0),
		act("看一眼", |a| {
			sketch(a, "英文");
			look(a)
		}),
		check("更新内容只有中文，给一个按钮", |a| shows(a, &format!("{}：按钮", t::release_notes_chinese())), 3.0),
		act("点它", |a| tap(a, t::release_notes_chinese())),
		check("打开这一版的页面", |a| a.replies.iter().any(|r| r.ends_with("/releases/tag/rust-v9.9.9")), 2.0),
		act("没有替身时自己点检查更新", |a| {
			NOTED.set(a.updates.jobs);
			a.updates.rehearsal = None;
			check_now(a)?;
			look(a)
		}),
		check("说明这一份不能更新，不联网，也不说有新版本", |a| {
			let alone = a.updates.jobs == NOTED.get() && a.invoked.iter().all(|i| !i.0.starts_with("update"));
			alone && a.updates.view.release.is_none() && text_line(a, t::update_not_installed())
		}, 3.0),
		Step::Quit,
	]);
	steps
}
