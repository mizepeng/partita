//! 在隔离桌面和替身桌面上检查显示器组合、缩放比例变化和跨显示器拖动。显示器是假装的，只动自己生成的测试文件夹。

use windows::Win32::UI::WindowsAndMessaging::{IsWindow, SPI_SETDESKWALLPAPER, SPI_SETWORKAREA, SendMessageW, WM_DISPLAYCHANGE, WM_SETTINGCHANGE};

use super::check::*;
use super::check_fences::*;
use super::*;
use crate::desktop::layout::Monitor;
use crate::settings::BackgroundEffect;

thread_local! {
	/// 变化之前各个分区的范围，和当时的窗口。
	#[expect(clippy::type_complexity)]
	static BEFORE: std::cell::RefCell<(Vec<(String, Rect)>, Vec<HWND>)> = const { std::cell::RefCell::new((Vec::new(), Vec::new())) };
}

/// 每个分区的标题和展开的范围，按标题排。
fn places(app: &App) -> Vec<(String, Rect)> {
	let mut all: Vec<_> = app.screens.iter().flat_map(|s| &s.fences).map(|f| (f.tab().group.title.clone(), f.bounds)).collect();
	all.sort_by(|a, b| a.0.cmp(&b.0));
	all
}

fn note(app: &App) {
	BEFORE.set((places(app), app.screens.iter().flat_map(Screen::windows).collect()));
}

fn same_places(app: &App) -> bool {
	BEFORE.with_borrow(|b| b.0 == places(app))
}

fn before(title: &str) -> Rect {
	BEFORE.with_borrow(|b| b.0.iter().find(|p| p.0 == title).expect("记过").1)
}

/// 假装显示器变成了这样，像系统一样发通知。
pub(super) fn pretend(app: &mut App, monitors: Vec<Monitor>) -> Result<()> {
	note(app);
	app.pretend = Some(monitors);
	// 系统会给每个窗口都发，还会连着发好几种。
	for window in app.screens.iter().flat_map(Screen::windows) {
		unsafe {
			PostMessageW(Some(window), WM_DISPLAYCHANGE, WPARAM(32), LPARAM(0))?;
			// 这种消息只能直接送，不能排队。
			SendMessageW(window, WM_SETTINGCHANGE, Some(WPARAM(SPI_SETWORKAREA.0 as usize)), Some(LPARAM(0)));
		}
	}
	Ok(())
}

/// 原来的那一个显示器。
fn whole() -> Monitor {
	window::monitors().expect("刚启动时查得到").remove(0)
}

/// 左右两个显示器，各有各的缩放比例。
pub(super) fn two(left: f32, right: f32) -> Vec<Monitor> {
	let [a, b] = window::halves(&whole());
	vec![Monitor { scale: left, ..a }, Monitor { scale: right, ..b }]
}

/// 重新摆放完了：显示器对得上，分区都在自己显示器的工作区里、互不重叠，图标都取到了。
pub(super) fn arranged(app: &App) -> bool {
	let settled = app.displays_at.is_none() && app.pretend.as_ref().is_some_and(|p| *p == app.monitors());
	settled && app.drag.is_none() && app.screens.iter().all(|s| {
		let bounds: Vec<Rect> = s.fences.iter().map(|f| f.settled(&s.metrics)).collect();
		let icons = s.fences.iter().flat_map(|f| &f.tab().group.items).all(|i| i.icon.is_some()) && s.loose.icons().iter().all(|i| i.item.icon.is_some());
		icons && s.fences.iter().all(|f| f.slide.is_none()) && bounds.iter().enumerate().all(|(i, r)| s.work.encloses(*r) && !bounds[..i].iter().any(|o| o.intersect(*r).is_some()))
	})
}

pub(super) fn screen_of(app: &App, title: &str) -> usize {
	app.locate(tab(app, title).number).0
}

/// 不分在哪个显示器上，标题栏里能拖的一点。
fn handle(app: &App, name: &str) -> Point {
	let (screen, fence, _) = app.locate(tab(app, name).number);
	let s = &app.screens[screen];
	let (whole, bar) = (s.fences[fence].whole(), s.frame(fence).bar_inner());
	Point { x: whole.left + bar.left + bar.width() / 4, y: whole.top + (bar.top + bar.bottom) / 2 }
}

fn message(app: &App, screen: usize, message: u32, point: Point) -> Result<()> {
	post(&app.screens[screen], message, point)
}

/// 按住标题挪到 `to`，不松手。按下以后消息一直由原来那个窗口收。
pub(super) fn haul(app: &App, title: &str, to: Point) -> Result<()> {
	let (screen, from) = (screen_of(app, title), handle(app, title));
	message(app, screen, WM_MOUSEMOVE, from)?;
	message(app, screen, WM_LBUTTONDOWN, from)?;
	message(app, screen, WM_MOUSEMOVE, to)
}

pub(super) fn drop_here(app: &App) -> Result<()> {
	message(app, 0, WM_LBUTTONUP, pointer::HELD.get().expect("刚拖过"))
}

/// 大小是原来的几倍，取整差一两个像素不算。
fn scaled(from: Rect, to: Rect, ratio: f32) -> bool {
	let near = |a: i32, b: i32| (a as f32 * ratio - b as f32).abs() <= 2.0;
	near(from.width(), to.width()) && near(from.height(), to.height())
}

pub fn displays() -> VecDeque<Step> {
	let check = Step::Check;
	let act = Step::Do;
	let mut steps = VecDeque::new();
	steps.extend(settled());
	steps.extend([
		act("一个显示器变成左右两个", |a| pretend(a, two(1.5, 1.5))),
		check("分区按相对位置换算到对应的那个上，都在工作区里、互不重叠", |a| arranged(a) && a.screens.len() == 2 && a.screens[0].fences.len() == 3 && (before("映射").width() / 2 - fence(a, "映射").bounds.width()).abs() <= 1, 5.0),
		check("旧窗口关掉了，新窗口显示着，压在桌面上", |a| {
			let old = BEFORE.with_borrow(|b| b.1.clone());
			old.iter().all(|&w| !unsafe { IsWindow(Some(w)) }.as_bool()) && a.screens.iter().all(|s| [s.ground, s.canvas, s.input].iter().all(|&w| unsafe { IsWindowVisible(w) }.as_bool()))
		}, 1.0),
		check("两个显示器上，散放图标都在亚克力和分区下面", |a| super::check_layers::above_desktop(a, true), 2.0),
		act("拖一个分区到第二个显示器", |a| {
			haul(a, "映射", Point { x: 2600, y: 400 })?;
			drop_here(a)
		}),
		check("大小不变，留在那边", |a| arranged(a) && screen_of(a, "映射") == 1, 3.0),
		check("鼠标点得到第二个显示器上的分区", |a| {
			let s = &a.screens[1];
			let (point, input) = (middle(s.fences[0].visible()), s.input);
			let found = unsafe { WindowFromPoint(POINT { x: point.x, y: point.y }) };
			found == input && matches!(a.hit(input, point), Some((1, _)))
		}, 1.0),
		check("新的布局写进配置，原来的也留着", |a| {
			let s = saved(a);
			s.display_key.as_ref().is_some_and(|k| *k == crate::placement::display_key(&a.monitors().iter().map(|m| m.area).collect::<Vec<_>>())) && s.fences.iter().all(|f| !f.layout_by_display.0.is_empty())
		}, 3.0),
		act("撤掉第二个显示器", |a| {
			note(a);
			a.pretend = Some(vec![two(1.5, 1.5)[0]]);
			a.displays_changed();
			Ok(())
		}),
		check("那边的分区都回到剩下的这个上", |a| arranged(a) && a.screens.len() == 1 && places(a).len() == 3, 5.0),
		act("第二个显示器又接上", |a| {
			let kept = BEFORE.take();
			a.pretend = Some(two(1.5, 1.5));
			a.displays_changed();
			BEFORE.set(kept);
			Ok(())
		}),
		check("每个分区回到撤掉之前的地方", |a| arranged(a) && a.screens.len() == 2 && same_places(a), 5.0),
		act("变回原来的一个", |a| pretend(a, vec![whole()])),
		check("回到一开始的布局", |a| arranged(a) && a.screens.len() == 1 && fence(a, "映射").bounds == Rect::new(1700, 200, 640, 520), 5.0),
		act("缩放比例调到 200%", |a| pretend(a, vec![Monitor { scale: 2.0, ..whole() }])),
		check("系统的列表露出来重排，期间不画散放图标", |a| a.screens[0].metrics.scale == 2.0 && list_visible() && a.screens[0].loose.hidden(), 5.0),
		check("排好以后藏回去，散放图标又画出来", |a| !list_visible() && !desk(a).relaying && !a.screens[0].loose.hidden() && !a.screens[0].loose.icons().is_empty(), 8.0),
		check("分区跟着放大，图标按新的大小重取", |a| arranged(a) && scaled(before("映射"), fence(a, "映射").bounds, 2.0 / 1.5) && settings(a, "映射").layout_dpi == 192, 5.0),
		act("看一眼画面", |a| sketch(a, "映射", "放大到两倍")),
		act("缩放比例调回来", |a| {
			// 挪一下，回来时要还原的是调到 200% 之前的位置，不是现在的。
			let kept = BEFORE.take();
			a.pretend = Some(vec![whole()]);
			a.displays_changed();
			BEFORE.set(kept);
			Ok(())
		}),
		check("大小和位置都还原", |a| arranged(a) && same_places(a) && !desk(a).relaying && !a.screens[0].loose.hidden() && !a.screens[0].loose.icons().is_empty(), 10.0),
		act("只有工作区变了", |a| {
			let one = whole();
			pretend(a, vec![Monitor { work: Rect { top: 60, ..one.work }, ..one }])
		}),
		check("窗口不重建，分区不动", |a| arranged(a) && same_places(a) && a.screens[0].work.top == 60 && BEFORE.with_borrow(|b| b.1 == a.screens[0].windows()), 3.0),
		act("左边 150%，右边 100%", |a| pretend(a, two(1.5, 1.0))),
		check("各用各的缩放比例", |a| arranged(a) && a.screens[0].metrics.scale == 1.5 && a.screens[1].metrics.scale == 1.0, 10.0),
		act("把左边的分区拖到右边，不松手", |a| {
			note(a);
			haul(a, "工作", Point { x: 2100, y: 1500 })
		}),
		check("分区跟到右边，大小按两边的比例缩小，鼠标还抓着标题", |a| {
			let f = fence(a, "工作");
			screen_of(a, "工作") == 1 && scaled(before("工作"), f.bounds, 1.0 / 1.5) && f.visible().contains(Point { x: 2100, y: 1500 }) && a.screens[0].fences.iter().all(|f| f.tab().group.title != "工作")
		}, 2.0),
		act("拖回左边", |a| message(a, 0, WM_MOUSEMOVE, Point { x: 700, y: 1500 })),
		check("大小正好还原", |a| screen_of(a, "工作") == 0 && (fence(a, "工作").bounds.width(), fence(a, "工作").bounds.height()) == (before("工作").width(), before("工作").height()), 2.0),
		act("再拖到右边松手", |a| {
			message(a, 0, WM_MOUSEMOVE, Point { x: 2100, y: 1500 })?;
			drop_here(a)
		}),
		check("留在右边，不压别的分区，图标按那边的大小重取", |a| arranged(a) && screen_of(a, "工作") == 1, 5.0),
		check("位置和缩放比例写进配置", |a| {
			let saved = saved(a);
			let own = saved.fences.iter().find(|f| f.title == "工作").expect("还在");
			own.layout_dpi == 96 && own.bounds() == fence(a, "工作").bounds
		}, 3.0),
		act("看一眼画面", |a| sketch(a, "工作", "拖到一倍的显示器")),
		act("拖到另一个显示器的分区标题上", |a| {
			let left = a.screens[0].fences.first().map(|f| f.tab().group.title.clone());
			let to = handle(a, &left.expect("左边还有一个分区"));
			haul(a, "工作", to)?;
			drop_here(a)
		}),
		check("合并成标签页", |a| arranged(a) && fence(a, "工作").tabs.len() >= 2 && screen_of(a, "工作") == 0, 5.0),
		act("把一个分区挪到屏幕外面，再重置位置", |a| {
			let (screen, fence, _) = a.locate(tab(a, "映射").number);
			let bounds = a.screens[screen].fences[fence].bounds;
			a.screens[screen].place(&a.painter, fence, bounds.offset(9000, 300), None);
			NOTED.set(a.reset_positions()? as u64);
			Ok(())
		}),
		check("只拉回那一个", |a| arranged(a) && NOTED.get() == 1, 3.0),
		act("变回一个显示器", |a| pretend(a, vec![whole()])),
		check("全部收回来，图标一个不少", |a| arranged(a) && a.screens.len() == 1 && count_loose(a) + a.screens[0].fences.iter().flat_map(|f| &f.tabs).filter(|t| t.group.desktop).map(|t| t.group.items.len()).sum::<usize>() == 36, 10.0),
		// 默认背景是系统亚克力，不读壁纸。
		act("改用毛玻璃", |a| {
			a.desk.as_mut().expect("检查接管时一定有").settings.set_effect(BackgroundEffect::Blur);
			a.restyle();
			Ok(())
		}),
		check("垫上了模糊的壁纸", |a| a.screens[0].backed().is_some(), 3.0),
		act("系统通知换了壁纸", |a| {
			NOTED.set(a.screens[0].backed().expect("用着毛玻璃") as u64);
			let window = a.screens[0].canvas;
			unsafe { SendMessageW(window, WM_SETTINGCHANGE, Some(WPARAM(SPI_SETDESKWALLPAPER.0 as usize)), Some(LPARAM(0))) };
			Ok(())
		}),
		check("重新读了壁纸", |a| a.screens[0].backed().expect("用着毛玻璃") as u64 != NOTED.get(), 3.0),
		Step::Quiet(6.0, 2.0),
		Step::Quit,
	]);
	steps
}
