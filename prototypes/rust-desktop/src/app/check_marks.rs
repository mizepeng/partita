//! 在隔离桌面和替身桌面上检查高亮、选中后展开完整名称，和从图标添加整理规则。只动自己生成的测试文件夹。

use super::check::*;
use super::check_commands::{choose, empty, yes};
use super::check_drops::mapped;
use super::check_fences::*;
use super::*;
use crate::model::Rect;
use crate::settings::FenceView;

const LONG: &str = "一个名称特别长的文件，要排好几行才放得下，平时只显示前面两行.txt";
/// 没有接上的盘。
const AWAY: &str = r"Q:\没有接上\留着.txt";
const RED: [u8; 3] = [0xE5, 0x48, 0x4D];

fn same_color(mark: Option<[f32; 3]>, color: [u8; 3]) -> bool {
	mark.is_some_and(|m| m.iter().zip(color).all(|(a, b)| (a * 255.0).round() as u8 == b))
}

fn first(app: &App) -> At {
	inside(app, "工作", &names(app, "工作")[0])
}

fn mark(app: &App, at: At) -> Option<[f32; 3]> {
	app.item(at).mark
}

fn long_loose(app: &App) -> At {
	loose(app, LONG).expect("有这个图标")
}

/// 展开了名称的是哪个图标，一共几行。
fn open(app: &App, title: &str) -> Option<(String, u32)> {
	fence(app, title).open.map(|(i, lines)| (names(app, title)[i].clone(), lines))
}

/// 展开以后的屏幕范围比格子高出多少。
fn extra(app: &App, title: &str) -> Rect {
	let (f, frame) = (fence(app, title), app.screens[0].frame(index(app, title)));
	let (i, lines) = f.open.expect("展开着");
	let cell = frame.cell(&f.flow, f.tab().scroll, i);
	let (face, open, whole) = (frame.face(cell), frame.open_face(cell, lines), f.whole());
	Rect { top: face.bottom, ..open }.offset(whole.left, whole.top)
}

pub fn prepare_marks(root: &Path) -> Result<Takeover> {
	let gone = root.join("映射").join("已经删掉的.txt").to_string_lossy().into_owned();
	prepare_with(root, false, |settings| {
		settings.fences[3].members.clear();
		settings.highlights.set(&gone, "#0090FF".to_owned());
		settings.highlights.set(AWAY, "#0090FF".to_owned());
	})
}

pub fn marks() -> VecDeque<Step> {
	let check = Step::Check;
	let act = Step::Do;
	let mut steps = VecDeque::new();
	steps.extend(settled());
	steps.extend([
		check("映射分区列出文件", |a| names(a, "映射").len() == 4, 3.0),
		check("已经删掉的文件不再留着高亮，别的盘上的留着", |a| desk(a).settings.highlights.0.iter().map(|h| h.0.as_str()).collect::<Vec<_>>() == [AWAY], 0.0),
		// 高亮。
		act("分区里的图标选红色", |a| {
			let point = center(a, first(a));
			choose(a, point, "choose:红色")
		}),
		check("标上红色，写进配置", |a| same_color(mark(a, first(a)), RED) && saved(a).highlights.0.iter().any(|h| h.1 == "#E5484D"), 3.0),
		act("散放的图标选蓝色", |a| {
			let point = center(a, At { screen: 0, home: Home::Desktop, index: 0 });
			choose(a, point, "choose:蓝色")
		}),
		check("散放的也标上", |a| same_color(mark(a, At { screen: 0, home: Home::Desktop, index: 0 }), [0, 0x90, 0xFF]), 1.0),
		act("映射分区里的选自定义颜色", |a| {
			a.answers.push_back(Answer::Color([1, 2, 254]));
			let point = center(a, inside(a, "映射", "映射甲.txt"));
			choose(a, point, "choose:自定义颜色…")
		}),
		check("用挑的颜色，对话框从第一种颜色开始", |a| same_color(mark(a, inside(a, "映射", "映射甲.txt")), [1, 2, 254]) && matches!(a.questions.last(), Some(Question::Color { start: RED })), 1.0),
		act("看一眼画面", |a| {
			a.select(None, false);
			sketch(a, "工作", "高亮")
		}),
		act("外面给映射文件夹里的文件改名", |a| std::fs::rename(mapped(a, "映射甲.txt"), mapped(a, "映射甲二.txt")).map_err(failed)),
		check("高亮跟着走", |a| has(a, "映射", "映射甲二.txt") && same_color(mark(a, inside(a, "映射", "映射甲二.txt")), [1, 2, 254]) && !desk(a).settings.highlights.0.iter().any(|h| h.0.ends_with("映射甲.txt")), 3.0),
		act("移出分区", |a| {
			let point = center(a, first(a));
			choose(a, point, "choose:移出分区")
		}),
		check("到了桌面上还是红色", |a| a.screens[0].loose.icons().iter().any(|i| same_color(i.item.mark, RED)), 2.0),
		act("取消高亮", |a| {
			let index = a.screens[0].loose.icons().iter().position(|i| same_color(i.item.mark, RED)).expect("刚移出来");
			let point = center(a, At { screen: 0, home: Home::Desktop, index });
			choose(a, point, "choose:取消高亮")
		}),
		check("没有红色了", |a| !a.screens[0].loose.icons().iter().any(|i| same_color(i.item.mark, RED)) && !desk(a).settings.highlights.0.iter().any(|h| h.1 == "#E5484D"), 1.0),
		// 飞过的图标。
		act("给分区里的都标上，再当作它们飞着", |a| {
			let all: Vec<PathBuf> = fence(a, "工作").items().iter().filter_map(|i| i.path.clone()).collect();
			a.set_highlight(&all, Some("#30A46C"));
			let keys: Vec<String> = all.iter().map(|p| text::fold(&p.to_string_lossy())).collect();
			a.set_away(&keys, true);
			a.set_away(&keys, false);
			Ok(())
		}),
		check("落地以后先藏着", |a| a.item(first(a)).veil > 0.0 && a.veiled, 0.0),
		check("再一起淡入", |a| fence(a, "工作").items().iter().all(|i| i.veil == 0.0) && !a.veiled, 1.0),
		// 展开完整名称。
		act("映射文件夹里来了一个名称很长的文件", |a| std::fs::write(mapped(a, LONG), "长").map_err(failed)),
		check("列出来了", |a| has(a, "映射", LONG), 3.0),
		check("没有选中时不展开", |a| open(a, "映射").is_none(), 0.0),
		act("点它", |a| {
			let point = center(a, inside(a, "映射", LONG));
			press(a, point)?;
			leave(a)
		}),
		check("展开完整名称", |a| open(a, "映射").is_some_and(|(name, lines)| name == LONG && lines > 2), 1.0),
		check("多出来的地方也算点在它上面", |a| {
			let (area, at) = (extra(a, "映射"), inside(a, "映射", LONG));
			area.height() > 10 && a.item_under(a.screens[0].input, Point { x: middle(area).x, y: area.bottom - 4 }) == Some(at)
		}, 0.0),
		act("看一眼画面", |a| sketch(a, "映射", "展开名称")),
		act("按住 Ctrl 再选一个", |a| {
			let other = inside(a, "映射", "映射丙.txt");
			a.set_selected(other, true);
			Ok(())
		}),
		check("换成刚选中的", |a| open(a, "映射").is_some_and(|o| o.0 == "映射丙.txt"), 1.0),
		act("再取消刚才选的", |a| {
			let other = inside(a, "映射", "映射丙.txt");
			a.set_selected(other, false);
			Ok(())
		}),
		check("回到还选中的那个", |a| open(a, "映射").is_some_and(|o| o.0 == LONG), 1.0),
		act("换成列表", |a| {
			let point = empty(a, "映射");
			choose(a, point, "choose:列表")
		}),
		check("换了", |a| fence(a, "映射").style().view == FenceView::List, 2.0),
		act("选中它", |a| {
			let at = inside(a, "映射", LONG);
			a.select(Some(at), false);
			Ok(())
		}),
		check("列表里也展开", |a| fence(a, "映射").style().view == FenceView::List && open(a, "映射").is_some_and(|(name, lines)| name == LONG && lines > 1) && extra(a, "映射").height() > 10, 2.0),
		act("看一眼画面", |a| sketch(a, "映射", "列表展开名称")),
		act("换成详细信息", |a| {
			let point = empty(a, "映射");
			choose(a, point, "choose:详细信息")
		}),
		check("换了", |a| fence(a, "映射").style().view == FenceView::Details, 2.0),
		act("选中它", |a| {
			let at = inside(a, "映射", LONG);
			a.select(Some(at), false);
			Ok(())
		}),
		check("详细信息里不展开", |a| fence(a, "映射").style().view == FenceView::Details && a.item(inside(a, "映射", LONG)).selected && open(a, "映射").is_none(), 0.0),
		act("桌面上来了一个名称很长的文件", |a| std::fs::write(path(a, LONG), "长").map_err(failed)),
		check("列出来了", |a| loose(a, LONG).is_some(), 5.0),
		act("选中它", |a| {
			a.select(Some(long_loose(a)), false);
			Ok(())
		}),
		check("散放的也展开，能点中的范围跟着变高", |a| {
			let icon = &a.screens[0].loose.icons()[long_loose(a).index];
			icon.bounds.height() > icon.closed.height() + 20 && a.item_under(a.screens[0].input, Point { x: middle(icon.bounds).x, y: icon.bounds.bottom - 4 }) == Some(long_loose(a))
		}, 1.0),
		act("取消选中", |a| {
			a.select(None, false);
			Ok(())
		}),
		check("收回去", |a| a.screens[0].loose.icons().iter().all(|i| i.bounds == i.closed) && a.screens[0].loose.open().is_none(), 1.0),
		// 从图标添加规则。
		act("分区里的快捷方式选「以后把这类文件都放到这里」", |a| {
			NOTED.set(desk(a).settings.rules.len() as u64);
			a.questions.clear();
			yes(a);
			let point = center(a, inside(a, "工作", &names(a, "工作")[0]));
			choose(a, point, "choose:以后把这类文件都放到这里…")
		}),
		check("说清楚了，规则排在最前面", |a| {
			let (rules, own) = (&desk(a).settings.rules, settings(a, "工作"));
			let asked = matches!(a.questions.last(), Some(Question::Message { title, .. }) if title == text::add_rule_title());
			asked && rules.len() as u64 == NOTED.get() + 1 && rules[0].name == "工作" && rules[0].fence_id.as_ref() == Some(&own.id)
		}, 6.0),
		Step::Wait(0.6),
		check("写进配置", |a| saved(a).rules.len() as u64 == NOTED.get() + 1, 3.0),
		Step::Quit,
	]);
	steps
}
