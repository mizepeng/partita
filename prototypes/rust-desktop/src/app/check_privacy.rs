//! 在隔离桌面和替身桌面上检查隐私模式和悬停提示。只动自己生成的测试文件夹。

use super::check::*;
use super::check_fences::*;
use super::*;
use crate::settings::PrivacyReveal;

pub fn prepare_privacy(root: &Path) -> Result<Takeover> {
	prepare_with(root, false, |settings| {
		// 散放的桌面图标默认不打码，这里一起看。
		let icons = &mut settings.privacy_areas.desktop_icons;
		(icons.icons, icons.names) = (true, true);
		settings.privacy_reveal = PrivacyReveal::Never;
		settings.fences[3].members = settings.fences[2].members.split_off(1);
	})
}

fn reveal(app: &mut App, how: PrivacyReveal) {
	app.desk.as_mut().expect("检查接管时一定有").settings.privacy_reveal = how;
	app.restyle();
}

/// 四处都在打码，散放的图标没有标题。
fn hidden(app: &App) -> bool {
	let loose = app.screens[0].loose.mask();
	loose.icons && loose.names && !loose.titles && app.tabs().all(|t| t.mask.icons && t.mask.names && t.mask.titles)
}

fn bare(app: &App) -> bool {
	!app.screens[0].loose.mask().any() && app.tabs().all(|t| !t.mask.any())
}

/// 分区里排在最前面的图标。
fn head(app: &App, title: &str) -> At {
	inside(app, title, &names(app, title)[0])
}

/// 名称文字正中的屏幕位置。
fn label(app: &App, at: At) -> Point {
	middle(app.name_text(at))
}

trait Shift {
	fn offset(self, by: Rect) -> Self;
}

impl Shift for Point {
	fn offset(self, by: Rect) -> Self {
		shift(self, by.left, by.top)
	}
}

fn tab_center(app: &App, title: &str, tab: usize) -> Point {
	let f = fence(app, title);
	middle(f.strips[tab]).offset(f.whole())
}

fn photo(app: &App, name: &str) -> Result<()> {
	app.sketches.as_ref().map_or(Ok(()), |folder| app.tips.save(&folder.join(format!("提示-{name}.png"))))
}

/// 正提示着什么。
fn told(app: &App) -> &str {
	app.tips.text()
}

pub fn privacy() -> VecDeque<Step> {
	let check = Step::Check;
	let act = Step::Do;
	let mut steps = VecDeque::new();
	steps.push_back(act("鼠标放在空白处", |a| {
		pointer::HELD.set(Some(blank(a)));
		Ok(())
	}));
	steps.extend(settled());
	steps.extend([
		check("快捷键注册了，哪里都不打码", |a| a.tray.as_ref().is_some_and(|t| t.keys.borrow().contains_key(&masking::PRIVACY_KEY)) && bare(a) && !a.painter.smears().0, 1.0),
		// 悬停提示。
		act("鼠标停在图标上", |a| send(a, WM_MOUSEMOVE, center(a, head(a, "工作")))),
		Step::Wait(0.4),
		check("还没有提示", |a| told(a).is_empty(), 0.0),
		check("写着名称、类型、大小和日期", |a| {
			let lines: Vec<&str> = told(a).lines().collect();
			lines.len() == 4 && lines[0] == a.item(head(a, "工作")).name && lines[1].starts_with("类型：") && lines[2].starts_with("大小：") && lines[3].starts_with("修改日期：")
		}, 1.0),
		Step::Wait(0.3),
		act("存图", |a| photo(a, "图标")),
		act("移到旁边的图标上", |a| send(a, WM_MOUSEMOVE, center(a, At { index: 1, ..head(a, "工作") }))),
		check("马上换成它的", |a| told(a).starts_with(&a.item(At { index: 1, ..head(a, "工作") }).name), 0.2),
		act("按下左键", |a| send(a, WM_LBUTTONDOWN, center(a, At { index: 1, ..head(a, "工作") }))),
		check("收起了", |a| told(a).is_empty(), 0.3),
		act("松开", |a| send(a, WM_LBUTTONUP, center(a, At { index: 1, ..head(a, "工作") }))),
		Step::Wait(1.0),
		check("点过以后不再提示", |a| told(a).is_empty(), 0.0),
		act("停在标签上", |a| send(a, WM_MOUSEMOVE, tab_center(a, "前一个", 0))),
		check("说明标签怎么拖", |a| told(a).starts_with("前一个\n按住 Shift"), 1.5),
		Step::Wait(0.3),
		act("存图", |a| photo(a, "标签")),
		act("挪一点", |a| send(a, WM_MOUSEMOVE, shift(tab_center(a, "前一个", 0), 2, 0))),
		check("一动就收起", |a| told(a).is_empty(), 0.3),
		act("停在菜单按钮上", |a| {
			let point = button_center(&a.screens[0], index(a, "映射"), Button::Menu);
			send(a, WM_MOUSEMOVE, point)
		}),
		check("提示分区菜单", |a| told(a) == "分区菜单", 1.5),
		act("停在映射分区的标题上", |a| {
			let f = fence(a, "映射");
			let face = a.painter.title_face(&a.screens[0].frame(index(a, "映射")), f.tab(), false);
			send(a, WM_MOUSEMOVE, middle(face).offset(f.whole()))
		}),
		check("提示是哪个文件夹", |a| told(a) == tab(a, "映射").group.folder.as_ref().unwrap().to_string_lossy(), 1.5),
		act("停在标题栏的空白处", |a| {
			let point = button_center(&a.screens[0], index(a, "映射"), Button::Filter);
			send(a, WM_MOUSEMOVE, shift(point, -200, 0))
		}),
		Step::Wait(1.3),
		check("没有提示", |a| told(a).is_empty(), 0.0),
		act("停在散放的图标上", |a| {
			let at = a.places().into_iter().find(|p| p.home == Home::Desktop && a.item(*p).file).expect("有散放图标");
			send(a, WM_MOUSEMOVE, center(a, at))
		}),
		check("也有提示", |a| told(a).contains("\n类型："), 1.5),
		act("移到空白处", |a| {
			leave(a)?;
			pointer::HELD.set(Some(blank(a)));
			portrait(a, "工作", "隐私-平时")
		}),
		check("收起了", |a| told(a).is_empty(), 0.5),
		// 隐私模式。
		act("从托盘打开隐私模式", |a| a.order(Order::Privacy)),
		check("四处都打码，存下来了", |a| hidden(a) && saved(a).privacy_mode, 3.0),
		check("模糊图画好了", |a| a.painter.smears().0, 0.5),
		act("存图", |a| {
			portrait(a, "工作", "隐私-打码")?;
			portrait(a, "前一个", "隐私-标签")?;
			portrait(a, "映射", "隐私-映射")
		}),
		Step::Wait(0.3),
		act("指着旁边的图标", |a| send(a, WM_MOUSEMOVE, center(a, At { index: 1, ..head(a, "工作") }))),
		Step::Wait(0.3),
		act("记下画过几张，换一个指着", |a| {
			NOTED.set(a.painter.smears().1);
			send(a, WM_MOUSEMOVE, center(a, head(a, "工作")))
		}),
		Step::Wait(1.2),
		check("指着也不露出来，也没有提示", |a| {
			let at = head(a, "工作");
			a.hovered_item() == Some(at) && a.mask_at(at).item(true, false).names && told(a).is_empty()
		}, 0.0),
		check("悬停不用重画模糊图", |a| a.painter.smears().1 == NOTED.get(), 0.0),
		act("先选中它", |a| click(a, head(a, "工作"), false)),
		Step::Wait(0.7),
		act("再点它的名称", |a| {
			let point = label(a, head(a, "工作"));
			send(a, WM_LBUTTONDOWN, point)?;
			send(a, WM_LBUTTONUP, point)
		}),
		Step::Wait(0.9),
		check("名称打着码，点它不改名", |a| a.field.is_none() && selected(a) == 1, 0.0),
		act("改成指着就露出来", |a| {
			reveal(a, PrivacyReveal::Hover);
			Ok(())
		}),
		check("只有指着的那个不打码", |a| {
			let at = head(a, "工作");
			let mask = a.mask_at(at);
			!mask.item(true, false).names && !mask.item(true, false).icons && mask.item(false, false).names
		}, 0.5),
		act("存图", |a| portrait(a, "工作", "隐私-指着")),
		act("指着标题栏", |a| {
			let point = title(a, "工作");
			send(a, WM_MOUSEMOVE, point)
		}),
		check("标题露出来", |a| fence(a, "工作").bared && tab(a, "工作").mask.blurred_title(true).is_none() && tab(a, "工作").mask.blurred_title(false).is_some(), 0.5),
		act("移开", |a| {
			leave(a)?;
			pointer::HELD.set(Some(blank(a)));
			reveal(a, PrivacyReveal::DesktopActive);
			a.fronted(true);
			Ok(())
		}),
		check("桌面在前台时都露出来，模糊图还回去", |a| bare(a) && !a.painter.smears().0, 0.5),
		act("切到别的程序", |a| {
			a.fronted(false);
			Ok(())
		}),
		check("又都打码", |a| hidden(a) && a.painter.smears().0, 0.5),
		act("把图标拖出分区", |a| {
			let (at, to) = (head(a, "工作"), blank(a));
			carry(a, &[at], to);
			Ok(())
		}),
		check("拖完了", |a| names(a, "工作").len() == 7 && a.flying.is_empty(), 3.0),
		act("按快捷键关掉", |a| {
			a.hotkey(masking::PRIVACY_KEY);
			Ok(())
		}),
		check("都不打码，存下来了", |a| bare(a) && !a.painter.smears().0 && !saved(a).privacy_mode, 3.0),
		act("再点选中的图标的名称", |a| {
			reveal(a, PrivacyReveal::Never);
			click(a, head(a, "工作"), false)
		}),
		Step::Wait(0.7),
		act("点名称", |a| {
			let point = label(a, head(a, "工作"));
			send(a, WM_LBUTTONDOWN, point)?;
			send(a, WM_LBUTTONUP, point)
		}),
		check("平时点名称能改名", |a| a.field.is_some(), 1.5),
		Step::Quit,
	]);
	steps
}
