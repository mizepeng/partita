//! 在隔离桌面和替身桌面上检查菜单里的命令：新建、删除、改名、锁定、标签、排序、置顶等。只动自己生成的测试文件夹。

use windows::Win32::UI::Input::KeyboardAndMouse::{VK_ESCAPE, VK_RETURN};
use windows::core::HSTRING;

use super::check::*;
use super::check_fences::*;
use super::command::Change as Set;
use super::fences::Fresh;
use super::*;
use crate::frame::Hit;
use crate::settings::rules::SmartFilter;
use crate::settings::{FenceSettings, FenceView, RollEdge, SortField};

/// 分区内容区右下角没有图标的地方。
pub(super) fn empty(app: &App, title: &str) -> Point {
	let r = fence(app, title).bounds;
	Point { x: r.right - 14, y: r.bottom - 14 }
}

/// 在 `point` 点右键，菜单一出来就当作选了 `choice`。
pub(super) fn choose(app: &mut App, point: Point, choice: &'static str) -> Result<()> {
	app.probe = choice;
	send(app, WM_MOUSEMOVE, point)?;
	send(app, WM_RBUTTONDOWN, point)?;
	send(app, WM_RBUTTONUP, point)
}

pub(super) fn number(app: &App, title: &str) -> usize {
	tab(app, title).number
}

pub(super) fn exists(app: &App, title: &str) -> bool {
	app.tabs().any(|t| t.group.title == title)
}

pub(super) fn count(app: &App) -> usize {
	app.screens.iter().map(|s| s.fences.len()).sum()
}

/// 在输入框里写上 `text`，再按一个键。
pub(super) fn write(app: &App, text: &str, key: u16) -> Result<()> {
	let edit = app.field.as_ref().expect("输入框开着").edit();
	unsafe {
		SetWindowTextW(edit, &HSTRING::from(text))?;
		PostMessageW(Some(edit), WM_KEYDOWN, WPARAM(usize::from(key)), LPARAM(0))
	}
}

/// 测试文件夹里另建一个文件夹，里面放几个文件。
fn folder(app: &App, name: &str, files: &[&str]) -> Result<String> {
	let folder = desk(app).store_folder().with_file_name(name);
	std::fs::create_dir_all(&folder).map_err(failed)?;
	files.iter().try_for_each(|f| std::fs::write(folder.join(f), f)).map_err(failed)?;
	Ok(folder.to_string_lossy().into_owned())
}

pub(super) fn yes(app: &mut App) {
	app.answers.push_back(Answer::Button(0));
}

pub fn commands() -> VecDeque<Step> {
	let check = Step::Check;
	let act = Step::Do;
	let mut steps = VecDeque::new();
	steps.extend(settled());
	steps.extend([
		act("在桌面分区空白处点右键，选列表", |a| {
			let point = empty(a, "工作");
			choose(a, point, "choose:列表")
		}),
		check("换成列表，写进文件", |a| fence(a, "工作").style().view == FenceView::List && saved(a).fences.iter().any(|f| f.title == "工作" && f.view == FenceView::List), 3.0),
		check("菜单关了", |a| a.popped.is_none(), 1.0),
		act("点标题栏上的菜单按钮，选递减", |a| {
			a.probe = "choose:递减";
			NOTED.set(names(a, "映射").len() as u64);
			let point = button_center(&a.screens[0], index(a, "映射"), Button::Menu);
			press(a, point)
		}),
		check("反过来排，图标都在", |a| {
			let shown = names(a, "映射");
			let mut sorted = names(a, "映射");
			sorted.sort_by(|a, b| crate::files::compare_names(b, a));
			settings(a, "映射").sort_descending && shown == sorted && shown.len() as u64 == NOTED.get() && tab(a, "映射").group.items.iter().all(|i| i.icon.is_some())
		}, 3.0),
		act("在映射分区空白处点右键，选锁定", |a| {
			let point = empty(a, "映射");
			choose(a, point, "choose:锁定位置和大小")
		}),
		check("锁住了", |a| fence(a, "映射").locked && settings(a, "映射").locked && a.popped.is_none(), 5.0),
		act("拖标题栏", |a| {
			NOTED.set(fence(a, "映射").bounds.left as u64);
			let from = title(a, "映射");
			pull(a, from, shift(from, -300, 60))?;
			let_go(a)
		}),
		// 消息还没处理时本来就没动。
		Step::Wait(0.1),
		check("锁住的拖不动", |a| still(a) && fence(a, "映射").bounds.left as u64 == NOTED.get(), 0.3),
		act("解锁", |a| {
			let command = Command::Set(number(a, "映射"), Set::Lock(false));
			a.run(command)
		}),
		act("在图标上点右键，选置顶", |a| {
			let at = inside(a, "映射", names(a, "映射").last().expect("有文件"));
			NOTED.set(at.index as u64);
			let point = center(a, at);
			choose(a, point, "choose:在分区里置顶")
		}),
		check("排到最前面", |a| {
			let first = &names(a, "映射")[0];
			!fence(a, "映射").locked && settings(a, "映射").pinned == [first.clone()] && a.popped.is_none()
		}, 5.0),
		act("再点右键，选取消置顶", |a| {
			let at = inside(a, "映射", &names(a, "映射")[0]);
			let point = center(a, at);
			choose(a, point, "choose:取消置顶")
		}),
		check("回到原来的位置", |a| settings(a, "映射").pinned.is_empty() && a.popped.is_none(), 5.0),
		act("桌面分区里的图标，选移出分区", |a| {
			NOTED.set(names(a, "工作").len() as u64);
			let at = inside(a, "工作", &names(a, "工作")[0]);
			let point = center(a, at);
			choose(a, point, "choose:移出分区")
		}),
		check("回到桌面上散放着", |a| names(a, "工作").len() as u64 + 1 == NOTED.get() && clear(a) && a.popped.is_none(), 5.0),
		act("新建分区", |a| {
			NOTED.set(count(a) as u64);
			a.run(Command::New(Fresh::Empty, 0, None))
		}),
		check("放在空地上，输入框里是默认的名称，写进文件", |a| {
			count(a) as u64 == NOTED.get() + 1 && apart(a) && a.field.as_ref().is_some_and(|f| f.text() == "新建分区") && saved(a).fences.iter().any(|f| f.title == "新建分区")
		}, 3.0),
		act("改名，按回车", |a| write(a, "  临时  ", VK_RETURN.0)),
		check("标题换了，输入框没了", |a| a.field.is_none() && exists(a, "临时") && !exists(a, "新建分区"), 1.0),
		act("再改名，按 Esc", |a| {
			let command = Command::Rename(number(a, "临时"));
			a.run(command)?;
			write(a, "不要的名称", VK_ESCAPE.0)
		}),
		check("标题没变", |a| a.field.is_none() && exists(a, "临时"), 1.0),
		act("改名时点别处", |a| {
			let command = Command::Rename(number(a, "临时"));
			a.run(command)?;
			unsafe { SetWindowTextW(a.field.as_ref().expect("刚打开").edit(), w!("新的"))? };
			let point = empty(a, "映射");
			press(a, point)
		}),
		check("写的算数", |a| a.field.is_none() && exists(a, "新的"), 1.0),
		act("映射已经映射过的文件夹", |a| {
			NOTED.set(count(a) as u64);
			a.questions.clear();
			let path = settings(a, "映射").folder_path.clone();
			a.answers.push_back(Answer::Folder(path.to_uppercase()));
			a.run(Command::New(Fresh::Folder, 0, None))
		}),
		check("说明原因，不新建", |a| count(a) as u64 == NOTED.get() && a.questions.len() == 2, 0.0),
		act("映射桌面本身", |a| {
			let path = desk(a).folders[0].to_string_lossy().into_owned();
			a.answers.push_back(Answer::Folder(path));
			a.run(Command::New(Fresh::Folder, 0, None))
		}),
		check("也不新建", |a| count(a) as u64 == NOTED.get() && a.questions.len() == 4 && a.answers.is_empty(), 0.0),
		act("映射一个新的文件夹", |a| {
			let path = folder(a, "又一个", &["子.txt", "丑.txt"])?;
			a.answers.push_back(Answer::Folder(path));
			a.run(Command::New(Fresh::Folder, 0, None))
		}),
		check("用文件夹的名称作标题，内容列了出来", |a| exists(a, "又一个") && names(a, "又一个").len() == 2 && apart(a) && tab(a, "又一个").group.items.iter().all(|i| i.icon.is_some()), 5.0),
		act("换成别的文件夹", |a| {
			let path = folder(a, "换过的", &["寅.txt", "卯.txt", "辰.txt"])?;
			a.answers.push_back(Answer::Folder(path));
			let command = Command::ChangeFolder(number(a, "又一个"));
			a.run(command)
		}),
		check("内容换了，标题不变", |a| names(a, "又一个").len() == 3 && saved(a).fences.iter().any(|f| f.title == "又一个" && f.folder_path.ends_with("换过的")), 5.0),
		act("按条件建智能分区", |a| {
			let folder_path = folder(a, "来源", &["一.zip", "二.txt", "三.7z"])?;
			let smart = Some(SmartFilter { extensions: ".zip; .7z".to_owned(), ..Default::default() });
			a.create_fence(FenceSettings { title: "压缩包".to_owned(), is_portal: true, folder_path, smart, ..Default::default() }, 0, None).map(|_| ())
		}),
		check("只有符合条件的", |a| {
			let mut shown = names(a, "压缩包");
			shown.sort();
			shown == ["一.zip", "三.7z"]
		}, 5.0),
		act("标签右移", |a| {
			let command = Command::MoveTab(number(a, "前一个"), 1);
			a.run(command)
		}),
		check("次序换了，写进文件", |a| {
			let (f, first) = (fence(a, "前一个"), settings(a, "后一个").id.clone());
			f.tabs[1].group.title == "前一个" && f.active == 1 && saved(a).groups.iter().any(|g| g.members[0] == first)
		}, 3.0),
		act("锁定标签组，设成向右卷起", |a| {
			let one = number(a, "前一个");
			a.run(Command::Set(one, Set::Lock(true)))?;
			a.run(Command::Set(one, Set::Roll(Some(RollEdge::Right))))
		}),
		check("同组的一起改", |a| {
			let both = [settings(a, "前一个"), settings(a, "后一个")];
			both.iter().all(|s| s.locked && s.roll_edge == RollEdge::Right && s.roll_direction == Some(RollEdge::Right)) && fence(a, "前一个").style().edge == RollEdge::Right
		}, 0.5),
		act("拆出一个标签", |a| {
			let one = number(a, "前一个");
			a.run(Command::Set(one, Set::Lock(false)))?;
			a.run(Command::Detach(one))
		}),
		check("成了两个独立的分区，组解散", |a| fence(a, "前一个").tabs.len() == 1 && fence(a, "后一个").tabs.len() == 1 && apart(a) && saved(a).groups.is_empty(), 3.0),
		act("打开自动隐藏标题栏", |a| {
			let command = Command::Set(number(a, "后一个"), Set::AutoHide(Some(true)));
			a.run(command)
		}),
		check("顺带卷起并藏好", |a| still(a) && fence(a, "后一个").away() && settings(a, "后一个").rolled_up, 2.0),
		act("改了图标名称的显示，再全部跟随全局", |a| {
			let one = number(a, "映射");
			a.run(Command::Set(one, Set::Names(Some(false))))?;
			NOTED.set(u64::from(fence(a, "映射").style().names));
			a.questions.clear();
			yes(a);
			a.run(Command::FollowGlobal(one))
		}),
		check("中间确实藏了名称，最后都跟随全局", |a| NOTED.get() == 0 && fence(a, "映射").style().names && settings(a, "映射").show_icon_names.is_none() && a.questions.len() == 1, 0.5),
		act("刷新", |a| {
			let one = number(a, "映射");
			a.run(Command::Refresh(one))?;
			let one = number(a, "工作");
			a.run(Command::Refresh(one))
		}),
		check("内容和图标都在", |a| names(a, "映射").len() == 4 && a.places().into_iter().all(|at| a.item(at).icon.is_some()), 5.0),
		act("别处交来几个文件夹，有的映射过，有的不是文件夹", |a| {
			NOTED.set(count(a) as u64);
			a.questions.clear();
			let known = PathBuf::from(&settings(a, "映射").folder_path);
			let new = known.with_file_name("送来的");
			std::fs::create_dir(&new).map_err(failed)?;
			let first = std::fs::read_dir(&known).map_err(failed)?.flatten().next().expect("里面有文件").path();
			a.map_folders(&[known, first, new])
		}),
		check("只建一个新的，映射过的提到最上面，两处都说明原因", |a| {
			let shown = a.screens[0].order.last() == Some(&index(a, "送来的"));
			count(a) as u64 == NOTED.get() + 1 && shown && a.questions.len() == 2 && settings(a, "送来的").is_portal
		}, 1.0),
		act("删除时取消", |a| {
			NOTED.set(count(a) as u64);
			let command = Command::Delete(number(a, "工作"));
			a.run(command)
		}),
		check("还在", |a| exists(a, "工作") && count(a) as u64 == NOTED.get(), 0.0),
		act("删除有图标的桌面分区", |a| {
			NOTED.set((count_loose(a) + names(a, "工作").len()) as u64);
			yes(a);
			let command = Command::Delete(number(a, "工作"));
			a.run(command)
		}),
		check("图标回到桌面，先备份再删", |a| {
			let backups = desk(a).backups();
			!exists(a, "工作") && count_loose(a) as u64 == NOTED.get() && clear(a) && backups == 1 && !saved(a).fences.iter().any(|f| f.title == "工作")
		}, 3.0),
		act("在删掉的分区原来的位置点一下", |a| press(a, Point { x: 300, y: 260 })),
		Step::Wait(0.1),
		check("别的分区的操作照常", |a| matches!(a.hit(a.screens[0].input, middle(fence(a, "映射").bounds)), Some((0, Hit::Body(_)))), 0.5),
		act("自定义排序从现在的次序开始", |a| {
			let command = Command::Set(number(a, "映射"), Set::Sort(SortField::Custom, true));
			a.run(command)
		}),
		check("次序不变", |a| settings(a, "映射").custom_order == names(a, "映射") && settings(a, "映射").custom_order.len() == 4, 0.5),
		act("真的弹出对话框，它自己点第一个按钮", |a| {
			NOTED.set(0);
			a.probe = "ask";
			let question = Question::Message { title: "标题".to_owned(), text: "内容".to_owned(), buttons: vec!["好".to_owned(), "不".to_owned()], probe: true };
			a.ask(question, |a, answer| {
				a.probe = "";
				NOTED.set(if answer == Answer::Button(0) { 1 } else { 2 });
				Ok(())
			})
		}),
		check("收到回答", |a| NOTED.get() == 1 && a.waiting.is_empty(), 8.0),
	]);
	steps.extend([Step::Wait(1.0), Step::Quiet(0.5, 1.0), Step::Quit]);
	steps
}
