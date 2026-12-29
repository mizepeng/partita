//! 在隔离桌面和替身桌面上检查双击隐藏、框选新建、托盘菜单、通知和别的实例交来的事。只动自己生成的测试文件夹，不加托盘图标，不改开机启动。

use windows::Win32::UI::Input::KeyboardAndMouse::VK_RETURN;

use super::check::*;
use super::check_commands::{count, exists, write, yes};
use super::check_drops::hover;
use super::check_fences::settings;
use super::check_keyboard::{hold, see};
use super::*;
use crate::hook::Seen;
use crate::settings::rules::SmartFilter;
use crate::settings::{FenceSettings, HideTarget, StartupVisibility};
use crate::single::Task as Given;
use crate::transfer::Keys;

const SMART: &str = "只看图片";

/// 在 `root` 下准备好测试用的桌面和配置，启动时图标和分区都藏着。
pub fn prepare_global(root: &Path) -> Result<Takeover> {
	prepare_with(root, false, |settings| {
		(settings.startup_visibility, settings.startup_hide_target) = (StartupVisibility::Hide, HideTarget::All);
	})
}

/// 当作在桌面空白处双击。
fn double(app: &App) -> Result<()> {
	let at = blank(app);
	let press = |twice| [Seen::Pressed { right: false, at, add: false, twice }, Seen::Released { right: false, at, alt: false }];
	see(app, &[press(false), press(true)].concat())
}

/// 图标和分区是不是各自藏着，记下来的、画面上的和接鼠标的范围都要对得上。
fn hidden(app: &App, icons: bool, fences: bool) -> bool {
	let zone = fence(app, "工作").bounds;
	let screens = app.screens.iter().all(|s| s.loose.hidden() == icons && s.veiled() == fences);
	(app.veil.icons, app.veil.fences) == (icons, fences) && screens && ours(app, middle(zone)) != fences && fence(app, "工作").acrylic().is_some_and(|a| a.shown().map(|s| s.1) == (!fences).then_some(255))
}

/// 当作在托盘图标上做了这个动作。
fn tray(app: &App, message: u32) -> Result<()> {
	let (message, first, second) = tray::callback(message);
	unsafe { PostMessageW(app.tray.as_ref().map(|t| t.window), message, first, second) }
}

/// 打开托盘菜单，一出来就当作选了 `choice`。
fn pick(app: &mut App, choice: &'static str) -> Result<()> {
	app.probe = choice;
	tray(app, WM_RBUTTONUP)
}

/// 当作另一个进程交来一件事。
fn hand(app: &App, task: Given) {
	let data = desk(app).store_folder().to_owned();
	std::thread::spawn(move || {
		if !crate::single::hand_over(&data, &task) {
			log(format_args!("操作检查{}：交来的事没有送到", script::verdict(false)));
		}
	});
}

/// 从 `from` 框到 `to`，松开。
fn frame(app: &App, from: Point, to: Point, alt: bool) -> Result<()> {
	hold(to);
	see(app, &[Seen::Pressed { right: false, at: from, add: false, twice: false }, Seen::Banding { right: false }, Seen::Released { right: false, at: to, alt }])
}

/// 空地方的一块，左上角和右下角。
fn patch(app: &App, width: i32, height: i32) -> (Point, Point) {
	let from = blank(app);
	(from, Point { x: from.x + width, y: from.y + height })
}

/// 框住挨着的两个散放图标，不碰到分区。
fn pair(app: &App) -> (Point, Point) {
	let (icons, fences) = (app.screens[0].loose.icons(), app.fence_bounds());
	// 右边多框一些，太窄了不弹菜单。
	let frames = icons.windows(2).map(|w| w[0].bounds.union(w[1].bounds)).map(|r| Rect { left: r.left - 6, top: r.top - 6, right: r.right + 40, bottom: r.bottom - 6 });
	let r = frames.into_iter().find(|r| !fences.iter().any(|f| f.intersect(*r).is_some())).expect("有挨着的");
	(Point { x: r.left, y: r.top }, Point { x: r.right, y: r.bottom })
}

/// 正在改名称的新分区在哪里。
fn fresh(app: &App) -> Option<Rect> {
	app.field.as_ref()?;
	app.screens[0].fences.last().map(|f| f.bounds)
}

pub fn global() -> VecDeque<Step> {
	let check = Step::Check;
	let act = Step::Do;
	let mut steps = VecDeque::new();
	steps.extend(settled());
	steps.extend([
		check("启动时图标和分区都藏着", |a| hidden(a, true, true) && saved(a).last_hidden.is_none(), 1.0),
		act("双击桌面", |a| double(a)),
		check("都露出来", |a| hidden(a, false, false), 1.0),
		act("选中一个散放的图标，再双击桌面", |a| {
			click(a, At { screen: 0, home: Home::Desktop, index: 0 }, false)?;
			double(a)
		}),
		check("都藏起来，写进文件，没有选中的", |a| hidden(a, true, true) && selected(a) == 0 && saved(a).last_hidden == Some(HideTarget::All), 3.0),
		check("淡出以后不再画散放的图标", |a| a.settle_loose.is_none(), 1.0),
		act("藏着的时候在托盘菜单里改成只藏图标", |a| pick(a, "choose:只有桌面图标")),
		check("分区马上露出来", |a| hidden(a, true, false) && desk(a).settings.double_click_target == HideTarget::Icons, 3.0),
		act("双击桌面", |a| double(a)),
		check("图标也露出来，不再记着", |a| hidden(a, false, false) && saved(a).last_hidden.is_none(), 3.0),
		act("像安装程序那样广播一个命令", |_| {
			crate::single::broadcast(Order::Toggle);
			Ok(())
		}),
		check("听到了，藏起图标", |a| hidden(a, true, false), 2.0),
		act("再广播一次", |_| {
			crate::single::broadcast(Order::Toggle);
			Ok(())
		}),
		check("都露出来", |a| hidden(a, false, false), 2.0),
		act("改成只藏分区，双击桌面", |a| {
			a.set_hide_target(HideTarget::Fences);
			double(a)
		}),
		check("只藏分区", |a| hidden(a, false, true), 1.0),
		act("别的实例要求新建分区", |a| {
			NOTED.set(count(a) as u64);
			hold(blank(a));
			hand(a, Given::Order(Order::NewFence));
			Ok(())
		}),
		check("先露出分区，新的在鼠标旁边，正在改名称", |a| hidden(a, false, false) && count(a) as u64 == NOTED.get() + 1 && fresh(a).is_some_and(|r| r.right <= a.screens[0].work.right && r.contains(blank(a))), 3.0),
		act("写好名称", |a| write(a, "交来的", VK_RETURN.0)),
		check("改好了", |a| a.field.is_none() && exists(a, "交来的"), 1.0),
		act("删掉它", |a| {
			yes(a);
			let number = tab(a, "交来的").number;
			a.delete_fence(number)
		}),
		act("关掉双击隐藏，再双击桌面", |a| {
			a.desk.as_mut().expect("接管着").settings.double_click_to_hide = false;
			double(a)
		}),
		Step::Wait(0.3),
		check("什么也不藏", |a| hidden(a, false, false), 0.5),
		act("框出一小块", |a| {
			let (from, to) = patch(a, 60, 40);
			frame(a, from, to, false)
		}),
		Step::Wait(0.3),
		check("太小了，不弹菜单", |a| a.drawing.is_none() && a.popped.is_none() && a.screens[0].marquee().is_none(), 0.5),
		act("框出一块空地方", |a| {
			a.probe = "hold";
			let (from, to) = patch(a, 300, 240);
			frame(a, from, to, false)
		}),
		check("弹出菜单，选框还在", |a| a.drawing.is_some() && a.popped.is_some() && a.screens[0].marquee().is_some(), 3.0),
		act("关掉菜单", |a| {
			a.close_menus();
			Ok(())
		}),
		check("选框收起", |a| a.drawing.is_none() && a.screens[0].marquee().is_none(), 3.0),
		act("再框一次，选创建分区", |a| {
			NOTED.set(count(a) as u64);
			a.probe = "choose:创建分区";
			let (from, to) = patch(a, 300, 240);
			frame(a, from, to, false)
		}),
		check("新分区就在框出来的地方", |a| {
			let (from, to) = patch(a, 300, 240);
			count(a) as u64 == NOTED.get() + 1 && a.drawing.is_none() && fresh(a) == Some(Rect { left: from.x, top: from.y, right: to.x, bottom: to.y })
		}, 3.0),
		act("写好名称", |a| write(a, "框出来的", VK_RETURN.0)),
		check("改好了", |a| a.field.is_none() && exists(a, "框出来的"), 1.0),
		act("框住几个图标，不按 Alt", |a| {
			let (from, to) = pair(a);
			frame(a, from, to, false)
		}),
		Step::Wait(0.3),
		check("只是选中它们", |a| a.drawing.is_none() && a.popped.is_none() && selected(a) > 1, 0.5),
		act("按着 Alt 再框一次", |a| {
			NOTED.set(selected(a) as u64);
			(a.held.alt, a.probe) = (true, "choose:创建分区");
			let (from, to) = pair(a);
			frame(a, from, to, true)
		}),
		Step::Wait(0.3),
		check("没松开 Alt 时只留着选框", |a| a.drawing.is_some() && a.popped.is_none() && a.screens[0].marquee().is_some(), 0.5),
		act("松开 Alt", |a| {
			a.held.alt = false;
			Ok(())
		}),
		check("框住的都收进新的分区", |a| a.field.is_some() && a.screens[0].fences.last().is_some_and(|f| f.items().len() as u64 == NOTED.get()), 3.0),
		act("写好名称", |a| write(a, "收进来的", VK_RETURN.0)),
		check("改好了", |a| a.field.is_none() && exists(a, "收进来的"), 1.0),
		act("在托盘菜单里锁定所有分区", |a| pick(a, "choose:锁定所有分区")),
		check("都锁定了，写进文件", |a| a.screens[0].fences.iter().all(|f| f.locked) && saved(a).fences.iter().all(|f| f.locked), 3.0),
		act("再选一次", |a| pick(a, "choose:锁定所有分区")),
		check("都解锁了", |a| a.screens[0].fences.iter().all(|f| !f.locked), 3.0),
		act("在托盘菜单里打开开机启动", |a| pick(a, "choose:开机自动启动")),
		check("要带上数据文件夹", |a| a.invoked.last().is_some_and(|i| i.0.starts_with("--data ")), 3.0),
		act("把一个分区挪到屏幕外面，再重置位置", |a| {
			let (screen, index, _) = a.locate(tab(a, "框出来的").number);
			let out = a.screens[screen].fences[index].bounds.offset(600, 0);
			a.screens[screen].place(&a.painter, index, out, None);
			pick(a, "choose:重置分区位置")
		}),
		check("拉回来了，没有压住别的", |a| {
			let at = fence(a, "框出来的").bounds;
			let near = a.screens[0].fences.iter().filter(|f| f.bounds.intersect(at).is_some()).count();
			a.popped.is_none() && a.screens[0].work.encloses(at) && near == 1
		}, 3.0),
		act("别的实例交来一个文件夹", |a| {
			let folder = desk(a).store_folder().with_file_name("交来的文件夹");
			std::fs::create_dir_all(&folder).map_err(failed)?;
			hand(a, Given::Folders(false, vec![folder]));
			Ok(())
		}),
		check("映射成分区", |a| exists(a, "交来的文件夹") && settings(a, "交来的文件夹").is_portal, 5.0),
		act("新建一个只看图片的智能分区", |a| {
			let folder = desk(a).store_folder().with_file_name("智能");
			std::fs::create_dir_all(&folder).map_err(failed)?;
			std::fs::write(folder.join("一张.png"), "图").map_err(failed)?;
			let smart = SmartFilter { extensions: "png".to_owned(), ..Default::default() };
			let folder_path = folder.to_string_lossy().into_owned();
			a.create_fence(FenceSettings { title: SMART.to_owned(), is_portal: true, folder_path, smart: Some(smart), ..Default::default() }, 0, None).map(|_| ())
		}),
		check("列出了图片", |a| names(a, SMART) == ["一张.png"], 3.0),
		act("往里面放一个文本文件和一张图片", |a| {
			let from = desk(a).store_folder().with_file_name("外面");
			std::fs::create_dir_all(&from).map_err(failed)?;
			let files = ["说明.txt", "另一张.png"].map(|n| from.join(n));
			files.iter().try_for_each(|f| std::fs::write(f, "内容")).map_err(failed)?;
			let at = middle(fence(a, SMART).bounds);
			hover(a, files.to_vec(), at, Keys::default(), true);
			Ok(())
		}),
		check("图片看得到，另一个用通知说明放到了哪里", |a| {
			names(a, SMART).len() == 2 && a.notices.last().is_some_and(|n| n.0.contains("智能") && n.1.starts_with("说明.txt 不符合") && n.1.contains(SMART)) && a.notices.len() == 1
		}, 5.0),
		act("点了通知会执行交代的事", |a| {
			a.notify("标题", "内容".to_owned(), Some(Box::new(|a| {
				a.toggle_veil();
				Ok(())
			})));
			tray(a, 0x0405)
		}),
		check("藏起了分区", |a| hidden(a, false, true), 1.0),
		act("资源管理器重建任务栏", |a| {
			let name = unsafe { RegisterWindowMessageW(w!("TaskbarCreated")) };
			unsafe { PostMessageW(a.tray.as_ref().map(|t| t.window), name, WPARAM(0), LPARAM(0)) }
		}),
		Step::Wait(0.2),
		act("系统要结束本程序", |a| {
			desk(a);
			unsafe { PostMessageW(a.tray.as_ref().map(|t| t.window), WM_ENDSESSION, WPARAM(1), LPARAM(0)) }
		}),
		Step::Wait(1.0),
		// 上一步就该退出了，走到这里说明没有。
		check("已经退出", |_| false, 0.1),
		Step::Quit,
	]);
	steps
}
