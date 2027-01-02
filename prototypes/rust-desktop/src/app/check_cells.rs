//! 在隔离桌面和替身桌面上检查分区里的自由摆放。只动自己生成的测试文件夹。

use windows::Win32::UI::Input::KeyboardAndMouse::{VK_F2, VK_RETURN};

use super::check::*;
use super::check_commands::{choose, empty, number, write};
use super::check_drops::hover;
use super::check_fences::*;
use super::check_keyboard::key;
use super::check_operations::typed;
use super::*;
use crate::settings::{FenceSettings, FenceView, FreeCell, SortField};
use crate::transfer::Keys;

thread_local! {
	/// 挪之前各个图标在哪一格。
	static BEFORE: RefCell<Vec<(String, (i32, i32))>> = const { RefCell::new(Vec::new()) };
	/// 正看着的那个图标、它的文件和格子。
	static CHOSEN: RefCell<(String, PathBuf, (i32, i32))> = const { RefCell::new((String::new(), PathBuf::new(), (0, 0))) };
}

/// 记下分区里第 `index` 个图标，返回它的文件。
fn choose_item(app: &App, title: &str, index: usize) -> PathBuf {
	let (name, cell) = cells(app, title).swap_remove(index);
	let path = fence(app, title).items()[index].path.clone().expect("是文件");
	CHOSEN.set((name, path.clone(), cell));
	path
}

/// 记着 [`CHOSEN`] 在原来那一格。
fn recorded(app: &App, title: &str) -> bool {
	CHOSEN.with_borrow(|(name, path, cell)| settings(app, title).free_cells.iter().any(|c| (c.key == *name || Path::new(&c.key) == path) && (c.column, c.row) == *cell))
}

/// [`CHOSEN`] 不显示了。
fn gone(app: &App, title: &str) -> bool {
	CHOSEN.with_borrow(|c| !has(app, title, &c.0))
}

/// 除了显示着的，还记着几个图标的格子。
fn spare(app: &App, title: &str) -> usize {
	settings(app, title).free_cells.len() - names(app, title).len()
}

/// 分区里的第一个图标放到 [`CHOSEN`] 空出来的格子。
fn refill(app: &mut App, title: &str) -> Result<()> {
	note(app, title);
	let (at, to) = (inside(app, title, &names(app, title)[0]), corner(app, title, CHOSEN.with_borrow(|c| c.2)));
	carry(app, &[at], to);
	Ok(())
}

fn refilled(app: &App, title: &str) -> bool {
	let (moved, cell) = (BEFORE.with_borrow(|b| b[0].0.clone()), CHOSEN.with_borrow(|c| c.2));
	only(app, title, &[(&moved, cell)])
}

fn change(app: &mut App, title: &str, edit: impl FnOnce(&mut FenceSettings)) {
	let desk = app.desk.as_mut().expect("检查接管时一定有");
	edit(desk.settings.fences.iter_mut().find(|f| f.title == title).expect("检查用的分区都在"));
}

fn hide(path: &Path, hidden: bool) -> Result<()> {
	use windows::Win32::Storage::FileSystem::{FILE_ATTRIBUTE_HIDDEN, FILE_ATTRIBUTE_NORMAL, SetFileAttributesW};
	// SAFETY: 参数都是自己的。
	unsafe { SetFileAttributesW(&windows::core::HSTRING::from(path), if hidden { FILE_ATTRIBUTE_HIDDEN } else { FILE_ATTRIBUTE_NORMAL }) }
}

/// 每个图标现在在第几列第几行。
fn cells(app: &App, title: &str) -> Vec<(String, (i32, i32))> {
	let f = fence(app, title);
	let (width, height) = app.screens[0].frame(index(app, title)).free_cell(f.items().iter().map(|i| i.lines));
	names(app, title).into_iter().zip(f.flow.cells.iter().map(|c| (c.left / width, c.top / height))).collect()
}

fn columns(app: &App, title: &str) -> i32 {
	app.screens[0].frame(index(app, title)).icon_columns() as i32
}

/// 这一格的左上角，不在图标的图像上。
fn corner(app: &App, title: &str, (column, row): (i32, i32)) -> Point {
	let f = fence(app, title);
	let frame = app.screens[0].frame(index(app, title));
	let (width, height) = frame.free_cell(f.items().iter().map(|i| i.lines));
	let (whole, view) = (f.whole(), frame.view());
	Point { x: whole.left + view.left + column * width + 6, y: whole.top + view.top + row * height + 6 - f.tab().scroll }
}

fn note(app: &App, title: &str) {
	BEFORE.set(cells(app, title));
}

/// 除了 `moved` 都没有动，它们到了指定的格子。
fn only(app: &App, title: &str, moved: &[(&str, (i32, i32))]) -> bool {
	let now = cells(app, title);
	let still = |b: &(String, (i32, i32))| moved.iter().any(|m| m.0 == b.0) || now.contains(b);
	BEFORE.with_borrow(|b| b.iter().all(still)) && moved.iter().all(|&(name, cell)| now.iter().any(|(n, c)| n == name && *c == cell))
}

fn first(app: &App) -> String {
	names(app, "工作")[0].clone()
}

pub fn free_cells() -> VecDeque<Step> {
	let check = Step::Check;
	let act = Step::Do;
	let mut steps = VecDeque::new();
	steps.extend(settled());
	steps.extend([
		check("映射分区列出文件", |a| names(a, "映射").len() == 4, 3.0),
		act("换成详细信息", |a| {
			let point = empty(a, "工作");
			choose(a, point, "choose:详细信息")
		}),
		check("换了", |a| fence(a, "工作").style().view == FenceView::Details, 2.0),
		act("排序方式里选自由摆放", |a| {
			let point = empty(a, "工作");
			choose(a, point, "choose:自由摆放（可以留空格）")
		}),
		check("回到图标视图，从现在的样子开始", |a| {
			let (style, own) = (*fence(a, "工作").style(), settings(a, "工作"));
			let wide = columns(a, "工作");
			let packed = cells(a, "工作").iter().enumerate().all(|(i, c)| c.1 == (i as i32 % wide, i as i32 / wide));
			style.view == FenceView::Icons && style.free && own.free_layout && own.free_cells.is_empty() && packed
		}, 2.0),
		act("拖着第一个停在空格上", |a| {
			note(a, "工作");
			let at = inside(a, "工作", &first(a));
			let to = corner(a, "工作", (2, 2));
			carry(a, &[at], to);
			if let Some(Next::Simulate(r)) = &mut a.next {
				(r.release, r.hold) = (false, 0.0);
			}
			Ok(())
		}),
		act("松手", |a| {
			let at = inside(a, "工作", &first(a));
			let to = corner(a, "工作", (2, 2));
			carry(a, &[at], to);
			Ok(())
		}),
		check("到了那一格，别的不动，中间留着空", |a| {
			let moved = BEFORE.with_borrow(|b| b[0].0.clone());
			only(a, "工作", &[(&moved, (2, 2))])
		}, 1.0),
		check("写进配置，排序没有变", |a| saved(a).fences.iter().any(|f| f.title == "工作" && f.free_layout && f.free_cells.len() == names(a, "工作").len() && f.sort_by != SortField::Custom), 3.0),
		act("看一眼画面", |a| sketch(a, "工作", "自由摆放")),
		act("两个一起拖到有图标的格子上", |a| {
			note(a, "工作");
			let all = names(a, "工作");
			let items = [inside(a, "工作", &all[0]), inside(a, "工作", &all[1])];
			let to = corner(a, "工作", (2, 0));
			carry(a, &items, to);
			Ok(())
		}),
		check("往后找空格放，别的不动", |a| {
			let (all, now) = (names(a, "工作"), cells(a, "工作"));
			let mut used: Vec<_> = now.iter().map(|c| c.1).collect();
			used.sort_unstable();
			used.dedup();
			used.len() == all.len() && only(a, "工作", &[(&all[0], now[0].1), (&all[1], now[1].1)]) && now[1].1 != BEFORE.with_borrow(|b| b[1].1)
		}, 1.0),
		act("把桌面上的图标拖进空格", |a| {
			note(a, "工作");
			let at = At { screen: 0, home: Home::Desktop, index: 0 };
			NOTED.set(count_loose(a) as u64);
			let to = corner(a, "工作", (3, 2));
			carry(a, &[at], to);
			Ok(())
		}),
		check("放在松手的那一格，别的不动", |a| {
			let new = names(a, "工作").into_iter().find(|n| !BEFORE.with_borrow(|b| b.iter().any(|b| b.0 == *n)));
			count_loose(a) as u64 == NOTED.get() - 1 && new.is_some_and(|n| only(a, "工作", &[(&n, (3, 2))]))
		}, 2.0),
		// 删掉的文件让出格子（#46）。
		act("删掉一个图标的文件", |a| std::fs::remove_file(choose_item(a, "工作", 1)).map_err(failed)),
		check("它不见了，暂时还记着它的格子", |a| gone(a, "工作") && recorded(a, "工作"), 5.0),
		act("把另一个放到它空出来的格子", |a| refill(a, "工作")),
		check("放进去了，别的不动", |a| refilled(a, "工作"), 1.0),
		act("再删一个，另外塞一条以前的版本留下的记录", |a| {
			let path = choose_item(a, "工作", 1);
			let key = path.with_file_name("早就删了.txt").to_string_lossy().into_owned();
			change(a, "工作", |f| f.free_cells.push(FreeCell { key, column: 0, row: 7, ..Default::default() }));
			std::fs::remove_file(path).map_err(failed)
		}),
		check("以前留下的马上清掉，刚删的先留着", |a| gone(a, "工作") && recorded(a, "工作") && !settings(a, "工作").free_cells.iter().any(|c| c.key.ends_with("早就删了.txt")), 5.0),
		act("把一个文件设成隐藏", |a| hide(&choose_item(a, "工作", 2), true)),
		check("它不见了，记着它的格子", |a| gone(a, "工作") && recorded(a, "工作"), 5.0),
		check("过一阵删掉的都清掉，隐藏的留着", |a| recorded(a, "工作") && spare(a, "工作") == 1, 14.0),
		act("取消隐藏", |_| CHOSEN.with_borrow(|c| hide(&c.1, false))),
		check("回到原来的格子", |a| CHOSEN.with_borrow(|c| cells(a, "工作").contains(&(c.0.clone(), c.2))), 5.0),
		act("去掉空格", |a| {
			let point = empty(a, "工作");
			choose(a, point, "choose:去掉空格，重新排紧")
		}),
		check("排紧了，记录清空", |a| {
			let wide = columns(a, "工作");
			settings(a, "工作").free_cells.is_empty() && cells(a, "工作").iter().enumerate().all(|(i, c)| c.1 == (i as i32 % wide, i as i32 / wide))
		}, 2.0),
		// 映射分区只记文件名。
		act("映射分区也用自由摆放", |a| {
			let point = empty(a, "映射");
			choose(a, point, "choose:自由摆放（可以留空格）")
		}),
		check("换了", |a| fence(a, "映射").style().free, 2.0),
		act("拖一个到第三行", |a| {
			note(a, "映射");
			let at = inside(a, "映射", "映射乙.bmp");
			let to = corner(a, "映射", (1, 2));
			carry(a, &[at], to);
			Ok(())
		}),
		check("到了那一格", |a| only(a, "映射", &[("映射乙.bmp", (1, 2))]) && settings(a, "映射").free_cells.iter().any(|c| c.key == "映射乙.bmp"), 1.0),
		act("对它按 F2", |a| {
			let at = inside(a, "映射", "映射乙.bmp");
			a.focus = Some(number(a, "映射"));
			a.select(Some(at), false);
			key(a, VK_F2.0)
		}),
		check("输入框开了", |a| a.field.is_some(), 1.0),
		act("写新名称，按回车", |a| {
			let text = typed(a, inside(a, "映射", "映射乙.bmp"), "映射乙二");
			write(a, &text, VK_RETURN.0)
		}),
		check("改名以后还在那一格", |a| cells(a, "映射").contains(&("映射乙二.bmp".to_owned(), (1, 2))), 3.0),
		act("从别处拖一个文件到空格", |a| {
			let from = desk(a).store_folder().join("外面来的.txt");
			std::fs::write(&from, "外").map_err(failed)?;
			note(a, "映射");
			let to = corner(a, "映射", (3, 1));
			hover(a, vec![from], to, Keys { control: true, ..Default::default() }, true);
			Ok(())
		}),
		check("放在松手的那一格", |a| only(a, "映射", &[("外面来的.txt", (3, 1))]), 4.0),
		act("删掉它", |a| {
			let index = names(a, "映射").iter().position(|n| n == "外面来的.txt").expect("刚放进来");
			std::fs::remove_file(choose_item(a, "映射", index)).map_err(failed)
		}),
		check("它不见了，记着它的格子", |a| gone(a, "映射") && recorded(a, "映射"), 5.0),
		act("把另一个放到它空出来的格子", |a| refill(a, "映射")),
		check("放进去了，旧记录清掉", |a| refilled(a, "映射") && spare(a, "映射") == 0, 3.0),
		act("把一个文件设成隐藏", |a| hide(&choose_item(a, "映射", 1), true)),
		check("它不见了，记着它的格子", |a| gone(a, "映射") && recorded(a, "映射"), 5.0),
		act("把另一个放到它的格子", |a| refill(a, "映射")),
		check("放进去了", |a| refilled(a, "映射"), 1.0),
		Step::Wait(1.0),
		check("文件还在，记录也留着", |a| recorded(a, "映射") && spare(a, "映射") == 1, 0.0),
		act("取消隐藏", |_| CHOSEN.with_borrow(|c| hide(&c.1, false))),
		check("它回来了，放在别的格子，不挤走现在那个", |a| !gone(a, "映射") && refilled(a, "映射"), 5.0),
		act("改回按名称排", |a| {
			let point = empty(a, "映射");
			choose(a, point, "choose:名称")
		}),
		check("不再自由摆放", |a| !fence(a, "映射").style().free && !settings(a, "映射").free_layout && number(a, "映射") > 0, 2.0),
		Step::Wait(1.2),
		Step::Quit,
	]);
	steps
}
