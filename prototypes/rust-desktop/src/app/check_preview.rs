//! 在隔离桌面和替身桌面上检查文件预览。文件是 `tools/Make-PreviewFiles.py` 生成的，放在自己的测试文件夹里。
//! 不出声、不动剪贴板，打开文件只记次数。

use std::cell::Cell;

use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::GW_OWNER;

use super::check::*;
use super::*;
use crate::settings::BackgroundEffect;
use crate::text::settings as t;
use crate::ui::window::{Probe, Stroke};
use crate::viewer::borrow::Act;
use crate::viewer::{Lend, Sent};

/// 生成好的测试文件在这个环境变量说的目录里。
const FILES: &str = "PARTITA_PREVIEW_FILES";

fn copy(from: &Path, to: &Path) -> std::io::Result<()> {
	std::fs::create_dir_all(to)?;
	for entry in std::fs::read_dir(from)? {
		let entry = entry?;
		let to = to.join(entry.file_name());
		if entry.file_type()?.is_dir() {
			copy(&entry.path(), &to)?;
		} else {
			std::fs::copy(entry.path(), to)?;
		}
	}
	Ok(())
}

pub fn prepare_preview(root: &Path) -> Result<Takeover> {
	let takeover = prepare_with(root, false, |_| {})?;
	let from = std::env::var_os(FILES).ok_or_else(|| failed(std::io::Error::other(format!("没有设环境变量 {FILES}"))))?;
	copy(Path::new(&from), &root.join("映射")).map_err(failed)?;
	Ok(takeover)
}

/// 映射分区里的一个文件。扩展名显不显示跟着这台电脑的设置，所以按路径找。
fn file(app: &App, name: &str) -> At {
	let fence = super::check_fences::index(app, "映射");
	let index = fence_items(app).position(|n| n == name).expect("测试文件在分区里");
	At { screen: 0, home: Home::Fence(fence), index }
}

/// 用键盘选中它。
fn choose(app: &mut App, name: &str) -> Result<()> {
	let at = file(app, name);
	app.focus = Some(tab(app, "映射").number);
	app.land_on(at, false);
	Ok(())
}

fn fence_items(app: &App) -> impl Iterator<Item = String> {
	fence(app, "映射").items().iter().map(|i| i.path.as_ref().and_then(|p| p.file_name()).unwrap_or_default().to_string_lossy().into_owned())
}

thread_local! {
	/// 什么时候问过一遍。一直问的话，它忙着回答，轮不到画面和定时器。
	static ASKED: Cell<f64> = const { Cell::new(0.0) };
}

fn tell(app: &mut App, probe: Probe) -> Result<()> {
	app.replies.clear();
	ASKED.set(0.0);
	app.tell_preview(Sent::Probe(probe));
	Ok(())
}

fn stroke(app: &mut App, stroke: Stroke) -> Result<()> {
	tell(app, Probe::Press(stroke))
}

fn press(app: &mut App, code: VIRTUAL_KEY) -> Result<()> {
	stroke(app, Stroke { code: code.0, ..Default::default() })
}

fn control(app: &mut App, code: VIRTUAL_KEY) -> Result<()> {
	stroke(app, Stroke { code: code.0, control: true, ..Default::default() })
}

fn tap(app: &mut App, name: &str) -> Result<()> {
	tell(app, Probe::Click(name.to_owned()))
}

/// 预览窗口现在的控件和内容，每行一个。
fn lines(app: &App) -> Vec<String> {
	app.replies.iter().rev().find(|r| r.contains("\n读取：")).map(|r| r.lines().map(str::to_owned).collect()).unwrap_or_default()
}

/// 有没有这样的一行。没有就过一会儿再问一次。
fn says(app: &App, wanted: impl Fn(&str) -> bool) -> bool {
	let found = lines(app).iter().any(|line| wanted(line));
	if !found && now() >= ASKED.get() + 0.06 {
		ASKED.set(now());
		app.tell_preview(Sent::Probe(Probe::Look));
	}
	found
}

fn line(app: &App, start: &str) -> bool {
	says(app, |line| line.starts_with(start))
}

/// 读完了，每样都有一行以它开头。
fn shows(app: &App, all: &[&str]) -> bool {
	line(app, "读取：读完了") && {
		let lines = lines(app);
		let whole = all.iter().all(|start| lines.iter().any(|l| l.starts_with(start)));
		whole || says(app, |_| false)
	}
}

fn value(app: &App, start: &str) -> String {
	lines(app).iter().find_map(|l| l.strip_prefix(start)).unwrap_or_default().to_owned()
}

/// 「甲/乙」这样写的滚动位置里，上下滚到了哪里。
fn scrolled(app: &App) -> f32 {
	value(app, "内容：").split(' ').rev().find_map(|part| part.split_once('/').and_then(|(at, _)| at.parse().ok())).unwrap_or(-1.0)
}

fn copied(app: &App, text: &str) -> bool {
	app.replies.iter().any(|r| !r.contains("\n读取：") && r.contains(text))
}

/// PDF 当前页上的一个位置在窗口里哪里，左上角是 0，右下角是 1。
fn on_page(app: &App, across: f32, down: f32) -> (f32, f32) {
	let place: Vec<f32> = value(app, "这一页：").split(' ').filter_map(|p| p.parse().ok()).collect();
	match place[..] {
		[x, y, width, height] => (x + across * width, y + down * height),
		_ => (0.0, 0.0),
	}
}

fn draw(app: &mut App, name: &str) -> Result<()> {
	match app.sketches.as_ref().map(|f| f.join(format!("预览-{name}.png"))) {
		Some(file) => tell(app, Probe::Sketch(file)),
		None => Ok(()),
	}
}

fn space(app: &mut App) -> Result<()> {
	ASKED.set(0.0);
	app.replies.clear();
	app.key(crate::keys::Key::Preview, Mods::default())
}

/// 收起正开着的，看另一个文件。
fn see(app: &mut App, name: &str) -> Result<()> {
	app.close_preview(false);
	choose(app, name)?;
	space(app)
}

/// 同上，媒体的解码照 `lend` 来。
fn see_by(app: &mut App, name: &str, lend: Lend) -> Result<()> {
	app.lend = lend;
	see(app, name)
}

/// 放不了，窗口还在，写着原来的提示。
fn refused(app: &App) -> bool {
	let wanted = format!("说明：{}|", t::file_preview_no_media());
	shows(app, &[&wanted]) && !lines(app).iter().any(|l| l.starts_with("播放：")) || says(app, |_| false)
}

/// 预览窗口的位置，用窗口类和进程认。
fn window(app: &App) -> Option<HWND> {
	unsafe extern "system" fn each(window: HWND, into: LPARAM) -> BOOL {
		let into = unsafe { &mut *(into.0 as *mut (u32, Option<HWND>)) };
		if layers::process_of(window) == into.0 && unsafe { IsWindowVisible(window) }.as_bool() {
			into.1 = Some(window);
		}
		true.into()
	}
	let mut found = (app.preview.as_ref()?.process.load(Ordering::Relaxed), None);
	let _ = unsafe { EnumWindows(Some(each), LPARAM(&raw mut found as isize)) };
	found.1
}

fn bounds(app: &App) -> Option<Rect> {
	let mut r = RECT::default();
	unsafe { GetWindowRect(window(app)?, &mut r) }.ok()?;
	Some(Rect { left: r.left, top: r.top, right: r.right, bottom: r.bottom })
}

/// 在工作区正中间，置顶，没有上级窗口。
fn centered(app: &App) -> bool {
	let (Some(window), Some(bounds)) = (window(app), bounds(app)) else {
		return false;
	};
	let (a, b) = (middle(bounds), middle(app.screens[0].work));
	let top = WINDOW_EX_STYLE(unsafe { GetWindowLongPtrW(window, GWL_EXSTYLE) } as u32).contains(WS_EX_TOPMOST);
	(a.x - b.x).abs() <= 1 && (a.y - b.y).abs() <= 1 && top && unsafe { GetWindow(window, GW_OWNER) }.is_err()
}

pub(super) fn change(app: &mut App, edit: impl FnOnce(&mut crate::settings::AppSettings)) -> Result<()> {
	let old = desk(app).settings.clone();
	edit(&mut app.desk.as_mut().expect("接管着桌面").settings);
	app.settings_changed(&old);
	Ok(())
}

/// 整个窗口都归自己画，系统没有在四边留地方。
const FRAMELESS: &str = "系统的边框：0×0";

/// 从环境变量 `PARTITA_PREVIEW_TOUR` 写的那个开始，挨个看一遍全部文件，存图。媒体和正式用时一样，会借用电脑上装着的解码器。
pub fn preview_tour() -> VecDeque<Step> {
	let mut steps = VecDeque::from(settled());
	steps.extend([
		Step::Check("映射里列出了测试文件", |a| !names(a, "映射").is_empty(), 3.0),
		Step::Do("看第一个", |a| {
			let first = std::env::var("PARTITA_PREVIEW_TOUR").ok().filter(|name| fence_items(a).any(|n| n == *name));
			see_by(a, first.as_deref().unwrap_or("夹"), Lend::Auto)
		}),
	]);
	for _ in 0..44 {
		steps.extend([
			Step::Check("读完了", |a| line(a, "读取：读完了"), 5.0),
			Step::Check("自己改了大小，顶上也没有空出一条", |a| line(a, FRAMELESS), 1.0),
			Step::Do("存图", |a| {
				log(format_args!("看到\n{}", lines(a).join("\n")));
				let name = value(a, "文字：");
				draw(a, &name)
			}),
			Step::Wait(0.1),
			Step::Do("下一个", |a| press(a, VK_RIGHT)),
			Step::Wait(0.25),
		]);
	}
	steps.push_back(Step::Quit);
	steps
}

thread_local! {
	/// 正在看第几个媒体。
	static MOVIE: Cell<usize> = const { Cell::new(0) };
}

fn movie(app: &App) -> String {
	fence_items(app).nth(MOVIE.get()).unwrap_or_default()
}

/// 逐个放一遍媒体，每个都播一段、暂停、拖动，存图。和正式用时一样，会借用电脑上装着的解码器，所以结果随电脑变，只用来看。
/// 测试文件夹里只放至少 3 秒的媒体，环境变量 `PARTITA_PREVIEW_TOUR` 写「媒体」。
fn movie_tour() -> VecDeque<Step> {
	let mut steps = VecDeque::from(settled());
	let count = std::env::var_os(FILES).and_then(|folder| std::fs::read_dir(folder).ok()).map_or(0, Iterator::count);
	steps.push_back(Step::Check("映射里列出了测试文件", |a| names(a, "映射").iter().any(|n| n.ends_with("avi") || n.ends_with("mp4")), 3.0));
	for _ in 0..count {
		steps.extend([
			Step::Do("看媒体", |a| {
				while movie(a).starts_with("映射") {
					MOVIE.set(MOVIE.get() + 1);
				}
				let name = movie(a);
				log(format_args!("看「{name}」"));
				see_by(a, &name, Lend::Auto)
			}),
			Step::Check("打开了", |a| line(a, "播放：停着 0.0/3."), 12.0),
			Step::Do("看到", |a| {
				log(format_args!("看到 {}", lines(a).iter().filter(|l| ["文字", "解码", "播放：", "说明"].iter().any(|s| l.starts_with(s))).cloned().collect::<Vec<_>>().join(" / ")));
				tap(a, "播放")
			}),
			Step::Check("往前走", |a| line(a, "播放：在播 1."), 4.0),
			Step::Do("暂停", |a| tap(a, "暂停")),
			Step::Do("拖到 0.5 秒", |a| tell(a, Probe::Slide("播放进度".to_owned(), 0.5))),
			Step::Check("停在那里", |a| line(a, "播放：停着 0.5"), 2.0),
			Step::Wait(0.5),
			Step::Do("存图", |a| {
				let name = movie(a);
				MOVIE.set(MOVIE.get() + 1);
				draw(a, &name)
			}),
			Step::Wait(0.2),
		]);
	}
	steps.push_back(Step::Quit);
	steps
}

pub fn file_preview() -> VecDeque<Step> {
	if let Some(tour) = std::env::var_os("PARTITA_PREVIEW_TOUR") {
		return if tour == "媒体" { movie_tour() } else { preview_tour() };
	}
	let check = Step::Check;
	let act = Step::Do;
	let mut steps = VecDeque::from(settled());
	steps.extend([
		check("映射里列出了测试文件", |a| names(a, "映射").len() > 40, 3.0),
		act("没有选中时按空格", |a| {
			a.select(None, false);
			space(a)
		}),
		check("什么也不开", |a| a.preview.is_none() && a.previews == 0, 0.5),
		// 正文
		act("看「文章.md」", |a| see(a, "文章.md")),
		check("排好了，有目录，能换前后的文件", |a| shows(a, &["文字：文章.md", "文字：utf-8    ·    ", "目录：目录 第 1 项，共 13 项", "内容：文字", "打开：按钮", "显示或隐藏目录：按钮", "上一项：按钮", "下一项：按钮"]), 5.0),
		check("窗口在屏幕正中间，置顶，没有上级窗口", centered, 1.0),
		check("没有系统的边框", |a| shows(a, &[FRAMELESS]), 1.0),
		act("鼠标停在关闭按钮上，存图", |a| {
			let width = bounds(a).map_or(0, |b| b.width()) as f32 / a.screens[0].metrics.scale;
			tell(a, Probe::Move((width - 26.0, 30.0)))?;
			draw(a, "关闭")
		}),
		check("按钮上是小手", |a| line(a, "指针：小手"), 1.0),
		act("移开", |a| tell(a, Probe::Move((300.0, 300.0)))),
		check("正文上是竖线", |a| line(a, "指针：竖线"), 1.0),
		act("按「源码」", |a| tap(a, "源码")),
		check("看源码时没有目录", |a| shows(a, &["内容：文字"]) && !lines(a).iter().any(|l| l.starts_with("目录")), 1.0),
		act("鼠标移到行号上", |a| tell(a, Probe::Move((44.0, 300.0)))),
		check("是箭头", |a| line(a, "指针：箭头"), 1.0),
		act("按「阅读」", |a| tap(a, "阅读")),
		check("目录回来了", |a| shows(a, &["目录：目录 第 1 项"]), 1.0),
		act("按 End", |a| press(a, VK_END)),
		check("滚到底，目录跟到最后一节", |a| shows(a, &["目录：目录 第 13 项"]) && scrolled(a) > 1000.0, 1.0),
		act("存图", |a| draw(a, "文章的末尾")),
		act("按 Home", |a| press(a, VK_HOME)),
		check("回到开头", |a| shows(a, &["目录：目录 第 1 项"]) && scrolled(a) == 0.0, 1.0),
		act("按下", |a| press(a, VK_DOWN)),
		check("滚一行", |a| scrolled(a) == 16.0 || says(a, |_| false), 1.0),
		act("点目录里的第三项", |a| tell(a, Probe::Tap((60.0, 201.0), 1))),
		check("滚到那一节", |a| shows(a, &["目录：目录 第 3 项"]) && scrolled(a) > 100.0, 1.0),
		act("收起目录", |a| tap(a, "显示或隐藏目录")),
		check("目录收起了，正文变宽", |a| shows(a, &["内容：文字"]) && !lines(a).iter().any(|l| l.starts_with("目录各项")), 1.0),
		act("全选", |a| control(a, VK_A)),
		act("复制", |a| control(a, VK_C)),
		check("复制到全文", |a| copied(a, "第 12 节") && copied(a, "return a + b"), 1.0),
		act("换到下一个", |a| press(a, VK_RIGHT)),
		check("换到了旁边的文件", |a| shows(a, &["文字："]) && (value(a, "文字：") != "文章.md" || says(a, |_| false)), 3.0),
		check("自己改了大小，还是没有系统的边框", |a| shows(a, &[FRAMELESS]), 1.0),
		// 表格
		act("看「大表.csv」", |a| see(a, "大表.csv")),
		check("按表格显示", |a| shows(a, &["文字：大表.csv", "文字：400 行 × 4 列", "内容：表格 0/0 0/", "表格：按钮", "源码：按钮"]), 5.0),
		act("点一格，再往右下选", |a| tell(a, Probe::Tap((60.0, 130.0), 1))),
		act("按住 Shift 往下", |a| stroke(a, Stroke { code: VK_DOWN.0, shift: true, ..Default::default() })),
		act("按住 Shift 往右", |a| stroke(a, Stroke { code: VK_RIGHT.0, shift: true, ..Default::default() })),
		act("复制", |a| control(a, VK_C)),
		check("复制到选中的几格", |a| copied(a, "\t第 ") && copied(a, "\n"), 1.0),
		act("滚到最后一行", |a| {
			tell(a, Probe::Press(Stroke { code: VK_NEXT.0, ..Default::default() }))?;
			(0..45).try_for_each(|_| press(a, VK_NEXT))
		}),
		check("表格滚到底", |a| line(a, "内容：表格") && scrolled(a) > 5000.0 || says(a, |_| false), 2.0),
		act("存图", |a| draw(a, "大表的末尾")),
		// 文件夹
		act("看「夹」", |a| see(a, "夹")),
		check("列出里面的东西，文件夹在前", |a| shows(a, &["文字：夹", "文字：已列出 4 项", "清单各行：子、甲.txt、乙2.txt、乙10.txt", "文字：名称 ↑"]), 5.0),
		act("按「名称」倒过来", |a| tap(a, "名称")),
		check("倒过来了，文件夹还在前", |a| shows(a, &["清单各行：子、乙10.txt、乙2.txt、甲.txt", "文字：名称 ↓"]), 1.0),
		act("按 Home", |a| press(a, VK_HOME)),
		check("选中第一项", |a| shows(a, &["内容：清单 选中 子"]), 1.0),
		act("按回车进去", |a| press(a, VK_RETURN)),
		check("进了子文件夹，次序接着用", |a| shows(a, &["文字：子", "文字：已列出 30 项", "清单各行：第 30 个.txt", "返回「夹」（Backspace）：按钮"]), 3.0),
		act("存图", |a| draw(a, "子文件夹")),
		act("按 End 再按回车", |a| {
			press(a, VK_END)?;
			press(a, VK_RETURN)
		}),
		check("打开选中的文件，预览收起", |a| a.opened == 1 && a.preview.is_none(), 2.0),
		act("再看「夹」", |a| see(a, "夹")),
		check("从名称升序开始", |a| shows(a, &["文字：名称 ↑"]), 3.0),
		act("双击第一行进去", |a| tell(a, Probe::Tap((120.0, 98.0), 2))),
		check("进去了", |a| shows(a, &["文字：子", "返回「夹」（Backspace）：按钮"]), 3.0),
		act("按退格", |a| press(a, VK_BACK)),
		check("回到外面，原来的那一行还选着", |a| shows(a, &["文字：夹", "内容：清单 选中 子"]) && !lines(a).iter().any(|l| l.starts_with("返回")), 2.0),
		// 压缩包
		act("看「包.zip」", |a| see(a, "包.zip")),
		check("列出压缩包里的东西", |a| shows(a, &["清单各行：文件夹、甲.txt、乙.txt"]), 5.0),
		act("收起里面的文件夹", |a| {
			press(a, VK_HOME)?;
			press(a, VK_RETURN)
		}),
		check("收起了", |a| shows(a, &["清单各行：文件夹、乙.txt"]), 1.0),
		// 连续阅读
		act("看「多页.pdf」", |a| see(a, "多页.pdf")),
		check("各页连成一列，有页码和缩放", |a| shows(a, &["文字：第 1 / 12 页", "目录：页面 第 1 项，共 12 项", "内容：连续 1.000 第 1 页", "×上一页：按钮", "文字：100%"]), 5.0),
		Step::Wait(0.8),
		act("存图", |a| draw(a, "多页")),
		act("按 PageDown", |a| press(a, VK_NEXT)),
		check("到第二页，目录跟着", |a| shows(a, &["文字：第 2 / 12 页", "目录：页面 第 2 项", "内容：连续 1.000 第 2 页"]), 1.0),
		act("按 End", |a| press(a, VK_END)),
		check("到最后一页", |a| shows(a, &["文字：第 12 / 12 页", "×下一页：按钮"]), 1.0),
		act("按加号", |a| press(a, VK_ADD)),
		check("放大到 125%", |a| shows(a, &["文字：125%", "内容：连续 1.250 第 12 页"]), 1.0),
		Step::Wait(0.8),
		act("存图", |a| draw(a, "多页放大")),
		act("按「适应」", |a| tap(a, "适应")),
		check("回到 100%", |a| shows(a, &["文字：100%"]), 1.0),
		// PDF 里的文字
		act("看「带字.pdf」", |a| see(a, "带字.pdf")),
		check("画面到齐以后读到前两页的文字", |a| shows(a, &["文字：第 1 / 60 页", "文字层：2 页有字"]), 5.0),
		act("双击「some」", |a| {
			let at = on_page(a, 0.355, 0.112);
			tell(a, Probe::Tap(at, 2))
		}),
		check("选中这个词", |a| shows(a, &["选中：1 页 11 到 1 页 15"]), 1.0),
		act("按 Ctrl+C", |a| control(a, VK_C)),
		check("复制了这个词", |a| copied(a, "some") && line(a, "这一页："), 1.0),
		act("三击第二行", |a| {
			let at = on_page(a, 0.2, 0.16);
			tell(a, Probe::Tap(at, 3))
		}),
		check("选中这一行", |a| shows(a, &["选中：1 页 22 到 1 页 39"]), 1.0),
		act("从第一行拖到第二行", |a| {
			let (from, to) = (on_page(a, 0.102, 0.112), on_page(a, 0.9, 0.16));
			tell(a, Probe::Haul(from, to))
		}),
		check("选中两行，页面没有跟着动", |a| shows(a, &["选中：1 页 0 到 1 页 39", "内容：连续 1.000 第 1 页 0/0 0/"]), 1.0),
		act("存图", |a| draw(a, "选中文字")),
		act("按 Ctrl+C", |a| control(a, VK_C)),
		check("行与行之间换行", |a| copied(a, "Page 1 has some words\r\nand a second line") && line(a, "这一页："), 1.0),
		act("从空白处往上拖", |a| {
			let (from, to) = (on_page(a, 0.5, 0.45), on_page(a, 0.5, 0.35));
			tell(a, Probe::Haul(from, to))
		}),
		check("撤掉选区，页面跟着动", |a| !lines(a).iter().any(|l| l.starts_with("选中")) && line(a, "内容：连续 1.000") && !line(a, "内容：连续 1.000 第 1 页 0/0 0/"), 1.0),
		act("按 Ctrl+A", |a| control(a, VK_A)),
		check("选中全部页", |a| shows(a, &["选中：1 页 0 到 60 页 末尾"]), 1.0),
		act("按 Ctrl+C", |a| control(a, VK_C)),
		check("没读过的页补读以后一起复制", |a| {
			let all: Vec<String> = (1..=60).map(|n| format!("Page {n} has some words\r\nand a second line")).collect();
			copied(a, &all.join("\r\n"))
		}, 5.0),
		act("看「多页.pdf」", |a| see(a, "多页.pdf")),
		check("没有字的 PDF 照常看", |a| shows(a, &["文字：第 1 / 12 页", "文字层：0 页有字"]), 5.0),
		// 幻灯片和工作表
		act("看「片.pptx」", |a| see(a, "片.pptx")),
		check("画出第一张", |a| shows(a, &["文字：第 1 / 2 张", "目录：幻灯片 第 1 项，共 2 项", "内容：图片 1.000"]), 5.0),
		act("按下", |a| press(a, VK_DOWN)),
		check("已经到边，翻到第二张", |a| shows(a, &["文字：第 2 / 2 张", "目录：幻灯片 第 2 项"]), 3.0),
		act("看「表.xlsx」", |a| see(a, "表.xlsx")),
		check("列出工作表", |a| shows(a, &["文字：表 1 / 2", "目录：工作表 第 1 项，共 2 项", "目录各项：第一张、第二张", "内容：表格"]), 5.0),
		act("按「下一页」", |a| tap(a, "下一页")),
		check("看第二张工作表", |a| shows(a, &["文字：表 2 / 2", "目录：工作表 第 2 项"]), 3.0),
		// 图片
		act("看「大.jpg」", |a| see(a, "大.jpg")),
		check("缩小了显示", |a| shows(a, &["文字：4000 × 3000", "内容：图片 1.000"]) && lines(a).iter().any(|l| l.contains("已缩小预览")), 5.0),
		act("放大两次", |a| {
			press(a, VK_OEM_PLUS)?;
			press(a, VK_OEM_PLUS)
		}),
		check("放大了", |a| shows(a, &["内容：图片 1.562"]), 1.0),
		act("按住", |a| tell(a, Probe::Hold(Some((400.0, 300.0))))),
		check("变成小手", |a| line(a, "指针：小手"), 1.0),
		act("松开", |a| tell(a, Probe::Hold(None))),
		check("变回箭头", |a| line(a, "指针：箭头"), 1.0),
		act("按住拖动", |a| tell(a, Probe::Haul((400.0, 300.0), (300.0, 240.0)))),
		check("跟着拖过去", |a| {
			let at = value(a, "内容：图片 1.562 ");
			let mut parts = at.split([' ', '/']).filter_map(|p| p.parse::<f32>().ok());
			let (x, whole_x, y) = (parts.next().unwrap_or(0.0), parts.next().unwrap_or(0.0), parts.next().unwrap_or(0.0));
			x > whole_x / 2.0 + 50.0 && y > 50.0 || says(a, |_| false)
		}, 1.0),
	]);
	steps.extend([
		// 播放
		act("看「曲.wav」", |a| see(a, "曲.wav")),
		check("能播放，写着名称和大小", |a| shows(a, &["播放：按钮", "说明：曲.wav|258.4 KB", "播放：停着 0.0/6.0", "音量：滑块 50"]), 5.0),
		act("按「播放」", |a| tap(a, "播放")),
		check("往前走", |a| line(a, "播放：在播 0.") && *value(a, "播放：在播 ") > *"0.4" || says(a, |_| false), 3.0),
		act("拖到第四秒", |a| tell(a, Probe::Slide("播放进度".to_owned(), 4.0))),
		check("从第四秒接着播", |a| line(a, "播放：在播 4."), 2.0),
		act("静音", |a| tap(a, "静音")),
		check("音量变成 0", |a| shows(a, &["音量：滑块 0", "取消静音：按钮"]), 1.0),
		act("取消静音", |a| tap(a, "取消静音")),
		check("回到原来的音量", |a| shows(a, &["音量：滑块 50"]), 1.0),
		check("播完停在开头", |a| line(a, "播放：停着 0.0/6.0"), 4.0),
		act("看「片子.avi」", |a| see(a, "片子.avi")),
		check("有画面", |a| shows(a, &["播放：停着 0.0/3.0"]) && !lines(a).iter().any(|l| l.starts_with("说明")), 5.0),
		act("按「播放」", |a| tap(a, "播放")),
		check("往前走", |a| line(a, "播放：在播 1."), 3.0),
		act("暂停", |a| tap(a, "暂停")),
		check("停在中间", |a| line(a, "播放：停着 1.") || line(a, "播放：停着 2."), 1.0),
		act("存图", |a| draw(a, "放到一半")),
		act("停着的时候显卡设备丢了", |a| tell(a, Probe::Lose(true))),
		check("重建好了，还停在原来的地方", |a| shows(a, &["画面重建过 1 次"]) && (line(a, "播放：停着 1.") || line(a, "播放：停着 2.")), 4.0),
		act("存图", |a| draw(a, "放到一半，重建以后")),
		act("继续放", |a| tap(a, "播放")),
		check("放着", |a| line(a, "播放：在播"), 1.0),
		act("放着的时候又丢了", |a| tell(a, Probe::Lose(false))),
		check("重建好了，接着放", |a| shows(a, &["画面重建过 2 次"]) && (line(a, "播放：在播 1.") || line(a, "播放：在播 2.")), 4.0),
		check("播完停在开头", |a| line(a, "播放：停着 0.0/3.0"), 5.0),
		// 真的 MP4，声音用系统认得的和不认得的几种标记。第一帧不一定正好在 0 秒，画面的次序是打乱了存的。
		act("看「h264-aac.mp4」", |a| see(a, "h264-aac.mp4")),
		check("有画面，状态里没有多说什么", |a| shows(a, &["播放：停着 0."]) && !lines(a).iter().any(|l| l.starts_with("说明") || l.contains(t::file_preview_soundless())), 5.0),
		act("看「h264-ipcm.mp4」", |a| see(a, "h264-ipcm.mp4")),
		check("换了标记，也有画面", |a| shows(a, &["文字：h264-ipcm.mp4", "播放：停着 0."]) && !lines(a).iter().any(|l| l.starts_with("说明") || l.contains(t::file_preview_soundless())), 5.0),
		act("按「播放」", |a| tap(a, "播放")),
		check("往前走", |a| line(a, "播放：在播 0.") && *value(a, "播放：在播 ") > *"0.3" || says(a, |_| false), 3.0),
		check("播完停在开头", |a| line(a, "播放：停着 0."), 4.0),
		act("看「hevc-ipcm.mp4」", |a| see(a, "hevc-ipcm.mp4")),
		check("有画面", |a| shows(a, &["文字：hevc-ipcm.mp4", "播放：停着 0."]) && !lines(a).iter().any(|l| l.starts_with("说明")), 5.0),
		act("存图", |a| draw(a, "HEVC")),
		act("看「h264-fpcm.mp4」", |a| see(a, "h264-fpcm.mp4")),
		check("只放画面，写着声音放不了", |a| shows(a, &["文字：h264-fpcm.mp4", "播放：停着 0."]) && lines(a).iter().any(|l| l.contains(t::file_preview_soundless())), 5.0),
		// 借用电脑上装着的解码器。用的是系统自带的 DirectShow 过滤器，不看装了什么
		act("当作系统的放不了，看「片子.avi」", |a| see_by(a, "片子.avi", Lend::Always(Act::Real))),
		check("借来的有画面，停在开头", |a| shows(a, &["解码：借来的，有画面", "播放：停着 0.0/3.0", "音量：滑块 50"]) && !lines(a).iter().any(|l| l.starts_with("说明")), 5.0),
		act("按「播放」", |a| tap(a, "播放")),
		check("往前走", |a| line(a, "播放：在播 1."), 3.0),
		act("暂停", |a| tap(a, "暂停")),
		check("停在中间", |a| line(a, "播放：停着 1.") || line(a, "播放：停着 2."), 1.0),
		act("停着拖到 0.4 秒", |a| tell(a, Probe::Slide("播放进度".to_owned(), 0.4))),
		check("还停着，到了那里", |a| line(a, "播放：停着 0.4"), 1.0),
		Step::Wait(0.3),
		act("存图", |a| draw(a, "借来的，拖到 0.4 秒")),
		act("显卡设备丢了", |a| tell(a, Probe::Lose(true))),
		check("重建好了，画面还在，没有重新打开", |a| shows(a, &["画面重建过 1 次", "解码：借来的，有画面", "播放：停着 0.4"]), 4.0),
		act("存图", |a| draw(a, "借来的，重建以后")),
		act("静音", |a| tap(a, "静音")),
		check("音量变成 0", |a| shows(a, &["音量：滑块 0"]), 1.0),
		act("拖到第二秒", |a| tell(a, Probe::Slide("播放进度".to_owned(), 2.0))),
		act("接着放", |a| tap(a, "播放")),
		check("从那里往前走", |a| line(a, "播放：在播 2."), 2.0),
		check("播完停在开头", |a| line(a, "播放：停着 0.0/3.0"), 4.0),
		act("再放一遍", |a| tap(a, "播放")),
		check("从头放", |a| line(a, "播放：在播 0."), 2.0),
		act("放着的时候换成「曲.wav」", |a| see(a, "曲.wav")),
		check("只有声音的写着名称和大小", |a| shows(a, &["解码：借来的，没有画面", "说明：曲.wav|258.4 KB", "播放：停着 0.0/6.0"]), 5.0),
		act("按「播放」", |a| tap(a, "播放")),
		check("往前走", |a| line(a, "播放：在播 0.") && *value(a, "播放：在播 ") > *"0.4" || says(a, |_| false), 3.0),
		act("拖到第四秒", |a| tell(a, Probe::Slide("播放进度".to_owned(), 4.0))),
		check("从第四秒接着播", |a| line(a, "播放：在播 4."), 2.0),
		// 第三方解码器出事，只是这个文件放不了
		act("解码器打开时崩溃", |a| see_by(a, "片子.avi", Lend::Always(Act::CrashOpening))),
		check("写着放不了", refused, 5.0),
		act("往后看下一个", |a| press(a, VK_RIGHT)),
		check("预览照常能用", |a| shows(a, &["文字：曲.wav"]) && refused(a), 5.0),
		act("解码器打开时卡住", |a| see_by(a, "片子.avi", Lend::Always(Act::StallOpening))),
		check("等一会儿就不等了", refused, 6.0),
		act("解码器放到一半会崩溃", |a| see_by(a, "片子.avi", Lend::Always(Act::CrashPlaying))),
		check("先打开了", |a| shows(a, &["解码：借来的，有画面"]), 5.0),
		act("按「播放」", |a| tap(a, "播放")),
		check("崩溃以后写着放不了", refused, 4.0),
		act("解码器拖动时会卡住", |a| see_by(a, "片子.avi", Lend::Always(Act::StallSeeking))),
		check("先打开了", |a| shows(a, &["解码：借来的，有画面"]), 5.0),
		act("拖到第二秒", |a| tell(a, Probe::Slide("播放进度".to_owned(), 2.0))),
		check("等一会儿就不等了", refused, 6.0),
		// 系统放得了一部分的，借不到就还用系统的
		act("系统放不了声音，借来的又崩溃", |a| see_by(a, "h264-fpcm.mp4", Lend::Needed(Act::CrashOpening))),
		check("回到系统的，只放画面", |a| shows(a, &["解码：系统的，有画面", "播放：停着 0."]) && lines(a).iter().any(|l| l.contains(t::file_preview_soundless())), 6.0),
		act("系统能放好的", |a| see_by(a, "h264-aac.mp4", Lend::Needed(Act::CrashOpening))),
		check("不去借", |a| shows(a, &["解码：系统的，有画面", "播放：停着 0."]), 5.0),
		act("坏了的视频", |a| see_by(a, "坏.mp4", Lend::Needed(Act::Real))),
		check("两边都放不了，写着原来的提示", refused, 5.0),
		act("不借了", |a| {
			a.lend = Lend::Never;
			a.close_preview(false);
			Ok(())
		}),
		act("看「文.txt」", |a| see(a, "文.txt")),
		// 收起和失效
		act("在预览里按空格", |a| press(a, VK_SPACE)),
		check("收起了", |a| a.preview.is_none(), 1.0),
		act("看「文.txt」", |a| see(a, "文.txt")),
		check("看到内容", |a| shows(a, &["文字：文.txt", "内容：文字"]), 5.0),
		act("改这个文件", |a| {
			let path = a.item(file(a, "文.txt")).path.clone().expect("真的文件");
			std::fs::write(path, "换过的内容，比原来长一些".repeat(200)).map_err(failed)
		}),
		check("跟着重新读", |a| shows(a, &["文字：utf-8    ·    7"]), 4.0),
		act("删掉这个文件", |a| {
			let path = a.item(file(a, "文.txt")).path.clone().expect("真的文件");
			std::fs::remove_file(path).map_err(failed)
		}),
		check("没有了就收起", |a| a.preview.is_none(), 4.0),
		act("选两个文件", |a| {
			choose(a, "图.png")?;
			let more = file(a, "图.jpg");
			a.set_selected(more, true);
			space(a)
		}),
		check("只在选中的两个里换", |a| shows(a, &["文字：1  /  2"]) || shows(a, &["文字：2  /  2"]), 5.0),
		act("再按一次空格", space),
		check("收起了", |a| a.preview.is_none(), 1.0),
		act("看「说明.md」", |a| see(a, "说明.md")),
		check("开着", |a| shows(a, &["文字：说明.md"]), 5.0),
		act("换成浅色的分区", |a| change(a, |s| s.default_color = "#FFF4F6FA".to_owned())),
		Step::Wait(0.3),
		act("存图", |a| draw(a, "浅色")),
		check("还开着", |a| shows(a, &["文字：说明.md"]), 1.0),
		// 底下的画面用生成的条纹代替，不取用户的屏幕。
		act("分区换成毛玻璃，圆角 6", |a| {
			change(a, |s| {
				(s.default_opacity, s.corner_radius) = (0.4, 6.0);
				s.set_effect(BackgroundEffect::Blur);
			})
		}),
		check("预览模糊后面的画面，圆角跟着分区", |a| shows(a, &["底下：实时画面 圆角 6"]), 2.0),
		act("存图", |a| draw(a, "毛玻璃")),
		act("换成深色的液态玻璃", |a| {
			change(a, |s| {
				s.default_color = "#1E2026".to_owned();
				s.set_effect(BackgroundEffect::LiquidGlass);
			})
		}),
		check("折射后面的画面", |a| shows(a, &["底下：实时画面 圆角 6"]), 8.0),
		act("存图", |a| draw(a, "液态玻璃")),
		act("材质自己定圆角", |a| change(a, |s| s.glass_material.radius = 30)),
		check("材质的圆角再大，窗口也只圆到 8，和系统的一样", |a| shows(a, &["底下：实时画面 圆角 8", "系统的边框：0×0 有影子"]), 2.0),
		act("不许取景", |a| change(a, |s| s.glass_auto_capture = false)),
		check("改垫系统的亚克力，圆角不变", |a| shows(a, &["底下：系统亚克力 圆角 8", "系统的边框：0×0 有影子"]), 2.0),
		act("可以取景，不跟随格律，选半透明", |a| {
			change(a, |s| {
				(s.glass_auto_capture, s.preview_follows_appearance) = (true, false);
				s.preview_background = Some(BackgroundEffect::Translucent);
			})
		}),
		check("什么也不垫，圆角是默认的", |a| shows(a, &["底下：没有画面 圆角 8"]), 2.0),
		act("跟随格律", |a| change(a, |s| s.preview_follows_appearance = true)),
		check("又折射后面的画面", |a| shows(a, &["底下：实时画面 圆角 8"]), 2.0),
		act("按「打开」", |a| tap(a, "打开")),
		check("交给默认程序，预览收起", |a| a.opened == 2 && a.preview.is_none(), 2.0),
		act("再看「说明.md」", |a| see(a, "说明.md")),
		check("开着", |a| shows(a, &["文字：说明.md"]), 5.0),
		act("开隐私模式", |a| change(a, |s| s.privacy_mode = true)),
		check("马上收起", |a| a.preview.is_none(), 1.0),
		act("打着码按空格", space),
		check("不开", |a| a.preview.is_none(), 0.5),
		act("关隐私模式", |a| change(a, |s| s.privacy_mode = false)),
		// 桌面上的
		act("看桌面上的文件", |a| {
			let at = a.places().into_iter().find(|&at| at.home == Home::Desktop && a.item(at).file && !a.item(at).folder).expect("有散放的文件");
			a.focus = None;
			a.land_on(at, false);
			space(a)
		}),
		check("大小和日期另外查到", |a| shows(a, &["读取："]) && a.preview.is_some(), 5.0),
		act("关掉预览功能", |a| change(a, |s| s.set_preview(crate::settings::PreviewProvider::None))),
		check("跟着收起", |a| a.preview.is_none(), 1.0),
		Step::Quit,
	]);
	steps
}
