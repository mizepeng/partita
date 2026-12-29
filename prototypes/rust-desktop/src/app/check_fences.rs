//! 在隔离桌面和替身桌面上检查分区本身的操作：调整大小、避让、卷起、临时展开、自动隐藏等。只动自己生成的测试文件夹。

use windows::Win32::UI::WindowsAndMessaging::IsWindowVisible;

use super::check::*;
use super::*;
use crate::settings::RollEdge;

/// 在 `root` 下准备好测试用的桌面和配置。
pub fn prepare_fences(root: &Path) -> Result<Takeover> {
	prepare_with(root, false, |settings| {
		(settings.collapse_delay, settings.snap_gap) = (150, 10.0);
		settings.auto_hide_reveal_delay = 100;
		// 移出不存在的成员会打断后面的静止检查，那一项在接管的检查里做。
		settings.fences[3].members.clear();
	})
}

pub(super) fn index(app: &App, title: &str) -> usize {
	app.locate(tab(app, title).number).1
}

pub(super) fn send(app: &App, message: u32, point: Point) -> Result<()> {
	post(&app.screens[0], message, point)
}

pub(super) fn shift(point: Point, x: i32, y: i32) -> Point {
	Point { x: point.x + x, y: point.y + y }
}

/// 从 `from` 按下，挪到 `to`，不松手。
pub(super) fn pull(app: &App, from: Point, to: Point) -> Result<()> {
	send(app, WM_MOUSEMOVE, from)?;
	send(app, WM_LBUTTONDOWN, from)?;
	send(app, WM_MOUSEMOVE, to)
}

/// 松手的位置就是最近一次挪到的位置。
pub(super) fn let_go(app: &App) -> Result<()> {
	send(app, WM_LBUTTONUP, pointer::HELD.get().expect("刚拖过"))
}

pub(super) fn press(app: &App, point: Point) -> Result<()> {
	send(app, WM_MOUSEMOVE, point)?;
	send(app, WM_LBUTTONDOWN, point)?;
	send(app, WM_LBUTTONUP, point)
}

/// 鼠标离开分区，去了屏幕外面。
pub(super) fn leave(app: &App) -> Result<()> {
	pointer::HELD.set(Some(pointer::FAR));
	unsafe { PostMessageW(Some(app.screens[0].input), WM_MOUSELEAVE, WPARAM(0), LPARAM(0)) }
}

/// 右边那条能拖的边。
fn right_edge(app: &App, title: &str) -> Point {
	let r = fence(app, title).visible();
	Point { x: r.right - 2, y: (r.top + r.bottom) / 2 }
}

/// 标题栏上能拖的一点。
pub(super) fn title(app: &App, name: &str) -> Point {
	let (s, f) = (&app.screens[0], index(app, name));
	let (whole, frame) = (s.fences[f].whole(), s.frame(f));
	let bar = frame.bar_inner().offset(whole.left, whole.top);
	// 避开标签和按钮之间的分界，靠近起点。
	if frame.vertical() { Point { x: (bar.left + bar.right) / 2, y: bar.top + bar.height() / 4 } } else { Point { x: bar.left + bar.width() / 4, y: (bar.top + bar.bottom) / 2 } }
}

fn change(app: &mut App, edit: impl FnOnce(&mut crate::settings::AppSettings)) -> Result<()> {
	edit(&mut app.desk.as_mut().expect("检查接管时一定有").settings);
	app.restyle();
	Ok(())
}

pub(super) fn settings<'a>(app: &'a App, title: &str) -> &'a crate::settings::FenceSettings {
	let id = &tab(app, title).group.id;
	desk(app).settings.fence(id).expect("检查用的分区都在")
}

pub(super) fn still(app: &App) -> bool {
	app.drag.is_none() && app.screens[0].fences.iter().all(|f| f.slide.is_none() && f.roll.is_none())
}

/// 分区停下来以后互不重叠，都在工作区里。
pub(super) fn apart(app: &App) -> bool {
	let (bounds, work) = (app.fence_bounds(), app.screens[0].work);
	still(app) && bounds.iter().enumerate().all(|(i, r)| work.encloses(*r) && !bounds[..i].iter().any(|o| o.intersect(*r).is_some()))
}

fn topmost(app: &App) -> bool {
	unsafe { IsWindowVisible(app.screens[0].windows()[3]) }.as_bool()
}

/// 「工作」正好放得下整列、又比原来宽的一个宽度，和那时有几列。
fn wide_enough(app: &App) -> (i32, usize) {
	let (s, f) = (&app.screens[0], index(app, "工作"));
	let (widths, _) = s.frame(f).grid_sizes(&s.fences[f].flow, (s.work.width(), s.work.height()));
	widths.into_iter().zip(1..).find(|w| w.0 > 700).expect("工作区比这宽得多")
}

pub fn fences() -> VecDeque<Step> {
	let check = Step::Check;
	let act = Step::Do;
	let mut steps = VecDeque::new();
	steps.extend(settled());
	steps.extend([
		act("拖右边调整大小", |a| {
			// 离整列差一点，差得多了不吸。
			let width = wide_enough(a).0 + 9 - fence(a, "工作").bounds.width();
			let from = right_edge(a, "工作");
			pull(a, from, shift(from, width, 0))
		}),
		check("吸到整列，中央显示几列几行", |a| {
			let (width, columns) = wide_enough(a);
			fence(a, "工作").bounds.width() == width && fence(a, "工作").hint.is_some_and(|h| h.columns == Some((columns, true)))
		}, 1.0),
		act("拖到旁边的分区上面", |a| send(a, WM_MOUSEMOVE, Point { x: 2000, y: 400 })),
		check("停在旁边的分区前面，留着空隙", |a| fence(a, "工作").bounds.right == fence(a, "映射").bounds.left - a.screens[0].metrics.gap && a.screens[0].metrics.gap == 15, 1.0),
		act("拖回来松手", |a| {
			let y = right_edge(a, "工作").y;
			send(a, WM_MOUSEMOVE, Point { x: 662, y })?;
			let_go(a)
		}),
		check("提示消失，大小写进文件", |a| fence(a, "工作").hint.is_none() && saved(a).fences.iter().any(|f| f.title == "工作" && f.bounds() == fence(a, "工作").bounds && f.width < 720), 3.0),
		act("把一个分区拖到另一个上面", |a| {
			let from = title(a, "工作");
			pull(a, from, shift(from, 1500, 180))
		}),
		check("拖着时压在上面", |a| fence(a, "工作").bounds.intersect(fence(a, "映射").bounds).is_some(), 1.0),
		act("松手", |a| let_go(a)),
		check("滑到旁边的空位，互不重叠", |a| apart(a) && fence(a, "工作").bounds.left > 700, 2.0),
		act("拖出屏幕左边再松手", |a| {
			let from = title(a, "映射");
			pull(a, from, Point { x: 60, y: 1300 })?;
			let_go(a)
		}),
		check("收进工作区，标题栏换到左边", |a| {
			let left = fence(a, "映射").style().edge == RollEdge::Left && settings(a, "映射").roll_edge == RollEdge::Left;
			apart(a) && left && fence(a, "映射").bounds.left == a.screens[0].work.left
		}, 2.0),
		act("点卷起按钮", |a| {
			let point = button_center(&a.screens[0], index(a, "映射"), Button::Roll);
			press(a, point)
		}),
		check("收成左边的一条，展开的范围不变", |a| {
			let (f, m) = (fence(a, "映射"), &a.screens[0].metrics);
			still(a) && f.collapsed && f.visible().width() == m.title + 2 * m.border && f.bounds.width() == 640 && settings(a, "映射").rolled_up
		}, 2.0),
		act("鼠标移开再回来", |a| {
			leave(a)?;
			let point = middle(fence(a, "映射").visible());
			send(a, WM_MOUSEMOVE, point)
		}),
		check("临时展开，放进置顶的窗口", |a| {
			let f = fence(a, "映射");
			still(a) && !f.collapsed && f.lifted && topmost(a) && ours(a, middle(f.bounds))
		}, 2.0),
		check("配置里还是卷起的", |a| settings(a, "映射").rolled_up, 0.0),
		act("在临时展开的分区里点图标", |a| {
			let at = inside(a, "映射", &names(a, "映射")[0]);
			click(a, at, false)
		}),
		check("能选中", |a| selected(a) == 1, 0.5),
		act("鼠标移开", |a| leave(a)),
		check("过一会儿收起，回到桌面那一层，取消选中", |a| {
			let f = fence(a, "映射");
			still(a) && f.collapsed && !f.lifted && !topmost(a) && selected(a) == 0
		}, 2.0),
		check("收起以后那一条仍然能点，展开的范围还给桌面", |a| ours(a, middle(fence(a, "映射").visible())) && !ours(a, middle(fence(a, "映射").bounds)), 1.0),
		act("打开自动隐藏", |a| change(a, |s| s.auto_hide = true)),
		check("收起的分区藏起来，别的不变", |a| fence(a, "映射").away() && !fence(a, "工作").away() && ours(a, middle(fence(a, "映射").visible())), 1.0),
		act("鼠标碰到藏着的地方", |a| {
			let point = middle(fence(a, "映射").visible());
			send(a, WM_MOUSEMOVE, point)
		}),
		check("停一会儿才展开", |a| !fence(a, "映射").away() && !fence(a, "映射").collapsed && still(a), 2.0),
		act("鼠标移开", |a| leave(a)),
		check("又藏起来", |a| fence(a, "映射").away() && !topmost(a), 2.0),
		act("关掉自动隐藏，不显示标题栏", |a| {
			change(a, |s| {
				(s.auto_hide, s.show_title_bars) = (false, false);
			})
		}),
		check("内容铺满分区，收起的照样藏着", |a| {
			let s = &a.screens[0];
			let frame = s.frame(index(a, "工作"));
			frame.body().top == s.metrics.border && fence(a, "映射").away()
		}, 1.0),
		act("按住 Alt 从内容区拖动", |a| {
			a.held.alt = true;
			NOTED.set(fence(a, "工作").bounds.left as u64);
			let from = middle(fence(a, "工作").bounds);
			pull(a, from, shift(from, -400, 0))?;
			let_go(a)
		}),
		check("分区跟着走", |a| still(a) && fence(a, "工作").bounds.left < NOTED.get() as i32 - 300, 2.0),
		act("恢复标题栏，换成大图标", |a| {
			a.held.alt = false;
			change(a, |s| {
				s.show_title_bars = true;
				s.fences.iter_mut().find(|f| f.title == "工作").expect("在").icon_size = Some(crate::settings::IconSizeMode::Large);
			})
		}),
		check("图标按新的大小重新取到", |a| {
			let s = &a.screens[0];
			s.frame(index(a, "工作")).icon() == 96 && tab(a, "工作").group.items.iter().all(|i| i.icon.is_some()) && a.places().into_iter().all(|at| a.item(at).icon.is_some())
		}, 5.0),
		act("换成详细信息", |a| {
			change(a, |s| {
				s.fences.iter_mut().filter(|f| f.title == "映射").for_each(|f| f.view = crate::settings::FenceView::Details);
			})
		}),
		check("取到类型的名称和图标", |a| tab(a, "映射").group.items.iter().all(|i| !i.kind.is_empty() && i.icon.is_some() && i.modified.is_some()), 5.0),
	]);
	steps.extend([Step::Wait(1.0), Step::Quiet(0.5, 1.0), Step::Quit]);
	steps
}
