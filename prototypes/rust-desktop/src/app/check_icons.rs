//! 在隔离桌面和替身桌面上检查图标大小和间距：菜单、调节的对话框、设置窗口里的几项，以及长名称能滚到底、自由摆放的格子不被改写。只动自己生成的测试文件夹。

use windows::Win32::UI::Input::KeyboardAndMouse::{VK_END, VK_HOME};

use super::check::*;
use super::check_commands::{choose, empty, number};
use super::check_fences::*;
use super::check_keyboard::key;
use super::check_settings::{finds, look, now, pick, probe, shows, slide, tap};
use super::command::Change;
use super::panels::Aim;
use super::*;
use crate::entries::What;
use crate::panel::Sent;
use crate::settings::icons::{IconLayout, IconOptions};
use crate::settings::{FenceView, IconSizeMode, SortField};
use crate::text::icons as words;
use crate::text::settings::{self as t, Page};
use crate::ui::window::{Probe, Stroke};

const LONG: &str = "终于排在最后的一个文件名称特别特别长选中展开以后要折成好多行用来看看能不能滚到最底下.txt";

pub fn prepare_icons(root: &Path) -> Result<Takeover> {
	let takeover = prepare_with(root, false, |settings| {
		settings.fences[3].members.clear();
		(settings.fences[0].height, settings.fences[1].height, settings.fences[1].sort_by) = (330, 330, SortField::Name);
	})?;
	std::fs::write(root.join("映射").join(LONG), "").map_err(failed)?;
	Ok(takeover)
}

fn options(app: &App, title: &str) -> IconOptions {
	settings(app, title).icon_options()
}

fn layout(app: &App, title: &str) -> IconLayout {
	fence(app, title).style().icons
}

/// 图标都有图像，取的时候是多大，DIP。
fn taken(app: &App, title: &str) -> Option<i32> {
	let t = tab(app, title);
	t.group.items.iter().all(|i| i.icon.is_some()).then_some(t.style.source)
}

fn press(app: &mut App, code: u16) -> Result<()> {
	probe(app, Probe::Press(Stroke { code, ..Default::default() }))
}

fn follow(name: &str) -> String {
	format!("{name} · {}", text::follow_global_button())
}

/// 要求存图时存一张，再列出全部控件。
fn see(app: &mut App, name: &str) -> Result<()> {
	if let Some(folder) = app.sketches.clone() {
		app.tell_panel(Sent::Probe(Probe::Sketch(folder.join(format!("图标-{name}.png")))));
	}
	look(app)
}

/// 记下的一格。
fn cell(app: &App, title: &str, name: &str) -> Option<(i32, i32)> {
	settings(app, title).free_cells.iter().find(|c| c.key.ends_with(name)).map(|c| (c.column, c.row))
}

fn columns(app: &App, title: &str) -> i32 {
	app.screens[0].frame(index(app, title)).icon_columns() as i32
}

/// 这个分区的菜单里能不能调节图标大小和间距。
fn offers(app: &App, title: &str) -> bool {
	let entries = app.fence_entries(0, index(app, title), true).expect("有配置").0;
	let view = entries.iter().find(|e| e.text == text::menu_view()).expect("有查看");
	let What::Open(view) = &view.kind else {
		return false;
	};
	view.iter().any(|e| e.text == words::adjust() && !e.disabled)
}

pub fn icon_layout() -> VecDeque<Step> {
	let check = Step::Check;
	let act = Step::Do;
	let mut steps = VecDeque::new();
	steps.extend(settled());
	// 分区菜单和对话框。
	steps.extend([
		check("映射分区列出文件", |a| names(a, "映射").len() == 5 && taken(a, "映射") == Some(48), 5.0),
		act("只调了间距的分区选大图标", |a| {
			a.change_settings(number(a, "工作"), false, |own| own.set_icon_options(IconOptions { wide: Some(40), ..Default::default() }));
			choose(a, empty(a, "工作"), "choose:大图标")
		}),
		check("大小换了，间距留着", |a| options(a, "工作") == IconOptions { size: Some(64), wide: Some(40), tall: None } && layout(a, "工作") == IconLayout { size: 64, wide: 40, tall: 100 }, 2.0),
		check("图标按新的大小取到", |a| taken(a, "工作") == Some(64), 5.0),
		act("滚一点，再打开调节的对话框", |a| {
			a.dirty = true;
			let f = index(a, "工作");
			let most = a.screens[0].frame(f).max_scroll(&a.screens[0].fences[f].flow);
			a.screens[0].fences[f].tab_mut().scroll = most;
			NOTED.set(most as u64);
			choose(a, empty(a, "工作"), "choose:调节图标大小和间距…")
		}),
		check("从现在的样子开始", |a| NOTED.get() > 0 && a.panels.len() == 1 && shows(a, &format!("{}：滑块 64", text::menu_icon_size())), 5.0),
		act("看一眼", |a| see(a, "分区")),
		check("单独设的没有勾跟随全局，没设的勾着", |a| {
			let line = |name: &str, on: &str| format!("{}：勾选 {on}", follow(name));
			shows(a, &line(text::menu_icon_size(), "否")) && shows(a, &line(words::horizontal(), "否")) && shows(a, &line(words::vertical(), "是"))
		}, 2.0),
		act("大小拖到 70，垂直间距拖到 0", |a| {
			slide(a, text::menu_icon_size(), 70.0)?;
			slide(a, words::vertical(), 0.0)
		}),
		check("分区跟着变，图标还是原来取到的", |a| layout(a, "工作") == IconLayout { size: 70, wide: 40, tall: 0 } && taken(a, "工作") == Some(64), 2.0),
		check("还没有保存，别的分区没变", |a| options(a, "工作").size == Some(64) && layout(a, "映射") == IconLayout::DEFAULT, 0.0),
		act("看一眼画面", |a| sketch(a, "工作", "图标预览")),
		act("看一眼", look),
		check("垂直间距不再跟随", |a| shows(a, &format!("{}：勾选 否", follow(words::vertical()))), 2.0),
		act("按 Esc", |a| press(a, 0x1B)),
		check("恢复原样，也滚回原来的地方", |a| {
			let f = fence(a, "工作");
			a.panels.is_empty() && layout(a, "工作") == IconLayout { size: 64, wide: 40, tall: 100 } && f.tab().scroll as u64 == NOTED.get() && taken(a, "工作") == Some(64)
		}, 2.0),
		act("再打开，水平间距改成跟随，大小改成 70，按回车", |a| {
			a.open_icons(Some(number(a, "工作")));
			slide(a, text::menu_icon_size(), 70.0)?;
			a.tell_panel(Sent::Probe(Probe::Click(follow(words::horizontal()))));
			a.tell_panel(Sent::Probe(Probe::Press(Stroke { code: 0x0D, ..Default::default() })));
			Ok(())
		}),
		check("用上了，也存了", |a| {
			let kept = saved(a).fences.into_iter().find(|f| f.title == "工作").map(|f| f.icon_options());
			a.panels.is_empty() && kept == Some(IconOptions { size: Some(70), ..Default::default() }) && layout(a, "工作").wide == 100
		}, 5.0),
		check("图标按新的大小重新取到", |a| taken(a, "工作") == Some(70), 5.0),
		act("菜单里多了一项自定义的大小", |a| choose(a, empty(a, "工作"), "choose:自定义（70 DIP）")),
		check("菜单出来了", |a| a.popped.is_some(), 5.0),
		check("菜单关了", |a| a.popped.is_none(), 5.0),
		check("选了不变", |a| options(a, "工作").size == Some(70) && fence(a, "工作").style().view == FenceView::Icons, 1.0),
		act("换成列表", |a| choose(a, empty(a, "工作"), "choose:列表")),
		check("大小还记着", |a| options(a, "工作").size == Some(70) && fence(a, "工作").style().view == FenceView::List, 2.0),
		check("这时不能调", |a| !offers(a, "工作"), 0.0),
		check("菜单关了", |a| a.popped.is_none(), 5.0),
		act("回到图标视图", |a| choose(a, empty(a, "工作"), "choose:自定义（70 DIP）")),
		check("能调了", |a| fence(a, "工作").style().view == FenceView::Icons && offers(a, "工作"), 2.0),
		check("菜单关了", |a| a.popped.is_none(), 5.0),
		act("跟随全局", |a| choose(a, empty(a, "工作"), "choose:图标大小和间距跟随全局")),
		check("三项都清掉了", |a| options(a, "工作") == IconOptions::default() && layout(a, "工作") == IconLayout::DEFAULT, 2.0),
	]);
	// 设置窗口。
	steps.extend([
		act("一个分区单独设水平间距，打开设置的外观页", |a| {
			a.run(Command::Set(number(a, "映射"), Change::View(FenceView::Icons, Some(IconSizeMode::Small))))?;
			a.open_settings(Some(Page::Appearance));
			look(a)
		}),
		check("有大小和间距的摘要", |a| shows(a, &format!("{}：下拉 {}", t::default_icon_size_label(), text::icon_size_name(IconSizeMode::Medium))) && shows(a, "文字：水平间距 100%　垂直间距 100%"), 5.0),
		act("滚到这里存一张", |a| {
			probe(a, Probe::Roll(1500.0))?;
			see(a, "外观页")
		}),
		act("点调节", |a| tap(a, words::adjust())),
		check("又开了一个对话框", |a| a.panels.iter().any(|p| p.aim == Aim::Icons(None)), 5.0),
		act("看一眼", |a| see(a, "全局")),
		check("没有跟随全局的勾选框", |a| shows(a, &format!("{}：滑块 100", words::horizontal())) && !a.replies.iter().any(|r| r.contains("：勾选")), 5.0),
		act("水平间距拖到 30", |a| slide(a, words::horizontal(), 30.0)),
		check("跟随的分区都变，自己设的大小不变", |a| layout(a, "工作").wide == 30 && layout(a, "映射") == IconLayout { size: 32, wide: 30, tall: 100 } && now(a).icon_layout() == IconLayout::DEFAULT, 2.0),
		act("大小拖到 41，按回车", |a| {
			slide(a, text::menu_icon_size(), 41.0)?;
			a.tell_panel(Sent::Probe(Probe::Press(Stroke { code: 0x0D, ..Default::default() })));
			Ok(())
		}),
		check("存进配置，旧版也读得懂", |a| {
			let s = saved(a);
			s.icon_layout() == IconLayout { size: 41, wide: 30, tall: 100 } && s.default_icon_size == IconSizeMode::Medium && a.panels.len() == 1
		}, 5.0),
		act("看一眼设置窗口", look),
		check("下拉里多了自定义，摘要也变了", |a| finds(a, |l| l == format!("{}：下拉 自定义（41 DIP）", t::default_icon_size_label())) && shows(a, "文字：水平间距 30%　垂直间距 100%"), 3.0),
		act("下拉里选小图标", |a| pick(a, t::default_icon_size_label(), text::icon_size_name(IconSizeMode::Small))),
		check("间距留着", |a| now(a).icon_layout() == IconLayout { size: 32, wide: 30, tall: 100 }, 2.0),
		act("恢复这一页的默认", |a| {
			tap(a, t::reset_page_button())?;
			tap(a, t::reset_page_button())
		}),
		check("间距也恢复了", |a| now(a).icon_layout() == IconLayout::DEFAULT, 3.0),
		act("关掉设置窗口", |a| {
			a.close_panels(|_| true);
			Ok(())
		}),
	]);
	// 长名称和自由摆放。
	steps.extend([
		act("垂直间距调小，按 End", |a| {
			a.change_settings(number(a, "映射"), false, |own| own.set_icon_options(IconOptions { size: Some(64), wide: None, tall: Some(0) }));
			a.restyle();
			let at = inside(a, "映射", "映射甲.txt");
			click(a, at, false)?;
			key(a, VK_END.0)
		}),
		check("最后一个的完整名称露在外面", |a| {
			let (s, f) = (&a.screens[0], fence(a, "映射"));
			let frame = s.frame(index(a, "映射"));
			f.open.is_some_and(|(i, lines)| {
				let face = frame.open_face(frame.cell(&f.flow, f.tab().scroll, i), lines);
				f.items()[i].name.starts_with("终于") && lines > 3 && f.flow.below > f.flow.height && face.bottom <= frame.view().bottom
			})
		}, 3.0),
		act("看一眼画面", |a| sketch(a, "映射", "长名称滚到底")),
		act("按 Home", |a| key(a, VK_HOME.0)),
		check("名称收起，滚动范围也短回来", |a| {
			let f = fence(a, "映射");
			f.tab().scroll == 0 && f.flow.below <= f.flow.height
		}, 3.0),
		act("工作改成自由摆放，两个放到最右一列", |a| {
			a.change_settings(number(a, "工作"), false, |own| own.set_icon_options(IconOptions { size: Some(32), wide: Some(0), tall: None }));
			a.run(Command::Set(number(a, "工作"), Change::Free))?;
			let (last, all) = (columns(a, "工作") - 1, names(a, "工作"));
			let keys = [path(a, &all[0]), path(a, &all[1])].map(|p| p.to_string_lossy().into_owned());
			a.move_to_cell(number(a, "工作"), &keys[..1], (last, 1));
			a.recall_cells(number(a, "工作"));
			a.move_to_cell(number(a, "工作"), &keys[1..], (last, 2));
			a.recall_cells(number(a, "工作"));
			NOTED.set(last as u64);
			Ok(())
		}),
		check("记下了", |a| {
			let all = names(a, "工作");
			let last = NOTED.get() as i32;
			last > 3 && cell(a, "工作", &all[0]) == Some((last, 1)) && cell(a, "工作", &all[1]) == Some((last, 2))
		}, 2.0),
		act("图标放大到放不下那一列，再挪别的", |a| {
			a.run(Command::Set(number(a, "工作"), Change::View(FenceView::Icons, Some(IconSizeMode::ExtraLarge))))?;
			let key = path(a, &names(a, "工作")[2]).to_string_lossy().into_owned();
			a.move_to_cell(number(a, "工作"), &[key], (0, 4));
			a.recall_cells(number(a, "工作"));
			Ok(())
		}),
		check("原来的列没有被改写", |a| {
			let (all, last) = (names(a, "工作"), NOTED.get() as i32);
			columns(a, "工作") <= last && cell(a, "工作", &all[0]) == Some((last, 1)) && cell(a, "工作", &all[1]) == Some((last, 2)) && cell(a, "工作", &all[2]) == Some((0, 4))
		}, 2.0),
		act("再选一次自由摆放", |a| a.run(Command::Set(number(a, "工作"), Change::Free))),
		check("摆好的留着", |a| cell(a, "工作", &names(a, "工作")[2]) == Some((0, 4)), 0.5),
		act("图标改回小的", |a| a.run(Command::Set(number(a, "工作"), Change::View(FenceView::Icons, Some(IconSizeMode::Small))))),
		check("回到原来的格子", |a| {
			let f = fence(a, "工作");
			let (width, _) = f.flow.free.expect("是自由摆放");
			f.flow.cells[0].left / width == NOTED.get() as i32
		}, 2.0),
		Step::Quit,
	]);
	steps
}
