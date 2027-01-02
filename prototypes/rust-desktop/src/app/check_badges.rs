//! 在隔离桌面和替身桌面上检查角标：图标上有没有叠，状态变了会不会重新取。
//!
//! 不改注册表，盾牌只看系统自带的程序。

use super::check::*;
use super::check_drops::mapped;
use super::*;
use crate::badges::Looks;
use crate::helper::Helper;
use crate::settings::{AppSettings, FenceSettings};

/// 取图标用的边长。
const SIZE: i32 = 96;

/// 同一个图标取两次，差这么多以内算一样。系统隔一阵子第一次取的，和之后从图标缓存里取的会差 1 到 2。
const SAME: u8 = 2;

/// 按这一套取一个图标，返回四个角各自的像素，次序是左上、右上、左下、右下。
fn corners(looks: &Looks, path: &Path) -> Option<[Vec<u8>; 4]> {
	let mut helper = Helper::start().ok()?;
	helper.look(looks).ok()?;
	let pixels = helper.icon(path, false, SIZE).ok()??;
	let half = SIZE / 2;
	let quarter = |left: i32, top: i32| (0..half).flat_map(|y| (0..half).map(move |x| (((top + y) * SIZE + left + x) * 4) as usize)).flat_map(|at| pixels[at..at + 4].to_vec()).collect();
	Some([quarter(0, 0), quarter(half, 0), quarter(0, half), quarter(half, half)])
}

/// 换一套以后，四个角里哪些变了。
fn changed(path: &Path, one: &Looks, other: &Looks) -> Vec<usize> {
	let (Some(a), Some(b)) = (corners(one, path), corners(other, path)) else {
		log("取图标失败");
		return vec![9];
	};
	let drawn = |c: &[Vec<u8>; 4]| c.each_ref().map(|c| c.as_chunks::<4>().0.iter().filter(|p| p[3] != 0).count());
	let changed = (0..4).filter(|&i| a[i].iter().zip(&b[i]).any(|(a, b)| a.abs_diff(*b) > SAME)).collect();
	log(format_args!("前后四个角各有 {:?}、{:?} 个像素，不同的是 {changed:?}", drawn(&a), drawn(&b)));
	changed
}

fn usual() -> Looks {
	Looks::from(&AppSettings::default())
}

fn shortcut(app: &App) -> At {
	inside(app, "工作", &names(app, "工作")[0])
}

fn shown(app: &App, at: At) -> usize {
	app.item(at).icon.expect("图标取好了")
}

/// 故意换成别的图标，重新取到以后才会回来。返回原来的。
fn spoil(app: &mut App, at: At, other: usize) -> usize {
	let Home::Fence(f) = at.home else { unreachable!("只看分区里的") };
	let fence = &mut app.screens[at.screen].fences[f];
	let active = fence.active;
	fence.tabs[active].group.items[at.index].icon.replace(other).expect("图标取好了")
}

/// 请助手发一条通知，角标软件就是这样说的。
fn notify(app: &mut App, path: PathBuf, folder: bool) {
	app.desk.as_mut().expect("接管着").send(&crate::desktop::agent::Command::Notify { path, folder });
}

/// 换掉一个映射分区里的一个图标，再说它的角标变了，前后各夹着别处的一大批。系统会把别处的并成一句「桌面变了」，这一个不能跟着没了。
fn crowd(app: &mut App, title: &str, name: &str) {
	let (at, other) = (inside(app, title, name), shown(app, inside(app, title, "映射乙.bmp")));
	let was = spoil(app, at, other);
	NOTED.set(was as u64);
	let path = app.item(at).path.clone().expect("有路径");
	let elsewhere = desk(app).store_folder().with_file_name("别处");
	let many = |app: &mut App| (0..60).for_each(|i| notify(app, elsewhere.join(format!("{i}.txt")), false));
	many(app);
	notify(app, path, false);
	many(app);
}

/// 分区换过去的文件夹，里面还有一个子文件夹。
fn other_folder(app: &App) -> PathBuf {
	desk(app).store_folder().with_file_name("换过的")
}

/// 一张 4×4 的红色图片。
fn picture() -> Vec<u8> {
	let numbers = |list: &[u32]| list.iter().flat_map(|n| n.to_le_bytes()).collect::<Vec<u8>>();
	[b"BM".to_vec(), numbers(&[118, 0, 54, 40, 4, 4, 1 | 32 << 16, 0, 64, 2835, 2835, 0, 0]), [[0u8, 0, 255, 255]; 16].concat()].concat()
}

pub fn badges() -> VecDeque<Step> {
	let check = Step::Check;
	let act = Step::Do;
	let mut steps = VecDeque::new();
	steps.extend(settled());
	steps.extend([
		check("映射分区列出文件", |a| names(a, "映射").len() == 4 && fence(a, "映射").items().iter().all(|i| i.icon.is_some()), 3.0),
		// 取图标。
		check("快捷方式左下角有箭头，关掉就没有", |a| changed(a.item(shortcut(a)).path.as_deref().expect("有路径"), &usual(), &Looks { arrows: false, ..usual() }) == [2], 0.0),
		check("自定义顺序里只留系统角标，和跟随系统一样", |a| changed(a.item(shortcut(a)).path.as_deref().expect("有路径"), &usual(), &Looks { order: Some(vec!["system".to_owned()]), ..usual() }).is_empty(), 0.0),
		check("自定义顺序里一项都没勾，就没有箭头", |a| changed(a.item(shortcut(a)).path.as_deref().expect("有路径"), &Looks { arrows: false, ..usual() }, &Looks { order: Some(Vec::new()), ..usual() }).is_empty(), 0.0),
		act("放一张真的图片", |a| std::fs::write(mapped(a, "映射乙.bmp"), picture()).map_err(failed)),
		check("只有选了的扩展名才显示缩略图", |a| !changed(&mapped(a, "映射乙.bmp"), &usual(), &Looks { thumbnails: "jpg".to_owned(), ..usual() }).is_empty(), 0.0),
		check("没选的照样有图标", |a| corners(&usual(), &mapped(a, "映射甲.txt")).is_some_and(|c| c.iter().all(|c| c.iter().any(|&p| p != 0))), 0.0),
		check("飞完了", |a| fence(a, "工作").items().iter().all(|i| !i.away), 3.0),
		act("看一眼画面", |a| sketch(a, "工作", "角标")),
		// 通知。
		act("说一个快捷方式的角标变了", |a| {
			let (at, other) = (shortcut(a), shown(a, inside(a, "映射", "映射乙.bmp")));
			let was = spoil(a, at, other);
			NOTED.set(was as u64);
			let path = a.item(at).path.clone().expect("有路径");
			notify(a, path, false);
			Ok(())
		}),
		check("重新取了它的图标", |a| shown(a, shortcut(a)) as u64 == NOTED.get(), 3.0),
		act("说映射文件夹里有角标变了", |a| {
			let (at, other) = (inside(a, "映射", "映射丁.log"), shown(a, inside(a, "映射", "映射乙.bmp")));
			let was = spoil(a, at, other);
			NOTED.set(was as u64);
			let folder = mapped(a, "映射丁.log").parent().expect("在文件夹里").to_owned();
			notify(a, folder, true);
			Ok(())
		}),
		check("里面的都重新取了", |a| shown(a, inside(a, "映射", "映射丁.log")) as u64 == NOTED.get(), 3.0),
		// 别处同时来一大批。
		act("别处忙成一团，中间说映射文件夹里有一个的角标变了", |a| {
			crowd(a, "映射", "映射丁.log");
			Ok(())
		}),
		check("那一个重新取了", |a| shown(a, inside(a, "映射", "映射丁.log")) as u64 == NOTED.get(), 10.0),
		act("结束桌面助手", |a| {
			NOTED.set(desk(a).turns() as u64);
			unsafe { windows::Win32::System::Threading::TerminateProcess(desk(a).process().expect("助手在运行"), 1) }
		}),
		check("助手重新启动了", |a| desk(a).turns() as u64 > NOTED.get() && desk(a).settled(), 8.0),
		act("别处又忙成一团", |a| {
			crowd(a, "映射", "映射丁.log");
			Ok(())
		}),
		check("新的助手也知道要收这个文件夹的", |a| shown(a, inside(a, "映射", "映射丁.log")) as u64 == NOTED.get(), 10.0),
		act("映射分区换一个文件夹", |a| {
			let folder = other_folder(a);
			for (place, name) in [(folder.clone(), "戊.log"), (folder.join("里面"), "己.log")] {
				std::fs::create_dir_all(&place).map_err(failed)?;
				std::fs::write(place.join("映射乙.bmp"), picture()).and_then(|()| std::fs::write(place.join(name), name)).map_err(failed)?;
			}
			let number = tab(a, "映射").number;
			a.change_settings(number, false, |own| own.folder_path = folder.to_string_lossy().into_owned());
			a.restyle();
			Ok(())
		}),
		check("列出了新文件夹", |a| names(a, "映射").len() == 3 && fence(a, "映射").items().iter().all(|i| i.icon.is_some()), 5.0),
		act("别处再忙成一团", |a| {
			crowd(a, "映射", "戊.log");
			Ok(())
		}),
		check("新文件夹里的重新取了", |a| shown(a, inside(a, "映射", "戊.log")) as u64 == NOTED.get(), 10.0),
		// 上一级登记过以后，子文件夹也要收得到。
		act("进入子文件夹", |a| {
			a.navigate(tab(a, "映射").number, Some(other_folder(a).join("里面")));
			Ok(())
		}),
		check("列出了子文件夹", |a| names(a, "映射").len() == 2 && fence(a, "映射").items().iter().all(|i| i.icon.is_some()), 5.0),
		act("进了子文件夹以后别处忙成一团", |a| {
			crowd(a, "映射", "己.log");
			Ok(())
		}),
		check("子文件夹里的重新取了", |a| shown(a, inside(a, "映射", "己.log")) as u64 == NOTED.get(), 10.0),
		act("返回上一级", |a| {
			a.navigate_up(tab(a, "映射").number);
			Ok(())
		}),
		check("又列出了上一级", |a| names(a, "映射").len() == 3 && fence(a, "映射").items().iter().all(|i| i.icon.is_some()), 5.0),
		act("返回以后别处忙成一团", |a| {
			crowd(a, "映射", "戊.log");
			Ok(())
		}),
		check("上一级里的重新取了", |a| shown(a, inside(a, "映射", "戊.log")) as u64 == NOTED.get(), 10.0),
		act("另建一个分区映射子文件夹，上一级还显示着", |a| {
			let folder_path = other_folder(a).join("里面").to_string_lossy().into_owned();
			a.create_fence(FenceSettings { title: "里面".to_owned(), is_portal: true, folder_path, ..Default::default() }, 0, None).map(|_| ())
		}),
		check("两个分区都列出来了", |a| names(a, "映射").len() == 3 && names(a, "里面").len() == 2 && fence(a, "里面").items().iter().all(|i| i.icon.is_some()), 5.0),
		act("都显示着，别处忙成一团，说子文件夹里的变了", |a| {
			crowd(a, "里面", "己.log");
			Ok(())
		}),
		check("子文件夹分区里的重新取了", |a| shown(a, inside(a, "里面", "己.log")) as u64 == NOTED.get(), 10.0),
		act("都显示着，别处忙成一团，说上一级里的变了", |a| {
			crowd(a, "映射", "戊.log");
			Ok(())
		}),
		check("上一级分区里的也重新取了", |a| shown(a, inside(a, "映射", "戊.log")) as u64 == NOTED.get(), 10.0),
		// 改设置。
		act("关掉快捷方式箭头", |a| {
			NOTED.set(shown(a, shortcut(a)) as u64);
			a.desk.as_mut().expect("接管着").settings.show_shortcut_arrows = false;
			a.renew_looks();
			Ok(())
		}),
		check("分区里的换成没有箭头的", |a| shown(a, shortcut(a)) as u64 != NOTED.get(), 5.0),
		act("看一眼画面", |a| sketch(a, "工作", "没有箭头")),
		check("取完了", |a| !a.loading(), 5.0),
		check("都有图标，没有失败的", |a| fence(a, "工作").items().iter().chain(fence(a, "映射").items()).all(|i| i.icon.is_some()), 0.0),
		act("看系统自带的程序要不要盾牌", |_| {
			for name in ["regedit.exe", "System32\\OptionalFeatures.exe", "System32\\taskmgr.exe", "System32\\notepad.exe"] {
				let path = Path::new("C:\\Windows").join(name);
				log(format_args!("{name} 叠了角标的角：{:?}", crate::helper::stamped(&path, SIZE)));
			}
			Ok(())
		}),
		Step::Quit,
	]);
	steps
}
