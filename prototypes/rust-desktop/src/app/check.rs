//! 在隔离桌面和替身桌面上检查接管：散放图标、桌面分区、拖放、写回和恢复。只动自己生成的测试文件夹。

use super::*;
use crate::desktop::check::StandIn;
use crate::desktop::host;
use crate::desktop::view;
use crate::settings::store::Store;
use crate::settings::{AppSettings, BackgroundEffect, FenceGroup, FenceSettings, SortField};
use crate::text::{fold, same};
use crate::transfer::Rehearsal;

thread_local! {
	static STAND_IN: RefCell<Option<StandIn>> = const { RefCell::new(None) };
	/// 换过的替身桌面还留着的检查用数字。
	pub(super) static NOTED: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}

/// 映射分区里的测试文件。
const PORTAL: [&str; 4] = ["映射甲.txt", "映射乙.bmp", "映射丙.txt", "映射丁.log"];

pub(super) fn failed(error: std::io::Error) -> Error {
	Error::new(HRESULT(0x8000_4005_u32 as i32), error.to_string())
}

/// 在 `root` 下生成假桌面、映射文件夹和配置，启动替身桌面。`free` 是关着自动排列。
pub fn prepare(root: &Path, free: bool) -> Result<Takeover> {
	prepare_with(root, free, |_| {})
}

/// 同上，分区都用液态玻璃。默认的亚克力由系统画，用不到清晰的壁纸，内存会少一大块。
pub fn prepare_glassy(root: &Path) -> Result<Takeover> {
	prepare_with(root, false, |settings| settings.set_effect(BackgroundEffect::LiquidGlass))
}

/// 同 [`prepare`]，`edit` 在保存之前改配置。
pub(super) fn prepare_with(root: &Path, free: bool, edit: impl FnOnce(&mut AppSettings)) -> Result<Takeover> {
	let folder = demo::create_desktop(root).map_err(failed)?;
	let portal = root.join("映射");
	std::fs::create_dir(&portal).map_err(failed)?;
	for name in PORTAL {
		std::fs::write(portal.join(name), name).map_err(failed)?;
	}
	let key = |name: &str| folder.join(name).to_string_lossy().into_owned();
	let base = |title: &str, x: i32, y: i32| FenceSettings { title: title.to_owned(), x, y, width: 640, height: 520, ..Default::default() };
	let names: Vec<String> = std::fs::read_dir(&folder).map_err(failed)?.flatten().map(|f| f.file_name().to_string_lossy().into_owned()).collect();
	let of = |kind: &str| names.iter().filter(|n| n.ends_with(kind)).map(|n| key(n)).collect::<Vec<_>>();
	// 第一个分区盖住最左边两列，散放图标要让开。
	let mut fences = vec![
		FenceSettings { members: of(".lnk"), ..base("工作", 20, 200) },
		FenceSettings { is_portal: true, folder_path: portal.to_string_lossy().into_owned(), ..base("映射", 1700, 200) },
		FenceSettings { members: of(".txt"), ..base("前一个", 1700, 900) },
		FenceSettings { members: vec![key("没有这个.txt")], ..base("后一个", 60, 60) },
	];
	fences[0].sort_descending = true;
	let groups = vec![FenceGroup { members: vec![fences[2].id.clone(), fences[3].id.clone()], active: fences[2].id.clone(), ..Default::default() }];
	let mut settings = AppSettings::default();
	(settings.fences, settings.groups) = (fences, groups);
	settings.language = crate::settings::LanguagePreference::Chinese;
	// 启动时的几样提示和补规则另外检查。
	(settings.category_rules_migrated, settings.elevated_notice_shown, settings.last_run_version) = (true, true, Some(crate::edition::Version::own().to_string()));
	edit(&mut settings);
	let data = root.join("数据");
	Store::new(&data).and_then(|store| store.save(&settings)).map_err(failed)?;
	let stand_in = StandIn::start(&folder, free).map_err(failed)?;
	let source = view::Source::StandIn(stand_in.bridge.clone());
	STAND_IN.set(Some(stand_in));
	Ok(Takeover { data, source, language: None })
}

/// 换一个新的替身桌面，和资源管理器重启一样。
pub(super) fn restart_desktop(app: &App) -> Result<()> {
	let folder = desk(app).folders[0].clone();
	let free = desk(app).snapshot.as_ref().is_some_and(|s| !s.auto_arrange);
	STAND_IN.set(None);
	STAND_IN.set(Some(StandIn::start(&folder, free).map_err(failed)?));
	Ok(())
}

/// 退出以后系统图标要马上恢复。返回是否恢复。
pub fn restored() -> bool {
	let start = now();
	while !host::find().is_some_and(|d| d.is_visible()) {
		if now() - start > 2.0 {
			log(format_args!("操作检查{}：退出以后没有恢复系统图标", script::verdict(false)));
			return false;
		}
		std::thread::sleep(Duration::from_millis(20));
	}
	log(format_args!("操作检查通过：退出以后恢复系统图标，{:.0} 毫秒", (now() - start) * 1000.0));
	// 助手恢复以后还会再确认一次，等它做完。
	std::thread::sleep(Duration::from_millis(200));
	STAND_IN.set(None);
	true
}

pub(super) fn desk(app: &App) -> &Desk {
	app.desk.as_ref().expect("检查接管时一定有")
}

pub(super) fn path(app: &App, name: &str) -> PathBuf {
	desk(app).folders[0].join(name)
}

/// 散放着的名称是 `name` 的图标。
pub(super) fn loose(app: &App, name: &str) -> Option<At> {
	let name = fold(name);
	let find = |s: &Screen| s.loose.icons().iter().position(|i| i.item.path.as_ref().is_some_and(|p| p.file_name().is_some_and(|n| fold(&n.to_string_lossy()) == name)));
	app.screens.iter().enumerate().find_map(|(screen, s)| find(s).map(|index| At { screen, home: Home::Desktop, index }))
}

pub(super) fn tab<'a>(app: &'a App, title: &str) -> &'a Tab {
	app.tabs().find(|t| t.group.title == title).expect("检查用的分区都在")
}

/// 分区里各项的文件名。
pub(super) fn names(app: &App, title: &str) -> Vec<String> {
	tab(app, title).group.items.iter().filter_map(|i| i.path.as_ref()?.file_name()).map(|n| n.to_string_lossy().into_owned()).collect()
}

pub(super) fn has(app: &App, title: &str, name: &str) -> bool {
	names(app, title).iter().any(|n| same(n, name))
}

pub(super) fn fence<'a>(app: &'a App, title: &str) -> &'a crate::screen::Fence {
	let (screen, fence, _) = app.locate(tab(app, title).number);
	&app.screens[screen].fences[fence]
}

/// 要求过的话，把一个分区现在的样子存成图片。
pub(super) fn sketch(app: &App, title: &str, name: &str) -> Result<()> {
	draw(app, title, name, false)
}

/// 和 [`sketch`] 一样，连背景一起画。
pub(super) fn portrait(app: &App, title: &str, name: &str) -> Result<()> {
	draw(app, title, name, true)
}

fn draw(app: &App, title: &str, name: &str, backed: bool) -> Result<()> {
	let Some(folder) = &app.sketches else {
		return Ok(());
	};
	let (screen, fence, _) = app.locate(tab(app, title).number);
	crate::snapshot::save(&app.gpu, &app.screens[screen].sketch(&app.gpu, &app.painter, fence, backed)?, &folder.join(name).with_extension("png"))
}

/// 存在文件里的配置。后台线程正在替换文件时会有一瞬间读不到，等一下再读。
pub(super) fn saved(app: &App) -> AppSettings {
	let store = Store::new(desk(app).store_folder()).expect("检查用的数据文件夹");
	let mut left = 50;
	loop {
		match store.peek() {
			Ok(settings) => return settings,
			Err(error) if left == 0 => panic!("读不到存下的配置：{error}"),
			Err(_) => left -= 1,
		}
		std::thread::sleep(Duration::from_millis(2));
	}
}

pub(super) fn middle(r: Rect) -> Point {
	Point { x: (r.left + r.right) / 2, y: (r.top + r.bottom) / 2 }
}

/// 图标图像正中的屏幕位置。
pub(super) fn center(app: &App, at: At) -> Point {
	let s = &app.screens[at.screen];
	match at.home {
		Home::Desktop => middle(s.loose.picture(at.index)),
		Home::Fence(fence) => middle(app.cell(at.screen, fence, at.index).offset(s.fences[fence].whole().left, s.fences[fence].whole().top)),
	}
}

/// 分区里名称是 `name` 的图标。
pub(super) fn inside(app: &App, title: &str, name: &str) -> At {
	let (screen, fence, _) = app.locate(tab(app, title).number);
	At { screen, home: Home::Fence(fence), index: names(app, title).iter().position(|n| same(n, name)).expect("检查用的图标在分区里") }
}

pub(super) fn click(app: &App, at: At, add: bool) -> Result<()> {
	let point = center(app, at);
	post_with(&app.screens[at.screen], WM_LBUTTONDOWN, if add { MK_CONTROL.0 as usize } else { 0 }, point)?;
	post(&app.screens[at.screen], WM_LBUTTONUP, point)
}

/// 从第一个图标开始拖，带上全部选中的，放到 `to`。
pub(super) fn carry(app: &mut App, items: &[At], to: Point) {
	app.select(None, false);
	items.iter().for_each(|&at| app.set_selected(at, true));
	let from = center(app, items[0]);
	let paths = app.gather(items[0]);
	app.begin_drag_out(items[0], &paths, from);
	app.next = Some(Next::Simulate(Rehearsal { paths, at: to, release: true, ..Default::default() }));
}

pub(super) fn selected(app: &App) -> usize {
	app.places().into_iter().filter(|&at| app.item(at).selected).count()
}

/// 散放图标全在屏幕里，没有被分区挡住，也没有两个叠在一起。
pub(super) fn clear(app: &App) -> bool {
	let blocked = app.fence_bounds();
	app.screens.iter().all(|s| {
		let icons: Vec<Rect> = (0..s.loose.icons().len()).map(|i| s.loose.picture(i)).collect();
		icons.iter().enumerate().all(|(i, r)| s.area.encloses(*r) && !blocked.iter().any(|b| b.intersect(*r).is_some()) && !icons[..i].iter().any(|o| o.intersect(*r).is_some()))
	})
}

fn all_icons(app: &App) -> bool {
	app.places().into_iter().all(|at| app.item(at).icon.is_some())
}

/// 这一点落在本程序的鼠标窗口上。
pub(super) fn ours(app: &App, point: Point) -> bool {
	let found = unsafe { WindowFromPoint(POINT { x: point.x, y: point.y }) };
	app.screens.iter().any(|s| s.owns(found))
}

/// 本程序显示着的窗口里，盖满了整个显示器、又能激活的。点一下就成了前台的全屏窗口，动态壁纸会停下来。
pub(super) fn screen_fillers(app: &App) -> Vec<HWND> {
	unsafe extern "system" fn each(window: HWND, into: LPARAM) -> BOOL {
		let into = unsafe { &mut *(into.0 as *mut Vec<HWND>) };
		if layers::process_of(window) == std::process::id() && unsafe { IsWindowVisible(window) }.as_bool() {
			into.push(window);
		}
		true.into()
	}
	let mut found: Vec<HWND> = Vec::new();
	let _ = unsafe { EnumWindows(Some(each), LPARAM(&raw mut found as isize)) };
	found.retain(|&w| {
		let mut area = RECT::default();
		let style = WINDOW_EX_STYLE(unsafe { GetWindowLongPtrW(w, GWL_EXSTYLE) } as u32);
		unsafe { GetWindowRect(w, &mut area) }.is_ok() && !style.contains(WS_EX_NOACTIVATE) && app.screens.iter().any(|s| rect(area).encloses(s.area))
	});
	found
}

/// 桌面空白处：最下面一行，离分区和图标都远。
pub(super) fn blank(app: &App) -> Point {
	let work = app.screens[0].work;
	Point { x: work.right - 400, y: work.bottom - 300 }
}

pub(super) fn count_loose(app: &App) -> usize {
	app.screens.iter().map(|s| s.loose.icons().len()).sum()
}

pub(super) fn list_visible() -> bool {
	host::find().is_some_and(|d| d.is_visible())
}

/// 第一个散放的文件，名称以 `kind` 结尾。
pub(super) fn first(app: &App, kind: &str) -> String {
	let mut found: Vec<String> = app.screens.iter().flat_map(|s| s.loose.icons()).filter_map(|i| i.item.path.as_ref()?.file_name()).map(|n| n.to_string_lossy().into_owned()).filter(|n| n.ends_with(kind)).collect();
	found.sort();
	found.first().cloned().unwrap_or_default()
}

pub(super) fn write(app: &App, name: &str) -> Result<()> {
	std::fs::write(path(app, name), "").map_err(failed)
}

/// 等到接管完、图标全部取到。
pub fn settled() -> Vec<Step> {
	vec![Step::Check("接管桌面，藏起系统图标", |_| !list_visible(), 12.0), Step::Check("图标全部取到", all_icons, 5.0)]
}

pub fn takeover(free: bool) -> VecDeque<Step> {
	let check = Step::Check;
	let act = Step::Do;
	let mut steps = VecDeque::new();
	steps.extend(settled());
	steps.extend([
		check("散放图标和分区里的加起来是全部图标", |a| count_loose(a) + names(a, "工作").len() + names(a, "前一个").len() == 36, 0.0),
		check("快捷方式在分区里，按名称倒着排", |a| names(a, "工作").len() == 8 && names(a, "工作").iter().all(|n| n.ends_with(".lnk")), 0.0),
		check("映射分区列出文件", |a| names(a, "映射").len() == PORTAL.len(), 3.0),
		check("标签组在一起，按当前标签的位置", |a| fence(a, "后一个").tabs.len() == 2 && fence(a, "后一个").bounds.left == 1700, 0.0),
	]);
	if !free {
		steps.push_back(check("散放图标让开分区，互不重叠", clear, 0.0));
	}
	steps.extend([
		check("图标上归本程序，空白处归桌面", |a| {
			let icons = &a.screens[0].loose;
			!icons.icons().is_empty() && (0..icons.icons().len()).filter(|&i| !a.fence_bounds().iter().any(|b| b.contains(middle(icons.picture(i))))).all(|i| ours(a, middle(icons.picture(i)))) && !ours(a, blank(a))
		}, 0.0),
		act("鼠标停在散放图标上", |a| {
			let at = loose(a, &first(a, "")).expect("有散放图标");
			post(&a.screens[at.screen], WM_MOUSEMOVE, center(a, at))
		}),
		check("散放图标显示悬停", |a| a.screens[0].loose.hover().is_some() && a.hovered_item().is_some_and(|at| at.home == Home::Desktop), 0.5),
		act("点散放图标", |a| click(a, loose(a, &first(a, "")).expect("有散放图标"), false)),
		check("选中了一个", |a| selected(a) == 1, 0.5),
		act("按住 Ctrl 点分区里的图标", |a| click(a, At { index: 1, ..inside(a, "工作", &names(a, "工作")[0]) }, true)),
		check("跨分区和桌面一起选中", |a| selected(a) == 2, 0.5),
		act("点分区里另一个图标", |a| click(a, inside(a, "工作", &names(a, "工作")[0]), false)),
		check("其余的取消选中", |a| selected(a) == 1 && a.item(inside(a, "工作", &names(a, "工作")[0])).selected, 0.5),
		act("记下重画过几块", |a| {
			NOTED.set(a.screens[0].loose.painted);
			Ok(())
		}),
		act("新建一个文件", |a| write(a, "新来的.txt")),
		check("新文件出现在桌面上", |a| loose(a, "新来的.txt").is_some_and(|at| a.item(at).icon.is_some()), 5.0),
	]);
	if free {
		steps.push_back(check("新文件没有被分区挡住", |a| {
			let at = loose(a, "新来的.txt").expect("刚看过");
			let picture = a.screens[at.screen].loose.picture(at.index);
			!a.fence_bounds().iter().any(|b| b.intersect(picture).is_some())
		}, 4.0));
	} else {
		steps.push_back(check("新文件出现后仍然让开分区", clear, 1.0));
	}
	steps.extend([
		act("把它拖进分区", |a| {
			let (at, to) = (loose(a, "新来的.txt").expect("有这个图标"), middle(fence(a, "工作").bounds));
			carry(a, &[at], to);
			Ok(())
		}),
		check("归入分区，桌面上不再有", |a| has(a, "工作", "新来的.txt") && loose(a, "新来的.txt").is_none() && path(a, "新来的.txt").exists(), 0.5),
		check("配置写进文件", |a| saved(a).fences.iter().any(|f| f.title == "工作" && f.members.iter().any(|m| m.ends_with("新来的.txt"))), 3.0),
		act("在桌面上改名", |a| std::fs::rename(path(a, "新来的.txt"), path(a, "改过名.txt")).map_err(failed)),
		check("改名以后留在分区里", |a| has(a, "工作", "改过名.txt") && !has(a, "工作", "新来的.txt") && loose(a, "改过名.txt").is_none(), 4.0),
		act("换到第一个图标前面", |a| {
			let at = inside(a, "工作", "改过名.txt");
			let to = inside(a, "工作", &names(a, "工作")[0]);
			// 图标的图像上归图标自己接收，要放在格子边上。
			let point = Point { x: a.icon_area(to).left + 4, y: center(a, to).y };
			carry(a, &[at], point);
			Ok(())
		}),
		check("排到第一个，改成自定义排序", |a| names(a, "工作")[0] == "改过名.txt" && a.settings_of(tab(a, "工作").number).is_some_and(|s| s.sort_by == SortField::Custom), 1.0),
		act("拖到桌面空白处", |a| {
			let (at, to) = (inside(a, "工作", "改过名.txt"), blank(a));
			carry(a, &[at], to);
			Ok(())
		}),
		check("回到桌面上", |a| !has(a, "工作", "改过名.txt") && loose(a, "改过名.txt").is_some(), 1.0),
		check("松手以后空白处还给桌面", |a| !ours(a, blank(a)), 1.0),
	]);
	if free {
		steps.extend([
			check("落在松手的格子上，写回资源管理器", |a| {
				let monitors = a.monitors();
				let d = desk(a);
				let (Some(at), Some(s)) = (loose(a, "改过名.txt"), &d.snapshot) else {
					return false;
				};
				let reported = s.find(&path(a, "改过名.txt").to_string_lossy()).map(|e| s.cell(&monitors, e.at));
				let icon = &a.screens[at.screen].loose.icons()[at.index];
				let near = |c: Point| (c.x + s.spacing.x / 2 - blank(a).x).abs() <= s.spacing.x && (c.y + s.spacing.y / 4 - blank(a).y).abs() <= s.spacing.y;
				near(icon.cell) && reported.is_some_and(near) && reported == Some(icon.cell)
			}, 5.0),
			act("再往左上挪两格", |a| {
				let spacing = desk(a).snapshot.as_ref().expect("已经接管").spacing;
				let at = loose(a, "改过名.txt").expect("在桌面上");
				let from = center(a, at);
				let cell = a.screens[at.screen].loose.icons()[at.index].cell;
				NOTED.set(((cell.x - 2 * spacing.x) as u64) << 32 | (cell.y - 2 * spacing.y) as u32 as u64);
				carry(a, &[at], Point { x: from.x - 2 * spacing.x, y: from.y - 2 * spacing.y });
				Ok(())
			}),
			check("挪了两格，资源管理器也这么报告", |a| {
				let monitors = a.monitors();
				let s = desk(a).snapshot.as_ref().expect("已经接管");
				let wanted = Point { x: (NOTED.get() >> 32) as i32, y: NOTED.get() as u32 as i32 };
				s.find(&path(a, "改过名.txt").to_string_lossy()).map(|e| s.cell(&monitors, e.at)).is_some_and(|c| (c.x - wanted.x).abs() < 8 && (c.y - wanted.y).abs() < 8)
			}, 5.0),
		]);
	} else {
		steps.push_back(check("回到桌面后仍然让开分区", clear, 2.0));
	}
	steps.extend([
		act("把映射分区的文件拖到桌面", |a| {
			let (at, to) = (inside(a, "映射", PORTAL[0]), blank(a));
			carry(a, &[at], to);
			Ok(())
		}),
		check("文件移动到桌面上", |a| loose(a, PORTAL[0]).is_some_and(|at| a.item(at).icon.is_some()) && path(a, PORTAL[0]).exists() && !has(a, "映射", PORTAL[0]), 10.0),
		act("把映射分区的文件拖进桌面分区", |a| {
			let (at, to) = (inside(a, "映射", PORTAL[1]), middle(fence(a, "工作").bounds));
			carry(a, &[at], to);
			Ok(())
		}),
		check("文件移动到桌面文件夹，直接出现在分区里", |a| has(a, "工作", PORTAL[1]) && loose(a, PORTAL[1]).is_none() && path(a, PORTAL[1]).exists(), 10.0),
		act("把桌面图标拖进映射分区", |a| {
			let (at, to) = (loose(a, PORTAL[0]).expect("刚移动过来"), middle(fence(a, "映射").bounds));
			carry(a, &[at], to);
			Ok(())
		}),
		check("文件移动进映射文件夹", |a| has(a, "映射", PORTAL[0]) && loose(a, PORTAL[0]).is_none() && !path(a, PORTAL[0]).exists(), 10.0),
		act("拖动分区", |a| {
			let r = fence(a, "工作").bounds;
			let from = Point { x: r.left + r.width() / 3, y: r.top + 20 };
			post(&a.screens[0], WM_LBUTTONDOWN, from)?;
			post(&a.screens[0], WM_LBUTTONUP, Point { x: from.x + 900, y: from.y + 300 })
		}),
		check("分区的新位置写进文件", |a| saved(a).fences.iter().any(|f| f.title == "工作" && f.x > 800 && f.bounds() == fence(a, "工作").bounds), 3.0),
	]);
	if !free {
		steps.push_back(check("分区挪走以后散放图标重新排开", clear, 1.0));
	}
	steps.extend([
		act("切换标签", |a| {
			let point = a.tab_center(tab(a, "后一个").number);
			post(&a.screens[0], WM_LBUTTONDOWN, point)?;
			post(&a.screens[0], WM_LBUTTONUP, point)
		}),
		check("当前标签写进文件", |a| saved(a).groups.first().is_some_and(|g| g.active == tab(a, "后一个").group.id), 3.0),
		check("不存在的成员过一阵子移出分区", |a| saved(a).fences.iter().any(|f| f.title == "后一个" && f.members.is_empty()), 15.0),
		act("结束桌面助手", |a| {
			let process = desk(a).process().expect("助手在运行");
			NOTED.set(desk(a).turns() as u64);
			unsafe { windows::Win32::System::Threading::TerminateProcess(process, 1) }
		}),
		check("助手重新启动，图标还在", |a| desk(a).turns() as u64 > NOTED.get() && desk(a).settled() && count_loose(a) > 5 && !list_visible(), 8.0),
		act("重启替身桌面", |a| restart_desktop(a)),
		check("重启以后重新藏起系统图标", |a| !list_visible() && desk(a).settled() && count_loose(a) > 5, 8.0),
		act("删掉自己建的文件", |a| {
			for name in ["改过名.txt", PORTAL[1]] {
				std::fs::remove_file(path(a, name)).map_err(failed)?;
			}
			Ok(())
		}),
		check("删掉以后图标消失", |a| loose(a, "改过名.txt").is_none() && !has(a, "工作", PORTAL[1]), 5.0),
		Step::Wait(1.0),
		Step::Quiet(0.5, 1.0),
		Step::Quit,
	]);
	steps
}
