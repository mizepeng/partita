//! 在隔离桌面和替身桌面上检查拖动分区时的吸附和提示线、一次排好几个分区。只动自己生成的测试文件夹。

use super::check::*;
use super::check_commands::{choose, empty, number};
use super::check_fences::*;
use super::command::{Change, Offer};
use super::*;
use crate::entries::{Entry, What};
use crate::settings::RollEdge;

/// 分区之间留 15 像素、屏幕边缘留 30 像素的桌面。
pub fn prepare_align(root: &Path) -> Result<Takeover> {
	prepare_with(root, false, |settings| {
		(settings.collapse_delay, settings.snap_gap, settings.snap_screen_margin) = (150, 10.0, 20.0);
		// 默认只有基本的吸附。
		settings.show_snap_guides = true;
		settings.fences[3].members.clear();
	})
}

const ONE: Rect = Rect::new(300, 300, 600, 450);
const TWO: Rect = Rect::new(1400, 420, 600, 450);
const THREE: Rect = Rect::new(2600, 1300, 640, 520);

/// 三个分区摆到固定的位置，展开着，都没锁定。
fn lay_out(app: &mut App) -> Result<()> {
	for (title, to) in [("工作", ONE), ("映射", TWO), ("前一个", THREE)] {
		let f = index(app, title);
		app.screens[0].place(&app.painter, f, to, None);
	}
	// 配置里也要是新的位置，不然改别的设置时会摆回去。
	app.keep_layout();
	app.dirty = true;
	Ok(())
}

fn at(app: &App, title: &str) -> Rect {
	fence(app, title).bounds
}

/// 停下来以后占着的范围。
fn stays(app: &App, title: &str) -> Rect {
	fence(app, title).settled(&app.screens[0].metrics)
}

/// 正拖着的画了几条对齐的线、几条间距的线。
fn lines(app: &App) -> (usize, usize) {
	let guides = app.screens[0].guides();
	let gaps = guides.iter().filter(|g| g.gap).count();
	(guides.len() - gaps, gaps)
}

/// 从标题栏拖着分区，让左上角到 `(x, y)`，还没吸附时的位置。
fn drag_to(app: &App, name: &str, x: i32, y: i32) -> Result<()> {
	let (from, now) = (title(app, name), at(app, name));
	pull(app, from, shift(from, x - now.left, y - now.top))
}

fn nudge(app: &App, x: i32, y: i32) -> Result<()> {
	send(app, WM_MOUSEMOVE, shift(pointer::HELD.get().expect("刚拖过"), x, y))
}

/// 吸附时要不要对齐别的分区、画提示线。
fn align(app: &mut App, on: bool) {
	app.desk.as_mut().expect("检查接管时一定有").settings.show_snap_guides = on;
}

fn band(app: &mut App, titles: &[&str]) -> Result<()> {
	let around = titles.iter().map(|t| stays(app, t)).reduce(|a, b| Rect { left: a.left.min(b.left), top: a.top.min(b.top), right: a.right.max(b.right), bottom: a.bottom.max(b.bottom) });
	app.choose_in(around.expect("至少一个").inflate(4));
	Ok(())
}

fn chosen(app: &App) -> usize {
	app.screens.iter().flat_map(|s| &s.fences).filter(|f| f.chosen).count()
}

/// 这个分区的菜单里「对齐与分布」的条目，没有就是空的。
fn offered(app: &App, title: &str) -> Vec<Entry> {
	match app.arrange_entry(&mut Offer::default(), 0, index(app, title)).map(|e| e.kind) {
		Some(What::Open(entries)) => entries,
		_ => Vec::new(),
	}
}

/// 能选的和灰掉的各几条。
fn usable(app: &App, title: &str) -> (usize, usize) {
	let entries = offered(app, title);
	let choices = entries.iter().filter(|e| matches!(e.kind, What::Choice(_)));
	let off = choices.clone().filter(|e| e.disabled).count();
	(choices.count() - off, off)
}

fn refused(app: &App, why: crate::align::Refusal) -> bool {
	matches!(app.questions.last(), Some(crate::ask::Question::Message { title, text, .. }) if title == text::arrange::menu() && text == text::arrange::refusal(why))
}

fn set(app: &mut App, title: &str, change: Change) -> Result<()> {
	let command = command::Command::Set(number(app, title), change);
	app.run(command)
}

pub fn aligning() -> VecDeque<Step> {
	let check = Step::Check;
	let act = Step::Do;
	let mut steps = VecDeque::new();
	steps.extend(settled());
	steps.extend([
		act("摆好三个分区", lay_out),
		check("没有提示线", |a| still(a) && lines(a) == (0, 0), 0.5),
		// 移动。
		act("拖到另一个的左边，差几个像素", |a| drag_to(a, "工作", 780, 414)),
		check("吸过去，上边对齐、留好间距，两种线都有", |a| at(a, "工作") == Rect::new(785, 420, 600, 450) && lines(a).0 > 0 && lines(a).1 > 0, 1.0),
		act("按住 Ctrl 再挪一点", |a| {
			a.held.control = true;
			nudge(a, 1, 1)
		}),
		check("不吸附，也没有线", |a| at(a, "工作") == Rect::new(781, 415, 600, 450) && lines(a) == (0, 0), 1.0),
		act("松开 Ctrl", |a| {
			a.held.control = false;
			nudge(a, 1, 1)
		}),
		check("又吸过去", |a| at(a, "工作") == Rect::new(785, 420, 600, 450) && lines(a).1 > 0, 1.0),
		act("再挪开一点", |a| nudge(a, -20, 0)),
		check("吸住以后要多拉一点才松开", |a| at(a, "工作").left == 785, 1.0),
		act("再挪开", |a| nudge(a, -10, 0)),
		check("松开了，上边还对齐着", |a| at(a, "工作") == Rect::new(752, 420, 600, 450) && lines(a).0 > 0, 1.0),
		act("松手", |a| let_go(a)),
		check("线收起，停在原地", |a| still(a) && lines(a) == (0, 0) && at(a, "工作") == Rect::new(752, 420, 600, 450), 1.0),
		act("拖到屏幕左边", |a| drag_to(a, "工作", 41, 1200)),
		check("离屏幕边缘留 30 像素", |a| at(a, "工作").left == a.screens[0].work.left + 30 && lines(a) == (1, 0), 1.0),
		act("按 Esc", |a| a.key(crate::keys::Key::Escape, Mods::default())),
		check("线收起，回到原处", |a| lines(a) == (0, 0) && at(a, "工作") == Rect::new(752, 420, 600, 450), 0.0),
		act("松手，关掉对齐，再拖过去", |a| {
			let_go(a)?;
			align(a, false);
			drag_to(a, "工作", 780, 414)
		}),
		check("挨着的照样吸附，没有线", |a| at(a, "工作") == Rect::new(785, 420, 600, 450) && lines(a) == (0, 0), 1.0),
		act("松手，拖到离别的分区很远的地方，上边只差几个像素", |a| {
			let_go(a)?;
			drag_to(a, "工作", 304, 414)
		}),
		check("不和远处的对齐", |a| at(a, "工作") == Rect::new(304, 414, 600, 450) && lines(a) == (0, 0), 1.0),
		act("打开对齐，再挪一点", |a| {
			align(a, true);
			nudge(a, 1, 0)
		}),
		check("对齐了，有线", |a| at(a, "工作") == Rect::new(305, 420, 600, 450) && lines(a).0 > 0, 1.0),
		act("松手", |a| let_go(a)),
		check("停在对齐的地方", |a| still(a) && lines(a) == (0, 0) && at(a, "工作") == Rect::new(305, 420, 600, 450), 1.0),
		act("关掉对齐，拖到屏幕正中附近", |a| {
			align(a, false);
			drag_to(a, "工作", 1616, 1500)
		}),
		check("不吸到正中", |a| at(a, "工作") == Rect::new(1616, 1500, 600, 450) && lines(a) == (0, 0), 1.0),
		act("打开对齐，再挪一点", |a| {
			align(a, true);
			nudge(a, 1, 0)
		}),
		check("吸到正中，有线", |a| at(a, "工作") == Rect::new(1620, 1500, 600, 450) && lines(a).0 > 0, 1.0),
		act("松手", |a| let_go(a)),
		check("停好了", |a| still(a) && at(a, "工作") == Rect::new(1620, 1500, 600, 450), 1.0),
		// 调整大小。
		act("摆回去，拖右边靠近另一个", |a| {
			lay_out(a)?;
			let from = Point { x: ONE.right - 2, y: (ONE.top + ONE.bottom) / 2 };
			pull(a, from, shift(from, 480, 0))
		}),
		check("停在留好间距的地方，有间距线", |a| at(a, "工作") == Rect { right: TWO.left - 15, ..ONE } && lines(a).1 > 0, 1.0),
		act("放弃", |a| {
			a.key(crate::keys::Key::Escape, Mods::default())?;
			let_go(a)
		}),
		check("回到原处，没有线", |a| still(a) && at(a, "工作") == ONE && lines(a) == (0, 0), 1.0),
		// 一次排好几个。
		check("没框选时菜单里没有", |a| offered(a, "工作").is_empty(), 0.0),
		act("框住两个", |a| band(a, &["工作", "映射"])),
		check("两个都有，等间距的灰着，没框住的没有", |a| chosen(a) == 2 && usable(a, "工作") == (6, 2) && usable(a, "映射") == (6, 2) && offered(a, "前一个").is_empty(), 0.0),
		act("在标题上点右键，选顶端对齐", |a| {
			let point = title(a, "工作");
			choose(a, point, "choose:顶端对齐")
		}),
		check("上边对齐，左右不变，还选中着", |a| still(a) && at(a, "工作") == ONE && at(a, "映射") == TWO.offset(0, -120) && chosen(a) == 2 && a.popped.is_none(), 3.0),
		check("写进文件", |a| saved(a).fences.iter().any(|f| f.title == "映射" && f.bounds() == TWO.offset(0, -120)), 3.0),
		act("在空白处点右键，选右对齐", |a| {
			let point = empty(a, "工作");
			choose(a, point, "choose:右对齐")
		}),
		check("会叠在一起，说明原因，都不动", |a| refused(a, crate::align::Refusal::Overlap) && at(a, "工作") == ONE && at(a, "映射") == TWO.offset(0, -120) && chosen(a) == 2, 3.0),
		act("锁定一个，上下错开，再顶端对齐", |a| {
			a.questions.clear();
			lay_out(a)?;
			set(a, "映射", Change::Lock(true))?;
			let point = title(a, "工作");
			choose(a, point, "choose:顶端对齐")
		}),
		check("锁定的不动，另一个跟它对齐", |a| still(a) && at(a, "工作") == ONE.offset(0, 120) && at(a, "映射") == TWO && a.questions.is_empty(), 3.0),
		act("两个都锁定，再顶端对齐", |a| {
			lay_out(a)?;
			set(a, "工作", Change::Lock(true))?;
			let point = title(a, "工作");
			choose(a, point, "choose:顶端对齐")
		}),
		check("都不能动，说明原因", |a| refused(a, crate::align::Refusal::Locked) && at(a, "工作") == ONE && at(a, "映射") == TWO, 3.0),
		act("解锁，三个一起框住", |a| {
			set(a, "映射", Change::Lock(false))?;
			set(a, "工作", Change::Lock(false))?;
			lay_out(a)?;
			a.questions.clear();
			band(a, &["工作", "映射", "前一个"])
		}),
		check("八项都能选", |a| chosen(a) == 3 && usable(a, "前一个") == (8, 0), 0.5),
		act("选水平等间距分布", |a| {
			let point = title(a, "映射");
			choose(a, point, "choose:水平等间距分布")
		}),
		check("两边不动，中间的间距一样", |a| {
			let [one, two, three] = ["工作", "映射", "前一个"].map(|t| at(a, t));
			still(a) && one == ONE && three == THREE && two.top == TWO.top && ((two.left - one.right) - (three.left - two.right)).abs() <= 1
		}, 3.0),
		act("卷起一个", |a| {
			lay_out(a)?;
			let point = button_center(&a.screens[0], index(a, "映射"), Button::Roll);
			press(a, point)
		}),
		check("卷起了", |a| still(a) && fence(a, "映射").collapsed, 2.0),
		act("鼠标移开，框住两个，垂直居中", |a| {
			leave(a)?;
			band(a, &["工作", "映射"])?;
			let point = title(a, "工作");
			choose(a, point, "choose:垂直居中")
		}),
		check("按收起的那一条对齐，还卷着，方向不变", |a| {
			let (one, two) = (stays(a, "工作"), stays(a, "映射"));
			let f = fence(a, "映射");
			still(a) && ((one.top + one.bottom) - (two.top + two.bottom)).abs() <= 1 && f.rolled_up && f.style().edge == RollEdge::Top && f.bounds.height() == TWO.height()
		}, 3.0),
		// 卷起的吸附时只看那一条。
		act("拖着卷起的靠近另一个的下边", |a| {
			a.clear_chosen();
			let (one, two) = (at(a, "工作"), at(a, "映射"));
			let from = title(a, "映射");
			pull(a, from, shift(from, one.left - two.left + 6, one.bottom + 15 - two.top + 5))
		}),
		check("左边对齐，留好间距", |a| {
			let (one, two) = (at(a, "工作"), fence(a, "映射").visible());
			two.left == one.left && two.top == one.bottom + 15 && lines(a).0 > 0 && lines(a).1 > 0
		}, 1.0),
		act("松手", |a| let_go(a)),
		check("停在那里", |a| still(a) && stays(a, "映射").top == at(a, "工作").bottom + 15 && lines(a) == (0, 0), 1.0),
		act("展开，摆回去，框住两个", |a| {
			let point = button_center(&a.screens[0], index(a, "映射"), Button::Roll);
			press(a, point)
		}),
		check("展开了", |a| still(a) && !fence(a, "映射").rolled_up, 2.0),
		act("摆回去，框住两个，在空白处按住右键拖", |a| {
			lay_out(a)?;
			band(a, &["工作", "映射"])?;
			let from = empty(a, "工作");
			send(a, WM_MOUSEMOVE, from)?;
			send(a, WM_RBUTTONDOWN, from)
		}),
		Step::Wait(0.1),
		check("按下时还选中着", |a| chosen(a) == 2 && a.band.is_some(), 0.5),
		act("拖出选框", |a| nudge(a, -90, -60)),
		check("改成框选图标，不再选中分区", |a| a.banding() && chosen(a) == 0, 1.0),
		act("松开", |a| send(a, WM_RBUTTONUP, pointer::HELD.get().unwrap_or_default())),
		check("弹出菜单", |a| a.popped.is_some(), 2.0),
		act("关掉", |a| {
			a.close_menus();
			Ok(())
		}),
		check("关了", |a| a.popped.is_none(), 3.0),
		Step::Wait(0.5),
		Step::Quiet(0.5, 1.0),
		Step::Quit,
	]);
	steps
}
