//! 在隔离桌面和替身桌面上检查框选分区、几个分区一起移动和拖到一半放弃。只动自己生成的测试文件夹。

use super::check::*;
use super::check_displays::*;
use super::check_fences::*;
use super::command::{Change, Command};
use super::*;
use crate::hook::Seen;

thread_local! {
	/// 拖动之前「工作」和「映射」的范围。
	static PAIR: std::cell::Cell<[Rect; 2]> = const { std::cell::Cell::new([Rect::new(0, 0, 0, 0); 2]) };
}

fn pair(app: &App) -> [Rect; 2] {
	["工作", "映射"].map(|t| fence(app, t).bounds)
}

/// 从一个角拖到另一个角再松开。
fn frame_with(app: &App, area: Rect, alt: bool) -> Result<()> {
	let reporter = &app.watcher.as_ref().expect("接管时一定有").reporter;
	let (from, to) = (Point { x: area.left, y: area.top }, Point { x: area.right, y: area.bottom });
	pointer::HELD.set(Some(to));
	for seen in [Seen::Pressed { right: false, at: from, add: false, twice: false }, Seen::Banding { right: false }, Seen::Released { right: false, at: to, alt }] {
		let _ = reporter.send(Update::Seen(seen));
	}
	Ok(())
}

/// 刚好框住「工作」和「映射」，各边差几个像素没框全。
fn around(app: &App) -> Rect {
	let [a, b] = pair(app);
	Rect { left: a.left.min(b.left), top: a.top.min(b.top), right: a.right.max(b.right), bottom: a.bottom.max(b.bottom) }.inflate(-6)
}

fn chosen(app: &App) -> Vec<&str> {
	let mut all: Vec<&str> = app.screens.iter().flat_map(|s| &s.fences).filter(|f| f.chosen).map(|f| f.tab().group.title.as_str()).collect();
	all.sort_unstable();
	all
}

fn both(app: &App) -> bool {
	chosen(app) == ["工作", "映射"] && app.band.is_none()
}

/// 两个分区都挪了，而且挪得一样远。
fn moved_together(app: &App) -> bool {
	let (from, to) = (PAIR.get(), pair(app));
	let by = |i: usize| (to[i].left - from[i].left, to[i].top - from[i].top);
	by(0) == by(1) && by(0) != (0, 0)
}

fn take(app: &App, to: impl Fn(Point) -> Point) -> Result<()> {
	PAIR.set(pair(app));
	let from = title(app, "工作");
	pull(app, from, to(from))
}

pub fn together() -> VecDeque<Step> {
	let check = Step::Check;
	let act = Step::Do;
	let mut steps = VecDeque::new();
	steps.extend(settled());
	steps.extend([
		act("框住两个分区，按着 Alt 松开", |a| frame_with(a, around(a), true)),
		check("按着 Alt 不选分区", |a| a.band.is_none() && chosen(a).is_empty(), 0.5),
		act("框住两个分区", |a| frame_with(a, around(a), false)),
		check("两个都选中，标签组没有", both, 1.0),
		act("看一眼画面", |a| sketch(a, "工作", "框选中的分区")),
		act("拖其中一个的标题", |a| take(a, |p| shift(p, 90, 260))),
		check("一起移动，相对位置不变", |a| a.drag.as_ref().is_some_and(|d| d.companions.len() == 1) && moved_together(a), 1.0),
		act("按 Esc", |a| a.key(crate::keys::Key::Escape, Mods::default())),
		check("都回到原处，还选中着", |a| a.drag.is_none() && pair(a) == PAIR.get() && both(a), 0.0),
		act("松手", |a| let_go(a)),
		Step::Wait(0.3),
		check("松手不再有动作", |a| still(a) && pair(a) == PAIR.get(), 0.0),
		act("拖到标签组上面松手", |a| {
			let to = middle(fence(a, "前一个").bounds);
			take(a, |_| to)?;
			let_go(a)
		}),
		check("不合并，整组滑到空位", |a| apart(a) && moved_together(a) && fence(a, "工作").tabs.len() == 1, 2.0),
		check("新位置写进配置", |a| {
			let all = saved(a).fences;
			["工作", "映射"].iter().all(|t| all.iter().any(|f| f.title == *t && f.bounds() == fence(a, t).bounds))
		}, 3.0),
		act("拖出屏幕下边松手", |a| {
			take(a, |p| Point { x: p.x - 300, y: 2150 })?;
			let_go(a)
		}),
		check("整组收进工作区", |a| apart(a) && moved_together(a), 2.0),
		act("锁定另一个再拖", |a| {
			let number = tab(a, "映射").number;
			a.run(Command::Set(number, Change::Lock(true)))?;
			take(a, |p| shift(p, -60, 40))
		}),
		check("锁定的不动", |a| a.drag.as_ref().is_some_and(|d| d.moved && d.companions.is_empty()) && pair(a)[1] == PAIR.get()[1] && pair(a)[0] != PAIR.get()[0], 1.0),
		act("放弃，解锁", |a| {
			a.key(crate::keys::Key::Escape, Mods::default())?;
			let_go(a)?;
			let number = tab(a, "映射").number;
			a.run(Command::Set(number, Change::Lock(false)))
		}),
		check("回到原处", |a| still(a) && pair(a) == PAIR.get() && both(a), 0.5),
		act("点一个图标", |a| {
			let at = inside(a, "工作", &names(a, "工作")[0]);
			click(a, at, false)
		}),
		check("不再选中分区", |a| chosen(a).is_empty() && selected(a) == 1, 0.5),
		act("再框住", |a| frame_with(a, around(a), false)),
		check("又选中", both, 1.0),
		act("点没选中的那个的标题", |a| {
			let point = title(a, "前一个");
			press(a, point)
		}),
		check("不再选中", |a| chosen(a).is_empty() && still(a), 0.5),
		act("拖右边调整大小", |a| {
			PAIR.set(pair(a));
			let r = fence(a, "工作").visible();
			let from = Point { x: r.right - 2, y: (r.top + r.bottom) / 2 };
			pull(a, from, shift(from, -170, 0))
		}),
		check("变窄了，中间有提示", |a| fence(a, "工作").bounds.width() < PAIR.get()[0].width() && fence(a, "工作").hint.is_some(), 1.0),
		act("按 Esc", |a| a.key(crate::keys::Key::Escape, Mods::default())),
		check("大小还原，提示消失", |a| pair(a) == PAIR.get() && fence(a, "工作").hint.is_none(), 0.0),
		act("松手，显示器变成左边 150%、右边 100%", |a| {
			let_go(a)?;
			pretend(a, two(1.5, 1.0))
		}),
		check("摆好了", |a| arranged(a) && a.screens.len() == 2, 10.0),
		act("放到同一个显示器上，一起选中", |a| {
			for (i, title) in ["工作", "映射"].into_iter().enumerate() {
				let (screen, f, _) = a.locate(tab(a, title).number);
				let to = Rect::new(60 + 700 * i as i32, 900, 600, 450);
				if screen == 0 { a.screens[0].place(&a.painter, f, to, None) } else { _ = a.hand_over(screen, f, 0, to)? }
			}
			frame_with(a, around(a), false)
		}),
		check("都选中", both, 2.0),
		act("一起拖到右边的显示器", |a| {
			PAIR.set(pair(a));
			haul(a, "工作", Point { x: 2200, y: 800 })
		}),
		check("都跟过去，按那边的比例缩小", |a| ["工作", "映射"].iter().all(|t| screen_of(a, t) == 1 && fence(a, t).bounds.width() == 400), 2.0),
		act("按 Esc", |a| a.key(crate::keys::Key::Escape, Mods::default())),
		check("都回到左边原处，大小还原", |a| pair(a) == PAIR.get() && ["工作", "映射"].iter().all(|t| screen_of(a, t) == 0) && both(a), 0.0),
		act("再拖过去松手", |a| {
			drop_here(a)?;
			haul(a, "工作", Point { x: 2200, y: 800 })?;
			drop_here(a)
		}),
		check("都留在右边，不压别的分区", |a| arranged(a) && ["工作", "映射"].iter().all(|t| screen_of(a, t) == 1), 5.0),
		Step::Wait(1.5),
		Step::Quit,
	]);
	steps
}
