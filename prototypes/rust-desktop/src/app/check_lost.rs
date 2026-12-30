//! 在隔离桌面上检查显卡设备丢了以后的重建：画面和原来一样，拖到一半、再次丢失、一直建不出来都能缓过来。
//!
//! 设备丢失是假装的，不会真的重置显卡。丢掉的设备其实还好好的，所以混用了旧设备上的东西时系统会报错，看得出来。

use std::cell::Cell;

use windows::Win32::System::Threading::SetEvent;

use super::check::*;
use super::check_displays::{drop_here, haul};
use super::check_fences::*;
use super::check_settings::{look, probe, shows};
use super::*;
use crate::panel::Sent;
use crate::settings::BackgroundEffect;
use crate::text::settings::{self as t, Page};
use crate::ui::window::Probe;

thread_local! {
	/// 丢掉以前的画面。
	static BEFORE: RefCell<Vec<u8>> = const { RefCell::new(Vec::new()) };
	static WINDOW: Cell<isize> = const { Cell::new(0) };
}

/// 一个用液态玻璃，一个用毛玻璃，剩下的半透明。
pub fn prepare_lost(root: &Path) -> Result<Takeover> {
	prepare_with(root, false, |settings| {
		settings.fences[0].set_effect(Some(BackgroundEffect::LiquidGlass));
		settings.fences[1].set_effect(Some(BackgroundEffect::Blur));
	})
}

/// 壁纸、散放图标和全部分区叠在一起的样子。
fn picture(app: &App) -> Result<Vec<u8>> {
	snapshot::read(&app.gpu, &app.screens[0].compose(&app.gpu, &app.painter)?)
}

fn remember(app: &App) -> Result<()> {
	WINDOW.set(app.screens[0].canvas.0 as isize);
	BEFORE.set(picture(app)?);
	Ok(())
}

/// 画面和丢掉以前逐个像素一样，窗口已经换成新的。
fn same_picture(app: &App) -> bool {
	let new = unsafe { !IsWindow(Some(HWND(WINDOW.get() as *mut _))).as_bool() };
	new && unchanged(app)
}

fn unchanged(app: &App) -> bool {
	picture(app).is_ok_and(|now| BEFORE.with_borrow(|before| *before == now))
}

/// 没有在画的时候丢了，系统点亮事件。
fn pull_out(app: &mut App) -> Result<()> {
	app.loss.pretend = true;
	let watch = app.loss.watch.as_ref().expect("这个系统能盯着设备");
	unsafe { SetEvent(watch.event) }
}

fn revived(app: &App, times: u32) -> bool {
	app.loss.revived == times && !app.loss.is_down() && !app.loading() && everything(app)
}

/// 每一处的图标都重新取到了。
pub(super) fn everything(app: &App) -> bool {
	app.tabs().flat_map(Tab::all).all(|i| i.icon.is_some()) && app.screens.iter().flat_map(|s| s.loose.icons()).all(|i| i.item.icon.is_some())
}

/// 把前台的设置窗口或者对话框现在的样子存到测试文件夹里。
pub(super) fn keep(app: &mut App, name: &str) -> Result<()> {
	let file = desk(app).store_folder().join(name);
	probe(app, Probe::Sketch(file))
}

/// 存一张，再让它的画面坏掉。`idle` 是没有在画的时候丢了设备。
///
/// 之后要等一会儿再问，问得太密它就没空重画了。
pub(super) fn spoil(app: &mut App, idle: bool) -> Result<()> {
	let _ = std::fs::remove_file(desk(app).store_folder().join("坏了以后.png"));
	keep(app, "坏掉以前.png")?;
	app.tell_panel(Sent::Probe(Probe::Lose(idle)));
	Ok(())
}

/// 存过的两张一样。
pub(super) fn kept(app: &App) -> bool {
	let read = |name: &str| std::fs::read(desk(app).store_folder().join(name)).ok().filter(|b| !b.is_empty());
	read("坏掉以前.png").is_some_and(|before| read("坏了以后.png") == Some(before))
}

/// 要求存图时把现在的样子存下来。
fn shot(app: &App, name: &str) -> Result<()> {
	match &app.sketches {
		Some(folder) => snapshot::save(&app.gpu, &app.screens[0].compose(&app.gpu, &app.painter)?, &folder.join(name).with_extension("png")),
		None => Ok(()),
	}
}

pub fn lost() -> VecDeque<Step> {
	let check = Step::Check;
	let act = Step::Do;
	let mut steps = VecDeque::new();
	steps.extend(settled());
	steps.extend([
		check("映射分区列出文件，图标都取到，都落了地", |a| names(a, "映射").len() == 4 && everything(a) && !a.loading() && !a.flying(), 5.0),
		// 落地时玻璃上还有水波。
		Step::Wait(0.5),
		check("动效都做完了", |a| !a.animating(), 5.0),
		act("记下现在的画面", |a| {
			shot(a, "丢失以前")?;
			remember(a)
		}),
		act("再提交一次", |a| {
			NOTED.set(a.rest.times as u64);
			a.dirty = true;
			Ok(())
		}),
		check("停下来以后放掉草稿，还掉空着的内存", |a| a.rest.times as u64 == NOTED.get() + 1 && !a.screens[0].has_scratch(), 8.0),
		check("再画还是原来的样子", unchanged, 1.0),
		act("静止时设备丢了", pull_out),
		check("自己醒过来重建好了", |a| revived(a, 1), 15.0),
		Step::Wait(0.5),
		act("存一张", |a| shot(a, "重建以后")),
		check("画面和原来一样", same_picture, 2.0),
		check("还能藏着系统图标，分区一个不少", |a| !list_visible() && a.tabs().count() == 4 && apart(a), 0.0),
		act("鼠标停在散放图标上", |a| {
			let at = loose(a, &first(a, "")).expect("有散放图标");
			post(&a.screens[at.screen], WM_MOUSEMOVE, center(a, at))
		}),
		check("认得出鼠标下的图标", |a| matches!(a.hover, Some(Under::Item(_))), 2.0),
		act("鼠标移走", |a| leave(a)),
		check("没有停着的", |a| a.hover.is_none(), 2.0),
		// 画到一半出错。
		act("拖起一个分区", |a| {
			remember(a)?;
			let to = shift(middle(fence(a, "工作").bounds), 300, 300);
			haul(a, "工作", to)
		}),
		check("正拖着", |a| a.drag.is_some(), 2.0),
		act("拖到一半画不出来了", |a| {
			(a.loss.fail, a.dirty) = (true, true);
			Ok(())
		}),
		check("重建好了，不再拖着", |a| revived(a, 2) && a.drag.is_none(), 15.0),
		check("分区还在，能再拖", |a| a.tabs().count() == 4 && ours(a, title(a, "工作")), 1.0),
		act("松手", |a| drop_here(a)),
		act("再拖一次", |a| {
			let to = shift(middle(fence(a, "工作").bounds), -50, 60);
			haul(a, "工作", to)
		}),
		check("拖得动", |a| a.drag.is_some(), 2.0),
		act("放下", |a| drop_here(a)),
		check("放好了", |a| a.drag.is_none() && still(a), 2.0),
		// 新设备刚建好又丢了。
		act("分区正要合并时丢了设备：画面上少一个，另有一个配置里没有的", |a| {
			a.loss.times.clear();
			a.forget_pointer();
			let monitors = a.monitors();
			let mut plans = a.take_plans(&monitors);
			let taken = plans[0].iter().position(|p| p.tabs[0].group.title == "映射").expect("有映射分区");
			plans[0].remove(taken);
			let mut extra = plans[0][0].clone();
			extra.tabs[0].group.id = "没有这个分区".to_owned();
			extra.tabs.truncate(1);
			extra.active = 0;
			plans[0].push(extra);
			a.loss.spare = Some((monitors, plans));
			a.loss.refuse = 2;
			pull_out(a)
		}),
		check("试了几次以后建好了", |a| revived(a, 3), 15.0),
		check("按配置补上了少的，去掉了多的", |a| a.tabs().count() == 4 && names(a, "映射").len() == 4 && a.tabs().all(|t| desk(a).settings.fence(&t.group.id).is_some()), 2.0),
		// 一直建不出来。
		Step::Wait(0.5),
		check("动效都做完了", |a| !a.animating() && !a.flying() && everything(a), 5.0),
		act("记下现在的画面", |a| {
			shot(a, "软件渲染以前")?;
			remember(a)
		}),
		act("一直建不出新的设备", |a| {
			a.loss.times.clear();
			a.loss.refuse = 20;
			pull_out(a)
		}),
		check("先用软件渲染", |a| revived(a, 4) && a.loss.options.warp && !a.drawable, 25.0),
		act("存一张", |a| shot(a, "软件渲染")),
		act("显卡又能用了", |a| {
			a.loss.again = Some(0.0);
			a.received += 1;
			Ok(())
		}),
		check("换回来了", |a| revived(a, 5) && !a.loss.options.warp && a.drawable, 15.0),
		Step::Wait(0.5),
		act("存一张", |a| shot(a, "换回来以后")),
		check("画面和原来一样", same_picture, 2.0),
		// 总是丢。
		act("一分钟里丢了好几次", |a| {
			let at = now();
			a.loss.times = vec![at; 3];
			pull_out(a)
		}),
		check("不再用这块显卡", |a| revived(a, 6) && a.loss.options.warp && a.loss.again.is_none(), 15.0),
		// 主程序重建以后，设置窗口照常能开。
		act("打开设置窗口", |a| {
			a.open_settings(Some(Page::Appearance));
			look(a)
		}),
		check("打开了", |a| shows(a, &format!("{}：按钮", t::minimize_window())), 5.0),
		act("没有在画的时候，窗口的设备丢了", |a| spoil(a, true)),
		Step::Wait(0.3),
		act("看一眼", look),
		check("自己换了新的", |a| shows(a, "画面重建过 1 次"), 3.0),
		Step::Wait(0.6),
		act("看看现在的样子", |a| keep(a, "坏了以后.png")),
		check("和原来一样", kept, 2.0),
		act("画到一半丢了", |a| spoil(a, false)),
		Step::Wait(0.2),
		act("看一眼", look),
		check("又换了一次", |a| shows(a, "画面重建过 2 次"), 3.0),
		act("刚换好又丢了", |a| spoil(a, false)),
		Step::Wait(0.9),
		act("看一眼", look),
		check("过一会儿再换", |a| shows(a, "画面重建过 3 次"), 3.0),
		act("看看现在的样子", |a| keep(a, "坏了以后.png")),
		check("和原来一样", kept, 2.0),
		Step::Quit,
	]);
	steps
}
