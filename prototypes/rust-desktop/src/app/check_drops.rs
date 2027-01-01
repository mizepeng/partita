//! 在隔离桌面和替身桌面上检查拖到图标上、建快捷方式、停在标签上切换和拖动的预览图。只动自己生成的测试文件夹。
//!
//! 图标愿不愿意接收是真的去问，松手时不真的交给它，见 [`crate::forward`]。

use super::check::*;
use super::check_commands::number;
use super::check_fences::*;
use super::*;
use crate::settings::SortField;
use crate::transfer::{Keys, Rehearsal, SHOWN, described, forwarding};

/// 停这么久再松手。子进程第一次启动要一点时间。
const HOLD: f64 = 0.8;

/// `DROPIMAGE_NOIMAGE`：不画放置说明的图标。
const NO_IMAGE: Option<i32> = Some(8);

const ALT: Keys = Keys { control: false, shift: false, alt: true };

/// 映射的文件夹里的一个文件。
pub(super) fn mapped(app: &App, name: &str) -> PathBuf {
	Path::new(&settings(app, "映射").folder_path).join(name)
}

/// 桌面上散放着的第一个文件夹。
fn folder(app: &App) -> At {
	let index = app.screens[0].loose.icons().iter().position(|i| i.item.folder).expect("有散放的文件夹");
	At { screen: 0, home: Home::Desktop, index }
}

/// 散放图标的名称正中。
fn label(app: &App, at: At) -> Point {
	middle(app.name_text(at))
}

/// 当作从别的程序拖来，停在 `at`。
pub(super) fn hover(app: &mut App, paths: Vec<PathBuf>, at: Point, keys: Keys, release: bool) {
	app.next = Some(Next::Simulate(Rehearsal { paths, at, keys, hold: HOLD, release, leave: false }));
}

/// 从本程序拖起这个图标，停在 `to`。
fn lift(app: &mut App, from: At, to: Point, release: bool) {
	app.select(Some(from), false);
	let paths = app.gather(from);
	let start = center(app, from);
	app.begin_drag_out(from, &paths, start);
	hover(app, paths, to, Keys::default(), release);
}

/// 正标着会交给哪个图标，返回它的文件名。
fn aimed(app: &App) -> Vec<String> {
	let marked = app.places().into_iter().map(|at| app.item(at)).filter(|i| i.aimed);
	marked.filter_map(|i| i.path.as_ref()?.file_name()).map(|n| n.to_string_lossy().into_owned()).collect()
}

fn file(app: &App, at: At) -> String {
	app.item(at).path.as_ref().and_then(|p| p.file_name()).map_or(String::new(), |n| n.to_string_lossy().into_owned())
}

fn shortcuts(app: &App, title: &str) -> usize {
	names(app, title).iter().filter(|n| n.starts_with("映射乙")).count()
}

/// 预览图的大小、四角透明、有没有蓝色的数量。要求过的话存成图片。
fn previews(app: &mut App, at: At, count: usize, name: &str) -> Result<bool> {
	let preview = app.preview(at, count, center(app, at))?;
	if let Some(folder) = &app.sketches {
		let mut shown = preview.pixels.clone();
		// 放在深色底上看。
		for p in shown.as_chunks_mut::<4>().0 {
			let rest = 255 - u32::from(p[3]);
			p.iter_mut().zip([0x48u32, 0x34, 0x28, 0xFF]).for_each(|(c, back)| *c = (u32::from(*c) + back * rest / 255).min(255) as u8);
		}
		crate::snapshot::encode(&shown, preview.width as u32, preview.height as u32, &folder.join(name).with_extension("png"))?;
	}
	let pixels = preview.pixels.as_chunks::<4>().0;
	let blue = pixels.iter().filter(|p| **p == [212, 120, 0, 255]).count();
	let (width, height) = (preview.width as usize, preview.height as usize);
	let drawn = pixels.iter().filter(|p| p[3] > 0).count();
	Ok(pixels.len() == width * height && pixels[(height - 1) * width][3] == 0 && drawn > 500 && (blue > 100) == (count > 1) && (0..=preview.width).contains(&preview.grip.x) && (0..=preview.height).contains(&preview.grip.y))
}

/// 分区只亮着边，没有别的标记。为真时放得进去，见 [`Highlight::Edge`]。
pub fn edge(app: &App) -> Option<bool> {
	match app.target {
		Some(drop::Target { highlight: Some(Highlight::Edge(accepted)), marker: None, .. }) => Some(accepted),
		_ => None,
	}
}

pub fn drops() -> VecDeque<Step> {
	let check = Step::Check;
	let act = Step::Do;
	let mut steps = VecDeque::new();
	steps.extend(settled());
	steps.extend([
		check("映射分区列出文件", |a| names(a, "映射").len() == 4, 3.0),
		check("平时没有转达的子进程", |_| !forwarding(), 0.0),
		// 散放的图标。
		act("从别的程序拖一个文件停在散放的文件夹上", |a| {
			let (paths, to) = (vec![mapped(a, "映射甲.txt")], center(a, folder(a)));
			hover(a, paths, to, Keys::default(), false);
			Ok(())
		}),
		check("文件夹说可以移动进去，标出它", |a| SHOWN.get().0 == 2 && aimed(a) == [file(a, folder(a))] && a.target.is_none() && forwarding(), 0.0),
		act("停在它的名称上，按住 Ctrl", |a| {
			let (paths, to) = (vec![mapped(a, "映射甲.txt")], label(a, folder(a)));
			hover(a, paths, to, Keys { control: true, ..Default::default() }, false);
			Ok(())
		}),
		check("名称上也算，这时是复制", |a| SHOWN.get().0 == 1 && aimed(a) == [file(a, folder(a))], 0.0),
		act("松手", |a| {
			let (paths, to) = (vec![mapped(a, "映射甲.txt")], center(a, folder(a)));
			hover(a, paths, to, Keys::default(), true);
			Ok(())
		}),
		check("它做了什么原样告诉来源，不再标着", |a| SHOWN.get() == (2, 2) && aimed(a).is_empty() && a.operating.is_empty(), 0.0),
		act("停在散放的文本文件上", |a| {
			let index = a.screens[0].loose.icons().iter().position(|i| !i.item.folder).expect("有散放的文件");
			let to = center(a, At { screen: 0, home: Home::Desktop, index });
			let paths = vec![mapped(a, "映射甲.txt")];
			hover(a, paths, to, Keys::default(), true);
			Ok(())
		}),
		check("它不接收，什么也不做", |a| SHOWN.get() == (0, 0) && aimed(a).is_empty() && mapped(a, "映射甲.txt").exists(), 0.0),
		// 本程序拖起来的。
		act("拖起一个散放的图标，停在文件夹的名称上", |a| {
			let index = a.screens[0].loose.icons().iter().position(|i| !i.item.folder).expect("有散放的文件");
			let to = label(a, folder(a));
			lift(a, At { screen: 0, home: Home::Desktop, index }, to, false);
			Ok(())
		}),
		check("是挪图标，不交给文件夹，也不画移动的箭头", |a| SHOWN.get().0 == 2 && aimed(a).is_empty() && described() == NO_IMAGE, 0.0),
		act("停在文件夹的图像上", |a| {
			let index = a.screens[0].loose.icons().iter().position(|i| !i.item.folder).expect("有散放的文件");
			let to = center(a, folder(a));
			lift(a, At { screen: 0, home: Home::Desktop, index }, to, false);
			Ok(())
		}),
		check("交给文件夹，说明由它写", |a| SHOWN.get().0 == 2 && aimed(a) == [file(a, folder(a))] && described().is_none(), 0.0),
		act("拖起文件夹停在它自己上面", |a| {
			let (from, to) = (folder(a), center(a, folder(a)));
			lift(a, from, to, false);
			Ok(())
		}),
		check("自己不算", |a| aimed(a).is_empty(), 0.0),
		// 分区里的。
		act("映射的文件夹里放一个文件夹", |a| std::fs::create_dir(mapped(a, "资料")).map_err(failed)),
		check("出现在分区里", |a| has(a, "映射", "资料"), 4.0),
		act("拖起分区里的文件停在它的图像上", |a| {
			let (from, to) = (inside(a, "映射", "映射甲.txt"), center(a, inside(a, "映射", "资料")));
			lift(a, from, to, false);
			Ok(())
		}),
		check("交给它，不画插入标记，分区的边亮着", |a| SHOWN.get().0 == 2 && aimed(a) == ["资料"] && edge(a) == Some(true), 0.0),
		act("存成图片", |a| sketch(a, "映射", "drops-aimed")),
		act("停在它的名称上", |a| {
			let (from, to) = (inside(a, "映射", "映射甲.txt"), a.name_text(inside(a, "映射", "资料")));
			lift(a, from, middle(to), false);
			Ok(())
		}),
		check("是在分区里换位置，边也亮着", |a| aimed(a).is_empty() && a.target.is_some_and(|t| t.marker.is_some() && t.highlight == Some(Highlight::Edge(true))) && described() == NO_IMAGE, 0.0),
		act("换成列表，停在这一行图标的左边", |a| {
			let number = number(a, "映射");
			a.run(Command::Set(number, super::command::Change::View(crate::settings::FenceView::List, None)))?;
			let at = inside(a, "映射", "资料");
			let (cell, name) = (a.icon_area(at), a.name_text(at));
			let from = inside(a, "映射", "映射甲.txt");
			lift(a, from, Point { x: (cell.left + name.left) / 2, y: cell.top + 2 }, false);
			Ok(())
		}),
		check("名称左边整行高度都算图标", |a| aimed(a) == ["资料"], 0.0),
		act("换回图标视图", |a| {
			let number = number(a, "映射");
			a.run(Command::Set(number, super::command::Change::View(crate::settings::FenceView::Icons, None)))
		}),
		act("把文件拖到快捷方式的图像上松手", |a| {
			let first = names(a, "工作")[0].clone();
			let (paths, to) = (vec![mapped(a, "映射甲.txt")], center(a, inside(a, "工作", &first)));
			hover(a, paths, to, Keys::default(), true);
			Ok(())
		}),
		check("交给程序打开，文件不动", |a| SHOWN.get().0 != 0 && SHOWN.get().1 == SHOWN.get().0 && mapped(a, "映射甲.txt").exists() && a.operating.is_empty() && !has(a, "工作", "映射甲.txt"), 0.0),
		// 快捷方式。
		act("按住 Alt 拖进桌面分区", |a| {
			let (paths, r) = (vec![mapped(a, "映射乙.bmp")], fence(a, "工作").bounds);
			hover(a, paths, Point { x: r.right - 14, y: r.bottom - 14 }, ALT, true);
			Ok(())
		}),
		check("显示建快捷方式，返回时已经建好", |a| SHOWN.get() == (4, 4) && a.operating.is_empty() && mapped(a, "映射乙.bmp").exists(), 0.0),
		check("快捷方式直接出现在分区里", |a| shortcuts(a, "工作") == 1 && !a.screens[0].loose.icons().iter().any(|i| i.item.name.starts_with("映射乙")), 5.0),
		act("再来一次", |a| {
			let (paths, r) = (vec![mapped(a, "映射乙.bmp")], fence(a, "工作").bounds);
			hover(a, paths, Point { x: r.right - 14, y: r.bottom - 14 }, ALT, true);
			Ok(())
		}),
		check("重名时另取名称", |a| shortcuts(a, "工作") == 2, 5.0),
		// 临时文件夹里的文件返回之前就要移完，测试文件夹正好在里面。
		act("拖进自定义排序的映射分区", |a| {
			let number = number(a, "映射");
			a.run(Command::Set(number, super::command::Change::Sort(SortField::Custom, false)))?;
			super::check::write(a, "压缩包里的.txt")?;
			let (paths, first) = (vec![path(a, "压缩包里的.txt")], a.name_text(nth(a, "映射", 1)));
			hover(a, paths, Point { x: first.left + 2, y: middle(first).y }, Keys::default(), true);
			Ok(())
		}),
		check("松手返回时已经移完", |a| SHOWN.get() == (2, 0) && a.operating.is_empty() && mapped(a, "压缩包里的.txt").exists() && !path(a, "压缩包里的.txt").exists(), 0.0),
		check("排在松手的位置", |a| names(a, "映射").get(1).is_some_and(|n| n == "压缩包里的.txt"), 4.0),
		// 拖到边缘时滚动。
		act("映射的文件夹里多放一些文件", |a| (0..60).try_for_each(|i| std::fs::write(mapped(a, &format!("多{i:02}.txt")), "")).map_err(failed)),
		check("一屏放不下", |a| names(a, "映射").len() > 60 && fence(a, "映射").tab().scroll == 0, 5.0),
		act("自定义排序时拖到下边缘", |a| brink(a, 1.0)),
		check("往下滚", |a| fence(a, "映射").tab().scroll > 0 && a.target.is_some_and(|t| t.marker.is_some()), 0.0),
		act("改成按名称排，拖到下边缘", |a| {
			let number = number(a, "映射");
			a.run(Command::Set(number, super::command::Change::Sort(SortField::Name, false)))?;
			let (screen, fence, _) = a.locate(number);
			a.screens[screen].fences[fence].tab_mut().scroll = 0;
			brink(a, 1.0)
		}),
		check("插到哪里都一样，不滚", |a| fence(a, "映射").tab().scroll == 0 && a.target.is_some_and(|t| t.marker.is_none() && t.highlight.is_some()), 0.0),
		// 标签。
		act("停在另一个标签上", |a| {
			let (paths, to) = (vec![mapped(a, "映射甲.txt")], a.tab_center(number(a, "后一个")));
			NOTED.set(fence(a, "后一个").active as u64);
			hover(a, paths, to, Keys::default(), false);
			Ok(())
		}),
		check("过一会儿切到那个标签", |a| fence(a, "后一个").active as u64 != NOTED.get() && fence(a, "后一个").tab().group.title == "后一个", 0.0),
		// 预览图。
		act("画出拖动的预览图", |a| {
			let (loose, fenced) = (folder(a), inside(a, "映射", "映射甲.txt"));
			let all = [previews(a, loose, 1, "drag-loose")?, previews(a, loose, 12, "drag-loose-many")?, previews(a, fenced, 1, "drag-fence")?, previews(a, fenced, 3, "drag-fence-many")?];
			NOTED.set(all.iter().filter(|&&ok| ok).count() as u64);
			Ok(())
		}),
		check("大小对，底是透明的，几个一起拖时标出数量", |_| NOTED.get() == 4, 0.0),
		act("离开", |a| {
			let (paths, to) = (vec![mapped(a, "映射甲.txt")], blank(a));
			hover(a, paths, to, Keys::default(), true);
			Ok(())
		}),
		check("什么也没标着", |a| aimed(a).is_empty() && a.target.is_none(), 0.0),
		check("用不着以后子进程退出", |_| !forwarding(), 7.0),
		Step::Wait(1.5),
		Step::Quit,
	]);
	steps
}

/// 从别的程序拖一个文件停在映射分区内容的下边缘。
fn brink(app: &mut App, hold: f64) -> Result<()> {
	let (f, frame) = (index(app, "映射"), fence(app, "映射").whole());
	let list = app.screens[0].frame(f).list();
	let (paths, at) = (vec![path(app, "压缩包里的.txt")], Point { x: frame.left + (list.left + list.right) / 2, y: frame.top + list.bottom - 20 });
	std::fs::write(&paths[0], "").map_err(failed)?;
	app.next = Some(Next::Simulate(Rehearsal { paths, at, hold, ..Default::default() }));
	Ok(())
}

/// 分区里第几个图标。
fn nth(app: &App, title: &str, index: usize) -> At {
	let (screen, fence, _) = app.locate(number(app, title));
	At { screen, home: Home::Fence(fence), index }
}
