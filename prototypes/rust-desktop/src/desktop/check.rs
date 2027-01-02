//! 在隔离桌面里用替身桌面检查助手进程。扮演主程序的角色，不建界面。

use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Child, Command as Program, Stdio};
use std::sync::mpsc::{Receiver, channel};
use std::time::Duration;

use windows::Win32::UI::Shell::{SVSI_EDIT, SVSI_FOCUSED, SVSI_SELECT};
use windows::Win32::UI::WindowsAndMessaging::{GetPropW, SW_SHOWNA, ShowWindowAsync};
use windows::core::Result;

use super::agent::{Command, Event, Link, bridge_for};
use super::host;
use super::layout::{Monitor, Snapshot};
use super::stand_in::ERASED;
use super::view::{Source, View};
use crate::clock::is_windows_10;
use crate::metrics::{self, log, now};
use crate::model::{Point, Rect};
use crate::text::same;

/// 替身桌面的进程，丢弃时结束它。
pub struct StandIn {
	child: Child,
	pub bridge: PathBuf,
}

impl StandIn {
	/// `free` 是关着自动排列。
	pub fn start(folder: &Path, free: bool) -> std::io::Result<Self> {
		let bridge = bridge_for(folder);
		// 上一次留下的已经不能用了，等新的出现才算准备好。
		let _ = std::fs::remove_file(&bridge);
		let mut program = Program::new(std::env::current_exe()?);
		program.arg("--stand-in").arg(metrics::log_path()).arg(folder).arg(&bridge);
		if free {
			program.arg("--free");
		}
		// 管道断开它就退出，本程序意外退出时也不会留下它。
		let child = program.stdin(Stdio::piped()).spawn()?;
		let result = Self { child, bridge };
		if wait(10.0, || result.bridge.exists()) { Ok(result) } else { Err(std::io::Error::other("替身桌面没有准备好")) }
	}
}

impl StandIn {
	/// 让它学 Windows 10 的资源管理器做一件事，见 `stand_in::TRICKS`。
	fn play(&mut self, trick: &str) {
		let _ = writeln!(self.child.stdin.as_ref().expect("建了管道"), "{trick}");
	}
}

impl Drop for StandIn {
	fn drop(&mut self) {
		let _ = self.child.kill();
		let _ = self.child.wait();
	}
}

type Events = Receiver<Option<Event>>;

/// 每 20 毫秒看一次，直到成立或超时。
fn wait(seconds: f64, mut done: impl FnMut() -> bool) -> bool {
	let end = now() + seconds;
	loop {
		if done() {
			return true;
		}
		if now() > end {
			return false;
		}
		std::thread::sleep(Duration::from_millis(20));
	}
}

struct Check {
	link: Option<Link>,
	events: Events,
	source: Source,
	last: Snapshot,
	/// 收到过的其他事件。
	heard: Vec<Event>,
	gone: bool,
	passed: usize,
	failed: usize,
}

impl Check {
	fn connect(source: &Source) -> (Link, Events) {
		let (sender, events) = channel();
		let link = Link::start(source, move |event| _ = sender.send(event)).expect("系统无法创建进程");
		(link, events)
	}

	fn listen(&mut self) {
		for event in self.events.try_iter() {
			match event {
				Some(Event::Snapshot(snapshot)) => self.last = snapshot,
				Some(event) => self.heard.push(event),
				None => self.gone = true,
			}
		}
	}

	/// 等到成立，记下结果。
	fn expect(&mut self, what: &str, seconds: f64, mut done: impl FnMut(&mut Self) -> bool) {
		let started = now();
		let ok = wait(seconds, || {
			self.listen();
			done(self)
		});
		if ok {
			self.passed += 1;
			log(format_args!("通过：{what}（{:.0} 毫秒）", (now() - started) * 1000.0));
		} else {
			self.failed += 1;
			log(format_args!("没有通过：{what}"));
		}
	}

	fn send(&mut self, command: Command) {
		self.link.as_mut().expect("助手还连着").send(&command);
	}

	fn has(&self, name: &str) -> bool {
		self.last.items.iter().any(|e| Path::new(&e.key).file_name().is_some_and(|n| same(&n.to_string_lossy(), name)))
	}
}

fn visible() -> bool {
	host::find().is_some_and(|desktop| desktop.is_visible())
}

/// `root` 里要有生成好的假桌面。返回是否全部通过。
pub fn run(root: &Path) -> Result<bool> {
	let folder = root.join("桌面");
	let count = std::fs::read_dir(&folder).map_or(0, Iterator::count);
	let mut stand_in = StandIn::start(&folder, false).map_err(|error| windows::core::Error::new(windows::Win32::Foundation::E_FAIL, error.to_string()))?;
	let source = Source::StandIn(stand_in.bridge.clone());
	let (link, events) = Check::connect(&source);
	let mut check = Check { link: Some(link), events, source, last: Snapshot::default(), heard: Vec::new(), gone: false, passed: 0, failed: 0 };

	check.expect("隔离桌面上拒绝读取真实桌面", 0.0, |_| host::find().is_some_and(|desktop| View::open(&Source::Explorer, desktop).is_err()));
	check.expect("读到全部图标", 5.0, |c| c.last.items.len() == count);
	check.expect("读到排列方式和图标大小", 0.0, |c| c.last.auto_arrange && c.last.icon_size == 48 && c.last.spacing.x > 0);
	check.expect("分得清文件、文件夹", 0.0, |c| c.last.items.iter().all(|e| e.file && e.folder == Path::new(&e.key).is_dir()));
	check.expect("没要求时不藏列表", 0.0, |_| visible());
	check.send(Command::Hide);
	check.expect("藏起系统图标", 1.0, |_| !visible());
	if let Some(desktop) = host::find() {
		let _ = unsafe { ShowWindowAsync(desktop.list, SW_SHOWNA) };
		// 马上就会被藏回去，要不停地看才看得到。
		let end = now() + 1.0;
		let seen = std::iter::repeat_with(visible).take_while(|_| now() < end).any(|shown| shown);
		check.expect("别人显示了列表", 0.0, |_| seen);
		check.expect("又显示出来时藏回去", 1.0, |_| !visible());
	}

	let file = folder.join("新来的.txt");
	let _ = std::fs::write(&file, "");
	check.expect("新文件出现在快照里", 3.0, |c| c.has("新来的.txt"));
	let renamed = folder.join("改过名.txt");
	let _ = std::fs::rename(&file, &renamed);
	check.expect("报告改名", 1.0, |c| c.heard.contains(&Event::Renamed { from: file.clone(), to: renamed.clone() }));
	check.expect("快照跟着改名", 3.0, |c| c.has("改过名.txt") && !c.has("新来的.txt"));
	let (link, backup) = (folder.join("替换.lnk"), folder.join("替换.lnk.bak"));
	let _ = std::fs::write(&link, "");
	check.expect("快捷方式出现", 3.0, |c| c.has("替换.lnk"));
	let _ = std::fs::rename(&link, &backup);
	check.expect("快捷方式换成了备份", 3.0, |c| c.has("替换.lnk.bak"));
	check.expect("替换快捷方式不算改名", 0.0, |c| !c.heard.iter().any(|e| matches!(e, Event::Renamed { from, .. } if *from == link)));
	check.heard.clear();
	let _ = std::fs::write(&renamed, "内容");
	check.expect("报告内容变了", 3.0, |c| c.heard.iter().any(|e| matches!(e, Event::Touched(paths) if paths.contains(&renamed))));

	// 和右键新建文件夹以后一样，让系统在藏着的列表里开始改名。
	let target = renamed.to_string_lossy().into_owned();
	let edited = host::find().and_then(|desktop| View::open(&check.source, desktop).ok()).is_some_and(|view| view.select(&target, (SVSI_EDIT.0 | SVSI_SELECT.0 | SVSI_FOCUSED.0) as u32).is_ok());
	check.expect("让系统列表开始改名", 0.0, |_| edited);
	check.expect("接手系统列表里的改名", 2.0, |c| c.heard.iter().any(|e| matches!(e, Event::Renaming(key) if same(key, &target))));
	for made in [&renamed, &backup] {
		let _ = std::fs::remove_file(made);
	}
	check.expect("删掉以后从快照里消失", 3.0, |c| !c.has("改过名.txt") && !c.has("替换.lnk.bak"));

	check.heard.clear();
	check.send(Command::Relayout);
	check.expect("缩放变化后先显示出来重新排", 1.0, |_| visible());
	check.expect("排好以后藏回去", 6.0, |c| c.heard.contains(&Event::Relaid) && !visible());

	// 换成关着自动排列的，相当于资源管理器重启。
	check.heard.clear();
	drop(stand_in);
	stand_in = StandIn::start(&folder, true).map_err(|error| windows::core::Error::new(windows::Win32::Foundation::E_FAIL, error.to_string()))?;
	check.expect("发现资源管理器重启", 5.0, |c| c.heard.contains(&Event::Replaced));
	check.expect("重启后重新藏起来", 3.0, |_| !visible());
	check.expect("重启后重新读到图标", 5.0, |c| !c.last.auto_arrange && c.last.items.len() == count);
	move_icons(&mut check);
	wander(&mut check, &mut stand_in);

	idle(&mut check);
	// 主程序正常退出：管道断开。
	check.link = None;
	check.expect("主程序退出后恢复图标", 2.0, |_| visible());

	// 主程序被强制结束。另起一个进程来扮演它。
	let holder = Program::new(std::env::current_exe().unwrap_or_default()).arg("--hold-desktop").arg(metrics::log_path()).arg(&stand_in.bridge).spawn();
	if let Ok(mut holder) = holder {
		check.expect("另一个主程序藏起图标", 5.0, |_| !visible());
		let _ = holder.kill();
		let _ = holder.wait();
		check.expect("主程序被强制结束后恢复图标", 2.0, |_| visible());
	}

	// 助手被强制结束：主程序会知道，再起一个就接着看住。
	let (link, events) = Check::connect(&check.source);
	(check.link, check.events, check.gone) = (Some(link), events, false);
	check.send(Command::Hide);
	check.expect("新的助手藏起图标", 3.0, |_| !visible());
	let _ = unsafe { windows::Win32::System::Threading::TerminateProcess(check.link.as_ref().expect("刚刚启动").process(), 1) };
	check.expect("助手没了时主程序知道", 2.0, |c| c.gone);
	let (link, events) = Check::connect(&check.source);
	(check.link, check.events, check.gone) = (Some(link), events, false);
	check.send(Command::Hide);
	check.expect("重新启动的助手读到图标", 5.0, |c| c.last.items.len() == count);
	check.link = None;
	check.expect("最后恢复原样", 2.0, |_| visible());
	log(format_args!("桌面助手检查：{} 项通过，{} 项没有通过", check.passed, check.failed));
	Ok(check.failed == 0)
}

/// 把两个图标挪到空格子上，再读回来看是不是那里。
fn move_icons(check: &mut Check) {
	let (width, height) = unsafe {
		use windows::Win32::UI::WindowsAndMessaging::{GetSystemMetrics, SM_CXSCREEN, SM_CYSCREEN};
		(GetSystemMetrics(SM_CXSCREEN), GetSystemMetrics(SM_CYSCREEN))
	};
	let scale = unsafe { windows::Win32::UI::HiDpi::GetDpiForSystem() } as f32 / 96.0;
	let monitors = [Monitor { area: Rect::new(0, 0, width, height), work: Rect::new(0, 0, width, height - 72), scale }];
	let Some(first) = check.last.items.first().map(|e| check.last.cell(&monitors, e.at)) else {
		return;
	};
	let keys: Vec<String> = check.last.items.iter().take(2).map(|e| e.key.clone()).collect();
	let spacing = check.last.spacing;
	let cells = [Point { x: first.x + spacing.x * 9, y: first.y + spacing.y * 2 }, Point { x: first.x + spacing.x * 11, y: first.y + spacing.y * 5 }];
	let points: Vec<Point> = cells.iter().map(|&c| check.last.position(&monitors, c)).collect();
	check.send(Command::Move { keys: keys.clone(), points: points.clone() });
	let place = |snapshot: &Snapshot, key: &str| snapshot.find(key).map(|e| e.at);
	check.expect("图标挪到指定的格子", 3.0, |c| keys.iter().zip(&points).all(|(key, to)| place(&c.last, key).is_some_and(|at| (at.x - to.x).abs() < spacing.x / 4 && (at.y - to.y).abs() < spacing.y / 4)));
	for (key, to) in keys.iter().zip(&points) {
		if let Some(at) = place(&check.last, key) {
			log(format_args!("要挪到 ({}, {})，实际在 ({}, {})，间距 {} × {}", to.x, to.y, at.x, at.y, spacing.x, spacing.y));
		}
	}
}

/// 图标视图搬到 `WorkerW` 里再搬回来，Windows 10 上换壁纸就会这样。
fn wander(check: &mut Check, stand_in: &mut StandIn) {
	let at = |class: &'static str| move |_: &mut Check| host::find().is_some_and(|d| host::class_is(d.host, class));
	check.heard.clear();
	stand_in.play("move");
	check.expect("图标视图搬进 WorkerW 也找得到", 2.0, at("WorkerW"));
	std::thread::sleep(Duration::from_secs(1));
	check.expect("不当成资源管理器重启，图标还藏着", 0.0, |c| !c.heard.contains(&Event::Replaced) && !visible());
	let started = now();
	let same = (0..1000).filter_map(|_| host::find()).count();
	log(format_args!("在 WorkerW 里找桌面 {same} 次用了 {:.1} 毫秒", (now() - started) * 1000.0));
	check.expect("里面的窗口都算桌面", 0.0, |_| host::find().is_some_and(|d| [d.host, d.view, d.list].into_iter().all(host::is_desktop)) && host::progman().is_some_and(|p| host::is_desktop(p.0)));

	let erased = || host::find().map_or(0, |d| unsafe { GetPropW(d.host, ERASED) }.0.addr());
	// 依次做几件事，每件做完等这么多毫秒，返回这期间桌面背景画了几次。
	let mut play = |tricks: &[(&str, u64)]| {
		let before = erased();
		for &(trick, after) in tricks {
			stand_in.play(trick);
			std::thread::sleep(Duration::from_millis(after));
		}
		erased() - before
	};
	// 反馈者的日志里临时的壁纸窗口只铺几十毫秒，开着淡入切换主题时有几层叠着，铺一秒多，最后一起撤走。
	let short = play(&[("lay", 60), ("lift", 900)]);
	let covered = play(&[("lay", 1200), ("fade", 30), ("fade", 1000), ("lift", 600)]);
	let bare = play(&[("lift", 15), ("lift", 900)]);
	let resident = play(&[("lay", 100), ("fade", 1000), ("lift", 900)]);
	log(format_args!("桌面背景画了几次：铺几十毫秒就撤走 {short}，还有壁纸层时 {covered}，几层都撤走 {bare}，只撤走淡入的那层 {resident}"));
	if is_windows_10() {
		check.expect("临时的壁纸窗口撤走以后重画背景", 0.0, |_| short > 0);
		check.expect("还有壁纸层盖着时不重画", 0.0, |_| covered == 0);
		check.expect("铺了一秒多、有几层叠着的，都撤走以后也重画背景", 0.0, |_| bare > 0);
		check.expect("常驻的壁纸层还在时不重画", 0.0, |_| resident == 0);
	} else {
		check.expect("不是 Windows 10 时不去重画", 0.0, |_| short + covered + bare + resident == 0);
	}
	play(&[("lift", 0)]);
	stand_in.play("back");
	check.expect("搬回 Progman 也找得到", 2.0, at("Progman"));
	std::thread::sleep(Duration::from_secs(1));
	check.expect("搬回来以后照样藏着", 0.0, |c| !c.heard.contains(&Event::Replaced) && !visible());
}

/// 静止时助手占多少。
fn idle(check: &mut Check) {
	std::thread::sleep(Duration::from_secs(2));
	let process = check.link.as_ref().expect("助手还连着").process();
	let before = metrics::exact_cpu_seconds_of(process);
	std::thread::sleep(Duration::from_secs(9));
	let used = (metrics::exact_cpu_seconds_of(process) - before) / 9.0 * 100.0;
	log(format_args!("桌面助手静止时：私有内存 {:.1} MB，占一个核的 {used:.2}%", metrics::private_memory(process)));
}

/// 扮演会被强制结束的主程序：藏起图标以后什么也不做。
pub fn hold(bridge: &Path) {
	let mut link = Check::connect(&Source::StandIn(bridge.to_owned())).0;
	link.send(&Command::Hide);
	std::thread::sleep(Duration::from_secs(60));
}
