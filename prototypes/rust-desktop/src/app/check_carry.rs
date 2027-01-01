//! 在隔离桌面和替身桌面上检查拖着东西经过卷起的分区：马上展开，能放到里面的位置，离开以后收起。只动自己生成的测试文件夹。

use super::check::*;
use super::check_commands::{empty, number};
use super::check_drops::{edge, mapped};
use super::check_fences::*;
use super::*;
use crate::settings::{AppSettings, FenceSettings, SortField};
use crate::transfer::{Rehearsal, SHOWN};

/// 比收起的延迟长得多，该收起的早就收起了。
const LONG: f64 = 0.7;

thread_local! {
	/// 正拖着的图标叫什么。
	static CARRIED: RefCell<String> = const { RefCell::new(String::new()) };
}

/// 全都卷着，另有一个锁着的。藏着的要停很久才展开，拖着东西时不能等它。
pub fn prepare_carries(root: &Path) -> Result<Takeover> {
	prepare_with(root, false, |settings| {
		(settings.collapse_delay, settings.auto_hide_reveal_delay, settings.expand_on_hover) = (150, 60_000, false);
		(settings.fences[0].sort_by, settings.fences[0].sort_descending) = (SortField::Custom, false);
		settings.fences[3].members.clear();
		settings.fence_lock_password = Some(crate::password::hash("只供检查"));
		settings.fences.push(FenceSettings { title: "锁着".to_owned(), x: 900, y: 900, width: 640, height: 400, password_locked: true, ..Default::default() });
		settings.fences.iter_mut().for_each(|f| f.rolled_up = true);
	})
}

/// 收起时露着的那一条。
fn strip(app: &App, title: &str) -> Point {
	middle(fence(app, title).visible())
}

fn open(app: &App, title: &str) -> bool {
	let f = fence(app, title);
	still(app) && !f.collapsed && f.lifted && f.visible() == f.whole() && settings(app, title).rolled_up && ours(app, middle(f.whole()))
}

fn shut(app: &App, title: &str) -> bool {
	let f = fence(app, title);
	still(app) && f.collapsed && !f.lifted
}

/// 只有这一个展开着。
fn only(app: &App, title: &str) -> bool {
	open(app, title) && app.screens[0].fences.iter().filter(|f| !f.collapsed).count() == 1
}

fn closed(app: &App) -> bool {
	still(app) && app.entered.is_none() && app.target.is_none() && app.screens[0].fences.iter().all(|f| f.collapsed && !f.lifted)
}

/// 从资源管理器拖一个文件停在 `at`，鼠标也在那里。
fn bring(app: &mut App, at: Point, hold: f64) -> Result<()> {
	pointer::HELD.set(Some(at));
	app.next = Some(Next::Simulate(Rehearsal { paths: vec![mapped(app, "映射甲.txt")], at, hold, ..Default::default() }));
	Ok(())
}

/// 从本程序拖起 `from` 停在 `at`。
fn lift(app: &mut App, from: At, at: Point, release: bool) -> Result<()> {
	app.select(Some(from), false);
	CARRIED.set(app.item(from).name.clone());
	let (paths, start) = (app.gather(from), center(app, from));
	app.begin_drag_out(from, &paths, start);
	pointer::HELD.set(Some(at));
	app.next = Some(Next::Simulate(Rehearsal { paths, at, hold: LONG, release, ..Default::default() }));
	Ok(())
}

/// 不松手，拖到桌面空白处去，和按 Esc 取消一样。
fn away(app: &mut App) -> Result<()> {
	let at = blank(app);
	pointer::HELD.set(Some(at));
	app.next = Some(Next::Simulate(Rehearsal { paths: vec![mapped(app, "映射甲.txt")], at, leave: true, ..Default::default() }));
	Ok(())
}

fn loose_file(app: &App) -> At {
	app.places().into_iter().find(|p| p.home == Home::Desktop && app.item(*p).file).expect("有散放的文件")
}

/// 分区里第 `index` 个图标左边的空隙，松手就插到它前面。
fn before(app: &App, title: &str, index: usize) -> Point {
	let (f, whole) = (super::check_fences::index(app, title), fence(app, title).whole());
	let cell = app.cell(0, f, index).offset(whole.left, whole.top);
	Point { x: cell.left + 3, y: (cell.top + cell.bottom) / 2 }
}

fn set(app: &mut App, edit: impl FnOnce(&mut AppSettings)) -> Result<()> {
	edit(&mut app.desk.as_mut().expect("检查接管时一定有").settings);
	app.restyle();
	Ok(())
}

/// 各种来源拖到各种卷着的分区上，和「悬停展开」开没开没有关系。
fn round() -> Vec<Step> {
	let check = Step::Check;
	let act = Step::Do;
	vec![
		// 资源管理器拖来的，映射分区。
		act("从资源管理器拖到卷起的映射分区上", |a| {
			let at = strip(a, "映射");
			bring(a, at, LONG)
		}),
		check("展开了，盖住应用", |a| only(a, "映射"), 0.0),
		check("系统占着消息循环，展开的动画也跟得上屏幕刷新", |a| {
			let seen = a.frames.summary();
			seen.refreshes > 10 && seen.missed * 4 <= seen.refreshes
		}, 0.0),
		Step::Wait(LONG),
		check("停着不走就一直开着", |a| only(a, "映射"), 0.0),
		act("不放，拖走", away),
		check("照常收起", closed, 2.0),
		// 散放的图标，桌面分区。
		act("拖一个散放的图标到卷起的桌面分区上", |a| {
			let (from, at) = (loose_file(a), strip(a, "工作"));
			lift(a, from, at, false)
		}),
		check("展开了，标着放到它里面", |a| only(a, "工作") && a.target.is_some_and(|t| t.fence == index(a, "工作")), 0.0),
		act("挪到第二个图标前面松手", |a| {
			let (from, at) = (loose_file(a), before(a, "工作", 1));
			lift(a, from, at, true)
		}),
		check("放在了那里", |a| names(a, "工作").get(1).is_some_and(|n| CARRIED.with_borrow(|c| n == c)) && !a.dragging_out && a.entered.is_none(), 1.0),
		Step::Wait(LONG),
		check("鼠标还没动过，不收起", |a| only(a, "工作"), 0.0),
		// 别的分区的图标。
		act("从展开着的分区拖一个图标到卷起的映射分区上", |a| {
			let (from, at) = (inside(a, "工作", &names(a, "工作")[0]), strip(a, "映射"));
			lift(a, from, at, false)
		}),
		check("它展开了，拖出来的那个收起", |a| only(a, "映射") && shut(a, "工作"), 1.0),
		act("挪到里面的文件夹上", |a| {
			let (from, at) = (loose_file(a), center(a, inside(a, "映射", "资料")));
			lift(a, from, at, false)
		}),
		check("交给文件夹", |a| a.aimed.as_ref().is_some_and(|p| p.ends_with("资料")) && edge(a) == Some(true), 0.0),
		Step::Wait(LONG),
		check("停在文件夹上也一直开着", |a| only(a, "映射"), 0.0),
		act("不放，拖走", away),
		check("照常收起", closed, 2.0),
		// 标签组。
		act("拖到卷起的标签组里另一个标签上", |a| {
			let f = fence(a, "后一个");
			let other = f.tabs[1 - f.active].number;
			NOTED.set(other as u64);
			let at = a.tab_center(other);
			bring(a, at, 1.0)
		}),
		check("展开了，过一会儿切过去", |a| only(a, "后一个") && fence(a, "后一个").tab().number as u64 == NOTED.get(), 0.0),
		check("记下换到了哪个标签", |a| saved(a).groups[0].active == fence(a, "后一个").tab().group.id, 3.0),
		act("不放，拖走", away),
		check("照常收起", closed, 2.0),
		// 离开的那一声没有处理。
		act("拖到卷起的映射分区上，然后没了下文", |a| {
			let at = strip(a, "映射");
			bring(a, at, 0.0)
		}),
		act("鼠标在别的分区上动了一下，又走了", |a| {
			send(a, WM_MOUSEMOVE, a.tab_center(fence(a, "后一个").tab().number))?;
			leave(a)
		}),
		check("照常收起", closed, 2.0),
		// 锁着的。
		act("拖到卷起的、锁着的分区上", |a| {
			let at = strip(a, "锁着");
			bring(a, at, LONG)
		}),
		check("展开了，边亮着，但是不让放", |a| only(a, "锁着") && SHOWN.get().0 == 0 && edge(a) == Some(false) && a.sealed(number(a, "锁着")), 0.0),
		act("不放，拖走", away),
		check("照常收起", closed, 2.0),
	]
}

pub fn carries() -> VecDeque<Step> {
	let check = Step::Check;
	let act = Step::Do;
	let mut steps = VecDeque::new();
	steps.push_back(act("鼠标放在空白处，映射的文件夹里放一个文件夹", |a| {
		pointer::HELD.set(Some(blank(a)));
		std::fs::create_dir(mapped(a, "资料")).map_err(failed)
	}));
	steps.extend(settled());
	steps.extend([
		check("全都卷着", |a| closed(a) && has(a, "映射", "资料"), 4.0),
		act("「悬停展开」关着，鼠标空着手停上去", |a| send(a, WM_MOUSEMOVE, strip(a, "映射"))),
		Step::Wait(LONG),
		check("不展开", |a| a.over.is_some() && closed(a), 0.0),
		act("鼠标移开", |a| leave(a)),
	]);
	steps.extend(round());
	steps.extend([
		act("打开自动隐藏", |a| set(a, |s| s.auto_hide = true)),
		check("藏起来了", |a| fence(a, "映射").away(), 1.0),
		act("从资源管理器拖到藏着的地方", |a| {
			let at = strip(a, "映射");
			bring(a, at, 0.0)
		}),
		check("不用等，马上展开", |a| !fence(a, "映射").collapsed, 0.0),
		check("整个露出来", |a| only(a, "映射"), 1.0),
		act("不放，拖走", away),
		check("又藏起来", |a| closed(a) && fence(a, "映射").away(), 2.0),
		act("关掉自动隐藏，打开「悬停展开」", |a| set(a, |s| (s.auto_hide, s.expand_on_hover) = (false, true))),
		check("露出标题栏", |a| !fence(a, "映射").away() && closed(a), 1.0),
	]);
	steps.extend(round());
	steps.extend([
		// 拖的是分区本身、拖出选框，都不算拖着东西。
		act("拖着分区经过另一个卷起的分区", |a| {
			let (from, to) = (title(a, "工作"), strip(a, "映射"));
			pull(a, from, to)
		}),
		Step::Wait(LONG),
		check("那个不展开", |a| a.drag.is_some() && fence(a, "映射").collapsed && a.entered.is_none(), 0.0),
		act("拖回原来的地方松手", |a| {
			let at = Point { x: 340, y: 230 };
			send(a, WM_MOUSEMOVE, at)
		}),
		Step::Wait(0.2),
		act("松手", |a| let_go(a)),
		Step::Wait(0.2),
		act("鼠标移开", |a| leave(a)),
		check("都收着", closed, 2.0),
		act("鼠标停到分区上", |a| send(a, WM_MOUSEMOVE, strip(a, "工作"))),
		check("临时展开", |a| only(a, "工作"), 2.0),
		act("从里面的空白处拖出选框，到了另一个卷起的分区上", |a| {
			let (from, to) = (empty(a, "工作"), strip(a, "映射"));
			pull(a, from, to)
		}),
		Step::Wait(LONG),
		check("那个不展开，自己也不收起", |a| a.banding() && only(a, "工作"), 0.0),
		act("松手", |a| let_go(a)),
		Step::Wait(0.2),
		act("鼠标移开", |a| leave(a)),
		check("都收着", closed, 2.0),
		Step::Wait(1.0),
		Step::Quit,
	]);
	steps
}
