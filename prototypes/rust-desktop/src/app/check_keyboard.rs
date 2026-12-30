//! 在隔离桌面和替身桌面上检查键盘、框选和点选。只动自己生成的测试文件夹。

use windows::Win32::UI::Input::KeyboardAndMouse::{GetActiveWindow, VK_APPS, VK_DOWN, VK_END, VK_ESCAPE, VK_HOME, VK_LEFT, VK_RETURN, VK_RIGHT};

use super::check::*;
use super::check_commands::number;
use super::check_fences::*;
use super::command::Change as Set;
use super::*;
use crate::hook::Seen;
use crate::keys::{Key, Toward};
use crate::settings::{FenceView, IconSizeMode};

/// 在 `root` 下准备好测试用的桌面和配置。
pub fn prepare_keyboard(root: &Path) -> Result<Takeover> {
	prepare_with(root, false, |settings| settings.fences[3].members.clear())
}

/// 接键盘的窗口收到一个按键。
pub(super) fn key(_: &App, code: u16) -> Result<()> {
	unsafe { PostMessageW(Some(focus::window()), WM_KEYDOWN, WPARAM(usize::from(code)), LPARAM(0)) }
}

/// 同 `key`，这个键一直按着没松。
fn again(code: u16) -> Result<()> {
	unsafe { PostMessageW(Some(focus::window()), WM_KEYDOWN, WPARAM(usize::from(code)), LPARAM(1 << 30)) }
}

/// 当作在这个窗口上按下了鼠标，系统来问要不要激活它。
pub(super) fn ask_to_activate(window: HWND) -> u64 {
	unsafe { SendMessageW(window, WM_MOUSEACTIVATE, Some(WPARAM(0)), Some(LPARAM((WM_LBUTTONDOWN as isize) << 16 | HTCLIENT as isize))) }.0 as u64
}

/// 当作钩子看到了这些，和真的一样从后台线程那边过来。
pub(super) fn see(app: &App, all: &[Seen]) -> Result<()> {
	let reporter = &app.watcher.as_ref().expect("接管时一定有").reporter;
	all.iter().for_each(|&seen| _ = reporter.send(Update::Seen(seen)));
	Ok(())
}

pub(super) fn hold(point: Point) {
	pointer::HELD.set(Some(point));
}

/// 分区里选中的，按显示的次序。
fn picked(app: &App, title: &str) -> Vec<usize> {
	fence(app, title).items().iter().enumerate().filter(|(_, i)| i.selected).map(|(i, _)| i).collect()
}

fn loose_selected(app: &App) -> usize {
	app.screens[0].loose.icons().iter().filter(|i| i.item.selected).count()
}

/// 散放图标占的整个范围。
fn spread(app: &App) -> Rect {
	app.screens[0].loose.icons().iter().map(|i| i.bounds).reduce(Rect::union).expect("有散放的图标")
}

/// 第几列左右两半的分界，从范围的左上角外面算起。
fn corner(app: &App) -> Point {
	let r = spread(app);
	Point { x: r.left - 6, y: r.top - 6 }
}

/// 框住的散放图标和画面对得上，至少有一个没框住。
fn banded(app: &App) -> bool {
	let (from, to) = (corner(app), pointer::HELD.get().unwrap_or_default());
	let inside = |r: Rect| r.left < to.x && r.top < to.y && r.right > from.x && r.bottom > from.y;
	let icons = app.screens[0].loose.icons();
	app.banding() && icons.iter().all(|i| i.item.selected == inside(i.bounds)) && loose_selected(app) > 0 && loose_selected(app) < icons.len()
}

/// 分区内容区右下角没有图标的地方，和左上角。离边缘远一点，不然是调整大小。
fn ends(app: &App, title: &str) -> (Point, Point) {
	let (s, f) = (&app.screens[0], index(app, title));
	let view = s.frame(f).view().offset(s.fences[f].whole().left, s.fences[f].whole().top);
	(Point { x: view.right - 12, y: view.bottom - 12 }, Point { x: view.left + 1, y: view.top + 1 })
}

/// 置顶的窗口正接着这一点上的鼠标。
fn covered_by_front(app: &App, point: Point) -> bool {
	unsafe { WindowFromPoint(POINT { x: point.x, y: point.y }) == app.screens[0].windows()[3] }
}

/// 最近弹出的菜单里有没有这样的命令。
fn offers(app: &App, wanted: fn(&Command) -> bool) -> bool {
	app.offered.back().is_some_and(|o| o.commands.iter().any(wanted))
}

fn single(app: &mut App, on: bool) -> Result<()> {
	let settings = &mut app.desk.as_mut().expect("检查接管时一定有").settings;
	(settings.fence_single_click_open, settings.desktop_single_click_open) = (on, on);
	Ok(())
}

pub fn keyboard() -> VecDeque<Step> {
	let check = Step::Check;
	let act = Step::Do;
	let mut steps = VecDeque::new();
	steps.extend(settled());
	steps.extend([
		check("钩子装好了", |a| a.hook.is_some(), 1.0),
		// 点了分区以后谁是前台。
		check("键盘还不归本程序", |_| !focus::held(), 0.0),
		act("点一下分区，系统来问要不要激活", |a| {
			NOTED.set(ask_to_activate(a.screens[0].input));
			Ok(())
		}),
		check("不激活和屏幕一样大的窗口，键盘归 1×1 的小窗口", |a| {
			let mut area = RECT::default();
			let _ = unsafe { GetWindowRect(focus::window(), &mut area) };
			NOTED.get() == u64::from(MA_NOACTIVATE) && focus::held() && unsafe { GetActiveWindow() } == focus::window() && rect(area) == Rect::new(a.screens[0].area.left, a.screens[0].area.top, 1, 1)
		}, 0.0),
		check("盖满屏幕的窗口都不能激活", |a| screen_fillers(a).is_empty(), 0.0),
		// 桌面空白处。
		act("选中一个散放图标，再点桌面空白处", |a| {
			click(a, At { screen: 0, home: Home::Desktop, index: 0 }, false)?;
			see(a, &[Seen::Pressed { right: false, at: blank(a), add: false, twice: false }, Seen::Released { right: false, at: blank(a), alt: false }])
		}),
		check("取消选中", |a| selected(a) == 0 && a.band.is_none(), 1.0),
		act("从左上角拖出选框", |a| {
			let r = spread(a);
			hold(Point { x: r.left + r.width() / 3, y: r.top + r.height() / 2 });
			see(a, &[Seen::Pressed { right: false, at: corner(a), add: false, twice: false }, Seen::Banding { right: false }])
		}),
		check("碰到的都选中，选框在画面上", |a| banded(a) && a.screens[0].marquee().is_some(), 1.0),
		act("选框缩小", |a| {
			NOTED.set(loose_selected(a) as u64);
			let r = spread(a);
			hold(Point { x: r.left + r.width() / 3, y: r.top + r.height() / 4 });
			Ok(())
		}),
		check("不再碰到的取消选中", |a| banded(a) && (loose_selected(a) as u64) < NOTED.get(), 1.0),
		act("松开", |a| {
			NOTED.set(loose_selected(a) as u64);
			see(a, &[Seen::Released { right: false, at: pointer::HELD.get().unwrap_or_default(), alt: false }])
		}),
		check("选框没了，选中的还在", |a| !a.banding() && a.screens[0].marquee().is_none() && loose_selected(a) as u64 == NOTED.get(), 1.0),
		act("按着 Ctrl 再框一处", |a| {
			let r = spread(a);
			hold(Point { x: r.right + 3, y: r.bottom + 3 });
			see(a, &[Seen::Pressed { right: false, at: Point { x: r.right + 9, y: r.bottom - 200 }, add: true, twice: false }, Seen::Banding { right: false }])
		}),
		check("还没碰到新的，原来的留着", |a| a.banding() && loose_selected(a) as u64 == NOTED.get(), 1.0),
		act("往左扩大", |a| {
			let r = spread(a);
			hold(Point { x: r.left + r.width() / 2, y: r.bottom + 3 });
			Ok(())
		}),
		check("新碰到的加进来", |a| loose_selected(a) as u64 > NOTED.get(), 1.0),
		act("松开", |a| see(a, &[Seen::Released { right: false, at: pointer::HELD.get().unwrap_or_default(), alt: false }])),
		act("按着右键框选", |a| {
			let r = spread(a);
			hold(Point { x: r.left + r.width() / 3, y: r.top + r.height() / 2 });
			see(a, &[Seen::Pressed { right: true, at: corner(a), add: false, twice: false }, Seen::Banding { right: true }])
		}),
		check("整个屏幕的鼠标都由本程序接住", |a| banded(a) && covered_by_front(a, blank(a)), 1.0),
		act("松开，窗口和钩子都看到了", |a| {
			NOTED.set(a.menus as u64);
			let at = pointer::HELD.get().unwrap_or_default();
			see(a, &[Seen::Released { right: true, at, alt: false }])?;
			// 正接着整个屏幕，和显示器一样大。
			unsafe { PostMessageW(Some(a.screens[0].windows()[3]), WM_RBUTTONUP, WPARAM(0), LPARAM((at.y as isize) << 16 | at.x as isize)) }
		}),
		check("只弹出一个框住的图标的菜单", |a| a.menus as u64 == NOTED.get() + 1 && loose_selected(a) > 1 && a.band.is_none(), 2.0),
		check("不再接住别处的鼠标", |a| !covered_by_front(a, blank(a)) && a.catching.is_none(), 2.0),
		act("关掉菜单", |a| {
			a.close_menus();
			Ok(())
		}),
		check("菜单关了", |a| a.popped.is_none(), 3.0),
		// 桌面上的按键。
		act("桌面在前台时按 Home", |a| see(a, &[Seen::Key(Key::Go(Toward::Home), Mods::default())])),
		check("选中第一列第一个散放图标", |a| {
			let first = a.screens[0].loose.icons().iter().min_by_key(|i| (i.cell.x, i.cell.y)).is_some_and(|i| i.item.selected);
			first && selected(a) == 1
		}, 1.0),
		act("按下", |a| see(a, &[Seen::Key(Key::Go(Toward::Down), Mods::default())])),
		check("往下走一个", |a| {
			let mut icons: Vec<_> = a.screens[0].loose.icons().iter().collect();
			icons.sort_by_key(|i| (i.cell.x, i.cell.y));
			icons[1].item.selected && selected(a) == 1
		}, 1.0),
		act("全选", |a| see(a, &[Seen::Key(Key::SelectAll, Mods::default())])),
		check("只选桌面上的", |a| loose_selected(a) == count_loose(a) && selected(a) == count_loose(a), 1.0),
		act("打字", |a| {
			let name = a.screens[0].loose.icons().iter().map(|i| i.item.name.clone()).find(|n| n.is_ascii()).unwrap_or_default();
			see(a, &[Seen::Letter(name.chars().next().unwrap_or('A').to_ascii_uppercase())])
		}),
		check("有对得上的就只选中它", |a| selected(a) == 1 || a.screens[0].loose.icons().iter().all(|i| !i.item.name.is_ascii()), 1.0),
		// 分区里的框选。
		act("从分区的右下角框到左上角", |a| {
			let (from, to) = ends(a, "工作");
			pull(a, from, to)
		}),
		check("分区里的都选中，别处的取消", |a| {
			let all = fence(a, "工作").items().len();
			a.banding() && picked(a, "工作").len() == all && selected(a) == all && a.screens[0].marquee().is_some()
		}, 1.0),
		act("拖到分区外面", |a| send(a, WM_MOUSEMOVE, Point { x: 1500, y: 900 })),
		check("选框停在分区里", |a| {
			let (s, f) = (&a.screens[0], index(a, "工作"));
			s.marquee().is_none_or(|r| s.fences[f].whole().encloses(r)) && loose_selected(a) == 0
		}, 1.0),
		act("松手", let_go_here),
		check("没有拖动分区，选框没了", |a| a.band.is_none() && a.screens[0].marquee().is_none() && still(a), 1.0),
		act("在分区里按住右键框两个", |a| {
			let at = |i| {
				let (screen, f, _) = a.locate(number(a, "工作"));
				a.cell(screen, f, i).offset(fence(a, "工作").whole().left, fence(a, "工作").whole().top)
			};
			let (one, two) = (at(0), at(1));
			let (from, _) = ends(a, "工作");
			send(a, WM_MOUSEMOVE, from)?;
			send(a, WM_RBUTTONDOWN, from)?;
			send(a, WM_MOUSEMOVE, Point { x: one.right.min(two.right) - 20, y: one.top + 20 })
		}),
		check("框住了几个", |a| a.banding() && picked(a, "工作").len() > 1, 1.0),
		act("松开", |a| send(a, WM_RBUTTONUP, pointer::HELD.get().unwrap_or_default())),
		check("弹出图标的菜单", |a| a.popped.is_some() && offers(a, |c| matches!(c, Command::MoveOut(..))) && !a.banding(), 2.0),
		act("关掉，再在空白处点右键", |a| {
			a.close_menus();
			let (from, _) = ends(a, "工作");
			send(a, WM_RBUTTONDOWN, from)?;
			send(a, WM_RBUTTONUP, from)
		}),
		check("取消选中，弹出分区的菜单", |a| selected(a) == 0 && offers(a, |c| matches!(c, Command::Rename(..))), 2.0),
		act("关掉菜单", |a| {
			a.close_menus();
			Ok(())
		}),
		check("菜单关了", |a| a.popped.is_none(), 3.0),
		// 分区里的按键和点选。
		act("点分区里第一个图标，按向右", |a| {
			click(a, At { screen: 0, home: Home::Fence(index(a, "工作")), index: 0 }, false)?;
			key(a, VK_RIGHT.0)
		}),
		check("选中第二个", |a| picked(a, "工作") == [1] && selected(a) == 1, 1.0),
		act("按住 Shift 往右走两次", |a| {
			a.held.shift = true;
			key(a, VK_RIGHT.0)?;
			key(a, VK_RIGHT.0)
		}),
		check("选中三个", |a| picked(a, "工作") == [1, 2, 3], 1.0),
		act("再往左走一次", |a| key(a, VK_LEFT.0)),
		check("少一个", |a| picked(a, "工作") == [1, 2], 1.0),
		act("松开 Shift，按 End", |a| {
			a.held.shift = false;
			key(a, VK_END.0)
		}),
		check("选中最后一个", |a| picked(a, "工作") == [fence(a, "工作").items().len() - 1], 1.0),
		act("按 Home 再按向下", |a| {
			key(a, VK_HOME.0)?;
			key(a, VK_DOWN.0)
		}),
		check("选中第二行第一个", |a| {
			let f = index(a, "工作");
			let columns = a.screens[0].frame(f).icon_columns();
			picked(a, "工作") == [columns]
		}, 1.0),
		act("按 Ctrl+A", |a| {
			a.held.control = true;
			key(a, 0x41)
		}),
		check("全选", |a| picked(a, "工作").len() == fence(a, "工作").items().len(), 1.0),
		act("按回车", |a| {
			a.held.control = false;
			NOTED.set(a.opened as u64);
			key(a, VK_RETURN.0)
		}),
		check("全部打开", |a| a.opened as u64 == NOTED.get() + fence(a, "工作").items().len() as u64, 1.0),
		act("按 Esc", |a| key(a, VK_ESCAPE.0)),
		check("取消选中", |a| selected(a) == 0, 1.0),
		act("点第一个，按住 Shift 点第四个", |a| {
			let at = |index| At { screen: 0, home: Home::Fence(self::index(a, "工作")), index };
			click(a, at(0), false)?;
			post_with(&a.screens[0], WM_LBUTTONDOWN, MK_SHIFT.0 as usize, center(a, at(3)))?;
			post(&a.screens[0], WM_LBUTTONUP, center(a, at(3)))
		}),
		check("中间的都选中", |a| picked(a, "工作") == [0, 1, 2, 3], 1.0),
		act("按住 Ctrl 点第二个", |a| click(a, At { screen: 0, home: Home::Fence(index(a, "工作")), index: 1 }, true)),
		check("只取消它", |a| picked(a, "工作") == [0, 2, 3], 1.0),
		act("点已经选中的第三个", |a| click(a, At { screen: 0, home: Home::Fence(index(a, "工作")), index: 2 }, false)),
		check("松开后只选它", |a| picked(a, "工作") == [2], 1.0),
		act("按菜单键", |a| {
			key(a, VK_APPS.0)
		}),
		check("弹出它的菜单", |a| a.popped.is_some() && offers(a, |c| matches!(c, Command::MoveOut(_, paths) if paths.len() == 1)), 2.0),
		act("关掉菜单", |a| {
			a.close_menus();
			Ok(())
		}),
		check("菜单关了", |a| a.popped.is_none(), 3.0),
		act("按住回车不放", |a| {
			NOTED.set(a.opened as u64);
			key(a, VK_RETURN.0)?;
			(0..3).try_for_each(|_| again(VK_RETURN.0))
		}),
		Step::Wait(0.2),
		check("只打开一次", |a| a.opened as u64 == NOTED.get() + 1, 0.0),
		act("又按了一次回车", |a| key(a, VK_RETURN.0)),
		check("再打开一次", |a| a.opened as u64 == NOTED.get() + 2, 1.0),
		// 滚动。
		act("图标放大到放不下，按 End", |a| {
			let one = number(a, "工作");
			a.run(Command::Set(one, Set::View(FenceView::Icons, Some(IconSizeMode::ExtraLarge))))?;
			key(a, VK_END.0)
		}),
		check("滚到最后一个", |a| {
			let f = index(a, "工作");
			let (s, all) = (&a.screens[0], fence(a, "工作").items().len());
			let cell = s.frame(f).cell(&s.fences[f].flow, s.fences[f].tab().scroll, all - 1);
			s.fences[f].tab().scroll > 0 && s.frame(f).view().encloses(cell) && picked(a, "工作") == [all - 1]
		}, 2.0),
		act("滚轮的消息到了接键盘的窗口", |a| {
			NOTED.set(fence(a, "工作").tab().scroll as u64);
			let at = middle(fence(a, "工作").visible());
			unsafe { PostMessageW(Some(focus::window()), WM_MOUSEWHEEL, WPARAM((WHEEL_DELTA as usize) << 16), LPARAM((at.y as isize) << 16 | at.x as isize)) }
		}),
		check("鼠标下面的分区往上滚了", |a| (fence(a, "工作").tab().scroll as u64) < NOTED.get(), 1.0),
		Step::Wait(0.3),
		act("把它滚到看不见，按菜单键", |a| {
			let f = index(a, "工作");
			a.screens[0].fences[f].tab_mut().scroll = 0;
			a.refresh(0, f, None);
			NOTED.set(a.menus as u64);
			key(a, VK_APPS.0)
		}),
		check("滚回来再弹出菜单", |a| a.popped.is_some() && a.menus as u64 > NOTED.get() && fence(a, "工作").tab().scroll > 0, 2.0),
		act("关掉菜单", |a| {
			a.close_menus();
			Ok(())
		}),
		check("菜单关了", |a| a.popped.is_none(), 3.0),
		act("从底下框选，中途滚到顶上", |a| {
			let (from, to) = ends(a, "工作");
			pull(a, from, shift(to, 20, 60))
		}),
		check("开始框选", App::banding, 1.0),
		act("滚到顶上", |a| {
			let (_, to) = ends(a, "工作");
			post_with(&a.screens[0], WM_MOUSEWHEEL, 2400 << 16, shift(to, 20, 60))
		}),
		check("起点跟着内容走，经过的都选中", |a| {
			let all = fence(a, "工作").items().len();
			fence(a, "工作").tab().scroll == 0 && picked(a, "工作").contains(&(all - 1)) && picked(a, "工作").len() > 1
		}, 3.0),
		act("松手，图标改回原来大小", |a| {
			let_go_here(a)?;
			let one = number(a, "工作");
			a.run(Command::Set(one, Set::View(FenceView::Icons, None)))
		}),
		check("停下来", |a| a.band.is_none() && fence(a, "工作").scrolling.is_none(), 2.0),
		// 单击打开。
		act("打开单击打开，点一个图标", |a| {
			single(a, true)?;
			NOTED.set(a.opened as u64);
			click(a, At { screen: 0, home: Home::Fence(index(a, "工作")), index: 0 }, false)
		}),
		check("打开了", |a| a.opened as u64 == NOTED.get() + 1, 1.0),
		act("双击，再按住 Ctrl 点", |a| {
			let at = At { screen: 0, home: Home::Fence(index(a, "工作")), index: 0 };
			send(a, WM_LBUTTONDBLCLK, center(a, at))?;
			click(a, at, true)?;
			click(a, At { index: 1, ..at }, true)
		}),
		check("没有再打开", |a| picked(a, "工作") == [1] && a.opened as u64 == NOTED.get() + 1, 1.0),
		act("改回双击打开，双击散放的图标", |a| {
			single(a, false)?;
			let point = center(a, At { screen: 0, home: Home::Desktop, index: 2 });
			press(a, point)?;
			send(a, WM_LBUTTONDBLCLK, point)?;
			send(a, WM_LBUTTONUP, point)
		}),
		check("打开了一次", |a| a.opened as u64 == NOTED.get() + 2 && loose_selected(a) == 1, 1.0),
		act("鼠标离开", |a| leave(a)),
		Step::Quiet(1.5, 2.0),
		Step::Quit,
	]);
	steps
}

fn let_go_here(app: &mut App) -> Result<()> {
	let_go(app)
}
