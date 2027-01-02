//! 在隔离桌面和替身桌面上检查子文件夹、路径、筛选和空着时的说明。只动自己生成的测试文件夹。

use std::time::SystemTime;

use windows::Win32::UI::Input::KeyboardAndMouse::{VK_ESCAPE, VK_RETURN};
use windows::core::HSTRING;

use super::browse::SMART_AGAIN;
use super::check::*;
use super::check_commands::{count, number, write};
use super::check_fences::*;
use super::command::Change as Set;
use super::edit::Purpose;
use super::*;
use crate::settings::SortField;
use crate::settings::rules::SmartFilter;
use crate::text;

const LIBRARY: [&str; 6] = ["报价.txt", "报告.txt", "清单.txt", "ReadMe.md", "甲/一.txt", "甲/乙/二.txt"];

/// 在 `root` 下准备好测试用的桌面和配置：一个有子文件夹的映射分区，一个桌面分区和映射它里面文件夹的分区合成一组。
pub fn prepare_browse(root: &Path) -> Result<Takeover> {
	let library = root.join("书库");
	let mut made = Ok(());
	let takeover = prepare_with(root, false, |settings| {
		let portal = &mut settings.fences[1];
		(portal.title, portal.folder_path) = ("书库".to_owned(), library.to_string_lossy().into_owned());
		let desktop = Path::new(&settings.fences[0].members[0]).parent().expect("都在桌面文件夹里").join("资料");
		made = std::fs::create_dir_all(library.join("甲/乙"))
			.and_then(|()| LIBRARY.iter().try_for_each(|f| std::fs::write(library.join(f), f)))
			.and_then(|()| std::fs::create_dir(&desktop))
			.and_then(|()| std::fs::write(desktop.join("三.txt"), ""));
		let key = desktop.to_string_lossy().into_owned();
		settings.fences[2].members = vec![key.clone()];
		(settings.fences[3].members, settings.fences[3].is_portal, settings.fences[3].folder_path) = (Vec::new(), true, key);
	})?;
	made.map_err(failed)?;
	Ok(takeover)
}

fn double(app: &App, title: &str, name: &str) -> Result<()> {
	send(app, WM_LBUTTONDBLCLK, center(app, inside(app, title, name)))
}

/// 显示的正好是这些，图标也都取到了。
fn shows(app: &App, title: &str, wanted: &[&str]) -> bool {
	let mut shown = names(app, title);
	shown.sort();
	let mut wanted = wanted.to_vec();
	wanted.sort_unstable();
	shown == wanted && tab(app, title).group.items.iter().all(|i| i.icon.is_some())
}

pub(super) fn button(app: &App, title: &str, button: Button) -> Result<()> {
	press(app, button_center(&app.screens[0], index(app, title), button))
}

/// 路径里写着 `text` 的那一段。
pub(super) fn crumb(app: &App, title: &str, text: &str) -> Point {
	let f = fence(app, title);
	middle(f.crumbs.iter().find(|c| c.text == text).expect("路径里有这一级").area.offset(f.bounds.left, f.bounds.top))
}

fn at_root(app: &App) -> bool {
	let t = tab(app, "书库");
	t.root.is_none() && !t.style.back && fence(app, "书库").crumbs.is_empty() && shows(app, "书库", &["甲", "报价.txt", "报告.txt", "清单.txt", "ReadMe.md"])
}

fn picked(app: &App, title: &str) -> Vec<String> {
	tab(app, title).group.items.iter().filter(|i| i.selected).map(|i| i.name.clone()).collect()
}

pub(super) fn typing(app: &mut App, text: &str) -> Result<()> {
	unsafe { SetWindowTextW(app.field.as_ref().expect("筛选框开着").edit(), &HSTRING::from(text)) }
}

pub(super) fn filtering(app: &App) -> bool {
	app.field.as_ref().is_some_and(|f| f.purpose == Purpose::Filter(number(app, "书库")))
}

pub(super) fn library(app: &App) -> PathBuf {
	PathBuf::from(&settings(app, "书库").folder_path)
}

pub fn browse() -> VecDeque<Step> {
	let check = Step::Check;
	let act = Step::Do;
	let mut steps = VecDeque::new();
	steps.extend(settled());
	steps.extend([
		act("双击映射分区里的文件夹", |a| double(a, "书库", "甲")),
		check("在分区里进去，标题换成路径，有返回按钮", |a| {
			let texts: Vec<&str> = fence(a, "书库").crumbs.iter().map(|c| c.text.as_str()).collect();
			shows(a, "书库", &["乙", "一.txt"]) && texts == ["书库", "›", "甲"] && tab(a, "书库").style.back && a.opened == 0 && picked(a, "书库").is_empty()
		}, 5.0),
		act("再进一级", |a| double(a, "书库", "乙")),
		check("内容和路径都对", |a| shows(a, "书库", &["二.txt"]) && fence(a, "书库").crumbs.len() == 5, 5.0),
		act("鼠标移到路径里的中间一级", |a| send(a, WM_MOUSEMOVE, crumb(a, "书库", "甲"))),
		check("是小手", |_| super::window::CURSOR.get() == IDC_HAND, 1.0),
		act("点路径里的中间一级", |a| {
			sketch(a, "书库", "路径")?;
			let point = crumb(a, "书库", "甲");
			press(a, point)
		}),
		check("回到那一级", |a| shows(a, "书库", &["乙", "一.txt"]) && fence(a, "书库").crumbs.len() == 3, 5.0),
		act("点返回按钮", |a| button(a, "书库", Button::Back)),
		check("回到映射的文件夹，选中刚才的子文件夹", |a| at_root(a) && picked(a, "书库") == ["甲"], 5.0),
		act("进两级，在里面设自定义排序", |a| {
			let one = number(a, "书库");
			a.navigate(one, Some(library(a).join("甲").join("乙")));
			a.run(Command::Set(one, Set::Sort(SortField::Custom, true)))
		}),
		check("不拿子文件夹里的次序当作自己的", |a| shows(a, "书库", &["二.txt"]) && settings(a, "书库").custom_order.is_empty() && settings(a, "书库").sort_by == SortField::Custom, 5.0),
		act("按鼠标侧面的后退键", |a| {
			let point = middle(fence(a, "书库").bounds);
			post_with(&a.screens[0], WM_XBUTTONUP, usize::from(XBUTTON1) << 16, point)
		}),
		check("返回上一级", |a| shows(a, "书库", &["乙", "一.txt"]) && picked(a, "书库") == ["乙"], 5.0),
		act("正看着的子文件夹改了名", |a| {
			let folder = library(a);
			std::fs::rename(folder.join("甲"), folder.join("丁")).map_err(failed)
		}),
		check("回到映射的文件夹", |a| tab(a, "书库").root.is_none() && shows(a, "书库", &["丁", "报价.txt", "报告.txt", "清单.txt", "ReadMe.md"]), 12.0),
		act("改回来", |a| {
			let folder = library(a);
			std::fs::rename(folder.join("丁"), folder.join("甲")).map_err(failed)
		}),
		check("都在", at_root, 5.0),
		act("双击桌面分区里的文件夹，同组有一个标签映射它", |a| {
			NOTED.set(a.opened as u64);
			double(a, "前一个", "资料")
		}),
		check("切换到那个标签，不打开资源管理器", |a| fence(a, "后一个").tab().group.title == "后一个" && a.opened as u64 == NOTED.get() && shows(a, "后一个", &["三.txt"]), 5.0),
		act("点放大镜", |a| button(a, "书库", Button::Filter)),
		check("打开筛选框", |a| filtering(a) && tab(a, "书库").typed.as_deref() == Some("") && at_root(a), 1.0),
		act("再点放大镜", |a| button(a, "书库", Button::Filter)),
		Step::Wait(0.1),
		check("收起来", |a| a.field.is_none() && tab(a, "书库").typed.is_none(), 1.0),
		act("选中一个，再打开筛选框输入拼音首字母", |a| {
			let at = inside(a, "书库", "清单.txt");
			a.select(Some(at), false);
			button(a, "书库", Button::Filter)
		}),
		check("打开了", filtering, 1.0),
		act("输入", |a| typing(a, "B G")),
		check("只剩符合的，被筛掉的不再选中", |a| shows(a, "书库", &["报告.txt"]) && selected(a) == 0 && tab(a, "书库").all().count() == 5, 1.0),
		act("改成全拼的前几个字母，文件夹里又多了两个文件", |a| {
			typing(a, "bao")?;
			["报表.txt", "其他.txt"].iter().try_for_each(|f| std::fs::write(library(a).join(f), "")).map_err(failed)
		}),
		check("新来的也按它筛", |a| shows(a, "书库", &["报价.txt", "报告.txt", "报表.txt"]) && tab(a, "书库").all().count() == 7, 5.0),
		act("点别处", |a| {
			let point = middle(fence(a, "后一个").bounds);
			press(a, point)
		}),
		check("输入框没了，仍按它筛", |a| a.field.is_none() && tab(a, "书库").typed.as_deref() == Some("bao") && names(a, "书库").len() == 3, 1.0),
		act("鼠标移到标题上写着的筛选文字", |a| send(a, WM_MOUSEMOVE, title(a, "书库"))),
		check("是竖线", |_| super::window::CURSOR.get() == IDC_IBEAM, 1.0),
		act("点标题上写着的筛选文字", |a| {
			sketch(a, "书库", "筛选")?;
			let point = title(a, "书库");
			press(a, point)
		}),
		check("接着改", |a| filtering(a) && a.field.as_ref().is_some_and(|f| f.text() == "bao"), 1.0),
		act("改成没有匹配的", |a| typing(a, "没有这个")),
		check("写明没有匹配", |a| names(a, "书库").is_empty() && tab(a, "书库").empty_text().is_some_and(|t| t == text::empty_no_match("没有这个")), 1.0),
		act("按 Esc", |a| {
			sketch(a, "书库", "没有匹配")?;
			let edit = a.field.as_ref().expect("筛选框开着").edit();
			unsafe { PostMessageW(Some(edit), WM_KEYDOWN, WPARAM(usize::from(VK_ESCAPE.0)), LPARAM(0)) }
		}),
		check("全部显示", |a| a.field.is_none() && tab(a, "书库").typed.is_none() && names(a, "书库").len() == 7, 1.0),
		act("筛出文件夹，按回车", |a| {
			let one = number(a, "书库");
			a.open_filter(one)?;
			write(a, "甲", VK_RETURN.0)
		}),
		check("进了那个文件夹，筛选收起", |a| shows(a, "书库", &["乙", "一.txt"]) && a.field.is_none() && tab(a, "书库").typed.is_none(), 5.0),
		act("新建一个映射空文件夹的分区", |a| {
			let path = library(a).with_file_name("空的");
			std::fs::create_dir(&path).map_err(failed)?;
			a.answers.push_back(Answer::Folder(path.to_string_lossy().into_owned()));
			a.run(Command::New(super::fences::Fresh::Folder, 0, None))
		}),
		check("写明是空的", |a| tab(a, "空的").empty_text().is_some_and(|t| t == text::empty_folder_fence()), 5.0),
		act("文件夹被挪走", |a| {
			sketch(a, "空的", "空的")?;
			let path = library(a).with_file_name("空的");
			std::fs::rename(&path, path.with_file_name("挪走的")).map_err(failed)
		}),
		check("写明找不到", |a| tab(a, "空的").missing && tab(a, "空的").empty_text().is_some_and(|t| t != text::empty_folder_fence()), 12.0),
		act("又挪回来，里面有了文件", |a| {
			let path = library(a).with_file_name("挪走的");
			std::fs::write(path.join("四.txt"), "").map_err(failed)?;
			std::fs::rename(&path, path.with_file_name("空的")).map_err(failed)
		}),
		check("自己接上", |a| shows(a, "空的", &["四.txt"]) && !tab(a, "空的").missing, 12.0),
		act("建一个只看最近一天的智能分区", |a| {
			NOTED.set(count(a) as u64);
			let folder_path = library(a).with_file_name("来源");
			std::fs::create_dir(&folder_path).map_err(failed)?;
			let file = std::fs::File::create(folder_path.join("五.txt")).map_err(failed)?;
			// 差两秒就满一天。
			file.set_modified(SystemTime::now() - Duration::from_secs(86_398)).map_err(failed)?;
			let smart = Some(SmartFilter { modified_within_days: Some(1), ..Default::default() });
			let settings = crate::settings::FenceSettings { title: "最近".to_owned(), is_portal: true, folder_path: folder_path.to_string_lossy().into_owned(), smart, ..Default::default() };
			a.create_fence(settings, 0, None).map(|_| ())
		}),
		check("还没过期，列着", |a| shows(a, "最近", &["五.txt"]) && a.smart_at.is_some_and(|t| t > now() + SMART_AGAIN - 30.0), 1.5),
		Step::Wait(2.0),
		act("到了重新筛选的时间", |a| {
			a.smart_at = Some(0.0);
			Ok(())
		}),
		check("过期的不见了，写明没有匹配的文件", |a| tab(a, "最近").empty_text().is_some_and(|t| t == text::empty_smart_fence()) && a.smart_at.is_some_and(|t| t > now()), 3.0),
	]);
	steps.extend([Step::Wait(1.0), Step::Quiet(0.5, 1.0), Step::Quit]);
	steps
}
