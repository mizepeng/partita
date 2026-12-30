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
use crate::panel::Sent;
use crate::text::settings as t;
use crate::ui::window::Probe;
use crate::update::{Ending, RELEASES, Rehearsal, Status, Version};

/// 替身服务器上现在有什么。
struct Scene {
	/// 清单上的版本，空的是没有清单。
	manifest: Option<&'static str>,
	/// 清单签完以后又改过。
	forged: bool,
	/// 发行版页面跳转到哪个标签，空的是打不开。
	page: Option<&'static str>,
	/// 标签下有更新日志。
	changelog: bool,
	/// 接口的状态码。
	api: u16,
	/// 镜像和 GitHub 上的安装包是好的。
	mirror: bool,
	backup: bool,
	/// 安装包慢慢地给。
	slow: bool,
}

static SCENE: Mutex<Scene> = Mutex::new(Scene { manifest: Some(NEW), forged: false, page: Some("v9.9.9"), changelog: true, api: 200, mirror: true, backup: true, slow: false });

/// 收到过的请求。
static ASKED: Mutex<Vec<String>> = Mutex::new(Vec::new());

static SERVER: OnceLock<Rehearsal> = OnceLock::new();

const NEW: &str = "9.9.9";
/// 正在运行的版本。
const CURRENT: &str = env!("CARGO_PKG_VERSION");
const LOG: &str = "# 更新日志\n\n## 9.9.9（2027-01-01）\n- 新增：替身的甲\n- 修复：替身的乙\n## 9.9.8（2026-12-31）\n- 改进：替身的丙\n## 0.1.0（2026-12-25）\n- 新增：旧的\n";
const SIZE: usize = 3 << 20;

fn setup(good: bool) -> Vec<u8> {
	let mut data = vec![0; SIZE];
	data[..4].copy_from_slice(if good { b"GOOD" } else { b"BAD!" });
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
		let number = scene.manifest.unwrap_or(NEW);
		let name = format!("Partita-Setup-{NEW}.exe");
		if path == "/mirror/releases/latest.json" && scene.manifest.is_some() {
			let hash = digest::hex(&digest::sha256(&setup(true)).expect("算得出")).to_lowercase();
			let signature = signer.lock().expect("不会在拿着时出错").sign(&format!("Partita/updates/v1\n{number}\n{SIZE}\n{hash}\n{LOG}"));
			let changes = if scene.forged { LOG.replace("替身的甲", "被人改过") } else { LOG.to_owned() };
			serde_json::json!({ "version": number, "size": SIZE, "sha256": hash, "changelog": changes, "signature": base64(&signature) }).to_string().into_bytes()
		} else if path == format!("/mirror/releases/{NEW}/{name}") {
			slow = scene.slow;
			setup(scene.mirror)
		} else if path == format!("/web/releases/download/v{NEW}/{name}") {
			setup(scene.backup)
		} else if let ("/web/releases/latest", Some(tag)) = (path.as_str(), scene.page) {
			status = 302;
			more = format!("Location: {base}/web/releases/tag/{tag}\r\n");
			Vec::new()
		} else if path.starts_with("/web/releases/tag/") {
			b"<html></html>".to_vec()
		} else if path == format!("/raw/v{NEW}/docs/CHANGELOG.md") && scene.changelog {
			LOG.into()
		} else if path.starts_with("/api/") && scene.api != 200 {
			status = scene.api;
			more = "X-RateLimit-Reset: 1766966400\r\n".into();
			Vec::new()
		} else if path == "/api/releases/latest" {
			let asset = serde_json::json!({ "name": name, "size": SIZE, "browser_download_url": format!("{base}/web/releases/download/v{NEW}/{name}") });
			serde_json::json!({ "tag_name": "v9.9.9", "body": "## 本版更新\n- 修复：接口给的\n", "assets": [asset] }).to_string().into_bytes()
		} else if path.starts_with("/api/releases?") {
			serde_json::json!([{ "tag_name": "v9.9.9", "draft": false, "prerelease": false, "body": "## 本版更新\n- 修复：接口给的\n" }]).to_string().into_bytes()
		} else {
			status = 404;
			Vec::new()
		}
	};
	let reason = match status {
		200 => "OK",
		302 => "Found",
		403 => "rate limit exceeded",
		_ => "Not Found",
	};
	write!(stream, "HTTP/1.1 {status} {reason}\r\nContent-Length: {}\r\nConnection: close\r\n{more}\r\n", body.len())?;
	if verb != "HEAD" {
		for part in body.chunks(64 << 10) {
			stream.write_all(part)?;
			if slow {
				std::thread::sleep(std::time::Duration::from_millis(50));
			}
		}
	}
	Ok(())
}

fn serve() -> Result<Rehearsal> {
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
	Ok(Rehearsal { base, key: Some(key), fake: true, ending: Ending::Declined })
}

pub fn prepare_update(root: &Path) -> Result<Takeover> {
	let _ = SERVER.set(serve()?);
	prepare_with(root, false, |_| {})
}

fn scene(change: impl FnOnce(&mut Scene)) {
	change(&mut SCENE.lock().expect("不会在拿着时出错"));
	ASKED.lock().expect("不会在拿着时出错").clear();
}

fn asked(path: &str) -> bool {
	ASKED.lock().expect("不会在拿着时出错").iter().any(|a| a.contains(path))
}

fn sketch(app: &App, name: &str) {
	if let Some(folder) = &app.sketches {
		app.tell_panel(Sent::Probe(Probe::Sketch(folder.join(format!("更新-{name}.png")))));
	}
}

fn status(app: &App) -> Status {
	app.updates.view.status
}

fn text_line(app: &App, words: &str) -> bool {
	shows(app, &format!("文字：{words}"))
}

/// 下载的文件夹里剩下什么。
fn left(app: &App) -> Vec<String> {
	std::fs::read_dir(app.update_folder()).map(|all| all.flatten().map(|f| f.file_name().to_string_lossy().into_owned()).collect()).unwrap_or_default()
}

fn stamped(app: &App) -> bool {
	desk(app).settings.last_update_check.as_deref().and_then(crate::moment::Moment::parse).is_some_and(|at| crate::moment::Moment::now().since(at) < 60)
}

/// 点检查更新。
fn check_now(app: &mut App) -> Result<()> {
	tap(app, t::check_update())
}

pub fn updating() -> VecDeque<Step> {
	let check = Step::Check;
	let act = Step::Do;
	let mut steps = VecDeque::new();
	steps.extend(settled());
	steps.extend([
		check("原型平时不自动检查", |a| a.updates.due.is_none() && a.updates.rehearsal.is_none(), 1.0),
		act("到了自动检查的时候", |a| {
			a.updates.rehearsal = SERVER.get().cloned();
			let folder = a.update_folder();
			std::fs::create_dir_all(&folder).map_err(failed)?;
			std::fs::write(folder.join("以前的.exe"), "旧").map_err(failed)?;
			a.updates.due = Some(crate::metrics::now());
			Ok(())
		}),
		check("清掉以前的安装包，一小时后再看", |a| left(a).is_empty() && a.updates.due.is_some_and(|due| due - crate::metrics::now() > 3500.0), 3.0),
		check("弹出有新版本的通知，记下检查的时间", |a| a.notices.last().is_some_and(|n| *n == (t::update_notification_title(NEW), t::update_notification_body(&Version::own().to_string()))) && stamped(a), 5.0),
		check("只问了镜像，没有问 GitHub", |_| asked("/mirror/releases/latest.json") && !asked("/web") && !asked("/api"), 1.0),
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
		check("写着版本和每一版的更新内容", |a| {
			text_line(a, &t::update_version_title(NEW, &Version::own().to_string())) && text_line(a, "9.9.9 版") && text_line(a, "新增功能") && text_line(a, "替身的甲") && text_line(a, "9.9.8 版") && text_line(a, "替身的丙") && !finds(a, |l| l.contains("旧的"))
		}, 3.0),
		act("跳过这个版本", |a| {
			sketch(a, "有新版本");
			tap(a, t::skip_update())?;
			look(a)
		}),
		check("记下来，卡片收起", |a| desk(a).settings.skipped_version.as_deref() == Some("v9.9.9") && text_line(a, &t::update_skipped("v9.9.9")) && !finds(a, |l| l == format!("{}：按钮", t::install_update())), 3.0),
		act("过了一天，又到点", |a| {
			a.notices.clear();
			change(a, |s| s.last_update_check = Some("2026-12-01T08:00:00+08:00".into()))?;
			a.updates.due = Some(crate::metrics::now());
			Ok(())
		}),
		check("查过了", stamped, 5.0),
		check("跳过的版本不再提示", |a| a.notices.is_empty() && status(a) == Status::Idle, 1.0),
		act("自己点检查更新", |a| {
			check_now(a)?;
			look(a)
		}),
		check("照样显示", |a| text_line(a, &t::update_found(NEW)) && shows(a, &format!("{}：按钮", t::skip_update())), 5.0),
		act("立即更新，下载得很慢", |a| {
			scene(|s| s.slow = true);
			tap(a, t::install_update())
		}),
		check("进度在走", |a| status(a) == Status::Downloading && a.updates.view.progress > 0.2, 5.0),
		act("看一眼", |a| {
			sketch(a, "下载中");
			look(a)
		}),
		check("显示下载了多少，检查更新不能点", |a| text_line(a, &t::update_downloading(NEW)) && finds(a, |l| l.ends_with(" / 3.0 MB")) && shows(a, &format!("×{}：按钮", t::check_update())), 2.0),
		act("取消", |a| tap(a, text::cancel())),
		check("停下，下载到一半的删掉", |a| status(a) == Status::Available && a.updates.view.message.as_deref() == Some(t::update_download_canceled()) && left(a).is_empty(), 3.0),
		act("再点，下载完以后不答应管理员确认", |a| {
			scene(|s| s.slow = false);
			tap(a, t::install_update())
		}),
		check("可以再点一次，安装包留着", |a| status(a) == Status::Available && a.updates.view.message.as_deref() == Some(t::update_install_canceled()) && left(a) == ["Partita-Setup-9.9.9.exe"], 5.0),
		act("再点，安装程序启动不了", |a| {
			scene(|_| {});
			a.updates.rehearsal.as_mut().expect("用着替身").ending = Ending::Stuck;
			tap(a, t::install_update())
		}),
		check("说原因，不重新下载", |a| status(a) == Status::Failed && a.updates.view.message == Some(t::update_installer_failed("替身")) && !asked(".exe"), 5.0),
		act("看一眼", look),
		check("后面跟着发行版页面的链接，还能再试", |a| finds(a, |l| l == format!("{}：按钮", t::open_releases_page()) || l.contains(t::open_releases_page())) && shows(a, &format!("{}：按钮", t::install_update())), 3.0),
		act("镜像上的安装包是坏的", |a| {
			scene(|s| s.mirror = false);
			std::fs::remove_dir_all(a.update_folder()).map_err(failed)?;
			a.updates.rehearsal.as_mut().expect("用着替身").ending = Ending::Started;
			tap(a, t::install_update())
		}),
		check("改从 GitHub 下载，装上了", |a| status(a) == Status::Installing && a.updates.view.message.as_deref() == Some(t::update_installer_started()) && asked("GET /web/releases/download/"), 5.0),
		act("看一眼", |a| {
			sketch(a, "安装");
			look(a)
		}),
		check("安装时不能再检查", |a| text_line(a, t::update_installer_started()) && shows(a, &format!("×{}：按钮", t::check_update())), 2.0),
		act("当作没装，关掉设置，两边的安装包都是坏的", |a| {
			scene(|s| (s.mirror, s.backup) = (false, false));
			let _ = std::fs::remove_dir_all(a.update_folder());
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
		check("没通过核对，弹通知，坏的不留", |a| a.notices.last().is_some_and(|n| *n == (t::update_failed_title().to_owned(), t::update_failed_body(t::update_signature_failed()))) && left(a).is_empty(), 5.0),
		act("点通知", |a| {
			NOTED.set(a.updates.jobs);
			a.notice_clicked()?;
			look(a)
		}),
		check("关于页上写着原因，没有重新检查", |a| finds(a, |l| l.contains(t::update_signature_failed())) && a.updates.jobs == NOTED.get(), 3.0),
		act("清单被改过", |a| {
			scene(|s| s.forged = true);
			check_now(a)
		}),
		check("不认清单，按发行版页面的来", |a| status(a) == Status::Available && asked("HEAD /web/releases/download/") && a.updates.view.release.as_ref().is_some_and(|r| r.notes.as_deref().is_some_and(|n| n.contains("替身的甲"))), 5.0),
		act("页面也取不到更新日志，接口被限流", |a| {
			scene(|s| (s.manifest, s.changelog, s.api) = (None, false, 403));
			check_now(a)?;
			look(a)
		}),
		check("说取不到更新内容，给发行版页面的链接", |a| status(a) == Status::Available && finds(a, |l| l.contains(t::update_notes_missing_prefix())), 5.0),
		act("点链接", |a| tap(a, t::view_on_releases_page())),
		check("打开的是这一版的页面", |a| a.replies.iter().any(|r| r == "https://github.com/mizepeng/partita/releases/tag/v9.9.9"), 2.0),
		act("页面打不开，用接口", |a| {
			scene(|s| (s.page, s.api) = (None, 200));
			check_now(a)?;
			look(a)
		}),
		check("更新内容是接口给的", |a| status(a) == Status::Available && text_line(a, "接口给的"), 5.0),
		act("接口也限流", |a| {
			scene(|s| s.api = 403);
			check_now(a)
		}),
		check("说什么时候恢复", |a| status(a) == Status::Failed && a.updates.view.message.as_ref().is_some_and(|m| m.contains("403 rate limit exceeded") && m.contains("恢复")) && a.updates.view.release.is_none(), 5.0),
		act("看一眼", |a| {
			sketch(a, "失败");
			look(a)
		}),
		check("后面跟着发行版页面的链接", |a| finds(a, |l| l.contains(t::open_releases_page())), 2.0),
		act("点它", |a| tap(a, t::open_releases_page())),
		check("打开的是最新一版的页面", |a| a.replies.iter().any(|r| r == RELEASES), 2.0),
		act("没有更新的版本", |a| {
			scene(|s| (s.manifest, s.forged) = (Some(CURRENT), false));
			check_now(a)?;
			look(a)
		}),
		check("说已是最新", |a| status(a) == Status::UpToDate && text_line(a, &t::update_up_to_date(CURRENT)), 5.0),
		act("后台查到新版本", |a| {
			scene(|s| (s.manifest, s.mirror) = (Some(NEW), true));
			change(a, |s| (s.skipped_version, s.last_update_check) = (None, None))?;
			a.updates.due = Some(crate::metrics::now());
			Ok(())
		}),
		check("关于页也显示出来", |a| status(a) == Status::Available, 5.0),
		act("立即更新", |a| {
			scene(|_| {});
			tap(a, t::install_update())
		}),
		check("先重新核对是不是最新，再下载安装", |a| status(a) == Status::Installing && asked("latest.json") && a.updates.view.message.as_deref() == Some(t::update_installer_started()), 5.0),
		act("关掉自动检查，到点", |a| {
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
		check("打开这一版的页面", |a| a.replies.iter().any(|r| r.ends_with("/releases/tag/v9.9.9")), 2.0),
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
