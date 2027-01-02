//! 在隔离桌面和替身桌面上检查速览里的文件搜索。Everything 由本程序冒充，「索引」是一份列着测试文件夹的清单，不搜真的磁盘，也不打开文件。

use super::check::*;
use super::check_peek::*;
use super::check_settings::{finds, look, now as current, rest, shows, tap};
use super::search_box::Files;
use super::*;
use crate::bundled::{Bundle, External, Rebuild, Service, State};
use crate::settings::AppSettings;
use crate::text::settings as t;

/// 测试文件夹里专门用来搜的几个。
const FILES: [&str; 5] = [r"可以搜\季度报告.txt", r"可以搜\季度报告 旧.txt", r"可以搜\别的.txt", r"锁着的\季度报告 秘密.txt", r"可以搜\Quarter Tool.exe"];

pub fn prepare_finder(root: &Path) -> Result<Takeover> {
	let folder = root.join("文件搜索");
	let takeover = prepare_with(root, false, |settings| {
		// 「映射」换成锁着的文件夹。
		settings.fences[1].folder_path = folder.join("锁着的").to_string_lossy().into_owned();
		settings.fences[1].password_locked = true;
		settings.fence_lock_password = Some("只供检查".to_owned());
	})?;
	for file in FILES {
		let path = folder.join(file);
		std::fs::create_dir_all(path.parent().expect("都在文件夹里")).map_err(failed)?;
		std::fs::write(path, file).map_err(failed)?;
	}
	let bundle = Bundle::stand_in(&takeover.data);
	std::fs::create_dir_all(&bundle.data).map_err(failed)?;
	// 最后一个已经不在了，索引还没更新。
	let listed: String = FILES.iter().chain(&[r"可以搜\季度报告 删掉的.txt"]).map(|f| format!("{}\n", folder.join(f).display())).collect();
	std::fs::write(bundle.data.join("文件.txt"), listed).map_err(failed)?;
	// 冒充用户自己装的那一份，索引里的文件不一样，看得出是问了谁。
	let own = takeover.data.join("外部索引");
	std::fs::create_dir_all(&own).map_err(failed)?;
	let listed: String = [FILES[1], FILES[3]].map(|f| format!("{}\n", folder.join(f).display())).concat();
	std::fs::write(own.join("文件.txt"), listed).map_err(failed)?;
	Ok(takeover)
}

fn external(app: &App) -> External {
	External::stand_in(desk(app).store_folder())
}

fn start_external(app: &App) -> Result<()> {
	external(app).start_stand_in(&desk(app).store_folder().join("外部索引")).map_err(failed)
}

/// 用不了用户自己装的那一份，下面说只搜了桌面。
fn lost(app: &App) -> bool {
	finder(app, |f| f.look(|b| b.lost())).unwrap_or_default()
}

/// 内置的没有在运行。
fn stopped(app: &App) -> bool {
	bundle(app).detect(false).control().is_none()
}

fn bundle(app: &App) -> Bundle {
	Bundle::stand_in(desk(app).store_folder())
}

fn state(app: &App) -> Files {
	finder(app, |f| f.look(|b| b.state())).unwrap_or_default()
}

/// 列出来的文件。
fn found(app: &App) -> Vec<String> {
	rows(app).into_iter().skip_while(|r| *r != format!("#{}", t::search_files_group())).skip(1).map(|r| r.rsplit('\\').next().unwrap_or_default().to_owned()).collect()
}

/// 断电弄坏的索引。`PARTITA_BAD_INDEX` 可以换成真的样本。
fn broken() -> Result<Vec<u8>> {
	std::env::var_os("PARTITA_BAD_INDEX").map_or_else(|| Ok(crate::index::sample(3000, 20_000)), |file| std::fs::read(file).map_err(failed))
}

/// 退出速览，让内置的退出，再动它的文件夹。
fn aside(app: &mut App, act: impl FnOnce(&Bundle) -> std::io::Result<()>) -> Result<()> {
	if app.peeking.is_some() {
		toggle(app)?;
	}
	let bundle = bundle(app);
	if !bundle.stop(false) {
		return Err(failed(std::io::Error::other("没有退出")));
	}
	// 启动以后 10 秒之内不会再启动一次，当作那是很久以前的事。
	app.engine_started = None;
	act(&bundle).map_err(failed)
}

/// 索引现在是完整的。
fn whole(app: &App) -> bool {
	let index = bundle(app).index();
	index.is_file() && crate::index::damage(&index).is_none()
}

fn on(app: &mut App, act: impl FnOnce(&mut AppSettings)) {
	act(&mut app.desk.as_mut().expect("接管着").settings);
	// 设置窗口改了设置时，也是跟着后台结果来的。
	app.received += 1;
}

pub fn finder_search() -> VecDeque<Step> {
	let check = Step::Check;
	let act = Step::Do;
	let mut steps = VecDeque::new();
	steps.push_back(act("由本程序冒充 Everything", |a| {
		a.fake_engine = true;
		pointer::HELD.set(Some(blank(a)));
		Ok(())
	}));
	steps.extend(settled());
	steps.extend([
		act("没有开启时进入速览，输入文字", |a| toggle(a).and_then(|()| kind(a, "季度"))),
		check("只搜桌面图标，没有启动子进程", |a| state(a) == Files::Off && rows(a).len() == 1 && a.peeking.as_ref().is_some_and(|p| p.quest.is_none()), 0.5),
		act("打开设置窗口", |a| {
			toggle(a)?;
			a.open_settings(None);
			look(a)
		}),
		check("还没有装索引服务", |a| finds(a, |l| l.contains(t::search_desktop_fallback())), 5.0),
		act("勾上文件搜索", |a| tap(a, t::file_search_title())),
		check("先说明用途", |a| finds(a, |l| l.contains(t::search_install_service())), 3.0),
		act("同意", |a| tap(a, t::search_install_service())),
		check("开启了，写好了配置", |a| current(a).file_search_enabled && bundle(a).config().is_file(), 5.0),
		check("马上启动它，状态跟着变", |a| finds(a, |l| l.contains(&format!("{} · {}", t::search_service_status(), t::preview_tool_running()))), 8.0),
		act("存图", |a| rest(a, "文件搜索")),
		act("关掉设置窗口", |a| {
			a.tell_panel(crate::panel::Sent::Close);
			Ok(())
		}),
		check("关掉了", |a| a.panels.is_empty(), 3.0),
		act("进入速览", toggle),
		check("可以搜文件", |a| state(a) == Files::Ready, 3.0),
		act("输入文字", |a| kind(a, "季度")),
		check("桌面图标在前，锁着的、不在了的文件都不列，旧的排在后面", |a| rows(a).len() == 5 && found(a) == ["季度报告.txt", "季度报告 旧.txt"], 3.0),
		Step::Wait(0.2),
		act("存图", |a| picture(a, "搜索框-文件")),
		act("输入只有文件才有的", |a| kind(a, "季度报告")),
		check("只列文件", |a| rows(a).len() == 3 && found(a).len() == 2, 3.0),
		act("接着输入", |a| kind(a, "季度报告 旧")),
		check("只剩一个", |a| found(a) == ["季度报告 旧.txt"], 3.0),
		act("输入首字母", |a| kind(a, "qt")),
		check("按首字母找到程序", |a| found(a) == ["Quarter Tool.exe"], 3.0),
		act("输入找不到的", |a| kind(a, "没有这样的文件")),
		Step::Wait(0.4),
		check("说没有", |a| state(a) == Files::Ready && rows(a).is_empty(), 3.0),
		act("只输入一个字", |a| kind(a, "季")),
		Step::Wait(0.6),
		check("一个字不搜文件", |a| found(a).is_empty(), 0.0),
		act("输入文字以后，锁上的分区换了", |a| {
			kind(a, "季度报告")?;
			on(a, |s| s.fences[1].password_locked = false);
			Ok(())
		}),
		check("按新的范围重新搜", |a| found(a).len() == 3, 4.0),
		act("锁回去", |a| {
			on(a, |s| s.fences[1].password_locked = true);
			Ok(())
		}),
		check("又不列了", |a| found(a) == ["季度报告.txt", "季度报告 旧.txt"], 4.0),
		act("定位第一个", |a| {
			NOTED.set(a.opened as u64);
			super::check_peek::press(a, 0x0D, true)
		}),
		check("交给资源管理器，速览结束", |a| a.opened as u64 == NOTED.get() + 1 && a.peeking.is_none(), 3.0),
		act("再进一次", |a| toggle(a).and_then(|()| kind(a, "季度报告"))),
		check("又搜到了", |a| found(a).len() == 2, 4.0),
		act("打开以前文件被删掉了", |a| {
			let path = desk(a).store_folder().parent().expect("在测试文件夹里").join("文件搜索").join(FILES[0]);
			std::fs::remove_file(path).map_err(failed)?;
			a.notices.clear();
			NOTED.set(a.opened as u64);
			super::check_peek::key(a, 0x0D)
		}),
		check("不打开，说一声", |a| a.opened as u64 == NOTED.get() && a.peeking.is_some() && a.notices.iter().any(|n| n.1 == t::search_file_failed()), 3.0),
		act("开启隐私模式", |a| {
			on(a, |s| s.privacy_mode = true);
			Ok(())
		}),
		check("文件都收起来，子进程结束", |a| found(a).is_empty() && state(a) == Files::Off && a.peeking.as_ref().is_some_and(|p| p.quest.is_none()), 2.0),
		act("关掉隐私模式，退出速览，让它退出", |a| {
			on(a, |s| s.privacy_mode = false);
			toggle(a)?;
			if bundle(a).stop(false) { Ok(()) } else { Err(failed(std::io::Error::other("没有退出"))) }
		}),
		act("它没有在运行时搜索", |a| toggle(a).and_then(|()| kind(a, "别的"))),
		check("把它启动起来，再给出结果", |a| found(a) == ["别的.txt"] && a.engine_started.is_some(), 6.0),
		// 索引断电时弄坏了。
		act("它退出时存好索引，再换成断电弄坏的", |a| {
			aside(a, |_| Ok(()))?;
			if !whole(a) {
				return Err(failed(std::io::Error::other("没有存下索引")));
			}
			let index = bundle(a).index();
			std::fs::write(bundle(a).data.join("慢.txt"), "").and_then(|()| std::fs::write(index, broken().unwrap_or_default())).map_err(failed)
		}),
		act("搜索只有文件才有的", |a| toggle(a).and_then(|()| kind(a, "别的"))),
		check("说正在建索引，不说没有找到", |a| state(a) == Files::Building && rows(a).is_empty() && finder(a, |f| f.look(|b| b.says() == t::building_file_index())) == Some(true), 3.0),
		act("存图", |a| picture(a, "搜索框-建索引")),
		act("换成桌面上也有的", |a| kind(a, "季度")),
		Step::Wait(0.3),
		check("桌面图标照样列着，下面说正在建索引", |a| state(a) == Files::Building && rows(a).len() == 1, 0.5),
		act("存图", |a| picture(a, "搜索框-建索引，有桌面图标")),
		check("建好以后不用再打字，自己列出来", |a| found(a) == ["季度报告 旧.txt"], 6.0),
		check("记下重建过了", |a| a.index_rebuild == Rebuild::Done && a.peeking.is_some(), 1.0),
		act("退出时存下的是好的，再弄坏一次", |a| {
			aside(a, |_| Ok(()))?;
			if !whole(a) {
				return Err(failed(std::io::Error::other("存下的还是坏的")));
			}
			std::fs::write(bundle(a).index(), broken()?).map_err(failed)
		}),
		act("再搜索", |a| toggle(a).and_then(|()| kind(a, "别的"))),
		Step::Wait(2.0),
		check("这次启动已经重建过，不再重建，也不启动它", |a| stopped(a) && found(a).is_empty() && !whole(a) && state(a) == Files::Off && a.index_rebuild == Rebuild::Hopeless, 0.0),
		act("再进一次速览，坏的索引已经没有了", |a| {
			aside(a, |b| std::fs::remove_file(b.index()))?;
			toggle(a).and_then(|()| kind(a, "别的"))
		}),
		Step::Wait(2.0),
		check("格律没有重新打开，还是不启动它", |a| stopped(a) && found(a).is_empty() && state(a) == Files::Off, 0.0),
		act("当作重新打开了格律，没有索引", |a| {
			aside(a, |b| std::fs::remove_file(b.data.join("慢.txt")))?;
			a.index_rebuild = Rebuild::Unused;
			toggle(a).and_then(|()| kind(a, "别的"))
		}),
		check("第一次建，不算重建", |a| found(a) == ["别的.txt"] && a.index_rebuild == Rebuild::Unused, 6.0),
		act("用着的时候它发现索引坏了，卡在错误框上", |a| std::fs::write(bundle(a).data.join("弄坏.txt"), "").map_err(failed)),
		Step::Wait(0.5),
		act("接着输入", |a| kind(a, "别")),
		act("再输入", |a| kind(a, "别的.")),
		check("结束它，重新建好，给出结果", |a| found(a) == ["别的.txt"] && a.index_rebuild == Rebuild::Done, 8.0),
		act("重新打开格律，它一启动就卡住，框是隐藏的", |a| {
			aside(a, |b| std::fs::write(b.data.join("弄坏.txt"), "隐藏"))?;
			a.index_rebuild = Rebuild::Unused;
			toggle(a).and_then(|()| kind(a, "别的"))
		}),
		check("一样能好", |a| found(a) == ["别的.txt"] && a.index_rebuild == Rebuild::Done, 8.0),
		act("又卡住了，这时退出格律", |a| std::fs::write(bundle(a).data.join("弄坏.txt"), "隐藏").map_err(failed)),
		Step::Wait(0.5),
		act("请它退出", |a| aside(a, |_| Ok(()))),
		check("没有留下", stopped, 0.0),
		act("再启动起来", |a| {
			a.index_rebuild = Rebuild::Unused;
			toggle(a).and_then(|()| kind(a, "别的"))
		}),
		check("照常能搜", |a| found(a) == ["别的.txt"], 6.0),
		// 换成用户自己装的那一份。它也由本程序冒充，不碰真的。
		act("在设置里换成自己装的 Everything", |a| {
			toggle(a)?;
			a.open_settings(None);
			tap(a, t::use_external_search())
		}),
		check("记下了，内置的退出，服务留着", |a| current(a).use_external_everything && stopped(a) && bundle(a).service() == Service::Installed, 5.0),
		check("没有在运行，说清楚", |a| finds(a, |l| l == format!("文字：{} · {}", t::external_search_missing(), t::search_desktop_fallback())), 3.0),
		act("存图", |a| rest(a, "外部搜索")),
		act("进速览搜索", |a| toggle(a).and_then(|()| kind(a, "季度"))),
		check("只搜桌面，说明外部的用不了", |a| lost(a) && found(a).is_empty() && rows(a).len() == 1, 4.0),
		act("存图", |a| picture(a, "搜索框-外部不可用")),
		check("没有把内置的启动起来", stopped, 0.0),
		act("这时它启动了", |a| start_external(a)),
		Step::Wait(0.8),
		act("接着输入", |a| kind(a, "季度报告")),
		check("自动接上，搜的是它的索引，锁着的不列", |a| !lost(a) && found(a) == ["季度报告 旧.txt"], 4.0),
		act("它退出了，再输入", |a| {
			external(a).stop_stand_in();
			kind(a, "季度报")
		}),
		check("又只搜桌面，不启动它，也不启动内置的", |a| lost(a) && found(a).is_empty() && external(a).detect().is_err() && stopped(a), 4.0),
		act("再启动它，在设置里重新检测", |a| {
			start_external(a)?;
			toggle(a)?;
			a.open_settings(None);
			Ok(())
		}),
		Step::Wait(0.8),
		act("重新检测", |a| tap(a, crate::text::find::detect_everything())),
		check("连上了", |a| shows(a, &format!("文字：{}", t::external_search_ready())), 3.0),
		act("换回内置的", |a| tap(a, t::built_in_search())),
		check("不用再授权，内置的又启动了", |a| !current(a).use_external_everything && current(a).file_search_enabled && !stopped(a), 8.0),
		check("自己装的那一份不去动它", |a| external(a).detect().is_ok(), 0.0),
		act("在设置里移除索引服务", |a| {
			external(a).stop_stand_in();
			look(a)
		}),
		check("移除的按钮能用了", |a| shows(a, &format!("{}：按钮", t::search_service_remove())), 5.0),
		act("点移除", |a| tap(a, t::search_service_remove())),
		check("再确认一次", |a| finds(a, |l| l.contains(t::search_remove_service())), 3.0),
		act("确认", |a| tap(a, t::search_remove_service())),
		check("关掉了文件搜索，它也退出了", |a| !current(a).file_search_enabled && bundle(a).detect(false) != State::Idle && bundle(a).detect(false).control().is_none(), 5.0),
		check("配置里不再包含固定磁盘", |a| std::fs::read_to_string(bundle(a).config()).is_ok_and(|c| c.contains("auto_include_fixed_volumes=0")), 1.0),
		act("清除打开记录", |a| tap(a, t::clear_file_usage())),
		check("说已清除", |a| finds(a, |l| l.contains(t::cleared_file_usage())), 3.0),
		Step::Quit,
	]);
	steps
}
