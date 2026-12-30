//! 在隔离桌面和替身桌面上检查第三方的预览工具。QuickLook、Peek、Seer、Pulse 都是本程序的替身，只把收到的写下来，
//! 不找、不启动也不联系真的那几个。

use super::check::*;
use super::check_keyboard::see;
use super::check_settings::{fill, finds, look, pick, probe, rest, shows, tap};
use super::*;
use crate::hook::Seen;
use crate::panel::{Reply, Sent};
use crate::settings::{BackgroundEffect, PreviewProvider};
use crate::text::settings::{self as t, Page};
use crate::tools::find::{locate, look as look_for};
use crate::tools::{extension, stand_in};

const QUICK_LOOK: &str = "Programs\\QuickLook\\QuickLook.exe";
const PEEK: &str = "PowerToys\\WinUI3Apps\\PowerToys.Peek.UI.exe";
const SEER: &str = "Programs\\Seer\\Seer.exe";
const PULSE: &str = "Programs\\Pulse\\pulse.exe";

pub fn prepare_tools(root: &Path) -> Result<Takeover> {
	stand_in::use_folder(&root.join("替身"));
	let takeover = prepare_with(root, false, |settings| settings.set_preview(PreviewProvider::QuickLook))?;
	std::fs::create_dir_all(root.join("替身")).map_err(failed)?;
	for name in ["慢的.txt", "两个 空格 {path}.txt"] {
		std::fs::write(root.join("映射").join(name), name).map_err(failed)?;
	}
	Ok(takeover)
}

fn here(name: &str) -> PathBuf {
	stand_in::folder().expect("准备时设好了").join(name)
}

fn put(name: &str) -> Result<()> {
	stand_in::put(&here(name)).map_err(failed)
}

/// 替身收到的，一行一件。
fn heard() -> Vec<String> {
	std::fs::read_to_string(here(stand_in::RECORD)).unwrap_or_default().lines().map(str::to_owned).collect()
}

/// 先前收到的不算了。
fn forget() -> Result<()> {
	std::fs::write(here(stand_in::RECORD), "").map_err(failed)
}

/// 映射分区里的文件的完整路径。
fn file(app: &App, name: &str) -> String {
	PathBuf::from(&desk(app).settings.fences.iter().find(|f| f.title == "映射").expect("准备时放好了").folder_path).join(name).to_string_lossy().into_owned()
}

fn choose(app: &mut App, name: &str, extend: bool) -> Result<()> {
	let wanted = PathBuf::from(file(app, name));
	let index = fence(app, "映射").items().iter().position(|i| i.path.as_ref() == Some(&wanted)).ok_or_else(|| failed(std::io::Error::other(name.to_owned())))?;
	let at = At { screen: 0, home: Home::Fence(super::check_fences::index(app, "映射")), index };
	app.focus = Some(tab(app, "映射").number);
	if extend {
		app.set_selected(at, true);
		app.dirty = true;
	} else {
		app.land_on(at, false);
	}
	Ok(())
}

fn space(app: &mut App) -> Result<()> {
	app.key(crate::keys::Key::Preview, Mods::default())
}

fn show(app: &mut App, name: &str) -> Result<()> {
	forget()?;
	choose(app, name, false)?;
	space(app)
}

fn switch(app: &mut App, tool: PreviewProvider) -> Result<()> {
	let old = desk(app).settings.clone();
	app.desk.as_mut().expect("接管着桌面").settings.set_preview(tool);
	app.settings_changed(&old);
	Ok(())
}

/// 收到的正好是这几件。
fn heard_only(wanted: &[String]) -> bool {
	heard() == wanted
}

fn folder(app: &App) -> String {
	file(app, "").trim_end_matches('\\').to_owned()
}

fn ready(app: &App) -> bool {
	app.readiness.usable && crate::hook::SPACE.load(Ordering::Relaxed)
}

/// 看得见的替身窗口。
fn window() -> Option<HWND> {
	unsafe { FindWindowW(crate::tools::peek::CLASS, None) }.ok().filter(|&w| unsafe { IsWindowVisible(w) }.as_bool())
}

fn sketch_page(app: &mut App, name: &str) -> Result<()> {
	rest(app, name)
}

pub fn third_party() -> VecDeque<Step> {
	let check = Step::Check;
	let act = Step::Do;
	let mut steps = VecDeque::from(settled());
	steps.extend([
		// 还没有装。
		act("没装 QuickLook 时按空格", |a| show(a, "映射甲.txt")),
		check("查过了，什么也不做，空格留给资源管理器", |a| a.seeking.is_none() && a.sought == 1 && !a.readiness.usable && !crate::hook::SPACE.load(Ordering::Relaxed) && heard().is_empty() && a.preview.is_none(), 2.0),
		act("装上它，再按一次没有接下来的空格", |a| {
			put(QUICK_LOOK)?;
			see(a, &[Seen::Spared])
		}),
		Step::Wait(0.3),
		check("一分钟内不反复去找", |a| !a.readiness.usable, 0.5),
		act("按空格时马上重新找", space),
		check("启动了它，把文件交给它", |a| heard_only(&[format!("QuickLook.exe 打开  在 {}", here("Programs\\QuickLook").display()), format!("QuickLook.exe 收到 QuickLook.App.PipeMessages.Toggle|{}", file(a, "映射甲.txt"))]), 4.0),
		check("以后的空格由本程序接下", ready, 1.0),
		act("它开着时看另一个", |a| show(a, "映射丙.txt")),
		check("不再启动，只说一句", |a| heard_only(&[format!("QuickLook.exe 收到 QuickLook.App.PipeMessages.Toggle|{}", file(a, "映射丙.txt"))]), 2.0),
		act("没有选中时", |a| {
			a.select(None, false);
			Ok(())
		}),
		check("空格留给资源管理器", |_| !crate::hook::SPACE.load(Ordering::Relaxed), 1.0),
		// 等工具的时候变了。
		act("按空格以后马上选了别的", |a| {
			show(a, "映射甲.txt")?;
			choose(a, "映射丁.log", false)
		}),
		check("不打开", |a| a.seeking.is_none(), 1.0),
		act("按空格以后马上换了工具", |a| {
			space(a)?;
			switch(a, PreviewProvider::Seer)
		}),
		check("也不打开", |a| a.seeking.is_none(), 1.0),
		act("换回来，连按两次空格", |a| {
			switch(a, PreviewProvider::QuickLook)?;
			space(a)?;
			space(a)
		}),
		check("第二次是不看了", |a| a.seeking.is_none(), 0.5),
		Step::Wait(0.3),
		check("它什么也没有收到", |_| heard().is_empty(), 0.1),
		// Seer
		act("装上 Seer", |a| {
			put(SEER)?;
			switch(a, PreviewProvider::Seer)
		}),
		Step::Wait(0.2),
		act("用它看名字里有空格的", |a| show(a, "两个 空格 {path}.txt")),
		check("带着完整的路径启动，停在文件所在的文件夹", |a| heard_only(&[format!("Seer.exe 打开 {} 在 {}", file(a, "两个 空格 {path}.txt"), folder(a))]), 3.0),
		// 自己指定的程序
		act("指定一个程序，带上参数", |a| {
			put(stand_in::CUSTOM)?;
			switch(a, PreviewProvider::Custom)?;
			let old = desk(a).settings.clone();
			let settings = &mut a.desk.as_mut().expect("接管着桌面").settings;
			settings.custom_preview_path = Some(format!(" \"{}\" ", here(stand_in::CUSTOM).display()));
			settings.custom_preview_args = "--view \"{PATH}\" --top".to_owned();
			a.settings_changed(&old);
			Ok(())
		}),
		check("它在，空格由本程序接下", ready, 1.0),
		act("看两个文件", |a| {
			choose(a, "映射甲.txt", true)?;
			forget()?;
			space(a)
		}),
		check("只带第一个，参数都在", |a| heard_only(&[format!("{} 打开 --view、{}、--top 在 {}", stand_in::CUSTOM, file(a, "两个 空格 {path}.txt"), folder(a))]), 3.0),
		// Peek
		act("换成 Peek", |a| {
			put(PEEK)?;
			switch(a, PreviewProvider::PowerToysPeek)
		}),
		check("它在", ready, 1.0),
		act("看选中的两个", |a| {
			forget()?;
			space(a)
		}),
		check("两个都带上，键盘停着的在前面", |a| heard_only(&[format!("PowerToys.Peek.UI.exe 打开 {}、{} 在 {}", file(a, "两个 空格 {path}.txt"), file(a, "映射甲.txt"), folder(a))]) && window().is_some(), 5.0),
		check("它的窗口到前台不算切走", |a| window().is_some_and(|w| a.is_tool_window(w)), 0.5),
		act("再按一次", space),
		check("收起了", |_| heard().last().is_some_and(|l| l == "PowerToys.Peek.UI.exe 收起") && window().is_none(), 3.0),
		act("看一个", |a| show(a, "映射丙.txt")),
		check("开着", |_| window().is_some(), 4.0),
		act("换一个", |a| show(a, "映射丁.log")),
		check("先关旧的再开新的", |a| heard_only(&["PowerToys.Peek.UI.exe 收起".to_owned(), format!("PowerToys.Peek.UI.exe 打开 {} 在 {}", file(a, "映射丁.log"), folder(a))]) && window().is_some(), 5.0),
		act("它自己关了", |_| {
			forget()?;
			unsafe { PostMessageW(window(), WM_CLOSE, WPARAM(0), LPARAM(0)) }
		}),
		check("没了", |_| window().is_none(), 2.0),
		act("再按空格", space),
		check("重新打开，不当成收起", |a| heard().last().is_some_and(|l| *l == format!("PowerToys.Peek.UI.exe 打开 {} 在 {}", file(a, "映射丁.log"), folder(a))) && window().is_some(), 4.0),
		act("换一个慢的", |a| show(a, "慢的.txt")),
		check("旧的关了", |_| heard().len() >= 2, 4.0),
		act("窗口还没出来又按了一次", |a| {
			NOTED.set(u64::from(window().is_some()));
			space(a)
		}),
		check("等窗口出来以后收起，不会留一个关不掉的", |a| NOTED.get() == 0 && heard_only(&["PowerToys.Peek.UI.exe 收起".to_owned(), format!("PowerToys.Peek.UI.exe 打开 {} 在 {}", file(a, "慢的.txt"), folder(a)), "PowerToys.Peek.UI.exe 收起".to_owned()]), 4.0),
		// Pulse
		act("换成 Pulse，它还没有运行", |a| {
			put(PULSE)?;
			std::fs::write(here(extension::FILE), extension::sample()).map_err(failed)?;
			switch(a, PreviewProvider::Pulse)
		}),
		Step::Wait(0.3),
		act("按空格", |a| show(a, "映射甲.txt")),
		check("插件没有连上，什么也不做", |a| a.seeking.is_none() && !a.readiness.usable && heard().is_empty(), 1.0),
		// 设置窗口
		act("打开设置", |a| {
			a.open_settings(Some(Page::General));
			look(a)
		}),
		check("几个工具都查到了", |a| ["QuickLook：单选 否", "PowerToys Peek：单选 否", "Seer：单选 否"].iter().all(|l| shows(a, l)) && shows(a, &format!("{}：单选 是", t::preview_pulse())), 5.0),
		check("各自的状态也写着", |a| shows(a, &format!("文字：{}", t::preview_tool_running())) && shows(a, &format!("文字：{}", t::preview_tool_installed())) && shows(a, &format!("文字：{}", t::preview_tool_installed_not_running())), 1.0),
		check("插件可以由格律装上", |a| shows(a, &format!("文字：{}", t::pulse_install_hint())) && shows(a, &format!("{}：按钮", t::pulse_install())) && shows(a, &format!("{}：按钮", t::pulse_export())), 1.0),
		act("往下看", |a| sketch_page(a, "预览工具-Pulse")),
		act("导出", |a| {
			a.tell_panel(Sent::Reply(Some(Reply::Path(here("导出.pulse-ext")))));
			tap(a, t::pulse_export())?;
			look(a)
		}),
		check("存好了，说一句", |a| shows(a, &format!("文字：{}", t::pulse_exported())) && std::fs::read(here("导出.pulse-ext")).is_ok_and(|d| d == extension::sample()), 2.0),
		act("关掉提示，点安装", |a| {
			probe(a, crate::ui::window::Probe::Press(crate::ui::window::Stroke { code: 0x1B, ..Default::default() }))?;
			tap(a, t::pulse_install())?;
			look(a)
		}),
		check("先说清楚再装", |a| shows(a, &format!("文字：{}", t::pulse_consent())) && !here("Pulse\\extensions").exists(), 2.0),
		act("同意", |a| {
			tap(a, t::pulse_install())?;
			look(a)
		}),
		check("装好了，要用户启动 Pulse", |a| shows(a, &format!("文字：{}", t::pulse_start())) && shows(a, &format!("文字：{}", t::pulse_installed())) && here("Pulse\\extensions\\registry.json").is_file(), 3.0),
		act("启动 Pulse 的替身，点重新检测", |a| {
			forget()?;
			std::process::Command::new(here(PULSE)).spawn().map_err(failed)?;
			tap(a, t::redetect())
		}),
		check("连上了", |a| look_for(PreviewProvider::Pulse, locate(PreviewProvider::Pulse)).ready && finds(a, |_| true), 3.0),
		act("再检测一次", |a| {
			tap(a, t::redetect())?;
			look(a)
		}),
		check("写着就绪，不用再装", |a| shows(a, &format!("文字：{}", t::preview_pulse_ready())) && !a.replies.last().is_some_and(|r| r.contains(t::pulse_start())), 2.0),
		act("用它看", |a| {
			forget()?;
			space(a)
		}),
		check("收到了路径", |a| heard_only(&[format!("pulse.exe 收到 50500001 {}", file(a, "映射甲.txt"))]), 2.0),
		check("以后的空格由本程序接下", ready, 1.0),
		act("改用内置预览", |a| {
			tap(a, t::built_in_preview())?;
			look(a)
		}),
		check("跟着格律的外观", |a| desk(a).settings.preview() == PreviewProvider::BuiltIn && shows(a, &format!("{}：勾选 是", t::preview_follow())), 2.0),
		act("另选一种背景", |a| {
			tap(a, t::preview_follow())?;
			pick(a, t::preview_background(), text::effect_name(BackgroundEffect::Acrylic, false))?;
			look(a)
		}),
		check("存进设置里了", |a| !desk(a).settings.preview_follows_appearance && desk(a).settings.preview_background == Some(BackgroundEffect::Acrylic), 2.0),
		act("存图", |a| sketch_page(a, "预览工具-内置")),
		act("用它自己的外观", |a| pick(a, t::preview_background(), t::preview_default())),
		check("设置里去掉了", |a| desk(a).settings.preview_background.is_none(), 2.0),
		act("改用自己指定的程序", |a| {
			tap(a, t::preview_custom())?;
			fill(a, text::find::preview_path(), "  D:\\工具\\看图.exe ")?;
			fill(a, text::find::preview_args(), " ")?;
			look(a)
		}),
		check("路径去了空白，参数空着就用原来的", |a| {
			let s = &desk(a).settings;
			s.preview() == PreviewProvider::Custom && s.custom_preview_path.as_deref() == Some("D:\\工具\\看图.exe") && s.custom_preview_args == "\"{path}\""
		}, 2.0),
		check("没有这个程序，空格留给资源管理器", |a| !a.readiness.usable && a.readiness.choice.as_ref().is_some_and(|c| c.custom.is_some()), 1.0),
		act("点浏览选一个", |a| {
			a.tell_panel(Sent::Reply(Some(Reply::Path(here(stand_in::CUSTOM)))));
			tap(a, t::browse())?;
			look(a)
		}),
		check("换成了它", |a| desk(a).settings.custom_preview_path.as_ref().is_some_and(|p| Path::new(p) == here(stand_in::CUSTOM)) && a.readiness.usable, 2.0),
		act("存图", |a| sketch_page(a, "预览工具-自定义")),
		act("删掉 Seer，再打开一次这一页", |a| {
			std::fs::remove_file(here(SEER)).map_err(failed)?;
			tap(a, t::redetect())?;
			look(a)
		}),
		check("没装的选不了", |a| shows(a, "×Seer：单选 否") && shows(a, &format!("文字：{}", t::preview_tool_not_found())), 2.0),
		act("关掉预览", |a| tap(a, t::preview_off())),
		check("空格留给资源管理器", |a| desk(a).settings.preview() == PreviewProvider::None && !crate::hook::SPACE.load(Ordering::Relaxed), 2.0),
		act("按空格", |a| show(a, "映射甲.txt")),
		check("什么也不做", |a| heard().is_empty() && a.preview.is_none() && a.seeking.is_none(), 0.3),
		act("让替身都退出", |_| std::fs::write(here(stand_in::OVER), "").map_err(failed)),
		check("都退了", |_| [PreviewProvider::QuickLook, PreviewProvider::Pulse].iter().all(|&k| !look_for(k, None).running) && window().is_none(), 2.0),
		Step::Quit,
	]);
	steps
}
