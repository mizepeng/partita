//! 在隔离桌面和替身桌面上检查几个小对话框：不透明度、智能分区的条件。只动自己生成的测试文件夹。

use super::check::*;
use super::check_commands::{choose, count, empty, exists, number};
use super::check_settings::{fill, finds, look, probe, shows, slide, tap};
use super::panels::Aim;
use super::*;
use crate::ask::{Answer, Question};
use crate::panel::{Reply, Sent};
use crate::settings::FenceSettings;
use crate::text::settings as t;
use crate::ui::window::{Probe, Stroke};

/// 智能分区的来源，放在测试文件夹里。
const SOURCE: &str = "来源";

pub fn prepare_dialogs(root: &Path) -> Result<Takeover> {
	let takeover = prepare_with(root, false, |settings| settings.fences[3].members.clear())?;
	let made = std::fs::create_dir_all(root.join(SOURCE)).and_then(|()| {
		std::fs::write(root.join(SOURCE).join("大.zip"), vec![0; 3 << 20])?;
		std::fs::write(root.join(SOURCE).join("小.zip"), "小")?;
		std::fs::write(root.join(SOURCE).join("说明.txt"), "说明")
	});
	made.map_err(failed).map(|()| takeover)
}

fn source(app: &App) -> PathBuf {
	desk(app).store_folder().parent().expect("配置在测试文件夹里").join(SOURCE)
}

fn press(app: &mut App, code: u16) -> Result<()> {
	probe(app, Probe::Press(Stroke { code, ..Default::default() }))
}

fn enter(app: &mut App) -> Result<()> {
	press(app, 0x0D)
}

fn escape(app: &mut App) -> Result<()> {
	press(app, 0x1B)
}

/// 配置文件里存着的一个分区。
fn kept(app: &App, title: &str) -> Option<FenceSettings> {
	saved(app).fences.into_iter().find(|f| f.title == title)
}

/// 要求存图时存一张，再列出全部控件。
fn see(app: &mut App, name: &str) -> Result<()> {
	if let Some(folder) = app.sketches.clone() {
		app.tell_panel(Sent::Probe(Probe::Sketch(folder.join(format!("对话框-{name}.png")))));
	}
	look(app)
}

fn opacity(app: &App) -> Option<f64> {
	app.settings_of(number(app, "工作")).and_then(|own| own.opacity)
}

/// 换掉一个文本框里的字，不按回车。
fn put(app: &App, name: &str, text: &str) {
	app.tell_panel(Sent::Probe(Probe::Write(name.to_owned(), text.to_owned())));
}

/// 分区现在画成多不透明。
fn drawn(app: &App) -> f32 {
	fence(app, "工作").tab().skin.surface[3]
}

fn drag(app: &mut App, percent: f64) -> Result<()> {
	slide(app, t::opacity_dialog_title(), percent)
}

/// 分区里有哪些文件。
fn holds(app: &App, title: &str, wanted: &[&str]) -> bool {
	let mut found = names(app, title);
	found.sort();
	let mut wanted: Vec<String> = wanted.iter().map(|w| (*w).to_owned()).collect();
	wanted.sort();
	found == wanted
}

fn says(app: &App, error: &str) -> bool {
	shows(app, &format!("文字：{error}"))
}

pub fn dialogs() -> VecDeque<Step> {
	let check = Step::Check;
	let act = Step::Do;
	let mut steps = VecDeque::new();
	steps.extend(settled());
	// 不透明度。
	steps.extend([
		act("分区菜单里选调整不透明度", |a| choose(a, empty(a, "工作"), "choose:调整…（当前 25%）")),
		check("对话框打开了，从现在的开始", |a| a.panels.len() == 1 && shows(a, &format!("{}：滑块 25", t::opacity_dialog_title())), 5.0),
		act("看一眼", |a| see(a, "不透明度")),
		act("再选一次", |a| {
			a.pick_opacity(number(a, "工作"));
			Ok(())
		}),
		act("拖到 80%", |a| drag(a, 80.0)),
		check("还是一个对话框，分区跟着变了", |a| a.panels.len() == 1 && opacity(a) == Some(0.8) && (drawn(a) - 0.8).abs() < 0.01, 2.0),
		check("还没有保存", |a| kept(a, "工作").is_some_and(|f| f.opacity.is_none()), 0.0),
		act("按右箭头", |a| press(a, 0x27)),
		check("多了 1%", |a| opacity(a) == Some(0.81), 2.0),
		act("按 Esc", escape),
		check("恢复原样", |a| a.panels.is_empty() && opacity(a).is_none() && (drawn(a) - 0.25).abs() < 0.01, 2.0),
		act("再打开", |a| {
			a.pick_opacity(number(a, "工作"));
			drag(a, 60.0)
		}),
		check("预览着", |a| opacity(a) == Some(0.6), 5.0),
		act("按回车", enter),
		check("用上了，也存了", |a| a.panels.is_empty() && opacity(a) == Some(0.6) && kept(a, "工作").is_some_and(|f| f.opacity == Some(0.6)), 3.0),
		act("再打开，拖动", |a| {
			a.pick_opacity(number(a, "工作"));
			drag(a, 10.0)
		}),
		check("预览着", |a| opacity(a) == Some(0.1), 5.0),
		act("这时选跟随全局", |a| a.run(Command::Set(number(a, "工作"), command::Change::GlobalOpacity))),
		check("对话框关了，改成跟随全局", |a| a.panels.is_empty() && opacity(a).is_none(), 0.0),
		Step::Wait(0.3),
		check("没有被改回去", |a| opacity(a).is_none() && (drawn(a) - 0.25).abs() < 0.01, 0.0),
	]);
	// 智能分区的条件。
	steps.extend([
		act("托盘菜单要新建智能分区", |a| a.order(Order::NewSmart)),
		check("对话框打开了，默认最近 7 天", |a| a.panels.len() == 1 && shows(a, &format!("{}：文本 7", t::smart_dialog_modified())), 5.0),
		check("名称和按钮", |a| shows(a, &format!("{}：文本 {}", t::smart_dialog_name(), t::smart_fence_default_title())) && shows(a, "创建：按钮"), 1.0),
		act("看一眼", |a| see(a, "智能分区")),
		act("名称留空", |a| fill(a, t::smart_dialog_name(), " ")),
		act("看一眼", |a| see(a, "智能分区-出错")),
		check("要填名称，对话框还在", |a| says(a, t::smart_dialog_need_name()) && a.panels.len() == 1, 2.0),
		act("来源选不存在的", |a| {
			put(a, t::smart_dialog_name(), "压缩包");
			fill(a, t::smart_dialog_folder(), "Z:/没有")
		}),
		act("看一眼", look),
		check("说不存在", |a| says(a, &t::smart_dialog_folder_missing("Z:/没有")), 2.0),
		act("来源选桌面", |a| {
			let folder = desk(a).folders[0].to_string_lossy().into_owned();
			fill(a, t::smart_dialog_folder(), &folder)
		}),
		act("看一眼", look),
		check("说不能选桌面", |a| says(a, t::smart_dialog_no_desktop()), 2.0),
		act("浏览，选好来源，扩展名和大小也填上", |a| {
			let folder = source(a);
			a.tell_panel(Sent::Reply(Some(Reply::Path(folder))));
			tap(a, t::browse())?;
			put(a, t::smart_dialog_extensions(), ".zip");
			put(a, t::smart_dialog_larger_than(), "1");
			enter(a)
		}),
		check("建好了，只有合条件的", |a| a.panels.is_empty() && exists(a, "压缩包") && holds(a, "压缩包", &["大.zip"]), 4.0),
		check("条件也存了", |a| kept(a, "压缩包").and_then(|f| f.smart).is_some_and(|s| s.modified_within_days == Some(7) && s.min_size_mb == Some(1.0) && s.extensions == ".zip"), 3.0),
		act("分区菜单里选修改条件", |a| choose(a, empty(a, "压缩包"), "choose:修改筛选条件…")),
		check("打开了，填着现在的", |a| shows(a, &format!("{}：文本 1", t::smart_dialog_larger_than())) && shows(a, "确定：按钮"), 5.0),
		act("改名，不限扩展名，换成小于 1 MB", |a| {
			for (name, text) in [(t::smart_dialog_name(), "小文件"), (t::smart_dialog_extensions(), ""), (t::smart_dialog_larger_than(), ""), (t::smart_dialog_smaller_than(), "1")] {
				put(a, name, text);
			}
			enter(a)
		}),
		check("名称和内容都变了", |a| a.panels.is_empty() && !exists(a, "压缩包") && exists(a, "小文件") && holds(a, "小文件", &["小.zip", "说明.txt"]), 4.0),
		act("来源里多一个文件", |a| std::fs::write(source(a).join("又一个.txt"), "又").map_err(failed)),
		check("跟着出现", |a| holds(a, "小文件", &["小.zip", "说明.txt", "又一个.txt"]), 3.0),
		act("再改条件，这时删掉分区", |a| {
			a.edit_smart(number(a, "小文件"));
			a.answers.push_back(Answer::Button(0));
			a.run(Command::Delete(number(a, "小文件")))
		}),
		check("对话框也关了", |a| a.panels.is_empty() && !exists(a, "小文件"), 0.0),
		act("别的程序交来两个文件夹和一个文件", |a| {
			let (one, two) = (source(a), desk(a).store_folder().to_owned());
			let file = one.join("说明.txt");
			a.questions.clear();
			a.smart_folders(vec![one, file, two])
		}),
		check("先问第一个，名称用文件夹名", |a| a.panels.len() == 1 && shows(a, &format!("{}：文本 {SOURCE}", t::smart_dialog_name())), 5.0),
		act("不要", escape),
		check("接着问第二个", |a| a.opened_panels == 8 && a.panels.len() == 1 && matches!(a.panels[0].aim, Aim::Fresh(..)) && finds(a, |l| l.starts_with(t::smart_dialog_folder()) && !l.ends_with(SOURCE)), 5.0),
		act("也不要", escape),
		check("最后说那个不是文件夹", |a| a.panels.is_empty() && matches!(a.questions.last(), Some(Question::Message { text, .. }) if text.contains("说明.txt") && !text.contains("来源\n")), 3.0),
		check("一个也没建", |a| count(a) == 3 && !exists(a, SOURCE), 0.0),
		Step::Quit,
	]);
	steps
}
