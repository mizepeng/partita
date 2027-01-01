//! 在隔离桌面上检查从经典版换过来的第一次启动、「换回经典版」，和换版本前的备份怎么列出、怎么恢复。
//!
//! 来源是 [`super::check_update`] 的替身服务器，安装包是假的，也不启动安装程序，配置和备份都在测试文件夹里。

use std::cell::RefCell;
use std::fs::File;
use std::os::windows::fs::OpenOptionsExt;

use super::check::*;
use super::check_preview::change;
use super::check_settings::{finds, look, now, shows, tap};
use super::check_update::{CLASSIC, CURRENT, SERVER, Scene, asked, ending, left, scene, serve, sketch, sweep, text_line};
use super::*;
use crate::edition::Version;
use crate::panel::Sent;
use crate::settings::store::{BackupReason, Store};
use crate::settings::switch::Backup;
use crate::text::settings::{self as t, Page};
use crate::text::switch as swap;
use crate::update::{Ending, Status};

/// 上次运行的是这一版经典版，配置是它留下的。
const LAST: &str = "1.28.0";

/// 换过来之前的间距，和之后改成的。
const GAPS: (f64, f64) = (7.0, 3.0);

/// 设置文件写不进去时改成的。
const UNSAVED: f64 = 5.0;

thread_local! {
	/// 扮演占着设置文件的别的程序。
	static HELD: RefCell<Option<File>> = const { RefCell::new(None) };
}

pub fn prepare_switch(root: &Path) -> Result<Takeover> {
	serve()?;
	prepare_with(root, false, |settings| (settings.last_run_version, settings.snap_gap) = (Some(LAST.to_owned()), GAPS.0))
}

fn backups(app: &App) -> Vec<Backup> {
	Store::new(desk(app).store_folder()).map(|store| store.switch_backups()).unwrap_or_default()
}

fn from_to(app: &App) -> Vec<(String, String)> {
	backups(app).iter().map(|b| (b.from.to_string(), b.to.to_string())).collect()
}

fn back(app: &App) -> (Status, Option<&str>) {
	(app.updates.back.status, app.updates.back.message.as_deref())
}

fn installers(app: &App) -> Vec<String> {
	left(&app.switch_folder())
}

/// 说明里问的那个按钮。
fn asks(app: &App, yes: &str) -> bool {
	shows(app, &format!("{yes}：按钮")) && text_line(app, &swap::consent_title(Version::exact(CLASSIC).expect("写对了")))
}

/// 还是 Rust 版，什么都没有变：刚写的备份不留，能再点一次。
fn stayed(app: &App, status: Status, words: &str) -> bool {
	back(app) == (status, Some(words)) && from_to(app) == [(LAST.to_owned(), CURRENT.to_owned())]
}

fn settings_file(app: &App) -> PathBuf {
	desk(app).store_folder().join("settings.json")
}

fn lock(app: &App, on: bool) -> Result<()> {
	let file = settings_file(app);
	let mut rights = std::fs::metadata(&file).map_err(failed)?.permissions();
	rights.set_readonly(on);
	std::fs::set_permissions(file, rights).map_err(failed)
}

/// 和在设置窗口里改一样，改完过一会儿自己存。
fn set_gap(app: &mut App, gap: f64) -> Result<()> {
	change(app, |s| s.snap_gap = gap)?;
	app.desk.as_mut().expect("接管着桌面").save_soon();
	Ok(())
}

/// 设置存不进去时说的话。
fn unsaved(app: &App) -> String {
	swap::failed(&swap::settings_unsaved(&settings_file(app).display().to_string(), None))
}

pub fn switching() -> VecDeque<Step> {
	let check = Step::Check;
	let act = Step::Do;
	let mut steps = VecDeque::new();
	steps.extend(settled());
	steps.extend([
		check("说已换成 Rust 版，不说已更新", |a| a.notices.iter().any(|n| *n == (swap::arrived_title(Version(2, 0, 0)), swap::arrived_text().to_owned())) && !a.notices.iter().any(|n| n.0 == text::updated_title(CURRENT)), 1.0),
		check("自己装安装包换过来的，补了一份备份，是换之前的配置", |a| {
			let kept = backups(a).first().and_then(|b| b.load().ok()).map(|c| (c.settings.last_run_version, c.settings.snap_gap));
			from_to(a) == [(LAST.to_owned(), CURRENT.to_owned())] && kept == Some((Some(LAST.to_owned()), GAPS.0))
		}, 1.0),
		check("记下现在的版本", |a| saved(a).last_run_version.as_deref() == Some(CURRENT), 3.0),
		act("点通知", |a| {
			a.notice_clicked()?;
			a.updates.rehearsal = SERVER.get().cloned();
			look(a)
		}),
		check("打开关于页，写明是 Rust 版，有换回经典版", |a| text_line(a, &t::version_label(CURRENT)) && shows(a, &format!("{}：按钮", swap::button())), 5.0),

		// 恢复换版本前的设置。
		act("改一项设置，记两样东西，打开备份页", |a| {
			change(a, |s| s.snap_gap = GAPS.1)?;
			let folder = desk(a).store_folder().to_owned();
			std::fs::write(folder.join("usage.json"), "{}").map_err(failed)?;
			a.open_settings(Some(Page::Backup));
			look(a)
		}),
		check("列出换版本前的设置，写着从哪一版到哪一版", |a| text_line(a, swap::section_backups()) && text_line(a, &swap::backup_text(Version(1, 28, 0), Version(2, 0, 0))), 3.0),
		act("恢复", |a| {
			sketch(a, "换版本前的设置");
			tap(a, &format!("{} · {}", t::restore(), swap::backup_text(Version(1, 28, 0), Version(2, 0, 0))))?;
			look(a)
		}),
		check("先说明会换掉什么，版本不变", |a| text_line(a, swap::restore_title()) && finds(a, |l| l.contains("版本不会变")), 3.0),
		act("答应", |a| {
			sketch(a, "恢复换版本前的设置");
			NOTED.set(desk(a).backups() as u64);
			tap(a, t::restore_and_restart())
		}),
		check("先备份了现在的，换成那时的设置，要重启，上次运行的版本不变", |a| {
			let kept = saved(a);
			let restarts = a.invoked.last().is_some_and(|i| i.0.starts_with("--restart --data "));
			desk(a).backups() as u64 == NOTED.get() + 1 && desk(a).last_backup() == Some(BackupReason::Restore) && (kept.snap_gap, kept.last_run_version.as_deref()) == (GAPS.0, Some(CURRENT)) && restarts
		}, 3.0),
		act("导入别的版本留下的配置", |a| {
			let file = desk(a).store_folder().join("导入.json");
			let mut settings = now(a).clone();
			(settings.last_run_version, settings.snap_gap) = (Some("1.20.0".to_owned()), 9.0);
			let text = settings.to_json().map_err(|e| failed(e.into()))?;
			std::fs::write(&file, text).map_err(failed)?;
			a.invoked.clear();
			a.restore(&file)
		}),
		check("上次运行的版本也不变，不会误报", |a| saved(a).snap_gap == 9.0 && saved(a).last_run_version.as_deref() == Some(CURRENT) && !a.invoked.is_empty(), 2.0),
		act("备份被改过，再恢复", |a| {
			let folder = backups(a)[0].folder.clone();
			std::fs::write(folder.join("settings.json"), "{}").map_err(failed)?;
			a.invoked.clear();
			NOTED.set(desk(a).backups() as u64);
			tap(a, &format!("{} · {}", t::restore(), swap::backup_text(Version(1, 28, 0), Version(2, 0, 0))))?;
			look(a)
		}),
		check("说哪个文件坏了，什么都不改", |a| text_line(a, &swap::backup_unreadable(&swap::backup_damaged("settings.json"))) && a.invoked.is_empty() && desk(a).backups() as u64 == NOTED.get(), 3.0),
		act("知道了，把它删掉", |a| {
			tap(a, text::ok())?;
			tap(a, &format!("{} · {}", swap::backup_text(Version(1, 28, 0), Version(2, 0, 0)), t::delete_backup()))?;
			look(a)
		}),
		check("这一节跟着不见了", |a| backups(a).is_empty() && !text_line(a, swap::section_backups()), 3.0),
		act("再补一份，后面看它会不会被动到", |a| {
			let store = Store::new(desk(a).store_folder()).map_err(failed)?;
			store.back_up_switch(now(a).to_json().map_err(|e| failed(e.into()))?.as_bytes(), Version(1, 28, 0), Version(2, 0, 0)).map_err(failed)?;
			a.tell_panel(Sent::Close);
			Ok(())
		}),
		check("设置窗口关了", |a| a.panels.is_empty(), 3.0),

		// 换回经典版。
		act("从托盘点换回经典版", |a| {
			a.probe = Box::leak(format!("choose:{}", swap::button()).into_boxed_str());
			a.tray_menu(blank(a));
			Ok(())
		}),
		check("打开关于页，问经典版的清单，找到最新的", |a| a.panels.len() == 1 && back(a).0 == Status::Available && asked("/mirror/releases/latest.json") && !asked("/mirror/releases/rust/"), 8.0),
		act("看一眼", |a| {
			sketch(a, "换回经典版的说明");
			look(a)
		}),
		check("说明会发生什么，写着版本和大小", |a| asks(a, swap::start()) && finds(a, |l| l.contains("3.0 MB")) && finds(a, |l| l.contains("桌面上的文件不会动")), 3.0),
		act("取消", |a| tap(a, text::cancel())),
		check("什么都没有做", |a| back(a) == (Status::Idle, None) && installers(a).is_empty() && !asked(".exe"), 3.0),
		act("再点，说明开着就关了设置窗口", |a| {
			tap(a, swap::button())?;
			look(a)
		}),
		check("又找到了", |a| back(a).0 == Status::Available && asks(a, swap::start()), 5.0),
		act("关掉", |a| {
			a.tell_panel(Sent::Close);
			Ok(())
		}),
		check("当作不换", |a| a.panels.is_empty() && back(a) == (Status::Idle, None), 3.0),
		act("再打开，下载得很慢", |a| {
			scene(|s| s.slow = true);
			a.show_switch();
			look(a)
		}),
		check("问了", |a| asks(a, swap::start()), 5.0),
		act("答应", |a| tap(a, swap::start())),
		check("进度在走", |a| back(a).0 == Status::Downloading && a.updates.back.progress > 0.2, 5.0),
		act("看一眼", |a| {
			sketch(a, "换回经典版下载中");
			look(a)
		}),
		check("写着在下载哪一版，检查更新不能点", |a| text_line(a, &swap::downloading(Version(1, 29, 0))) && shows(a, &format!("×{}：按钮", t::check_update())) && shows(a, &format!("×{}：按钮", swap::button())), 3.0),
		act("取消", |a| tap(a, &format!("{} · {}", text::cancel(), swap::label()))),
		check("留在 Rust 版，下载到一半的删掉", |a| stayed(a, Status::Idle, swap::canceled()) && installers(a).is_empty(), 3.0),
		act("安装包里写的是 Rust 版的产品名称", |a| {
			scene(|s| (s.slow, s.posing) = (false, true));
			a.find_classic();
			look(a)
		}),
		check("找到了", |a| asks(a, swap::start()), 5.0),
		act("答应", |a| tap(a, swap::start())),
		check("没有通过核对，不装，坏的不留", |a| stayed(a, Status::Failed, swap::refused()) && installers(a).is_empty(), 5.0),
		act("安装包是好的，管理员确认点了否", |a| {
			scene(|s| s.posing = false);
			ending(a, Ending::Exit(2));
			a.find_classic();
			look(a)
		}),
		check("找到了", |a| asks(a, swap::start()), 5.0),
		act("答应", |a| tap(a, swap::start())),
		check("不算失败，留在 Rust 版，刚写的备份删掉，安装包留着", |a| stayed(a, Status::Idle, swap::declined()) && installers(a) == ["Partita-Setup-1.29.0.exe"], 5.0),
		act("再点一次，安装程序自己中止", |a| {
			scene(|_| {});
			ending(a, Ending::Exit(7));
			tap(a, swap::button())?;
			look(a)
		}),
		check("说明里写着用已经备好的", |a| asks(a, swap::start_ready()) && finds(a, |l| l.contains("已经备好的")), 5.0),
		act("答应", |a| tap(a, swap::start_ready())),
		check("说没有装完和代码，没有重新下载，刚写的备份删掉", |a| stayed(a, Status::Failed, &swap::installer_exited(7)) && !asked(".exe"), 5.0),
		act("看一眼", |a| {
			sketch(a, "没有换成");
			look(a)
		}),
		check("关于页上写着", |a| text_line(a, &swap::installer_exited(7)), 3.0),
		act("备份写不进去", |a| {
			let folder = desk(a).store_folder().to_owned();
			std::fs::rename(folder.join("backups"), folder.join("挪开的")).and_then(|()| std::fs::write(folder.join("backups"), "占着")).map_err(failed)?;
			ending(a, Ending::Exit(0));
			a.find_classic();
			look(a)
		}),
		check("找到了", |a| asks(a, swap::start_ready()), 5.0),
		act("答应", |a| tap(a, swap::start_ready())),
		check("没有备份就不换，说明原因，安装程序没有启动过", |a| a.updates.back.status == Status::Failed && a.updates.back.message.as_ref().is_some_and(|m| m.contains("备份分区和设置失败")), 5.0),
		act("恢复原样，启动以前安装包被改了", |a| {
			let folder = desk(a).store_folder().to_owned();
			std::fs::remove_file(folder.join("backups")).and_then(|()| std::fs::rename(folder.join("挪开的"), folder.join("backups"))).map_err(failed)?;
			a.updates.rehearsal.as_mut().expect("用着替身").spoiled = true;
			a.find_classic();
			look(a)
		}),
		check("找到了", |a| asks(a, swap::start_ready()), 5.0),
		act("答应", |a| tap(a, swap::start_ready())),
		check("再核对一次就发现了，留在 Rust 版，刚写的备份删掉", |a| stayed(a, Status::Failed, swap::refused()), 5.0),

		// 换过去的那一版读的是磁盘上的设置，存不进去就不换。
		act("设置文件设成只读，再改一项设置", |a| {
			a.updates.rehearsal.as_mut().expect("用着替身").spoiled = false;
			ending(a, Ending::Exit(7));
			sweep(&a.switch_folder())?;
			lock(a, true)?;
			set_gap(a, UNSAVED)?;
			a.find_classic();
			look(a)
		}),
		check("找到了", |a| asks(a, swap::start()), 5.0),
		act("答应", |a| tap(a, swap::start())),
		check("存不进去就不换，没有写备份，也没有启动安装程序", |a| stayed(a, Status::Failed, &unsaved(a)) && saved(a).snap_gap != UNSAVED, 5.0),
		act("看一眼", |a| {
			sketch(a, "设置存不进去");
			look(a)
		}),
		check("关于页上写着原因和是哪个文件，可以再点", |a| text_line(a, &unsaved(a)) && shows(a, &format!("{}：按钮", swap::button())), 3.0),
		act("去掉只读，再点一次", |a| {
			lock(a, false)?;
			ending(a, Ending::Exit(2));
			tap(a, swap::button())?;
			look(a)
		}),
		check("不用重新下载", |a| asks(a, swap::start_ready()), 5.0),
		act("答应", |a| tap(a, swap::start_ready())),
		check("先存好了最近的改动，走到了安装程序那一步", |a| stayed(a, Status::Idle, swap::declined()) && saved(a).snap_gap == UNSAVED, 5.0),
		act("改回去，关掉设置窗口", |a| {
			set_gap(a, GAPS.1)?;
			a.notices.clear();
			a.tell_panel(Sent::Close);
			Ok(())
		}),
		check("关掉了，改的也存好了", |a| a.panels.is_empty() && saved(a).snap_gap == GAPS.1, 5.0),
		act("别的程序占着设置文件，不让换掉", |a| {
			let held = std::fs::OpenOptions::new().read(true).share_mode(3).open(settings_file(a)).map_err(failed)?;
			HELD.set(Some(held));
			set_gap(a, UNSAVED)?;
			a.find_classic();
			Ok(())
		}),
		check("找到了", |a| back(a).0 == Status::Available, 5.0),
		act("答应", |a| {
			a.go_back(true);
			Ok(())
		}),
		check("一样不换，窗口关着就弹通知说原因", |a| {
			let said = a.notices.last().is_some_and(|n| *n == (swap::label().to_owned(), t::update_failed_body(&unsaved(a))));
			said && stayed(a, Status::Failed, &unsaved(a)) && saved(a).snap_gap == GAPS.1
		}, 8.0),
		act("放开，点通知", |a| {
			HELD.set(None);
			set_gap(a, GAPS.1)?;
			a.notice_clicked()?;
			look(a)
		}),
		check("关于页上也写着", |a| text_line(a, &unsaved(a)), 5.0),

		// 没有网。
		act("都好了，先备好安装包", |a| {
			a.updates.rehearsal.as_mut().expect("用着替身").spoiled = false;
			ending(a, Ending::Exit(2));
			sweep(&a.switch_folder())?;
			a.find_classic();
			look(a)
		}),
		check("找到了", |a| asks(a, swap::start()), 5.0),
		act("答应", |a| tap(a, swap::start())),
		check("备好了", |a| stayed(a, Status::Idle, swap::declined()) && installers(a) == ["Partita-Setup-1.29.0.exe"], 5.0),
		act("清单取不到，备好的里面还有一份太旧的和一份假的", |a| {
			scene(|s| s.broken = true);
			let folder = a.switch_folder();
			for (name, text) in [("Partita-Setup-1.27.1.exe", "Partita/1.27.1\n"), ("Partita-Setup-1.99.0.exe", "Partita Rust/1.99.0\n"), ("Partita-Rust-Setup-9.9.9.exe", "Partita Rust/9.9.9\n")] {
				std::fs::write(folder.join(name), text).map_err(failed)?;
			}
			tap(a, swap::button())?;
			look(a)
		}),
		check("用备好的那一份，不看假的", |a| asks(a, swap::start_ready()), 5.0),
		act("答应，安装程序一直没有结束", |a| {
			ending(a, Ending::Running);
			tap(a, swap::start_ready())
		}),
		check("没有网也能换：启动了安装程序，说请点是", |a| back(a) == (Status::Installing, Some(swap::installing())) && !asked(".exe"), 5.0),
		check("换之前整套备份了现在的设置", |a| {
			let newest = backups(a).into_iter().next();
			let kept = newest.as_ref().and_then(|b| b.load().ok()).map(|c| (c.settings.snap_gap, c.settings.last_run_version));
			newest.is_some_and(|b| (b.from.to_string(), b.to.to_string()) == (CURRENT.to_owned(), CLASSIC.to_owned())) && kept == Some((GAPS.1, Some(CURRENT.to_owned())))
		}, 2.0),
		check("同一种安装包只留这一份，另一种不动", |a| {
			let mut names = installers(a);
			names.sort();
			names == ["Partita-Rust-Setup-9.9.9.exe", "Partita-Setup-1.29.0.exe"]
		}, 1.0),
		act("看一眼", |a| {
			sketch(a, "换回经典版的安装程序");
			look(a)
		}),
		check("这期间不能检查更新，也不能再点", |a| text_line(a, swap::installing()) && shows(a, &format!("×{}：按钮", t::check_update())) && shows(a, &format!("×{}：按钮", swap::button())), 3.0),

		// 找不到能换的。
		act("当作没换，只有 1.27.1", |a| {
			a.forget_update();
			a.updates.back = Default::default();
			sweep(&a.switch_folder())?;
			scene(|s| *s = Scene { classic: Some("1.27.1"), page: Some("1.27.1"), ..Scene::plain() });
			look(a)
		}),
		check("又能点了", |a| shows(a, &format!("{}：按钮", swap::button())), 3.0),
		act("点换回经典版", |a| tap(a, swap::button())),
		check("说它太旧，不能换", |a| back(a) == (Status::Idle, Some(swap::too_old(Version(1, 27, 1)).as_str())), 5.0),
		act("没有清单，发行版页面上有", |a| {
			scene(|s| *s = Scene { classic: None, ..Scene::plain() });
			tap(a, swap::button())?;
			look(a)
		}),
		check("也能换，说不出多大", |a| asks(a, swap::start()) && finds(a, |l| l.contains("先下载经典版的安装包并核对")), 5.0),
		act("答应，管理员确认点了否", |a| {
			ending(a, Ending::Exit(2));
			tap(a, swap::start())
		}),
		check("直接从 GitHub 下载，照样核对产品名称和版本", |a| back(a) == (Status::Idle, Some(swap::declined())) && asked("GET /web/releases/download/v1.29.0/") && !asked("/mirror/releases/1.29.0/"), 5.0),
		act("最新的下载不了，可是备好了一份旧一点的", |a| {
			let folder = a.switch_folder();
			sweep(&folder)?;
			std::fs::create_dir_all(&folder).and_then(|()| std::fs::write(folder.join("Partita-Setup-1.28.0.exe"), "Partita/1.28.0\n")).map_err(failed)?;
			scene(|s| *s = Scene { good: (false, false), ..Scene::plain() });
			a.find_classic();
			look(a)
		}),
		check("找到最新的", |a| asks(a, swap::start()) && a.updates.back.release.as_ref().is_some_and(|r| r.version == Version(1, 29, 0)), 5.0),
		act("答应，下载到一半服务器出错", |a| {
			scene(|s| s.broken = true);
			tap(a, swap::start())
		}),
		check("说再点一次就用备好的", |a| a.updates.back.status == Status::Failed && a.updates.back.message.as_ref().is_some_and(|m| m.contains("已经备好了经典版 1.28.0")), 5.0),
		act("再点，网好了也先用备好的", |a| {
			scene(|s| *s = Scene::plain());
			a.find_classic();
			look(a)
		}),
		check("是备好的那一版，要用户再同意一次", |a| text_line(a, &swap::consent_title(Version(1, 28, 0))) && shows(a, &format!("{}：按钮", swap::start_ready())), 5.0),
		act("取消", |a| tap(a, text::cancel())),
		act("关掉设置，什么都没有，服务器出错", |a| {
			a.updates.back = Default::default();
			sweep(&a.switch_folder())?;
			scene(|s| s.broken = true);
			a.notices.clear();
			a.tell_panel(Sent::Close);
			Ok(())
		}),
		check("关掉了", |a| a.panels.is_empty(), 3.0),
		act("再找", |a| {
			a.find_classic();
			Ok(())
		}),
		check("弹通知说原因", |a| a.notices.last().is_some_and(|n| n.0 == swap::label() && n.1.contains("500 Internal Server Error")), 5.0),

		// 安装程序没有装成，把原来的重新打开。
		act("带着没有装成的参数打开", |a| {
			a.notices.clear();
			a.report_failed_install();
			Ok(())
		}),
		check("说还是原来的 Rust 版", |a| a.notices.last().is_some_and(|n| *n == (swap::install_failed_title().to_owned(), swap::install_failed_text(Version(2, 0, 0)))), 1.0),
		act("点通知，换成英文再看", |a| {
			text::set_language(text::Language::English);
			scene(|s| *s = Scene::plain());
			a.notice_clicked()?;
			a.find_classic();
			look(a)
		}),
		check("说明是英文的", |a| finds(a, |l| l.contains("The files on your desktop aren't touched")) && asks(a, swap::start()), 5.0),
		act("看一眼", |a| {
			sketch(a, "换回经典版英文");
			tap(a, text::cancel())
		}),
		act("没有安装的那一份点换回经典版", |a| {
			NOTED.set(a.updates.jobs);
			(a.updates.rehearsal, a.updates.back) = (None, Default::default());
			a.find_classic();
			look(a)
		}),
		check("说明不能换，不联网", |a| a.updates.jobs == NOTED.get() && text_line(a, swap::not_installed()), 3.0),
		Step::Quit,
	]);
	steps
}
