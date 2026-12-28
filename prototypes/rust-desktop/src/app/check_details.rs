//! 在隔离桌面和替身桌面上检查详细信息视图的表头和滚动条。只动自己生成的测试文件夹。

use super::check::*;
use super::check_fences::*;
use super::*;
use crate::settings::{FenceView, SortField};

/// 在 `root` 下准备好测试用的桌面和配置：一个文件多得要滚动的映射分区，用详细信息视图。
pub fn prepare_details(root: &Path) -> Result<Takeover> {
	let library = root.join("清单");
	let mut made = Ok(());
	let takeover = prepare_with(root, false, |settings| {
		settings.fences[3].members.clear();
		let portal = &mut settings.fences[1];
		(portal.title, portal.folder_path) = ("清单".to_owned(), library.to_string_lossy().into_owned());
		(portal.view, portal.x, portal.width, portal.height) = (FenceView::Details, 1500, 1100, 520);
		// 越靠后的越小，按大小排和按名称排正好相反。
		made = std::fs::create_dir(&library).and_then(|()| (0..40).try_for_each(|i| std::fs::write(library.join(format!("第 {i:02} 份.txt")), vec![b' '; 4096 - 100 * i])));
	})?;
	made.map_err(failed)?;
	Ok(takeover)
}

fn local(app: &App, area: Rect) -> Point {
	let whole = fence(app, "清单").whole();
	middle(area.offset(whole.left, whole.top))
}

/// 表头第几列中间，`divider` 是它左边的分隔线。
fn header(app: &App, column: usize, divider: bool) -> Point {
	let (s, f) = (&app.screens[0], fence(app, "清单"));
	let frame = s.frame(index(app, "清单"));
	let (area, (from, to)) = (frame.header().expect("是详细信息视图"), frame.columns(frame.row_width(f.flow.height))[column]);
	let x = area.left + if divider { from } else { (from + to) / 2 };
	local(app, Rect::new(x, area.top, 1, area.height()))
}

fn thumb(app: &App) -> Rect {
	let f = fence(app, "清单");
	app.screens[0].frame(index(app, "清单")).thumb(&f.flow, f.tab().scroll).expect("内容放不下")
}

fn sorted(app: &App, field: SortField, down: bool, first: &str) -> bool {
	let own = settings(app, "清单");
	(own.sort_by, own.sort_descending) == (field, down) && names(app, "清单").first().is_some_and(|n| n == first) && fence(app, "清单").style().sorted == details::column_of(field).map(|c| (c, down))
}

/// 修改日期没调过时有多宽，按字体量出来的。
fn automatic(app: &App) -> i32 {
	desk(app).theme.columns.expect("接管时都量过")[0] as i32
}

fn columns(app: &App) -> [i32; 3] {
	fence(app, "清单").style().columns.map(|w| w.round() as i32)
}

fn untouched(app: &App) -> bool {
	selected(app) == 0 && app.opened == 0 && app.grip.is_none() && fence(app, "清单").grabbed.is_none()
}

fn most(app: &App) -> i32 {
	app.screens[0].frame(index(app, "清单")).max_scroll(&fence(app, "清单").flow)
}

pub fn details() -> VecDeque<Step> {
	let check = Step::Check;
	let act = Step::Do;
	let mut steps = VecDeque::new();
	steps.extend(settled());
	steps.extend([
		check("列出全部文件", |a| names(a, "清单").len() == 40 && sorted(a, SortField::Name, false, "第 00 份.txt"), 5.0),
		check("鼠标不在时没有滚动条", |a| fence(a, "清单").bar_shown == 0.0, 0.0),
		act("鼠标移到表头上", |a| {
			let point = header(a, 3, false);
			send(a, WM_MOUSEMOVE, point)
		}),
		check("滚动条淡入，这一列有底色", |a| fence(a, "清单").bar_shown == 1.0 && fence(a, "清单").hover == Some(Spot::Column(3)), 1.0),
		act("点「大小」", |a| {
			sketch(a, "清单", "表头")?;
			press(a, header(a, 3, false))
		}),
		check("按大小从小到大排", |a| sorted(a, SortField::Size, false, "第 39 份.txt") && untouched(a), 1.0),
		act("再点一次", |a| press(a, header(a, 3, false))),
		check("反过来排", |a| sorted(a, SortField::Size, true, "第 00 份.txt"), 1.0),
		act("按住「名称」，挪到别处松开", |a| {
			let (from, to) = (header(a, 0, false), header(a, 2, false));
			pull(a, from, to)?;
			let_go(a)
		}),
		check("不算点击，次序不变", |a| sorted(a, SortField::Size, true, "第 00 份.txt") && untouched(a), 0.5),
		act("双击「名称」", |a| {
			let point = header(a, 0, false);
			press(a, point)?;
			send(a, WM_LBUTTONDBLCLK, point)?;
			send(a, WM_LBUTTONUP, point)
		}),
		check("两下都算，变成倒序", |a| sorted(a, SortField::Name, true, "第 39 份.txt"), 1.0),
		act("拖修改日期和类型之间的分隔线", |a| {
			let from = header(a, 2, true);
			pull(a, from, shift(from, 30, 0))
		}),
		check("左边变宽、右边变窄，合起来不变", |a| columns(a) == [automatic(a) + 20, 90, 80] && fence(a, "清单").grabbed == Some(Spot::Divider(2)), 1.0),
		act("松手", |a| {
			sketch(a, "清单", "拖分隔线")?;
			let_go(a)
		}),
		check("列宽写进配置，没碰过的还是自动", |a| {
			let own = saved(a).fences.into_iter().find(|f| f.title == "清单").expect("还在");
			(own.details_date_width, own.details_type_width, own.details_size_width) == (Some(f64::from(automatic(a) + 20)), Some(90.0), None) && untouched(a)
		}, 3.0),
		act("把名称和修改日期之间的分隔线一直往左拖", |a| {
			let from = header(a, 1, true);
			pull(a, from, shift(from, -900, 0))?;
			let_go(a)
		}),
		check("名称留够最窄的宽度，三列都还在", |a| {
			let s = &a.screens[0];
			let frame = s.frame(index(a, "清单"));
			let shown = frame.columns(frame.row_width(fence(a, "清单").flow.height));
			columns(a)[0] > 200 && shown.iter().all(|c| c.1 > c.0) && shown[0].1 - shown[0].0 <= (152.0 * s.metrics.scale) as i32
		}, 1.0),
		act("双击类型和大小之间的分隔线", |a| {
			let point = header(a, 3, true);
			send(a, WM_LBUTTONDBLCLK, point)?;
			send(a, WM_LBUTTONUP, point)
		}),
		check("两侧恢复自动宽度，别的不动", |a| {
			let own = settings(a, "清单");
			own.details_type_width.is_none() && own.details_size_width.is_none() && own.details_date_width.is_some() && columns(a)[1..] == [110, 80] && a.opened == 0
		}, 1.0),
		act("按住滚动条往下拖过头", |a| {
			let from = local(a, thumb(a));
			pull(a, from, shift(from, 40, 2000))
		}),
		check("滚到底，滑块变粗，鼠标在外面也不淡出", |a| fence(a, "清单").tab().scroll == most(a) && fence(a, "清单").grabbed == Some(Spot::Thumb) && fence(a, "清单").bar_shown == 1.0, 1.0),
		act("松手，再点滑块上面", |a| {
			sketch(a, "清单", "拖滚动条")?;
			let_go(a)?;
			let s = &a.screens[0];
			let f = fence(a, "清单");
			let track = s.frame(index(a, "清单")).track(&f.flow).expect("内容放不下");
			press(a, local(a, Rect { bottom: track.top + 6, ..track }))
		}),
		check("往上翻一页", |a| {
			let view = a.screens[0].frame(index(a, "清单")).view().height();
			fence(a, "清单").scrolling.is_none() && fence(a, "清单").tab().scroll == most(a) - view && untouched(a)
		}, 2.0),
		act("鼠标离开", |a| leave(a)),
		check("滚动条淡出", |a| fence(a, "清单").bar_shown == 0.0, 2.0),
		Step::Wait(1.5),
		Step::Quiet(0.5, 1.0),
		Step::Quit,
	]);
	steps
}
